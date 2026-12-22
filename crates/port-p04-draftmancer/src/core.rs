//! Core storage, room/session model, fixtures and validation for P04 Draftmancer.

use anyhow::Result;
use std::fmt;
use crate::draft;
use port_core::{record_provenance, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const PORT_ID: &str = "p04-draftmancer";
pub const MIGRATION: (&str, &str) = ("0001_init", include_str!("../migrations/0001_init.sql"));
pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.jsonl");
pub const FIXTURE_CUSTOM_LIST: &str = include_str!("../fixtures/custom-card-list.json");
pub const FIXTURE_CUSTOM_TXT: &str = include_str!("../fixtures/custom-card-list.txt");
pub const FIXTURE_CUBE: &str = include_str!("../fixtures/cube-cobra.json");
pub const FIXTURE_LOG: &str = include_str!("../fixtures/draftmancer-log-v2.1.json");
pub const FIXTURE_MTGO: &str = include_str!("../fixtures/mtgo-log.txt");
pub const FIXTURE_JUMPSTART: &str = include_str!("../fixtures/jumpstart.json");

pub const BASIC_LAND_NAMES: [(&str, &str, i64); 5] = [
    ("W", "Plains", 104600),
    ("U", "Island", 104604),
    ("B", "Swamp", 104608),
    ("R", "Mountain", 104612),
    ("G", "Forest", 104616),
];

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(status: u16, code: &str, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.to_string(),
            message: message.into(),
        }
    }
    pub fn bad_request(code: &str, message: impl Into<String>) -> Self {
        Self::new(400, code, message)
    }
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(403, "forbidden", message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, "not_found", message)
    }
    pub fn conflict(code: &str, message: impl Into<String>) -> Self {
        Self::new(409, code, message)
    }
    pub fn to_value(&self) -> Value {
        json!({
            "object": "error",
            "code": self.code,
            "status": self.status,
            "message": self.message,
        })
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ApiError {}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e3779b97f4a7c15)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            ((self.next_u64() >> 16) as usize) % n
        }
    }
    pub fn shuffle<T>(&mut self, values: &mut [T]) {
        for i in (1..values.len()).rev() {
            let j = self.below(i + 1);
            values.swap(i, j);
        }
    }
}

#[derive(Debug, Clone)]
pub struct Card {
    pub id: String,
    pub oracle_id: String,
    pub name: String,
    pub set: String,
    pub collector_number: String,
    pub rarity: String,
    pub mana_cost: String,
    pub cmc: f64,
    pub colors: Vec<String>,
    pub type_line: String,
    pub subtypes: Vec<String>,
    pub power: Option<String>,
    pub toughness: Option<String>,
    pub oracle_text: String,
    pub rating: f64,
    pub mtgo_id: Option<i64>,
    pub arena_id: Option<i64>,
    pub is_custom: bool,
}

