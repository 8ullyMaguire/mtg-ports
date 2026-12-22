//! SQLite storage plus authored-fixture seeding for port-p24-mtg-analysis-suite.

use crate::core::{
    canonical_name, deck_expanded_names, parse_deck_fixture, parse_decklist, shuffle_names,
    slugify, validate_export_snapshot, validate_room_code, validate_username, ActionOutcome,
    ActionRequest, Catalog, DeckCard, DeckFixture, ExportSnapshot, LogEntry, ParsedDeck, RoomError,
    RoomKind, RoomState, CResult, ATTRIBUTION, CARDS_SCHEMA, DECKS_SCHEMA, EXPORT_SCHEMA,
};
use anyhow::{anyhow, bail, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const PORT_ID: &str = "p24-mtg-analysis-suite";
pub const MIGRATION: (&str, &str) = (
    "0001_init",
    include_str!("../migrations/0001_init.sql"),
);
pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.json");
pub const FIXTURE_DECKS: &str = include_str!("../fixtures/decks.json");
pub const FIXTURE_SAMPLE_DECK: &str = include_str!("../fixtures/sample-deck.txt");
pub const FIXTURE_LOCAL_IMAGE: &str = include_str!("../fixtures/local-card.svg");
pub const NOTICE_TEXT: &str = include_str!("../NOTICE.md");

fn db_err(e: rusqlite::Error) -> RoomError {
    RoomError::BadRequest(format!("database error: {e}"))
}

fn anyhow_to_room(e: impl Into<anyhow::Error>) -> RoomError {
    RoomError::BadRequest(e.into().to_string())
}

pub struct Store {
    pub conn: Connection,
    pub data_dir: PathBuf,
    pub catalog: Catalog,
}

impl Store {
    pub fn open(data_dir: &Path) -> Result<Self> {
        let conn = open_db(data_dir, &[MIGRATION])?;
        let catalog = Catalog::parse(FIXTURE_CARDS).context("parse embedded cards fixture")?;
        let images_dir = data_dir.join("images");
        fs::create_dir_all(&images_dir)
            .with_context(|| format!("create images dir {}", images_dir.display()))?;
        let _ = fs::set_permissions(&images_dir, fs::Permissions::from_mode(0o700));
        let store = Store {
            conn,
            data_dir: data_dir.to_path_buf(),
            catalog,
        };
        store.seed_if_empty()?;
        Ok(store)
    }

    fn seed_if_empty(&self) -> Result<()> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0))?;
        if count > 0 {
            return Ok(());
        }
        let fixture = parse_deck_fixture(FIXTURE_DECKS)?;
        let tx = self.conn.unchecked_transaction()?;
        for deck in &fixture.decks {
            let raw_text = fixture_deck_text(deck);
            let parsed = parse_decklist(&raw_text, Some(&self.catalog))?;
            let cards_json = serde_json::to_string(&parsed)?;
            let sha = sha256_hex(raw_text.as_bytes());
            tx.execute(
                "INSERT INTO decks(user_id, name, cards_json, raw_text, source, sha256)
                 VALUES (NULL, ?1, ?2, ?3, ?4, ?5)",
                params![
                    deck.name.trim(),
                    cards_json,
                    raw_text,
                    "embedded:fixtures/decks.json",
                    sha
                ],
            )?;
        }
        tx.commit()?;
        record_provenance(
            &self.data_dir,
            "embedded:fixtures/cards.json",
            &sha256_hex(FIXTURE_CARDS.as_bytes()),
            FIXTURE_CARDS.len(),
        )?;
        record_provenance(
            &self.data_dir,
            "embedded:fixtures/decks.json",
            &sha256_hex(FIXTURE_DECKS.as_bytes()),
            FIXTURE_DECKS.len(),
        )?;
        Ok(())
    }

    pub fn read_provenance(&self) -> Vec<Value> {
        let path = self.data_dir.join("provenance.jsonl");
        let Ok(text) = fs::read_to_string(path) else {
            return Vec::new();
        };
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect()
    }

    pub fn counts(&self) -> CResult<Value> {
        let count = |sql: &str| -> CResult<i64> {
            self.conn
                .query_row(sql, [], |r| r.get(0))
                .map_err(db_err)
        };
        Ok(json!({
            "users": count("SELECT COUNT(*) FROM users")?,
            "sessions": count("SELECT COUNT(*) FROM sessions")?,
            "decks": count("SELECT COUNT(*) FROM decks")?,
            "rooms": count("SELECT COUNT(*) FROM rooms")?,
            "events": count("SELECT COUNT(*) FROM room_events")?,
            "images": count("SELECT COUNT(*) FROM images")?,
            "cards": self.catalog.cards.len(),
            "sets": self.catalog.sets().len(),
            "fixture_cards_sha256": sha256_hex(FIXTURE_CARDS.as_bytes()),
            "fixture_decks_sha256": sha256_hex(FIXTURE_DECKS.as_bytes()),
            "fixture_sample_deck_sha256": sha256_hex(FIXTURE_SAMPLE_DECK.as_bytes()),
            "fixture_local_image_sha256": sha256_hex(FIXTURE_LOCAL_IMAGE.as_bytes())
        }))
    }

    // -----------------------------------------------------------------------
    // Decks
    // -----------------------------------------------------------------------

    pub fn parse_and_insert_deck(
        &self,
        user_id: Option<i64>,
        name: Option<&str>,
        raw_text: &str,
        source: &str,
    ) -> CResult<(i64, ParsedDeck, String)> {
        if let Some(uid) = user_id {
            self.require_user_id(uid)?;
        }
        let parsed = parse_decklist(raw_text, Some(&self.catalog)).map_err(anyhow_to_room)?;
        let name = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .ok_or_else(|| RoomError::BadRequest("deck `name` is required".into()))?
            .to_string();
        let cards_json = serde_json::to_string(&parsed).map_err(anyhow_to_room)?;
        let sha = sha256_hex(raw_text.as_bytes());
        self.conn
            .execute(
                "INSERT INTO decks(user_id, name, cards_json, raw_text, source, sha256)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![user_id, name, cards_json, raw_text, source, sha],
            )
            .map_err(db_err)?;
        let id = self.conn.last_insert_rowid();
        record_provenance(&self.data_dir, source, &sha, raw_text.len()).map_err(anyhow_to_room)?;
        Ok((id, parsed, sha))
    }

    pub fn parse_deck_text(&self, raw_text: &str) -> CResult<ParsedDeck> {
        parse_decklist(raw_text, Some(&self.catalog)).map_err(anyhow_to_room)
    }

    fn deck_row_to_value(&self, row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
        let id: i64 = row.get(0)?;
        let user_id: Option<i64> = row.get(1)?;
        let username: Option<String> = row.get(2)?;
        let name: String = row.get(3)?;
        let cards_json: String = row.get(4)?;
        let raw_text: String = row.get(5)?;
        let source: String = row.get(6)?;
        let sha256: String = row.get(7)?;
        let shuffle_seed: Option<i64> = row.get(8)?;
        let shuffled_order_json: Option<String> = row.get(9)?;
        let created_at: String = row.get(10)?;
        let parsed: ParsedDeck = serde_json::from_str(&cards_json).unwrap_or(ParsedDeck {
            cards: Vec::new(),
            unresolved: Vec::new(),
            total_cards: 0,
            main_count: 0,
            sideboard_count: 0,
            commander_count: 0,
        });
        let shuffled_order = shuffled_order_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or(Value::Null);
        Ok(json!({
            "object": "deck",
            "id": id,
            "user_id": user_id,
            "user": username,
            "name": name,
            "source": source,
            "sha256": sha256,
            "cards": parsed.cards,
            "unresolved": parsed.unresolved,
            "total_cards": parsed.total_cards,
            "main_count": parsed.main_count,
            "sideboard_count": parsed.sideboard_count,
            "commander_count": parsed.commander_count,
            "raw_text": raw_text,
            "shuffle_seed": shuffle_seed,
            "shuffled_order": shuffled_order,
            "created_at": created_at
        }))
    }

    pub fn decks(&self, username: Option<&str>) -> CResult<Value> {
        let mut out = Vec::new();
        if let Some(uname) = username.map(str::trim).filter(|u| !u.is_empty()) {
            let uid: Option<i64> = self
                .conn
                .query_row(
                    "SELECT id FROM users WHERE username = ?1",
                    [uname],
                    |r| r.get(0),
                )
                .optional()
                .map_err(db_err)?;
            let uid = uid.ok_or_else(|| RoomError::UserNotFound(format!("user `{uname}` not found")))?;
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT d.id, d.user_id, u.username, d.name, d.cards_json, d.raw_text, d.source,
                            d.sha256, d.shuffle_seed, d.shuffled_order_json, d.created_at
                     FROM decks d LEFT JOIN users u ON u.id = d.user_id
                     WHERE d.user_id = ?1 ORDER BY d.id",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map([uid], |row| self.deck_row_to_value(row))
                .map_err(db_err)?;
            for row in rows {
                out.push(row.map_err(db_err)?);
            }
            Ok(json!({"object": "decks", "user": uname, "total": out.len(), "decks": out}))
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT d.id, d.user_id, u.username, d.name, d.cards_json, d.raw_text, d.source,
                            d.sha256, d.shuffle_seed, d.shuffled_order_json, d.created_at
                     FROM decks d LEFT JOIN users u ON u.id = d.user_id
                     ORDER BY d.id",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map([], |row| self.deck_row_to_value(row))
                .map_err(db_err)?;
            for row in rows {
                out.push(row.map_err(db_err)?);
            }
            Ok(json!({"object": "decks", "total": out.len(), "decks": out}))
        }
    }

    pub fn deck_detail(&self, id: i64) -> CResult<Value> {
        self.conn
            .query_row(
                "SELECT d.id, d.user_id, u.username, d.name, d.cards_json, d.raw_text, d.source,
                        d.sha256, d.shuffle_seed, d.shuffled_order_json, d.created_at
                 FROM decks d LEFT JOIN users u ON u.id = d.user_id WHERE d.id = ?1",
                [id],
                |row| self.deck_row_to_value(row),
            )
            .optional()
            .map_err(db_err)?
            .ok_or_else(|| RoomError::UserNotFound(format!("deck {id} not found")))
    }

    pub fn deck_parsed(&self, id: i64) -> CResult<ParsedDeck> {
        let cards_json: Option<String> = self
            .conn
            .query_row(
                "SELECT cards_json FROM decks WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        let raw = cards_json.ok_or_else(|| RoomError::UserNotFound(format!("deck {id} not found")))?;
        serde_json::from_str(&raw).map_err(anyhow_to_room)
    }

    pub fn delete_deck(&self, id: i64) -> CResult<Value> {
        let affected = self
            .conn
            .execute("DELETE FROM decks WHERE id = ?1", [id])
            .map_err(db_err)?;
        if affected == 0 {
            return Err(RoomError::UserNotFound(format!("deck {id} not found")));
        }
        Ok(json!({"object": "deck_deleted", "id": id, "deleted": affected}))
    }

    pub fn shuffle_deck(&self, id: i64, seed: u64) -> CResult<Value> {
        let parsed = self.deck_parsed(id)?;
        let names = deck_expanded_names(&parsed.cards);
        if names.is_empty() {
            return Err(RoomError::BadRequest("deck has no cards to shuffle".into()));
        }
        let order = shuffle_names(&names, seed);
        let order_json = serde_json::to_string(&order).map_err(anyhow_to_room)?;
        self.conn
            .execute(
                "UPDATE decks SET shuffle_seed = ?1, shuffled_order_json = ?2 WHERE id = ?3",
                params![seed as i64, order_json, id],
            )
            .map_err(db_err)?;
        Ok(json!({
            "object": "deck_shuffle",
            "deck_id": id,
            "seed": seed,
            "count": order.len(),
            "order": order,
            "shuffle_seed": seed
        }))
    }

    // -----------------------------------------------------------------------
    // Users / sessions
    // -----------------------------------------------------------------------

    fn require_user_id(&self, id: i64) -> CResult<()> {
        let exists: Option<i64> = self
            .conn
            .query_row("SELECT id FROM users WHERE id = ?1", [id], |r| r.get(0))
            .optional()
            .map_err(db_err)?;
        if exists.is_some() {
            Ok(())
        } else {
            Err(RoomError::UserNotFound(format!("user {id} not found")))
        }
    }

    pub fn register_user(&self, username: &str, password: &str) -> CResult<Value> {
        let username = validate_username(username)?;
        if password.is_empty() || password.len() > 128 {
            return Err(RoomError::BadRequest(
                "password must be 1..=128 characters".into(),
            ));
        }
        let exists: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM users WHERE username = ?1",
                [&username],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        if exists.is_some() {
            return Err(RoomError::UserExists);
        }
        let salt = crate::core::user_salt(&username);
        let password_hash = crate::core::hash_secret(password, &salt);
        self.conn
            .execute(
                "INSERT INTO users(username, password_hash, salt) VALUES (?1, ?2, ?3)",
                params![username, password_hash, salt],
            )
            .map_err(db_err)?;
        let id = self.conn.last_insert_rowid();
        let token = crate::core::session_token(&username, &password_hash);
        self.conn
            .execute(
                "INSERT OR REPLACE INTO sessions(token, user_id) VALUES (?1, ?2)",
                params![token, id],
            )
            .map_err(db_err)?;
        Ok(json!({
            "object": "user",
            "id": id,
            "username": username,
            "token": token,
            "authenticated": true
        }))
    }

    pub fn authenticate_user(&self, username: &str, password: &str) -> CResult<Value> {
        let username = username.trim();
        if username.is_empty() {
            return Err(RoomError::MissingUserId);
        }
        let row: Option<(i64, String, String, String)> = self
            .conn
            .query_row(
                "SELECT id, username, password_hash, salt FROM users WHERE username = ?1",
                [username],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(db_err)?;
        let Some((id, uname, hash, salt)) = row else {
            return Err(RoomError::UserNotFound(format!(
                "user `{username}` not found"
            )));
        };
        let got = crate::core::hash_secret(password, &salt);
        if got != hash {
            return Err(RoomError::InvalidPass);
        }
        let token = crate::core::session_token(&uname, &hash);
        self.conn
            .execute(
                "INSERT OR REPLACE INTO sessions(token, user_id) VALUES (?1, ?2)",
                params![token, id],
            )
            .map_err(db_err)?;
        Ok(json!({
            "object": "user",
            "id": id,
            "username": uname,
            "token": token,
            "authenticated": true
        }))
    }

    pub fn user_id_by_username(&self, username: &str) -> CResult<i64> {
        let username = username.trim();
        let row: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM users WHERE username = ?1",
                [username],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        row.ok_or_else(|| RoomError::UserNotFound(format!("user `{username}` not found")))
    }

    pub fn user_by_token(&self, token: &str) -> CResult<Value> {
        let token = token.trim();
        if token.is_empty() {
            return Err(RoomError::InvalidPass);
        }
        let row: Option<(i64, String, String)> = self
            .conn
            .query_row(
                "SELECT u.id, u.username, u.created_at
                 FROM sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.token = ?1",
                [token],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(db_err)?;
        let (id, username, created_at) =
            row.ok_or_else(|| RoomError::InvalidPass)?;
        Ok(json!({
            "object": "session",
            "authenticated": true,
            "id": id,
            "username": username,
            "created_at": created_at
        }))
    }

    // -----------------------------------------------------------------------
    // Rooms and shared protocol
    // -----------------------------------------------------------------------

    pub fn create_room(
        &self,
        code: &str,
        name: Option<&str>,
        kind: &str,
        password: Option<&str>,
        max_seats: Option<usize>,
        starting_life: Option<i64>,
        self_play: bool,
        creator_user_id: &str,
        creator_name: Option<&str>,
    ) -> CResult<Value> {
        let kind_parsed = RoomKind::parse(kind)?;
        let mut room = RoomState::new(
            code,
            name,
            kind_parsed,
            password,
            max_seats,
            starting_life,
            self_play,
        )?;
        let existing: Option<String> = self
            .conn
            .query_row(
                "SELECT code FROM rooms WHERE code = ?1",
                [&room.code],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        if existing.is_some() {
            return Err(RoomError::RoomExists);
        }
        let (join, mut events) = room.join(
            creator_user_id,
            creator_name,
            Some(room.starting_life as i64),
            Some(1),
            false,
            password,
        )?;
        let _ = join;
        if self_play {
            let (_, mirror_event) = room.add_self_play_mirror()?;
            events.push(mirror_event);
        }
        let state_json = serde_json::to_string(&room).map_err(anyhow_to_room)?;
        self.conn
            .execute(
                "INSERT INTO rooms(code, name, kind, password_hash, password_salt, max_seats,
                                   starting_life, self_play, turn_seat, round, reset_count,
                                   log_seq, state_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    room.code,
                    room.name,
                    room.kind.as_str(),
                    room.password_hash,
                    room.password_salt,
                    room.max_seats as i64,
                    room.starting_life as i64,
                    room.self_play as i64,
                    room.turn_seat as i64,
                    room.round,
                    room.reset_count,
                    room.log_seq,
                    state_json
                ],
            )
            .map_err(db_err)?;
        for event in &events {
            self.insert_event(&room.code, event)?;
        }
        let mut value = room.to_json();
        value["object"] = json!("room_created");
        value["events"] = serde_json::to_value(&events).map_err(anyhow_to_room)?;
        Ok(value)
    }

    pub fn get_room(&self, code: &str) -> CResult<RoomState> {
        let code = validate_room_code(code)?;
        let state_json: Option<String> = self
            .conn
            .query_row(
                "SELECT state_json FROM rooms WHERE code = ?1",
                [&code],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        let raw = state_json.ok_or(RoomError::RoomNotFound)?;
        serde_json::from_str(&raw).map_err(anyhow_to_room)
    }

    fn insert_event(&self, code: &str, event: &LogEntry) -> CResult<()> {
        let payload_json = serde_json::to_string(&event.payload).map_err(anyhow_to_room)?;
        self.conn
            .execute(
                "INSERT OR IGNORE INTO room_events(room_code, seq, actor_seat, kind, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    code,
                    event.seq,
                    event.actor_seat.map(|s| s as i64),
                    event.kind,
                    payload_json
                ],
            )
            .map_err(db_err)?;
        Ok(())
    }

    fn save_room(&self, room: &RoomState, events: &[LogEntry]) -> CResult<()> {
        let state_json = serde_json::to_string(room).map_err(anyhow_to_room)?;
        self.conn
            .execute(
                "UPDATE rooms SET name = ?1, kind = ?2, password_hash = ?3, password_salt = ?4,
                    max_seats = ?5, starting_life = ?6, self_play = ?7, turn_seat = ?8, round = ?9,
                    reset_count = ?10, log_seq = ?11, state_json = ?12, updated_at = datetime('now')
                 WHERE code = ?13",
                params![
                    room.name,
                    room.kind.as_str(),
                    room.password_hash,
                    room.password_salt,
                    room.max_seats as i64,
                    room.starting_life as i64,
                    room.self_play as i64,
                    room.turn_seat as i64,
                    room.round,
                    room.reset_count,
                    room.log_seq,
                    state_json,
                    room.code
                ],
            )
            .map_err(db_err)?;
        for event in events {
            self.insert_event(&room.code, event)?;
        }
        Ok(())
    }

    pub fn rooms(&self) -> CResult<Value> {
        let mut stmt = self
            .conn
            .prepare("SELECT state_json FROM rooms ORDER BY created_at, code")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(db_err)?;
        let mut rooms = Vec::new();
        for row in rows {
            let raw = row.map_err(db_err)?;
            let room: RoomState = serde_json::from_str(&raw).map_err(anyhow_to_room)?;
            rooms.push(room.lobby_json());
        }
        Ok(json!({
            "object": "rooms",
            "total": rooms.len(),
            "rooms": rooms,
            "games": rooms
        }))
    }

    pub fn join_room(
        &self,
        code: &str,
        user_id: &str,
        name: Option<&str>,
        life: Option<i64>,
        seat: Option<usize>,
        spectator: bool,
        password: Option<&str>,
    ) -> CResult<Value> {
        let mut room = self.get_room(code)?;
        let (joined, events) = room.join(user_id, name, life, seat, spectator, password)?;
        self.save_room(&room, &events)?;
        Ok(json!({
            "object": "join_room_success",
            "room_code": room.code,
            "roomId": room.code,
            "seat": joined.seat,
            "spectator": joined.spectator,
            "reconnect": joined.reconnect,
            "users": room.users_senseis(Some(user_id.trim())),
            "room": room.to_json(),
            "events": serde_json::to_value(&events).map_err(anyhow_to_room)?
        }))
    }

    pub fn leave_room(
        &self,
        code: &str,
        user_id: Option<&str>,
        seat: Option<usize>,
    ) -> CResult<Value> {
        let mut room = self.get_room(code)?;
        let (left, events) = room.leave(user_id, seat)?;
        self.save_room(&room, &events)?;
        Ok(json!({
            "object": "leave_room_success",
            "room_code": room.code,
            "left": left,
            "users": room.users_senseis(None),
            "room": room.to_json(),
            "events": serde_json::to_value(&events).map_err(anyhow_to_room)?
        }))
    }

    pub fn room_action(&self, code: &str, body: &Value) -> CResult<Value> {
        let mut room = self.get_room(code)?;
        let mut req = ActionRequest::from_value(body)?;
        let normalized = req.action.trim().to_ascii_uppercase().replace([' ', '-'], "_");
        if matches!(
            normalized.as_str(),
            "LOAD_DECK" | "START_DECK" | "DEAL_DECK"
        ) {
            if req.deck_cards.is_none() {
                let deck_id = req.deck_id.ok_or_else(|| {
                    RoomError::BadRequest("LOAD_DECK requires `deck_id` or `deck_cards`".into())
                })?;
                let parsed = self.deck_parsed(deck_id)?;
                req.deck_cards = Some(parsed.cards);
            }
        }
        let outcome: ActionOutcome = room.apply_action(&req)?;
        self.save_room(&room, &outcome.events)?;
        Ok(json!({
            "object": "action_result",
            "room_code": room.code,
            "action": normalized,
            "room": room.to_json(),
            "detail": outcome.detail,
            "events": serde_json::to_value(&outcome.events).map_err(anyhow_to_room)?,
            "users": room.users_senseis(None)
        }))
    }

    pub fn room_events(&self, code: &str, after: i64) -> CResult<Vec<Value>> {
        let code = self.get_room(code)?.code;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT seq, actor_seat, kind, payload_json, created_at
                 FROM room_events WHERE room_code = ?1 AND seq > ?2 ORDER BY seq",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![code, after], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .map_err(db_err)?;
        let mut events = Vec::new();
        for row in rows {
            let (seq, actor, kind, payload_json, created_at) = row.map_err(db_err)?;
            let payload: Value = serde_json::from_str(&payload_json).unwrap_or(Value::Null);
            events.push(json!({
                "seq": seq,
                "actor_seat": actor,
                "kind": kind,
                "payload": payload,
                "created_at": created_at
            }));
        }
        Ok(events)
    }

    pub fn room_log(&self, code: &str, after: i64) -> CResult<Value> {
        let events = self.room_events(code, after)?;
        let total = events.len();
        Ok(json!({
            "object": "room_log",
            "room_code": code.trim().to_ascii_uppercase(),
            "after": after,
            "total": total,
            "entries": events,
            "events": events
        }))
    }

    pub fn room_history(&self, code: &str) -> CResult<Value> {
        let room = self.get_room(code)?;
        let events = self.room_events(&room.code, 0)?;
        let chats = events
            .iter()
            .filter(|e| e["kind"] == "chat")
            .count();
        let resets = events
            .iter()
            .filter(|e| e["kind"] == "game_reset")
            .count();
        Ok(json!({
            "object": "room_history",
            "room_code": room.code,
            "kind": room.kind.as_str(),
            "name": room.name,
            "round": room.round,
            "reset_count": room.reset_count,
            "total": events.len(),
            "chats": chats,
            "resets": resets,
            "events": events
        }))
    }

    pub fn delete_room(&self, code: &str) -> CResult<Value> {
        let room = self.get_room(code)?;
        let events: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM room_events WHERE room_code = ?1",
                [&room.code],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        let affected = self
            .conn
            .execute("DELETE FROM rooms WHERE code = ?1", [&room.code])
            .map_err(db_err)?;
        if affected == 0 {
            return Err(RoomError::RoomNotFound);
        }
        Ok(json!({
            "object": "room_deleted",
            "code": room.code,
            "deleted": affected,
            "events_removed": events
        }))
    }

    // -----------------------------------------------------------------------
    // Local card images
    // -----------------------------------------------------------------------

    pub fn import_image_bytes(
        &self,
        bytes: &[u8],
        original_name: &str,
        name: &str,
        source: &str,
    ) -> CResult<Value> {
        let name = name.trim();
        if name.is_empty() {
            return Err(RoomError::BadRequest("image `name` is required".into()));
        }
        if name.len() > 100 {
            return Err(RoomError::BadRequest(
                "image name must be at most 100 characters".into(),
            ));
        }
        if bytes.is_empty() {
            return Err(RoomError::BadRequest("image file is empty".into()));
        }
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(RoomError::BadRequest(
                "image file must be at most 4 MiB".into(),
            ));
        }
        let ext = Path::new(original_name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .filter(|e| matches!(e.as_str(), "svg" | "png" | "jpg" | "jpeg" | "webp" | "gif"))
            .unwrap_or_else(|| {
                if original_name.ends_with(".svg") {
                    "svg".to_string()
                } else {
                    "bin".to_string()
                }
            });
        if ext == "bin" {
            return Err(RoomError::BadRequest(
                "local card image must have extension svg|png|jpg|jpeg|webp|gif".into(),
            ));
        }
        let slug = slugify(name);
        let filename = format!("{slug}.{ext}");
        let rel_path = format!("images/{filename}");
        let dest = self.data_dir.join(&rel_path);
        fs::write(&dest, bytes).map_err(|e| RoomError::BadRequest(format!("write image: {e}")))?;
        let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o600));
        let sha = sha256_hex(bytes);
        let key = canonical_name(name);
        let old_path: Option<String> = self
            .conn
            .query_row(
                "SELECT path FROM images WHERE name = ?1",
                [&key],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        if let Some(old) = old_path {
            if old != rel_path {
                let _ = fs::remove_file(self.data_dir.join(old));
            }
        }
        self.conn
            .execute(
                "INSERT OR REPLACE INTO images(name, path, sha256, bytes, source)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![key, rel_path, sha, bytes.len() as i64, source],
            )
            .map_err(db_err)?;
        record_provenance(&self.data_dir, source, &sha, bytes.len()).map_err(anyhow_to_room)?;
        Ok(json!({
            "object": "image",
            "name": name,
            "card": key,
            "slug": slug,
            "path": rel_path,
            "sha256": sha,
            "bytes": bytes.len(),
            "source": source,
            "image_url": format!("/api/images/{slug}"),
            "local_source": true,
            "remote_fetch": false
        }))
    }

    pub fn import_image_file(&self, path: &Path, name: &str, source: Option<&str>) -> CResult<Value> {
        let bytes = fs::read(path)
            .map_err(|e| RoomError::BadRequest(format!("read {}: {e}", path.display())))?;
        let original = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image.bin");
        let source = source
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("file:{}", path.display()));
        self.import_image_bytes(&bytes, original, name, &source)
    }

    pub fn images(&self) -> CResult<Value> {
        let mut stmt = self
            .conn
            .prepare("SELECT name, path, sha256, bytes, source, imported_at FROM images ORDER BY name")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(db_err)?;
        let mut images = Vec::new();
        for row in rows {
            let (name, path, sha256, bytes, source, imported_at) = row.map_err(db_err)?;
            let slug = slugify(&name);
            images.push(json!({
                "name": name,
                "slug": slug,
                "path": path,
                "sha256": sha256,
                "bytes": bytes,
                "source": source,
                "image_url": format!("/api/images/{slug}"),
                "imported_at": imported_at
            }));
        }
        Ok(json!({
            "object": "images",
            "total": images.len(),
            "images": images,
            "source_mode": "local-only",
            "remote_fetch": false,
            "images_dir": self.data_dir.join("images").display().to_string()
        }))
    }

    pub fn image_for(&self, name_or_slug: &str) -> Option<(String, Vec<u8>, Value)> {
        let wanted_slug = slugify(name_or_slug);
        let wanted_canon = canonical_name(name_or_slug);
        let mut stmt = self
            .conn
            .prepare("SELECT name, path, sha256, bytes, source FROM images")
            .ok()?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .ok()?;
        for row in rows.flatten() {
            let (name, path, sha256, bytes, source) = row;
            if slugify(&name) == wanted_slug || canonical_name(&name) == wanted_canon {
                let full = self.data_dir.join(&path);
                let data = fs::read(&full).ok()?;
                let mime = mime_for_path(&path).to_string();
                let meta = json!({
                    "object": "image",
                    "name": name,
                    "slug": slugify(&name),
                    "path": path,
                    "sha256": sha256,
                    "bytes": bytes,
                    "source": source,
                    "image_url": format!("/api/images/{}", slugify(&name)),
                    "local_source": true,
                    "remote_fetch": false
                });
                return Some((mime, data, meta));
            }
        }
        None
    }

    pub fn image_url_for_card(&self, card_name: &str) -> Option<String> {
        self.image_for(card_name)
            .map(|(_, _, meta)| format!("/api/images/{}", slugify(card_name)))
    }

    // -----------------------------------------------------------------------
    // Export / import
    // -----------------------------------------------------------------------

    pub fn export_snapshot(&self) -> Result<Value> {
        let mut users = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT id, username, password_hash, salt, created_at FROM users ORDER BY id")?;
            let rows = stmt.query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "username": r.get::<_, String>(1)?,
                    "password_hash": r.get::<_, String>(2)?,
                    "salt": r.get::<_, String>(3)?,
                    "created_at": r.get::<_, String>(4)?
                }))
            })?;
            for row in rows {
                users.push(row?);
            }
        }
        let mut decks = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, user_id, name, cards_json, raw_text, source, sha256,
                        shuffle_seed, shuffled_order_json, created_at FROM decks ORDER BY id",
            )?;
            let rows = stmt.query_map([], |r| {
                let cards_json: String = r.get(3)?;
                let cards: Value = serde_json::from_str(&cards_json).unwrap_or(Value::Null);
                let order_json: Option<String> = r.get(8)?;
                let order: Value = order_json
                    .as_deref()
                    .and_then(|s| serde_json::from_str(s).ok())
                    .unwrap_or(Value::Null);
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "user_id": r.get::<_, Option<i64>>(1)?,
                    "name": r.get::<_, String>(2)?,
                    "cards": cards,
                    "raw_text": r.get::<_, String>(4)?,
                    "source": r.get::<_, String>(5)?,
                    "sha256": r.get::<_, String>(6)?,
                    "shuffle_seed": r.get::<_, Option<i64>>(7)?,
                    "shuffled_order": order,
                    "created_at": r.get::<_, String>(9)?
                }))
            })?;
            for row in rows {
                decks.push(row?);
            }
        }
        let mut rooms = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT code, state_json, created_at, updated_at FROM rooms ORDER BY created_at, code")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                let (code, state_json, created_at, updated_at) = row?;
                let state: Value = serde_json::from_str(&state_json).unwrap_or(Value::Null);
                let events = self.room_events(&code, 0).map_err(|e| anyhow!(e.to_string()))?;
                rooms.push(json!({
                    "code": code,
                    "state": state,
                    "events": events,
                    "created_at": created_at,
                    "updated_at": updated_at
                }));
            }
        }
        let mut images = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT name, path, sha256, bytes, source, imported_at FROM images ORDER BY name")?;
            let rows = stmt.query_map([], |r| {
                Ok(json!({
                    "name": r.get::<_, String>(0)?,
                    "path": r.get::<_, String>(1)?,
                    "sha256": r.get::<_, String>(2)?,
                    "bytes": r.get::<_, i64>(3)?,
                    "source": r.get::<_, String>(4)?,
                    "imported_at": r.get::<_, String>(5)?
                }))
            })?;
            for row in rows {
                images.push(row?);
            }
        }
        Ok(json!({
            "schema": EXPORT_SCHEMA,
            "attribution": ATTRIBUTION,
            "users": users,
            "decks": decks,
            "rooms": rooms,
            "images": images
        }))
    }

    pub fn export_file(&self, path: &Path) -> Result<Value> {
        let snapshot = self.export_snapshot()?;
        let text = serde_json::to_string_pretty(&snapshot)?;
        fs::write(path, text.as_bytes()).with_context(|| format!("write {}", path.display()))?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        Ok(json!({
            "object": "export",
            "file": path.display().to_string(),
            "bytes": text.len(),
            "sha256": sha256_hex(text.as_bytes()),
            "exported": {
                "users": snapshot["users"].as_array().map(|a| a.len()).unwrap_or(0),
                "decks": snapshot["decks"].as_array().map(|a| a.len()).unwrap_or(0),
                "rooms": snapshot["rooms"].as_array().map(|a| a.len()).unwrap_or(0),
                "images": snapshot["images"].as_array().map(|a| a.len()).unwrap_or(0)
            }
        }))
    }

    pub fn import_snapshot(&self, raw: &str, source: &str) -> Result<Value> {
        let snapshot: ExportSnapshot = validate_export_snapshot(raw)?;
        let tx = self.conn.unchecked_transaction()?;
        let mut users_count = 0usize;
        for user in &snapshot.users {
            let username = user
                .get("username")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("imported user is missing username"))?;
            let password_hash = user
                .get("password_hash")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("imported user `{username}` is missing password_hash"))?;
            let salt = user
                .get("salt")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("imported user `{username}` is missing salt"))?;
            let created_at = user
                .get("created_at")
                .and_then(|v| v.as_str())
                .unwrap_or("1970-01-01 00:00:00");
            let id = user.get("id").and_then(|v| v.as_i64());
            if let Some(uid) = id {
                tx.execute(
                    "INSERT INTO users(id, username, password_hash, salt, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(username) DO UPDATE SET password_hash=excluded.password_hash,
                        salt=excluded.salt",
                    params![uid, username, password_hash, salt, created_at],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO users(username, password_hash, salt, created_at)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(username) DO UPDATE SET password_hash=excluded.password_hash,
                        salt=excluded.salt",
                    params![username, password_hash, salt, created_at],
                )?;
            }
            users_count += 1;
        }
        let mut decks_count = 0usize;
        for deck in &snapshot.decks {
            let name = deck
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("imported deck is missing name"))?;
            let raw_text = deck
                .get("raw_text")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("imported deck `{name}` is missing raw_text"))?;
            let cards_json = serde_json::to_string(
                deck.get("cards").unwrap_or(&Value::Null),
            )?;
            let source_field = deck.get("source").and_then(|v| v.as_str()).unwrap_or("import");
            let sha256 = deck
                .get("sha256")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| sha256_hex(raw_text.as_bytes()));
            let user_id = deck.get("user_id").and_then(|v| v.as_i64());
            let created_at = deck
                .get("created_at")
                .and_then(|v| v.as_str())
                .unwrap_or("1970-01-01 00:00:00");
            let shuffle_seed = deck.get("shuffle_seed").and_then(|v| v.as_i64());
            let order_json = deck
                .get("shuffled_order")
                .filter(|v| !v.is_null())
                .map(|v| serde_json::to_string(v))
                .transpose()?;
            if let Some(id) = deck.get("id").and_then(|v| v.as_i64()) {
                tx.execute(
                    "INSERT OR REPLACE INTO decks(id, user_id, name, cards_json, raw_text, source,
                        sha256, shuffle_seed, shuffled_order_json, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        id,
                        user_id,
                        name,
                        cards_json,
                        raw_text,
                        source_field,
                        sha256,
                        shuffle_seed,
                        order_json,
                        created_at
                    ],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO decks(user_id, name, cards_json, raw_text, source, sha256,
                        shuffle_seed, shuffled_order_json, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        user_id,
                        name,
                        cards_json,
                        raw_text,
                        source_field,
                        sha256,
                        shuffle_seed,
                        order_json,
                        created_at
                    ],
                )?;
            }
            decks_count += 1;
        }
        let mut rooms_count = 0usize;
        let mut events_count = 0usize;
        for room in &snapshot.rooms {
            let state = room
                .get("state")
                .ok_or_else(|| anyhow!("imported room is missing state"))?;
            let parsed: RoomState = serde_json::from_value(state.clone())
                .map_err(|e| anyhow!("imported room state invalid: {e}"))?;
            let state_json = serde_json::to_string(&parsed)?;
            let created_at = room
                .get("created_at")
                .and_then(|v| v.as_str())
                .unwrap_or("1970-01-01 00:00:00");
            let updated_at = room
                .get("updated_at")
                .and_then(|v| v.as_str())
                .unwrap_or("1970-01-01 00:00:00");
            tx.execute(
                "INSERT OR REPLACE INTO rooms(code, name, kind, password_hash, password_salt,
                    max_seats, starting_life, self_play, turn_seat, round, reset_count, log_seq,
                    state_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    parsed.code,
                    parsed.name,
                    parsed.kind.as_str(),
                    parsed.password_hash,
                    parsed.password_salt,
                    parsed.max_seats as i64,
                    parsed.starting_life as i64,
                    parsed.self_play as i64,
                    parsed.turn_seat as i64,
                    parsed.round,
                    parsed.reset_count,
                    parsed.log_seq,
                    state_json,
                    created_at,
                    updated_at
                ],
            )?;
            if let Some(events) = room.get("events").and_then(|v| v.as_array()) {
                for event in events {
                    let seq = event.get("seq").and_then(|v| v.as_i64()).unwrap_or(0);
                    let actor = event.get("actor_seat").and_then(|v| v.as_i64());
                    let kind = event
                        .get("kind")
                        .and_then(|v| v.as_str())
                        .unwrap_or("event");
                    let payload = event.get("payload").cloned().unwrap_or(Value::Null);
                    let payload_json = serde_json::to_string(&payload)?;
                    let created = event
                        .get("created_at")
                        .and_then(|v| v.as_str())
                        .unwrap_or("1970-01-01 00:00:00");
                    let inserted = tx.execute(
                        "INSERT OR IGNORE INTO room_events(room_code, seq, actor_seat, kind,
                            payload_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![parsed.code, seq, actor, kind, payload_json, created],
                    )?;
                    events_count += inserted;
                }
            }
            rooms_count += 1;
        }
        let mut images_count = 0usize;
        for image in &snapshot.images {
            let name = image
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("imported image is missing name"))?;
            let path = image
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let sha256 = image.get("sha256").and_then(|v| v.as_str()).unwrap_or("");
            let bytes = image.get("bytes").and_then(|v| v.as_i64()).unwrap_or(0);
            let source_field = image.get("source").and_then(|v| v.as_str()).unwrap_or("import");
            let imported_at = image
                .get("imported_at")
                .and_then(|v| v.as_str())
                .unwrap_or("1970-01-01 00:00:00");
            if !path.is_empty() {
                tx.execute(
                    "INSERT OR REPLACE INTO images(name, path, sha256, bytes, source, imported_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![name, path, sha256, bytes, source_field, imported_at],
                )?;
            }
            images_count += 1;
        }
        tx.commit()?;
        let sha = sha256_hex(raw.as_bytes());
        record_provenance(&self.data_dir, source, &sha, raw.len())?;
        Ok(json!({
            "object": "import",
            "source": source,
            "sha256": sha,
            "bytes": raw.len(),
            "imported": {
                "users": users_count,
                "decks": decks_count,
                "rooms": rooms_count,
                "room_events": events_count,
                "images": images_count
            }
        }))
    }
}

fn fixture_deck_text(deck: &crate::core::FixtureDeck) -> String {
    let mut out = String::new();
    for card in &deck.cards {
        out.push_str(&format!("{} {}\n", card.qty, card.name));
    }
    out
}

pub fn mime_for_path(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
