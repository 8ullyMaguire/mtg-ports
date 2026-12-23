//! Unit tests proving the P07 parity rows against the real SQLite/rules code.

use crate::fixtures;
use crate::modes;
use crate::rules::{parse_mana_cost, GameState};
use crate::store;
use crate::ui;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn setup() -> (tempfile::TempDir, Connection, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let conn = store::open_and_seed(&path).unwrap();
    (dir, conn, path)
}

fn err_info<T>(result: Result<T, store::ApiError>) -> (u16, String) {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(e) => (e.status, e.code),
    }
}

fn collection_total(conn: &Connection) -> i64 {
    conn.query_row("SELECT COALESCE(SUM(qty), 0) FROM collection", [], |r| r.get(0))
        .unwrap()
}

fn card_names(cards: &Value) -> Vec<String> {
    cards
        .get("card_names")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.get("name").and_then(|n| n.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn p07_rules_engine_script_dsl() {
    // Fixture corpus + script DSL parsing from embedded fixtures only.
    assert_eq!(fixtures::cards().len(), 34);
    let bolt = fixtures::find_card("Lightning Bolt").unwrap();
    assert_eq!(bolt.script.as_deref(), Some("deal_damage 3 target:any"));
    assert_eq!(parse_mana_cost("1BB").unwrap(), (1, vec!["B".into(), "B".into()]));
    assert_eq!(parse_mana_cost("{3}{R}").unwrap(), (3, vec!["R".into()]));

    let puzzles = fixtures::puzzles();
    let puzzle = fixtures::find_in_array(&puzzles, "puzzles", "id", "pz-bolt").unwrap();
    let mut game = GameState::from_definition(puzzle, 0).unwrap();
    let actions = puzzle.get("solution_actions").unwrap().as_array().unwrap().clone();
    let effects = game.run_actions(&actions).unwrap();
    assert_eq!(effects.len(), 1);
    assert_eq!(game.winner, Some(0));
    let summary = game.summary();
    assert_eq!(summary["players"][1]["life"], 0);
    let objective = puzzle.get("objective").unwrap();
    assert!(game.objective_met(objective).unwrap());

    // Pump + combat script DSL path.
    let growth = fixtures::find_in_array(&puzzles, "puzzles", "id", "pz-growth").unwrap();
    let mut game = GameState::from_definition(growth, 0).unwrap();
    let actions = growth.get("solution_actions").unwrap().as_array().unwrap().clone();
    let effects = game.run_actions(&actions).unwrap();
    assert_eq!(effects.len(), 2);
    assert_eq!(game.winner, Some(0));
    assert_eq!(game.summary()["players"][1]["life"], 0);

    // Deterministic duel scenarios + expected-state assertions.
    let scenarios = fixtures::scenarios();
    let starter = fixtures::find_in_array(&scenarios, "scenarios", "id", "starter_duel").unwrap();
    let mut game = GameState::from_definition(starter, 1).unwrap();
    let actions = starter.get("actions").unwrap().as_array().unwrap().clone();
    game.run_actions(&actions).unwrap();
    assert!(game.matches_expected(starter.get("expected").unwrap()));
    assert_eq!(game.summary()["players"][1]["life"], 18);

    let bolt_kill = fixtures::find_in_array(&scenarios, "scenarios", "id", "bolt_kill").unwrap();
    let mut game = GameState::from_definition(bolt_kill, 1).unwrap();
    let actions = bolt_kill.get("actions").unwrap().as_array().unwrap().clone();
    game.run_actions(&actions).unwrap();
    assert!(game.matches_expected(bolt_kill.get("expected").unwrap()));
    assert_eq!(game.winner, Some(0));

    // Deterministic deck shuffle seed.
    let deck_duel = fixtures::find_in_array(&scenarios, "scenarios", "id", "deck_duel").unwrap();
    let mut a = GameState::from_definition(deck_duel, 9).unwrap();
    let mut b = GameState::from_definition(deck_duel, 9).unwrap();
    let actions = deck_duel.get("actions").unwrap().as_array().unwrap().clone();
    let _ = a.run_actions(&actions).unwrap();
    let _ = b.run_actions(&actions).unwrap();
    assert_eq!(a.summary(), b.summary());
    assert!(a.matches_expected(deck_duel.get("expected").unwrap()));
}

#[test]
fn p07_quest_shop_boosters_unlocks() {
    let (_dir, conn, _path) = setup();
    let shop = store::shop_list(&conn).unwrap();
    assert_eq!(shop["gold"], 100);
    assert_eq!(shop["boosters"].as_array().unwrap().len(), 3);
    let booster = |id: &str| {
        shop["boosters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(booster("starter")["unlocked"], true);
    assert_eq!(booster("expert")["unlocked"], false);
    assert_eq!(booster("premium")["unlocked"], false);

    let (status, code) = err_info(store::shop_buy(&conn, "expert"));
    assert_eq!((status, code.as_str()), (403, "forbidden"));
    let bought = store::shop_buy(&conn, "starter").unwrap();
    assert_eq!(bought["gold"], 75);
    assert_eq!(bought["owned"], 1);
    let before = collection_total(&conn);
    let opened = store::shop_open(&conn, "starter").unwrap();
    assert_eq!(opened["cards_added"], 5);
    assert_eq!(opened["cards"].as_array().unwrap().len(), 5);
    assert_eq!(opened["owned"], 0);
    assert!(opened["achievements_unlocked"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["id"] == "pack_rat"));
    // pack_rat rewards 10 gold on top of 25 spent.
    assert_eq!(opened["gold"], 85);
    assert_eq!(collection_total(&conn), before + 5);
    assert_eq!(store::stat_get(&conn, "boosters_opened").unwrap(), 1);

    let (status, code) = err_info(store::shop_open(&conn, "starter"));
    assert_eq!((status, code), (400, "bad_request".to_string()));

    // A duel win unlocks first_win -> expert booster becomes purchasable.
    let duel = modes::duel_run(&conn, "bolt_kill", Some(1)).unwrap();
    assert_eq!(duel["winner"], 0);
    assert!(duel["achievements_unlocked"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["id"] == "first_win"));
    let shop = store::shop_list(&conn).unwrap();
    let expert = shop["boosters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["id"] == "expert")
        .unwrap();
    assert_eq!(expert["unlocked"], true);
    let bought = store::shop_buy(&conn, "expert").unwrap();
    assert_eq!(bought["owned"], 1);
}

#[test]
fn p07_quest_map_events() {
    let (_dir, conn, _path) = setup();
    let status = store::quest_status(&conn).unwrap();
    assert_eq!(status["completed_nodes"], 0);
    assert_eq!(status["quest_complete"], false);
    let chapter1 = &status["chapters"][0];
    assert_eq!(chapter1["nodes"][0]["unlocked"], true);
    assert_eq!(chapter1["nodes"][1]["unlocked"], false);
    assert_eq!(status["chapters"][1]["nodes"][0]["unlocked"], false);

    let (status_code, code) = err_info(store::quest_complete_event(&conn, "event-1-2", "win"));
    assert_eq!((status_code, code.as_str()), (409, "conflict"));
    let (status_code, code) = err_info(store::quest_complete_event(&conn, "event-1-1", "draw"));
    assert_eq!((status_code, code.as_str()), (400, "bad_request"));

    let loss = store::quest_complete_event(&conn, "event-1-1", "loss").unwrap();
    assert_eq!(loss["node_completed"], false);
    assert_eq!(store::quest_status(&conn).unwrap()["completed_nodes"], 0);

    let win = store::quest_complete_event(&conn, "event-1-1", "win").unwrap();
    assert_eq!(win["node_completed"], true);
    assert_eq!(win["reward_gold"], 20);
    assert_eq!(win["reward_cards"][0]["name"], "Grizzly Bears");
    assert_eq!(win["gold"], 120);

    let win2 = store::quest_complete_event(&conn, "event-1-2", "win").unwrap();
    assert_eq!(win2["chapter_completed"], true);
    assert!(win2["unlocked_boosters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "premium"));
    let status = store::quest_status(&conn).unwrap();
    assert_eq!(status["chapters"][0]["completed"], true);
    assert_eq!(status["chapters"][1]["nodes"][0]["unlocked"], true);
    let shop = store::shop_list(&conn).unwrap();
    let premium = shop["boosters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["id"] == "premium")
        .unwrap();
    assert_eq!(premium["unlocked"], true);

    let _ = store::quest_complete_event(&conn, "event-2-1", "win").unwrap();
    let final_ev = store::quest_complete_event(&conn, "event-2-2", "win").unwrap();
    assert_eq!(final_ev["quest_complete"], true);
    assert_eq!(final_ev["gold"], 290);
    assert_eq!(store::stat_get(&conn, "quest_events_won").unwrap(), 4);
    assert_eq!(store::stat_get(&conn, "quests_completed").unwrap(), 1);
    let (status_code, code) = err_info(store::quest_complete_event(&conn, "event-1-1", "win"));
    assert_eq!((status_code, code.as_str()), (409, "conflict"));
}

#[test]
fn p07_puzzle_solution_check() {
    let (_dir, conn, _path) = setup();
    let list = modes::puzzle_list(&conn).unwrap();
    assert_eq!(list["count"], 3);
    assert_eq!(list["puzzles"][0]["solved"], false);

    let puzzle = modes::puzzle_show(&conn, "pz-bolt").unwrap();
    let solution = puzzle["solution_actions"].clone();
    assert!(solution.is_array());
    let solved = modes::puzzle_check(&conn, "pz-bolt", &solution).unwrap();
    assert_eq!(solved["solved"], true);
    assert_eq!(solved["legal"], true);
    assert_eq!(solved["objective_met"], true);
    assert_eq!(solved["reward_gold"], 20);
    // puzzle_solver achievement gives +50.
    assert_eq!(solved["gold"], 170);
    assert!(solved["achievements_unlocked"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["id"] == "puzzle_solver"));

    let repeat = modes::puzzle_check(&conn, "pz-bolt", &solution).unwrap();
    assert_eq!(repeat["solved"], true);
    assert_eq!(repeat["reward_gold"], 0);
    assert_eq!(repeat["gold"], 170);

    // Illegal action: Shock is not in hand.
    let illegal = modes::puzzle_check(
        &conn,
        "pz-bolt",
        &json!([{"op": "cast", "card": "Shock", "target": {"kind": "player", "index": 1}}]),
    )
    .unwrap();
    assert_eq!(illegal["solved"], false);
    assert_eq!(illegal["legal"], false);
    assert!(illegal["error"].as_str().unwrap().contains("not in hand"));

    let combat_puzzle = modes::puzzle_show(&conn, "pz-combat").unwrap();
    let solved = modes::puzzle_check(&conn, "pz-combat", &combat_puzzle["solution_actions"]).unwrap();
    assert_eq!(solved["solved"], true);

    let growth = modes::puzzle_show(&conn, "pz-growth").unwrap();
    let solved = modes::puzzle_check(&conn, "pz-growth", &growth["solution_actions"]).unwrap();
    assert_eq!(solved["solved"], true);
    assert_eq!(store::stat_get(&conn, "puzzles_solved").unwrap(), 3);

    let (status, code) = err_info(modes::puzzle_show(&conn, "missing"));
    assert_eq!((status, code.as_str()), (404, "not_found"));
}

#[test]
fn p07_tutorial_lessons() {
    let (_dir, conn, _path) = setup();
    let list = modes::tutorial_list(&conn).unwrap();
    assert_eq!(list["count"], 2);
    let started = modes::tutorial_start(&conn, "tut-1").unwrap();
    assert_eq!(started["progress"]["step"], 0);
    assert_eq!(started["progress"]["completed"], false);

    let (status, code) =
        err_info(modes::tutorial_step(&conn, "tut-1", &json!({"op": "play_land", "card": "Mountain"})));
    assert_eq!((status, code.as_str()), (400, "unexpected_action"));

    let step = modes::tutorial_step(&conn, "tut-1", &json!({"op": "play_land", "card": "Forest"})).unwrap();
    assert_eq!(step["step"], 1);
    assert_eq!(step["completed"], false);
    let step = modes::tutorial_step(&conn, "tut-1", &json!({"op": "cast", "card": "Grizzly Bears"})).unwrap();
    assert_eq!(step["step"], 2);
    let done = modes::tutorial_step(&conn, "tut-1", &json!({"op": "combat"})).unwrap();
    assert_eq!(done["completed"], true);
    assert_eq!(done["reward_gold"], 15);
    // student achievement rewards +25.
    assert_eq!(done["gold"], 140);
    assert!(done["achievements_unlocked"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["id"] == "student"));
    let (status, code) = err_info(modes::tutorial_step(&conn, "tut-1", &json!({"op": "combat"})));
    assert_eq!((status, code.as_str()), (409, "conflict"));

    let _ = modes::tutorial_start(&conn, "tut-2").unwrap();
    let _ = modes::tutorial_step(&conn, "tut-2", &json!({"op": "play_land", "card": "Mountain"})).unwrap();
    let _ = modes::tutorial_step(&conn, "tut-2", &json!({"op": "cast", "card": "Lightning Bolt"})).unwrap();
    let done2 = modes::tutorial_step(&conn, "tut-2", &json!({"op": "end_turn"})).unwrap();
    assert_eq!(done2["completed"], true);
    assert_eq!(done2["reward_gold"], 15);
    assert_eq!(store::stat_get(&conn, "tutorials_completed").unwrap(), 2);
}

#[test]
fn p07_gauntlet_run() {
    let (_dir, conn, _path) = setup();
    let list = modes::gauntlet_list().unwrap();
    assert_eq!(list["count"], 2);
    let show = modes::gauntlet_show("gauntlet-core").unwrap();
    assert_eq!(show["rounds"], 3);

    let run = modes::gauntlet_start(&conn, "gauntlet-core", Some(42)).unwrap();
    assert_eq!(run["status"], "in_progress");
    assert_eq!(run["round"], 0);
    assert_eq!(run["wins"], 0);
    assert_eq!(run["current_opponent"]["name"], "Bram");
    let run_id = run["run_id"].as_str().unwrap().to_string();

    let loss_run = modes::gauntlet_start(&conn, "gauntlet-core", Some(43)).unwrap();
    let loss_id = loss_run["run_id"].as_str().unwrap().to_string();
    let lost = modes::gauntlet_play_round(&conn, &loss_id, "loss").unwrap();
    assert_eq!(lost["status"], "eliminated");
    assert_eq!(lost["losses"], 1);
    assert_eq!(lost["trophy"], false);
    let (status, code) = err_info(modes::gauntlet_play_round(&conn, &loss_id, "win"));
    assert_eq!((status, code.as_str()), (409, "conflict"));

    let round1 = modes::gauntlet_play_round(&conn, &run_id, "win").unwrap();
    assert_eq!(round1["round"], 1);
    assert_eq!(round1["wins"], 1);
    assert_eq!(round1["current_opponent"]["name"], "Ilya");
    let (status, code) = err_info(modes::gauntlet_play_round(&conn, &run_id, "draw"));
    assert_eq!((status, code.as_str()), (400, "bad_request"));
    let round2 = modes::gauntlet_play_round(&conn, &run_id, "win").unwrap();
    assert_eq!(round2["round"], 2);
    assert_eq!(round2["current_opponent"]["name"], "Sora");
    let rd3 = modes::gauntlet_play_round(&conn, &run_id, "win").unwrap();
    assert_eq!(rd3["status"], "complete");
    assert_eq!(rd3["round"], 3);
    assert_eq!(rd3["wins"], 3);
    assert_eq!(rd3["trophy"], true);
    assert_eq!(modes::gauntlet_status(&conn, &run_id).unwrap()["status"], "complete");
}

#[test]
fn p07_gauntlet_trophy() {
    let (_dir, conn, _path) = setup();
    let run = modes::gauntlet_start(&conn, "gauntlet-core", Some(7)).unwrap();
    let run_id = run["run_id"].as_str().unwrap().to_string();
    let _ = modes::gauntlet_play_round(&conn, &run_id, "win").unwrap();
    let _ = modes::gauntlet_play_round(&conn, &run_id, "win").unwrap();
    let final_round = modes::gauntlet_play_round(&conn, &run_id, "win").unwrap();
    assert_eq!(final_round["trophy"], true);
    assert_eq!(final_round["trophy_name"], "Core Trophy");
    assert_eq!(final_round["reward_gold"], 75);
    // 100 starting + 75 trophy + 100 champion achievement.
    assert_eq!(final_round["gold"], 275);
    assert!(final_round["achievements_unlocked"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["id"] == "champion"));
    let trophies = modes::trophies_list(&conn).unwrap();
    assert_eq!(trophies["count"], 1);
    assert_eq!(trophies["trophies"][0]["name"], "Core Trophy");
    assert_eq!(trophies["trophies"][0]["source"], "gauntlet:gauntlet-core");
    assert_eq!(trophies["gauntlet_trophies"], 1);
    let profile = store::profile_show(&conn).unwrap();
    assert_eq!(profile["gauntlet_history"].as_array().unwrap().len(), 1);
    assert_eq!(profile["gauntlet_history"][0]["trophy"], true);
    let (status, code) = err_info(modes::gauntlet_play_round(&conn, &run_id, "win"));
    assert_eq!((status, code.as_str()), (409, "conflict"));

    // A limited gauntlet also progresses to its own trophy.
    let limited = modes::gauntlet_start(&conn, "gauntlet-limited", Some(8)).unwrap();
    let lid = limited["run_id"].as_str().unwrap().to_string();
    let _ = modes::gauntlet_play_round(&conn, &lid, "win").unwrap();
    let done = modes::gauntlet_play_round(&conn, &lid, "win").unwrap();
    assert_eq!(done["trophy"], true);
    assert_eq!(done["trophy_name"], "Limited Trophy");
    assert_eq!(modes::trophies_list(&conn).unwrap()["count"], 2);
}

#[test]
fn p07_planar_conquest() {
    let (_dir, conn, _path) = setup();
    let list = modes::planar_list().unwrap();
    assert_eq!(list["campaigns"].as_array().unwrap().len(), 1);
    let show = modes::planar_show("conquest-core").unwrap();
    assert_eq!(show["planes"].as_array().unwrap().len(), 4);

    let run = modes::planar_start(&conn, "conquest-core", Some(5)).unwrap();
    let run_id = run["run_id"].as_str().unwrap().to_string();
    assert_eq!(run["current_plane"], "plane-forest");
    assert_eq!(run["conquered"].as_array().unwrap().len(), 0);
    assert_eq!(run["can_move"], false);

    let (status, code) = err_info(modes::planar_move(&conn, &run_id, "plane-mountain"));
    assert_eq!((status, code.as_str()), (409, "conflict"));

    let conquered = modes::planar_conquer(&conn, &run_id, "win").unwrap();
    assert_eq!(conquered["conquered"].as_array().unwrap().len(), 1);
    assert_eq!(conquered["can_move"], true);
    assert_eq!(conquered["reward_gold"], 15);
    assert_eq!(conquered["gold"], 115);
    let (status, code) = err_info(modes::planar_conquer(&conn, &run_id, "win"));
    assert_eq!((status, code.as_str()), (409, "conflict"));

    let moved = modes::planar_move(&conn, &run_id, "plane-mountain").unwrap();
    assert_eq!(moved["current_plane"], "plane-mountain");
    assert_eq!(moved["moves"], 1);
    let loss = modes::planar_conquer(&conn, &run_id, "loss").unwrap();
    assert_eq!(loss["conquered"].as_array().unwrap().len(), 1);
    let _ = modes::planar_conquer(&conn, &run_id, "win").unwrap();
    let (status, code) = err_info(modes::planar_move(&conn, &run_id, "plane-island"));
    assert_eq!((status, code.as_str()), (400, "bad_request"));
    let (status, code) = err_info(modes::planar_move(&conn, &run_id, "plane-nowhere"));
    assert_eq!((status, code.as_str()), (404, "not_found"));
    let moved2 = modes::planar_move(&conn, &run_id, "plane-throne").unwrap();
    assert_eq!(moved2["current_plane"], "plane-throne");
    assert_eq!(moved2["moves"], 2);
    let final_run = modes::planar_conquer(&conn, &run_id, "win").unwrap();
    assert_eq!(final_run["status"], "complete");
    assert_eq!(final_run["trophy_name"], "Planar Crown");
    assert_eq!(final_run["reward_gold"], 150);
    assert_eq!(final_run["gold"], 290);
    assert_eq!(final_run["conquered"].as_array().unwrap().len(), 3);
    assert_eq!(modes::trophies_list(&conn).unwrap()["count"], 1);
    let (status, code) = err_info(modes::planar_move(&conn, &run_id, "plane-island"));
    assert_eq!((status, code.as_str()), (409, "conflict"));
}

#[test]
fn p07_game_variants() {
    let (_dir, conn, _path) = setup();
    let list = modes::variant_list().unwrap();
    assert_eq!(list["variants"].as_array().unwrap().len(), 4);
    assert_eq!(list["schemes"].as_array().unwrap().len(), 3);
    assert_eq!(list["avatars"].as_array().unwrap().len(), 2);
    assert_eq!(list["commanders"].as_array().unwrap().len(), 2);

    let planechase = modes::variant_start(&conn, "planechase", "Alice,Bob", None, None, Some(7)).unwrap();
    let state = &planechase["state"];
    assert_eq!(state["variant"], "planechase");
    assert_eq!(state["players"][0]["life"], 20);
    assert_eq!(state["players"][1]["life"], 20);
    assert_eq!(state["plane_deck_count"], 3);
    assert_eq!(state["plane_deck"].as_array().unwrap().len(), 3);
    assert!(state["current_plane"]["id"].as_str().unwrap().starts_with("plane-"));
    assert_eq!(state["planar_die"], "blank");
    let again = modes::variant_start(&conn, "planechase", "Alice,Bob", None, None, Some(7)).unwrap();
    assert_eq!(state["current_plane"]["id"], again["state"]["current_plane"]["id"]);
    let game_id = planechase["game_id"].as_str().unwrap();
    let fetched = modes::variant_status(&conn, game_id).unwrap();
    assert_eq!(fetched["variant_id"], "planechase");
    assert_eq!(fetched["state"]["variant"], "planechase");

    let archenemy =
        modes::variant_start(&conn, "archenemy", "Alice,Bob,Carol", None, None, Some(3)).unwrap();
    let state = &archenemy["state"];
    assert_eq!(state["archenemy"], "Alice");
    assert_eq!(state["players"][0]["life"], 40);
    assert_eq!(state["players"][0]["role"], "archenemy");
    assert_eq!(state["players"][1]["life"], 20);
    assert_eq!(state["players"][1]["role"], "hero");
    assert_eq!(state["scheme_deck_count"], 3);
    assert_eq!(state["schemes_set"], 0);

    let vanguard =
        modes::variant_start(&conn, "vanguard", "Alice,Bob", Some("av-sorin"), None, None).unwrap();
    let state = &vanguard["state"];
    assert_eq!(state["avatar"]["id"], "av-sorin");
    assert_eq!(state["players"][0]["life"], 18);
    assert_eq!(state["players"][0]["hand_size"], 8);
    assert_eq!(state["players"][1]["life"], 18);
    let jaya =
        modes::variant_start(&conn, "vanguard", "Alice,Bob", Some("av-jaya"), None, None).unwrap();
    assert_eq!(jaya["state"]["players"][0]["life"], 22);
    assert_eq!(jaya["state"]["players"][0]["hand_size"], 7);

    let commander = modes::variant_start(
        &conn,
        "commander",
        "Alice,Bob",
        None,
        Some("cmd-kaalia"),
        Some(2),
    )
    .unwrap();
    let state = &commander["state"];
    assert_eq!(state["players"][0]["life"], 40);
    assert_eq!(state["players"][0]["command_zone"][0], "Kaalia of the Vast");
    assert_eq!(state["players"][0]["commander_tax"], 0);
    assert_eq!(state["commander_damage_threshold"], 21);
    assert_eq!(state["commander_damage"]["Alice"]["Bob"], 0);
    assert_eq!(state["commander_damage"]["Bob"]["Alice"], 0);
    let atraxa = modes::variant_start(
        &conn,
        "commander",
        "Alice,Bob",
        None,
        Some("cmd-atraxa"),
        None,
    )
    .unwrap();
    assert_eq!(
        atraxa["state"]["players"][0]["command_zone"][0],
        "Atraxa, Praetors' Voice"
    );

    let (status, code) =
        err_info(modes::variant_start(&conn, "vanguard", "Alice", None, None, None));
    assert_eq!((status, code.as_str()), (400, "bad_request"));
    let (status, code) =
        err_info(modes::variant_start(&conn, "commander", "Alice,Bob", None, Some("missing"), None));
    assert_eq!((status, code.as_str()), (404, "not_found"));
}

#[test]
fn p07_ai_tiers_deckbuilding() {
    let (_dir, conn, _path) = setup();
    let ai = modes::ai_difficulties().unwrap();
    let diffs = ai["difficulties"].as_array().unwrap();
    assert_eq!(diffs.len(), 4);
    let easy = diffs.iter().find(|d| d["id"] == "easy").unwrap();
    let hard = diffs.iter().find(|d| d["id"] == "hard").unwrap();
    assert!((easy["mistake_rate"].as_f64().unwrap() - 0.4).abs() < 1e-9);
    assert_eq!(hard["mistake_rate"], 0.0);
    assert_eq!(easy["lookahead"], 0);
    assert_eq!(hard["lookahead"], 2);
    assert!(easy["attack_threshold"].as_i64().unwrap() < hard["attack_threshold"].as_i64().unwrap());

    let state = json!({
        "opponent_life": 3,
        "seed": 1,
        "hand": ["Lightning Bolt", "Mountain"],
        "battlefield": [{"card": "Mountain"}],
    });
    let hard_pick = modes::ai_choose("hard", &state).unwrap();
    assert_eq!(hard_pick["action"]["op"], "cast");
    assert_eq!(hard_pick["action"]["card"], "Lightning Bolt");
    assert_eq!(hard_pick["mistake_applied"], false);
    assert_eq!(hard_pick["score"], hard_pick["best_score"]);

    // Find a seed where easy makes a deterministic mistake and verify it scores lower.
    let mut easy_mistake_seen = false;
    for seed in 0..200u64 {
        let mut s = state.clone();
        s["seed"] = json!(seed);
        let pick = modes::ai_choose("easy", &s).unwrap();
        if pick["mistake_applied"] == true {
            easy_mistake_seen = true;
            assert!(pick["score"].as_i64().unwrap() < pick["best_score"].as_i64().unwrap());
            assert_ne!(pick["chosen"], "cast:Lightning Bolt");
            break;
        }
    }
    assert!(easy_mistake_seen, "easy difficulty never applied a deterministic mistake");
    let hard_never = (0..100u64).all(|seed| {
        let mut s = state.clone();
        s["seed"] = json!(seed);
        modes::ai_choose("hard", &s).unwrap()["mistake_applied"] == false
    });
    assert!(hard_never);

    let built = modes::ai_build_deck(&conn, "R,G", "constructed", 7).unwrap();
    assert_eq!(built["format"], "constructed");
    assert_eq!(built["deck_size"], 60);
    assert_eq!(built["lands"], 20);
    assert_eq!(built["stats"]["total_cards"], 60);
    assert_eq!(built["stats"]["legal_constructed"], true);
    assert_eq!(built["stats"]["copy_limit_ok"], true);
    assert_eq!(built["stats"]["lands"], 20);
    assert!(built["stats"]["colors"]["R"].as_i64().unwrap() > 0);
    assert!(built["stats"]["colors"]["G"].as_i64().unwrap() > 0);
    assert_eq!(built["stats"]["colors"]["U"], 0);
    let cards = built["cards"].as_object().unwrap();
    assert!(cards.values().map(|v| v.as_i64().unwrap()).sum::<i64>() == 60);
    for (id, qty) in cards {
        let card = fixtures::card_by_id(id).unwrap();
        assert!(card.colors.is_empty() || card.colors.iter().all(|c| c == "R" || c == "G"));
        if card.rarity != "basic" {
            assert!(qty.as_i64().unwrap() <= 4);
        }
    }
    assert_eq!(card_names(&built).len(), cards.len());
    let built_again = modes::ai_build_deck(&conn, "R,G", "constructed", 7).unwrap();
    assert_eq!(built["cards"], built_again["cards"]);

    let limited = modes::ai_build_deck(&conn, "W,U", "limited", 3).unwrap();
    assert_eq!(limited["deck_size"], 40);
    assert_eq!(limited["lands"], 16);
    assert_eq!(limited["stats"]["total_cards"], 40);
    assert_eq!(limited["stats"]["legal_limited"], true);
    let (status, code) = err_info(modes::ai_build_deck(&conn, "X", "constructed", 1));
    assert_eq!((status, code.as_str()), (400, "bad_request"));
    let (status, code) = err_info(modes::ai_build_deck(&conn, "R,G", "draftcube", 1));
    assert_eq!((status, code.as_str()), (400, "bad_request"));
    let (status, code) = err_info(modes::ai_choose("impossible", &state));
    assert_eq!((status, code.as_str()), (404, "not_found"));
}

#[test]
fn p07_deck_editor_browser_ui() {
    let (_dir, conn, _path) = setup();
    let bolt_results = store::cards_search(&conn, Some("Bolt"), None, None, None, None).unwrap();
    assert!(bolt_results["total_cards"].as_u64().unwrap() >= 1);
    assert!(bolt_results["cards"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["name"] == "Lightning Bolt"));
    let red_creatures =
        store::cards_search(&conn, None, Some("R"), Some("Creature"), None, None).unwrap();
    assert!(red_creatures["total_cards"].as_u64().unwrap() >= 3);
    for card in red_creatures["cards"].as_array().unwrap() {
        assert!(card["type_line"].as_str().unwrap().to_lowercase().contains("creature"));
    }
    let rares = store::cards_search(&conn, None, None, None, Some("rare"), None).unwrap();
    assert_eq!(rares["total_cards"], 4);
    let limited = store::cards_search(&conn, None, None, None, None, Some(2)).unwrap();
    assert_eq!(limited["total_cards"], 34);
    assert_eq!(limited["cards"].as_array().unwrap().len(), 2);

    let raw = store::card_get_raw(&conn, "fx-017").unwrap();
    let idx = fixtures::cards().iter().position(|c| c.id == "fx-017").unwrap();
    assert_eq!(raw, fixtures::card_lines()[idx]);
    assert_eq!(store::card_get(&conn, "Lightning Bolt").unwrap()["name"], "Lightning Bolt");
    let (status, code) = err_info(store::card_get(&conn, "No Such Card"));
    assert_eq!((status, code.as_str()), (404, "not_found"));

    let deck = modes::deck_create(&conn, "Test Deck", "constructed").unwrap();
    let deck_id = deck["id"].as_str().unwrap().to_string();
    assert_eq!(deck["total_cards"], 0);
    let _ = modes::deck_add(&conn, &deck_id, "Lightning Bolt", 4).unwrap();
    let _ = modes::deck_add(&conn, &deck_id, "Mountain", 20).unwrap();
    let _ = modes::deck_add(&conn, &deck_id, "Grizzly Bears", 4).unwrap();
    let stats = modes::deck_stats(&conn, &deck_id).unwrap();
    assert_eq!(stats["stats"]["total_cards"], 28);
    assert_eq!(stats["stats"]["unique_cards"], 3);
    assert_eq!(stats["stats"]["lands"], 20);
    assert_eq!(stats["stats"]["creatures"], 4);
    assert_eq!(stats["stats"]["spells"], 8);
    assert_eq!(stats["stats"]["colors"]["R"], 4);
    assert_eq!(stats["stats"]["colors"]["G"], 4);
    assert_eq!(stats["stats"]["mana_curve"]["1"], 4);
    assert_eq!(stats["stats"]["mana_curve"]["2"], 4);
    assert_eq!(stats["stats"]["average_mana_value"], 1.5);
    assert_eq!(stats["stats"]["copy_limit_ok"], true);
    assert_eq!(stats["stats"]["legal_constructed"], false);
    let after_remove = modes::deck_remove(&conn, &deck_id, "Lightning Bolt", 2).unwrap();
    assert_eq!(after_remove["cards"]["fx-017"], 2);
    let (status, code) = err_info(modes::deck_remove(&conn, &deck_id, "Lightning Bolt", 99));
    assert_eq!((status, code.as_str()), (400, "bad_request"));
    let list = modes::deck_list(&conn).unwrap();
    assert_eq!(list["count"], 1);

    let generated = modes::deck_generate(&conn, "Generated", "R,G", "constructed", 7).unwrap();
    assert_eq!(generated["total_cards"], 60);
    assert_eq!(generated["stats"]["legal_constructed"], true);
    assert_eq!(generated["generation"]["colors"], "R,G");
    let deleted = modes::deck_delete(&conn, deck_id.as_str()).unwrap();
    assert_eq!(deleted["deleted"], true);
    let (status, code) = err_info(modes::deck_delete(&conn, deck_id.as_str()));
    assert_eq!((status, code.as_str()), (404, "not_found"));

    let html = ui::INDEX_HTML;
    for needle in [
        "Forge port (P07)",
        "Shop",
        "Quest",
        "Puzzle",
        "Tutorial",
        "Gauntlet",
        "Planar Conquest",
        "Variants",
        "AI &amp; Decks",
        "Limited",
        "Replay",
        "Net",
        "Profile",
        "shopBuy",
        "puzzleCheck",
        "gauntletStart",
        "replayShow",
        "netCreate",
        "deckGenerate",
        "Provenance",
    ] {
        assert!(html.contains(needle), "embedded UI missing {needle}");
    }
    assert!(!html.contains("cdn."));
    assert!(!html.contains("https://"));
}

#[test]
fn p07_constructed_lobby_ui() {
    let html = ui::INDEX_HTML;
    for needle in [
        "Play Mode: Constructed",
        "id=\"duelRun\"",
        "id=\"duelScenario\"",
        "id=\"duelSeed\"",
        "id=\"duelOut\"",
        "role=\"tablist\"",
        "aria-selected=\"true\"",
        "aria-live=\"polite\"",
        ":focus-visible",
        "@media(max-width:820px)",
        "Skip to main content",
    ] {
        assert!(html.contains(needle), "embedded UI missing {needle}");
    }
    // Every form control must have an explicit label association.
    for pat in ["<input id=\"", "<select id=\"", "<textarea id=\""] {
        let mut pos = 0;
        while let Some(found) = html[pos..].find(pat) {
            let start = pos + found + pat.len();
            let end = start + html[start..].find('"').expect("unterminated id attribute");
            let id = &html[start..end];
            assert!(
                html.contains(&format!("for=\"{id}\"")),
                "form control {id} has no label[for]"
            );
            pos = end;
        }
    }
    // Every ARIA tab controls an existing panel, and exactly one starts active.
    let mut tab_count = 0;
    let mut pos = 0;
    while let Some(found) = html[pos..].find("<button role=\"tab\"") {
        tab_count += 1;
        let chunk = &html[pos + found..];
        let controls_at = chunk
            .find("aria-controls=\"")
            .expect("tab without aria-controls")
            + "aria-controls=\"".len();
        let controls_end = controls_at
            + chunk[controls_at..].find('"').expect("unterminated aria-controls");
        let panel_id = &chunk[controls_at..controls_end];
        assert!(
            html.contains(&format!("id=\"{panel_id}\"")),
            "tab controls missing panel {panel_id}"
        );
        pos += found + 18;
    }
    assert_eq!(tab_count, 13);
    assert_eq!(html.matches("aria-selected=\"true\"").count(), 1);
    assert_eq!(html.matches("class=\"panel active\"").count(), 1);
    assert_eq!(html.matches("class=\"panel\"").count() + 1, tab_count);
}

#[test]
fn p07_limited_sealed_draft() {
    let (_dir, conn, _path) = setup();
    let sealed = modes::limited_sealed(&conn, 7, 6, "starter").unwrap();
    assert_eq!(sealed["pool_size"], 30);
    assert_eq!(sealed["deck"]["total_cards"], 40);
    assert_eq!(sealed["deck"]["stats"]["total_cards"], 40);
    assert_eq!(sealed["deck"]["stats"]["lands"], 16);
    let unique_pool = sealed["pool"].as_array().unwrap().len();
    assert!((5..=30).contains(&unique_pool), "unexpected unique pool size {unique_pool}");
    let pool_total: i64 = sealed["pool_counts"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_i64().unwrap())
        .sum();
    assert_eq!(pool_total, 30);
    let sealed_again = modes::limited_sealed(&conn, 7, 6, "starter").unwrap();
    assert_eq!(sealed["pool_counts"], sealed_again["pool_counts"]);
    assert_eq!(sealed["deck"]["cards"], sealed_again["deck"]["cards"]);
    assert_ne!(sealed["session_id"], sealed_again["session_id"]);
    let (status, code) = err_info(modes::limited_sealed(&conn, 7, 6, "missing"));
    assert_eq!((status, code.as_str()), (404, "not_found"));

    let draft = modes::draft_create(&conn, 7, 2, 2).unwrap();
    let draft_id = draft["draft_id"].as_str().unwrap().to_string();
    assert_eq!(draft["status"], "drafting");
    assert_eq!(draft["round"], 0);
    assert_eq!(draft["round_packs"].as_array().unwrap().len(), 2);
    assert_eq!(draft["round_packs"][0]["count"], 5);
    assert_eq!(draft["round_packs"][1]["count"], 5);
    let mut current = draft;
    let mut picks = 0;
    while current["status"] == "drafting" && picks < 50 {
        current = modes::draft_pick(&conn, &draft_id, 0, "auto").unwrap();
        picks += 1;
    }
    assert_eq!(picks, 10);
    assert_eq!(current["status"], "complete");
    assert_eq!(current["pools"][0]["count"], 10);
    assert_eq!(current["pools"][1]["count"], 10);
    assert_eq!(current["pick_log"].as_array().unwrap().len(), 10);
    assert!(current["round_packs"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["count"] == 0));
    let (status, code) = err_info(modes::draft_pick(&conn, &draft_id, 0, "auto"));
    assert_eq!((status, code.as_str()), (409, "conflict"));

    // Deterministic bot/draft result with another seed-identical session.
    let draft2 = modes::draft_create(&conn, 7, 2, 2).unwrap();
    let id2 = draft2["draft_id"].as_str().unwrap().to_string();
    let mut current2 = draft2;
    while current2["status"] == "drafting" {
        current2 = modes::draft_pick(&conn, &id2, 0, "auto").unwrap();
    }
    assert_eq!(current["pools"][0]["cards"], current2["pools"][0]["cards"]);
    assert_eq!(current["pools"][1]["cards"], current2["pools"][1]["cards"]);

    let draft3 = modes::draft_create(&conn, 11, 2, 1).unwrap();
    let id3 = draft3["draft_id"].as_str().unwrap().to_string();
    let first_pack = draft3["round_packs"][0]["cards"].as_array().unwrap();
    let any_card = first_pack[0]["id"].as_str().unwrap().to_string();
    let picked = modes::draft_pick(&conn, &id3, 0, &any_card).unwrap();
    assert_eq!(picked["picked"]["card"], any_card);
    let (status, code) = err_info(modes::draft_pick(&conn, &id3, 0, "Not A Card"));
    assert_eq!((status, code.as_str()), (400, "bad_request"));
    let (status, code) = err_info(modes::draft_pick(&conn, &id3, 9, "auto"));
    assert_eq!((status, code.as_str()), (400, "bad_request"));
}

#[test]
fn p07_net_rooms_clients() {
    let (_dir, conn, _path) = setup();
    let room = modes::net_room_create(&conn, "Smoke Table", "alice").unwrap();
    let room_id = room["id"].as_str().unwrap().to_string();
    assert_eq!(room["state"]["players"], json!(["alice"]));
    assert_eq!(room["status"], "open");
    let list = modes::net_room_list(&conn).unwrap();
    assert_eq!(list["count"], 1);

    let joined = modes::net_room_join(&conn, &room_id, "bob").unwrap();
    assert_eq!(joined["state"]["players"], json!(["alice", "bob"]));
    assert!(joined["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["kind"] == "join" && m["user"] == "bob"));
    let sent = modes::net_room_send(&conn, &room_id, "bob", "chat", "hello table").unwrap();
    assert_eq!(sent["message"], "hello table");
    let messages = modes::net_room_messages(&conn, &room_id).unwrap();
    assert!(messages["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["message"] == "hello table"));

    let act = modes::net_room_action(&conn, &room_id, "bob", &json!({"op": "play_land", "card": "Mountain"}))
        .unwrap();
    assert_eq!(act["state"]["actions"].as_array().unwrap().len(), 1);
    assert_eq!(act["state"]["turn"], 1);
    assert_eq!(act["accepted"]["user"], "bob");
    let act2 = modes::net_room_action(&conn, &room_id, "alice", &json!({"op": "end_turn"})).unwrap();
    assert_eq!(act2["state"]["actions"].as_array().unwrap().len(), 2);
    assert_eq!(act2["state"]["turn"], 2);
    let (status, code) =
        err_info(modes::net_room_action(&conn, &room_id, "charlie", &json!({"op": "end_turn"})));
    assert_eq!((status, code.as_str()), (403, "forbidden"));
    let (status, code) = err_info(modes::net_room_show(&conn, "nr-99"));
    assert_eq!((status, code.as_str()), (404, "not_found"));

    let log = modes::game_log_list(&conn, Some(&room_id)).unwrap();
    assert!(log["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["session_kind"] == "net" && e["kind"] == "chat"));
}

#[test]
fn p07_replay_export_log() {
    let (_dir, conn, path) = setup();
    let duel = modes::duel_run(&conn, "bolt_kill", Some(1)).unwrap();
    let duel_id = duel["duel_id"].as_str().unwrap().to_string();
    let log = modes::game_log_list(&conn, Some(&duel_id)).unwrap();
    assert!(log["count"].as_u64().unwrap() >= 4);
    let replay = modes::replay_create(&conn, "duel", "Bolt kill replay", &duel_id).unwrap();
    let replay_id = replay["id"].as_str().unwrap().to_string();
    assert_eq!(replay["kind"], "duel");
    assert_eq!(replay["title"], "Bolt kill replay");
    assert_eq!(replay["event_count"], log["count"]);
    assert!(!replay["events"].as_array().unwrap().is_empty());
    assert_eq!(replay["viewer"], format!("/#replay/{replay_id}"));
    assert_eq!(modes::replay_list(&conn).unwrap()["count"], 1);
    assert_eq!(modes::replay_show(&conn, &replay_id).unwrap()["event_count"], log["count"]);

    let out_json = path.join("replay.json");
    let exported = modes::replay_export(&conn, &path, &replay_id, &out_json, "json").unwrap();
    assert_eq!(exported["event_count"], log["count"]);
    let text = fs::read_to_string(&out_json).unwrap();
    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed["events"].as_array().unwrap().len(), log["count"].as_u64().unwrap() as usize);

    let out_jsonl = path.join("replay.jsonl");
    let exported_lines = modes::replay_export(&conn, &path, &replay_id, &out_jsonl, "jsonl").unwrap();
    assert_eq!(exported_lines["format"], "jsonl");
    let lines = fs::read_to_string(&out_jsonl).unwrap();
    assert_eq!(lines.lines().count(), log["count"].as_u64().unwrap() as usize);
    for line in lines.lines() {
        let _: Value = serde_json::from_str(line).unwrap();
    }
    let provenance = fs::read_to_string(path.join("provenance.jsonl")).unwrap();
    assert!(provenance.contains("replay_export"));
    let (status, code) = err_info(modes::replay_create(&conn, "duel", "missing", "no-such-session"));
    assert_eq!((status, code.as_str()), (404, "not_found"));
    let (status, code) = err_info(modes::replay_export(&conn, &path, "rp-99", &out_json, "json"));
    assert_eq!((status, code.as_str()), (404, "not_found"));
}

#[test]
fn p07_profile_export_import_save() {
    let (_dir, conn, path) = setup();
    let _ = store::shop_buy(&conn, "starter").unwrap();
    let _ = store::shop_open(&conn, "starter").unwrap();
    let _ = modes::duel_run(&conn, "bolt_kill", Some(1)).unwrap();
    let _ = store::quest_complete_event(&conn, "event-1-1", "win").unwrap();
    let pz = modes::puzzle_show(&conn, "pz-bolt").unwrap();
    let _ = modes::puzzle_check(&conn, "pz-bolt", &pz["solution_actions"]).unwrap();
    let _ = modes::tutorial_start(&conn, "tut-1").unwrap();
    let _ = modes::tutorial_step(&conn, "tut-1", &json!({"op": "play_land", "card": "Forest"})).unwrap();
    let _ = modes::tutorial_step(&conn, "tut-1", &json!({"op": "cast", "card": "Grizzly Bears"})).unwrap();
    let _ = modes::tutorial_step(&conn, "tut-1", &json!({"op": "combat"})).unwrap();
    let run = modes::gauntlet_start(&conn, "gauntlet-core", Some(7)).unwrap();
    let run_id = run["run_id"].as_str().unwrap().to_string();
    for _ in 0..3 {
        let _ = modes::gauntlet_play_round(&conn, &run_id, "win").unwrap();
    }
    let planar = modes::planar_start(&conn, "conquest-core", Some(5)).unwrap();
    let planar_id = planar["run_id"].as_str().unwrap().to_string();
    let _ = modes::planar_conquer(&conn, &planar_id, "win").unwrap();

    let before = store::profile_show(&conn).unwrap();
    let export_file = path.join("save.json");
    let exported = store::profile_export(&conn, &path, &export_file).unwrap();
    assert_eq!(exported["exported"], true);
    assert_eq!(exported["schema"], "p07-profile-v1");
    let text = fs::read_to_string(&export_file).unwrap();
    let snapshot: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(snapshot["schema"], "p07-profile-v1");
    for key in [
        "profile",
        "stats",
        "collection",
        "packs",
        "unlocks",
        "achievements",
        "quest_nodes",
        "quest_events",
        "tutorial_progress",
        "puzzle_attempts",
        "gauntlet_history",
        "trophies",
        "planar_runs",
    ] {
        assert!(snapshot.get(key).is_some(), "snapshot missing {key}");
    }

    // Restoring the same SQLite data dir restores all state.
    drop(conn);
    let reopened = store::open_and_seed(&path).unwrap();
    let after_reopen = store::profile_show(&reopened).unwrap();
    assert_eq!(before["gold"], after_reopen["gold"]);
    assert_eq!(before["collection"], after_reopen["collection"]);
    assert_eq!(before["stats"], after_reopen["stats"]);
    assert_eq!(before["quest"], after_reopen["quest"]);
    assert_eq!(before["achievements"], after_reopen["achievements"]);

    // Importing the snapshot into a fresh profile restores the same progression.
    let dir2 = tempfile::tempdir().unwrap();
    let path2 = dir2.path().to_path_buf();
    let conn2 = store::open_and_seed(&path2).unwrap();
    let fresh = store::profile_show(&conn2).unwrap();
    assert_ne!(fresh["gold"], before["gold"]);
    let imported = store::profile_import(&conn2, &path2, &export_file).unwrap();
    assert_eq!(imported["imported"], true);
    assert_eq!(imported["sha256"], exported["sha256"]);
    let restored = store::profile_show(&conn2).unwrap();
    assert_eq!(restored["gold"], before["gold"]);
    assert_eq!(restored["stats"], before["stats"]);
    assert_eq!(restored["collection"], before["collection"]);
    assert_eq!(restored["packs"], before["packs"]);
    assert_eq!(restored["unlocks"], before["unlocks"]);
    assert_eq!(restored["achievements"], before["achievements"]);
    assert_eq!(restored["quest"], before["quest"]);
    assert_eq!(restored["tutorial"], before["tutorial"]);
    assert_eq!(restored["trophies"], before["trophies"]);
    assert_eq!(restored["gauntlet_history"], before["gauntlet_history"]);
    let provenance = fs::read_to_string(path2.join("provenance.jsonl")).unwrap();
    assert!(provenance.contains("profile_import"));

    // Invalid schema is refused.
    let bad_file = path2.join("bad.json");
    fs::write(&bad_file, r#"{"schema":"other"}"#).unwrap();
    let (status, code) = err_info(store::profile_import(&conn2, &path2, &bad_file));
    assert_eq!((status, code.as_str()), (400, "bad_request"));
}

#[test]
fn p07_cards_import_provenance() {
    let (_dir, conn, path) = setup();
    let file = path.join("user-cards.jsonl");
    fs::write(
        &file,
        r#"{"id":"user-001","name":"User Test Card","mana_cost":"{1}","mana_value":1,"colors":[],"type_line":"Artifact","types":["Artifact"],"subtypes":[],"rarity":"common","set":"USR","oracle_text":"Fixture import test.","power":null,"toughness":null,"keywords":[],"produces":[],"script":null}
"#,
    )
    .unwrap();
    let imported = store::cards_import(&conn, &path, &file).unwrap();
    assert_eq!(imported["imported"], 1);
    let found = store::cards_search(&conn, Some("User Test Card"), None, None, None, None).unwrap();
    assert_eq!(found["total_cards"], 1);
    assert_eq!(found["cards"][0]["id"], "user-001");
    let provenance = fs::read_to_string(path.join("provenance.jsonl")).unwrap();
    assert!(provenance.contains("cards_import"));
    let bad = path.join("bad.jsonl");
    fs::write(&bad, "not json\n").unwrap();
    let (status, code) = err_info(store::cards_import(&conn, &path, &bad));
    assert_eq!((status, code.as_str()), (400, "bad_request"));
}

#[test]
fn p07_no_jvm_rust_core() {
    assert_eq!(env!("CARGO_PKG_NAME"), "port-p07-forge");
    assert_eq!(store::PORT_ID, "p07-forge");
    let manifest = include_str!("../Cargo.toml").to_lowercase();
    assert!(!manifest.contains("jni"));
    assert!(!manifest.contains("java"));
    // Rules core is pure Rust over embedded fixtures and works without any JVM process.
    let scenarios = fixtures::scenarios();
    let scenario = fixtures::find_in_array(&scenarios, "scenarios", "id", "bolt_kill").unwrap();
    let mut game = GameState::from_definition(scenario, 1).unwrap();
    let actions = scenario.get("actions").unwrap().as_array().unwrap().clone();
    game.run_actions(&actions).unwrap();
    assert_eq!(game.winner, Some(0));
    let health = port_core::health_payload(
        store::PORT_ID,
        json!({"rules_core": "rust-rules-core", "java_runtime": false}),
    );
    assert_eq!(health["port"], "p07-forge");
    assert_eq!(health["runtime"], "rust-single-binary");
    assert_eq!(health["rules_core"], "rust-rules-core");
    assert_eq!(health["java_runtime"], false);
}

#[test]
fn p07_error_semantics_and_state() {
    let (_dir, conn, path) = setup();
    let (status, code) = err_info(store::card_get(&conn, "missing"));
    assert_eq!((status, code.as_str()), (404, "not_found"));
    let (status, code) = err_info(modes::deck_show(&conn, "dk-99"));
    assert_eq!((status, code.as_str()), (404, "not_found"));
    let (status, code) = err_info(modes::planar_show("no-campaign"));
    assert_eq!((status, code.as_str()), (404, "not_found"));
    let (status, code) = err_info(modes::gauntlet_show("no-gauntlet"));
    assert_eq!((status, code.as_str()), (404, "not_found"));
    let (status, code) = err_info(store::shop_buy(&conn, "unknown"));
    assert_eq!((status, code.as_str()), (404, "not_found"));
    let mut map: BTreeMap<String, i64> = BTreeMap::new();
    map.insert("fx-017".into(), 1);
    let stats = modes::deck_stats_from_map(&conn, &map).unwrap();
    assert_eq!(stats["total_cards"], 1);
    assert_eq!(stats["spells"], 1);
    // Idempotent migrations + fixture provenance recorded once.
    let conn2 = store::open_and_seed(&path).unwrap();
    let cards: i64 = conn2.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0)).unwrap();
    assert_eq!(cards, 34);
    let provenance = fs::read_to_string(path.join("provenance.jsonl")).unwrap();
    assert_eq!(provenance.lines().filter(|l| l.contains("fixture:cards.jsonl")).count(), 1);
}