impl Card {
    pub fn from_json(value: &Value) -> Option<Card> {
        let id = value.get("id").and_then(Value::as_str)?.to_string();
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_string();
        let type_line = value
            .get("type")
            .or_else(|| value.get("type_line"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let colors = value
            .get("colors")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let subtypes = value
            .get("subtypes")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        Some(Card {
            oracle_id: value
                .get("oracle_id")
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_string(),
            name,
            set: value
                .get("set")
                .and_then(Value::as_str)
                .unwrap_or("custom")
                .to_string(),
            collector_number: value
                .get("collector_number")
                .and_then(|v| v.as_str().map(ToString::to_string).or_else(|| v.as_i64().map(|n| n.to_string())))
                .unwrap_or_else(|| "0".into()),
            rarity: value
                .get("rarity")
                .and_then(Value::as_str)
                .unwrap_or("common")
                .to_string(),
            mana_cost: value
                .get("mana_cost")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            cmc: value.get("cmc").and_then(Value::as_f64).unwrap_or(0.0),
            colors,
            type_line,
            subtypes,
            power: value
                .get("power")
                .and_then(|v| v.as_str().map(ToString::to_string)),
            toughness: value
                .get("toughness")
                .and_then(|v| v.as_str().map(ToString::to_string)),
            oracle_text: value
                .get("oracle_text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            rating: value.get("rating").and_then(Value::as_f64).unwrap_or(0.0),
            mtgo_id: value.get("mtgo_id").and_then(Value::as_i64),
            arena_id: value.get("arena_id").and_then(Value::as_i64),
            is_custom: value
                .get("is_custom")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            id,
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "oracle_id": self.oracle_id,
            "name": self.name,
            "mana_cost": self.mana_cost,
            "cmc": self.cmc,
            "colors": self.colors,
            "set": self.set,
            "collector_number": self.collector_number,
            "rarity": self.rarity,
            "type": self.type_line,
            "subtypes": self.subtypes,
            "power": self.power,
            "toughness": self.toughness,
            "oracle_text": self.oracle_text,
            "rating": self.rating,
            "mtgo_id": self.mtgo_id,
            "arena_id": self.arena_id,
            "is_custom": self.is_custom,
            "layout": "normal",
            "printed_names": {},
        })
    }
}

pub fn seed(conn: &Connection, data_dir: &Path) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if count == 0 {
        for line in FIXTURE_CARDS.lines().filter(|l| !l.trim().is_empty()) {
            let value: Value = serde_json::from_str(line)?;
            let card = Card::from_json(&value).ok_or_else(|| anyhow::anyhow!("bad card fixture"))?;
            conn.execute(
                "INSERT OR REPLACE INTO cards(id,name,oracle_id,set_code,collector_number,rarity,colors,data)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    card.id,
                    card.name,
                    card.oracle_id,
                    card.set,
                    card.collector_number,
                    card.rarity,
                    serde_json::to_string(&card.colors)?,
                    value.to_string()
                ],
            )?;
        }
        let fixtures: [(&str, &str); 7] = [
            ("embedded:fixtures/cards.jsonl", FIXTURE_CARDS),
            ("embedded:fixtures/custom-card-list.json", FIXTURE_CUSTOM_LIST),
            ("embedded:fixtures/custom-card-list.txt", FIXTURE_CUSTOM_TXT),
            ("embedded:fixtures/cube-cobra.json", FIXTURE_CUBE),
            ("embedded:fixtures/draftmancer-log-v2.1.json", FIXTURE_LOG),
            ("embedded:fixtures/mtgo-log.txt", FIXTURE_MTGO),
            ("embedded:fixtures/jumpstart.json", FIXTURE_JUMPSTART),
        ];
        for (source, content) in fixtures {
            let digest = sha256_hex(content.as_bytes());
            conn.execute(
                "INSERT INTO imports(source, sha256, bytes) VALUES (?1, ?2, ?3)",
                params![source, digest, content.len() as i64],
            )?;
            record_provenance(data_dir, source, &digest, content.len())?;
        }
        // Import the fixture v2.1 log into the local log store.
        let log_value: Value = serde_json::from_str(FIXTURE_LOG)?;
        let session = log_value
            .get("sessionID")
            .and_then(Value::as_str)
            .unwrap_or("fixture-session");
        let time = log_value.get("time").and_then(Value::as_i64).unwrap_or(0);
        let last_updated = log_value
            .get("lastUpdated")
            .and_then(Value::as_i64)
            .unwrap_or(time);
        conn.execute(
            "INSERT OR IGNORE INTO draft_logs(session_id,room_id,data,time,last_updated,imported_from)
             VALUES (?1,NULL,?2,?3,?4,?5)",
            params![
                session,
                FIXTURE_LOG.trim_end(),
                time,
                last_updated,
                "embedded:fixtures/draftmancer-log-v2.1.json"
            ],
        )?;
    }
    Ok(())
}

pub fn all_cards(conn: &Connection) -> ApiResult<Vec<Card>> {
    let mut stmt = conn
        .prepare("SELECT data FROM cards ORDER BY set_code, id")
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    let mut cards = Vec::new();
    for row in rows {
        let raw = row.map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        if let Ok(value) = serde_json::from_str::<Value>(&raw) {
            if let Some(card) = Card::from_json(&value) {
                cards.push(card);
            }
        }
    }
    Ok(cards)
}

pub fn known_sets(conn: &Connection) -> ApiResult<HashSet<String>> {
    Ok(all_cards(conn)?.into_iter().map(|c| c.set).collect())
}

pub fn card_lookup(conn: &Connection, custom_list: Option<&Value>) -> ApiResult<HashMap<String, Card>> {
    let mut map: HashMap<String, Card> = all_cards(conn)?.into_iter().map(|c| (c.id.clone(), c)).collect();
    if let Some(list) = custom_list {
        if let Some(customs) = list.get("customCards").and_then(Value::as_object) {
            for (id, value) in customs {
                if let Some(card) = Card::from_json(value) {
                    map.insert(id.clone(), card);
                }
            }
        }
    }
    Ok(map)
}

#[derive(Debug, Clone)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub owner_is_player: bool,
    pub is_public: bool,
    pub description: String,
    pub bots: i64,
    pub max_players: i64,
    pub boosters_per_player: i64,
    pub cards_per_booster: i64,
    pub max_timer: i64,
    pub tournament_timer: bool,
    pub review_timer: i64,
    pub hide_picks: bool,
    pub personal_logs: bool,
    pub allow_spectators: bool,
    pub randomize_seating: bool,
    pub disable_bot_suggestions: bool,
    pub team_draft: bool,
    pub draft_log_recipients: String,
    pub draft_log_unlock_timer: i64,
    pub distribution_mode: String,
    pub set_restriction: Vec<String>,
    pub custom_boosters: Vec<String>,
    pub custom_card_list: Option<Value>,
    pub use_custom_card_list: bool,
    pub drafting: bool,
    pub paused: bool,
    pub mode: Option<String>,
    pub state_json: Option<String>,
    pub draft_time: Option<i64>,
    pub last_takeover_request: i64,
}

