use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_data_dir(tag: &str) -> PathBuf {
    let n = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let raw = std::env::temp_dir().join(format!(
        "mtg-ports-p37-test-{tag}-{}-{nanos}-{n}",
        std::process::id()
    ));
    port_core::resolve_data_dir(PORT_ID, Some(&raw)).expect("create test data dir")
}

fn catalog() -> Catalog {
    Catalog::embedded().expect("embedded catalog parses")
}

#[test]
fn embedded_catalog_counts_hashes_and_codepoints() {
    assert_eq!(
        port_core::sha256_hex(FIXTURE_SYMBOLS.as_bytes()),
        FIXTURE_SYMBOLS_SHA256
    );
    let c = catalog();
    assert_eq!(c.mana.len(), 560);
    assert_eq!(c.mtg_font.len(), 50);
    assert_eq!(c.react_groups.len(), 12);
    assert_eq!(c.react_symbol_count(), 108);
    assert_eq!(c.sources.len(), 3);

    let w = c.find("mana", "w").expect("mana w");
    assert_eq!(w.label, "White");
    assert_eq!(w.content, "\\e600");
    assert_eq!(w.codepoint, "e600");
    assert_eq!(c.find("mana", "c").unwrap().content, "\\e904");
    assert_eq!(c.find("mana", "ability-toxic").unwrap().label, "Toxic");
    assert_eq!(c.find("mana", "loyalty-up").unwrap().content, "\\e627");
    assert_eq!(c.find("mana", "1000000").unwrap().content, "\\e901");
    assert_eq!(c.find("mana", "1-2").unwrap().content, "\\e902");
    assert_eq!(c.find("mana", "infinity").unwrap().content, "\\e903");
    assert!(c.mana.iter().any(|e| e.class == "wu"));
    assert!(c.mana.iter().any(|e| e.class == "wup"));
    assert!(c.mana.iter().any(|e| e.class == "2w"));

    let mi_w = c.find("mtg-font", "w").expect("mi w");
    assert_eq!(mi_w.label, "White");
    assert_eq!(mi_w.content, "\\e000");
    assert_eq!(c.find("mtg-font", "tap").unwrap().content, "\\e008");
    assert_eq!(c.find("mtg-font", "phyrexian").unwrap().content, "\\e005");
    assert_eq!(c.find("mtg-font", "infinite").unwrap().content, "\\e012");
    assert_eq!(c.find("mtg-font", "c").unwrap().content, "\\e014");

    assert_eq!(c.react_label("w"), Some("White"));
    assert_eq!(c.react_label("loyalty-start"), Some("Loyalty Start"));
    assert_eq!(c.react_label("1000000"), Some("1,000,000"));
    assert!(c.react_is_loyalty("loyalty-up"));
    assert!(c.react_is_loyalty("loyalty-start"));
    assert!(!c.react_is_loyalty("w"));
    assert_eq!(c.react_flat_icons().len(), 108);
    for (_, entries) in &c.react_groups {
        for (class, _) in entries {
            assert!(
                c.mana_contains(class),
                "react-mana symbol {class} missing from mana class catalog"
            );
        }
    }
    assert!(c.note.contains("no upstream font binaries"));
}

#[test]
fn mana_css_has_all_glyph_classes_and_utility_attributes() {
    let c = catalog();
    let css = mana_css(&c);
    assert!(css.contains("port-p37-mana-suite"));
    for entry in &c.mana {
        let line = format!(
            ".ms-{}::before {{ content: \"{}\"; }}",
            entry.class, entry.content
        );
        assert!(css.contains(&line), "missing CSS rule {line}");
    }
    assert_eq!(css.matches("::before { content:").count(), 560);
    assert!(css.contains(".ms-w::before { content: \"\\e600\"; }"));
    assert!(css.contains(".ms-ability-toxic::before { content: \"\\e9bf\"; }"));
    assert!(css.contains(".ms-cost {"));
    assert!(css.contains(".ms-cost.ms-w, .ms-cost.ms-wp { background-color: #f0f2c0; }"));
    assert!(css.contains(".ms-cost.ms-shadow {"));
    assert!(css.contains(".ms-half {"));
    assert!(css.contains(".ms-fw {"));
    for size in REACT_SIZES {
        assert!(css.contains(&format!(".ms-{size} {{ font-size:")));
    }
    assert!(css.contains(".ms-loyalty-up.ms-loyalty-3::after { content: \"+3\"; }"));
    assert!(css.contains(".ms-loyalty-down.ms-loyalty-20::after { content: \"-20\"; }"));
    assert!(css.contains(".ms-loyalty-start.ms-loyalty-1::after"));
    assert!(css.contains(".ms-loyalty-25::after { content: \"25\"; }"));
    assert!(css.contains(".ms-saga-6::after { content: \"VI\"; }"));
    assert!(css.contains(".ms-defense-3::after { content: \"3\"; }"));
    assert!(css.contains(".ms-split {"));
    assert!(css.contains(".ms-duo {"));
}

