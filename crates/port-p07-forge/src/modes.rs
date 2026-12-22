//! Game-mode operations for P07: duels, puzzles, tutorials, gauntlets,
//! planar conquest, variants, AI/deckbuilding, limited, replay and net rooms.

use crate::fixtures::{card_by_id, cards, find_card, find_in_array, Rng};
use crate::rules::{
    ai_choose_action, card_rating_for_draft, pack_card_ids, GameState,
};
use crate::store::{
    add_gold, card_summary, evaluate_achievements, get_gold, log_game, next_id, resolve_card_id,
    stat_add, stat_get, ApiError, ApiResult,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;
use port_core::{record_provenance, sha256_hex};

// ---------------------------------------------------------------------------
// Duel scenarios
// ---------------------------------------------------------------------------

pub fn duel_run(conn: &Connection, scenario_id: &str, seed: Option<u64>) -> ApiResult<Value> {
    let scenarios = crate::fixtures::scenarios();
    let scenario = find_in_array(&scenarios, "scenarios", "id", scenario_id)
        .ok_or_else(|| ApiError::not_found(format!("scenario {scenario_id} not found")))?
        .clone();
    let seed = seed.unwrap_or(1);
    let mut game = GameState::from_definition(&scenario, seed)
        .map_err(|e| ApiError::bad(format!("scenario setup failed: {e}")))?;
    let id = next_id(conn, "duel_runs", "duel")?;
    log_game(
        conn,
        "duel",
        &id,
        "start",
        None,
        &json!({"scenario": scenario_id, "seed": seed, "players": game.players.iter().map(|p| p.name.clone()).collect::<Vec<_>>()}),
    )?;
    let actions = scenario
        .get("actions")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut results = Vec::new();
    for (idx, action) in actions.iter().enumerate() {
        let effect = game
            .apply(action)
            .map_err(|e| ApiError::bad(format!("action {} failed: {e}", idx + 1)))?;
        log_game(
            conn,
            "duel",
            &id,
            "action",
            None,
            &json!({"index": idx + 1, "action": action, "effect": effect}),
        )?;
        results.push(effect);
    }
    let expected_match = scenario
        .get("expected")
        .map(|exp| game.matches_expected(exp))
        .unwrap_or(true);
    let winner = game.winner;
    let summary = game.summary();
    conn.execute(
        "INSERT INTO duel_runs(id, scenario_id, seed, winner, state) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, scenario_id, seed, winner.map(|w| w as i64), summary.to_string()],
    )?;
    let mut gold = get_gold(conn)?;
    let mut gold_reward = 0i64;
    if winner == Some(0) {
        gold_reward = scenario.get("gold_reward").and_then(|v| v.as_i64()).unwrap_or(0);
        if gold_reward > 0 {
            gold = add_gold(conn, gold_reward)?;
        }
        stat_add(conn, "duels_won", 1)?;
    }
    log_game(
        conn,
        "duel",
        &id,
        "end",
        None,
        &json!({"winner": winner, "expected_match": expected_match, "gold_reward": gold_reward}),
    )?;
    let achievements = evaluate_achievements(conn)?;
    if !achievements.is_empty() {
        gold = get_gold(conn)?;
    }
    Ok(json!({
        "duel_id": id,
        "scenario_id": scenario_id,
        "seed": seed,
        "winner": winner,
        "winner_name": summary.get("winner_name").cloned().unwrap_or(Value::Null),
        "expected_match": expected_match,
        "gold_reward": gold_reward,
        "gold": gold,
        "achievements_unlocked": achievements,
        "actions": results,
        "state": summary,
    }))
}

// ---------------------------------------------------------------------------
// Puzzle mode
// ---------------------------------------------------------------------------

fn puzzle_fixture(id: &str) -> ApiResult<Value> {
    let puzzles = crate::fixtures::puzzles();
    find_in_array(&puzzles, "puzzles", "id", id)
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("puzzle {id} not found")))
}

pub fn puzzle_list(conn: &Connection) -> ApiResult<Value> {
    let puzzles = crate::fixtures::puzzles();
    let mut out = Vec::new();
    if let Some(list) = puzzles.get("puzzles").and_then(|v| v.as_array()) {
        for p in list {
            let id = p.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let solved: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM puzzle_attempts WHERE puzzle_id = ?1 AND solved = 1 LIMIT 1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            let attempts: i64 = conn.query_row(
                "SELECT COUNT(*) FROM puzzle_attempts WHERE puzzle_id = ?1",
                params![id],
                |r| r.get(0),
            )?;
            out.push(json!({
                "id": id,
                "title": p.get("title"),
                "description": p.get("description"),
                "objective": p.get("objective"),
                "reward_gold": p.get("reward_gold"),
                "solved": solved.is_some(),
                "attempts": attempts,
            }));
        }
    }
    Ok(json!({"puzzles": out, "count": out.len()}))
}

pub fn puzzle_show(conn: &Connection, id: &str) -> ApiResult<Value> {
    let mut puzzle = puzzle_fixture(id)?;
    let attempts: i64 = conn.query_row(
        "SELECT COUNT(*) FROM puzzle_attempts WHERE puzzle_id = ?1",
        params![id],
        |r| r.get(0),
    )?;
    let solved: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM puzzle_attempts WHERE puzzle_id = ?1 AND solved = 1 LIMIT 1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    let solution_ref = puzzle.get("solution_actions").cloned().unwrap_or(json!([]));
    if let Some(obj) = puzzle.as_object_mut() {
        obj.insert("solved".into(), json!(solved.is_some()));
        obj.insert("attempts".into(), json!(attempts));
        obj.insert("solution_reference".into(), solution_ref);
    }
    Ok(puzzle)
}

pub fn puzzle_check(conn: &Connection, id: &str, actions_value: &Value) -> ApiResult<Value> {
    let puzzle = puzzle_fixture(id)?;
    let actions = actions_value
        .as_array()
        .cloned()
        .ok_or_else(|| ApiError::bad("actions must be a JSON array of action objects"))?;
    let mut game = GameState::from_definition(&puzzle, 0)
        .map_err(|e| ApiError::bad(format!("puzzle setup failed: {e}")))?;
    let mut legal = true;
    let mut error: Option<String> = None;
    let mut effects = Vec::new();
    for action in &actions {
        match game.apply(action) {
            Ok(effect) => effects.push(effect),
            Err(e) => {
                legal = false;
                error = Some(e.to_string());
                break;
            }
        }
    }
    let objective_met = if legal {
        let objective = puzzle.get("objective").cloned().unwrap_or(json!({}));
        game.objective_met(&objective)
            .map_err(|e| ApiError::bad(format!("puzzle objective: {e}")))?
    } else {
        false
    };
    let solved = legal && objective_met;
    let previously_solved: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM puzzle_attempts WHERE puzzle_id = ?1 AND solved = 1 LIMIT 1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    let result = json!({
        "puzzle_id": id,
        "solved": solved,
        "legal": legal,
        "objective_met": objective_met,
        "error": error,
        "effects": effects,
    });
    conn.execute(
        "INSERT INTO puzzle_attempts(puzzle_id, solved, actions, result) VALUES (?1, ?2, ?3, ?4)",
        params![id, if solved { 1 } else { 0 }, actions_value.to_string(), result.to_string()],
    )?;
    log_game(
        conn,
        "puzzle",
        id,
        if solved { "puzzle_solve" } else { "puzzle_attempt" },
        None,
        &json!({"actions": actions_value, "solved": solved, "legal": legal, "error": error}),
    )?;
    let mut reward_gold = 0i64;
    let mut achievements = Vec::new();
    if solved && previously_solved.is_none() {
        reward_gold = puzzle.get("reward_gold").and_then(|v| v.as_i64()).unwrap_or(0);
        if reward_gold > 0 {
            add_gold(conn, reward_gold)?;
        }
        stat_add(conn, "puzzles_solved", 1)?;
        achievements = evaluate_achievements(conn)?;
    }
    let mut out = result;
    if let Some(obj) = out.as_object_mut() {
        obj.insert("reward_gold".into(), json!(reward_gold));
        obj.insert("gold".into(), json!(get_gold(conn)?));
        obj.insert("achievements_unlocked".into(), json!(achievements));
        obj.insert("state".into(), game.summary());
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Tutorial campaigns / scripted lessons
// ---------------------------------------------------------------------------

fn tutorial_fixture(id: &str) -> ApiResult<Value> {
    let tutorials = crate::fixtures::tutorials();
    find_in_array(&tutorials, "lessons", "id", id)
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("tutorial {id} not found")))
}

pub fn tutorial_list(conn: &Connection) -> ApiResult<Value> {
    let tutorials = crate::fixtures::tutorials();
    let mut out = Vec::new();
    if let Some(list) = tutorials.get("lessons").and_then(|v| v.as_array()) {
        for lesson in list {
            let id = lesson.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let row = conn
                .query_row(
                    "SELECT step, completed FROM tutorial_progress WHERE lesson_id = ?1",
                    params![id],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
                )
                .optional()?;
            let (step, completed) = row.unwrap_or((0, 0));
            out.push(json!({
                "id": id,
                "title": lesson.get("title"),
                "description": lesson.get("description"),
                "steps": lesson.get("steps").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0),
                "reward_gold": lesson.get("reward_gold"),
                "step": step,
                "completed": completed != 0,
            }));
        }
    }
    Ok(json!({"lessons": out, "count": out.len()}))
}

