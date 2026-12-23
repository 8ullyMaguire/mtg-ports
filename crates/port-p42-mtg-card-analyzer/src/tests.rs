use super::*;
use serde_json::json;

fn font() -> Font {
    parse_font(FIXTURE_FONT).unwrap()
}

fn catalog() -> Vec<CardRecord> {
    embedded_catalog().unwrap()
}

fn fixture(name: &str) -> &'static [u8] {
    embedded_fixture_bytes(&format!("images/{name}"))
        .unwrap_or_else(|| panic!("fixture {name} not embedded"))
}

// ---------------------------------------------------------------------------
// Fixture and catalog contract
// ---------------------------------------------------------------------------

#[test]
fn embedded_fixtures_and_hashes_are_stable() {
    let hashes = fixture_hashes();
    assert_eq!(hashes.len(), 13);
    let cards = hashes
        .iter()
        .find(|(n, _, _)| n == "fixtures/cards.json")
        .unwrap();
    assert_eq!(
        cards.1,
        "212f50b9c6d9308d8e6a47e978c9156cc6bbe21dddfd22550e08476ed7e4639e"
    );
    let pac = hashes
        .iter()
        .find(|(n, _, _)| n == "fixtures/images/pacifism_m20.bmp")
        .unwrap();
    assert_eq!(
        pac.1,
        "ffe30cfe7c6d2db719abc4badcf6e50c42dccfb0abbb9c689d1974d05f62dc41"
    );
    assert_eq!(pac.2, 31422);
    let manifest = embedded_manifest().unwrap();
    assert_eq!(manifest.len(), 10);
    for case in &manifest {
        assert!(embedded_fixture_bytes(&case.image).is_some(), "{}", case.id);
    }
}