#[test]
fn mtg_font_css_has_all_glyph_classes_and_helpers() {
    let c = catalog();
    let css = mtg_font_css(&c);
    for entry in &c.mtg_font {
        let line = format!(
            ".mi-{}:before {{ content: \"{}\"; }}",
            entry.class, entry.content
        );
        assert!(css.contains(&line), "missing CSS rule {line}");
    }
    assert_eq!(css.matches(":before { content:").count(), 50);
    assert!(css.contains(".mi-w:before { content: \"\\e000\"; }"));
    assert!(css.contains(".mi-tap:before { content: \"\\e008\"; }"));
    assert!(css.contains(".mi, .mi:before {"));
    assert!(css.contains(".mi-lg {"));
    assert!(css.contains(".mi-fw {"));
    for size in ["2x", "3x", "4x", "5x"] {
        assert!(css.contains(&format!(".mi-{size} {{ font-size:")));
    }
    assert!(css.contains(".mi-mana, .mi-mana-w, .mi-mana-u, .mi-mana-b, .mi-mana-r, .mi-mana-g {"));
    assert!(css.contains(".mi-split {"));
    assert!(css.contains(".mi-shadow {"));
    assert!(css.contains(".mi-rotate-90 {"));
    assert!(css.contains("background: rgb(228,153,119) !important;"));
}

#[test]
fn react_render_matches_upstream_contract() {
    let c = catalog();
    let render = |props: ManaProps| render_mana(&props, &c);

    assert_eq!(
        render(ManaProps::default()),
        "<i class=\"ms\" aria-hidden=\"true\"></i>"
    );
    assert_eq!(
        render(ManaProps {
            symbol: "w".into(),
            ..Default::default()
        }),
        "<i title=\"White\" alt=\"White\" class=\"ms ms-w\" aria-hidden=\"true\"></i>"
    );
    assert_eq!(
        render(ManaProps {
            fixed: true,
            ..Default::default()
        }),
        "<i class=\"ms ms-fw\" aria-hidden=\"true\"></i>"
    );
    assert_eq!(
        render(ManaProps {
            cost: true,
            ..Default::default()
        }),
        "<i class=\"ms ms-cost\" aria-hidden=\"true\"></i>"
    );
    assert_eq!(
        render(ManaProps {
            shadow: true,
            ..Default::default()
        }),
        "<i class=\"ms ms-cost ms-shadow\" aria-hidden=\"true\"></i>"
    );
    assert_eq!(
        render(ManaProps {
            half: true,
            ..Default::default()
        }),
        "<i class=\"ms ms-cost ms-half\" aria-hidden=\"true\"></i>"
    );
    assert_eq!(
        render(ManaProps {
            symbol: "g".into(),
            size: "2x".into(),
            cost: true,
            shadow: true,
            half: true,
            fixed: true,
            class_name: Some("custom".into()),
            ..Default::default()
        }),
        "<i title=\"Green\" alt=\"Green\" class=\"custom ms ms-g ms-2x ms-cost ms-shadow ms-half ms-fw\" aria-hidden=\"true\"></i>"
    );
    for size in REACT_SIZES {
        let html = render(ManaProps {
            symbol: "u".into(),
            size: size.into(),
            ..Default::default()
        });
        assert!(html.contains(&format!("class=\"ms ms-u ms-{size}\"")));
    }
    for invalid in ["1x", "7x", "7X", "x", "", " 2x"] {
        let html = render(ManaProps {
            symbol: "u".into(),
            size: invalid.into(),
            ..Default::default()
        });
        assert_eq!(
            html,
            "<i title=\"Blue\" alt=\"Blue\" class=\"ms ms-u\" aria-hidden=\"true\"></i>"
        );
    }
    for n in 0..=20 {
        let html = render(ManaProps {
            symbol: "loyalty-up".into(),
            loyalty: Some(n as f64),
            ..Default::default()
        });
        assert!(
            html.contains(&format!("class=\"ms ms-loyalty-up ms-loyalty-{n}\"")),
            "loyalty {n} missing: {html}"
        );
    }
    for invalid in [-1.0, 21.0, 25.0, f64::NAN, f64::INFINITY, 1.5] {
        let html = render(ManaProps {
            symbol: "loyalty-up".into(),
            loyalty: Some(invalid),
            ..Default::default()
        });
        assert!(
            !html.contains("ms-loyalty-") || html.contains("ms ms-loyalty-up\""),
            "invalid loyalty {invalid} produced extra class: {html}"
        );
        assert_eq!(
            html,
            "<i title=\"Loyalty Up\" alt=\"Loyalty Up\" class=\"ms ms-loyalty-up\" aria-hidden=\"true\"></i>"
        );
    }
    let html = render(ManaProps {
        symbol: "w".into(),
        loyalty: Some(3.0),
        fixed: true,
        ..Default::default()
    });
    assert_eq!(
        html,
        "<i title=\"White\" alt=\"White\" class=\"ms ms-w ms-fw\" aria-hidden=\"true\"></i>"
    );
    let html = render(ManaProps {
        symbol: "INVALID SYMBOL".into(),
        cost: true,
        ..Default::default()
    });
    assert_eq!(
        html,
        "<i class=\"ms ms-cost\" aria-hidden=\"true\"></i>"
    );
    assert_eq!(parse_loyalty("3"), Some(3.0));
    assert_eq!(parse_loyalty("NOT A NUMBER"), None);
    assert_eq!(parse_loyalty("NaN"), None);
    assert_eq!(parse_loyalty("-1"), None);
    assert_eq!(parse_loyalty("21"), None);
}

