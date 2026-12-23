use super::*;
use crate::core::{
    allocate_basics, build_features, build_deck, chart_data, check_source_permission,
    default_builder_model, default_draft_model, detect_import_kind, draft_sim,
    ensure_permitted_source, evaluate_builder, evaluate_drafter, explore_value, importance_weight,
    normalize_cards, parse_draft_csv, parse_expansion, parse_game_csv, parse_ratings_csv,
    recommend, render_ascii, render_svg, source_list, train_builder, train_drafter,
    BuilderTrainOpts, DrafterTrainOpts,
};
use std::fs;
use tempfile::tempdir;

fn seeded() -> (tempfile::TempDir, Connection, PathBuf) {
    let dir = tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let conn = open_db(&path, &[MIGRATION]).unwrap();
    seed_if_empty(&conn, &path).unwrap();
    (dir, conn, path)
}

#[test]
fn fixture_expansion_parses_and_normalizes() {
    let fx = parse_expansion(FIXTURE_EXPANSION).unwrap();
    assert_eq!(fx.schema, core::EXPANSION_SCHEMA);
    assert_eq!(fx.expansion, "p25");
    assert_eq!(fx.cards.len(), 31);
    assert_eq!(fx.ratings.len(), 28);
    assert_eq!(fx.picks.len(), 84);
    assert_eq!(fx.decks.len(), 2);
    let cards = normalize_cards(&fx.cards).unwrap();
    assert_eq!(cards.len(), 31);
    for (i, basic) in core::BASIC_NAMES.iter().enumerate() {
        assert_eq!(cards[i].name, *basic);
        assert_eq!(cards[i].idx, i as i64);
    }
    let delver = cards
        .iter()
        .find(|c| c.name.contains("delver of secrets"))
        .expect("flip card fixture present");
    assert!(delver.flip > 0.0, "layout/card_faces must mark flip");
    let opt = cards.iter().find(|c| c.name == "opt").unwrap();
    assert!(!opt.basic_land_search);
    assert!(cards.iter().all(|c| c.name == canonical_name(&c.name)));
}

#[test]
fn features_extract_deterministic_matrix_and_csv() {
    let fx = parse_expansion(FIXTURE_EXPANSION).unwrap();
    let cards = normalize_cards(&fx.cards).unwrap();
    let fs1 = build_features(&cards, &fx.ratings, &fx.expansion);
    let fs2 = build_features(&cards, &fx.ratings, &fx.expansion);
    assert_eq!(fs1.columns, fs2.columns);
    assert_eq!(fs1.columns.len(), 45);
    assert_eq!(fs1.rows.len(), 32, "31 cards + bias row");
    assert!(fs1.columns.contains(&"gih_wr".to_string()));
    assert!(fs1.columns.contains(&"alsa".to_string()));
    assert!(fs1.columns.contains(&"iwd".to_string()));
    assert!(fs1.columns.contains(&"cmc".to_string()));
    for rarity in ["common", "uncommon", "rare", "mythic"] {
        assert!(fs1.columns.iter().any(|c| c == rarity));
    }
    assert!(fs1.value("opt", "cmc").is_some());
    assert!(fs1.rows.iter().all(|r| r.values.len() == fs1.columns.len()));
    assert!(fs1
        .rows
        .iter()
        .flat_map(|r| r.values.iter())
        .all(|v| v.is_finite()));
    let bias = fs1.rows.iter().find(|r| r.is_bias).expect("bias row");
    let bias_col = fs1.columns.iter().position(|c| c == "bias").unwrap();
    assert_eq!(bias.values[bias_col], 1.0);
    let csv = fs1.to_csv().unwrap();
    let mut lines = csv.lines();
    let header = lines.next().unwrap();
    assert!(header.starts_with("idx,name,gih_wr"));
    assert_eq!(lines.count(), 32);
    let vow = build_features(&cards, &fx.ratings, "VOW");
    assert!(vow.columns.len() > fs1.columns.len());
    assert!(vow.columns.iter().any(|c| c.contains("human")));
}