#[test]
fn catalog_parsing_and_validation() {
    let cards = catalog();
    assert_eq!(cards.len(), 10);
    assert_eq!(unique_names(&cards).len(), 9);
    let bare = r#"[{"name":"Test Card","set_code":"TST","set_name":"Test","collector_number":"1","rarity":"common","mana_cost":"{1}","mana_value":1.0,"type_line":"Artifact","oracle_text":"","keywords":[],"price_usd":0.1}]"#;
    let parsed = parse_catalog(bare).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].name, "Test Card");
    assert!(parse_catalog("{}").is_err());
    assert!(parse_catalog(r#"{"schema":"wrong","source":"x","cards":[]}"#).is_err());
    assert!(parse_catalog(r#"{"schema":"p42-cards-fixture-v1","source":"x","cards":[]}"#).is_err());
    assert!(parse_catalog(r#"[{"name":"Bad","set_code":"TST","set_name":"T","collector_number":"1","rarity":"common","mana_cost":"","mana_value":-1.0,"type_line":"Artifact","oracle_text":""}]"#).is_err());
    assert_eq!(
        parse_catalog("not json").unwrap_err().to_string(),
        "catalog is not valid JSON"
    );
}

#[test]
fn manifest_parsing_rejects_bad_shape() {
    assert!(parse_manifest("{}").is_err());
    assert!(parse_manifest(r#"{"schema":"nope","fixtures":[]}"#).is_err());
    assert!(parse_manifest(r#"{"schema":"p42-regression-manifest-v1","fixtures":[]}"#).is_err());
}

// ---------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------

#[test]
fn config_validation_and_coercion() {
    let cfg = Config::default();
    assert_eq!(cfg.storage_adapter, "nedb");
    assert!(cfg.local_cache_enabled);
    assert!(!cfg.collection_enabled);
    assert_eq!(config_key_value(&cfg, "prettyLogging").unwrap(), json!(true));
    assert_eq!(config_key_value(&cfg, "storageAdapter").unwrap(), json!("nedb"));
    assert!(config_key_value(&cfg, "nope").is_err());

    let layer = validate_config_layer(
        &json!({"storageAdapter":"rds","localCacheEnabled":false,"cardNamesDbPath":"/tmp/x"}),
        "test",
    )
    .unwrap();
    assert_eq!(layer["storageAdapter"], json!("rds"));
    assert!(validate_config_layer(&json!({"storageAdapter":"mysql"}), "test").is_err());
    assert!(validate_config_layer(&json!({"unknownKey":true}), "test").is_err());
    assert!(validate_config_layer(&json!({"queryingEnabled":"true"}), "test").is_err());
    assert!(validate_config_layer(&json!([]), "test").is_err());

    assert_eq!(coerce_settable_value("queryingEnabled", "true").unwrap(), json!(true));
    assert_eq!(coerce_settable_value("collectionEnabled", "false").unwrap(), json!(false));
    assert_eq!(coerce_settable_value("storageAdapter", "rds").unwrap(), json!("rds"));
    assert!(coerce_settable_value("queryingEnabled", "1").is_err());
    assert!(coerce_settable_value("storageAdapter", "sqlite").is_err());
    assert!(coerce_settable_value("bogus", "true").is_err());
    assert_eq!(parse_env_bool("1", "X").unwrap(), true);
    assert_eq!(parse_env_bool("0", "X").unwrap(), false);
    assert_eq!(parse_env_bool("TRUE", "X").unwrap(), true);
    assert!(parse_env_bool("yes", "X").is_err());
}

// ---------------------------------------------------------------------------
// Image validation, BMP decode, fingerprint
// ---------------------------------------------------------------------------

#[test]
fn image_validation_limits_and_signatures() {
    let bmp = fixture("pacifism_m20.bmp");
    let info = validate_image_bytes(bmp).unwrap();
    assert_eq!(info.format, "BMP");
    assert_eq!((info.width, info.height), (420, 560));
    assert_eq!(info.bytes, 31422);

    // PNG signature/dimension check before decoding.
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&640u32.to_be_bytes());
    png.extend_from_slice(&480u32.to_be_bytes());
    png.extend_from_slice(&[8, 2, 0, 0, 0]);
    let png_info = validate_image_bytes(&png).unwrap();
    assert_eq!((png_info.format.as_str(), png_info.width, png_info.height), ("PNG", 640, 480));

    // GIF dimensions.
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&40u16.to_le_bytes());
    gif.extend_from_slice(&30u16.to_le_bytes());
    gif.extend_from_slice(&[0, 0, 0]);
    let gif_info = validate_image_bytes(&gif).unwrap();
    assert_eq!((gif_info.format.as_str(), gif_info.width, gif_info.height), ("GIF", 40, 30));

    // JPEG with SOF0 dimensions.
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08];
    jpeg.extend_from_slice(&300u16.to_be_bytes());
    jpeg.extend_from_slice(&500u16.to_be_bytes());
    jpeg.extend_from_slice(&[0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let jpg_info = validate_image_bytes(&jpeg).unwrap();
    assert_eq!((jpg_info.format.as_str(), jpg_info.width, jpg_info.height), ("JPEG", 500, 300));

    // Reject unsupported signatures even with a .bmp-like size.
    assert!(validate_image_bytes(b"II*\0some tiff bytes")
        .unwrap_err()
        .to_string()
        .contains("unsupported image format"));
    assert!(validate_image_bytes(b"tiny").unwrap_err().to_string().contains("too small"));

    // Oversized axis and pixel limits.
    let mut wide = png.clone();
    wide[16..20].copy_from_slice(&12_001u32.to_be_bytes());
    assert!(validate_image_bytes(&wide).unwrap_err().to_string().contains("12000-pixel"));
    let mut huge = png.clone();
    huge[16..20].copy_from_slice(&8_000u32.to_be_bytes());
    huge[20..24].copy_from_slice(&6_000u32.to_be_bytes());
    assert!(validate_image_bytes(&huge).unwrap_err().to_string().contains("40-megapixel"));
    let giant = vec![0u8; MAX_IMAGE_BYTES + 1];
    assert!(validate_image_bytes(&giant).unwrap_err().to_string().contains("32 MiB"));

    // Truncated BMP passes signature/dimensions but fails decode.
    assert!(decode_bmp(&bmp[..200]).is_err());
    assert!(decode_bmp(b"not bmp").is_err());
}

#[test]
fn bmp_decode_and_fingerprint() {
    let gray = decode_bmp(fixture("pacifism_m20.bmp")).unwrap();
    assert_eq!((gray.width, gray.height), (420, 560));
    assert!(gray.ink(0, 0), "border pixel must be ink");
    assert!(gray.ink(1, 1), "border pixel must be ink");
    // Interior between title and type line is white.
    assert!(!gray.ink(200, 180));
    let fp = image_dhash(&gray);
    assert_eq!(fp.len(), 16);
    assert!(fp.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(fp, image_dhash(&decode_bmp(fixture("pacifism_m20.bmp")).unwrap()));
    let other = decode_bmp(fixture("platinum_angel.bmp")).unwrap();
    assert_ne!(fp, image_dhash(&other));
}

// ---------------------------------------------------------------------------
// OCR layout + extraction
// ---------------------------------------------------------------------------

#[test]
fn text_layout_and_collector_extraction() {
    let f = font();
    let gray = decode_bmp(fixture("pacifism_m20.bmp")).unwrap();
    let bands = extract_text_bands(&gray, &f);
    assert_eq!(bands.len(), 3);
    assert_eq!(bands[0].text, "PACIFISM");
    assert_eq!(bands[1].text, "ENCHANTMENT");
    assert_eq!(bands[2].text, "M20 32 C");
    assert!(bands.iter().all(|b| b.confidence > 0.95 && b.y1 - b.y0 >= 10));

    let fields = extract_card_fields(&bands);
    assert_eq!(fields.title_text, "PACIFISM");
    assert_eq!(fields.type_line, "ENCHANTMENT");
    assert_eq!(fields.set_code, "M20");
    assert_eq!(fields.collector_number, "32");
    assert_eq!(fields.rarity, "common");
    assert!(fields.ocr_confidence > 0.95);
    assert_eq!(fields.bands.len(), 3);

    // Rarity mapping and invalid collector lines.
    assert_eq!(parse_collector_line("M10 218 M").unwrap().2, "mythic");
    assert_eq!(parse_collector_line("M19 123 U").unwrap().2, "uncommon");
    assert_eq!(parse_collector_line("M10 157 R").unwrap().2, "rare");
    assert!(parse_collector_line("NOT A LINE").is_none());
    assert!(parse_collector_line("M20").is_none());
    assert!(parse_collector_line("M20 ABC").is_none());
    assert!(parse_collector_line("M20 032 X").is_some());

    assert_eq!(normalize_collector_number("032"), "32");
    assert_eq!(normalize_collector_number("000"), "0");
    assert_eq!(normalize_collector_number("a-1"), "A-1");
}

// ---------------------------------------------------------------------------
// Normalization + fuzzy matching
// ---------------------------------------------------------------------------

#[test]
fn normalization_aliases_and_name_index() {
    assert_eq!(normalize_for_match("  Abrupt   Decay!! "), "ABRUPT DECAY");
    assert_eq!(normalize_for_match("Fire // Ice"), "FIRE ICE");
    assert_eq!(
        name_aliases("Commit // Memory"),
        vec![
            "Commit // Memory".to_string(),
            "Commit".to_string(),
            "Memory".to_string()
        ]
    );
    assert_eq!(name_aliases("Pacifism"), vec!["Pacifism".to_string()]);
    let idx = build_name_index(&[
        "Pacifism".to_string(),
        "Commit // Memory".to_string(),
        "Memory Lapse".to_string(),
        "Memory".to_string(),
    ]);
    assert_eq!(idx.get("PACIFISM").map(|s| s.as_str()), Some("Pacifism"));
    // Alias "MEMORY" collides with a canonical card name, so canonical wins.
    assert_eq!(idx.get("MEMORY").map(|s| s.as_str()), Some("Memory"));
    assert_eq!(idx.get("COMMIT").map(|s| s.as_str()), Some("Commit // Memory"));
    let idx2 = build_name_index(&["Commit // Memory".to_string()]);
    assert_eq!(idx2.get("MEMORY").map(|s| s.as_str()), Some("Commit // Memory"));
}

#[test]
fn dice_similarity_and_match_policy() {
    assert_eq!(dice_similarity("PACIFISM", "PACIFISM"), 1.0);
    assert_eq!(dice_similarity("", "X"), 0.0);
    let sim = dice_similarity("PLATINVM ANGEL", "PLATINUM ANGEL");
    assert!(sim > 0.8 && sim < 1.0, "sim={sim}");
    let policy = MatchPolicy::default();
    assert_eq!(policy.high_confidence, 0.95);
    assert_eq!(policy.min_confidence, 0.70);
    assert_eq!(policy.max_matches, 5);
}

#[test]
fn fuzzy_name_matching_behavior() {
    let names = vec![
        "Pacifism".to_string(),
        "Platinum Angel".to_string(),
        "Llanowar Elves".to_string(),
        "Angel of Sanctions".to_string(),
        "Shivan Dragon".to_string(),
    ];
    let index = build_name_index(&names);
    let policy = MatchPolicy::default();
    let exact = match_names(&["PACIFISM".to_string()], &index, &policy);
    assert_eq!(exact.len(), 1);
    assert_eq!(exact[0].name, "Pacifism");
    assert_eq!(exact[0].percentage, 1.0);
    assert_eq!(exact[0].score, 1.0);

    let typo = match_names(&["PLATINVM ANGEL".to_string()], &index, &policy);
    assert!(!typo.is_empty());
    assert_eq!(typo[0].name, "Platinum Angel");
    assert!(typo[0].percentage > 0.8 && typo[0].percentage < 1.0);

    let none = match_names(&["ZZZZZZZZ ZZZZ".to_string()], &index, &policy);
    assert!(none.is_empty());
    let empty = match_names(&["".to_string()], &index, &policy);
    assert!(empty.is_empty());
    let limited = match_names(&["ANGEL".to_string()], &index, &policy);
    assert!(limited.len() <= policy.max_matches);
    assert!(limited.iter().all(|m| m.percentage >= policy.min_confidence));

    let multi = vec![
        "Lightning Bolt".to_string(),
        "Lightning Helix".to_string(),
        "Lightning Strike".to_string(),
    ];
    let idx = build_name_index(&multi);
    let ranked = match_names(&["LIGHTNING BOLT".to_string()], &idx, &policy);
    assert_eq!(ranked[0].name, "Lightning Bolt");
}

// ---------------------------------------------------------------------------
// Card analysis
// ---------------------------------------------------------------------------

#[test]
fn mana_cost_parsing() {
    let p = parse_mana_cost("{1}{W}");
    assert_eq!(p["generic"], 1);
    assert_eq!(p["colored_pips"]["W"], 1);
    assert_eq!(p["mana_value"], 2.0);
    assert_eq!(p["colors"], json!(["W"]));

    let s = parse_mana_cost("{4}{R}{R}");
    assert_eq!(s["generic"], 4);
    assert_eq!(s["colored_pips"]["R"], 2);
    assert_eq!(s["mana_value"], 6.0);

    let f = parse_mana_cost("{X}{R}");
    assert_eq!(f["x_symbols"], 1);
    assert_eq!(f["mana_value"], 1.0);
    assert_eq!(f["colors"], json!(["R"]));

    let a = parse_mana_cost("{3}{W}{W}");
    assert_eq!(a["mana_value"], 5.0);

    let h = parse_mana_cost("{2}{W/U}");
    assert_eq!(h["mana_value"], 3.0);
    assert_eq!(h["colors"], json!(["W", "U"]));
    assert_eq!(h["hybrid"], json!(["W/U"]));

    let empty = parse_mana_cost("");
    assert_eq!(empty["mana_value"], 0.0);
    assert_eq!(empty["colors"], json!([]));
}

#[test]
fn card_analysis_text_mana_color_curve_synergy() {
    let cards = catalog();
    let pac = cards.iter().find(|c| c.name == "Pacifism" && c.set_code == "M20").unwrap();
    let analysis = analyze_card(pac);
    assert_eq!(analysis["mana_value"], 2.0);
    assert_eq!(analysis["curve"]["bucket"], "2");
    assert_eq!(analysis["color_analysis"]["classification"], "monocolor");
    assert_eq!(analysis["text_analysis"]["word_count"], 8);
    assert_eq!(analysis["text_analysis"]["line_count"], 2);
    let kw = analysis["text_analysis"]["keywords"].as_array().unwrap();
    assert!(kw.iter().any(|v| v == "Enchant"));
    let themes = analysis["text_analysis"]["themes"].as_array().unwrap();
    assert!(themes.iter().any(|v| v == "enchantment"));

    let angel = cards.iter().find(|c| c.name == "Platinum Angel").unwrap();
    let aa = analyze_card(angel);
    assert_eq!(aa["mana_value"], 7.0);
    assert_eq!(aa["curve"]["bucket"], "7+");
    assert_eq!(aa["color_analysis"]["classification"], "colorless");
    assert!(aa["text_analysis"]["keywords"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "Flying"));
    assert!(aa["text_analysis"]["themes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "evasion"));

    let a = cards.iter().find(|c| c.name == "Angel of Sanctions").unwrap();
    let an = analyze_card(a);
    assert_eq!(an["mana_cost"], "{3}{W}{W}");
    assert_eq!(an["text_analysis"]["word_count"], 26);
    assert!(an["text_analysis"]["themes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "exile"));
    assert!(an["text_analysis"]["keywords"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "Embalm"));

    let fire = cards.iter().find(|c| c.name == "Fireball").unwrap();
    let fa = analyze_card(fire);
    assert_eq!(fa["mana_analysis"]["x_symbols"], 1);
    assert_eq!(fa["mana_value"], 1.0);
    assert_eq!(fa["color_analysis"]["classification"], "monocolor");
    assert_eq!(fa["type_line"], "Sorcery");
}

#[test]
fn batch_summary_curve_and_synergy() {
    let cards = catalog();
    let summary = batch_summary(&cards);
    assert_eq!(summary["card_count"], 10);
    let buckets = summary["mana_curve"]["buckets"].as_object().unwrap();
    assert_eq!(buckets["0"], 1); // Forest
    assert_eq!(buckets["1"], 3); // Llanowar, Unsummon, Fireball
    assert_eq!(buckets["2"], 2); // two Pacifism printings
    assert_eq!(buckets["5"], 1); // Angel of Sanctions
    assert_eq!(buckets["6"], 1); // Shivan Dragon
    assert_eq!(buckets["7+"], 2); // Platinum Angel, Thought Reflection
    assert_eq!(summary["mana_curve"]["average_mana_value"], 3.2);
    assert_eq!(summary["color_counts"]["W"], 3);
    assert_eq!(summary["color_counts"]["U"], 2);
    assert_eq!(summary["color_counts"]["G"], 2);
    assert!(summary["type_counts"]["enchantment"].as_u64().unwrap() >= 3);
    let pairs = summary["synergy_pairs"].as_array().unwrap();
    assert!(!pairs.is_empty());
    let top_pair = &pairs[0];
    let score = top_pair["score"].as_f64().unwrap();
    assert!(score > 0.0);
    assert!(top_pair["shared_colors"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "W"));
}

// ---------------------------------------------------------------------------
// End-to-end pipeline over committed fixtures
// ---------------------------------------------------------------------------

#[test]
fn pipeline_matches_every_manifest_fixture() {
    let cards = catalog();
    let names = unique_names(&cards);
    let f = font();
    for case in embedded_manifest().unwrap() {
        let bytes = embedded_fixture_bytes(&case.image).unwrap();
        let result = run_pipeline(bytes, &names, &cards, &f).unwrap();
        assert_eq!(result.extracted.title_text, case.expected_title_text, "{}", case.id);
        assert_eq!(result.extracted.type_line, case.expected_type_line, "{}", case.id);
        assert_eq!(result.extracted.set_code, case.expected_set_code, "{}", case.id);
        assert_eq!(
            normalize_collector_number(&result.extracted.collector_number),
            normalize_collector_number(&case.expected_collector_number),
            "{}",
            case.id
        );
        assert_eq!(result.extracted.rarity, case.expected_rarity, "{}", case.id);
        assert_eq!(result.matched_name.as_deref(), Some(case.expected_name.as_str()), "{}", case.id);
        assert!(result.verified_printing, "{}", case.id);
        assert_eq!(result.decision, "matched", "{}", case.id);
        assert_eq!(result.printing.as_ref().unwrap().set_code, case.expected_set_code);
        assert!(result.card.is_some());
        assert!(result.matches[0].percentage >= 0.95);
    }
}

#[test]
fn pipeline_verifies_exact_printing_and_report_shape() {
    let cards = catalog();
    let names = unique_names(&cards);
    let f = font();
    let result = run_pipeline(fixture("pacifism_m20.bmp"), &names, &cards, &f).unwrap();
    assert_eq!(result.matched_name.as_deref(), Some("Pacifism"));
    assert_eq!(result.printings.len(), 2);
    assert_eq!(result.printings.iter().filter(|p| p.verified).count(), 1);
    let verified = result.printings.iter().find(|p| p.verified).unwrap();
    assert_eq!(verified.set_code, "M20");
    assert_eq!(verified.collector_number, "32");
    assert_eq!(verified.set_name, "Core Set 2020");

    let report = scan_report("fixtures/pacifism_m20.bmp", "abc123", &result, 12, true);
    assert_eq!(report["schema"], REPORT_SCHEMA);
    assert_eq!(report["decision"], "matched");
    assert_eq!(report["file"], "fixtures/pacifism_m20.bmp");
    assert_eq!(report["sha256"], "abc123");
    assert_eq!(report["image"]["format"], "BMP");
    assert_eq!(report["fingerprint"]["algorithm"], "p42-dhash-8x8-v1");
    assert_eq!(report["extracted"]["title_text"], "PACIFISM");
    assert_eq!(report["card"]["name"], "Pacifism");
    assert_eq!(report["card"]["mana_analysis"]["mana_value"], 2.0);
    assert_eq!(report["card"]["text_analysis"]["line_count"], 2);
    assert_eq!(report["card"]["synergy"]["themes"].as_array().unwrap().len(), 1);
    assert!(report["debug"]["match_scores"].as_array().unwrap().len() >= 1);
    assert_eq!(report["ocr"]["engine"], "clean-room-bitmap-glyph-5x7");
    let pretty = format_pretty_scan(&report);
    assert!(pretty.starts_with("Scan results\n\n1. Pacifism"));
    assert!(pretty.contains("Sets: Core Set 2020, Magic 2010"));
    assert!(pretty.contains("M20 #32 (verified)"));
    assert!(pretty.contains("Mana: {1}{W} (MV 2)"));
}

#[test]
fn pipeline_rejects_decodable_limits_and_unknowns() {
    let cards = catalog();
    let names = unique_names(&cards);
    let f = font();
    // Valid PNG passes validation then reports named unsupported decode.
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&640u32.to_be_bytes());
    png.extend_from_slice(&480u32.to_be_bytes());
    png.extend_from_slice(&[8, 2, 0, 0, 0]);
    let err = run_pipeline(&png, &names, &cards, &f).unwrap_err().to_string();
    assert!(err.contains("unsupported_decode"));

    // Unsupported bytes produce bad_image.
    let err = run_pipeline(b"II*\0not an image", &names, &cards, &f)
        .unwrap_err()
        .to_string();
    assert!(err.contains("bad_image"));

    // Empty name index -> no match -> unknown.
    let result = run_pipeline(fixture("unsummon.bmp"), &[], &cards, &f).unwrap();
    assert!(result.matches.is_empty());
    assert_eq!(result.decision, "unknown");
    assert!(result.matched_name.is_none());
}

#[test]
fn base64_decoder_roundtrip_and_errors() {
    assert_eq!(decode_base64("Qk0=").unwrap(), b"BM");
    assert_eq!(decode_base64("UGFjaWZpc20=").unwrap(), b"Pacifism");
    assert_eq!(decode_base64("").unwrap(), Vec::<u8>::new());
    assert_eq!(decode_base64("QUJD\nREVG").unwrap(), b"ABCDEF");
    assert!(decode_base64("abc").is_err());
    assert!(decode_base64("!!!!").is_err());
    assert!(decode_base64("A===").is_err());
}

#[test]
fn embedded_ui_surfaces_are_accessible_and_safe() {
    let html = include_str!("../assets/index.html");
    let js = include_str!("../assets/app.js");
    let css = include_str!("../assets/style.css");
    // Landmarks, skip link and labelled controls.
    assert!(html.contains("<main id=\"main\">"));
    assert!(html.contains("class=\"skip-link\""));
    assert!(html.contains("aria-live") && html.contains("role=\"status\""));
    assert!(html.contains("accept=\".bmp,.png,.jpg,.jpeg,.gif\""));
    assert!(!html.contains("image/*"));
    // Structured result surfaces and collection/scan opt-in controls.
    assert!(html.contains("id=\"scan-summary\"") && html.contains("id=\"analyze-summary\""));
    assert!(html.contains("id=\"scan-raw-wrap\"") && html.contains("id=\"analyze-raw-wrap\""));
    assert!(html.contains("id=\"scan-query\"") && html.contains("id=\"scan-collection\""));
    assert!(html.contains("id=\"log-stats\"") && html.contains("id=\"prov-summary\""));
    // Rendering uses DOM APIs (no HTML string interpolation of user data).
    assert!(!js.contains("innerHTML"));
    assert!(js.contains("textContent"));
    assert!(js.contains("query: $(\"scan-query\").checked"));
    assert!(js.contains("enable_collection: $(\"scan-collection\").checked"));
    assert!(js.contains("btn-danger") && js.contains("Remove ${entry.card_name}"));
    assert!(js.contains("/api/log/stats") && js.contains("/api/provenance"));
    // Self-contained assets and dark-mode contrast tokens.
    for asset in [html, js, css] {
        assert!(!asset.contains("http://") && !asset.contains("https://"));
    }
    assert!(css.contains("prefers-color-scheme: dark") && css.contains("--accent-strong"));
    assert!(css.contains("720px") && css.contains("prefers-reduced-motion") && css.contains("focus-visible"));
}
