use super::*;

fn exts() -> BTreeSet<String> {
    known_extensions().unwrap()
}

#[test]
fn sets_fixture_and_extension_validation() {
    let sets = embedded_sets().unwrap();
    assert!(sets.len() >= 150, "expected broad authored set fixture, got {}", sets.len());
    let known = exts();
    for code in ["M20", "DOM", "GRN", "ZNR", "M19", "ISD", "LEA", "2ED", "C13", "A25"] {
        assert!(known.contains(code), "missing set code {code}");
        assert!(is_valid_ext(code, &known));
    }
    assert!(is_valid_ext("m20", &known));
    assert!(!is_valid_ext("XYZ", &known));
    assert!(!is_valid_ext("M2", &known));
    let m20 = sets.iter().find(|s| s.code == "M20").unwrap();
    assert_eq!(m20.name, "Core Set 2020");
    assert_eq!(m20.release_date, "2019-07-12");
    assert_eq!(m20.card_count, 344);
}

#[test]
fn parse_ocr_matches_upstream_shape_and_normalization() {
    let known = exts();
    let card = parse_ocr("M20 EN 032/269 C", &known);
    assert_eq!(
        card,
        CardData {
            number: "032".into(),
            extention: "M20".into(),
            lang: "EN".into(),
            card_type: "C".into()
        }
    );
    let value = serde_json::to_value(&card).unwrap();
    assert_eq!(
        value,
        json!({"number":"032","extention":"M20","lang":"EN","type":"C"})
    );
    assert_eq!(parse_ocr("grn fr 045/259 u", &known).extention, "GRN");
    assert_eq!(parse_ocr("GRN FR 045/259 U", &known).lang, "FR");
    assert_eq!(parse_ocr("GRN FR 045/259 U", &known).number, "045");
    assert_eq!(parse_ocr("GRN FR 045/259 U", &known).card_type, "U");
    // Reordered tokens and OCR punctuation are tolerated.
    let reordered = parse_ocr("C 032/269 M20 EN", &known);
    assert_eq!(reordered.number, "032");
    assert_eq!(reordered.extention, "M20");
    assert_eq!(reordered.lang, "EN");
    assert_eq!(reordered.card_type, "C");
    // Unknown set/type is not invented.
    let unknown = parse_ocr("XYZ EN 001/100 C", &known);
    assert_eq!(unknown.extention, "");
    assert_eq!(unknown.number, "001");
    assert_eq!(unknown.card_type, "C");
    let bad_type = parse_ocr("M20 EN 001/100 X", &known);
    assert_eq!(bad_type.card_type, "");
    assert_eq!(card_type_name("M"), Some("mythic rare"));
    assert_eq!(card_type_name("L"), Some("land"));
    assert_eq!(card_type_name("Z"), None);
    // Leading-zero collector number preserved, single-digit side rejected like upstream.
    assert_eq!(parse_ocr("M20 EN 0032/269 C", &known).number, "0032");
    assert_eq!(parse_ocr("M20 EN 3/269 C", &known).number, "");
}