#[test]
fn importance_weight_matches_formula_shape_and_is_monotonic() {
    // Larger win rate / better rank / more recent date must not lower importance.
    let low = importance_weight("bronze", Some(0.45), 0.45, 0, 100, Some(0), Some(14));
    let high = importance_weight("mythic", Some(0.60), 0.65, 100, 100, Some(0), Some(14));
    assert!(low > 0.0 && high > low);
    let later = importance_weight("diamond", Some(0.55), 0.6, 0, 100, Some(7), Some(14));
    let earlier = importance_weight("diamond", Some(0.55), 0.6, 0, 100, Some(0), Some(14));
    assert!(later >= earlier);
    let pick1 = importance_weight("diamond", Some(0.55), 0.6, 100, 100, Some(1), Some(14));
    let pick8 = importance_weight("diamond", Some(0.55), 0.6, 100, 100, Some(8), Some(14));
    assert!(pick1 > pick8);
}

#[test]
fn draft_csv_fixture_parses_with_weights() {
    let rows = parse_draft_csv(FIXTURE_DRAFT_CSV).unwrap();
    assert_eq!(rows.len(), 8);
    let drafts: BTreeSet<String> = rows.iter().map(|r| r.draft_id.clone()).collect();
    assert_eq!(drafts.len(), 2);
    assert!(rows.iter().all(|r| r.importance > 0.0));
    assert!(rows.iter().all(|r| !r.offered.is_empty()));
    assert!(rows.iter().all(|r| r.offered.contains(&r.picked)));
}

#[test]
fn game_and_ratings_csv_parse() {
    let game = parse_game_csv(FIXTURE_GAME_CSV).unwrap();
    assert!(!game.rows.is_empty());
    assert_eq!(game.summary["games"], game.rows.len());
    assert!(game.summary["avg_won"].as_f64().unwrap() >= 0.0);
    let ratings = parse_ratings_csv(FIXTURE_RATINGS_CSV).unwrap();
    assert!(!ratings.is_empty());
    assert!(ratings.iter().all(|r| r.gih_wr.is_finite() && r.game_count >= 0));
}

#[test]
fn detect_import_kind_covers_all_payloads() {
    assert_eq!(detect_import_kind(FIXTURE_EXPANSION), "expansion");
    assert_eq!(detect_import_kind(FIXTURE_DRAFT_CSV), "draft");
    assert_eq!(detect_import_kind(FIXTURE_GAME_CSV), "game");
    assert_eq!(detect_import_kind(FIXTURE_RATINGS_CSV), "ratings");
    assert_eq!(detect_import_kind("nonsense"), "unknown");
}

#[test]
fn recommend_is_deterministic_and_validates_inputs() {
    let fx = parse_expansion(FIXTURE_EXPANSION).unwrap();
    let cards = normalize_cards(&fx.cards).unwrap();
    let model = default_draft_model(&cards, &fx.ratings);
    let pack = vec![
        "Opt".to_string(),
        "Shock".to_string(),
        "Lightning Strike".to_string(),
        "Divination".to_string(),
    ];
    let pool = vec!["Shock".to_string(), "Lightning Strike".to_string()];
    let a = recommend(&cards, &model, &pack, &pool, 2).unwrap();
    let b = recommend(&cards, &model, &pack, &pool, 2).unwrap();
    assert_eq!(a, b);
    let recommended = a["recommended"].as_str().unwrap();
    assert!(pack.iter().any(|p| canonical_name(p) == recommended));
    let ranked = a["ranked"].as_array().unwrap();
    assert_eq!(ranked.len(), 4);
    for w in ranked.windows(2) {
        assert!(w[0]["score"].as_f64().unwrap() >= w[1]["score"].as_f64().unwrap());
    }
    let empty = recommend(&cards, &model, &[], &pool, 0);
    assert!(format!("{:#}", empty.unwrap_err()).contains("bad_query"));
    let unknown = recommend(&cards, &model, &["Not A Real Card".to_string()], &[], 0);
    assert!(format!("{:#}", unknown.unwrap_err()).contains("bad_query"));
}