#[test]
fn cost_parser_handles_symbol_forms_and_rejects_bad_queries() {
    let c = catalog();
    let classes = |raw: &str| -> Vec<String> {
        parse_cost(raw, &c)
            .unwrap_or_else(|e| panic!("parse {raw}: {e}"))
            .into_iter()
            .map(|t| t.class)
            .collect()
    };
    assert_eq!(classes("{W}{U}"), vec!["w", "u"]);
    assert_eq!(classes("{W} {U}{B}{R}{G}"), vec!["w", "u", "b", "r", "g"]);
    assert_eq!(classes("{W/U}"), vec!["wu"]);
    assert_eq!(classes("{U/W}"), vec!["wu"]);
    assert_eq!(classes("{W/B}"), vec!["wb"]);
    assert_eq!(classes("{G/U}"), vec!["gu"]);
    assert_eq!(classes("{U/G}"), vec!["gu"]);
    assert_eq!(classes("{2/W}"), vec!["2w"]);
    assert_eq!(classes("{W/2}"), vec!["2w"]);
    assert_eq!(classes("{W/P}"), vec!["wp"]);
    assert_eq!(classes("{P/W}"), vec!["wp"]);
    assert_eq!(classes("{W/U/P}"), vec!["wup"]);
    assert_eq!(classes("{U/W/P}"), vec!["wup"]);
    assert_eq!(classes("{B/G/P}"), vec!["bgp"]);
    assert_eq!(classes("{10}"), vec!["10"]);
    assert_eq!(classes("{0}"), vec!["0"]);
    assert_eq!(classes("{X}{Y}{Z}"), vec!["x", "y", "z"]);
    assert_eq!(classes("{S}{C}{E}"), vec!["s", "c", "e"]);
    assert_eq!(classes("{T}{Q}"), vec!["tap", "untap"]);
    assert_eq!(classes("{100}{1000000}"), vec!["100", "1000000"]);
    assert_eq!(classes("{1/2}"), vec!["1-2"]);
    assert_eq!(classes("{INFINITY}"), vec!["infinity"]);
    assert_eq!(classes("{POISON}"), vec!["ability-toxic"]);
    assert_eq!(classes("{TOXIC}"), vec!["ability-toxic"]);

    let tokens = parse_cost("{W}{U}", &c).unwrap();
    assert_eq!(tokens[0].raw, "{W}");
    assert_eq!(tokens[0].label, "White");
    assert_eq!(tokens[0].category, "Mana & Resource Symbols");
    assert_eq!(tokens[1].raw, "{U}");
    assert_eq!(tokens[1].label, "Blue");

    for (raw, needle) in [
        ("", "bad_query"),
        ("{", "unterminated"),
        ("{W", "unterminated"),
        ("W", "expected '{'"),
        ("{}", "empty"),
        ("{FOO}", "unknown cost symbol"),
        ("{21}", "unsupported generic"),
        ("{{W}}", "nested brace"),
        ("{W/}", "unknown cost symbol"),
        ("{W/U/B/P}", "malformed"),
    ] {
        let err = parse_cost(raw, &c).expect_err(&format!("{raw} should fail"));
        assert!(
            err.to_string().contains(needle),
            "error for {raw:?} was {err:#}, expected {needle}"
        );
    }
}