pub fn tutorial_show(conn: &Connection, id: &str) -> ApiResult<Value> {
    let mut lesson = tutorial_fixture(id)?;
    let row = conn
        .query_row(
            "SELECT step, completed, started_at, updated_at FROM tutorial_progress WHERE lesson_id = ?1",
            params![id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    let (step, completed, started_at, updated_at) = match row {
        Some((s, c, sa, ua)) => (s, c != 0, Some(sa), Some(ua)),
        None => (0, false, None, None),
    };
    if let Some(obj) = lesson.as_object_mut() {
        obj.insert("progress".into(), json!({"step": step, "completed": completed, "started_at": started_at, "updated_at": updated_at}));
    }
    Ok(lesson)
}

pub fn tutorial_start(conn: &Connection, id: &str) -> ApiResult<Value> {
    let _ = tutorial_fixture(id)?;
    conn.execute(
        "INSERT OR IGNORE INTO tutorial_progress(lesson_id, step, completed) VALUES (?1, 0, 0)",
        params![id],
    )?;
    log_game(conn, "tutorial", id, "start", None, &json!({"lesson": id}))?;
    tutorial_show(conn, id)
}

fn card_name_canonical(key: &str) -> String {
    find_card(key)
        .map(|c| c.name.to_lowercase())
        .unwrap_or_else(|| key.trim().to_lowercase())
}

fn action_matches(action: &Value, expected: &Value) -> bool {
    let a_op = action.get("op").and_then(|v| v.as_str()).unwrap_or("");
    let e_op = expected.get("op").and_then(|v| v.as_str()).unwrap_or("");
    if a_op != e_op {
        return false;
    }
    if let Some(e_card) = expected.get("card").and_then(|v| v.as_str()) {
        let a_card = action.get("card").and_then(|v| v.as_str()).unwrap_or("");
        if card_name_canonical(a_card) != card_name_canonical(e_card) {
            return false;
        }
    }
    if let Some(e_target) = expected.get("target") {
        if action.get("target") != Some(e_target) {
            return false;
        }
    }
    true
}

pub fn tutorial_step(conn: &Connection, id: &str, action: &Value) -> ApiResult<Value> {
    let lesson = tutorial_fixture(id)?;
    let row = conn
        .query_row(
            "SELECT step, completed FROM tutorial_progress WHERE lesson_id = ?1",
            params![id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()?;
    let (step, completed) = row.ok_or_else(|| ApiError::bad("tutorial not started"))?;
    if completed != 0 {
        return Err(ApiError::conflict("tutorial already completed"));
    }
    let steps = lesson
        .get("steps")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let step_idx = step as usize;
    if step_idx >= steps.len() {
        return Err(ApiError::conflict("tutorial has no remaining steps"));
    }
    let expected = steps[step_idx].get("expect").cloned().unwrap_or(json!({}));
    if !action_matches(action, &expected) {
        return Err(ApiError::new(
            400,
            "unexpected_action",
            format!("expected action {expected}, got {action}"),
        ));
    }
    let next_step = step + 1;
    let done = next_step as usize >= steps.len();
    conn.execute(
        "UPDATE tutorial_progress SET step = ?1, completed = ?2, updated_at = datetime('now') WHERE lesson_id = ?3",
        params![next_step, if done { 1 } else { 0 }, id],
    )?;
    log_game(
        conn,
        "tutorial",
        id,
        "step",
        None,
        &json!({"lesson": id, "step": step_idx + 1, "action": action, "completed": done}),
    )?;
    let mut reward_gold = 0i64;
    let mut achievements = Vec::new();
    if done {
        reward_gold = lesson.get("reward_gold").and_then(|v| v.as_i64()).unwrap_or(0);
        if reward_gold > 0 {
            add_gold(conn, reward_gold)?;
        }
        stat_add(conn, "tutorials_completed", 1)?;
        achievements = evaluate_achievements(conn)?;
    }
    Ok(json!({
        "lesson_id": id,
        "matched": true,
        "step": next_step,
        "next_step": next_step,
        "steps_total": steps.len(),
        "completed": done,
        "reward_gold": reward_gold,
        "gold": get_gold(conn)?,
        "achievements_unlocked": achievements,
    }))
}

// ---------------------------------------------------------------------------
// Gauntlet + trophy progression
// ---------------------------------------------------------------------------

fn gauntlet_fixture(id: &str) -> ApiResult<Value> {
    let gauntlets = crate::fixtures::gauntlets();
    find_in_array(&gauntlets, "gauntlets", "id", id)
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("gauntlet {id} not found")))
}

pub fn gauntlet_list() -> ApiResult<Value> {
    let gauntlets = crate::fixtures::gauntlets();
    let mut out = Vec::new();
    if let Some(list) = gauntlets.get("gauntlets").and_then(|v| v.as_array()) {
        for g in list {
            out.push(json!({
                "id": g.get("id"),
                "name": g.get("name"),
                "format": g.get("format"),
                "rounds": g.get("rounds"),
                "description": g.get("description"),
                "trophy": g.get("trophy"),
            }));
        }
    }
    Ok(json!({"gauntlets": out, "count": out.len()}))
}

pub fn gauntlet_show(id: &str) -> ApiResult<Value> {
    gauntlet_fixture(id)
}

struct GauntletRun {
    id: String,
    gauntlet_id: String,
    status: String,
    round: i64,
    wins: i64,
    losses: i64,
    trophy: i64,
    seed: i64,
    created_at: String,
    updated_at: String,
}

fn fetch_gauntlet_run(conn: &Connection, id: &str) -> ApiResult<GauntletRun> {
    conn.query_row(
        "SELECT id, gauntlet_id, status, round, wins, losses, trophy, seed, created_at, updated_at FROM gauntlet_runs WHERE id = ?1",
        params![id],
        |r| {
            Ok(GauntletRun {
                id: r.get(0)?,
                gauntlet_id: r.get(1)?,
                status: r.get(2)?,
                round: r.get(3)?,
                wins: r.get(4)?,
                losses: r.get(5)?,
                trophy: r.get(6)?,
                seed: r.get(7)?,
                created_at: r.get(8)?,
                updated_at: r.get(9)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| ApiError::not_found(format!("gauntlet run {id} not found")))
}

fn gauntlet_run_json(conn: &Connection, run: &GauntletRun) -> ApiResult<Value> {
    let gauntlet = gauntlet_fixture(&run.gauntlet_id)?;
    let rounds = gauntlet.get("rounds").and_then(|v| v.as_u64()).unwrap_or(0) as i64;
    let opponents = gauntlet
        .get("opponents")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let current_opponent = if run.status == "in_progress" {
        opponents.get(run.round as usize).cloned()
    } else {
        None
    };
    let history: Vec<Value> = {
        let mut stmt = conn.prepare(
            "SELECT wins, losses, trophy, created_at FROM gauntlet_history WHERE run_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![run.id], |r| {
            Ok(json!({
                "wins": r.get::<_, i64>(0)?,
                "losses": r.get::<_, i64>(1)?,
                "trophy": r.get::<_, i64>(2)? != 0,
                "created_at": r.get::<_, String>(3)?,
            }))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    Ok(json!({
        "run_id": run.id,
        "gauntlet_id": run.gauntlet_id,
        "gauntlet_name": gauntlet.get("name"),
        "format": gauntlet.get("format"),
        "status": run.status,
        "round": run.round,
        "rounds": rounds,
        "wins": run.wins,
        "losses": run.losses,
        "trophy": run.trophy != 0,
        "seed": run.seed,
        "trophy_def": gauntlet.get("trophy"),
        "current_opponent": current_opponent,
        "history": history,
        "created_at": run.created_at,
        "updated_at": run.updated_at,
    }))
}

pub fn gauntlet_start(conn: &Connection, id: &str, seed: Option<u64>) -> ApiResult<Value> {
    let _ = gauntlet_fixture(id)?;
    let run_id = next_id(conn, "gauntlet_runs", "gr")?;
    let seed = seed.unwrap_or(1) as i64;
    conn.execute(
        "INSERT INTO gauntlet_runs(id, gauntlet_id, status, round, wins, losses, trophy, seed) VALUES (?1, ?2, 'in_progress', 0, 0, 0, 0, ?3)",
        params![run_id, id, seed],
    )?;
    log_game(
        conn,
        "gauntlet",
        &run_id,
        "start",
        None,
        &json!({"gauntlet": id, "seed": seed}),
    )?;
    let run = fetch_gauntlet_run(conn, &run_id)?;
    gauntlet_run_json(conn, &run)
}

pub fn gauntlet_status(conn: &Connection, run_id: &str) -> ApiResult<Value> {
    let run = fetch_gauntlet_run(conn, run_id)?;
    gauntlet_run_json(conn, &run)
}

pub fn gauntlet_play_round(conn: &Connection, run_id: &str, result: &str) -> ApiResult<Value> {
    let result = result.to_lowercase();
    if result != "win" && result != "loss" {
        return Err(ApiError::bad("result must be win or loss"));
    }
    let run = fetch_gauntlet_run(conn, run_id)?;
    if run.status != "in_progress" {
        return Err(ApiError::conflict("gauntlet run is already finished"));
    }
    let gauntlet = gauntlet_fixture(&run.gauntlet_id)?;
    let rounds = gauntlet.get("rounds").and_then(|v| v.as_u64()).unwrap_or(0) as i64;
    let opponents = gauntlet
        .get("opponents")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let opponent_name = opponents
        .get(run.round as usize)
        .and_then(|o| o.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("Opponent")
        .to_string();
    let mut wins = run.wins;
    let mut losses = run.losses;
    let mut round = run.round;
    let mut status = run.status.clone();
    let mut trophy = run.trophy;
    let mut reward_gold = 0i64;
    let mut trophy_name = Value::Null;
    let mut achievements = Vec::new();
    if result == "win" {
        wins += 1;
        round += 1;
        if round >= rounds {
            status = "complete".into();
            trophy = 1;
            let trophy_def = gauntlet.get("trophy").cloned().unwrap_or(json!({}));
            trophy_name = trophy_def.get("name").cloned().unwrap_or(json!("Trophy"));
            reward_gold = trophy_def.get("reward_gold").and_then(|v| v.as_i64()).unwrap_or(0);
            if reward_gold > 0 {
                add_gold(conn, reward_gold)?;
            }
            conn.execute(
                "INSERT INTO trophies(name, source) VALUES (?1, ?2)",
                params![
                    trophy_name.as_str().unwrap_or("Trophy"),
                    format!("gauntlet:{}", run.gauntlet_id)
                ],
            )?;
            stat_add(conn, "gauntlet_trophies", 1)?;
            conn.execute(
                "INSERT INTO gauntlet_history(run_id, gauntlet_id, wins, losses, trophy) VALUES (?1, ?2, ?3, ?4, 1)",
                params![run.id, run.gauntlet_id, wins, losses],
            )?;
        }
    } else {
        losses += 1;
        status = "eliminated".into();
        trophy = 0;
        conn.execute(
            "INSERT INTO gauntlet_history(run_id, gauntlet_id, wins, losses, trophy) VALUES (?1, ?2, ?3, ?4, 0)",
            params![run.id, run.gauntlet_id, wins, losses],
        )?;
    }
    conn.execute(
        "UPDATE gauntlet_runs SET status = ?1, round = ?2, wins = ?3, losses = ?4, trophy = ?5, updated_at = datetime('now') WHERE id = ?6",
        params![status, round, wins, losses, trophy, run.id],
    )?;
    log_game(
        conn,
        "gauntlet",
        &run.id,
        "round",
        None,
        &json!({"round": run.round + 1, "opponent": opponent_name, "result": result, "status": status, "trophy": trophy != 0}),
    )?;
    if trophy != 0 {
        achievements = evaluate_achievements(conn)?;
    }
    let updated = fetch_gauntlet_run(conn, run_id)?;
    let mut out = gauntlet_run_json(conn, &updated)?;
    if let Some(obj) = out.as_object_mut() {
        obj.insert("result".into(), json!(result));
        obj.insert("opponent".into(), json!(opponent_name));
        obj.insert("reward_gold".into(), json!(reward_gold));
        obj.insert("gold".into(), json!(get_gold(conn)?));
        obj.insert("trophy_name".into(), trophy_name);
        obj.insert("achievements_unlocked".into(), json!(achievements));
    }
    Ok(out)
}

pub fn trophies_list(conn: &Connection) -> ApiResult<Value> {
    let mut stmt = conn.prepare("SELECT name, source, earned_at FROM trophies ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "name": r.get::<_, String>(0)?,
            "source": r.get::<_, String>(1)?,
            "earned_at": r.get::<_, String>(2)?,
        }))
    })?;
    let list: Vec<Value> = rows.collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"trophies": list, "count": list.len(), "gauntlet_trophies": stat_get(conn, "gauntlet_trophies")?}))
}

// ---------------------------------------------------------------------------
// Planar conquest campaign
// ---------------------------------------------------------------------------

fn campaign_fixture(id: &str) -> ApiResult<Value> {
    let planes = crate::fixtures::planes();
    find_in_array(&planes, "campaigns", "id", id)
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("planar campaign {id} not found")))
}

