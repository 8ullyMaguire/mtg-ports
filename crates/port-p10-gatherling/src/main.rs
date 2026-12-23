//! P10 — clean-room Gatherling tournament runner port.
//!
//! One binary with `serve` (HTTP JSON API, legacy page routes, embedded UI) and
//! `--headless` CLI verbs. All state lives in SQLite under `--data-dir`; cards and
//! formats come from committed fixtures or user-supplied imports only.

mod cli;
mod core;
mod http;

use anyhow::Result;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use clap::{Parser as ClapParser, Subcommand};
use port_core::resolve_data_dir;
use rust_embed::RustEmbed;
use serde_json::json;
use std::path::PathBuf;

pub const PORT_ID: &str = core::PORT_ID;
pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.jsonl");
pub const FIXTURE_FORMATS: &str = include_str!("../fixtures/formats.json");

#[derive(RustEmbed)]
#[folder = "assets/"]
pub struct UiAssets;

impl UiAssets {
    pub fn get_asset(path: &str) -> Option<(String, Vec<u8>)> {
        let path = path.trim_start_matches('/');
        let path = if path.is_empty() { "index.html" } else { path };
        let asset = Self::get(path)?;
        let mime = match path.rsplit('.').next().unwrap_or("") {
            "html" => "text/html; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "js" => "application/javascript; charset=utf-8",
            "json" => "application/json",
            "svg" => "image/svg+xml",
            _ => "application/octet-stream",
        };
        Some((mime.to_string(), asset.data.to_vec()))
    }
}

#[derive(Debug, Clone)]
pub struct PortErr {
    pub status: StatusCode,
    pub message: String,
}

impl PortErr {
    pub fn bad(message: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, message: message.into() }
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self { status: StatusCode::NOT_FOUND, message: message.into() }
    }
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self { status: StatusCode::UNAUTHORIZED, message: message.into() }
    }
}

impl std::fmt::Display for PortErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for PortErr {}

impl From<rusqlite::Error> for PortErr {
    fn from(e: rusqlite::Error) -> Self {
        PortErr::bad(e.to_string())
    }
}
impl From<serde_json::Error> for PortErr {
    fn from(e: serde_json::Error) -> Self {
        PortErr::bad(e.to_string())
    }
}
impl From<std::io::Error> for PortErr {
    fn from(e: std::io::Error) -> Self {
        PortErr::bad(e.to_string())
    }
}
impl From<anyhow::Error> for PortErr {
    fn from(e: anyhow::Error) -> Self {
        PortErr::bad(e.to_string())
    }
}
impl IntoResponse for PortErr {
    fn into_response(self) -> Response {
        (self.status, Json(json!({"error": self.message, "success": false}))).into_response()
    }
}