#[test]
fn filter_rules_validate_and_map_bins() {
    let known = exts();
    let mut rules = BTreeMap::new();
    let rule = validate_filter_rule(
        3,
        &FilterRule {
            card_type: Some("c".into()),
            ext: Some("m20".into()),
        },
        &known,
    )
    .unwrap();
    assert_eq!(rule.card_type.as_deref(), Some("C"));
    assert_eq!(rule.ext.as_deref(), Some("M20"));
    rules.insert(3, rule);
    rules.insert(
        5,
        validate_filter_rule(
            5,
            &FilterRule {
                card_type: None,
                ext: Some("DOM".into()),
            },
            &known,
        )
        .unwrap(),
    );
    rules.insert(
        7,
        validate_filter_rule(
            7,
            &FilterRule {
                card_type: Some("M".into()),
                ext: None,
            },
            &known,
        )
        .unwrap(),
    );

    assert!(validate_filter_rule(
        2,
        &FilterRule { card_type: Some("C".into()), ext: None },
        &known
    )
    .is_err());
    assert!(validate_filter_rule(
        16,
        &FilterRule { card_type: Some("C".into()), ext: None },
        &known
    )
    .is_err());
    assert!(validate_filter_rule(3, &FilterRule { card_type: None, ext: None }, &known).is_err());
    assert!(validate_filter_rule(
        3,
        &FilterRule { card_type: Some("X".into()), ext: None },
        &known
    )
    .is_err());
    assert!(validate_filter_rule(
        3,
        &FilterRule { card_type: None, ext: Some("XYZ".into()) },
        &known
    )
    .is_err());

    let m20c = CardData {
        number: "032".into(),
        extention: "M20".into(),
        lang: "EN".into(),
        card_type: "C".into(),
    };
    assert_eq!(map_filter(&m20c, &rules).0, "3");
    assert_eq!(map_filter(&m20c, &rules).1, "type=C ext=M20");

    let dom_any = CardData {
        number: "027".into(),
        extention: "DOM".into(),
        lang: "EN".into(),
        card_type: "R".into(),
    };
    assert_eq!(map_filter(&dom_any, &rules).0, "5");

    // Type-only filter wins only when the more specific lower-index rule fails.
    let m20m = CardData {
        number: "003".into(),
        extention: "M20".into(),
        lang: "EN".into(),
        card_type: "M".into(),
    };
    assert_eq!(map_filter(&m20m, &rules).0, "7");

    // Reserved bins.
    let land = CardData {
        number: "270".into(),
        extention: "ZNR".into(),
        lang: "EN".into(),
        card_type: "L".into(),
    };
    assert_eq!(map_filter(&land, &rules), ("0".into(), "Lands only".into()));
    let token = CardData {
        number: "012".into(),
        extention: "M19".into(),
        lang: "EN".into(),
        card_type: "T".into(),
    };
    assert_eq!(map_filter(&token, &rules), ("1".into(), "Tokens only".into()));
    let unreadable = CardData::default();
    assert_eq!(map_filter(&unreadable, &rules).0, "2");
    let no_ext = CardData {
        number: "001".into(),
        extention: "".into(),
        lang: "EN".into(),
        card_type: "C".into(),
    };
    assert_eq!(map_filter(&no_ext, &rules).0, "2");
    let missing_type = CardData {
        number: "001".into(),
        extention: "M20".into(),
        lang: "EN".into(),
        card_type: "".into(),
    };
    assert_eq!(map_filter(&missing_type, &rules).0, "end_of_line");
    let unmatched = CardData {
        number: "001".into(),
        extention: "M19".into(),
        lang: "EN".into(),
        card_type: "C".into(),
    };
    assert_eq!(map_filter(&unmatched, &rules).0, "end_of_line");
}

#[test]
fn config_document_angle_and_filter_roundtrip() {
    let known = exts();
    let mut rules = BTreeMap::new();
    rules.insert(
        3,
        FilterRule {
            card_type: Some("C".into()),
            ext: Some("M20".into()),
        },
    );
    let doc = config_document(DEFAULT_ANGLE, &rules);
    assert_eq!(doc["angle"], -10.0);
    assert_eq!(doc["filters"]["3"]["type"], "C");
    assert_eq!(doc["filters"]["3"]["ext"], "M20");
    let parsed = filters_from_config(&doc["filters"], &known).unwrap();
    assert_eq!(parsed, rules);
    let nulls = json!({"3": null, "4": {"type": "U"}});
    let parsed_nulls = filters_from_config(&nulls, &known).unwrap();
    assert!(!parsed_nulls.contains_key(&3));
    assert_eq!(parsed_nulls[&4].card_type.as_deref(), Some("U"));
    assert_eq!(validate_angle(&json!(-12.5)).unwrap(), -12.5);
    assert_eq!(validate_angle(&json!("3.5")).unwrap(), 3.5);
    assert!(validate_angle(&json!(181.0)).is_err());
    assert!(validate_angle(&json!("nope")).is_err());
}

#[test]
fn workflow_is_nominal_two_seconds_per_card() {
    let plan = workflow_plan();
    let sum: f64 = WORKFLOW_STAGE_SECONDS.iter().sum();
    assert!((sum - NOMINAL_SECONDS_PER_CARD).abs() < 1e-9, "sum={sum}");
    assert_eq!(plan["states"], json!(["ROLL", "IMAGE_PROCESSING", "FILTER", "DROP"]));
    assert_eq!(plan["stage_seconds"][1], 0.9);
    assert_eq!(plan["camera_settle_seconds"], 0.9);
    assert_eq!(plan["seconds_per_card"], 2.0);
    for state in WORKFLOW_STATES {
        assert!(!state.is_empty());
    }
}