fn campaign_plane<'a>(campaign: &'a Value, plane_id: &str) -> Option<&'a Value> {
    campaign.get("planes")?.as_array()?.iter().find(|p| {
        p.get("id").and_then(|v| v.as_str()) == Some(plane_id)
            || p.get("name").and_then(|v| v.as_str()) == Some(plane_id)
    })
}

fn plane_definition<'a>(campaign: &'a Value, plane_id: &str) -> Option<&'a Value> {
    campaign_plane(campaign, plane_id)
}

pub fn planar_list() -> ApiResult<Value> {
    let fixture = crate::fixtures::planes();
    let mut out = Vec::new();
    if let Some(list) = fixture.get("campaigns").and_then(|v| v.as_array()) {
        for c in list {
            out.push(json!({
                "id": c.get("id"),
                "name": c.get("name"),
                "description": c.get("description"),
                "start_plane": c.get("start_plane"),
                "final_plane": c.get("final_plane"),
                "planes": c.get("planes").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0),
                "reward": c.get("reward"),
            }));
        }
    }
    Ok(json!({"campaigns": out, "planes_available": fixture.get("planes").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0)}))
}

pub fn planar_show(campaign_id: &str) -> ApiResult<Value> {
    campaign_fixture(campaign_id)
}

struct PlanarRun {
    id: String,
    campaign_id: String,
    current_plane: String,
    conquered: Vec<String>,
    moves: i64,
    status: String,
    seed: i64,
    created_at: String,
    updated_at: String,
}

fn fetch_planar_run(conn: &Connection, id: &str) -> ApiResult<PlanarRun> {
    conn.query_row(
        "SELECT id, campaign_id, current_plane, conquered, moves, status, seed, created_at, updated_at FROM planar_runs WHERE id = ?1",
        params![id],
        |r| {
            let conquered_text: String = r.get(3)?;
            let conquered: Vec<String> = serde_json::from_str(&conquered_text).unwrap_or_default();
            Ok(PlanarRun {
                id: r.get(0)?,
                campaign_id: r.get(1)?,
                current_plane: r.get(2)?,
                conquered,
                moves: r.get(4)?,
                status: r.get(5)?,
                seed: r.get(6)?,
                created_at: r.get(7)?,
                updated_at: r.get(8)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| ApiError::not_found(format!("planar run {id} not found")))
}

fn planar_run_json(run: &PlanarRun) -> ApiResult<Value> {
    let campaign = campaign_fixture(&run.campaign_id)?;
    let plane = plane_definition(&campaign, &run.current_plane).cloned().unwrap_or(json!({}));
    let total = campaign.get("planes").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
    let adjacent = plane.get("adjacent").cloned().unwrap_or(json!([]));
    let current_conquered = run.conquered.contains(&run.current_plane)
        || plane
            .get("id")
            .and_then(|v| v.as_str())
            .map(|id| run.conquered.iter().any(|c| c == id))
            .unwrap_or(false);
    Ok(json!({
        "run_id": run.id,
        "campaign_id": run.campaign_id,
        "campaign_name": campaign.get("name"),
        "current_plane": plane.get("id").and_then(|v| v.as_str()).unwrap_or(&run.current_plane),
        "plane_details": plane,
        "adjacent": adjacent,
        "can_move": current_conquered && run.status == "in_progress",
        "conquered": run.conquered,
        "conquered_count": run.conquered.len(),
        "total_planes": total,
        "moves": run.moves,
        "status": run.status,
        "seed": run.seed,
        "final_plane": campaign.get("final_plane"),
        "reward": campaign.get("reward"),
        "created_at": run.created_at,
        "updated_at": run.updated_at,
    }))
}

pub fn planar_start(conn: &Connection, campaign_id: &str, seed: Option<u64>) -> ApiResult<Value> {
    let campaign = campaign_fixture(campaign_id)?;
    let start_plane = campaign
        .get("start_plane")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::internal("campaign missing start_plane"))?;
    let run_id = next_id(conn, "planar_runs", "pr")?;
    let seed = seed.unwrap_or(1) as i64;
    conn.execute(
        "INSERT INTO planar_runs(id, campaign_id, current_plane, conquered, moves, status, seed) VALUES (?1, ?2, ?3, '[]', 0, 'in_progress', ?4)",
        params![run_id, campaign_id, start_plane, seed],
    )?;
    log_game(
        conn,
        "planar",
        &run_id,
        "start",
        None,
        &json!({"campaign": campaign_id, "seed": seed}),
    )?;
    let run = fetch_planar_run(conn, &run_id)?;
    planar_run_json(&run)
}

pub fn planar_status(conn: &Connection, run_id: &str) -> ApiResult<Value> {
    let run = fetch_planar_run(conn, run_id)?;
    planar_run_json(&run)
}

pub fn planar_conquer(conn: &Connection, run_id: &str, result: &str) -> ApiResult<Value> {
    let result = result.to_lowercase();
    if result != "win" && result != "loss" {
        return Err(ApiError::bad("result must be win or loss"));
    }
    let mut run = fetch_planar_run(conn, run_id)?;
    if run.status != "in_progress" {
        return Err(ApiError::conflict("planar run is already finished"));
    }
    let campaign = campaign_fixture(&run.campaign_id)?;
    let plane = plane_definition(&campaign, &run.current_plane)
        .cloned()
        .ok_or_else(|| ApiError::internal("current plane missing from campaign"))?;
    let plane_id = plane.get("id").and_then(|v| v.as_str()).unwrap_or(&run.current_plane).to_string();
    let mut reward_gold = 0i64;
    let mut trophy_name = Value::Null;
    let mut achievements = Vec::new();
    if result == "win" {
        if run.conquered.contains(&plane_id) {
            return Err(ApiError::conflict("current plane is already conquered"));
        }
        run.conquered.push(plane_id.clone());
        reward_gold = plane.get("reward_gold").and_then(|v| v.as_i64()).unwrap_or(0);
        if reward_gold > 0 {
            add_gold(conn, reward_gold)?;
        }
        let final_plane = campaign.get("final_plane").and_then(|v| v.as_str()).unwrap_or("");
        if plane_id == final_plane {
            run.status = "complete".into();
            let reward = campaign.get("reward").cloned().unwrap_or(json!({}));
            let final_gold = reward.get("gold").and_then(|v| v.as_i64()).unwrap_or(0);
            if final_gold > 0 {
                add_gold(conn, final_gold)?;
                reward_gold += final_gold;
            }
            if let Some(name) = reward.get("trophy").and_then(|v| v.as_str()) {
                trophy_name = json!(name);
                conn.execute(
                    "INSERT INTO trophies(name, source) VALUES (?1, ?2)",
                    params![name, format!("planar:{}", run.campaign_id)],
                )?;
            }
        }
    }
    let conquered_json = serde_json::to_string(&run.conquered)?;
    conn.execute(
        "UPDATE planar_runs SET conquered = ?1, status = ?2, updated_at = datetime('now') WHERE id = ?3",
        params![conquered_json, run.status, run.id],
    )?;
    log_game(
        conn,
        "planar",
        &run.id,
        "conquer",
        None,
        &json!({"plane": plane_id, "result": result, "reward_gold": reward_gold, "status": run.status}),
    )?;
    if run.status == "complete" {
        achievements = evaluate_achievements(conn)?;
    }
    let updated = fetch_planar_run(conn, run_id)?;
    let mut out = planar_run_json(&updated)?;
    if let Some(obj) = out.as_object_mut() {
        obj.insert("result".into(), json!(result));
        obj.insert("reward_gold".into(), json!(reward_gold));
        obj.insert("trophy_name".into(), trophy_name);
        obj.insert("gold".into(), json!(get_gold(conn)?));
        obj.insert("achievements_unlocked".into(), json!(achievements));
    }
    Ok(out)
}

pub fn planar_move(conn: &Connection, run_id: &str, to: &str) -> ApiResult<Value> {
    let mut run = fetch_planar_run(conn, run_id)?;
    if run.status != "in_progress" {
        return Err(ApiError::conflict("planar run is already finished"));
    }
    let campaign = campaign_fixture(&run.campaign_id)?;
    let current = plane_definition(&campaign, &run.current_plane)
        .cloned()
        .ok_or_else(|| ApiError::internal("current plane missing from campaign"))?;
    let current_id = current.get("id").and_then(|v| v.as_str()).unwrap_or(&run.current_plane).to_string();
    if !run.conquered.contains(&current_id) {
        return Err(ApiError::conflict("current plane must be conquered before moving"));
    }
    let adjacent: Vec<String> = current
        .get("adjacent")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let target_plane = campaign_plane(&campaign, to)
        .ok_or_else(|| ApiError::not_found(format!("plane {to} not in campaign")))?;
    let target_id = target_plane.get("id").and_then(|v| v.as_str()).unwrap_or(to).to_string();
    if !adjacent.contains(&target_id) {
        return Err(ApiError::bad(format!("plane {target_id} is not adjacent to {current_id}")));
    }
    run.current_plane = target_id.clone();
    run.moves += 1;
    conn.execute(
        "UPDATE planar_runs SET current_plane = ?1, moves = ?2, updated_at = datetime('now') WHERE id = ?3",
        params![run.current_plane, run.moves, run.id],
    )?;
    log_game(
        conn,
        "planar",
        &run.id,
        "move",
        None,
        &json!({"from": current_id, "to": target_id, "moves": run.moves}),
    )?;
    let updated = fetch_planar_run(conn, run_id)?;
    planar_run_json(&updated)
}

// ---------------------------------------------------------------------------
// Planechase / Archenemy / Vanguard / Commander variants
// ---------------------------------------------------------------------------

pub fn variant_list() -> ApiResult<Value> {
    let fixture = crate::fixtures::variants();
    let list = fixture.get("variants").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    Ok(json!({
        "variants": list,
        "schemes": fixture.get("schemes"),
        "avatars": fixture.get("avatars"),
        "commanders": fixture.get("commanders"),
    }))
}

pub fn variant_show(id: &str) -> ApiResult<Value> {
    let fixture = crate::fixtures::variants();
    let variant = find_in_array(&fixture, "variants", "id", id)
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("variant {id} not found")))?;
    Ok(json!({
        "variant": variant,
        "schemes": fixture.get("schemes"),
        "avatars": fixture.get("avatars"),
        "commanders": fixture.get("commanders"),
    }))
}