#[derive(ClapParser)]
#[command(
    name = "port-p10-gatherling",
    version,
    about = "Local clean-room Gatherling tournament runner port"
)]
pub struct Cli {
    #[arg(long, global = true)]
    pub data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    pub headless: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18110")]
        addr: String,
    },
    PlayerRegister {
        name: String,
        #[arg(long, default_value = "")]
        password: String,
        #[arg(long)]
        email: Option<String>,
        #[arg(long)]
        email_public: bool,
        #[arg(long, default_value_t = 0.0)]
        timezone: f64,
        #[arg(long)]
        discord_id: Option<String>,
        #[arg(long)]
        discord_handle: Option<String>,
        #[arg(long)]
        mtgo: Option<String>,
        #[arg(long)]
        mtga: Option<String>,
        #[arg(long = "super")]
        super_user: bool,
    },
    PlayerShow {
        name: String,
    },
    PlayerUpdate {
        name: String,
        #[arg(long)]
        email: Option<String>,
        #[arg(long)]
        email_public: Option<String>,
        #[arg(long)]
        timezone: Option<f64>,
        #[arg(long)]
        discord_id: Option<String>,
        #[arg(long)]
        discord_handle: Option<String>,
        #[arg(long)]
        mtgo: Option<String>,
        #[arg(long)]
        mtga: Option<String>,
        #[arg(long)]
        verified: Option<String>,
        #[arg(long = "super")]
        super_user: Option<String>,
    },
    PlayerApiKey {
        name: String,
    },
    PlayersList,
    SeriesCreate {
        name: String,
        #[arg(long)]
        organizer: Option<String>,
        #[arg(long, default_value = "Monday")]
        day: String,
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        master_link: Option<String>,
        #[arg(long, default_value = "")]
        mtgo_room: String,
        #[arg(long)]
        inactive: bool,
    },
    SeriesShow {
        name: String,
    },
    SeriesList,
    SeriesOrganizerAdd {
        series: String,
        player: String,
    },
    SeriesOrganizerRemove {
        series: String,
        player: String,
    },
    SeriesBan {
        series: String,
        player: String,
        #[arg(long, default_value = "")]
        reason: String,
    },
    SeriesUnban {
        series: String,
        player: String,
    },
    SeriesStandings {
        series: String,
        season: i64,
    },
    SeriesSeasonPoints {
        series: String,
        season: i64,
        event: String,
        player: String,
        adjustment: i64,
        #[arg(long, default_value = "")]
        reason: String,
    },
    EventCreate {
        name: String,
        #[arg(long)]
        series: String,
        #[arg(long, default_value_t = 0)]
        season: i64,
        #[arg(long, default_value_t = 0)]
        number: i64,
        #[arg(long)]
        format: String,
        #[arg(long)]
        host: String,
        #[arg(long)]
        cohost: Option<String>,
        #[arg(long)]
        start: Option<String>,
        #[arg(long, default_value_t = 3)]
        mainrounds: i64,
        #[arg(long, default_value = "Swiss")]
        mainstruct: String,
        #[arg(long, default_value_t = 0)]
        finalrounds: i64,
        #[arg(long, default_value = "Single Elimination")]
        finalstruct: String,
        #[arg(long, default_value_t = 16)]
        kvalue: i64,
        #[arg(long, default_value_t = 1)]
        client: i64,
        #[arg(long, default_value = "")]
        threadurl: String,
        #[arg(long, default_value = "")]
        metaurl: String,
        #[arg(long, default_value = "")]
        reporturl: String,
        #[arg(long, default_value_t = 0)]
        prereg_allowed: i64,
        #[arg(long, default_value_t = 0)]
        player_reportable: i64,
        #[arg(long, default_value_t = 0)]
        player_reported_draws: i64,
        #[arg(long, default_value_t = 1)]
        player_editdecks: i64,
        #[arg(long, default_value_t = 0)]
        prereg_cap: i64,
        #[arg(long, default_value_t = 1)]
        private_decks: i64,
        #[arg(long, default_value_t = 1)]
        private_finals: i64,
        #[arg(long, default_value_t = 0)]
        late_entry_limit: i64,
        #[arg(long, default_value_t = 0)]
        private: i64,
    },
    EventShow {
        event: String,
    },
    EventList {
        #[arg(long)]
        series: Option<String>,
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        season: Option<i64>,
    },
    EventRegister {
        event: String,
        player: String,
        #[arg(long)]
        decklist: Option<String>,
        #[arg(long)]
        sideboard: Option<String>,
        #[arg(long)]
        deck_file: Option<PathBuf>,
        #[arg(long)]
        archetype: Option<String>,
        #[arg(long)]
        deck_name: Option<String>,
    },
    EventRemovePlayer {
        event: String,
        player: String,
    },
    EventDrop {
        event: String,
        player: String,
        #[arg(long)]
        round: Option<i64>,
    },
    EventUndrop {
        event: String,
        player: String,
    },
    EventStart {
        event: String,
        #[arg(long)]
        no_deck_check: bool,
    },
    EventReset {
        event: String,
    },
    EventFinalize {
        event: String,
    },
    EventMedals {
        event: String,
        #[arg(long)]
        win: String,
        #[arg(long)]
        second: Option<String>,
        #[arg(long, default_value = "")]
        t4: String,
        #[arg(long, default_value = "")]
        t8: String,
    },
    EventRepairRound {
        event: String,
    },
    DeckShow {
        id: i64,
    },
    DeckValidate {
        id: i64,
    },
    DeckList {
        event: String,
    },
    PairRound {
        event: String,
    },
    PairAdd {
        event: String,
        #[arg(long)]
        round: i64,
        #[arg(long)]
        player_a: String,
        #[arg(long)]
        player_b: String,
        #[arg(long, default_value = "P")]
        result: String,
    },
    MatchList {
        event: String,
        #[arg(long)]
        round: Option<i64>,
    },
    MatchReport {
        match_id: i64,
        player: String,
        result: String,
    },
    Standings {
        event: String,
        #[arg(long)]
        recalculate: bool,
    },
    Rounds {
        event: String,
    },
    RatingsCalc {
        #[arg(long)]
        event: Option<String>,
    },
    RatingsShow {
        #[arg(long)]
        player: Option<String>,
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        event: Option<String>,
    },
    JudgeCall {
        event: String,
        #[arg(long, default_value_t = 0)]
        round: i64,
        #[arg(long)]
        match_id: Option<i64>,
        #[arg(long)]
        table: Option<String>,
        #[arg(long)]
        player: Option<String>,
        reason: String,
    },
    JudgeList {
        #[arg(long)]
        event: Option<String>,
        #[arg(long)]
        status: Option<String>,
    },
    JudgeResolve {
        id: i64,
        resolution: String,
    },
    TimerStart {
        event: String,
        #[arg(long, default_value_t = 1)]
        round: i64,
        #[arg(long, default_value_t = 50)]
        minutes: i64,
    },
    TimerStatus {
        event: String,
    },
    TimerPause {
        event: String,
    },
    TimerResume {
        event: String,
    },
    TimerStop {
        event: String,
    },
    CoverageAdd {
        event: String,
        #[arg(long, default_value = "note")]
        kind: String,
        #[arg(long)]
        player: Option<String>,
        note: String,
    },
    CoverageList {
        event: String,
    },
    Invite {
        event: String,
        player: String,
        #[arg(long, default_value = "")]
        message: String,
    },
    Invitations {
        event: String,
    },
    Export {
        event: String,
        #[arg(long, default_value = "event")]
        kind: String,
        #[arg(long, default_value = "json")]
        format: String,
        #[arg(long)]
        out: PathBuf,
    },
    ImportCards {
        path: PathBuf,
    },
    ImportEvent {
        path: PathBuf,
    },
    CardsList,
}

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = core::open_store(&data_dir)?;
    if let Some(Command::Serve { addr }) = &cli.command {
        let state = http::AppState {
            db: std::sync::Arc::new(std::sync::Mutex::new(conn)),
            data_dir: data_dir.clone(),
        };
        return http::serve(state, addr).await;
    }
    cli::dispatch(&cli, &conn, &data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::EventSpec;
    use rusqlite::Connection;
    use serde_json::{json, Value};
    use tempfile::tempdir;

    fn store() -> (tempfile::TempDir, Connection) {
        let dir = tempdir().unwrap();
        let conn = core::open_store(dir.path()).unwrap();
        (dir, conn)
    }

    fn deck_text() -> &'static str {
        "4 Whir of Invention\n4 Swarmyard\n4 Mesa Enchantress\n4 Abrupt Decay\n3 Pteramander"
    }

    fn setup_event(conn: &Connection, rounds: i64) -> String {
        core::player_register(conn, "root", "pw", None, false, 0.0, None, None, None, None, true).unwrap();
        core::player_register(conn, "alice", "pw", None, false, 0.0, None, None, None, None, false).unwrap();
        core::player_register(conn, "bob", "pw", None, false, 0.0, None, None, None, None, false).unwrap();
        core::player_register(conn, "carol", "pw", None, false, 0.0, None, None, None, None, false).unwrap();
        core::player_register(conn, "dave", "pw", None, false, 0.0, None, None, None, None, false).unwrap();
        core::series_create(conn, "PDM", true, "Monday", Some("Modern"), None, Some("root"), "").unwrap();
        let spec = EventSpec {
            name: "PDM 1.01".into(),
            series: "PDM".into(),
            season: 1,
            number: 1,
            format: "Modern".into(),
            host: "root".into(),
            mainrounds: rounds,
            mainstruct: "Swiss".into(),
            start: Some("2030-01-01 18:00".into()),
            ..Default::default()
        };
        core::event_create(conn, &spec).unwrap();
        for p in ["alice", "bob", "carol", "dave"] {
            let r = core::event_add_player(conn, "PDM 1.01", p, Some(deck_text()), Some("1 Pteramander"), Some("Test"), Some("Fixture Deck")).unwrap();
            assert_eq!(r["success"], json!(true), "register {p}: {r}");
            assert_eq!(r["deck"]["valid"], json!(true), "deck {p}: {r}");
        }
        "PDM 1.01".to_string()
    }

    #[test]
    fn p10_players_profiles_and_series() {
        let (_dir, conn) = store();
        let p = core::player_register(&conn, "alice", "secret", Some("a@example.test"), true, 2.0, Some("d1"), Some("alice#1"), Some("mtgo_a"), Some("mtga_a"), false).unwrap();
        assert_eq!(p["name"], json!("alice"));
        assert_eq!(p["email_public"], json!(true));
        assert_eq!(p["display_name"], json!("alice"));
        let p2 = core::player_update(&conn, "alice", Some("new@example.test"), Some(false), Some(-5.0), None, None, None, None, Some(true), None).unwrap();
        assert_eq!(p2["email"], json!("new@example.test"));
        assert_eq!(p2["verified"], json!(1));
        let key = core::player_generate_api_key(&conn, "alice").unwrap();
        assert_eq!(core::auth_check(&conn, "alice", key["key"].as_str().unwrap()).unwrap(), Some("alice".to_string()));
        assert_eq!(core::auth_check(&conn, "alice", "wrong").unwrap(), None);
        // Duplicate/empty rejected.
        assert!(core::player_register(&conn, "alice", "x", None, false, 0.0, None, None, None, None, false).is_err());
        core::player_register(&conn, "root", "pw", None, false, 0.0, None, None, None, None, true).unwrap();
        let s = core::series_create(&conn, "PDM", true, "Monday", Some("Modern"), Some("https://example.test/master"), Some("root"), "#room").unwrap();
        assert_eq!(s["name"], json!("PDM"));
        assert_eq!(s["mtgo_room"], json!("room"));
        assert_eq!(s["organizers"], json!(["root"]));
        let sb = core::series_ban_player(&conn, "PDM", "bob", "test ban").unwrap();
        assert_eq!(sb["banned"], json!(true));
        assert_eq!(core::series_is_banned(&conn, "PDM", "BOB").unwrap(), true);
        core::series_unban_player(&conn, "PDM", "bob").unwrap();
        assert_eq!(core::series_is_banned(&conn, "PDM", "bob").unwrap(), false);
        let list = core::series_list(&conn).unwrap();
        assert_eq!(list["count"], json!(1));
    }

    #[test]
    fn p10_events_and_deck_validation() {
        let (_dir, conn) = store();
        core::player_register(&conn, "root", "pw", None, false, 0.0, None, None, None, None, true).unwrap();
        core::player_register(&conn, "alice", "pw", None, false, 0.0, None, None, None, None, false).unwrap();
        core::series_create(&conn, "PDM", true, "Monday", Some("Modern"), None, Some("root"), "").unwrap();
        let spec = EventSpec {
            name: "PDM 1.01".into(),
            series: "PDM".into(),
            format: "Modern".into(),
            host: "root".into(),
            mainrounds: 2,
            mainstruct: "Swiss".into(),
            start: Some("2030-01-01 18:00".into()),
            player_reportable: 1,
            ..Default::default()
        };
        let ev = core::event_create(&conn, &spec).unwrap();
        assert_eq!(ev["name"], json!("PDM 1.01"));
        assert_eq!(ev["mainrounds"], json!(2));
        // Invalid format/host rejected.
        let mut bad_spec = spec.clone();
        bad_spec.name = "Bad 1.01".into();
        bad_spec.format = "Pauper".into();
        bad_spec.host = "nobody".into();
        assert!(core::event_create(&conn, &bad_spec).is_err());
        // Valid deck.
        let r = core::event_add_player(&conn, "PDM 1.01", "alice", Some(deck_text()), Some("1 Pteramander"), Some("Control"), Some("Deck A")).unwrap();
        assert_eq!(r["success"], json!(true));
        assert_eq!(r["deck"]["valid"], json!(true), "{}", r);
        assert_eq!(r["deck"]["maindeck_count"], json!(19));
        assert_eq!(r["deck"]["sideboard_count"], json!(1));
        // Unknown card + quantity violation + format legality violation.
        let bad_deck = "5 Whir of Invention\n1 Not A Real Card\n4 The Darkhold";
        let r2 = core::event_add_player(&conn, "PDM 1.01", "bob", Some(bad_deck), None, None, None).unwrap();
        assert_eq!(r2["deck"]["valid"], json!(false));
        let errors = r2["deck"]["errors"].as_array().unwrap();
        let joined = errors.iter().map(|v| v.as_str().unwrap_or("")).collect::<Vec<_>>().join("\n");
        assert!(joined.contains("Could not find card"), "{joined}");
        assert!(joined.contains("No more than four"), "{joined}");
        assert!(joined.contains("is banned in Modern"), "{joined}");
        // Banned player rejected registration.
        core::series_ban_player(&conn, "PDM", "bob", "ban").unwrap();
        let r3 = core::event_add_player(&conn, "PDM 1.01", "bob", Some(deck_text()), None, None, None).unwrap();
        assert_eq!(r3["success"], json!(false));
        // Deck list / show / remove / drop.
        let decks = core::export_event(&conn, "PDM 1.01", "decks", "json").unwrap();
        assert_eq!(decks["decks"].as_array().unwrap().len(), 2);
        let deck_id = r["deck"]["id"].as_i64().unwrap();
        let shown = core::repr_deck(&conn, deck_id).unwrap();
        assert_eq!(shown["maindeck"]["Whir of Invention"], json!(4));
        let removed = core::event_remove_player(&conn, "PDM 1.01", "bob").unwrap();
        assert_eq!(removed["removed"], json!(true));
        let dropped = core::event_drop_player(&conn, "PDM 1.01", "alice", None).unwrap();
        assert_eq!(dropped["success"], json!(true));
        let undropped = core::event_undrop_player(&conn, "PDM 1.01", "alice").unwrap();
        assert_eq!(undropped["success"], json!(true));
    }

    #[test]
    fn p10_pairings_by_standings_and_bye() {
        let (_dir, conn) = store();
        core::player_register(&conn, "root", "pw", None, false, 0.0, None, None, None, None, true).unwrap();
        core::player_register(&conn, "alice", "pw", None, false, 0.0, None, None, None, None, false).unwrap();
        core::player_register(&conn, "bob", "pw", None, false, 0.0, None, None, None, None, false).unwrap();
        core::player_register(&conn, "carol", "pw", None, false, 0.0, None, None, None, None, false).unwrap();
        core::series_create(&conn, "PDM", true, "Monday", Some("Modern"), None, Some("root"), "").unwrap();
        let spec = EventSpec {
            name: "PDM 1.01".into(),
            series: "PDM".into(),
            format: "Modern".into(),
            host: "root".into(),
            mainrounds: 3,
            mainstruct: "Swiss".into(),
            start: Some("2030-01-01 18:00".into()),
            ..Default::default()
        };
        core::event_create(&conn, &spec).unwrap();
        for p in ["alice", "bob", "carol"] {
            core::event_add_player(&conn, "PDM 1.01", p, Some(deck_text()), None, None, None).unwrap();
        }
        let started = core::event_start(&conn, "PDM 1.01", true).unwrap();
        assert_eq!(started["active"], json!(1));
        assert_eq!(started["current_round"], json!(1));
        let matches = core::get_matches(&conn, "PDM 1.01").unwrap();
        assert_eq!(matches.len(), 2); // one pairing + one bye
        let bye_count = matches.iter().filter(|m| m["result"] == json!("BYE")).count();
        assert_eq!(bye_count, 1, "exactly one bye for 3 players");
        let bye = matches.iter().find(|m| m["result"] == json!("BYE")).unwrap();
        assert_eq!(bye["playera"], bye["playerb"]);
        assert_eq!(bye["verification"], json!("verified"));
        // Round 1 resolves automatically once the real match reports agree.
        let real = matches.iter().find(|m| m["result"] != json!("BYE")).unwrap();
        let mid = real["id"].as_i64().unwrap();
        let r = core::match_report(&conn, mid, "a", "W20").unwrap();
        assert_eq!(r["verified"], json!(false));
        let r = core::match_report(&conn, mid, "b", "L20").unwrap();
        assert_eq!(r["verified"], json!(true));
        assert_eq!(r["match"]["result"], json!("A"));
        let ev = core::repr_event(&conn, "PDM 1.01").unwrap();
        assert_eq!(ev["current_round"], json!(2), "round 2 paired after round 1 resolved");
        let standings = core::standings_rows(&conn, "PDM 1.01").unwrap();
        assert_eq!(standings[0]["score"], json!(3));
        assert_eq!(standings.iter().filter(|s| s["score"] == json!(3)).count(), 2);
        // Round 2 pairings avoid immediate rematch when 3 players permit it.
        let round2: Vec<Value> = core::get_matches(&conn, "PDM 1.01").unwrap().into_iter().filter(|m| m["round"] == json!(2)).collect();
        assert!(round2.iter().any(|m| m["result"] == json!("BYE")));
        // Drop a player and verify active flag.
        core::event_drop_player(&conn, "PDM 1.01", "carol", None).unwrap();
        let st = core::standings_rows(&conn, "PDM 1.01").unwrap();
        let carol = st.iter().find(|s| s["player"] == json!("carol")).unwrap();
        assert_eq!(carol["active"], json!(0));
    }

    #[test]
    fn p10_match_reports_tiebreaks_draw_bye_and_finalize() {
        let (_dir, conn) = store();
        let ev = setup_event(&conn, 2);
        core::event_start(&conn, &ev, true).unwrap();
        let round1: Vec<Value> = core::get_matches(&conn, &ev).unwrap().into_iter().filter(|m| m["round"] == json!(1)).collect();
        assert_eq!(round1.len(), 2);
        // Report first match W20/L20; second match W21/L21.
        for (idx, (ra, rb)) in [("W20", "L20"), ("W21", "L21")].iter().enumerate() {
            let mid = round1[idx]["id"].as_i64().unwrap();
            let a = core::match_report(&conn, mid, "a", ra).unwrap();
            assert_eq!(a["verified"], json!(false));
            let b = core::match_report(&conn, mid, "b", rb).unwrap();
            assert_eq!(b["verified"], json!(true), "{b}");
        }
        let after1 = core::repr_event(&conn, &ev).unwrap();
        assert_eq!(after1["current_round"], json!(2));
        let st = core::standings_rows(&conn, &ev).unwrap();
        assert_eq!(st.len(), 4);
        // Winners have 3, losers 0; tiebreak: winner opponent is 0-1 floored to .33.
        let winners: Vec<&Value> = st.iter().filter(|s| s["score"] == json!(3)).collect();
        assert_eq!(winners.len(), 2);
        for w in &winners {
            assert!((w["OP_Match"].as_f64().unwrap() - 0.33).abs() < 1e-6, "OMW floor: {w}");
            let pgw = w["PL_Game"].as_f64().unwrap();
            assert!((2.0 / 3.0 - 1e-6..=1.0 + 1e-6).contains(&pgw), "PGW: {w}");
            assert_eq!(w["matches_played"], json!(1));
        }
        // Report round 2 -> event finalizes and assigns medals + ratings.
        let round2: Vec<Value> = core::get_matches(&conn, &ev).unwrap().into_iter().filter(|m| m["round"] == json!(2)).collect();
        assert_eq!(round2.len(), 2);
        let mid2 = round2[0]["id"].as_i64().unwrap();
        // Disagreement marks failed.
        core::match_report(&conn, mid2, "a", "W20").unwrap();
        let failed = core::match_report(&conn, mid2, "b", "W20").unwrap(); // b claims they won 2-0, inconsistent
        assert_eq!(failed["match"]["verification"], json!("failed"));
        let mid3 = round2[1]["id"].as_i64().unwrap();
        core::match_report(&conn, mid2, "a", "W20").unwrap();
        // Re-submitting for b with matching L20 verifies.
        let fixed = core::match_report(&conn, mid2, "b", "L20").unwrap();
        assert_eq!(fixed["verified"], json!(true), "{fixed}");
        core::match_report(&conn, mid3, "a", "D").unwrap();
        let d = core::match_report(&conn, mid3, "b", "D").unwrap();
        assert_eq!(d["verified"], json!(true), "{d}");
        let ev_json = core::repr_event(&conn, &ev).unwrap();
        assert_eq!(ev_json["finalized"], json!(1));
        assert_eq!(ev_json["active"], json!(0));
        assert_eq!(ev_json["finalists"].as_array().unwrap().len() >= 2, true);
        assert_eq!(ev_json["finalists"][0]["medal"], json!("1st"));
        // Ratings history exists for Composite + Modern (default 1600, changed).
        let ratings = core::ratings_rows(&conn, None, Some(&ev), Some("Composite")).unwrap();
        assert_eq!(ratings.len(), 4);
        assert!(ratings.iter().any(|r| r["rating"].as_i64().unwrap() != 1600));
        let modern = core::ratings_rows(&conn, None, Some(&ev), Some("Modern")).unwrap();
        assert_eq!(modern.len(), 4);
        // Export formats smoke.
        let csv = core::export_event(&conn, &ev, "standings", "csv").unwrap();
        assert!(csv["content"].as_str().unwrap().starts_with("rank,player,score,omw"));
        let text = core::export_event(&conn, &ev, "pairings", "text").unwrap();
        assert!(text["content"].as_str().unwrap().contains("Round 1:"));
        let decks = core::export_event(&conn, &ev, "decks", "text").unwrap();
        assert!(decks["content"].as_str().unwrap().contains("4 Whir of Invention"));
        let rounds = core::rounds_summary(&conn, &ev).unwrap();
        assert_eq!(rounds["rounds"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn p10_standings_formula_byes_and_league_series() {
        let (_dir, conn) = store();
        let ev = setup_event(&conn, 2);
        core::event_start(&conn, &ev, true).unwrap();
        // Verify bye score is 3 and excluded from matches_played.
        let round1: Vec<Value> = core::get_matches(&conn, &ev).unwrap().into_iter().filter(|m| m["round"] == json!(1)).collect();
        for m in &round1 {
            if m["result"] == json!("BYE") {
                let p = m["playera"].as_str().unwrap();
                core::recalculate_standings(&conn, &ev).unwrap();
                let st = core::standings_rows(&conn, &ev).unwrap();
                let row = st.iter().find(|s| s["player"] == json!(p)).unwrap();
                assert_eq!(row["score"], json!(3));
                assert_eq!(row["byes"], json!(1));
                assert_eq!(row["matches_played"], json!(0));
            }
        }
        // League event: season points adjustment appears in series standings.
        core::player_register(&conn, "eve", "pw", None, false, 0.0, None, None, None, None, false).unwrap();
        let spec = EventSpec {
            name: "PDM 1.02".into(),
            series: "PDM".into(),
            season: 1,
            number: 2,
            format: "Modern".into(),
            host: "root".into(),
            mainrounds: 1,
            mainstruct: "League".into(),
            start: Some("2030-01-02 18:00".into()),
            ..Default::default()
        };
        core::event_create(&conn, &spec).unwrap();
        core::event_add_player(&conn, "PDM 1.02", "alice", Some(deck_text()), None, None, None).unwrap();
        core::event_add_player(&conn, "PDM 1.02", "eve", Some(deck_text()), None, None, None).unwrap();
        core::event_start(&conn, "PDM 1.02", true).unwrap();
        let lmatch = core::get_matches(&conn, "PDM 1.02").unwrap().remove(0);
        assert_eq!(lmatch["result"], json!("P"));
        core::set_season_points(&conn, "PDM", 1, "PDM 1.02", "alice", 2, "league bonus").unwrap();
        core::set_season_points(&conn, "PDM", 1, "PDM 1.02", "bob", 1, "league bonus").unwrap();
        let ss = core::series_season_standings(&conn, "PDM", 1).unwrap();
        assert_eq!(ss["series"], json!("PDM"));
        let standings = ss["standings"].as_array().unwrap();
        let alice = standings.iter().find(|s| s["player"] == json!("alice")).unwrap();
        assert!(alice["points"].as_i64().unwrap() >= 2, "{ss}");
        assert_eq!(standings[0]["rank"], json!(1));
    }

    #[test]
    fn p10_exports_imports_judge_timer_coverage_invite() {
        let (dir, conn) = store();
        let ev = setup_event(&conn, 1);
        core::event_start(&conn, &ev, true).unwrap();
        // CLI-like exports to files.
        let out = dir.path().join("standings.csv");
        let info = core::export_to_file(&conn, &ev, "standings", "csv", &out).unwrap();
        assert!(info["bytes"].as_i64().unwrap() > 10);
        assert!(std::fs::read_to_string(&out).unwrap().contains("player,score"));
        // Card import records provenance.
        let card_file = dir.path().join("extra_cards.jsonl");
        std::fs::write(&card_file, "{\"name\":\"Imported Card\",\"type_line\":\"Instant\",\"legalities\":{\"modern\":\"legal\"}}\n").unwrap();
        let imp = core::import_cards(&conn, dir.path(), &card_file).unwrap();
        assert_eq!(imp["imported"], json!(1));
        assert_eq!(imp["provenance_recorded"], json!(true));
        assert!(std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap().contains("import-cards"));
        // Event snapshot export/import round-trip.
        let snapshot = core::repr_event(&conn, &ev).unwrap();
        let snap_path = dir.path().join("event.json");
        std::fs::write(&snap_path, serde_json::to_string_pretty(&snapshot).unwrap()).unwrap();
        let imp2 = core::import_event_snapshot(&conn, dir.path(), &snap_path).unwrap();
        assert_eq!(imp2["event"], json!(ev));
        // Judge call workflow.
        let call = core::judge_call_create(&conn, &ev, 1, Some(1), Some("Table 1"), Some("alice"), "slow play").unwrap();
        assert_eq!(call["status"], json!("open"));
        let listed = core::judge_calls_list(&conn, Some(&ev), Some("open")).unwrap();
        assert_eq!(listed["count"], json!(1));
        let resolved = core::judge_call_resolve(&conn, call["id"].as_i64().unwrap(), "warning issued").unwrap();
        assert_eq!(resolved["status"], json!("resolved"));
        assert_eq!(resolved["resolution"], json!("warning issued"));
        // Timer start/status/pause/resume/stop.
        let t = core::timer_start(&conn, &ev, 1, 50).unwrap();
        assert_eq!(t["running"], json!(true));
        let rem = t["remaining_seconds"].as_i64().unwrap();
        assert!((2999..=3000).contains(&rem), "unexpected remaining_seconds {rem}");
        let p = core::timer_pause(&conn, &ev).unwrap();
        assert_eq!(p["paused"], json!(true));
        core::timer_resume(&conn, &ev).unwrap();
        let s = core::timer_stop(&conn, &ev).unwrap();
        assert_eq!(s["stopped"], json!(true));
        // Coverage notes.
        let c = core::coverage_add(&conn, &ev, "feature", Some("alice"), "round 1 feature match").unwrap();
        assert_eq!(c["kind"], json!("feature"));
        let cl = core::coverage_list(&conn, &ev).unwrap();
        assert_eq!(cl["count"], json!(1));
        // Invitation local outbox; SMTP delivery is not attempted.
        let inv = core::invite_queue(&conn, dir.path(), &ev, "alice", "please join").unwrap();
        assert_eq!(inv["success"], json!(true));
        assert_eq!(inv["smtp_delivery"], json!(false));
        assert!(std::fs::read_to_string(dir.path().join("mail.outbox.jsonl")).unwrap().contains("please join"));
        let invl = core::invitations_list(&conn, &ev).unwrap();
        assert_eq!(invl["count"], json!(1));
    }

    #[test]
    fn p10_api_action_shapes_and_auth() {
        let (_dir, conn) = store();
        let ev = setup_event(&conn, 1);
        let root_key = core::player_generate_api_key(&conn, "root").unwrap()["key"].as_str().unwrap().to_string();
        let auth = Some(("root".to_string(), root_key));
        let params = |v: Value| v.as_object().unwrap().clone();
        assert_eq!(core::api_action(&conn, std::path::Path::new("/tmp"), "api_version", &params(json!({})), None).unwrap()["version"], json!(2));
        let evi = core::api_action(&conn, std::path::Path::new("/tmp"), "eventinfo", &params(json!({"event": ev})), None).unwrap();
        assert_eq!(evi["name"], json!(ev));
        assert_eq!(evi["standings"].as_array().unwrap().len(), 0);
        let series = core::api_action(&conn, std::path::Path::new("/tmp"), "seriesinfo", &params(json!({"series": "PDM"})), None).unwrap();
        assert_eq!(series["success"], json!(true));
        let cat = core::api_action(&conn, std::path::Path::new("/tmp"), "known_cards_catalog", &params(json!({})), None).unwrap();
        assert_eq!(cat.as_array().unwrap().len(), 11);
        // Unauthorized create_event.
        let err = core::api_action(&conn, std::path::Path::new("/tmp"), "create_event", &params(json!({"series": "PDM", "format": "Modern"})), None).unwrap_err();
        assert_eq!(err.status, axum::http::StatusCode::UNAUTHORIZED);
        // Authorized addplayer + start_event.
        let add = core::api_action(&conn, std::path::Path::new("/tmp"), "addplayer", &params(json!({"event": ev, "addplayer": "zoe", "decklist": deck_text()})), auth.clone()).unwrap();
        assert_eq!(add["success"], json!(true));
        let started = core::api_action(&conn, std::path::Path::new("/tmp"), "start_event", &params(json!({"event": ev})), auth.clone()).unwrap();
        assert_eq!(started["active"], json!(1));
        let who = core::api_action(&conn, std::path::Path::new("/tmp"), "whoami", &params(json!({})), auth.clone()).unwrap();
        assert_eq!(who["name"], json!("root"));
        // Unknown action rejected.
        let e = core::api_action(&conn, std::path::Path::new("/tmp"), "bogus", &params(json!({})), None).unwrap_err();
        assert_eq!(e.status, axum::http::StatusCode::BAD_REQUEST);
    }

    #[test]
    fn p10_site_stats_and_ratings_leaderboard() {
        let (_dir, conn) = store();
        let _ev = setup_event(&conn, 2);
        let stats = core::site_stats(&conn).unwrap();
        assert_eq!(stats["events"], json!(1));
        assert_eq!(stats["decks"], json!(4));
        assert_eq!(stats["players"], json!(5));
        assert_eq!(stats["verified"], json!(0));
        core::player_update(&conn, "alice", None, None, None, None, None, None, None, Some(true), None).unwrap();
        let stats2 = core::site_stats(&conn).unwrap();
        assert_eq!(stats2["verified"], json!(1), "verified player count: {stats2}");
        for (player, rating, updated) in [("alice", 1900, "2026-01-01"), ("alice", 1700, "2026-02-01"), ("bob", 1800, "2026-02-01"), ("carol", 1750, "2026-02-01")] {
            conn.execute(
                "INSERT INTO ratings(event, player, rating, format, updated, wins, losses) VALUES (?1, ?2, ?3, 'Composite', ?4, 3, 1)",
                rusqlite::params!["PDM 1.01", player, rating, updated],
            )
            .unwrap();
        }
        let lb = core::ratings_leaderboard(&conn, Some("Composite")).unwrap();
        let rows = lb["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 3, "latest rating per player: {lb}");
        assert_eq!(rows[0]["player"], json!("bob"), "leaderboard must rank highest rating first: {lb}");
        assert_eq!(rows[0]["rank"], json!(1));
        assert_eq!(rows[0]["rating"], json!(1800));
        assert_eq!(rows[1]["player"], json!("carol"));
        assert_eq!(rows[2]["player"], json!("alice"));
        assert_eq!(rows[2]["rating"], json!(1700), "stale alice rating must be ignored: {lb}");
        let empty = core::ratings_leaderboard(&conn, Some("Legacy")).unwrap();
        assert_eq!(empty["count"], json!(0));
    }

    #[test]
    fn p10_metagame_deck_mana_matchups_and_search() {
        let (_dir, conn) = store();
        let ev = setup_event(&conn, 2);
        conn.execute("UPDATE decks SET archetype='Aggro' WHERE playername IN ('alice','bob')", []).unwrap();
        conn.execute("UPDATE decks SET archetype='Control' WHERE playername IN ('carol','dave')", []).unwrap();
        let meta = core::event_metagame(&conn, &ev).unwrap();
        let archs = meta["archetypes"].as_array().unwrap();
        assert_eq!(archs.len(), 2);
        let aggro = archs.iter().find(|a| a["archetype"] == json!("Aggro")).unwrap();
        assert_eq!(aggro["players"], json!(2));
        assert_eq!(aggro["percent"], json!(50), "2 of 4 entries is 50%: {meta}");
        let evj = core::repr_event(&conn, &ev).unwrap();
        let alice_deck = evj["entries"].as_array().unwrap().iter()
            .find(|e| e["player"] == json!("alice"))
            .and_then(|e| e["deck"].as_i64()).unwrap();
        // 4x {X}{U}{U}{U} (cmc 3), 4x {B}{G} (2), 4x {1}{W}{W} (3), 3x {U} (1), 4x Swarmyard land.
        let mana = core::deck_mana_stats(&conn, alice_deck).unwrap();
        assert_eq!(mana["symbols"]["U"], json!(15), "blue symbols: {mana}");
        assert_eq!(mana["symbols"]["W"], json!(8), "white symbols: {mana}");
        assert_eq!(mana["symbols"]["B"], json!(4));
        assert_eq!(mana["symbols"]["G"], json!(4));
        assert_eq!(mana["total_symbols"], json!(31));
        assert_eq!(mana["spell_count"], json!(15));
        assert_eq!(mana["curve"][1], json!(3));
        assert_eq!(mana["curve"][2], json!(4));
        assert_eq!(mana["curve"][3], json!(8));
        assert_eq!(mana["avg_cmc"], json!(2.33), "35/15 = 2.33: {mana}");
        let search = core::deck_search(&conn, Some("alice"), None, None, None, None, None, 50).unwrap();
        assert_eq!(search["count"], json!(1));
        assert_eq!(search["decks"][0]["name"], json!("Fixture Deck"));
        assert_eq!(search["decks"][0]["played"], json!(1));
        let by_card = core::deck_search(&conn, None, Some("whir"), None, None, None, None, 50).unwrap();
        assert_eq!(by_card["count"], json!(4));
        let by_arch = core::deck_search(&conn, None, None, None, Some("Aggro"), None, None, 50).unwrap();
        assert_eq!(by_arch["count"], json!(2));
        let by_series = core::deck_search(&conn, None, None, Some("Modern"), None, Some("PDM"), None, 50).unwrap();
        assert_eq!(by_series["count"], json!(4));
        let none = core::deck_search(&conn, Some("nobody"), None, None, None, None, None, 50).unwrap();
        assert_eq!(none["count"], json!(0));
        // Matchups + profile summary before any pairings.
        assert!(core::deck_matchups(&conn, alice_deck).unwrap().is_empty());
        let sum = core::player_summary(&conn, "alice").unwrap();
        assert_eq!(sum["matches_played"], json!(0));
        assert_eq!(sum["favorite_format"]["name"], json!("Modern"));
        assert_eq!(sum["favorite_format"]["percent"], json!(100));
        assert_eq!(sum["favorite_series"]["name"], json!("PDM"));
        assert_eq!(sum["last_active"]["event"], json!("PDM 1.01"));
    }
}