fn row_to_room(row: &rusqlite::Row<'_>) -> rusqlite::Result<Room> {
    Ok(Room {
        id: row.get(0)?,
        name: row.get(1)?,
        owner: row.get(2)?,
        owner_is_player: row.get::<_, i64>(3)? != 0,
        is_public: row.get::<_, i64>(4)? != 0,
        description: row.get(5)?,
        bots: row.get(6)?,
        max_players: row.get(7)?,
        boosters_per_player: row.get(8)?,
        cards_per_booster: row.get(9)?,
        max_timer: row.get(10)?,
        tournament_timer: row.get::<_, i64>(11)? != 0,
        review_timer: row.get(12)?,
        hide_picks: row.get::<_, i64>(13)? != 0,
        personal_logs: row.get::<_, i64>(14)? != 0,
        allow_spectators: row.get::<_, i64>(15)? != 0,
        randomize_seating: row.get::<_, i64>(16)? != 0,
        disable_bot_suggestions: row.get::<_, i64>(17)? != 0,
        team_draft: row.get::<_, i64>(18)? != 0,
        draft_log_recipients: row.get(19)?,
        draft_log_unlock_timer: row.get(20)?,
        distribution_mode: row.get(21)?,
        set_restriction: serde_json::from_str(&row.get::<_, String>(22)?).unwrap_or_default(),
        custom_boosters: serde_json::from_str(&row.get::<_, String>(23)?).unwrap_or_default(),
        custom_card_list: row
            .get::<_, Option<String>>(24)?
            .and_then(|s| serde_json::from_str(&s).ok()),
        use_custom_card_list: row.get::<_, i64>(25)? != 0,
        drafting: row.get::<_, i64>(26)? != 0,
        paused: row.get::<_, i64>(27)? != 0,
        mode: row.get(28)?,
        state_json: row.get(29)?,
        draft_time: row.get(30)?,
        last_takeover_request: row.get(31)?,
    })
}

const ROOM_COLS: &str = "id,name,owner,owner_is_player,is_public,description,bots,max_players,boosters_per_player,cards_per_booster,max_timer,tournament_timer,review_timer,hide_picks,personal_logs,allow_spectators,randomize_seating,disable_bot_suggestions,team_draft,draft_log_recipients,draft_log_unlock_timer,distribution_mode,set_restriction,custom_boosters,custom_card_list,use_custom_card_list,drafting,paused,mode,state_json,draft_time,last_takeover_request";

pub fn load_room(conn: &Connection, room_id: &str) -> ApiResult<Room> {
    let sql = format!("SELECT {ROOM_COLS} FROM rooms WHERE id = ?1");
    conn.query_row(&sql, [room_id], row_to_room)
        .optional()
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("Room '{room_id}' not found.")))
}

pub fn list_rooms(conn: &Connection) -> ApiResult<Vec<Room>> {
    let sql = format!("SELECT {ROOM_COLS} FROM rooms ORDER BY created_at, id");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    let rows = stmt
        .query_map([], row_to_room)
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))
}

pub fn save_room_options(conn: &Connection, room: &Room) -> ApiResult<()> {
    conn.execute(
        "UPDATE rooms SET name=?2, owner_is_player=?3, is_public=?4, description=?5, bots=?6,
         max_players=?7, boosters_per_player=?8, cards_per_booster=?9, max_timer=?10,
         tournament_timer=?11, review_timer=?12, hide_picks=?13, personal_logs=?14,
         allow_spectators=?15, randomize_seating=?16, disable_bot_suggestions=?17,
         team_draft=?18, draft_log_recipients=?19, draft_log_unlock_timer=?20,
         distribution_mode=?21, set_restriction=?22, custom_boosters=?23,
         custom_card_list=?24, use_custom_card_list=?25, drafting=?26, paused=?27,
         mode=?28, state_json=?29, draft_time=?30, last_takeover_request=?31
         WHERE id=?1",
        params![
            room.id,
            room.name,
            room.owner_is_player as i64,
            room.is_public as i64,
            room.description,
            room.bots,
            room.max_players,
            room.boosters_per_player,
            room.cards_per_booster,
            room.max_timer,
            room.tournament_timer as i64,
            room.review_timer,
            room.hide_picks as i64,
            room.personal_logs as i64,
            room.allow_spectators as i64,
            room.randomize_seating as i64,
            room.disable_bot_suggestions as i64,
            room.team_draft as i64,
            room.draft_log_recipients,
            room.draft_log_unlock_timer,
            room.distribution_mode,
            serde_json::to_string(&room.set_restriction).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&room.custom_boosters).unwrap_or_else(|_| "[]".into()),
            room.custom_card_list.as_ref().map(Value::to_string),
            room.use_custom_card_list as i64,
            room.drafting as i64,
            room.paused as i64,
            room.mode,
            room.state_json,
            room.draft_time,
            room.last_takeover_request,
        ],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct Member {
    pub room_id: String,
    pub user_id: String,
    pub user_name: String,
    pub role: String,
    pub is_bot: bool,
    pub is_replaced: bool,
    pub is_disconnected: bool,
    pub connected: bool,
    pub seat: Option<i64>,
    pub ready_state: String,
    pub replace_at: Option<i64>,
    pub decklist: Option<String>,
}

fn row_to_member(row: &rusqlite::Row<'_>) -> rusqlite::Result<Member> {
    Ok(Member {
        room_id: row.get(0)?,
        user_id: row.get(1)?,
        user_name: row.get(2)?,
        role: row.get(3)?,
        is_bot: row.get::<_, i64>(4)? != 0,
        is_replaced: row.get::<_, i64>(5)? != 0,
        is_disconnected: row.get::<_, i64>(6)? != 0,
        connected: row.get::<_, i64>(7)? != 0,
        seat: row.get(8)?,
        ready_state: row.get(9)?,
        replace_at: row.get(10)?,
        decklist: row.get(11)?,
    })
}

pub fn members(conn: &Connection, room_id: &str) -> ApiResult<Vec<Member>> {
    let mut stmt = conn
        .prepare(
            "SELECT room_id,user_id,user_name,role,is_bot,is_replaced,is_disconnected,connected,seat,ready_state,replace_at,decklist
             FROM room_users WHERE room_id=?1 ORDER BY CASE WHEN seat IS NULL THEN 1 ELSE 0 END, seat, user_id",
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    let rows = stmt
        .query_map([room_id], row_to_member)
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))
}

