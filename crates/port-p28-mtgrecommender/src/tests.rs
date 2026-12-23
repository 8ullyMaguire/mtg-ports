use super::*;
use serde_json::Value;

fn fixture_parts() -> (Corpus, String, Model) {
    let corpus = parse_corpus(FIXTURE_CORPUS).expect("fixture corpus parses");
    let sha = port_core::sha256_hex(FIXTURE_CORPUS.as_bytes());
    let model = build_model(&corpus, &sha, KMeansParams::default()).expect("model builds");
    (corpus, sha, model)
}

fn ctx_parts() -> (Corpus, String, Model) {
    fixture_parts()
}

#[test]
fn fixture_corpus_parses_validates_and_is_cleanroom() {
    let corpus = parse_corpus(FIXTURE_CORPUS).unwrap();
    assert_eq!(corpus.schema, CORPUS_SCHEMA);
    assert_eq!(corpus.version, "cleanroom-fixture-1");
    assert_eq!(corpus.decks.len(), 16);
    assert_eq!(corpus.vocab().len(), 39);
    assert_eq!(corpus.provenance.kind, "hand-authored-cleanroom-fixture");
    assert!(!corpus.provenance.upstream_copied);
    assert!(corpus.provenance.note.to_lowercase().contains("clean"));
    assert_eq!(
        corpus.decks.iter().filter(|d| d.commander.as_deref() == Some("Omnath, Locus of Rage")).count(),
        4
    );
    let maps = corpus.card_maps();
    let burn1 = &maps[0];
    assert_eq!(burn1["Lightning Bolt"], 4);
    let ramp1 = &maps[12];
    assert_eq!(ramp1["Omnath, Locus of Rage"], 1);
    assert_eq!(ramp1["Rampant Growth"], 4);

    let mini = parse_corpus(FIXTURE_CORPUS_MINI).unwrap();
    assert_eq!(mini.decks.len(), 2);
    assert_eq!(mini.vocab().len(), 4);

    assert!(parse_corpus("not json").is_err());
    assert!(parse_corpus(r#"{"schema":"wrong","version":"v","decks":[]}"#).is_err());
    let empty_decks = r#"{"schema":"port-p28-mtgrecommender.corpus.v1","version":"v","decks":[]}"#;
    assert!(parse_corpus(empty_decks).is_err());
    let dup_card = r#"{"schema":"port-p28-mtgrecommender.corpus.v1","version":"v","decks":[{"id":"a","name":"A","cards":[{"name":"Opt","qty":4},{"name":"Opt","qty":2}]}]}"#;
    assert!(parse_corpus(dup_card).is_err());
    let zero_qty = r#"{"schema":"port-p28-mtgrecommender.corpus.v1","version":"v","decks":[{"id":"a","name":"A","cards":[{"name":"Opt","qty":0}]}]}"#;
    assert!(parse_corpus(zero_qty).is_err());
    let dup_id = r#"{"schema":"port-p28-mtgrecommender.corpus.v1","version":"v","decks":[{"id":"a","name":"A","cards":[{"name":"Opt","qty":1}]},{"id":"a","name":"B","cards":[{"name":"Opt","qty":1}]}]}"#;
    assert!(parse_corpus(dup_id).is_err());

    // Commander contributes to the deck card map even when omitted from cards.
    let cmd_only = r#"{"schema":"port-p28-mtgrecommender.corpus.v1","version":"v","decks":[{"id":"a","name":"A","commander":"Talrand, Sky Summoner","cards":[{"name":"Opt","qty":4}]}]}"#;
    let parsed = parse_corpus(cmd_only).unwrap();
    assert_eq!(parsed.card_maps()[0]["Talrand, Sky Summoner"], 1);
}

#[test]
fn decklist_parser_handles_formats_headers_and_errors() {
    let parsed = parse_card_list(
        "Deck\n# comment\n4 Lightning Bolt\n2x Lava Spike\nOpt 3\nMountain\n// note\nSideboard\n4 Rift Bolt\n",
    )
    .unwrap();
    let map: BTreeMap<String, u32> = parsed
        .into_iter()
        .map(|c| (c.name, c.qty))
        .collect();
    assert_eq!(map["Lightning Bolt"], 4);
    assert_eq!(map["Lava Spike"], 2);
    assert_eq!(map["Opt"], 3);
    assert_eq!(map["Mountain"], 1);
    assert_eq!(map["Rift Bolt"], 4);
    assert_eq!(map.len(), 5);
    assert!(parse_card_list("0 Lightning Bolt").is_err());
    assert!(parse_card_list("4").is_err());
    let sample = parse_card_list(FIXTURE_SAMPLE_DECK).unwrap();
    assert_eq!(sample.len(), 4);
}

#[test]
fn network_sources_are_refused() {
    assert!(validate_source("file:fixtures/corpus.json").is_ok());
    assert!(validate_source("embedded:fixtures/corpus.json").is_ok());
    for url in ["https://example.com/decks", "http://example.com/x", "FTP://example.com/y"] {
        let err = validate_source(url).unwrap_err();
        assert_eq!(err.code, "bad_query");
        assert!(err.message.contains("network sources are refused"), "{}", err.message);
    }
}

#[test]
fn feature_pipeline_vectors_cooccurrence_and_cluster_profiles() {
    let (corpus, sha, model) = ctx_parts();
    let ctx = Context::new(&corpus, &model, &sha).unwrap();
    let features = ctx.features();
    assert_eq!(features["object"], "features");
    assert_eq!(features["deck_count"], 16);
    assert_eq!(features["card_count"], 39);
    assert_eq!(features["feature_dim"], 39);
    assert_eq!(features["cluster_feature_dim"], 4);
    assert_eq!(features["total_copies"], 669);
    assert_eq!(features["vocab"].as_array().unwrap().len(), 39);
    assert_eq!(features["deck_vectors"].as_array().unwrap().len(), 16);
    let bolt_row = &features["deck_vectors"][0];
    assert_eq!(bolt_row["deck_id"], "burn-1");
    let values = bolt_row["values"].as_array().unwrap();
    assert_eq!(values.len(), 39);
    let bolt_idx = features["vocab"]
        .as_array()
        .unwrap()
        .iter()
        .position(|v| v == "Lightning Bolt")
        .unwrap();
    assert_eq!(values[bolt_idx], 4);
    let cards = features["card_features"].as_array().unwrap();
    assert_eq!(cards.len(), 39);
    let bolt = cards.iter().find(|c| c["card"] == "Lightning Bolt").unwrap();
    assert_eq!(bolt["decks_present"], 5);
    assert_eq!(bolt["total_copies"], 18);
    let co = bolt["top_cooccurrence"].as_array().unwrap();
    assert!(co.iter().any(|p| p["card"] == "Lava Spike" && p["co_decks"] == 4));
    let lava = co.iter().find(|p| p["card"] == "Lava Spike").unwrap();
    assert!((lava["jaccard"].as_f64().unwrap() - 0.8).abs() < 1e-12);
    assert!((lava["lift"].as_f64().unwrap() - 3.2).abs() < 1e-12);
    assert_eq!(ctx.co_decks("Lightning Bolt", "Lava Spike"), 4);
    assert_eq!(ctx.co_decks("Omnath, Locus of Rage", "Rampant Growth"), 4);
    assert!((ctx.jaccard("Omnath, Locus of Rage", "Rampant Growth") - 1.0).abs() < 1e-12);
    let top = features["cooccurrence_top"].as_array().unwrap();
    assert!(!top.is_empty());
    let first_co = top[0]["co_decks"].as_u64().unwrap();
    for pair in top {
        assert!(pair["co_decks"].as_u64().unwrap() <= first_co);
    }
    // Deterministic: a second call returns identical JSON.
    assert_eq!(features, ctx.features());
}

#[test]
fn kmeans_is_deterministic_valid_and_clusters_decks_and_cards() {
    let (corpus, sha) = {
        let c = parse_corpus(FIXTURE_CORPUS).unwrap();
        let s = port_core::sha256_hex(FIXTURE_CORPUS.as_bytes());
        (c, s)
    };
    let params = KMeansParams::default();
    let m1 = build_model(&corpus, &sha, params).unwrap();
    let m2 = build_model(&corpus, &sha, params).unwrap();
    assert_eq!(m1.digest(), m2.digest());
    assert_eq!(m1.deck_kmeans.assignments.len(), 16);
    assert_eq!(m1.card_kmeans.assignments.len(), 39);
    assert_eq!(m1.deck_kmeans.sizes.iter().sum::<usize>(), 16);
    assert_eq!(m1.card_kmeans.sizes.iter().sum::<usize>(), 39);
    assert_eq!(m1.deck_kmeans.centroids.len(), 4);
    assert_eq!(m1.deck_kmeans.centroids[0].len(), 39);
    assert_eq!(m1.card_kmeans.centroids[0].len(), 16);
    assert!(m1.deck_kmeans.inertia >= 0.0);
    assert!(m1.card_kmeans.inertia >= 0.0);
    assert!(m1.deck_kmeans.iterations_run >= 1);
    assert_eq!(m1.params, params);
    // Different seed is still valid and deterministic.
    let alt = build_model(
        &corpus,
        &sha,
        KMeansParams {
            clusters: 3,
            seed: 7,
            iterations: 25,
        },
    )
    .unwrap();
    assert_eq!(alt.deck_kmeans.sizes.iter().sum::<usize>(), 16);
    assert_eq!(alt.deck_kmeans.centroids.len(), 3);
    assert_eq!(alt.card_kmeans.centroids.len(), 3);
    let view = clusters_view(&corpus, &m1);
    assert_eq!(view["object"], "clusters");
    assert_eq!(view["deck_clusters"].as_array().unwrap().len(), 4);
    assert_eq!(view["card_clusters"].as_array().unwrap().len(), 4);
    let sum: u64 = view["deck_clusters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["size"].as_u64().unwrap())
        .sum();
    assert_eq!(sum, 16);

    assert_eq!(build_model(&corpus, &sha, KMeansParams { clusters: 0, ..params }).unwrap_err().code, "bad_query");
    assert_eq!(build_model(&corpus, &sha, KMeansParams { clusters: 17, ..params }).unwrap_err().code, "bad_query");
    assert_eq!(build_model(&corpus, &sha, KMeansParams { iterations: 0, ..params }).unwrap_err().code, "bad_query");
}

#[test]
fn offline_model_artifact_roundtrip_and_validation() {
    let (corpus, sha, model) = fixture_parts();
    let raw = serde_json::to_string(&model).unwrap();
    let parsed = parse_model(&raw).unwrap();
    assert_eq!(parsed.schema, model.schema);
    assert_eq!(parsed.port, model.port);
    assert_eq!(parsed.corpus_version, model.corpus_version);
    assert_eq!(parsed.corpus_sha256, model.corpus_sha256);
    assert_eq!(parsed.params, model.params);
    assert_eq!(parsed.vocab, model.vocab);
    assert_eq!(parsed.card_profiles, model.card_profiles);
    assert_eq!(parsed.deck_kmeans, model.deck_kmeans);
    assert_eq!(parsed.card_kmeans, model.card_kmeans);
    assert_eq!(parsed, model);
    assert_eq!(parsed.digest(), model.digest());
    assert_eq!(parsed.vocab.len(), 39);
    assert!(parsed.card_profiles.contains_key("Lightning Bolt"));
    assert_eq!(parsed.card_profiles["Lightning Bolt"].len(), 4);
    validate_model_for_corpus(&parsed, &corpus, &sha).unwrap();
    let bad_sha = "0".repeat(64);
    assert_eq!(validate_model_for_corpus(&parsed, &corpus, &bad_sha).unwrap_err().code, "model_mismatch");
    let mut tampered: Value = serde_json::from_str(&raw).unwrap();
    tampered["schema"] = json!("wrong");
    assert_eq!(parse_model(&tampered.to_string()).unwrap_err().code, "bad_model");
    let mut tampered2: Value = serde_json::from_str(&raw).unwrap();
    tampered2["deck_kmeans"]["centroids"] = json!([]);
    assert_eq!(parse_model(&tampered2.to_string()).unwrap_err().code, "bad_model");
    let mut tampered3: Value = serde_json::from_str(&raw).unwrap();
    tampered3["vocab"] = json!(["z", "a"]);
    assert_eq!(parse_model(&tampered3.to_string()).unwrap_err().code, "bad_model");
    assert_eq!(parse_model("not json").unwrap_err().code, "bad_model");
}

#[test]
fn card_similarity_versatility_and_unknown_card_errors() {
    let (corpus, sha, model) = ctx_parts();
    let ctx = Context::new(&corpus, &model, &sha).unwrap();
    let sim = ctx.similar("Lightning Bolt", 5).unwrap();
    assert_eq!(sim["object"], "card_similarity");
    assert_eq!(sim["card"], "Lightning Bolt");
    assert_eq!(sim["metric"], "euclidean_apparition_ratio");
    let rows = sim["similar"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    assert!(rows.iter().all(|r| r["card"] != "Lightning Bolt"));
    assert_eq!(rows[0]["rank"], 1);
    let top_cards: Vec<&str> = rows.iter().map(|r| r["card"].as_str().unwrap()).collect();
    assert!(
        top_cards.iter().any(|c| ["Lava Spike", "Rift Bolt", "Monastery Swiftspear", "Goblin Guide"].contains(c)),
        "expected burn-family nearest cards, got {top_cards:?}"
    );
    for w in rows.windows(2) {
        let d0 = w[0]["distance"].as_f64().unwrap();
        let d1 = w[1]["distance"].as_f64().unwrap();
        assert!(d0 <= d1 + 1e-12);
    }
    // Distance matches the Euclidean distance over apparition-ratio profiles.
    let first = &rows[0];
    let other = first["card"].as_str().unwrap();
    let p = ctx.profile("Lightning Bolt");
    let q = ctx.profile(other);
    let manual: f64 = p
        .iter()
        .zip(q.iter())
        .map(|(x, y)| (x - y) * (x - y))
        .sum::<f64>()
        .sqrt();
    assert!((first["distance"].as_f64().unwrap() - manual).abs() < 1e-12);
    assert!(((first["similarity"].as_f64().unwrap()) - 1.0 / (1.0 + manual)).abs() < 1e-12);
    // Case-insensitive lookup resolves to canonical card name.
    let lower = ctx.similar("lightning bolt", 2).unwrap();
    assert_eq!(lower["card"], "Lightning Bolt");
    assert_eq!(lower["count"], 2);
    let err = ctx.similar("Not A Real Card", 5).unwrap_err();
    assert_eq!(err.code, "card_not_found");
    assert_eq!(ctx.similar("Lightning Bolt", 0).unwrap_err().code, "bad_query");

    let vers = ctx.versatile(10).unwrap();
    assert_eq!(vers["object"], "versatile_cards");
    let vrows = vers["versatile"].as_array().unwrap();
    assert_eq!(vrows.len(), 10);
    for w in vrows.windows(2) {
        assert!(
            w[0]["clusters_present"].as_u64().unwrap()
                >= w[1]["clusters_present"].as_u64().unwrap()
        );
    }
    assert!(vrows[0]["clusters_present"].as_u64().unwrap() >= 1);
    assert_eq!(ctx.versatile(0).unwrap_err().code, "bad_query");
}

#[test]
fn card_recommendations_from_deck_and_commander_are_explainable() {
    let (corpus, sha, model) = ctx_parts();
    let ctx = Context::new(&corpus, &model, &sha).unwrap();
    let sample = parse_card_list(FIXTURE_SAMPLE_DECK).unwrap();
    let rec = ctx.recommend_cards(&sample, "deck", 8).unwrap();
    assert_eq!(rec["object"], "card_recommendations");
    assert_eq!(rec["source"], "deck");
    assert_eq!(rec["count"], 8);
    assert_eq!(rec["recommendations"].as_array().unwrap().len(), 8);
    let seed_names: Vec<String> = sample.iter().map(|c| c.name.clone()).collect();
    for r in rec["recommendations"].as_array().unwrap() {
        let card = r["card"].as_str().unwrap();
        assert!(!seed_names.iter().any(|s| s == card), "seed card {card} recommended");
        let score = r["score"].as_f64().unwrap();
        let reasons = r["reasons"].as_array().unwrap();
        assert_eq!(reasons.len(), 3);
        let sum: f64 = reasons.iter().map(|x| x["contribution"].as_f64().unwrap()).sum();
        assert!((sum - score).abs() < 1e-9, "score {score} != contributions {sum}");
        let types: Vec<&str> = reasons.iter().map(|x| x["type"].as_str().unwrap()).collect();
        assert_eq!(types, vec!["co_occurrence", "profile_similarity", "cluster_affinity"]);
    }
    let top_names: Vec<&str> = rec["recommendations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["card"].as_str().unwrap())
        .collect();
    assert!(
        top_names.iter().any(|c| ["Goblin Guide", "Monastery Swiftspear", "Searing Blaze", "Incinerate"].contains(c)),
        "expected burn recommendations, got {top_names:?}"
    );
    let scores: Vec<f64> = rec["recommendations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["score"].as_f64().unwrap())
        .collect();
    assert!(scores.windows(2).all(|w| w[0] >= w[1] - 1e-12));

    // Commander mode.
    let commander = vec![CardCount { name: "Omnath, Locus of Rage".into(), qty: 1 }];
    let crec = ctx.recommend_cards(&commander, "commander", 5).unwrap();
    let cnames: Vec<&str> = crec["recommendations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["card"].as_str().unwrap())
        .collect();
    assert!(cnames.contains(&"Rampant Growth"), "commander recs: {cnames:?}");
    assert!(cnames.contains(&"Cultivate"), "commander recs: {cnames:?}");
    assert!(!cnames.contains(&"Omnath, Locus of Rage"));
    assert_eq!(crec["source"], "commander");

    // Unknown seeds are reported and ignored; no known seeds is an error.
    let mixed = vec![
        CardCount { name: "Lightning Bolt".into(), qty: 4 },
        CardCount { name: "Nonexistent Card".into(), qty: 1 },
    ];
    let mrec = ctx.recommend_cards(&mixed, "deck", 3).unwrap();
    assert_eq!(mrec["ignored_seed_cards"], json!(["Nonexistent Card"]));
    let only_unknown = vec![CardCount { name: "Nonexistent Card".into(), qty: 1 }];
    assert_eq!(ctx.recommend_cards(&only_unknown, "deck", 3).unwrap_err().code, "bad_query");
    assert_eq!(ctx.recommend_cards(&sample, "deck", 0).unwrap_err().code, "bad_query");
}

#[test]
fn deck_recommendations_rank_overlap_and_explain() {
    let (corpus, sha, model) = ctx_parts();
    let ctx = Context::new(&corpus, &model, &sha).unwrap();
    let sample = parse_card_list(FIXTURE_SAMPLE_DECK).unwrap();
    let rec = ctx.recommend_decks(&sample, None, "deck", 5).unwrap();
    assert_eq!(rec["object"], "deck_recommendations");
    assert_eq!(rec["count"], 5);
    let rows = rec["recommendations"].as_array().unwrap();
    let top = &rows[0];
    assert_eq!(top["archetype"], "burn");
    assert!(top["deck_id"].as_str().unwrap().starts_with("burn-"));
    assert_eq!(top["shared_count"], 4);
    assert!((top["containment"].as_f64().unwrap() - 1.0).abs() < 1e-12);
    assert!((top["jaccard"].as_f64().unwrap() - 4.0 / 7.0).abs() < 1e-12);
    let score = top["score"].as_f64().unwrap();
    let reasons = top["reasons"].as_array().unwrap();
    assert_eq!(reasons.len(), 3);
    let sum: f64 = reasons.iter().map(|x| x["contribution"].as_f64().unwrap()).sum();
    assert!((sum - score).abs() < 1e-9, "{score} vs {sum}");
    let types: Vec<&str> = reasons.iter().map(|x| x["type"].as_str().unwrap()).collect();
    assert_eq!(types, vec!["quantity_cosine", "seed_containment", "jaccard_overlap"]);
    assert!(!top["shared_cards"].as_array().unwrap().is_empty());
    assert!(!top["suggested_cards"].as_array().unwrap().is_empty());
    for w in rows.windows(2) {
        assert!(w[0]["score"].as_f64().unwrap() >= w[1]["score"].as_f64().unwrap() - 1e-12);
    }
    // deck_id input excludes that deck from its own recommendation.
    let burn1 = &corpus.decks[0];
    let seeds = burn1
        .cards
        .iter()
        .map(|c| CardCount { name: c.name.clone(), qty: c.qty })
        .collect::<Vec<_>>();
    let rec_self = ctx.recommend_decks(&seeds, Some(&burn1.id), "deck_id", 16).unwrap();
    let ids: Vec<&str> = rec_self["recommendations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["deck_id"].as_str().unwrap())
        .collect();
    assert!(!ids.contains(&"burn-1"));
    assert!(ids.len() >= 3);
    assert!(ids[..3].iter().all(|id| id.starts_with("burn-")), "top decks: {ids:?}");
    assert_eq!(ctx.recommend_decks(&seeds, None, "deck", 0).unwrap_err().code, "bad_query");
    let unknown = vec![CardCount { name: "Nowhere Card".into(), qty: 1 }];
    assert_eq!(ctx.recommend_decks(&unknown, None, "deck", 4).unwrap_err().code, "bad_query");
}

#[test]
fn evaluation_harness_metrics_are_deterministic_and_reasonable() {
    let (corpus, sha, model) = ctx_parts();
    let eval = run_evaluation(&corpus, &model, &sha, 5).unwrap();
    assert_eq!(eval["object"], "evaluation");
    assert_eq!(eval["params"]["clusters"], 4);
    let card = &eval["card_leave_one_out"];
    assert_eq!(card["cases"], 138);
    assert_eq!(card["k"], 5);
    let hit_rate = card["hit_rate_at_k"].as_f64().unwrap();
    let mrr = card["mrr"].as_f64().unwrap();
    assert!(hit_rate >= 0.75, "card hit rate too low: {hit_rate}");
    assert!(mrr >= 0.5, "card mrr too low: {mrr}");
    let deck = &eval["deck_holdout"];
    assert_eq!(deck["cases"], 16);
    assert!(deck["top1_accuracy"].as_f64().unwrap() >= 0.6, "deck top1: {}", deck["top1_accuracy"]);
    assert!(deck["mrr"].as_f64().unwrap() >= 0.7);
    assert_eq!(eval["clustering"]["deterministic_rebuild"], true);
    let eval2 = run_evaluation(&corpus, &model, &sha, 5).unwrap();
    assert_eq!(eval, eval2);
    assert_eq!(run_evaluation(&corpus, &model, &sha, 0).unwrap_err().code, "bad_query");
}

#[test]
fn ui_assets_render_structured_results_and_about_section() {
    let html = include_str!("../assets/index.html");
    let js = include_str!("../assets/app.js");
    let css = include_str!("../assets/style.css");

    // Every recommendation panel exposes a rendered-result region plus a raw JSON disclosure.
    for id in [
        "rec-cards-result",
        "rec-decks-result",
        "similar-result",
        "versatile-result",
        "clusters-result",
        "eval-result",
        "models-result",
        "data-result",
        "status-summary",
        "rec-cards-form",
        "rec-decks-form",
        "similar-form",
        "clusters-form",
        "eval-submit",
        "corpus-file",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "index missing #{id}");
    }
    assert!(html.matches("<details class=\"raw\">").count() >= 6, "raw JSON blocks should be collapsed details");
    assert!(!html.contains("Raw response"), "old raw-response heading should be gone");
    assert!(html.contains("id=\"about\""), "about section missing");
    assert!(html.contains("href=\"#about\""), "about nav should target the in-page section");
    assert!(html.contains("id=\"rec-cards-commander\"") && html.contains("overrides the decklist above"),
        "commander precedence should be explained");
    assert!(
        html.contains("href=\"/api/export\"") && html.contains("download=\"p28-state.json\""),
        "state export should be a download link"
    );
    assert!(html.contains("aria-label=\"Primary\"") && html.contains("Skip to content"));
    assert!(html.contains("MTG Recommender"));
    assert!(html.contains("clean-room"));

    // Structured renderers exist and errors clear stale structured + raw output.
    for fn_name in [
        "renderCardRecommendations",
        "renderDeckRecommendations",
        "renderSimilarCards",
        "renderVersatile",
        "renderClusters",
        "renderEvaluation",
        "renderModelList",
        "renderTrainedModel",
        "renderCorpus",
        "renderFeatures",
        "renderProvenance",
        "renderImportCorpus",
    ] {
        assert!(js.contains(fn_name), "app.js missing {fn_name}");
    }
    assert!(js.contains("clearResult") && js.contains("replaceChildren"));
    assert!(js.contains("aria-busy") && js.contains("Working…"));
    assert!(js.contains("pathname === \"/about\""), "about deep-link handling missing");
    assert!(!js.contains("innerHTML"), "results must be built with textContent, never innerHTML");

    // Clean-room paper/red palette observed from the published project writeup.
    assert!(css.contains("--bg: #fdf0d5"));
    assert!(css.contains("--heading: #af1d21"));
    assert!(css.contains("--accent: #c72026"));
    assert!(css.contains(".rank-item") && css.contains(".metric-table"));
    assert!(css.contains("outline: 3px solid var(--focus)"));
    assert!(css.contains("@media (max-width: 820px)") && css.contains("@media (max-width: 520px)"));

    // The shipped assets never reference external URLs.
    for asset in [html, js, css] {
        assert!(!asset.contains("http://") && !asset.contains("https://"));
    }
}

#[test]
fn fixture_hashes_cover_committed_inputs() {
    let hashes = fixture_hashes();
    assert_eq!(hashes.len(), 4);
    let names: Vec<&str> = hashes.iter().map(|h| h.0.as_str()).collect();
    assert!(names.contains(&"fixtures/corpus.json"));
    assert!(names.contains(&"fixtures/corpus-mini.json"));
    assert!(names.contains(&"fixtures/sample-deck.txt"));
    assert!(names.contains(&"migrations/0001_init.sql"));
    for (name, sha, bytes) in hashes {
        assert_eq!(sha.len(), 64, "{name}");
        assert!(bytes > 0, "{name}");
    }
    let raw = parse_corpus(FIXTURE_CORPUS).unwrap();
    assert_eq!(raw, parse_corpus(FIXTURE_CORPUS).unwrap());
}