#[test]
fn image_validation_and_bmp_decode() {
    for (name, bytes) in fixture_image_entries() {
        let info = validate_image_bytes(bytes).unwrap();
        assert_eq!(info.format, "bmp");
        assert_eq!((info.width, info.height), (360, 120), "{name}");
        assert_eq!(info.bits_per_pixel, 1);
        let gray = decode_bmp(bytes).unwrap();
        assert_eq!(gray.width, 360);
        assert_eq!(gray.height, 120);
        assert!(gray.pixels.iter().any(|p| *p == 0));
        assert!(gray.pixels.iter().any(|p| *p == 255));
    }

    assert!(validate_image_bytes(b"not an image").is_err());
    assert!(validate_image_bytes(b"GIF89a").is_err());
    let big = vec![0u8; MAX_IMAGE_BYTES + 1];
    assert!(validate_image_bytes(&big).is_err());

    let mut too_wide = fixture_image_entries()[0].1.to_vec();
    too_wide[18..22].copy_from_slice(&12_001i32.to_le_bytes());
    let err = validate_image_bytes(&too_wide).unwrap_err().to_string();
    assert!(err.contains("axis"), "{err}");

    let mut too_many = fixture_image_entries()[0].1.to_vec();
    too_many[18..22].copy_from_slice(&7000i32.to_le_bytes());
    too_many[22..26].copy_from_slice(&6000i32.to_le_bytes());
    let err = validate_image_bytes(&too_many).unwrap_err().to_string();
    assert!(err.contains("pixels"), "{err}");

    let mut bad_bpp = fixture_image_entries()[0].1.to_vec();
    bad_bpp[28..30].copy_from_slice(&8u16.to_le_bytes());
    assert!(validate_image_bytes(&bad_bpp).is_err());

    let mut truncated = fixture_image_entries()[0].1.to_vec();
    truncated.truncate(100);
    assert!(validate_image_bytes(&truncated).is_err());

    // Synthetic 2x2 24-bit BMP: top-left and bottom-right dark.
    let mut bmp = vec![0u8; 54 + 16];
    bmp[0..2].copy_from_slice(b"BM");
    let off = 54u32;
    bmp[10..14].copy_from_slice(&off.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&2i32.to_le_bytes());
    bmp[22..26].copy_from_slice(&2i32.to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
    bmp[34..38].copy_from_slice(&16u32.to_le_bytes());
    // bottom row (stored first): x=0 white, x=1 black (24-bit 2px row padded to 8 bytes)
    bmp[54..62].copy_from_slice(&[255, 255, 255, 0, 0, 0, 0, 0]);
    // top row: x=0 black, x=1 white
    bmp[62..70].copy_from_slice(&[0, 0, 0, 255, 255, 255, 0, 0]);
    let gray = decode_bmp(&bmp).unwrap();
    assert_eq!(gray.width, 2);
    assert!(gray.ink(0, 0, 128));
    assert!(!gray.ink(1, 0, 128));
    assert!(!gray.ink(0, 1, 128));
    assert!(gray.ink(1, 1, 128));
}

#[test]
fn font_glyphs_are_unique_after_normalization() {
    let font = embedded_font().unwrap();
    assert!(font.patterns.len() >= 40);
    for i in 0..font.patterns.len() {
        for j in i + 1..font.patterns.len() {
            assert_ne!(
                font.patterns[i].bits, font.patterns[j].bits,
                "glyphs {:?} and {:?} collide",
                font.patterns[i].ch, font.patterns[j].ch
            );
        }
    }
}

#[test]
fn regression_fixtures_ocr_parse_and_map() {
    let font = embedded_font().unwrap();
    let known = exts();
    let rules = BTreeMap::new();
    let report = run_regression(&font, &known, &rules, 150).unwrap();
    assert_eq!(report["total"], 6);
    assert_eq!(report["failed"], 0, "regression report: {report:#}");
    assert_eq!(report["passed"], 6);

    for case in embedded_manifest().unwrap() {
        let bytes = embedded_fixture_bytes(&case.image).unwrap();
        let ocr = ocr_bmp(bytes, &font, 150).unwrap();
        assert_eq!(ocr.text, case.text, "OCR mismatch for {}", case.id);
        assert!(ocr.confidence > 0.95, "low OCR confidence {} for {}", ocr.confidence, case.id);
        assert_eq!(ocr.bands.len(), 1);
        let card = parse_ocr(&ocr.text, &known);
        assert_eq!(card.number, case.expected.number);
        assert_eq!(card.extention, case.expected.extention);
        assert_eq!(card.lang, case.expected.lang);
        assert_eq!(card.card_type, case.expected.card_type);
        let (bin, _) = map_filter(&card, &rules);
        assert_eq!(bin, case.expected.filter_bin);
    }

    // A configured custom filter routes the M20 common fixture to bin 3.
    let mut custom = BTreeMap::new();
    custom.insert(
        3,
        FilterRule {
            card_type: Some("C".into()),
            ext: Some("M20".into()),
        },
    );
    let report = run_regression(&font, &known, &custom, 150).unwrap();
    assert_eq!(report["failed"], 1, "M20 fixture should now expect bin 3 not end_of_line");
    let m20_case = report["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "m20_common")
        .unwrap()
        .clone();
    assert_eq!(m20_case["filter_bin"], "3");
}

#[test]
fn manifest_validation_rejects_bad_shape() {
    assert!(parse_manifest("{}").is_err());
    assert!(parse_manifest(r#"{"fixtures":[]}"#).is_err());
    let bad = r#"{"fixtures":[{"id":"x","image":"images/missing.bmp","text":"M20 EN 032/269 C","expected":{"number":"032","extention":"M20","lang":"EN","type":"C","filter_bin":"2"}}]}"#;
    assert!(parse_manifest(bad).is_err());
}

#[test]
fn results_json_preserves_upstream_array_shape() {
    let cards = vec![
        CardData {
            number: "032".into(),
            extention: "M20".into(),
            lang: "EN".into(),
            card_type: "C".into(),
        },
        CardData {
            number: "270".into(),
            extention: "ZNR".into(),
            lang: "EN".into(),
            card_type: "L".into(),
        },
    ];
    let text = results_json(&cards).unwrap();
    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert!(parsed.is_array());
    assert_eq!(parsed.as_array().unwrap().len(), 2);
    assert_eq!(
        parsed[0],
        json!({"number":"032","extention":"M20","lang":"EN","type":"C"})
    );
    // Struct field order matches upstream dict insertion order.
    let num_pos = text.find("\"number\"").unwrap();
    let ext_pos = text.find("\"extention\"").unwrap();
    let lang_pos = text.find("\"lang\"").unwrap();
    let type_pos = text.find("\"type\"").unwrap();
    assert!(num_pos < ext_pos && ext_pos < lang_pos && lang_pos < type_pos);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log").join("log_card_1700000000.json");
    write_results_file(&path, &cards).unwrap();
    let on_disk = fs::read_to_string(&path).unwrap();
    assert_eq!(on_disk, text);
}

#[test]
fn fixture_corpus_and_hashes_are_stable() {
    let hashes = fixture_hashes();
    assert_eq!(hashes.len(), 12);
    for (name, hash, size) in &hashes {
        assert_eq!(hash.len(), 64, "{name}");
        assert!(*size > 0, "{name}");
    }
    let get = |name: &str| {
        hashes
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, h, _)| h.clone())
            .unwrap()
    };
    assert_eq!(
        get("fixtures/sets.json"),
        "c1efafe7f9b32712efde00636de7f6dc74ca9e6a3016681dcd5f336584c25b09"
    );
    assert_eq!(
        get("fixtures/font_5x7.json"),
        "0430aba3275098b949318fffc7afaba646274548450248155cce6e8733a192fd"
    );
    assert_eq!(
        get("fixtures/regression/manifest.json"),
        "480d5a4004bb7d49062085b67d33f2687fb2089b0c703da58aeb45b97e2739ce"
    );
    assert_eq!(
        get("fixtures/images/m20_common.bmp"),
        "a7b40f4dd6cc3ab0ae6b7ef04d590fd5ee50e88884e2344c04971b07208598bf"
    );
}

#[test]
fn ui_assets_embed_accessible_surfaces() {
    let html = std::str::from_utf8(ASSET_INDEX).unwrap();
    let js = std::str::from_utf8(ASSET_JS).unwrap();
    let css = std::str::from_utf8(ASSET_CSS).unwrap();

    for needle in [
        "viewport", "MTG Scanner", "aria-live", "role=\"status\"", "skip-link",
        "scanForm", "filterForm", "batchForm", "scanResult", "filterResult",
        "batchesList", "scansTable", "angleForm", "angleInput", "regressionButton",
        "setsForm", "setsQuery", "exportButton", "importFile", "provenance",
        "workflowInfo", "<caption>", "scope=\"col\"", "transferResult",
    ] {
        assert!(html.contains(needle), "index.html missing {needle:?}");
    }
    for needle in [
        "/api/scan", "image_base64", "FileReader", "/api/queue/batch",
        "/api/filters/set", "/api/config/set", "/api/sets", "/api/regression",
        "/api/export", "/api/import", "/api/batches", "body.detail",
        "Add a BMP file", "rawDetails", "Raw JSON response",
    ] {
        assert!(js.contains(needle), "app.js missing {needle:?}");
    }
    for needle in [
        "prefers-reduced-motion", "focus-visible", "overflow-x: auto",
        "(max-width: 720px)", "--accent-strong", "--accent-fg", "#2f5fb8",
        "badge.routed", "badge.unreadable",
    ] {
        assert!(css.contains(needle), "style.css missing {needle:?}");
    }
    for (name, asset) in [("index.html", html), ("app.js", js), ("style.css", css)] {
        assert!(!asset.contains("http://") && !asset.contains("https://"), "{name} has external URL");
    }
}

#[test]
fn base64_decode_handles_plain_data_uri_and_errors() {
    assert_eq!(decode_base64("aGVsbG8=").unwrap(), b"hello");
    assert_eq!(
        decode_base64("data:image/bmp;base64,Qk0K").unwrap(),
        b"BM\n"
    );
    assert_eq!(decode_base64("Qk0=").unwrap(), b"BM");
    assert!(decode_base64("abc").is_err());
    assert!(decode_base64("!!!!").is_err());
}