#[test]
fn draft_sim_is_deterministic_and_complete() {
    let fx = parse_expansion(FIXTURE_EXPANSION).unwrap();
    let cards = normalize_cards(&fx.cards).unwrap();
    let model = default_draft_model(&cards, &fx.ratings);
    let a = draft_sim(&cards, &model, 42, 8, 3, 14).unwrap();
    let b = draft_sim(&cards, &model, 42, 8, 3, 14).unwrap();
    assert_eq!(a, b);
    assert_eq!(a["seats"], 8);
    assert_eq!(a["total_picks"], 8 * 3 * 14);
    assert_eq!(a["final_pools"].as_array().unwrap().len(), 8);
    for pool in a["final_pools"].as_array().unwrap() {
        let size = pool["size"].as_u64().unwrap();
        assert!(size > 0);
        let cards = pool["cards"].as_array().unwrap();
        assert!(!cards.is_empty());
        let summed: u64 = cards.iter().map(|c| c["count"].as_u64().unwrap()).sum();
        assert_eq!(summed, size);
    }
    let c = draft_sim(&cards, &model, 43, 8, 3, 14).unwrap();
    assert_ne!(a, c, "seed changes simulation");
}

#[test]
fn deckbuilder_builds_40_card_deck_with_auxiliary_eval() {
    let fx = parse_expansion(FIXTURE_EXPANSION).unwrap();
    let cards = normalize_cards(&fx.cards).unwrap();
    let model = default_builder_model(&cards, &fx.ratings);
    let mut pool: BTreeMap<String, u32> = BTreeMap::new();
    for entry in fx
        .decks
        .iter()
        .find(|d| d.draft_id == "d1")
        .unwrap()
        .deck
        .iter()
        .chain(
            fx.decks
                .iter()
                .find(|d| d.draft_id == "d1")
                .unwrap()
                .sideboard
                .iter(),
        )
    {
        if !core::is_basic_name(&canonical_name(&entry.name)) {
            *pool.entry(entry.name.clone()).or_insert(0) += entry.count;
        }
    }
    let built = build_deck(&cards, &model, &pool).unwrap();
    assert_eq!(built.total, 40);
    assert_eq!(built.spells, 23);
    assert_eq!(built.basics, 17);
    assert!(built.text.starts_with("DECK\n\n"));
    assert!(built.text.contains("\nSIDEBOARD\n\n"));
    let evaluated = evaluate_builder(&cards, &model, &fx.decks);
    assert_eq!(evaluated["evaluated"], 2);
    assert!(evaluated["spells_off"].as_f64().unwrap() >= 0.0);
    assert!(evaluate_drafter(&cards, &fx.ratings, &fx.picks, &default_draft_model(&cards, &fx.ratings))["top1"].as_f64().unwrap() > 0.0);
}

#[test]
fn allocate_basics_sums_and_falls_back() {
    let alloc = allocate_basics(&[2.0, 1.0, 1.0, 0.0, 0.0], 10);
    assert_eq!(alloc.iter().sum::<usize>(), 10);
    assert!(alloc[0] >= alloc[2]);
    let zero = allocate_basics(&[0.0; 5], 17);
    assert_eq!(zero.iter().sum::<usize>(), 17);
}

#[test]
fn train_drafter_deterministic_and_evaluable() {
    let fx = parse_expansion(FIXTURE_EXPANSION).unwrap();
    let cards = normalize_cards(&fx.cards).unwrap();
    let opts = DrafterTrainOpts {
        epochs: 1,
        ..DrafterTrainOpts::default()
    };
    let a = train_drafter(&cards, &fx.ratings, &fx.picks, &opts).unwrap();
    let b = train_drafter(&cards, &fx.ratings, &fx.picks, &opts).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.schema, core::DRAFT_MODEL_SCHEMA);
    assert_eq!(a.kind, "drafter");
    assert_eq!(a.metadata["epochs"], 1);
    assert!(a.metadata["runtime"] == "rust-inference-only");
    assert!(!a.weights.is_empty());
    assert!(a.metrics["top1"].as_f64().unwrap() > 0.0);
    assert_eq!(a.metrics["pick_count"], fx.picks.len());
    let eval = evaluate_drafter(&cards, &fx.ratings, &fx.picks, &a);
    assert_eq!(eval, a.metrics);
}