pub fn players(conn: &Connection, room_id: &str) -> ApiResult<Vec<Member>> {
    Ok(members(conn, room_id)?
        .into_iter()
        .filter(|m| m.role == "player")
        .collect())
}

pub fn human_players(conn: &Connection, room_id: &str) -> ApiResult<Vec<Member>> {
    Ok(players(conn, room_id)?
        .into_iter()
        .filter(|m| !m.is_bot)
        .collect())
}

pub fn spectators(conn: &Connection, room_id: &str) -> ApiResult<Vec<Member>> {
    Ok(members(conn, room_id)?
        .into_iter()
        .filter(|m| m.role == "spectator")
        .collect())
}

pub fn member(conn: &Connection, room_id: &str, user_id: &str) -> ApiResult<Option<Member>> {
    let mut stmt = conn
        .prepare(
            "SELECT room_id,user_id,user_name,role,is_bot,is_replaced,is_disconnected,connected,seat,ready_state,replace_at,decklist
             FROM room_users WHERE room_id=?1 AND user_id=?2",
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    stmt.query_row(params![room_id, user_id], row_to_member)
        .optional()
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))
}

pub fn require_member(conn: &Connection, room_id: &str, user_id: &str) -> ApiResult<Member> {
    member(conn, room_id, user_id)?
        .ok_or_else(|| ApiError::not_found(format!("User '{user_id}' is not in room '{room_id}'.")))
}

pub fn log_event(conn: &Connection, room_id: &str, kind: &str, actor: Option<&str>, payload: &Value) {
    let _ = conn.execute(
        "INSERT INTO room_events(room_id,kind,actor,payload) VALUES (?1,?2,?3,?4)",
        params![room_id, kind, actor, payload.to_string()],
    );
}

pub fn events_for(conn: &Connection, room_id: &str, limit: Option<i64>) -> ApiResult<Vec<Value>> {
    let sql = if limit.is_some() {
        "SELECT id,kind,actor,payload,created_at FROM room_events WHERE room_id=?1 ORDER BY id DESC LIMIT ?2"
    } else {
        "SELECT id,kind,actor,payload,created_at FROM room_events WHERE room_id=?1 ORDER BY id"
    };
    let mut out = Vec::new();
    if let Some(limit) = limit {
        let mut stmt = conn
            .prepare(sql)
            .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        let rows = stmt
            .query_map(params![room_id, limit], event_row)
            .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        for row in rows {
            out.push(row.map_err(|e| ApiError::new(500, "db_error", e.to_string()))?);
        }
    } else {
        let mut stmt = conn
            .prepare(sql)
            .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        let rows = stmt
            .query_map([room_id], event_row)
            .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        for row in rows {
            out.push(row.map_err(|e| ApiError::new(500, "db_error", e.to_string()))?);
        }
    }
    Ok(out)
}

fn event_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let payload: String = row.get(3)?;
    Ok(json!({
        "id": row.get::<_, i64>(0)?,
        "kind": row.get::<_, String>(1)?,
        "actor": row.get::<_, Option<String>>(2)?,
        "payload": serde_json::from_str::<Value>(&payload).unwrap_or(Value::Null),
        "created_at": row.get::<_, i64>(4)?,
    }))
}

pub fn require_owner(room: &Room, actor: &str) -> ApiResult<()> {
    if room.owner != actor {
        return Err(ApiError::forbidden(format!(
            "Actor '{actor}' is not the session owner."
        )));
    }
    Ok(())
}

pub fn parse_id_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

pub fn parse_lands(raw: &str) -> HashMap<String, i64> {
    let mut map = HashMap::new();
    for part in raw.split(',') {
        let mut kv = part.splitn(2, ':');
        let k = kv.next().unwrap_or("").trim().to_uppercase();
        let v = kv.next().unwrap_or("0").trim().parse::<i64>().unwrap_or(0);
        if ["W", "U", "B", "R", "G"].contains(&k.as_str()) {
            map.insert(k, v);
        }
    }
    map
}

pub fn next_seat(conn: &Connection, room_id: &str) -> ApiResult<i64> {
    Ok(players(conn, room_id)?
        .into_iter()
        .filter_map(|m| m.seat)
        .max()
        .map(|s| s + 1)
        .unwrap_or(0))
}