#[test]
fn render_cost_outputs_ms_cost_sequence() {
    let c = catalog();
    let html = render_cost("{W}{U}", &c).unwrap();
    assert_eq!(
        html,
        "<i title=\"White\" alt=\"White\" class=\"ms ms-w ms-cost\" aria-hidden=\"true\"></i><i title=\"Blue\" alt=\"Blue\" class=\"ms ms-u ms-cost\" aria-hidden=\"true\"></i>"
    );
    assert_eq!(html.matches("<i ").count(), 2);
    assert_eq!(html.matches("ms-cost").count(), 2);
    let hybrid = render_cost("{W/U}{2}{X}", &c).unwrap();
    assert!(hybrid.contains("ms-wu ms-cost"));
    assert!(hybrid.contains("title=\"White/Blue\""));
    assert!(hybrid.contains("ms-2 ms-cost"));
    assert!(hybrid.contains("ms-x ms-cost"));
    assert!(render_cost("{W", &c).is_err());
}

#[test]
fn clean_room_svg_glyphs_exist_for_all_symbols() {
    let c = catalog();
    let mut total = 0;
    for (source, entries) in [("mana", &c.mana), ("mtg-font", &c.mtg_font)] {
        for entry in entries {
            let svg = glyph_svg(&c, source, &entry.class)
                .unwrap_or_else(|| panic!("no glyph for {source}:{}", entry.class));
            assert!(svg.starts_with("<svg "), "bad svg for {}", entry.class);
            assert!(svg.contains("data-origin=\"clean-room-p37\""));
            assert!(svg.contains(&format!("data-source=\"{source}\"")));
            assert!(svg.contains(&format!("data-symbol=\"{}\"", entry.class)));
            assert!(svg.contains("<title>"));
            assert!(!svg.contains("href="));
            assert!(!svg.contains("fonts/"));
            total += 1;
        }
    }
    assert_eq!(total, 610);
    assert!(glyph_svg(&c, "mana", "does-not-exist").is_none());
    assert!(glyph_svg(&c, "react-mana", "w").is_none());

    let embedded_w = include_str!("../assets/glyphs/mana/w.svg");
    assert!(embedded_w.starts_with("<svg "));
    assert!(embedded_w.contains("data-origin=\"clean-room-p37\""));
    assert!(embedded_w.contains("data-symbol=\"w\""));
    let embedded_mi = include_str!("../assets/glyphs/mtg-font/tap.svg");
    assert!(embedded_mi.contains("data-source=\"mtg-font\""));
    assert!(embedded_mi.contains("data-symbol=\"tap\""));
}