#[test]
fn train_builder_deterministic_and_evaluable() {
    let fx = parse_expansion(FIXTURE_EXPANSION).unwrap();
    let cards = normalize_cards(&fx.cards).unwrap();
    let opts = BuilderTrainOpts {
        epochs: 1,
        ..BuilderTrainOpts::default()
    };
    let a = train_builder(&cards, &fx.ratings, &fx.decks, &opts).unwrap();
    let b = train_builder(&cards, &fx.ratings, &fx.decks, &opts).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.schema, core::BUILDER_MODEL_SCHEMA);
    assert_eq!(a.kind, "builder");
    assert!(a.metadata["runtime"] == "rust-inference-only");
    assert!(!a.weights.is_empty());
    assert!(a.metrics["evaluated"].as_u64().unwrap() >= 1);
    assert_eq!(evaluate_builder(&cards, &a, &fx.decks), a.metrics);
    let empty = train_builder(&cards, &fx.ratings, &[], &opts);
    assert!(format!("{:#}", empty.unwrap_err()).contains("bad_query"));
}

#[test]
fn source_refusal_and_permission_modes() {
    for src in [
        "https://www.17lands.com/data/draft?draft_id=abc",
        "http://example.invalid/file.csv",
        "17lands_api",
        "17lands_scrape",
    ] {
        let err = ensure_permitted_source(src, "name,gih_wr\nOpt,0.5\n").unwrap_err();
        assert!(format!("{err:#}").contains("source_refused"), "{src}");
    }
    let err = ensure_permitted_source("user_import", "https://www.17lands.com/").unwrap_err();
    assert!(format!("{err:#}").contains("source_refused"));
    assert!(ensure_permitted_source("user_import", "name,gih_wr\nOpt,0.5\n").is_ok());
    assert!(ensure_permitted_source("fixture", "{}").is_ok());
    assert!(check_source_permission("17lands_api").is_err());
    assert!(check_source_permission("17lands_scrape").is_err());
    assert!(check_source_permission("user_import").is_ok());
    assert!(check_source_permission("fixture").is_ok());
    assert!(check_source_permission("unknown").is_err());
    let sources = source_list();
    assert_eq!(sources.len(), 4);
    assert!(sources
        .iter()
        .any(|s| s["name"] == "17lands_scrape" && s["enabled"] == false));
}