fn find_variant_item<'a>(fixture: &'a Value, array_key: &str, key: &str) -> Option<&'a Value> {
    fixture.get(array_key)?.as_array()?.iter().find(|item| {
        item.get("id").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case(key)).unwrap_or(false)
            || item.get("name").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case(key)).unwrap_or(false)
    })
}

pub fn variant_start(
    conn: &Connection,
    id: &str,
    players_arg: &str,
    avatar: Option<&str>,
    commander: Option<&str>,
    seed: Option<u64>,
) -> ApiResult<Value> {
    let fixture = crate::fixtures::variants();
    let variant = find_in_array(&fixture, "variants", "id", id)
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("variant {id} not found")))?;
    let mut players: Vec<String> = players_arg
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if players.is_empty() {
        players = vec!["Alice".into(), "Bob".into()];
    }
    let min_players = variant.get("players_min").and_then(|v| v.as_u64()).unwrap_or(2) as usize;
    let max_players = variant.get("players_max").and_then(|v| v.as_u64()).unwrap_or(4) as usize;
    if players.len() < min_players || players.len() > max_players {
        return Err(ApiError::bad(format!(
            "variant {id} requires between {min_players} and {max_players} players"
        )));
    }
    let seed = seed.unwrap_or(1);
    let starting_life = variant.get("starting_life").and_then(|v| v.as_i64()).unwrap_or(20);
    let state = match id {
        "planechase" => {
            let planes_fixture = crate::fixtures::planes();
            let mut plane_defs: Vec<Value> = planes_fixture
                .get("planes")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut rng = Rng::new(seed);
            rng.shuffle(&mut plane_defs);
            let current = plane_defs.first().cloned().unwrap_or(json!({}));
            let deck: Vec<Value> = plane_defs.into_iter().skip(1).map(|p| {
                json!({"id": p.get("id"), "name": p.get("name"), "effect": p.get("effect"), "chaos": p.get("chaos")})
            }).collect();
            json!({
                "variant": "planechase",
                "seed": seed,
                "turn": 1,
                "players": players.iter().map(|p| json!({"name": p, "life": starting_life})).collect::<Vec<_>>(),
                "current_plane": current,
                "plane_deck": deck,
                "plane_deck_count": deck.len(),
                "planar_die": "blank",
            })
        }
        "archenemy" => {
            let archenemy_life = variant.get("archenemy_life").and_then(|v| v.as_i64()).unwrap_or(40);
            let mut schemes: Vec<Value> = fixture.get("schemes").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let mut rng = Rng::new(seed);
            rng.shuffle(&mut schemes);
            let player_states: Vec<Value> = players
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    if i == 0 {
                        json!({"name": p, "life": archenemy_life, "role": "archenemy"})
                    } else {
                        json!({"name": p, "life": starting_life, "role": "hero", "team": "heroes"})
                    }
                })
                .collect();
            json!({
                "variant": "archenemy",
                "seed": seed,
                "turn": 1,
                "archenemy": players[0],
                "players": player_states,
                "scheme_deck": schemes,
                "scheme_deck_count": schemes.len(),
                "schemes_set": 0,
            })
        }
        "vanguard" => {
            let avatar_key = avatar.unwrap_or("av-sorin");
            let avatar_def = find_variant_item(&fixture, "avatars", avatar_key)
                .cloned()
                .ok_or_else(|| ApiError::not_found(format!("avatar {avatar_key} not found")))?;
            let life_mod = avatar_def.get("life_modifier").and_then(|v| v.as_i64()).unwrap_or(0);
            let hand_mod = avatar_def.get("hand_modifier").and_then(|v| v.as_i64()).unwrap_or(0);
            let player_states: Vec<Value> = players
                .iter()
                .map(|p| {
                    json!({
                        "name": p,
                        "life": starting_life + life_mod,
                        "hand_size": 7 + hand_mod,
                        "avatar": avatar_def.get("id").cloned().unwrap_or(json!(avatar_key)),
                    })
                })
                .collect();
            json!({
                "variant": "vanguard",
                "seed": seed,
                "turn": 1,
                "avatar": avatar_def,
                "players": player_states,
            })
        }
        "commander" => {
            let commander_key = commander.unwrap_or("cmd-kaalia");
            let commander_def = find_variant_item(&fixture, "commanders", commander_key)
                .cloned()
                .ok_or_else(|| ApiError::not_found(format!("commander {commander_key} not found")))?;
            let commander_name = commander_def.get("name").cloned().unwrap_or(json!(commander_key));
            let player_states: Vec<Value> = players
                .iter()
                .map(|p| {
                    json!({
                        "name": p,
                        "life": 40,
                        "commander": commander_name,
                        "command_zone": [commander_name],
                        "commander_tax": 0,
                    })
                })
                .collect();
            let mut damage = Map::new();
            for p in &players {
                let mut row = Map::new();
                for other in &players {
                    if other != p {
                        row.insert(other.clone(), json!(0));
                    }
                }
                damage.insert(p.clone(), Value::Object(row));
            }
            json!({
                "variant": "commander",
                "seed": seed,
                "turn": 1,
                "commander": commander_def,
                "commander_damage_threshold": variant.get("commander_damage_threshold").cloned().unwrap_or(json!(21)),
                "players": player_states,
                "commander_damage": Value::Object(damage),
            })
        }
        other => return Err(ApiError::not_found(format!("variant {other} not found"))),
    };
    let game_id = next_id(conn, "variant_games", "vg")?;
    conn.execute(
        "INSERT INTO variant_games(id, variant_id, state, status) VALUES (?1, ?2, ?3, 'created')",
        params![game_id, id, state.to_string()],
    )?;
    log_game(
        conn,
        "variant",
        &game_id,
        "start",
        None,
        &json!({"variant": id, "seed": seed, "players": players}),
    )?;
    Ok(json!({
        "game_id": game_id,
        "variant_id": id,
        "variant_name": variant.get("name"),
        "status": "created",
        "state": state,
    }))
}

pub fn variant_status(conn: &Connection, game_id: &str) -> ApiResult<Value> {
    let row = conn
        .query_row(
            "SELECT id, variant_id, state, status, created_at FROM variant_games WHERE id = ?1",
            params![game_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found(format!("variant game {game_id} not found")))?;
    Ok(json!({
        "game_id": row.0,
        "variant_id": row.1,
        "status": row.3,
        "created_at": row.4,
        "state": serde_json::from_str::<Value>(&row.2)?,
    }))
}

// ---------------------------------------------------------------------------
// AI difficulty / deckbuilding
// ---------------------------------------------------------------------------

pub fn ai_difficulties() -> ApiResult<Value> {
    Ok(crate::fixtures::ai())
}

pub fn ai_choose(difficulty: &str, state: &Value) -> ApiResult<Value> {
    let ai = crate::fixtures::ai();
    if find_in_array(&ai, "difficulties", "id", difficulty).is_none() {
        return Err(ApiError::not_found(format!("unknown AI difficulty: {difficulty}")));
    }
    ai_choose_action(difficulty, state).map_err(|e| ApiError::bad(e.to_string()))
}

fn map_to_json(map: &BTreeMap<String, i64>) -> Value {
    let mut obj = Map::new();
    for (k, v) in map {
        obj.insert(k.clone(), json!(v));
    }
    Value::Object(obj)
}

fn parse_cards_map(value: &Value) -> BTreeMap<String, i64> {
    let mut map = BTreeMap::new();
    if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            let qty = v.as_i64().unwrap_or(0);
            if qty > 0 {
                map.insert(k.clone(), qty);
            }
        }
    }
    map
}