#[test]
fn storage_seed_import_export_provenance_roundtrip() {
    let dir = temp_data_dir("storage");
    let conn = open_store(&dir).expect("open store");
    let (catalog, raw) = load_active_catalog(&conn).unwrap();
    assert_eq!(catalog.mana.len(), 560);
    assert_eq!(raw, FIXTURE_SYMBOLS);

    let status = status_value(&conn, &dir, 0, 22).unwrap();
    assert_eq!(status["mana_symbols"], 560);
    assert_eq!(status["mtg_font_symbols"], 50);
    assert_eq!(status["react_symbols"], 108);
    assert_eq!(status["snapshots"], 1);
    assert_eq!(status["node_required"], false);

    let prov = provenance_value(&dir).unwrap();
    assert_eq!(prov["count"], 1);
    assert_eq!(prov["entries"][0]["source"], "embedded:fixtures/symbols.json");
    assert_eq!(
        prov["entries"][0]["sha256"],
        FIXTURE_SYMBOLS_SHA256
    );

    let snapshots = snapshots_value(&conn).unwrap();
    assert_eq!(snapshots["count"], 1);
    assert_eq!(snapshots["active_id"], 1);
    assert_eq!(snapshots["snapshots"][0]["active"], true);

    let export = export_state(&conn).unwrap();
    assert_eq!(export["schema"], EXPORT_SCHEMA);
    assert_eq!(export["counts"]["mana_symbols"], 560);
    assert_eq!(export["counts"]["mtg_font_symbols"], 50);
    assert_eq!(export["counts"]["react_symbols"], 108);
    assert_eq!(
        export["active_snapshot"]["raw_json"].as_str().unwrap(),
        FIXTURE_SYMBOLS
    );

    let export_text = serde_json::to_string(&export).unwrap();
    let imported = import_any(
        &conn,
        &dir,
        &export_text,
        "ignored-version",
        "http:import",
    )
    .unwrap();
    assert_eq!(imported["imported"], true);
    assert_eq!(imported["kind"], "export-snapshot");
    assert_eq!(imported["snapshot_id"], 2);
    assert_eq!(imported["mana_symbols"], 560);
    assert_eq!(imported["mtg_font_symbols"], 50);
    assert_eq!(imported["react_symbols"], 108);
    assert_eq!(imported["sha256"], FIXTURE_SYMBOLS_SHA256);

    let (_, raw_after) = load_active_catalog(&conn).unwrap();
    assert_eq!(raw_after, FIXTURE_SYMBOLS);
    assert_eq!(provenance_value(&dir).unwrap()["count"], 2);
    let snapshots2 = snapshots_value(&conn).unwrap();
    assert_eq!(snapshots2["count"], 2);
    assert_eq!(snapshots2["active_id"], 2);
    assert_eq!(snapshots2["snapshots"][0]["active"], false);
    assert_eq!(snapshots2["snapshots"][1]["active"], true);
    assert_eq!(snapshot_row_by_id(&conn, 2).unwrap().unwrap().version, "embedded-fixture-1");
    assert!(snapshot_row_by_id(&conn, 99).unwrap().is_none());

    let bad = import_any(&conn, &dir, "{not json", "v", "test").unwrap_err();
    assert!(bad.to_string().contains("bad_catalog"));
    let wrong_schema = import_any(&conn, &dir, "{\"schema\":\"nope\"}", "v", "test").unwrap_err();
    assert!(wrong_schema.to_string().contains("bad_catalog"));
    let empty_catalog = import_any(
        &conn,
        &dir,
        "{\"schema\":\"port-p37-mana-suite.catalog.v1\"}",
        "v",
        "test",
    )
    .unwrap_err();
    assert!(empty_catalog.to_string().contains("bad_catalog"));
    assert_eq!(snapshots_value(&conn).unwrap()["count"], 2);

    assert_eq!(
        fs::metadata(dir.join("port.sqlite3"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(dir.join("provenance.jsonl"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);

    drop(conn);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn query_views_and_error_names_are_stable() {
    let dir = temp_data_dir("queries");
    let conn = open_store(&dir).unwrap();

    let w = symbol_value(&conn, "mana", "w").unwrap();
    assert_eq!(w["label"], "White");
    assert_eq!(w["content"], "\\e600");
    assert_eq!(w["css_class"], "ms-w");
    assert_eq!(w["css_selector"], ".ms-w::before");
    assert_eq!(w["svg_url"], "/svg/mana/w.svg");

    let tap = symbol_value(&conn, "mtg-font", "tap").unwrap();
    assert_eq!(tap["css_class"], "mi-tap");
    assert_eq!(tap["content"], "\\e008");

    let missing = symbol_value(&conn, "mana", "nope").unwrap_err();
    assert!(missing.to_string().contains("symbol_not_found"));
    let bad_source = symbol_value(&conn, "react-mana", "w").unwrap_err();
    assert!(bad_source.to_string().contains("bad_query: unknown source"));

    let all = symbols_value(&conn, None, None, None, None).unwrap();
    assert_eq!(all["total"], 610);
    assert_eq!(all["count"], 610);
    let limited = symbols_value(&conn, Some("mana"), None, None, Some(5)).unwrap();
    assert_eq!(limited["total"], 560);
    assert_eq!(limited["count"], 5);
    let search = symbols_value(&conn, Some("mana"), None, Some("AMASS"), None).unwrap();
    assert_eq!(search["total"], 3);
    for sym in search["symbols"].as_array().unwrap() {
        assert!(sym["class"].as_str().unwrap().contains("amass"));
        assert!(sym["label"].as_str().unwrap().to_lowercase().contains("amass"));
    }
    let category = symbols_value(&conn, Some("mana"), Some("Card Types"), None, None).unwrap();
    assert!(category["total"].as_u64().unwrap() >= 10);
    let bad_source_query = symbols_value(&conn, Some("bogus"), None, None, None).unwrap_err();
    assert!(bad_source_query.to_string().contains("bad_query"));

    let cats = categories_value(&conn).unwrap();
    assert!(cats["count"].as_u64().unwrap() > 10);
    let react = react_value(&conn).unwrap();
    assert_eq!(react["count"], 108);
    assert_eq!(react["icons"]["w"], "White");
    assert_eq!(react["icons"]["loyalty-start"], "Loyalty Start");
    assert_eq!(react["categories"]["Basic Mana"]["u"], "Blue");
    assert_eq!(react["sizes"], json!(["2x", "3x", "4x", "5x", "6x"]));

    let hashes = fixture_hashes();
    assert_eq!(hashes.len(), 2);
    assert_eq!(hashes[0].0, "fixtures/symbols.json");
    assert_eq!(hashes[0].1, FIXTURE_SYMBOLS_SHA256);
    assert!(ATTRIBUTION.contains("Clean-room"));
    assert_eq!(PORT_ID, "p37-mana-suite");

    drop(conn);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ui_assets_expose_documented_surfaces_and_clean_room_glyph_rendering() {
    let html = include_str!("../assets/index.html");
    let app = include_str!("../assets/app.js");
    let css = include_str!("../assets/style.css");
    let element = include_str!("../assets/mana-element.js");

    for needle in [
        "Mana Suite",
        "/static/app.js",
        "/static/mana.css",
        "/static/mtg-font.css",
        "id=\"view-home\"",
        "id=\"view-icons\"",
        "id=\"view-attributes\"",
        "id=\"view-cheatsheet\"",
        "href=\"#icons\"",
        "href=\"#attributes\"",
        "href=\"#cheatsheet\"",
        "id=\"preview\"",
        "id=\"cost-preview\"",
        "id=\"symbol-grid\"",
        "id=\"cheat-body\"",
        "Skip to main content",
    ] {
        assert!(html.contains(needle), "index.html missing {needle}");
    }

    for needle in [
        "installGlyphCss",
        "background-image",
        "loadSymbols",
        "cost-preview",
        "setView",
        "renderCheatsheet",
        "limit: \"1000\"",
        "mi-",
        "/api/symbols",
    ] {
        assert!(app.contains(needle), "app.js missing {needle}");
    }

    for needle in [
        "--sage: #d3d8c1",
        "--sage-deep: #b6c1b0",
        ".panel",
        ".sym-card",
        ".cat-heading",
        ".example",
    ] {
        assert!(css.contains(needle), "style.css missing {needle}");
    }

    assert!(element.contains("customElements.define"));
    for (name, src) in [
        ("index.html", html),
        ("app.js", app),
        ("style.css", css),
        ("mana-element.js", element),
    ] {
        assert!(
            !src.contains("http://") && !src.contains("https://"),
            "{name} must not reference external URLs"
        );
        for ext in [".woff", ".woff2", ".ttf", ".otf", ".eot"] {
            assert!(
                !src.contains(ext),
                "{name} must not reference font binaries ({ext})"
            );
        }
    }
}