#[test]
fn sqlite_seed_persists_and_records_provenance() {
    let (_dir, conn, data_dir) = seeded();
    let stats = stats_value(&conn, &data_dir).unwrap();
    assert_eq!(stats["cards"], 31);
    assert_eq!(stats["ratings"], 28);
    assert_eq!(stats["picks"], 92);
    assert_eq!(stats["decks"], 2);
    assert_eq!(stats["models"], 2);
    assert_eq!(stats["imports"], 0);
    assert_eq!(stats["feature_dim"], 45);
    assert_eq!(stats["scraping"], "refused");
    assert_eq!(stats["python_runtime"], false);
    let prov = provenance_value(&conn, &data_dir).unwrap();
    assert_eq!(prov["records"].as_array().unwrap().len(), 6);
    assert_eq!(prov["imports"], 0);
    assert_eq!(prov["network"], false);
    assert_eq!(prov["embedded_fixture_sha256"], sha256_hex(FIXTURE_EXPANSION.as_bytes()));
    assert!(prov["notice"].as_str().unwrap().contains("clean-room"));
    // Seeding is idempotent and persists across reopen.
    seed_if_empty(&conn, &data_dir).unwrap();
    drop(conn);
    let conn2 = open_db(&data_dir, &[MIGRATION]).unwrap();
    let stats2 = stats_value(&conn2, &data_dir).unwrap();
    assert_eq!(stats2["picks"], 92);
    assert_eq!(stats2["provenance_records"], 6);
    let models = models_value(&conn2).unwrap();
    assert_eq!(models["total"], 2);
    let names: BTreeSet<String> = models["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap().to_string())
        .collect();
    assert!(names.contains("draft_model") && names.contains("builder_model"));
    assert!(models["models"]
        .as_array()
        .unwrap()
        .iter()
        .all(|m| m["weights_count"].as_u64().unwrap() == 26));
}

#[test]
fn import_payload_ratings_and_draft_dedupe() {
    let (_dir, conn, data_dir) = seeded();
    let raw = "name,color,gih_wr,alsa,iwd,game_count\nOpt,U,0.560,6.0,0.020,20000\n";
    let summary = import_payload(&conn, &data_dir, "auto", raw, "user_import").unwrap();
    assert_eq!(summary["kind"], "ratings");
    assert_eq!(summary["rows"], 1);
    let obs: f64 = conn
        .query_row(
            "SELECT gih_wr FROM ratings WHERE name='opt' AND color='U'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!((obs - 0.560).abs() < 1e-9);
    let stats = stats_value(&conn, &data_dir).unwrap();
    assert_eq!(stats["imports"], 1);
    // Re-importing the embedded draft fixture dedupes on (draft_id, pack, pick).
    let draft_summary = import_payload(&conn, &data_dir, "auto", FIXTURE_DRAFT_CSV, "user_import").unwrap();
    assert_eq!(draft_summary["kind"], "draft");
    assert_eq!(draft_summary["rows"], 8);
    let picks: i64 = conn.query_row("SELECT COUNT(*) FROM picks", [], |r| r.get(0)).unwrap();
    assert_eq!(picks, 92);
    let prov = provenance_value(&conn, &data_dir).unwrap();
    assert_eq!(prov["imports"], 2);
    let err = import_payload(&conn, &data_dir, "auto", raw, "17lands_scrape").unwrap_err();
    assert!(format!("{err:#}").contains("source_refused"));
}

#[test]
fn import_payload_expansion_and_game_and_validation() {
    let (_dir, conn, data_dir) = seeded();
    let expansion = import_payload(&conn, &data_dir, "auto", FIXTURE_EXPANSION, "user_import").unwrap();
    assert_eq!(expansion["kind"], "expansion");
    assert_eq!(expansion["cards"], 31);
    let game = import_payload(&conn, &data_dir, "auto", FIXTURE_GAME_CSV, "user_import").unwrap();
    assert_eq!(game["kind"], "game");
    assert!(game["rows"].as_u64().unwrap() > 0);
    let bad = import_payload(&conn, &data_dir, "wat", FIXTURE_GAME_CSV, "user_import").unwrap_err();
    assert!(format!("{bad:#}").contains("bad_query"));
    let unknown = import_payload(&conn, &data_dir, "auto", "just some text", "user_import").unwrap_err();
    assert!(format!("{unknown:#}").contains("bad_query"));
    let url = read_user_file(Path::new("https://www.17lands.com/data/draft?draft_id=x")).unwrap_err();
    assert!(format!("{url:#}").contains("source_refused"));
}

#[test]
fn export_snapshot_and_model_loading_validation() {
    let (_dir, conn, data_dir) = seeded();
    let snapshot = dataset_snapshot(&conn).unwrap();
    assert_eq!(snapshot["schema"], "port-p25-mtg-ryansaxe.export.v1");
    assert_eq!(snapshot["cards"].as_array().unwrap().len(), 31);
    assert_eq!(snapshot["ratings"].as_array().unwrap().len(), 28);
    assert_eq!(snapshot["picks"].as_array().unwrap().len(), 92);
    assert_eq!(snapshot["decks"].as_array().unwrap().len(), 2);
    assert_eq!(snapshot["models"].as_array().unwrap().len(), 2);
    let out = data_dir.join("export.json");
    let summary = export_snapshot_file(&conn, &out).unwrap();
    assert_eq!(summary["exported"]["cards"], 31);
    assert!(out.exists());
    let mode = fs::metadata(&out).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let ds = load_dataset(&conn).unwrap();
    let bad = data_dir.join("bad_model.json");
    fs::write(&bad, "{\"schema\":\"nope\"}").unwrap();
    let err = load_draft_model(&conn, Some(&bad), &ds.cards, &ds.ratings).unwrap_err();
    assert!(format!("{err:#}").contains("bad_query"));
    let missing = data_dir.join("missing.json");
    let err2 = load_builder_model(&conn, Some(&missing), &ds.cards, &ds.ratings).unwrap_err();
    assert!(format!("{err2:#}").contains("not_found"));
    let loaded = load_draft_model(&conn, None, &ds.cards, &ds.ratings).unwrap();
    assert_eq!(loaded.schema, core::DRAFT_MODEL_SCHEMA);
}

#[test]
fn pool_and_card_list_parsers() {
    let pool = parse_pool_text("2 Lightning Strike, Shock:3\n1 Opt; 4x Divination").unwrap();
    assert_eq!(pool["Lightning Strike"], 2);
    assert_eq!(pool["Shock"], 3);
    assert_eq!(pool["Opt"], 1);
    assert_eq!(pool["Divination"], 4);
    let list = parse_card_list("Opt, Shock:2\nLightning Strike|Divination");
    assert_eq!(list.len(), 5);
    assert_eq!(list.iter().filter(|x| *x == "Shock").count(), 2);
    assert!(parse_pool_text(" , ; ").is_err());
    let (_dir, conn, _data_dir) = seeded();
    let from_draft = resolve_pool(&conn, &Some("d1".into()), &None, &None).unwrap();
    assert!(!from_draft.is_empty());
    assert!(from_draft.values().sum::<u32>() >= 23);
    let missing = resolve_pool(&conn, &Some("nope".into()), &None, &None).unwrap_err();
    assert!(format!("{missing:#}").contains("not_found"));
    let no_arg = resolve_pool(&conn, &None, &None, &None).unwrap_err();
    assert!(format!("{no_arg:#}").contains("bad_query"));
}

#[test]
fn explore_and_charts_render_svg_and_ascii() {
    let (cards, ratings, picks) = {
        let fx = parse_expansion(FIXTURE_EXPANSION).unwrap();
        (
            normalize_cards(&fx.cards).unwrap(),
            fx.ratings.clone(),
            fx.picks.clone(),
        )
    };
    let explore = explore_value(&cards, &ratings, &picks);
    assert_eq!(explore["colors"].as_array().unwrap().len(), 5);
    assert_eq!(explore["draft"]["pick_count"], 84);
    assert!(explore["draft"]["importance_mean"].as_f64().unwrap() > 0.0);
    let text = explore_text(&explore);
    assert!(text.contains("Ratings:"));
    assert!(text.contains("Draft picks:"));
    for chart in ["colors", "cmc", "picks"] {
        let (title, unit, labels, values) = chart_data(&cards, &ratings, &picks, chart).unwrap();
        assert!(!title.is_empty() && !unit.is_empty());
        assert_eq!(labels.len(), values.len());
        assert!(!labels.is_empty());
        let svg = render_svg(&title, &labels, &values, &unit);
        assert!(svg.starts_with("<svg xmlns="));
        assert!(svg.contains("</svg>"));
        let ascii = render_ascii(&title, &labels, &values, &unit);
        assert!(!ascii.is_empty());
    }
    assert!(chart_data(&cards, &ratings, &picks, "nope").is_err());
    assert!(chart_json(&cards, &ratings, &picks, "colors").is_ok());
}

#[test]
fn defaults_and_normalization_edge_cases() {
    let fx = parse_expansion(FIXTURE_EXPANSION).unwrap();
    let cards = normalize_cards(&fx.cards).unwrap();
    let draft = default_draft_model(&cards, &fx.ratings);
    assert!(draft.weights.keys().all(|k| !core::is_basic_name(k)));
    assert_eq!(draft.weights.len(), 26);
    let builder = default_builder_model(&cards, &fx.ratings);
    assert_eq!(builder.weights.len(), 26);
    assert_eq!(draft.schema, core::DRAFT_MODEL_SCHEMA);
    assert_eq!(builder.schema, core::BUILDER_MODEL_SCHEMA);
    let val: DraftModel = serde_json::from_str(&serde_json::to_string(&draft).unwrap()).unwrap();
    assert_eq!(val.schema, draft.schema);
    assert_eq!(val.weights.len(), draft.weights.len());
    for (k, v) in &draft.weights {
        assert!((val.weights[k] - v).abs() < 1e-12);
    }
    let valb: BuilderModel = serde_json::from_str(&serde_json::to_string(&builder).unwrap()).unwrap();
    assert_eq!(valb.schema, builder.schema);
    assert_eq!(valb.weights.len(), builder.weights.len());
    for (k, v) in &builder.weights {
        assert!((valb.weights[k] - v).abs() < 1e-12);
    }
    let err = parse_expansion("{\"schema\":\"wrong\",\"expansion\":\"x\",\"cards\":[]}");
    assert!(err.is_err());
    let empty = parse_expansion("{\"schema\":\"port-p25-mtg-ryansaxe.expansion.v1\",\"expansion\":\"x\",\"cards\":[]}");
    assert!(empty.is_err());
    let err2 = normalize_cards(&[]).unwrap_err();
    assert!(format!("{err2:#}").contains("bad_query"));
}

#[test]
fn embedded_ui_exposes_all_port_workflows_and_stays_offline() {
    let html = String::from_utf8(CrateAssets::get("index.html").unwrap().data.to_vec()).unwrap();
    for marker in [
        "id=\"recommend-form\"",
        "id=\"pack\"",
        "id=\"pool\"",
        "id=\"sim-form\"",
        "id=\"deck-form\"",
        "id=\"deck-source\"",
        "id=\"explore-button\"",
        "id=\"chart-kind\"",
        "id=\"import-form\"",
        "id=\"export-button\"",
        "id=\"features-button\"",
        "id=\"tools-form\"",
        "id=\"sources-button\"",
        "role=\"tablist\"",
        "aria-controls=\"panel-data\"",
        "src=\"/app.js\"",
        "href=\"/style.css\"",
        "class=\"sub\"",
        "Live Arena draft application UI is out of scope",
    ] {
        assert!(html.contains(marker), "embedded index.html missing {marker}");
    }
    assert!(!html.contains("http://") && !html.contains("https://"), "UI must stay offline");
    assert_eq!(html.matches("<h1").count(), 1, "single h1");

    let js = String::from_utf8(CrateAssets::get("app.js").unwrap().data.to_vec()).unwrap();
    for endpoint in [
        "/api/recommend",
        "/api/draft-sim",
        "/api/build-deck",
        "/api/explore",
        "/api/viz",
        "/api/import",
        "/api/export",
        "/api/features",
        "/api/eval",
        "/api/train-drafter",
        "/api/train-builder",
        "/api/preprocess",
        "/api/models",
        "/api/sources",
        "/provenance",
    ] {
        assert!(js.contains(endpoint), "app.js does not wire {endpoint}");
    }
    assert!(js.contains("renderRecommendation") && js.contains("renderDeck"), "missing readable renderers");
    assert!(js.contains("activateTab"), "missing tab keyboard/activation logic");

    let css = String::from_utf8(CrateAssets::get("style.css").unwrap().data.to_vec()).unwrap();
    assert!(css.contains("focus-visible"), "missing visible focus styles");
    assert!(css.contains("prefers-color-scheme: dark"), "missing dark scheme");
    assert!(css.contains("@media (max-width: 820px)"), "missing responsive split layout");
}
