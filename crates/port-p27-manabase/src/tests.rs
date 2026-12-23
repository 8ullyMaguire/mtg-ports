use super::*;

fn db() -> CardDb {
    CardDb::embedded().expect("embedded fixture parses")
}

fn run_small(code: &str, trials: usize, maxturns: usize, seed: u64, on_the_draw: bool) -> RunOutput {
    let input = RunInput {
        code: code.to_string(),
        trials,
        maxturns,
        on_the_draw,
        mulligans: false,
        seed: Some(seed),
        deck_name: Some("test".to_string()),
        record_lines: false,
    };
    run_simulation(&input, &db()).expect("simulation ok")
}

#[test]
fn embedded_cards_parse_and_classify() {
    let db = db();
    assert_eq!(db.len(), 29);
    assert!(db.is_land("Forest"));
    assert!(!db.is_land("Elvish Mystic"));
    assert!(db.is_creature("Elvish Mystic"));
    assert!(db.require("Siege Rhino").is_ok());
    assert_eq!(db.require("Plains").unwrap().supertypes, vec!["Basic"]);
    assert!(db.get("Flooded Strand").unwrap().text.contains("Plains"));
    let parsed = parse_cards_json(FIXTURE_CARDS).unwrap();
    assert_eq!(parsed.len(), 29);
    let arr = parse_cards_json(r#"[{"name":"X","manaCost":"{R}","cmc":1,"types":["Instant"],"text":"x"}]"#).unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0].mana_cost, "{R}");
    assert!(parse_cards_json("not json").is_err());
    assert!(parse_cards_json("{}").is_err());
}

#[test]
fn decklist_parser_handles_formats_sideboard_comments_and_errors() {
    let db = db();
    let text = "# comment line\n4x Siege Rhino\n2\tLightning Bolt\n4 Lightning Bolt\nSideboard\n3 Chained to the Rocks\n";
    let parsed = parse_decklist(text, &db).unwrap();
    assert_eq!(parsed.count("Siege Rhino"), 4);
    // Upstream overwrites duplicate card lines rather than summing.
    assert_eq!(parsed.count("Lightning Bolt"), 4);
    assert_eq!(parsed.count("Chained to the Rocks"), 0);
    assert_eq!(parsed.size, 8);
    assert_eq!(parsed.cards.len(), 2);
    let err = parse_decklist("1 Not A Real Card\n4 Plains\n", &db).unwrap_err();
    assert!(err.contains("card not found: Not A Real Card"), "{err}");
    assert!(parse_decklist("just words\n", &db).is_err());

    let sample = parse_decklist(FIXTURE_DECK, &db).unwrap();
    assert_eq!(sample.size, 60);
    assert_eq!(sample.count("Siege Rhino"), 4);
    let fetch = parse_decklist(FIXTURE_FETCH_DECK, &db).unwrap();
    assert_eq!(fetch.size, 60);
    assert_eq!(fetch.count("Flooded Strand"), 4);
}

#[test]
fn mana_pool_parsing_and_symbols() {
    let p = ManaPool::parse("{1}{W}{B}{G}");
    assert_eq!((p.w, p.b, p.g, p.colorless, p.total()), (1, 1, 1, 1, 4));
    assert_eq!(p.symbols(), vec!["W", "B", "G", "1"]);
    let x = ManaPool::parse("{X}{U}");
    assert_eq!(x.total(), 1);
    assert_eq!(ManaPool::parse("{2}{W}{W}").symbols(), vec!["W", "W", "2"]);
    assert_eq!(ManaPool::parse("{0}").total(), 0);
}

#[test]
fn mana_base_parses_lands_fetches_checks_and_producers() {
    let db = db();
    let parsed = parse_decklist(FIXTURE_DECK, &db).unwrap();
    let base = ManaBase::from_deck(&parsed, &db);
    assert!(base.has_ramp);
    assert!(base.has_urborg);
    let forest = base.entry("Forest").unwrap();
    assert!(forest.is_land && forest.can_produce('G') && !forest.can_produce('R'));

    let temple = base.entry("Temple of Malady").unwrap();
    assert!(temple.scry);
    assert!(temple.can_produce('B') && temple.can_produce('G'));
    assert!(!temple.can_produce('W'));

    let strand = base.entry("Windswept Heath").unwrap();
    assert_eq!(strand.fetches, vec!['W', 'G']);
    assert!(!strand.can_produce_any());

    let temple_garden = base.entry("Temple Garden").unwrap();
    assert_eq!(temple_garden.colors, vec!['G', 'W']);
    assert!(temple_garden.text.contains("you may pay 2 life"));

    let mystic = base.entry("Elvish Mystic").unwrap();
    assert!(!mystic.is_land && mystic.is_creature);
    assert_eq!(mystic.colors, vec!['G']);

    let caryatid = base.entry("Sylvan Caryatid").unwrap();
    assert!(caryatid.any_color);
    assert_eq!(caryatid.color_labels().len(), 5);

    let banner = base.entry("Abzan Banner").unwrap();
    assert!(!banner.is_creature);
    assert_eq!(banner.colors, vec!['W', 'B', 'G']);

    let fetch_parsed = parse_decklist(FIXTURE_FETCH_DECK, &db).unwrap();
    let fetch_base = ManaBase::from_deck(&fetch_parsed, &db);
    let flooded = fetch_base.entry("Flooded Strand").unwrap();
    assert_eq!(flooded.fetches, vec!['W', 'U']);
    let glacial = fetch_base.entry("Glacial Fortress").unwrap();
    assert_eq!(glacial.checks, vec!["Plains", "Island"]);
    assert!(glacial.can_produce('W') && glacial.can_produce('U'));
    let wilds = fetch_base.entry("Evolving Wilds").unwrap();
    assert!(wilds.fetch_basic && wilds.fetches.is_empty());
}

#[test]
fn colored_source_counting_matches_fixture_deck() {
    let db = db();
    let report = sources_report(FIXTURE_DECK, &db).unwrap();
    assert_eq!(report.deck_size, 60);
    assert_eq!(report.land_count, 32);
    assert_eq!(report.mana_source_count, 10);
    assert_eq!(report.mana_rock_count, 2);
    assert_eq!(report.ramp_count, 10);
    assert!(report.has_ramp);
    assert!(report.has_urborg);
    assert_eq!(report.colored_sources["W"], 18);
    assert_eq!(report.colored_sources["U"], 2);
    assert_eq!(report.colored_sources["B"], 12);
    assert_eq!(report.colored_sources["R"], 6);
    assert_eq!(report.colored_sources["G"], 22);
    assert_eq!(report.total_mana_sources, 36);
    let row = report.sources.iter().find(|r| r.name == "Forest").unwrap();
    assert_eq!(row.count, 6);
    assert!(row.effects.contains(&"{G}".to_string()));
    let fetch_row = report.sources.iter().find(|r| r.name == "Windswept Heath").unwrap();
    assert!(fetch_row.is_land && !fetch_row.is_mana_source);
    assert!(fetch_row.effects.contains(&"fetch:Forest".to_string()));
    assert!(fetch_row.effects.contains(&"fetch:Plains".to_string()));
}

#[test]
fn mulligan_rule_is_exact() {
    assert_eq!(mulligan_land_filter(7), &[0, 1, 6, 7]);
    assert_eq!(mulligan_land_filter(6), &[0, 1, 5, 6]);
    assert_eq!(mulligan_land_filter(5), &[0, 5]);
    assert!(mulligan_land_filter(4).is_empty());
    for lands in 0..=7 {
        assert_eq!(should_mulligan(7, lands), matches!(lands, 0 | 1 | 6 | 7));
        assert_eq!(should_mulligan(6, lands), lands <= 6 && matches!(lands, 0 | 1 | 5 | 6));
        assert_eq!(should_mulligan(5, lands), lands <= 5 && matches!(lands, 0 | 5));
        assert!(!should_mulligan(4, lands));
    }
}

#[test]
fn mulligan_simulation_respects_land_filters() {
    // With 2 lands in 60, almost every 7-card hand is mulliganed down to 4.
    let input = RunInput {
        code: "2 Forest\n4 Lightning Bolt\n54 Siege Rhino\n".to_string(),
        trials: 200,
        maxturns: 3,
        on_the_draw: false,
        mulligans: true,
        seed: Some(11),
        deck_name: Some("mull".into()),
        record_lines: false,
    };
    let out = run_simulation(&input, &db()).unwrap();
    assert!(out.hand_sizes[&4] > 100, "{:?}", out.hand_sizes);
    assert!(out.hand_sizes[&4] > out.hand_sizes[&7]);
    assert_eq!(out.hand_sizes[&7] + out.hand_sizes[&6] + out.hand_sizes[&5] + out.hand_sizes[&4], 200);
}

#[test]
fn can_pay_colors_generic_and_urborg() {
    let db = db();
    let parsed = parse_decklist("4 Forest\n4 Urborg, Tomb of Yawgmoth\n", &db).unwrap();
    let base = ManaBase::from_deck(&parsed, &db);
    let black = ManaPool::parse("{B}");
    assert!(!can_pay(&black, &["Forest".to_string()], &base, false));
    assert!(can_pay(&black, &["Forest".to_string()], &base, true));
    assert!(can_pay(&ManaPool::parse("{1}{G}"), &["Forest".to_string(), "Urborg, Tomb of Yawgmoth".to_string()], &base, true));
    assert!(!can_pay(&ManaPool::parse("{G}{G}"), &["Forest".to_string()], &base, false));
    assert!(can_pay(&ManaPool::parse("{2}"), &["Forest".to_string(), "Forest".to_string()], &base, false));
    assert!(can_pay(&ManaPool::parse("{0}"), &[], &base, false));
    assert!(!can_pay(&ManaPool::parse("{2}"), &["Forest".to_string()], &base, false));

    let fetch_parsed = parse_decklist(FIXTURE_FETCH_DECK, &db).unwrap();
    let fetch_base = ManaBase::from_deck(&fetch_parsed, &db);
    let white = ManaPool::parse("{W}");
    assert!(can_pay(&white, &["Glacial Fortress".to_string()], &fetch_base, false));
    assert!(can_pay(&white, &["Hallowed Fountain".to_string(), "Temple Garden".to_string()], &fetch_base, false));
    assert!(!can_pay(&ManaPool::parse("{W}{U}{R}"), &["Glacial Fortress".to_string(), "Temple Garden".to_string()], &fetch_base, false));
}

#[test]
fn fetch_targets_are_constrained_to_legal_lands() {
    let db = db();
    let parsed = parse_decklist(FIXTURE_FETCH_DECK, &db).unwrap();
    let base = ManaBase::from_deck(&parsed, &db);
    let flooded = base.entry("Flooded Strand").unwrap();
    let targets = valid_fetch_targets(&parsed.deck, flooded, &db);
    assert!(targets.contains(&"Hallowed Fountain".to_string()), "{targets:?}");
    assert!(targets.contains(&"Temple Garden".to_string()), "{targets:?}");
    assert!(!targets.contains(&"Mountain".to_string()));
    assert!(!targets.contains(&"Forest".to_string()));
    assert!(!targets.contains(&"Glacial Fortress".to_string()));

    let wilds = base.entry("Evolving Wilds").unwrap();
    let wild_targets = valid_fetch_targets(&parsed.deck, wilds, &db);
    let mut sorted = wild_targets.clone();
    sorted.sort();
    assert_eq!(sorted, vec!["Forest".to_string(), "Mountain".to_string()]);
}

#[test]
fn checkland_tapped_logic() {
    let db = db();
    let parsed = parse_decklist(FIXTURE_FETCH_DECK, &db).unwrap();
    let base = ManaBase::from_deck(&parsed, &db);
    let glacial = base.entry("Glacial Fortress").unwrap();
    assert!(checkland_enters_tapped(glacial, &[], &db));
    assert!(!checkland_enters_tapped(glacial, &["Plains".to_string()], &db));
    assert!(!checkland_enters_tapped(glacial, &["Hallowed Fountain".to_string()], &db));
    assert!(!checkland_enters_tapped(glacial, &["Temple Garden".to_string()], &db));
    assert!(checkland_enters_tapped(glacial, &["Forest".to_string()], &db));
    let forest_entry = base.entry("Forest").unwrap();
    assert!(!checkland_enters_tapped(forest_entry, &[], &db));
}

#[test]
fn chained_to_the_rocks_requires_mountain_in_play() {
    let without = "4 Plains\n4 Chained to the Rocks\n";
    let out = run_small(without, 50, 2, 5, false);
    let chained = out.cards.iter().find(|c| c.card == "Chained to the Rocks").unwrap();
    assert_eq!(chained.casts_by_turn.iter().sum::<usize>(), 0);

    let with = "4 Plains\n2 Mountain\n2 Chained to the Rocks\n";
    let out = run_small(with, 80, 2, 5, false);
    let chained = out.cards.iter().find(|c| c.card == "Chained to the Rocks").unwrap();
    assert!(chained.drawn > 0);
    assert!(chained.casts_by_turn.iter().sum::<usize>() > 0, "{chained:?}");
}

#[test]
fn mana_dorks_and_rocks_are_usable_in_simulation() {
    let db = db();
    let report = sources_report("4 Forest\n4 Elvish Mystic\n4 Abzan Banner\n4 Courser of Kruphix\n", &db).unwrap();
    assert_eq!(report.mana_source_count, 8);
    assert_eq!(report.mana_rock_count, 4);
    assert!(report.colored_sources["W"] >= 4);
    assert!(report.colored_sources["G"] >= 8);

    let code = "4 Forest\n4 Elvish Mystic\n4 Abzan Banner\n4 Courser of Kruphix\n";
    let out = run_small(code, 90, 4, 9, false);
    let mystic = out.cards.iter().find(|c| c.card == "Elvish Mystic").unwrap();
    let banner = out.cards.iter().find(|c| c.card == "Abzan Banner").unwrap();
    let courser = out.cards.iter().find(|c| c.card == "Courser of Kruphix").unwrap();
    assert!(mystic.casts_by_turn.iter().sum::<usize>() > 0, "{mystic:?}");
    assert!(banner.casts_by_turn.iter().sum::<usize>() > 0, "{banner:?}");
    assert!(courser.casts_by_turn.iter().sum::<usize>() > 0, "{courser:?}");
}

#[test]
fn satyr_wayfinder_and_courser_special_effects_run() {
    let db = db();
    let parsed = parse_decklist(FIXTURE_DECK, &db).unwrap();
    let base = ManaBase::from_deck(&parsed, &db);
    assert!(matches!(base.spell_effects.get("Satyr Wayfinder"), Some(SpellEffect::DigForLand(4))));
    assert!(matches!(base.spell_effects.get("Courser of Kruphix"), Some(SpellEffect::PlayLandsFromTop)));
    let out = run_small(FIXTURE_DECK, 50, 4, 21, false);
    let satyr = out.cards.iter().find(|c| c.card == "Satyr Wayfinder").unwrap();
    let courser = out.cards.iter().find(|c| c.card == "Courser of Kruphix").unwrap();
    assert!(satyr.drawn > 0 && satyr.casts_by_turn.iter().sum::<usize>() > 0, "{satyr:?}");
    assert!(courser.drawn > 0 && courser.casts_by_turn.iter().sum::<usize>() > 0, "{courser:?}");
}

#[test]
fn simulation_is_deterministic_and_order_sensitive() {
    let db = db();
    let input = RunInput {
        code: FIXTURE_DECK.to_string(),
        trials: 60,
        maxturns: 4,
        on_the_draw: false,
        mulligans: true,
        seed: Some(7),
        deck_name: Some("sample".into()),
        record_lines: false,
    };
    let a = run_simulation(&input, &db).unwrap();
    let b = run_simulation(&input, &db).unwrap();
    assert_eq!(serde_json::to_string(&a).unwrap(), serde_json::to_string(&b).unwrap());
    assert_eq!(a.seed, 7);
    assert_eq!(a.deck_size, 60);
    assert_eq!(a.trials, 60);
    assert_eq!(a.maxturns, 4);
    assert!(a.on_the_play && !a.on_the_draw);
    assert!(a.deck_sha256.len() == 64);

    let mut draw_input = input.clone();
    draw_input.on_the_draw = true;
    let d = run_simulation(&draw_input, &db).unwrap();
    assert!(d.on_the_draw && !d.on_the_play);
    assert_ne!(serde_json::to_string(&a).unwrap(), serde_json::to_string(&d).unwrap());

    // Castability probabilities are monotonic by turn for every card.
    for card in &a.cards {
        for i in 1..card.casts_by_turn.len() {
            assert!(card.casts_by_turn[i] >= card.casts_by_turn[i - 1], "{} turn {}", card.card, i);
        }
        for p in &card.probabilities {
            if let Some(v) = p {
                assert!((0.0..=1.0).contains(v));
            }
        }
    }
    assert!(!a.lines.is_empty() || true); // silent mode keeps lines less than printed mode
    assert!(a.lines.is_empty());
}

#[test]
fn lines_of_play_exploration_prints_and_silent_mode_is_quiet() {
    let db = db();
    let input = RunInput {
        code: FIXTURE_DECK.to_string(),
        trials: 1,
        maxturns: 4,
        on_the_draw: false,
        mulligans: true,
        seed: Some(3),
        deck_name: Some("sample".into()),
        record_lines: true,
    };
    let out = run_simulation(&input, &db).unwrap();
    assert!(!out.lines.is_empty());
    let text = out.lines.join("\n");
    assert!(text.contains("Opening hand:"));
    assert!(text.contains("Turn 1:"));
    assert!(text.contains("Cast "));
    let mut silent = input.clone();
    silent.record_lines = false;
    let out_silent = run_simulation(&silent, &db).unwrap();
    assert!(out_silent.lines.is_empty());
}

#[test]
fn report_renderers_emit_expected_shapes() {
    let input = RunInput {
        code: "4 Lightning Bolt\n4 Mountain\n4 Plains\n4 Siege Rhino\n".to_string(),
        trials: 40,
        maxturns: 3,
        on_the_draw: false,
        mulligans: true,
        seed: Some(12),
        deck_name: Some("report-test".into()),
        record_lines: false,
    };
    let out = run_simulation(&input, &db()).unwrap();
    let view = out.report_view();
    let text = render_report_text(&view);
    assert!(text.contains("Finished running report-test - On the Play. Ran 40 trials."));
    assert!(text.contains("Kept "));
    assert!(text.contains("Lightning Bolt"));
    assert!(text.contains("Cast by 1:"));
    let html = render_report_html(&view);
    assert!(html.contains("<table>") && html.contains("Lightning Bolt") && html.contains("Turn1"));
    let reddit = render_report_reddit(&view);
    assert!(reddit.contains("| Turn 1") && reddit.contains("Lightning Bolt"));
    let draw_view = ReportView {
        on_the_draw: true,
        ..view.clone()
    };
    assert!(render_report_text(&draw_view).contains("On the Draw"));
}

#[test]
fn benchmarks_match_upstream_hypergeometric_values() {
    let out = build_benchmarks(60, 24).unwrap();
    assert!((out.keep_probability["7"] - 0.8439016887631118).abs() < 1e-9);
    assert!((out.keep_probability["6"] - 0.11662357449695596).abs() < 1e-9);
    assert!((out.keep_probability["5"] - 0.03644270199141307).abs() < 1e-9);
    assert!((out.keep_probability["4"] - 0.003032034748519207).abs() < 1e-9);
    assert!((out.on_the_play["1"] - 0.9996141659673354).abs() < 1e-9);
    assert!((out.on_the_play["2"] - 0.9928329519858352).abs() < 1e-9);
    assert!((out.on_the_play["3"] - 0.8524984479014863).abs() < 1e-9);
    assert!((out.on_the_play["4"] - 0.6548921060230839).abs() < 1e-9);
    assert!((out.on_the_play["5"] - 0.45734589642095946).abs() < 1e-9);
    assert!(out.on_the_draw["4"] > out.on_the_play["4"]);
    assert_eq!(out.mulligan_strategy["7"], vec![0, 1, 6, 7]);
    let text = benchmarks_text(60, 24).unwrap();
    assert!(text.contains("Stats for a 60 card deck that has 24 basic lands."));
    assert!(text.contains("CMC 4:"));
    assert!(build_benchmarks(60, 61).is_err());
    assert!(benchmarks_json(60, 24).unwrap().contains("\"deck_size\": 60"));
}

#[test]
fn benchmarks_fixture_is_exact() {
    let expected: BenchmarksOutput = serde_json::from_str(FIXTURE_BENCHMARKS).unwrap();
    let actual = build_benchmarks(60, 24).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(benchmarks_json(60, 24).unwrap(), FIXTURE_BENCHMARKS);
}

#[test]
fn normalize_input_shapes_and_validation() {
    let v = serde_json::json!({
        "code": "4 Lightning Bolt\n4 Mountain",
        "runs": 30,
        "max_turns": 4,
        "on_the_play": true,
        "name": "api-test",
        "verbose": true,
        "seed": "42"
    });
    let input = normalize_run_input(&v).unwrap();
    assert_eq!(input.trials, 30);
    assert_eq!(input.maxturns, 4);
    assert!(!input.on_the_draw);
    assert_eq!(input.deck_name.as_deref(), Some("api-test"));
    assert!(input.record_lines);
    assert_eq!(input.seed, Some(42));
    assert!(normalize_run_input(&serde_json::json!({"code": ""})).is_err());
    assert!(normalize_run_input(&serde_json::json!({"code": "4 Mountain", "trials": 0})).is_err());
    assert!(normalize_run_input(&serde_json::json!({"code": "4 Mountain", "maxturns": 99})).is_err());
    assert!(normalize_run_input(&serde_json::json!({"code": "4 Mountain", "on_the_draw": true, "on_the_play": true})).is_ok());
}

fn synthetic_card(name: &str, cmc: f64, casts: &[usize], draws: &[usize]) -> CardReport {
    let probabilities = casts
        .iter()
        .zip(draws.iter())
        .map(|(c, d)| if *d > 0 { Some(*c as f64 / *d as f64) } else { None })
        .collect();
    CardReport {
        card: name.to_string(),
        cmc,
        drawn: draws.first().copied().unwrap_or(0),
        casts_by_turn: casts.to_vec(),
        draws_by_turn: draws.to_vec(),
        probabilities,
    }
}

fn synthetic_report(name: &str, maxturns: usize, cards: Vec<CardReport>) -> ReportView {
    ReportView {
        deck_name: name.to_string(),
        deck_sha256: "0".repeat(64),
        maxturns,
        trials: 100,
        on_the_draw: false,
        mulligans: true,
        hand_sizes: [(4, 0), (5, 1), (6, 10), (7, 89)].into_iter().collect(),
        cards,
        lines: Vec::new(),
    }
}

#[test]
fn report_ci_markers_match_observed_upstream_formats() {
    // Plenty of successes/failures -> 84.0% +- 7.2% (approx); upstream prints
    // numeric +- / &plusmn; / ± markers and never a placeholder.
    let view = synthetic_report(
        "ci",
        2,
        vec![synthetic_card("Lightning Bolt", 1.0, &[84, 90], &[100, 100])],
    );
    let text = render_report_text(&view);
    assert!(text.contains("Cast by 1:  84.0%+-"), "{text}");
    assert!(!text.contains("???"), "{text}");
    let html = render_report_html(&view);
    assert!(html.contains("84.0%&plusmn;"), "{html}");
    assert!(!html.contains("???"), "{html}");
    let reddit = render_report_reddit(&view);
    assert!(reddit.contains("84.0%±"), "{reddit}");
    assert!(!reddit.contains("???"), "{reddit}");

    // Sparse samples must omit the marker entirely rather than print "+-???%".
    let sparse = synthetic_report(
        "sparse",
        2,
        vec![synthetic_card("Rare Card", 1.0, &[3, 4], &[10, 10])],
    );
    let sparse_text = render_report_text(&sparse);
    assert!(!sparse_text.contains("???"), "{sparse_text}");
    assert!(!sparse_text.contains("+-"), "{sparse_text}");
    assert!(sparse_text.contains("Cast by 1:  30.0%"), "{sparse_text}");
    let sparse_reddit = render_report_reddit(&sparse);
    assert!(sparse_reddit.contains("| 30.0%"), "{sparse_reddit}");
    assert!(!sparse_reddit.contains("±"), "{sparse_reddit}");
}

#[test]
fn compare_shared_spells_on_curve_matches_observed_shape() {
    let deck_a = synthetic_report(
        "deck-a",
        5,
        vec![
            synthetic_card("Lightning Bolt", 1.0, &[90, 95, 95, 95, 95], &[100; 5]),
            synthetic_card("Siege Rhino", 4.0, &[0, 0, 0, 60, 80], &[100; 5]),
            synthetic_card("Dig Through Time", 8.0, &[0; 5], &[100; 5]),
            synthetic_card("Only In A", 2.0, &[10; 5], &[100; 5]),
        ],
    );
    let deck_b = synthetic_report(
        "deck-b",
        5,
        vec![
            synthetic_card("Lightning Bolt", 1.0, &[70, 80, 80, 80, 80], &[100; 5]),
            synthetic_card("Siege Rhino", 4.0, &[0, 0, 0, 40, 70], &[100; 5]),
            synthetic_card("Dig Through Time", 8.0, &[0; 5], &[100; 5]),
            synthetic_card("Only In B", 2.0, &[10; 5], &[100; 5]),
        ],
    );
    let cmp = compare_decks(&[deck_a, deck_b]);
    assert_eq!(cmp.object, "comparison");
    assert_eq!(cmp.decks, vec!["deck-a", "deck-b"]);
    let names: Vec<&str> = cmp.spells.iter().map(|s| s.card.as_str()).collect();
    assert_eq!(names, vec!["Lightning Bolt", "Siege Rhino", "Dig Through Time"]);
    assert_eq!(cmp.spells[0].values[0], Some(0.9));
    assert_eq!(cmp.spells[0].values[1], Some(0.7));
    // CMC 8 is outside maxturns=5: shared spell kept with blank cells (upstream behavior).
    assert_eq!(cmp.spells[2].formatted, vec!["", ""]);
    assert!(cmp.reddit.contains("The following percentages are for casts **on curve**"));
    assert!(cmp.reddit.contains("Spell | deck-a | deck-b"));
    assert!(cmp.reddit.contains("Lightning Bolt | "));
    assert!(cmp.reddit.contains("90.0%±"), "{}", cmp.reddit);
    assert!(cmp.reddit.contains("70.0%±"), "{}", cmp.reddit);
    assert!(cmp.reddit.contains("Siege Rhino | "));
    assert!(!cmp.reddit.contains("Only In A"), "{}", cmp.reddit);
    assert!(!cmp.reddit.contains("Only In B"), "{}", cmp.reddit);
    let bolt_pos = cmp.reddit.find("Lightning Bolt").unwrap();
    let rhino_pos = cmp.reddit.find("Siege Rhino").unwrap();
    let dig_pos = cmp.reddit.find("Dig Through Time").unwrap();
    assert!(bolt_pos < rhino_pos && rhino_pos < dig_pos, "{}", cmp.reddit);
}