pub fn deck_stats_from_map(conn: &Connection, map: &BTreeMap<String, i64>) -> ApiResult<Value> {
    let mut total = 0i64;
    let mut lands = 0i64;
    let mut creatures = 0i64;
    let mut spells = 0i64;
    let mut copy_limit_ok = true;
    let mut colors: BTreeMap<String, i64> = ["W", "U", "B", "R", "G"]
        .iter()
        .map(|c| (c.to_string(), 0i64))
        .collect();
    let mut types: BTreeMap<String, i64> = BTreeMap::new();
    let mut curve: BTreeMap<String, i64> = ["0", "1", "2", "3", "4", "5", "6", "7+"]
        .iter()
        .map(|c| (c.to_string(), 0i64))
        .collect();
    let mut mana_sum = 0i64;
    let mut nonland_count = 0i64;
    for (id, qty) in map {
        let card = card_by_id(id)
            .cloned()
            .ok_or_else(|| ApiError::not_found(format!("card {id} not found in fixture")))?;
        total += qty;
        if card.is_land() {
            lands += qty;
        } else {
            nonland_count += qty;
            spells += qty;
            mana_sum += card.mana_value as i64 * qty;
            let bucket = if card.mana_value >= 7 {
                "7+".to_string()
            } else {
                card.mana_value.to_string()
            };
            *curve.entry(bucket).or_insert(0) += qty;
        }
        if card.is_creature() {
            creatures += qty;
        }
        for color in &card.colors {
            *colors.entry(color.clone()).or_insert(0) += qty;
        }
        for ty in &card.types {
            *types.entry(ty.clone()).or_insert(0) += qty;
        }
        if card.rarity != "basic" && *qty > 4 {
            copy_limit_ok = false;
        }
        let _ = conn;
    }
    let avg = if nonland_count > 0 {
        ((mana_sum as f64 / nonland_count as f64) * 100.0).round() / 100.0
    } else {
        0.0
    };
    Ok(json!({
        "total_cards": total,
        "unique_cards": map.len(),
        "lands": lands,
        "creatures": creatures,
        "spells": spells,
        "colors": colors,
        "types": types,
        "mana_curve": curve,
        "average_mana_value": avg,
        "copy_limit_ok": copy_limit_ok,
        "legal_constructed": total == 60 && copy_limit_ok,
        "legal_limited": total == 40 && copy_limit_ok,
    }))
}

pub fn ai_build_deck(conn: &Connection, colors_str: &str, format: &str, seed: u64) -> ApiResult<Value> {
    let colors: Vec<String> = colors_str
        .split([',', '/', ' '])
        .map(|s| s.trim().to_uppercase())
        .filter(|s| !s.is_empty())
        .collect();
    if colors.is_empty() {
        return Err(ApiError::bad("colors must name at least one WUBRG color"));
    }
    let mut seen = HashSet::new();
    let colors: Vec<String> = colors.into_iter().filter(|c| seen.insert(c.clone())).collect();
    for c in &colors {
        if !matches!(c.as_str(), "W" | "U" | "B" | "R" | "G") {
            return Err(ApiError::bad(format!("invalid color: {c}")));
        }
    }
    let ai = crate::fixtures::ai();
    let db = ai
        .get("deckbuilding")
        .cloned()
        .ok_or_else(|| ApiError::internal("ai fixture missing deckbuilding"))?;
    let fmt = db
        .get("formats")
        .and_then(|f| f.get(format))
        .cloned()
        .ok_or_else(|| ApiError::bad(format!("unknown deck format: {format}")))?;
    let deck_size = fmt.get("deck_size").and_then(|v| v.as_i64()).unwrap_or(60);
    let max_copies = fmt.get("max_copies").and_then(|v| v.as_i64()).unwrap_or(4);
    let min_lands = fmt.get("min_lands").and_then(|v| v.as_i64()).unwrap_or(20);
    let land_basics = db.get("land_basics").cloned().unwrap_or(json!({}));
    let mut chosen: BTreeMap<String, i64> = BTreeMap::new();
    let n_colors = colors.len() as i64;
    let base = min_lands / n_colors;
    let extra = min_lands % n_colors;
    let mut lands_total = 0i64;
    for (i, color) in colors.iter().enumerate() {
        let basic_name = land_basics
            .get(color)
            .and_then(|v| v.as_str())
            .ok_or_else(|| ApiError::internal("ai fixture missing basic land mapping"))?;
        let basic = find_card(basic_name)
            .ok_or_else(|| ApiError::internal(format!("fixture missing basic land {basic_name}")))?;
        let qty = base + if (i as i64) < extra { 1 } else { 0 };
        if qty > 0 {
            chosen.insert(basic.id.clone(), qty);
            lands_total += qty;
        }
    }
    let slots = deck_size - lands_total;
    let allowed: Vec<&crate::fixtures::CardDef> = cards()
        .iter()
        .filter(|c| {
            !c.is_land()
                && (c.colors.is_empty() || c.colors.iter().all(|col| colors.contains(col)))
        })
        .collect();
    if allowed.is_empty() {
        return Err(ApiError::bad("no fixture cards match the requested colors"));
    }
    let mut rng = Rng::new(seed);
    let mut jitter: BTreeMap<String, i64> = BTreeMap::new();
    for card in &allowed {
        jitter.insert(card.id.clone(), rng.range(4) as i64);
    }
    let curve_targets = db.get("curve_targets").cloned().unwrap_or(json!({}));
    let mut bucket_counts: BTreeMap<i64, i64> = BTreeMap::new();
    let mut filled = 0i64;
    while filled < slots {
        let mut best: Option<(i64, String)> = None;
        for card in &allowed {
            let qty = chosen.get(&card.id).copied().unwrap_or(0);
            if qty >= max_copies {
                continue;
            }
            let bucket = card.mana_value.clamp(1, 7) as i64;
            let target = curve_targets
                .get(bucket.to_string())
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let cur = bucket_counts.get(&bucket).copied().unwrap_or(0);
            let need = target - cur;
            let curve_bonus = if need > 0 { need * 6 } else { -8 };
            let rarity_score: i64 = match card.rarity.as_str() {
                "rare" => 30,
                "uncommon" => 20,
                _ => 10,
            };
            let stats_score: i64 = if card.is_creature() {
                (card.p() + card.t()) as i64
            } else {
                5
            };
            let base_score = rarity_score + stats_score + card.mana_value as i64;
            let score = base_score * 10
                + curve_bonus
                + jitter.get(&card.id).copied().unwrap_or(0);
            let take = match &best {
                None => true,
                Some((best_score, best_id)) => {
                    score > *best_score || (score == *best_score && card.id < *best_id)
                }
            };
            if take {
                best = Some((score, card.id.clone()));
            }
        }
        let Some((_, id)) = best else {
            return Err(ApiError::bad(
                "fixture card pool is insufficient for the requested format/colors under the copy limit",
            ));
        };
        let card = card_by_id(&id).unwrap();
        *chosen.entry(id).or_insert(0) += 1;
        let bucket = card.mana_value.clamp(1, 7) as i64;
        *bucket_counts.entry(bucket).or_insert(0) += 1;
        filled += 1;
    }
    let map: BTreeMap<String, i64> = chosen.into_iter().filter(|(_, q)| *q > 0).collect();
    let stats = deck_stats_from_map(conn, &map)?;
    let names: Vec<Value> = map
        .keys()
        .map(|id| {
            let card = card_by_id(id).unwrap();
            json!({"id": id, "name": card.name, "qty": map[id], "mana_value": card.mana_value, "rarity": card.rarity})
        })
        .collect();
    Ok(json!({
        "format": format,
        "colors": colors,
        "seed": seed,
        "deck_size": deck_size,
        "lands": lands_total,
        "cards": map_to_json(&map),
        "card_names": names,
        "stats": stats,
    }))
}

// ---------------------------------------------------------------------------
// Deck editor / card browser stats
// ---------------------------------------------------------------------------

struct DeckRow {
    id: String,
    name: String,
    format: String,
    cards: String,
    created_at: String,
    updated_at: String,
}

