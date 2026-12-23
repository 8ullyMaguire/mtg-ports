use super::*;
use std::os::unix::fs::PermissionsExt;

fn temp_app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path()).unwrap();
    (dir, app)
}

fn fixture_count() -> usize {
    embedded_set_catalog().unwrap().sets.len()
}

fn req_set(code: &str, options: LayoutOptions) -> GenerateRequest {
    GenerateRequest {
        set: Some(code.into()),
        sets: None,
        all: false,
        options,
    }
}

fn req_sets(codes: &str, options: LayoutOptions) -> GenerateRequest {
    GenerateRequest {
        set: None,
        sets: Some(codes.into()),
        all: false,
        options,
    }
}

fn card_options() -> LayoutOptions {
    LayoutOptions {
        layout: "card".into(),
        variant: "uncommon".into(),
        ..LayoutOptions::default()
    }
}

fn png_chunks(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let mut pos = 8;
    let mut chunks = Vec::new();
    while pos < bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = String::from_utf8(bytes[pos + 4..pos + 8].to_vec()).unwrap();
        let data = bytes[pos + 8..pos + 8 + len].to_vec();
        chunks.push((kind, data));
        pos += 12 + len;
    }
    chunks
}

#[test]
fn p35_seed_sets_catalog_and_provenance() {
    let (dir, app) = temp_app();
    let catalog = embedded_set_catalog().unwrap();
    assert_eq!(catalog.sets.len(), fixture_count());
    assert!(catalog.sets.len() >= 50, "fixture catalog too small");
    assert!(catalog.symbol_note.contains("Keyrune"));
    assert!(catalog.symbol_note.contains("not copied"));

    let sets: i64 = app
        .conn
        .query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sets as usize, fixture_count());
    let status = app.status_summary().unwrap();
    assert_eq!(status["port"], PORT_ID);
    assert_eq!(status["sets_count"], fixture_count() as i64);
    assert_eq!(status["symbol_source"]["available"], false);
    assert!(status["symbol_source"]["asset"].is_null());
    assert_eq!(status["source_policy"]["scraping"], false);
    assert_eq!(status["source_policy"]["network"], false);
    assert_eq!(status["source_policy"]["third_party_mirror"], false);
    assert_eq!(status["source_policy"]["external_font_cdn"], false);
    assert_eq!(status["source_policy"]["adobe_runtime"], false);
    assert_eq!(status["source_policy"]["runtime"], "rust-single-binary");
    assert!(status["source_policy"]["blocked_inputs"]
        .as_str()
        .unwrap()
        .contains("Keyrune"));
    assert_eq!(status["fixtures"].as_array().unwrap().len(), 6);

    let prov_path = dir.path().join("provenance.jsonl");
    let prov = fs::read_to_string(&prov_path).unwrap();
    for (name, sha, _) in fixture_hashes() {
        assert!(prov.contains(&sha), "missing provenance for {name}");
        assert!(prov.contains(&format!("embedded:{name}")));
    }
    assert_eq!(
        fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(dir.path().join("port.sqlite3"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(&prov_path).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let lines_before = prov.lines().count();
    drop(app);
    let app2 = App::open(dir.path()).unwrap();
    assert_eq!(app2.status_summary().unwrap()["sets_count"], fixture_count() as i64);
    let prov2 = fs::read_to_string(&prov_path).unwrap();
    assert_eq!(prov2.lines().count(), lines_before, "reopen must not re-seed provenance");
}

#[test]
fn p35_layout_geometry_and_divider_labels() {
    let (_dir, app) = temp_app();
    let req = req_set("uma", LayoutOptions::default());
    let layout = app.layout_for_request(&req).unwrap();
    assert_eq!(layout.layout, "divider");
    assert_eq!(layout.page_width_pt, 792.0);
    assert_eq!(layout.page_height_pt, 612.0);
    assert!((layout.margin_pt - 25.2).abs() < 1e-9);
    assert!((layout.gutter_pt - 8.64).abs() < 1e-9);
    assert_eq!((layout.cols, layout.rows, layout.per_page), (2, 5, 10));
    assert_eq!(layout.pages, 1);
    assert!((layout.label_width_pt - 366.48).abs() < 0.01, "{}", layout.label_width_pt);
    assert!((layout.label_height_pt - 105.408).abs() < 0.01, "{}", layout.label_height_pt);
    assert_eq!(layout.labels.len(), 1);
    let l = &layout.labels[0];
    assert_eq!(l.position, 0);
    assert_eq!((l.page, l.col, l.row), (1, 0, 0));
    assert!((l.x_pt - 25.2).abs() < 1e-9);
    assert!((l.y_pt - 25.2).abs() < 1e-9);
    assert_eq!(l.code_line, "UMA");
    assert_eq!(l.name_line, "Ultimate Masters");
    assert_eq!(l.detail_line, "Masters - 2018-12-07");
    assert_eq!(l.symbol_key, "uma");
    assert!(!l.symbol_available);

    let json = layout.to_json();
    assert_eq!(json["page_width_pt"], 792.0);
    assert_eq!(json["labels"][0]["code_line"], "UMA");
    assert_eq!(json["labels"][0]["name_line"], "Ultimate Masters");
    assert_eq!(json["labels"][0]["symbol_available"], false);
    assert_eq!(json["symbol_source"]["available"], false);
    assert!(json["symbol_source"]["asset"].is_null());
    assert_eq!(json["external_font_cdn"], false);
    assert_eq!(json["accent"], "#111111");
}

#[test]
fn p35_page_size_margins_and_orientation() {
    let (_dir, app) = temp_app();
    let opts = LayoutOptions {
        page_size: "a4".into(),
        orientation: "portrait".into(),
        margin_in: 0.5,
        gutter_in: 0.25,
        cols: Some(1),
        rows: Some(2),
        label_width_in: Some(4.0),
        label_height_in: Some(1.0),
        ..LayoutOptions::default()
    };
    let layout = app.layout_for_request(&req_sets("uma,grn", opts)).unwrap();
    assert_eq!(layout.page_width_pt, A4_W_PT);
    assert_eq!(layout.page_height_pt, A4_H_PT);
    assert_eq!((layout.cols, layout.rows, layout.per_page), (1, 2, 2));
    assert_eq!(layout.pages, 1);
    assert_eq!(layout.label_width_pt, 288.0);
    assert_eq!(layout.label_height_pt, 72.0);
    assert!((layout.labels[0].x_pt - 36.0).abs() < 1e-9);
    assert!((layout.labels[0].y_pt - 36.0).abs() < 1e-9);
    assert!((layout.labels[1].x_pt - 36.0).abs() < 1e-9);
    assert!((layout.labels[1].y_pt - 126.0).abs() < 1e-9);
    assert_eq!(layout.labels[0].set_code, "grn");

    let landscape_a4 = app
        .layout_for_request(&req_set(
            "uma",
            LayoutOptions {
                page_size: "a4".into(),
                ..LayoutOptions::default()
            },
        ))
        .unwrap();
    assert_eq!(landscape_a4.page_width_pt, A4_H_PT);
    assert_eq!(landscape_a4.page_height_pt, A4_W_PT);

    let legal = app
        .layout_for_request(&req_set(
            "uma",
            LayoutOptions {
                page_size: "legal".into(),
                ..LayoutOptions::default()
            },
        ))
        .unwrap();
    assert_eq!((legal.page_width_pt, legal.page_height_pt), (1008.0, 612.0));

    let bad_cases: Vec<LayoutOptions> = vec![
        LayoutOptions { layout: "banner".into(), ..LayoutOptions::default() },
        LayoutOptions { page_size: "tabloid".into(), ..LayoutOptions::default() },
        LayoutOptions { orientation: "diagonal".into(), ..LayoutOptions::default() },
        LayoutOptions { variant: "mythic".into(), ..LayoutOptions::default() },
        LayoutOptions { margin_in: -0.1, ..LayoutOptions::default() },
        LayoutOptions { margin_in: 3.5, ..LayoutOptions::default() },
        LayoutOptions { gutter_in: -1.0, ..LayoutOptions::default() },
        LayoutOptions { cols: Some(0), ..LayoutOptions::default() },
        LayoutOptions { cols: Some(9), ..LayoutOptions::default() },
        LayoutOptions { rows: Some(0), ..LayoutOptions::default() },
        LayoutOptions { rows: Some(17), ..LayoutOptions::default() },
        LayoutOptions { label_width_in: Some(0.0), ..LayoutOptions::default() },
        LayoutOptions { label_width_in: Some(10.0), ..LayoutOptions::default() },
        LayoutOptions { label_height_in: Some(2.0), ..LayoutOptions::default() },
    ];
    for opts in bad_cases {
        let err = app
            .layout_for_request(&req_set("uma", opts.clone()))
            .unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.starts_with("bad_query:"), "opts={opts:?} msg={msg}");
    }
}

#[test]
fn p35_pagination_single_and_multiple_sets() {
    let (_dir, app) = temp_app();
    let one = app
        .layout_for_request(&req_set("uma", LayoutOptions::default()))
        .unwrap();
    assert_eq!((one.pages, one.labels.len()), (1, 1));

    let catalog = embedded_set_catalog().unwrap();
    let codes11: Vec<String> = catalog.sets.iter().take(11).map(|s| s.code.clone()).collect();
    let eleven = app
        .layout_for_request(&req_sets(&codes11.join(","), LayoutOptions::default()))
        .unwrap();
    assert_eq!(eleven.labels.len(), 11);
    assert_eq!(eleven.pages, 2);
    assert_eq!(eleven.labels[10].page, 2);
    assert_eq!(eleven.labels[10].col, 0);
    assert_eq!(eleven.labels[10].row, 0);
    assert!((eleven.labels[10].x_pt - 25.2).abs() < 1e-9);
    assert!((eleven.labels[10].y_pt - 25.2).abs() < 1e-9);

    let codes7: Vec<String> = catalog.sets.iter().take(7).map(|s| s.code.clone()).collect();
    let card7 = app
        .layout_for_request(&req_sets(&codes7.join(","), card_options()))
        .unwrap();
    assert_eq!(card7.per_page, 6);
    assert_eq!(card7.pages, 2);
    assert_eq!(card7.labels[6].page, 2);
    assert_eq!(card7.labels[6].col, 0);

    let ordered = app
        .layout_for_request(&req_sets("uma,grn", LayoutOptions::default()))
        .unwrap();
    assert_eq!(ordered.labels[0].set_code, "grn");
    assert_eq!(ordered.labels[1].set_code, "uma");
    assert_eq!(ordered.labels[1].col, 1);
    assert!((ordered.labels[1].x_pt - (25.2 + 366.48 + 8.64)).abs() < 0.01);

    let deduped = app
        .layout_for_request(&req_sets("uma,uma,grn", LayoutOptions::default()))
        .unwrap();
    assert_eq!(deduped.labels.len(), 2);

    let all = app
        .layout_for_request(&GenerateRequest {
            all: true,
            ..GenerateRequest::default()
        })
        .unwrap();
    assert_eq!(all.labels.len(), fixture_count());
    assert_eq!(all.pages, ((fixture_count() + 9) / 10) as i64);
    assert_eq!(all.labels[0].set_code, "tmp");

    let err = app
        .layout_for_request(&req_set("zzz", LayoutOptions::default()))
        .unwrap_err();
    assert!(format!("{err:#}").starts_with("not_found:"));

    let err = app
        .layout_for_request(&GenerateRequest::default())
        .unwrap_err();
    assert!(format!("{err:#}").starts_with("bad_query:"));
}

#[test]
fn p35_variants_and_layout_modes() {
    let (_dir, app) = temp_app();
    for (variant, expected_hex) in [
        ("default", "#111111"),
        ("uncommon", "#707883"),
        ("rare", "#a48f4c"),
    ] {
        let opts = LayoutOptions { variant: variant.into(), ..LayoutOptions::default() };
        let (layout, bytes) = app.generate_bytes(&req_set("uma", opts), "svg").unwrap();
        assert_eq!(variant_accent_hex(variant), expected_hex);
        let svg = String::from_utf8(bytes).unwrap();
        assert!(svg.contains(&format!("fill=\"{expected_hex}\"")), "variant {variant}");
        assert!(svg.contains("stroke-dasharray=\"3 2\""), "reserved symbol slot");
        assert!(svg.contains(">UMA</text>"));
        assert!(svg.contains(">Ultimate Masters</text>"));
        assert!(svg.contains("font-family=\"Helvetica, Arial, sans-serif\""));
        assert!(svg.contains(&format!("data-variant=\"{variant}\"")));
        assert!(!svg.contains("<script"));
        assert!(!svg.contains("<image"));
        assert!(!svg.contains("https://"));
        assert!(!svg.contains("@import"));
        assert_eq!(layout.variant, variant);
    }

    let (divider, divider_bytes) = app
        .generate_bytes(&req_set("uma", LayoutOptions::default()), "svg")
        .unwrap();
    let (card, card_bytes) = app
        .generate_bytes(&req_set("uma", card_options()), "svg")
        .unwrap();
    assert_eq!(divider.layout, "divider");
    assert_eq!(card.layout, "card");
    assert_ne!(divider_bytes, card_bytes);
    let card_svg = String::from_utf8(card_bytes).unwrap();
    assert!(card_svg.contains("data-layout=\"card\""));
    assert!(card_svg.contains("fill=\"#707883\""));
    assert!(card_svg.contains("fill=\"#ffffff\""));
    assert!(card_svg.contains(">UMA</text>"));
    assert!(card_svg.contains(">Ultimate Masters</text>"));
    assert_eq!((card.cols, card.rows, card.per_page), (2, 3, 6));
}

#[test]
fn p35_sheet_layout_matches_observed_compact_grid() {
    let (_dir, app) = temp_app();
    let opts = LayoutOptions {
        layout: "sheet".into(),
        ..LayoutOptions::default()
    };
    let (layout, svg_bytes) = app
        .generate_bytes(&req_set("uma", opts.clone()), "svg")
        .unwrap();
    assert_eq!(
        (layout.cols, layout.rows, layout.per_page, layout.pages),
        (4, 15, 60, 1)
    );
    assert!((layout.label_width_pt - 178.92).abs() < 0.01, "{}", layout.label_width_pt);
    assert!((layout.label_height_pt - 29.376).abs() < 0.01, "{}", layout.label_height_pt);
    assert_eq!(layout.labels[0].detail_line, "UMA \u{2022} December 2018");
    let svg = String::from_utf8(svg_bytes).unwrap();
    assert!(svg.contains("data-layout=\"sheet\""));
    assert!(svg.contains("UMA \u{2022} December 2018"));
    // Borderless: only the page background + reserved symbol slot rects.
    assert_eq!(svg.matches("<rect ").count(), 2);
    // 16 row boundaries x 2 side ticks + 5 column boundaries x 2 = 42 cut ticks.
    assert_eq!(svg.matches("stroke-width=\"0.75\"").count(), 42);

    let (all, _) = app
        .generate_bytes(
            &GenerateRequest {
                all: true,
                options: opts.clone(),
                ..GenerateRequest::default()
            },
            "pdf",
        )
        .unwrap();
    assert_eq!(all.labels.len(), fixture_count());
    assert_eq!(all.pages, 1, "51 fixture sets fit the 60-label compact sheet");

    for (variant, hex) in [
        ("default", "#111111"),
        ("uncommon", "#707883"),
        ("rare", "#a48f4c"),
    ] {
        let opts2 = LayoutOptions {
            layout: "sheet".into(),
            variant: variant.into(),
            ..LayoutOptions::default()
        };
        let (_, bytes) = app.generate_bytes(&req_set("uma", opts2), "svg").unwrap();
        let s = String::from_utf8(bytes).unwrap();
        assert!(s.contains(&format!("stroke=\"{hex}\"")), "{variant} tick ink");
        assert!(s.contains(&format!("fill=\"{hex}\"")), "{variant} text ink");
    }

    let (_, pdf) = app
        .generate_bytes(&req_set("uma", opts.clone()), "pdf")
        .unwrap();
    let txt = String::from_utf8_lossy(&pdf);
    assert!(txt.contains("(UMA \\225 December 2018)"), "WinAnsi bullet in PDF");
    let (_, png) = app.generate_bytes(&req_set("uma", opts), "png").unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
}

fn pdf_xref_offset(pdf: &[u8]) -> usize {
    let text = String::from_utf8_lossy(pdf);
    let idx = text.rfind("startxref\n").expect("startxref");
    let rest = &text[idx + "startxref\n".len()..];
    let line = rest.lines().next().unwrap();
    line.trim().parse::<usize>().unwrap()
}

#[test]
fn p35_render_pdf_svg_png_valid() {
    let (_dir, app) = temp_app();
    let (layout, svg_bytes) = app
        .generate_bytes(&req_set("uma", LayoutOptions::default()), "svg")
        .unwrap();
    let svg = String::from_utf8(svg_bytes).unwrap();
    assert!(svg.starts_with("<?xml version=\"1.0\""));
    assert!(svg.contains("width=\"792pt\" height=\"612pt\""));
    assert!(svg.contains("id=\"page-1\""));
    assert!(svg.contains("</svg>"));

    let (_, pdf_bytes) = app
        .generate_bytes(&req_set("uma", LayoutOptions::default()), "pdf")
        .unwrap();
    assert!(pdf_bytes.starts_with(b"%PDF-1.4\n"));
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    assert!(pdf_text.ends_with("%%EOF\n"));
    assert!(pdf_text.contains("/Type /Pages /Kids [6 0 R] /Count 1"));
    assert!(pdf_text.contains("/MediaBox [0 0 792 612]"));
    assert!(pdf_text.contains("(UMA)"));
    assert!(pdf_text.contains("(Ultimate Masters)"));
    assert!(pdf_text.contains("(Masters - 2018-12-07)"));
    let xref = pdf_xref_offset(&pdf_bytes);
    assert_eq!(&pdf_bytes[xref..xref + 4], b"xref");
    assert!(pdf_text.contains("/Info 5 0 R"));

    let (_, multi_pdf) = app
        .generate_bytes(&req_sets(GOLDEN_SET_CODES, card_options()), "pdf")
        .unwrap();
    let multi_text = String::from_utf8_lossy(&multi_pdf);
    assert!(multi_text.contains("/Count 2"));
    assert!(multi_text.contains("(GRN)"));
    assert!(multi_text.contains("(Foundations)"));
    assert_eq!(&multi_pdf[pdf_xref_offset(&multi_pdf)..pdf_xref_offset(&multi_pdf) + 4], b"xref");
    assert_eq!(layout.pages, 1);

    let (_, png_bytes) = app
        .generate_bytes(&req_set("uma", LayoutOptions::default()), "png")
        .unwrap();
    let chunks = png_chunks(&png_bytes);
    assert_eq!(chunks[0].0, "IHDR");
    let ihdr = &chunks[0].1;
    assert_eq!(u32::from_be_bytes(ihdr[0..4].try_into().unwrap()), 792);
    assert_eq!(u32::from_be_bytes(ihdr[4..8].try_into().unwrap()), 612);
    assert_eq!(&ihdr[8..13], &[8, 2, 0, 0, 0]);
    assert!(chunks.iter().any(|(k, d)| k == "IDAT" && !d.is_empty()));
    assert_eq!(chunks.last().unwrap().0, "IEND");

    let err = app
        .generate_bytes(&req_set("uma", LayoutOptions::default()), "gif")
        .unwrap_err();
    assert!(format!("{err:#}").starts_with("bad_query:"));
}

#[test]
fn p35_golden_fixtures_byte_parity() {
    let (_dir, app) = temp_app();
    for (format, golden) in [
        ("svg", golden_uma_bytes("svg").unwrap()),
        ("pdf", golden_uma_bytes("pdf").unwrap()),
        ("png", golden_uma_bytes("png").unwrap()),
    ] {
        let (_, bytes) = app
            .generate_bytes(&req_set("uma", LayoutOptions::default()), format)
            .unwrap();
        assert_eq!(bytes, golden, "golden mismatch for uma_divider.{format}");
        assert_eq!(sha256_hex(&bytes), sha256_hex(golden));
    }
    let (layout, bytes) = app
        .generate_bytes(&req_sets(GOLDEN_SET_CODES, card_options()), "svg")
        .unwrap();
    assert_eq!(layout.pages, 2);
    assert_eq!(layout.labels.len(), 8);
    assert_eq!(bytes, golden_multi_svg_bytes(), "golden mismatch for multi_card.svg");
    let svg = String::from_utf8(bytes).unwrap();
    assert!(svg.contains("id=\"page-2\""));
    assert!(svg.contains(">GRN</text>"));
    assert!(svg.contains(">Foundations</text>"));
}

#[test]
fn p35_import_export_roundtrip() {
    let (dir, mut app) = temp_app();
    let initial = app.export_sets_json().unwrap();
    assert_eq!(initial.as_array().unwrap().len(), fixture_count());

    let payload = r#"[
      {"code":"uma","name":"Ultimate Masters","group":"masters","release_date":"2018-12-07"},
      {"code":"zt1","name":"Zed Test Set (Promo)","group":"promo","release_date":"2026-12-22"}
    ]"#;
    let res = app.import_payload(payload, "test:import").unwrap();
    assert_eq!(res["total"], 2);
    assert_eq!(res["imported"], 2);
    assert_eq!(res["inserted"], 1);
    assert_eq!(res["updated"], 1);
    assert_eq!(res["skipped"], 0);
    assert_eq!(res["provenance_recorded"], true);
    assert_eq!(res["sets_count"], (fixture_count() + 1) as i64);
    assert_eq!(res["sha256"], sha256_hex(payload.as_bytes()));
    let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
    assert!(prov.contains(&sha256_hex(payload.as_bytes())));
    assert!(prov.contains("import:test:import"));

    let detail = app.set_detail("ZT1").unwrap();
    assert_eq!(detail["set"]["name"], "Zed Test Set (Promo)");
    assert_eq!(detail["label"]["code_line"], "ZT1");
    assert_eq!(detail["label"]["detail_line"], "Promo - 2026-12-22");

    // PDF escaping of parentheses in imported label text.
    let (_, pdf) = app
        .generate_bytes(&req_set("zt1", LayoutOptions::default()), "pdf")
        .unwrap();
    let pdf_text = String::from_utf8_lossy(&pdf);
    assert!(pdf_text.contains("Zed Test Set \\(Promo\\)"), "pdf escape missing");

    let exported = app.export_sets_json().unwrap();
    let arr = exported.as_array().unwrap();
    assert_eq!(arr.len(), fixture_count() + 1);
    let zt1 = arr.iter().find(|s| s["code"] == "zt1").unwrap();
    assert_eq!(zt1["name"], "Zed Test Set (Promo)");
    assert_eq!(zt1["origin"], "import");

    // Re-import exported array into a fresh DB: no inserts, all updates, same facts.
    let (dir2, mut app2) = temp_app();
    let raw = serde_json::to_string(&exported).unwrap();
    let re = app2.import_payload(&raw, "test:roundtrip").unwrap();
    assert_eq!(re["inserted"], 1);
    assert_eq!(re["updated"], fixture_count() as i64);
    assert_eq!(re["skipped"], 0);
    let exported2 = app2.export_sets_json().unwrap();
    let facts = |doc: &Value| -> Vec<(String, String, String, String)> {
        doc.as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["code"].as_str().unwrap().to_string(),
                    s["name"].as_str().unwrap().to_string(),
                    s["group"].as_str().unwrap().to_string(),
                    s["release_date"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    };
    assert_eq!(facts(&exported), facts(&exported2));
    let prov2 = fs::read_to_string(dir2.path().join("provenance.jsonl")).unwrap();
    assert!(prov2.contains(&sha256_hex(raw.as_bytes())));

    for (bad, needle) in [
        ("not json", "bad_request"),
        ("{\"foo\":1}", "bad_request"),
        ("[]", "bad_request"),
        ("[{\"code\":\"x\",\"name\":\"Bad Code\"}]", "bad_request"),
        ("[{\"code\":\"ok1\"}]", "name is required"),
        ("[{\"code\":\"ok2\",\"name\":\"Bad\",\"release_date\":\"2026/01/01\"}]", "release_date"),
        ("[{\"code\":\"ok3\",\"name\":\"Bad\",\"group\":\"bad group\"}]", "group"),
    ] {
        let err = app.import_payload(bad, "test:bad").unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains(needle), "bad={bad} msg={msg}");
    }
    let mixed = "[{\"code\":\"ok4\",\"name\":\"Mixed Good\"},{\"code\":\"x\",\"name\":\"Bad\"}]";
    let mixed_res = app.import_payload(mixed, "test:mixed").unwrap();
    assert_eq!(mixed_res["imported"], 1);
    assert_eq!(mixed_res["skipped"], 1);
    assert_eq!(mixed_res["inserted"], 1);
    assert!(mixed_res["errors"][0].as_str().unwrap().contains("code"));
}