pub fn resequence_seats(conn: &Connection, room_id: &str) -> ApiResult<()> {
    let mut list = players(conn, room_id)?;
    list.sort_by(|a, b| {
        a.is_bot
            .cmp(&b.is_bot)
            .then(a.seat.unwrap_or(i64::MAX).cmp(&b.seat.unwrap_or(i64::MAX)))
            .then(a.user_id.cmp(&b.user_id))
    });
    for (idx, m) in list.iter().enumerate() {
        conn.execute(
            "UPDATE room_users SET seat=?3 WHERE room_id=?1 AND user_id=?2",
            params![room_id, m.user_id, idx as i64],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    }
    Ok(())
}

pub fn sync_bot_rows(conn: &Connection, room_id: &str, bots: i64) -> ApiResult<()> {
    conn.execute(
        "DELETE FROM room_users WHERE room_id=?1 AND is_bot=1",
        [room_id],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    for i in 1..=bots {
        conn.execute(
            "INSERT INTO room_users(room_id,user_id,user_name,role,is_bot,connected,seat)
             VALUES (?1,?2,?3,'player',1,1,NULL)",
            params![room_id, format!("bot-{i}"), format!("Bot {i}")],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    }
    resequence_seats(conn, room_id)
}

pub fn validate_set_restriction(conn: &Connection, value: &Value) -> ApiResult<Vec<String>> {
    let sets = known_sets(conn)?;
    let arr = value
        .as_array()
        .ok_or_else(|| ApiError::bad_request("invalid_set_restriction", "setRestriction must be an array of set codes."))?;
    let mut out = Vec::new();
    for item in arr {
        let code = item
            .as_str()
            .ok_or_else(|| ApiError::bad_request("invalid_set_restriction", "setRestriction entries must be strings."))?
            .to_lowercase();
        if !sets.contains(&code) {
            return Err(ApiError::bad_request(
                "invalid_set_restriction",
                format!("Set {code} is not marked as primary."),
            ));
        }
        if !out.contains(&code) {
            out.push(code);
        }
    }
    if out.is_empty() {
        return Err(ApiError::bad_request(
            "invalid_set_restriction",
            "setRestriction must contain at least one primary set.",
        ));
    }
    Ok(out)
}

pub fn validate_custom_boosters(conn: &Connection, value: &Value) -> ApiResult<Vec<String>> {
    let sets = known_sets(conn)?;
    let arr = value
        .as_array()
        .ok_or_else(|| ApiError::bad_request("invalid_custom_boosters", "customBoosters must be an array of set codes."))?;
    let mut out = Vec::new();
    for item in arr {
        let code = item
            .as_str()
            .ok_or_else(|| ApiError::bad_request("invalid_custom_boosters", "customBoosters entries must be strings."))?
            .to_lowercase();
        if !code.is_empty() && !sets.contains(&code) {
            return Err(ApiError::bad_request(
                "invalid_custom_boosters",
                format!("Set {code} is not a valid primary set for a custom booster."),
            ));
        }
        out.push(code);
    }
    Ok(out)
}

fn as_bool(value: &Value, key: &str) -> ApiResult<bool> {
    value
        .as_bool()
        .ok_or_else(|| ApiError::bad_request("invalid_option", format!("'{key}' must be a boolean.")))
}
fn as_int(value: &Value, key: &str, min: i64) -> ApiResult<i64> {
    let n = value
        .as_i64()
        .ok_or_else(|| ApiError::bad_request("invalid_option", format!("'{key}' must be an integer.")))?;
    if n < min {
        return Err(ApiError::bad_request(
            "invalid_option",
            format!("'{key}' must be >= {min}."),
        ));
    }
    Ok(n)
}

pub fn apply_option(
    conn: &Connection,
    room: &mut Room,
    key: &str,
    value: &Value,
) -> ApiResult<()> {
    match key {
        "name" => {
            room.name = value
                .as_str()
                .ok_or_else(|| ApiError::bad_request("invalid_option", "'name' must be a string."))?
                .to_string();
        }
        "ownerIsPlayer" | "owner_is_player" => room.owner_is_player = as_bool(value, key)?,
        "isPublic" | "is_public" => room.is_public = as_bool(value, key)?,
        "description" => {
            room.description = value
                .as_str()
                .ok_or_else(|| ApiError::bad_request("invalid_option", "'description' must be a string."))?
                .to_string();
        }
        "bots" => {
            if room.drafting {
                return Err(ApiError::bad_request(
                    "already_drafting",
                    "Bots cannot be changed while drafting.",
                ));
            }
            room.bots = as_int(value, key, 0)?;
        }
        "maxPlayers" | "max_players" => room.max_players = as_int(value, key, 1)?,
        "boostersPerPlayer" | "boosters_per_player" => {
            let n = as_int(value, key, 1)?;
            room.boosters_per_player = n;
        }
        "cardsPerBooster" | "cards_per_booster" => room.cards_per_booster = as_int(value, key, 1)?,
        "maxTimer" | "max_timer" | "pick_timer" | "pickTimer" => room.max_timer = as_int(value, key, 0)?,
        "tournamentTimer" | "tournament_timer" => room.tournament_timer = as_bool(value, key)?,
        "reviewTimer" | "review_timer" => room.review_timer = as_int(value, key, 0)?,
        "hidePicks" | "hide_picks" => room.hide_picks = as_bool(value, key)?,
        "personalLogs" | "personal_logs" => room.personal_logs = as_bool(value, key)?,
        "allowSpectators" | "allow_spectators" => room.allow_spectators = as_bool(value, key)?,
        "randomizeSeatingOrder" | "randomize_seating" => room.randomize_seating = as_bool(value, key)?,
        "disableBotSuggestions" | "disable_bot_suggestions" => room.disable_bot_suggestions = as_bool(value, key)?,
        "teamDraft" | "team_draft" => {
            let v = as_bool(value, key)?;
            room.team_draft = v;
            if v {
                room.bots = 0;
            }
        }
        "draftLogRecipients" | "draft_log_recipients" => {
            let v = value
                .as_str()
                .ok_or_else(|| ApiError::bad_request("invalid_option", "draftLogRecipients must be a string."))?;
            if !["everyone", "delayed", "owner", "none"].contains(&v) {
                return Err(ApiError::bad_request(
                    "invalid_option",
                    "draftLogRecipients must be everyone, delayed, owner or none.",
                ));
            }
            room.draft_log_recipients = v.to_string();
        }
        "draftLogUnlockTimer" | "draft_log_unlock_timer" => {
            room.draft_log_unlock_timer = as_int(value, key, 0)?
        }
        "distributionMode" | "distribution_mode" => {
            let v = value
                .as_str()
                .ok_or_else(|| ApiError::bad_request("invalid_option", "distributionMode must be a string."))?;
            if !["regular", "shufflePlayerBoosters", "shuffleBoosterPool", "staggered"].contains(&v) {
                return Err(ApiError::bad_request(
                    "invalid_option",
                    "distributionMode must be regular, shufflePlayerBoosters, shuffleBoosterPool or staggered.",
                ));
            }
            room.distribution_mode = v.to_string();
        }
        "setRestriction" | "set_restriction" | "restriction" => {
            room.set_restriction = validate_set_restriction(conn, value)?;
        }
        "customBoosters" | "custom_boosters" => {
            room.custom_boosters = validate_custom_boosters(conn, value)?;
        }
        _ => {
            return Err(ApiError::bad_request(
                "unknown_option",
                format!("Unknown session option '{key}'."),
            ))
        }
    }
    Ok(())
}

pub fn update_options(conn: &Connection, room_id: &str, actor: &str, patch: &Value) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    require_owner(&room, actor)?;
    let obj = patch
        .as_object()
        .ok_or_else(|| ApiError::bad_request("bad_request", "options must be an object"))?;
    for (key, value) in obj {
        apply_option(conn, &mut room, key, value)?;
    }
    save_room_options(conn, &room)?;
    if obj.contains_key("bots") {
        sync_bot_rows(conn, room_id, room.bots)?;
    }
    log_event(conn, room_id, "session_options", Some(actor), patch);
    draft::room_info(conn, room_id, Some(actor))
}

pub fn create_room(conn: &Connection, input: &Value) -> ApiResult<Value> {
    let obj = input
        .as_object()
        .ok_or_else(|| ApiError::bad_request("bad_request", "room creation body must be an object"))?;
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if name.is_empty() {
        return Err(ApiError::bad_request("bad_request", "'name' is required."));
    }
    let owner = obj
        .get("owner")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if owner.is_empty() {
        return Err(ApiError::bad_request("bad_request", "'owner' is required."));
    }
    let id = match obj.get("id").and_then(Value::as_str) {
        Some(given) if !given.is_empty() => {
            if !given
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return Err(ApiError::bad_request(
                    "bad_request",
                    "room id may only contain letters, digits, '-' and '_'.",
                ));
            }
            given.to_string()
        }
        _ => {
            let mut n = 1;
            loop {
                let candidate = format!("room-{n}");
                let exists: Option<String> = conn
                    .query_row("SELECT id FROM rooms WHERE id=?1", [&candidate], |r| r.get(0))
                    .optional()
                    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
                if exists.is_none() {
                    break candidate;
                }
                n += 1;
            }
        }
    };
    let exists: Option<String> = conn
        .query_row("SELECT id FROM rooms WHERE id=?1", [&id], |r| r.get(0))
        .optional()
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    if exists.is_some() {
        return Err(ApiError::conflict("room_exists", format!("Room '{id}' already exists.")));
    }

    let mut room = Room {
        id: id.clone(),
        name,
        owner: owner.clone(),
        owner_is_player: true,
        is_public: false,
        description: String::new(),
        bots: 0,
        max_players: 8,
        boosters_per_player: 3,
        cards_per_booster: 15,
        max_timer: 75,
        tournament_timer: false,
        review_timer: 0,
        hide_picks: false,
        personal_logs: true,
        allow_spectators: false,
        randomize_seating: false,
        disable_bot_suggestions: false,
        team_draft: false,
        draft_log_recipients: "everyone".into(),
        draft_log_unlock_timer: 0,
        distribution_mode: "regular".into(),
        set_restriction: vec!["m21".into()],
        custom_boosters: Vec::new(),
        custom_card_list: None,
        use_custom_card_list: false,
        drafting: false,
        paused: false,
        mode: None,
        state_json: None,
        draft_time: None,
        last_takeover_request: 0,
    };
    for (key, value) in obj {
        if ["name", "owner", "id"].contains(&key.as_str()) {
            continue;
        }
        apply_option(conn, &mut room, key, value)?;
    }
    if room.custom_boosters.is_empty() {
        room.custom_boosters = vec![String::new(); room.boosters_per_player.max(0) as usize];
    }
    conn.execute(
        "INSERT INTO rooms(id,name,owner) VALUES (?1,?2,?3)",
        params![room.id, room.name, room.owner],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    save_room_options(conn, &room)?;
    if room.owner_is_player {
        conn.execute(
            "INSERT INTO room_users(room_id,user_id,user_name,role,is_bot,connected,seat)
             VALUES (?1,?2,?3,'player',0,1,0)",
            params![room.id, room.owner, room.owner],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    } else {
        conn.execute(
            "INSERT INTO room_users(room_id,user_id,user_name,role,is_bot,connected,seat)
             VALUES (?1,?2,?3,'owner',0,1,NULL)",
            params![room.id, room.owner, room.owner],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    }
    if room.bots > 0 {
        sync_bot_rows(conn, &room.id, room.bots)?;
    }
    log_event(conn, &room.id, "room_created", Some(&owner), &json!({"name": room.name}));
    draft::room_info(conn, &room.id, Some(&owner))
}

pub fn join_room(conn: &Connection, room_id: &str, input: &Value) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    let user = input
        .get("user")
        .or_else(|| input.get("userID"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if user.is_empty() {
        return Err(ApiError::bad_request("bad_request", "'user' is required."));
    }
    let role = input.get("role").and_then(Value::as_str).unwrap_or("player");
    if !["player", "spectator"].contains(&role) {
        return Err(ApiError::bad_request(
            "bad_request",
            "role must be 'player' or 'spectator'.",
        ));
    }
    if let Some(existing) = member(conn, room_id, &user)? {
        if existing.is_disconnected && existing.role == "player" {
            return draft::reconnect_user(conn, room_id, &user);
        }
        return draft::room_info(conn, room_id, Some(&user));
    }
    if role == "spectator" {
        if !room.allow_spectators {
            return Err(ApiError::forbidden("Spectators are not allowed in this room."));
        }
        conn.execute(
            "INSERT INTO room_users(room_id,user_id,user_name,role,is_bot,connected,seat)
             VALUES (?1,?2,?3,'spectator',0,1,NULL)",
            params![room_id, user, user],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        log_event(conn, room_id, "spectator_joined", Some(&user), &json!({"user": user}));
        return draft::room_info(conn, room_id, Some(&user));
    }
    if room.drafting {
        return Err(ApiError::conflict(
            "session_drafting",
            format!("This session ({room_id}) is currently drafting."),
        ));
    }
    let humans = human_players(conn, room_id)?;
    if humans.len() as i64 >= room.max_players {
        return Err(ApiError::conflict(
            "session_full",
            format!(
                "This session ({room_id}) is full ({}/{} players).",
                humans.len(),
                room.max_players
            ),
        ));
    }
    let seat = next_seat(conn, room_id)?;
    conn.execute(
        "INSERT INTO room_users(room_id,user_id,user_name,role,is_bot,connected,seat)
         VALUES (?1,?2,?3,'player',0,1,?4)",
        params![room_id, user, user, seat],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    log_event(conn, room_id, "user_joined", Some(&user), &json!({"user": user}));
    draft::room_info(conn, room_id, Some(&user))
}

pub fn leave_room(conn: &Connection, room_id: &str, user: &str) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    let m = require_member(conn, room_id, user)?;
    if m.role == "spectator" {
        conn.execute(
            "DELETE FROM room_users WHERE room_id=?1 AND user_id=?2",
            params![room_id, user],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        log_event(conn, room_id, "spectator_left", Some(user), &json!({"user": user}));
        return Ok(json!({"room": room_id, "left": user, "role": "spectator"}));
    }
    if room.drafting && m.role == "player" {
        return draft::disconnect_user(conn, room_id, user, 30);
    }
    conn.execute(
        "DELETE FROM room_users WHERE room_id=?1 AND user_id=?2",
        params![room_id, user],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    if room.owner == user {
        let next = human_players(conn, room_id)?
            .into_iter()
            .find(|p| !p.is_bot && p.role == "player");
        if let Some(next_owner) = next {
            conn.execute(
                "UPDATE rooms SET owner=?2 WHERE id=?1",
                params![room_id, next_owner.user_id],
            )
            .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
            log_event(
                conn,
                room_id,
                "session_owner",
                Some(user),
                &json!({"owner": next_owner.user_id}),
            );
        }
    }
    resequence_seats(conn, room_id)?;
    log_event(conn, room_id, "user_left", Some(user), &json!({"user": user}));
    Ok(json!({"room": room_id, "left": user}))
}

pub fn set_ready(conn: &Connection, room_id: &str, input: &Value) -> ApiResult<Value> {
    let _room = load_room(conn, room_id)?;
    let user = input.get("user").and_then(Value::as_str).unwrap_or("");
    let state = input.get("state").and_then(Value::as_str).unwrap_or("Ready");
    if !["Unknown", "Ready", "NotReady", "DontCare"].contains(&state) {
        return Err(ApiError::bad_request(
            "bad_request",
            "state must be Unknown, Ready, NotReady or DontCare.",
        ));
    }
    let _ = require_member(conn, room_id, user)?;
    conn.execute(
        "UPDATE room_users SET ready_state=?3 WHERE room_id=?1 AND user_id=?2",
        params![room_id, user, state],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    log_event(conn, room_id, "ready_state", Some(user), &json!({"user": user, "state": state}));
    Ok(json!({"room": room_id, "user": user, "state": state}))
}

pub fn ready_check(conn: &Connection, room_id: &str, actor: &str) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    require_owner(&room, actor)?;
    let players = players(conn, room_id)?;
    let mut states = Map::new();
    for p in &players {
        if !p.is_bot {
            states.insert(p.user_id.clone(), Value::String(p.ready_state.clone()));
        }
    }
    let all_ready = !states.is_empty() && states.values().all(|v| v.as_str() == Some("Ready"));
    log_event(conn, room_id, "ready_check", Some(actor), &json!({"states": states}));
    Ok(json!({
        "room": room_id,
        "ready_states": states,
        "all_ready": all_ready,
        "lobby_users": players.iter().filter(|p| !p.is_bot).map(|p| json!({
            "userID": p.user_id, "userName": p.user_name,
            "readyState": p.ready_state, "connected": p.connected
        })).collect::<Vec<_>>()
    }))
}

pub fn set_owner(conn: &Connection, room_id: &str, actor: &str, new_owner: &str) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    require_owner(&room, actor)?;
    if new_owner == room.owner {
        return Err(ApiError::bad_request("bad_request", "Already the owner."));
    }
    let target = require_member(conn, room_id, new_owner)?;
    if target.role != "player" {
        return Err(ApiError::bad_request(
            "bad_request",
            "New owner must be a player in the room.",
        ));
    }
    if !room.owner_is_player {
        let old_owner = room.owner.clone();
        conn.execute(
            "DELETE FROM room_users WHERE room_id=?1 AND user_id=?2",
            params![room_id, new_owner],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        let old_seat = next_seat(conn, room_id)?;
        conn.execute(
            "INSERT OR REPLACE INTO room_users(room_id,user_id,user_name,role,is_bot,connected,seat)
             VALUES (?1,?2,?3,'player',0,1,?4)",
            params![room_id, old_owner, old_owner, old_seat],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        resequence_seats(conn, room_id)?;
    }
    room.owner = new_owner.to_string();
    conn.execute(
        "UPDATE rooms SET owner=?2 WHERE id=?1",
        params![room_id, new_owner],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    log_event(
        conn,
        room_id,
        "session_owner",
        Some(actor),
        &json!({"owner": new_owner, "userName": target.user_name}),
    );
    draft::room_info(conn, room_id, Some(new_owner))
}

pub fn kick_player(conn: &Connection, room_id: &str, actor: &str, user: &str) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    require_owner(&room, actor)?;
    if user == room.owner {
        return Err(ApiError::bad_request(
            "cannot_remove_owner",
            "The owner cannot be removed from the session.",
        ));
    }
    let m = require_member(conn, room_id, user)?;
    if m.role == "spectator" {
        conn.execute(
            "DELETE FROM room_users WHERE room_id=?1 AND user_id=?2",
            params![room_id, user],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        log_event(conn, room_id, "user_removed", Some(actor), &json!({"user": user}));
    } else if room.drafting {
        conn.execute(
            "UPDATE room_users SET is_disconnected=1, is_replaced=1, connected=0, replace_at=?3
             WHERE room_id=?1 AND user_id=?2",
            params![room_id, user, now_ms()],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        if let Some(raw) = &room.state_json {
            if let Ok(mut state) = serde_json::from_str::<Value>(raw) {
                if state["players"].get(user).is_some() {
                    state["players"][user]["replaced"] = json!(true);
                    room.state_json = Some(state.to_string());
                    save_room_options(conn, &room)?;
                }
            }
        }
        log_event(
            conn,
            room_id,
            "seat_taken_over",
            Some(actor),
            &json!({"user": user, "replaced": true}),
        );
        draft::run_bot_chains_for_room(conn, room_id)?;
    } else {
        conn.execute(
            "DELETE FROM room_users WHERE room_id=?1 AND user_id=?2",
            params![room_id, user],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        resequence_seats(conn, room_id)?;
        log_event(conn, room_id, "user_removed", Some(actor), &json!({"user": user}));
    }
    draft::room_info(conn, room_id, Some(actor))
}

pub fn set_seating(conn: &Connection, room_id: &str, actor: &str, order: &[String]) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    require_owner(&room, actor)?;
    if room.drafting {
        return Err(ApiError::bad_request(
            "already_drafting",
            "Seating cannot be changed while drafting.",
        ));
    }
    let humans: Vec<String> = human_players(conn, room_id)?
        .into_iter()
        .map(|m| m.user_id)
        .collect();
    let mut sorted_given = order.to_vec();
    let mut sorted_humans = humans.clone();
    sorted_given.sort();
    sorted_humans.sort();
    sorted_given.dedup();
    if sorted_given != sorted_humans {
        return Err(ApiError::bad_request(
            "invalid_seating",
            "Seating order must list every human player exactly once.",
        ));
    }
    for (idx, uid) in order.iter().enumerate() {
        conn.execute(
            "UPDATE room_users SET seat=?3 WHERE room_id=?1 AND user_id=?2",
            params![room_id, uid, idx as i64],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    }
    resequence_seats(conn, room_id)?;
    log_event(conn, room_id, "seating", Some(actor), &json!({"order": order}));
    draft::room_info(conn, room_id, Some(actor))
}

pub fn randomize_seating(conn: &Connection, room_id: &str, actor: &str, seed: Option<u64>) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    require_owner(&room, actor)?;
    if room.drafting {
        return Err(ApiError::bad_request(
            "already_drafting",
            "Seating cannot be changed while drafting.",
        ));
    }
    let mut order: Vec<String> = human_players(conn, room_id)?
        .into_iter()
        .map(|m| m.user_id)
        .collect();
    order.sort();
    let mut rng = Rng::new(seed.unwrap_or_else(|| now_ms() as u64));
    rng.shuffle(&mut order);
    let info = set_seating(conn, room_id, actor, &order)?;
    log_event(conn, room_id, "seating_randomized", Some(actor), &json!({"order": order}));
    Ok(info)
}

pub fn parse_human_json_patch(patch: &Value) -> Value {
    patch.clone()
}