fn fetch_deck(conn: &Connection, id: &str) -> ApiResult<DeckRow> {
    conn.query_row(
        "SELECT id, name, format, cards, created_at, updated_at FROM decks WHERE id = ?1",
        params![id],
        |r| {
            Ok(DeckRow {
                id: r.get(0)?,
                name: r.get(1)?,
                format: r.get(2)?,
                cards: r.get(3)?,
                created_at: r.get(4)?,
                updated_at: r.get(5)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| ApiError::not_found(format!("deck {id} not found")))
}

fn deck_json(conn: &Connection, deck: &DeckRow) -> ApiResult<Value> {
    let map = parse_cards_map(&serde_json::from_str::<Value>(&deck.cards)?);
    let stats = deck_stats_from_map(conn, &map)?;
    let names: Vec<Value> = map
        .keys()
        .map(|id| {
            let card = card_by_id(id);
            json!({
                "id": id,
                "name": card.map(|c| c.name.clone()).unwrap_or_else(|| id.clone()),
                "qty": map[id],
                "mana_value": card.map(|c| c.mana_value).unwrap_or(0),
            })
        })
        .collect();
    let total: i64 = map.values().sum();
    Ok(json!({
        "id": deck.id,
        "name": deck.name,
        "format": deck.format,
        "cards": map_to_json(&map),
        "card_names": names,
        "total_cards": total,
        "stats": stats,
        "created_at": deck.created_at,
        "updated_at": deck.updated_at,
    }))
}

pub fn deck_create(conn: &Connection, name: &str, format: &str) -> ApiResult<Value> {
    if name.trim().is_empty() {
        return Err(ApiError::bad("deck name must not be empty"));
    }
    if format != "constructed" && format != "limited" {
        return Err(ApiError::bad("format must be constructed or limited"));
    }
    let id = next_id(conn, "decks", "dk")?;
    conn.execute(
        "INSERT INTO decks(id, name, format, cards) VALUES (?1, ?2, ?3, '{}')",
        params![id, name, format],
    )?;
    log_game(conn, "deck", &id, "create", None, &json!({"name": name, "format": format}))?;
    deck_json(conn, &fetch_deck(conn, &id)?)
}

pub fn deck_add(conn: &Connection, deck_id: &str, card_key: &str, qty: i64) -> ApiResult<Value> {
    if qty <= 0 {
        return Err(ApiError::bad("qty must be positive"));
    }
    let deck = fetch_deck(conn, deck_id)?;
    let card_id = resolve_card_id(conn, card_key)?;
    let mut map = parse_cards_map(&serde_json::from_str::<Value>(&deck.cards)?);
    *map.entry(card_id.clone()).or_insert(0) += qty;
    conn.execute(
        "UPDATE decks SET cards = ?1, updated_at = datetime('now') WHERE id = ?2",
        params![map_to_json(&map).to_string(), deck_id],
    )?;
    log_game(conn, "deck", deck_id, "add", None, &json!({"card": card_id, "qty": qty}))?;
    deck_json(conn, &fetch_deck(conn, deck_id)?)
}

pub fn deck_remove(conn: &Connection, deck_id: &str, card_key: &str, qty: i64) -> ApiResult<Value> {
    if qty <= 0 {
        return Err(ApiError::bad("qty must be positive"));
    }
    let deck = fetch_deck(conn, deck_id)?;
    let card_id = resolve_card_id(conn, card_key)?;
    let mut map = parse_cards_map(&serde_json::from_str::<Value>(&deck.cards)?);
    let current = map.get(&card_id).copied().unwrap_or(0);
    if current <= 0 {
        return Err(ApiError::bad(format!("card {card_id} is not in the deck")));
    }
    if qty > current {
        return Err(ApiError::bad(format!(
            "cannot remove {qty}; deck has {current} copies"
        )));
    }
    let left = current - qty;
    if left == 0 {
        map.remove(&card_id);
    } else {
        map.insert(card_id.clone(), left);
    }
    conn.execute(
        "UPDATE decks SET cards = ?1, updated_at = datetime('now') WHERE id = ?2",
        params![map_to_json(&map).to_string(), deck_id],
    )?;
    log_game(conn, "deck", deck_id, "remove", None, &json!({"card": card_id, "qty": qty}))?;
    deck_json(conn, &fetch_deck(conn, deck_id)?)
}

pub fn deck_list(conn: &Connection) -> ApiResult<Value> {
    let mut stmt = conn.prepare("SELECT id, name, format, cards, created_at, updated_at FROM decks ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok(DeckRow {
            id: r.get(0)?,
            name: r.get(1)?,
            format: r.get(2)?,
            cards: r.get(3)?,
            created_at: r.get(4)?,
            updated_at: r.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        let deck = row?;
        let map = parse_cards_map(&serde_json::from_str::<Value>(&deck.cards)?);
        let total: i64 = map.values().sum();
        out.push(json!({
            "id": deck.id,
            "name": deck.name,
            "format": deck.format,
            "total_cards": total,
            "created_at": deck.created_at,
            "updated_at": deck.updated_at,
        }));
    }
    Ok(json!({"decks": out, "count": out.len()}))
}

pub fn deck_show(conn: &Connection, id: &str) -> ApiResult<Value> {
    deck_json(conn, &fetch_deck(conn, id)?)
}

pub fn deck_stats(conn: &Connection, id: &str) -> ApiResult<Value> {
    let deck = fetch_deck(conn, id)?;
    let map = parse_cards_map(&serde_json::from_str::<Value>(&deck.cards)?);
    Ok(json!({
        "deck_id": id,
        "format": deck.format,
        "cards": map_to_json(&map),
        "stats": deck_stats_from_map(conn, &map)?,
    }))
}

pub fn deck_delete(conn: &Connection, id: &str) -> ApiResult<Value> {
    let changed = conn.execute("DELETE FROM decks WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(ApiError::not_found(format!("deck {id} not found")));
    }
    log_game(conn, "deck", id, "delete", None, &json!({"deck": id}))?;
    Ok(json!({"deleted": true, "id": id}))
}

pub fn deck_generate(
    conn: &Connection,
    name: &str,
    colors_str: &str,
    format: &str,
    seed: u64,
) -> ApiResult<Value> {
    if name.trim().is_empty() {
        return Err(ApiError::bad("deck name must not be empty"));
    }
    let built = ai_build_deck(conn, colors_str, format, seed)?;
    let id = next_id(conn, "decks", "dk")?;
    let cards = built.get("cards").cloned().unwrap_or(json!({}));
    conn.execute(
        "INSERT INTO decks(id, name, format, cards) VALUES (?1, ?2, ?3, ?4)",
        params![id, name, format, cards.to_string()],
    )?;
    log_game(
        conn,
        "deck",
        &id,
        "generate",
        None,
        &json!({"name": name, "format": format, "colors": colors_str, "seed": seed}),
    )?;
    let mut out = deck_json(conn, &fetch_deck(conn, &id)?)?;
    if let Some(obj) = out.as_object_mut() {
        obj.insert("generation".into(), json!({"colors": colors_str, "seed": seed, "lands": built.get("lands")}));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Limited: sealed + draft
// ---------------------------------------------------------------------------

pub fn limited_sealed(
    conn: &Connection,
    seed: u64,
    packs: u32,
    pack_kind: &str,
) -> ApiResult<Value> {
    if packs == 0 || packs > 24 {
        return Err(ApiError::bad("packs must be between 1 and 24"));
    }
    let boosters = crate::fixtures::boosters();
    if find_in_array(&boosters, "boosters", "id", pack_kind).is_none() {
        return Err(ApiError::not_found(format!("booster {pack_kind} not found")));
    }
    let mut pool: Vec<String> = Vec::new();
    for i in 0..packs {
        let pack_seed = seed
            .wrapping_mul(1_000_003)
            .wrapping_add((i as u64 + 1).wrapping_mul(7919))
            .wrapping_add(pack_kind.bytes().fold(0u64, |a, b| a.wrapping_mul(131).wrapping_add(b as u64)));
        let ids = pack_card_ids(pack_kind, pack_seed).map_err(|e| ApiError::bad(e.to_string()))?;
        pool.extend(ids);
    }
    let mut pool_counts: BTreeMap<String, i64> = BTreeMap::new();
    for id in &pool {
        *pool_counts.entry(id.clone()).or_insert(0) += 1;
    }
    // Choose two dominant colors from the pool for the suggested deck.
    let mut color_counts: BTreeMap<String, i64> = BTreeMap::new();
    for id in &pool {
        if let Some(card) = card_by_id(id) {
            for c in &card.colors {
                *color_counts.entry(c.clone()).or_insert(0) += 1;
            }
        }
    }
    let mut ranked_colors: Vec<(String, i64)> = color_counts.into_iter().collect();
    ranked_colors.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut chosen_colors: Vec<String> = ranked_colors.iter().take(2).map(|(c, _)| c.clone()).collect();
    if chosen_colors.is_empty() {
        chosen_colors.push("R".into());
    }
    let mut candidates: Vec<(&crate::fixtures::CardDef, i64)> = pool
        .iter()
        .filter_map(|id| card_by_id(id))
        .map(|c| {
            let color_bonus = if c.colors.is_empty()
                || c.colors.iter().any(|col| chosen_colors.contains(col))
            {
                1000
            } else {
                0
            };
            (c, color_bonus + card_rating_for_draft(c) as i64)
        })
        .collect();
    candidates.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.id.cmp(&b.0.id))
    });
    let mut deck: BTreeMap<String, i64> = BTreeMap::new();
    let mut nonland_total = 0i64;
    for (card, _) in candidates.into_iter().take(24) {
        *deck.entry(card.id.clone()).or_insert(0) += 1;
        nonland_total += 1;
    }
    let land_slots = 40 - nonland_total;
    let ai = crate::fixtures::ai();
    let land_basics = ai
        .get("deckbuilding")
        .and_then(|d| d.get("land_basics"))
        .cloned()
        .unwrap_or(json!({}));
    let n = chosen_colors.len() as i64;
    let base = land_slots / n;
    let extra = land_slots % n;
    for (i, color) in chosen_colors.iter().enumerate() {
        let basic_name = land_basics.get(color).and_then(|v| v.as_str()).unwrap_or("Mountain");
        let basic = find_card(basic_name)
            .ok_or_else(|| ApiError::internal(format!("missing basic land {basic_name}")))?;
        let qty = base + if (i as i64) < extra { 1 } else { 0 };
        if qty > 0 {
            *deck.entry(basic.id.clone()).or_insert(0) += qty;
        }
    }
    let stats = deck_stats_from_map(conn, &deck)?;
    let session_id = next_id(conn, "limited_sessions", "ls")?;
    let result = json!({
        "session_id": session_id,
        "kind": "sealed",
        "seed": seed,
        "packs": packs,
        "pack_kind": pack_kind,
        "pool_size": pool.len(),
        "pool_counts": map_to_json(&pool_counts),
        "pool": pool_counts.keys().map(|id| {
            let mut s = card_summary(conn, id).unwrap_or(json!({"id": id}));
            if let Some(o) = s.as_object_mut() { o.insert("qty".into(), json!(pool_counts[id])); }
            s
        }).collect::<Vec<_>>(),
        "deck": {
            "cards": map_to_json(&deck),
            "card_names": deck.keys().map(|id| {
                let c = card_by_id(id);
                json!({"id": id, "name": c.map(|x| x.name.clone()).unwrap_or_else(|| id.clone()), "qty": deck[id]})
            }).collect::<Vec<_>>(),
            "total_cards": deck.values().sum::<i64>(),
            "colors": chosen_colors,
            "stats": stats,
        },
    });
    let state = json!({"result": result, "pool": pool});
    conn.execute(
        "INSERT INTO limited_sessions(id, kind, seed, state) VALUES (?1, 'sealed', ?2, ?3)",
        params![session_id, seed as i64, state.to_string()],
    )?;
    log_game(
        conn,
        "limited",
        &session_id,
        "sealed",
        None,
        &json!({"seed": seed, "packs": packs, "pack_kind": pack_kind, "pool_size": pool.len()}),
    )?;
    Ok(result)
}

fn draft_generate_round(seed: u64, seats: u32, round_idx: u32) -> ApiResult<Vec<Vec<String>>> {
    let mut out = Vec::new();
    for seat in 0..seats {
        let pseed = seed
            .wrapping_mul(1_000_003)
            .wrapping_add((round_idx as u64 + 1).wrapping_mul(7919))
            .wrapping_add((seat as u64 + 1).wrapping_mul(104_729));
        out.push(pack_card_ids("starter", pseed).map_err(|e| ApiError::bad(e.to_string()))?);
    }
    Ok(out)
}

struct DraftRow {
    id: String,
    seed: i64,
    seats: i64,
    packs_per_seat: i64,
    round: i64,
    status: String,
    state: Value,
    created_at: String,
    updated_at: String,
}

fn fetch_draft(conn: &Connection, id: &str) -> ApiResult<DraftRow> {
    conn.query_row(
        "SELECT id, seed, seats, packs_per_seat, round, status, state, created_at, updated_at FROM drafts WHERE id = ?1",
        params![id],
        |r| {
            let state_text: String = r.get(6)?;
            Ok(DraftRow {
                id: r.get(0)?,
                seed: r.get(1)?,
                seats: r.get(2)?,
                packs_per_seat: r.get(3)?,
                round: r.get(4)?,
                status: r.get(5)?,
                state: serde_json::from_str(&state_text).unwrap_or(json!({})),
                created_at: r.get(7)?,
                updated_at: r.get(8)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| ApiError::not_found(format!("draft {id} not found")))
}

fn draft_json(conn: &Connection, draft: &DraftRow) -> ApiResult<Value> {
    let round_packs = draft
        .state
        .get("round_packs")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let pools = draft
        .state
        .get("pools")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let packs_out: Vec<Value> = round_packs
        .iter()
        .enumerate()
        .map(|(seat, pack)| {
            let cards_out: Vec<Value> = pack
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|id| {
                            let id = id.as_str().unwrap_or("");
                            let s = card_summary(conn, id).unwrap_or(json!({"id": id}));
                            s
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({"seat": seat, "cards": cards_out, "count": cards_out.len()})
        })
        .collect();
    let pools_out: Vec<Value> = pools
        .iter()
        .enumerate()
        .map(|(seat, pool)| {
            let ids: Vec<Value> = pool
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|id| {
                            let id = id.as_str().unwrap_or("");
                            let name = card_by_id(id).map(|c| c.name.clone()).unwrap_or_else(|| id.to_string());
                            json!({"id": id, "name": name})
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({"seat": seat, "cards": ids, "count": ids.len()})
        })
        .collect();
    Ok(json!({
        "draft_id": draft.id,
        "seed": draft.seed,
        "seats": draft.seats,
        "packs_per_seat": draft.packs_per_seat,
        "round": draft.round,
        "round_picks": draft.state.get("round_picks").cloned().unwrap_or(json!(0)),
        "status": draft.status,
        "round_packs": packs_out,
        "pools": pools_out,
        "pick_log": draft.state.get("pick_log").cloned().unwrap_or(json!([])),
        "created_at": draft.created_at,
        "updated_at": draft.updated_at,
    }))
}

pub fn draft_create(conn: &Connection, seed: u64, seats: u32, packs_per_seat: u32) -> ApiResult<Value> {
    if !(2..=8).contains(&seats) {
        return Err(ApiError::bad("seats must be between 2 and 8"));
    }
    if packs_per_seat == 0 || packs_per_seat > 10 {
        return Err(ApiError::bad("packs must be between 1 and 10"));
    }
    let round_packs = draft_generate_round(seed, seats, 0)?;
    let pools: Vec<Value> = (0..seats).map(|_| json!([])).collect();
    let state = json!({
        "seed": seed,
        "seats": seats,
        "packs_per_seat": packs_per_seat,
        "round": 0,
        "round_picks": 0,
        "status": "drafting",
        "round_packs": round_packs,
        "pools": pools,
        "pick_log": [],
    });
    let id = next_id(conn, "drafts", "dr")?;
    conn.execute(
        "INSERT INTO drafts(id, seed, seats, packs_per_seat, round, status, state) VALUES (?1, ?2, ?3, ?4, 0, 'drafting', ?5)",
        params![id, seed as i64, seats as i64, packs_per_seat as i64, state.to_string()],
    )?;
    log_game(
        conn,
        "draft",
        &id,
        "create",
        None,
        &json!({"seed": seed, "seats": seats, "packs": packs_per_seat}),
    )?;
    draft_json(conn, &fetch_draft(conn, &id)?)
}

pub fn draft_status(conn: &Connection, id: &str) -> ApiResult<Value> {
    draft_json(conn, &fetch_draft(conn, id)?)
}

fn best_pick(pack: &[String]) -> Option<(usize, String)> {
    let mut best: Option<(usize, String, i32)> = None;
    for (idx, id) in pack.iter().enumerate() {
        let rating = card_by_id(id).map(card_rating_for_draft).unwrap_or(0);
        let take = match &best {
            None => true,
            Some((_, best_id, best_rating)) => {
                rating > *best_rating || (rating == *best_rating && id < best_id)
            }
        };
        if take {
            best = Some((idx, id.clone(), rating));
        }
    }
    best.map(|(idx, id, _)| (idx, id))
}

pub fn draft_pick(conn: &Connection, id: &str, seat: u32, card_key: &str) -> ApiResult<Value> {
    let mut draft = fetch_draft(conn, id)?;
    if draft.status != "drafting" {
        return Err(ApiError::conflict("draft is already complete"));
    }
    let seats = draft.seats as usize;
    let seat = seat as usize;
    if seat >= seats {
        return Err(ApiError::bad(format!("seat {seat} out of range for {seats} seats")));
    }
    let mut round_packs: Vec<Vec<String>> = draft
        .state
        .get("round_packs")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|pack| {
                    pack.as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    let mut pools: Vec<Vec<String>> = draft
        .state
        .get("pools")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|pool| {
                    pool.as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    if round_packs.len() != seats || pools.len() != seats {
        return Err(ApiError::internal("draft state is inconsistent"));
    }
    let pack = &round_packs[seat];
    if pack.is_empty() {
        return Err(ApiError::conflict("seat pack is empty"));
    }
    let chosen_idx = if card_key == "auto" {
        best_pick(pack).map(|(idx, _)| idx).unwrap_or(0)
    } else {
        let wanted = if let Some(c) = find_card(card_key) {
            c.id.clone()
        } else {
            card_key.to_string()
        };
        let wanted_lower = wanted.to_lowercase();
        pack.iter()
            .position(|id| {
                id == &wanted
                    || id.to_lowercase() == wanted_lower
                    || card_by_id(id)
                        .map(|c| c.name.eq_ignore_ascii_case(card_key))
                        .unwrap_or(false)
            })
            .ok_or_else(|| ApiError::bad(format!("card {card_key} is not in seat {seat}'s pack")))?
    };
    let picked = round_packs[seat].remove(chosen_idx);
    pools[seat].push(picked.clone());
    let mut bot_picks = Vec::new();
    for s in 0..seats {
        if s == seat || round_packs[s].is_empty() {
            continue;
        }
        if let Some((idx, bot_card)) = best_pick(&round_packs[s]) {
            round_packs[s].remove(idx);
            pools[s].push(bot_card.clone());
            bot_picks.push(json!({"seat": s, "card": bot_card, "name": card_by_id(&bot_card).map(|c| c.name.clone())}));
        }
    }
    // Pass remaining packs clockwise.
    let mut rotated: Vec<Vec<String>> = vec![Vec::new(); seats];
    for s in 0..seats {
        rotated[(s + 1) % seats] = round_packs[s].clone();
    }
    let pack_size = rotated.first().map(|p| p.len() + 1).unwrap_or(1);
    let _ = pack_size;
    let mut round = draft.round;
    let mut round_picks = draft.state.get("round_picks").and_then(|v| v.as_u64()).unwrap_or(0) + 1;
    let pack_len_after = rotated.first().map(|p| p.len()).unwrap_or(0);
    let mut status = "drafting".to_string();
    let mut round_completed = false;
    if pack_len_after == 0 {
        round_completed = true;
        if round + 1 >= draft.packs_per_seat {
            status = "complete".into();
        } else {
            round += 1;
            round_picks = 0;
            let generated = draft_generate_round(draft.seed as u64, seats as u32, round as u32)?;
            rotated = generated;
        }
    }
    let mut pick_log = draft
        .state
        .get("pick_log")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    pick_log.push(json!({
        "round": draft.round,
        "seat": seat,
        "card": picked,
        "name": card_by_id(&picked).map(|c| c.name.clone()),
        "bot_picks": bot_picks,
    }));
    let state = json!({
        "seed": draft.seed,
        "seats": draft.seats,
        "packs_per_seat": draft.packs_per_seat,
        "round": round,
        "round_picks": round_picks,
        "status": status,
        "round_packs": rotated
            .into_iter()
            .map(|p| json!(p))
            .collect::<Vec<_>>(),
        "pools": pools.iter().map(|p| json!(p)).collect::<Vec<_>>(),
        "pick_log": pick_log,
    });
    conn.execute(
        "UPDATE drafts SET round = ?1, status = ?2, state = ?3, updated_at = datetime('now') WHERE id = ?4",
        params![round, status, state.to_string(), id],
    )?;
    draft.round = round;
    draft.status = status;
    draft.state = state;
    log_game(
        conn,
        "draft",
        &draft.id,
        "pick",
        None,
        &json!({"seat": seat, "card": picked, "round": draft.round, "round_completed": round_completed}),
    )?;
    let mut out = draft_json(conn, &fetch_draft(conn, &draft.id)?)?;
    if let Some(obj) = out.as_object_mut() {
        obj.insert("picked".into(), json!({"seat": seat, "card": picked, "name": card_by_id(&picked).map(|c| c.name.clone())}));
        obj.insert("bot_picks".into(), json!(bot_picks));
        obj.insert("round_completed".into(), json!(round_completed));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Replay / game log
// ---------------------------------------------------------------------------

pub fn replay_create(conn: &Connection, kind: &str, title: &str, session_id: &str) -> ApiResult<Value> {
    let mut stmt = conn.prepare(
        "SELECT id, session_kind, session_id, kind, actor, payload, created_at FROM game_logs WHERE session_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map(params![session_id], |r| {
        let payload_text: String = r.get(5)?;
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "session_kind": r.get::<_, String>(1)?,
            "session_id": r.get::<_, String>(2)?,
            "kind": r.get::<_, String>(3)?,
            "actor": r.get::<_, Option<String>>(4)?,
            "payload": serde_json::from_str::<Value>(&payload_text).unwrap_or(json!({})),
            "created_at": r.get::<_, String>(6)?,
        }))
    })?;
    let events: Vec<Value> = rows.collect::<Result<Vec<_>, _>>()?;
    if events.is_empty() {
        return Err(ApiError::not_found(format!(
            "no game log events recorded for session {session_id}"
        )));
    }
    let id = next_id(conn, "replays", "rp")?;
    let events_value = Value::Array(events.clone());
    conn.execute(
        "INSERT INTO replays(id, kind, title, session_id, events, event_count) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id,
            kind,
            title,
            session_id,
            events_value.to_string(),
            events.len() as i64
        ],
    )?;
    replay_show(conn, &id)
}

pub fn replay_list(conn: &Connection) -> ApiResult<Value> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, title, session_id, event_count, created_at FROM replays ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, String>(0)?,
            "kind": r.get::<_, String>(1)?,
            "title": r.get::<_, String>(2)?,
            "session_id": r.get::<_, Option<String>>(3)?,
            "event_count": r.get::<_, i64>(4)?,
            "created_at": r.get::<_, String>(5)?,
        }))
    })?;
    let list: Vec<Value> = rows.collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"replays": list, "count": list.len()}))
}