#[test]
fn p35_sheet_records_and_status() {
    let (dir, mut app) = temp_app();
    let req = req_set("uma", LayoutOptions::default());
    let (bytes, summary) = app
        .generate_and_record(&req, "svg", Some("test.svg"))
        .unwrap();
    assert_eq!(summary["id"], 1);
    assert_eq!(summary["format"], "svg");
    assert_eq!(summary["layout"], "divider");
    assert_eq!(summary["pages"], 1);
    assert_eq!(summary["labels"], 1);
    assert_eq!(summary["sets"], 1);
    assert_eq!(summary["bytes"], bytes.len() as i64);
    assert_eq!(summary["sha256"], sha256_hex(&bytes));
    assert_eq!(summary["file"], "test.svg");
    assert_eq!(summary["symbol_available"], false);
    assert_eq!(summary["provenance_recorded"], true);

    let list = app.sheets_list(None, None).unwrap();
    assert_eq!(list["total"], 1);
    assert_eq!(list["count"], 1);
    assert_eq!(list["sheets"][0]["id"], 1);
    assert_eq!(list["sheets"][0]["sha256"], sha256_hex(&bytes));
    let detail = app.sheet_detail(1).unwrap();
    assert_eq!(detail["layout"], "divider");
    assert_eq!(detail["label_rows"].as_array().unwrap().len(), 1);
    assert_eq!(detail["label_rows"][0]["set_code"], "uma");
    assert_eq!(detail["label_rows"][0]["code_line"], "UMA");
    assert_eq!(detail["label_rows"][0]["symbol_available"], false);
    assert!(detail["options"].as_str().unwrap().contains("\"layout\":\"divider\""));

    let (multi_bytes, multi_summary) = app
        .generate_and_record(&req_sets(GOLDEN_SET_CODES, card_options()), "pdf", None)
        .unwrap();
    assert_eq!(multi_summary["id"], 2);
    assert_eq!(multi_summary["pages"], 2);
    assert_eq!(multi_summary["labels"], 8);
    assert!(multi_bytes.starts_with(b"%PDF-1.4"));
    let detail2 = app.sheet_detail(2).unwrap();
    assert_eq!(detail2["pages"], 2);
    assert_eq!(detail2["label_rows"].as_array().unwrap().len(), 8);
    assert_eq!(detail2["label_rows"][6]["page"], 2);
    assert_eq!(detail2["label_rows"][0]["set_code"], "grn");

    let err = app.sheet_detail(9999).unwrap_err();
    assert!(format!("{err:#}").starts_with("not_found:"));

    let status = app.status_summary().unwrap();
    assert_eq!(status["sheets"], 2);
    assert_eq!(status["sheet_labels"], 9);
    assert_eq!(status["imports"], 0);
    let health = app.health_extra().unwrap();
    assert_eq!(health["sets"], fixture_count() as i64);
    assert_eq!(health["sheets"], 2);
    assert_eq!(health["sheet_labels"], 9);
    assert_eq!(health["layouts"], 3);
    assert_eq!(health["variants"], 3);
    assert_eq!(health["symbol_available"], false);
    assert_eq!(health["api"], "/api");

    let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
    assert!(prov.contains(&summary["sha256"].as_str().unwrap().to_string()));
    assert!(prov.contains("generate:svg:divider:default"));
    assert!(prov.contains("generate:pdf:card:uncommon"));
}