pub fn replay_show(conn: &Connection, id: &str) -> ApiResult<Value> {
    let row = conn
        .query_row(
            "SELECT id, kind, title, session_id, events, event_count, created_at FROM replays WHERE id = ?1",
            params![id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, String>(6)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found(format!("replay {id} not found")))?;
    let events: Value = serde_json::from_str(&row.4)?;
    Ok(json!({
        "id": row.0,
        "kind": row.1,
        "title": row.2,
        "session_id": row.3,
        "event_count": row.5,
        "created_at": row.6,
        "events": events,
        "viewer": format!("/#replay/{}", row.0),
    }))
}

pub fn replay_export(
    conn: &Connection,
    data_dir: &Path,
    id: &str,
    output: &Path,
    format: &str,
) -> ApiResult<Value> {
    let replay = replay_show(conn, id)?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let text = if format == "jsonl" {
        let mut lines = String::new();
        if let Some(events) = replay.get("events").and_then(|v| v.as_array()) {
            for ev in events {
                lines.push_str(&serde_json::to_string(ev)?);
                lines.push('\n');
            }
        }
        lines
    } else if format == "json" {
        serde_json::to_string_pretty(&replay)?
    } else {
        return Err(ApiError::bad("format must be json or jsonl"));
    };
    let mut file = fs::File::create(output)?;
    file.write_all(text.as_bytes())?;
    let sha = sha256_hex(text.as_bytes());
    record_provenance(
        data_dir,
        &format!("replay_export:{}:{}", id, output.display()),
        &sha,
        text.len(),
    )
    .map_err(ApiError::from)?;
    Ok(json!({
        "replay_id": id,
        "path": output.display().to_string(),
        "format": format,
        "event_count": replay.get("event_count"),
        "bytes": text.len(),
        "sha256": sha,
    }))
}

pub fn game_log_list(conn: &Connection, session: Option<&str>) -> ApiResult<Value> {
    let mut events = Vec::new();
    let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Value> {
        let payload_text: String = r.get(5)?;
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "session_kind": r.get::<_, String>(1)?,
            "session_id": r.get::<_, String>(2)?,
            "kind": r.get::<_, String>(3)?,
            "actor": r.get::<_, Option<String>>(4)?,
            "payload": serde_json::from_str::<Value>(&payload_text).unwrap_or(json!({})),
            "created_at": r.get::<_, String>(6)?,
        }))
    };
    if let Some(session_id) = session {
        let mut stmt = conn.prepare(
            "SELECT id, session_kind, session_id, kind, actor, payload, created_at FROM game_logs WHERE session_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![session_id], map_row)?;
        for row in rows {
            events.push(row?);
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT id, session_kind, session_id, kind, actor, payload, created_at FROM game_logs ORDER BY id",
        )?;
        let rows = stmt.query_map([], map_row)?;
        for row in rows {
            events.push(row?);
        }
    }
    Ok(json!({"events": events, "count": events.len()}))
}