#[test]
fn p35_catalog_filters_and_errors() {
    let (_dir, app) = temp_app();
    let q = app.sets_list(Some("ultimate"), None, None, None).unwrap();
    assert_eq!(q["total"], 1);
    assert_eq!(q["count"], 1);
    assert_eq!(q["sets"][0]["code"], "uma");
    assert_eq!(q["symbol_source"]["available"], false);
    assert!(q["symbol_source"]["asset"].is_null());

    let ftv = app.sets_list(None, Some("ftv"), None, None).unwrap();
    assert_eq!(ftv["total"], 9);
    assert!(ftv["sets"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["group"] == "ftv"));
    let dd = app.sets_list(None, Some("duel_deck"), None, None).unwrap();
    assert_eq!(dd["total"], 5);

    let page = app.sets_list(None, None, Some(2), Some(1)).unwrap();
    assert_eq!(page["total"], fixture_count() as i64);
    assert_eq!(page["count"], 2);
    assert_eq!(page["sets"][0]["code"], "sth");
    let empty = app.sets_list(None, None, Some(0), None).unwrap();
    assert_eq!(empty["count"], 0);
    assert_eq!(empty["total"], fixture_count() as i64);

    for (limit, offset, needle) in [
        (Some(-1), None, "limit"),
        (Some(5000), None, "limit"),
        (None, Some(-1), "offset"),
    ] {
        let err = app.sets_list(None, None, limit, offset).unwrap_err();
        assert!(format!("{err:#}").contains(needle));
    }

    let detail = app.set_detail("UMA").unwrap();
    assert_eq!(detail["set"]["code"], "uma");
    assert_eq!(detail["set"]["name"], "Ultimate Masters");
    assert_eq!(detail["label"]["detail_line"], "Masters - 2018-12-07");
    assert_eq!(detail["label"]["symbol_available"], false);
    let err = app.set_detail("zzz").unwrap_err();
    assert!(format!("{err:#}").starts_with("not_found:"));

    assert_eq!(group_display("duel_deck"), "Duel Deck");
    assert_eq!(group_display("unknown_kind"), "Set");
}