// ---------------------------------------------------------------------------
// Multiplayer net rooms
// ---------------------------------------------------------------------------

pub fn net_room_show(conn: &Connection, id: &str) -> ApiResult<Value> {
    let row = conn
        .query_row(
            "SELECT id, name, host, status, state, created_at, updated_at FROM net_rooms WHERE id = ?1",
            params![id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found(format!("net room {id} not found")))?;
    let messages: Vec<Value> = {
        let mut stmt = conn.prepare(
            "SELECT id, user, kind, message, created_at FROM net_messages WHERE room_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![id], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "user": r.get::<_, String>(1)?,
                "kind": r.get::<_, String>(2)?,
                "message": r.get::<_, String>(3)?,
                "created_at": r.get::<_, String>(4)?,
            }))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    Ok(json!({
        "id": row.0,
        "name": row.1,
        "host": row.2,
        "status": row.3,
        "state": serde_json::from_str::<Value>(&row.4)?,
        "messages": messages,
        "created_at": row.5,
        "updated_at": row.6,
    }))
}

pub fn net_room_list(conn: &Connection) -> ApiResult<Value> {
    let mut stmt = conn.prepare("SELECT id, name, host, status, created_at FROM net_rooms ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, String>(0)?,
            "name": r.get::<_, String>(1)?,
            "host": r.get::<_, String>(2)?,
            "status": r.get::<_, String>(3)?,
            "created_at": r.get::<_, String>(4)?,
        }))
    })?;
    let list: Vec<Value> = rows.collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"rooms": list, "count": list.len()}))
}

pub fn net_room_create(conn: &Connection, name: &str, host: &str) -> ApiResult<Value> {
    if name.trim().is_empty() || host.trim().is_empty() {
        return Err(ApiError::bad("name and host must not be empty"));
    }
    let id = next_id(conn, "net_rooms", "nr")?;
    let state = json!({
        "players": [host],
        "actions": [],
        "turn": 1,
        "format": "free-for-all",
        "status": "lobby",
    });
    conn.execute(
        "INSERT INTO net_rooms(id, name, host, status, state) VALUES (?1, ?2, ?3, 'open', ?4)",
        params![id, name, host, state.to_string()],
    )?;
    log_game(
        conn,
        "net",
        &id,
        "room_create",
        Some(host),
        &json!({"name": name, "host": host}),
    )?;
    net_room_show(conn, &id)
}

pub fn net_room_join(conn: &Connection, id: &str, user: &str) -> ApiResult<Value> {
    if user.trim().is_empty() {
        return Err(ApiError::bad("user must not be empty"));
    }
    let room = net_room_show(conn, id)?;
    let mut state = room.get("state").cloned().unwrap_or(json!({}));
    let mut players: Vec<String> = state
        .get("players")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    if !players.iter().any(|p| p == user) {
        players.push(user.to_string());
    }
    if let Some(obj) = state.as_object_mut() {
        obj.insert("players".into(), json!(players));
    }
    conn.execute(
        "UPDATE net_rooms SET state = ?1, updated_at = datetime('now') WHERE id = ?2",
        params![state.to_string(), id],
    )?;
    conn.execute(
        "INSERT INTO net_messages(room_id, user, kind, message) VALUES (?1, ?2, 'join', ?3)",
        params![id, user, format!("{user} joined the room")],
    )?;
    log_game(conn, "net", id, "room_join", Some(user), &json!({"user": user}))?;
    net_room_show(conn, id)
}

pub fn net_room_messages(conn: &Connection, id: &str) -> ApiResult<Value> {
    let room = net_room_show(conn, id)?;
    Ok(json!({"room_id": id, "messages": room.get("messages").cloned().unwrap_or(json!([]))}))
}

pub fn net_room_send(
    conn: &Connection,
    id: &str,
    user: &str,
    kind: &str,
    message: &str,
) -> ApiResult<Value> {
    let _ = net_room_show(conn, id)?;
    if message.trim().is_empty() {
        return Err(ApiError::bad("message must not be empty"));
    }
    conn.execute(
        "INSERT INTO net_messages(room_id, user, kind, message) VALUES (?1, ?2, ?3, ?4)",
        params![id, user, kind, message],
    )?;
    let msg_id = conn.last_insert_rowid();
    conn.execute(
        "UPDATE net_rooms SET updated_at = datetime('now') WHERE id = ?1",
        params![id],
    )?;
    log_game(
        conn,
        "net",
        id,
        "chat",
        Some(user),
        &json!({"user": user, "kind": kind, "message": message}),
    )?;
    Ok(json!({
        "id": msg_id,
        "room_id": id,
        "user": user,
        "kind": kind,
        "message": message,
    }))
}

pub fn net_room_action(conn: &Connection, id: &str, user: &str, action: &Value) -> ApiResult<Value> {
    let room = net_room_show(conn, id)?;
    let mut state = room.get("state").cloned().unwrap_or(json!({}));
    let players: Vec<String> = state
        .get("players")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    if !players.iter().any(|p| p == user) {
        return Err(ApiError::forbidden(format!("user {user} has not joined room {id}")));
    }
    let mut actions = state
        .get("actions")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let seq = actions.len() as i64 + 1;
    actions.push(json!({"seq": seq, "user": user, "action": action}));
    let mut turn = state.get("turn").and_then(|v| v.as_i64()).unwrap_or(1);
    if action.get("op").and_then(|v| v.as_str()) == Some("end_turn") {
        turn += 1;
    }
    if let Some(obj) = state.as_object_mut() {
        obj.insert("actions".into(), json!(actions));
        obj.insert("turn".into(), json!(turn));
        obj.insert("status".into(), json!("playing"));
    }
    conn.execute(
        "UPDATE net_rooms SET state = ?1, status = 'playing', updated_at = datetime('now') WHERE id = ?2",
        params![state.to_string(), id],
    )?;
    log_game(
        conn,
        "net",
        id,
        "action",
        Some(user),
        &json!({"seq": seq, "action": action, "turn": turn}),
    )?;
    let mut out = net_room_show(conn, id)?;
    if let Some(obj) = out.as_object_mut() {
        obj.insert("accepted".into(), json!({"seq": seq, "user": user, "action": action}));
    }
    Ok(out)
}
