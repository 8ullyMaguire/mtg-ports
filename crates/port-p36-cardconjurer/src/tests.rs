use crate::pdf::{is_valid_pdf, page_count, sheet_pdf, single_card_pdf, CARDS_PER_PAGE};
use crate::render::{
    decode_png_to_rgba, encode_png_rgb, encode_png_rgba, png_dimensions, render_png,
    render_png_image, render_svg, resolve_font, sample_art_png_data_url, sample_art_svg_data_url,
    zlib_inflate, zlib_store, RgbImage,
};
use crate::store::{App, CardQuery, STATE_SCHEMA};
use crate::{
    b64_decode, b64_encode, embedded_fixture_hashes, fixture_cards, fixture_fonts,
    fixture_templates, mana_symbol_catalog, mana_symbol_svg, parse_mana_cost, ManaSymbol,
    PortError,
};
use port_core::sha256_hex;
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;

fn card(name: &str) -> crate::CardSpec {
    fixture_cards()
        .unwrap()
        .into_iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("missing fixture card {name}"))
}

fn expected() -> Value {
    serde_json::from_str(include_str!("../fixtures/expected.json")).unwrap()
}

fn err_code<T>(res: Result<T, PortError>) -> String {
    match res {
        Ok(_) => panic!("expected error"),
        Err(e) => e.code,
    }
}

const COMPRESSED_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAbElEQVR42g3JQQEAMAgDMZSgpEqqhOepQAlKqmjLN1VFFypcTLHFFSmqmm7UuJlmm2vSP0QLCYsRK05EP0wbGZsxa87EP4YeNHiYYYcbMj+WXrR4mWWXW7I/jj50+JhjjztyP0IHBYcJGy4kPLAsVIH5pgt5AAAAAElFTkSuQmCC";

#[test]
fn p36_fixtures_schema_and_hashes() {
    let cards = fixture_cards().unwrap();
    assert_eq!(cards.len(), 14);
    assert!(cards.iter().any(|c| c.name == "Confluence of Symbols"));
    let templates = fixture_templates().unwrap();
    assert_eq!(templates.len(), 6);
    assert!(templates.iter().all(|t| t.built_in));
    assert!(templates.iter().any(|t| t.id == "borderless-wide-art"));
    let fonts = fixture_fonts().unwrap();
    assert_eq!(fonts.len(), 2);
    assert_eq!(fonts[0].advance, 8);
    assert_eq!(fonts[1].advance, 9);
    let hashes = embedded_fixture_hashes();
    assert_eq!(hashes.len(), 3);
    assert_eq!(
        hashes[0]["sha256"].as_str().unwrap(),
        sha256_hex(crate::FIXTURE_CARDS.as_bytes())
    );
    let expected = expected();
    assert!(expected["svg"]["creature-classic.svg"]["sha256"].is_string());
    assert!(expected["png"]["creature-classic"]["sha256"].is_string());
}

#[test]
fn p36_mana_symbols_hybrid_phyrexian_x_energy() {
    let syms = parse_mana_cost("{X}{W/U}{W/P}{E}{2/R}{12}").unwrap();
    assert_eq!(syms.len(), 6);
    assert_eq!(syms[0], ManaSymbol::X);
    assert_eq!(syms[1], ManaSymbol::Hybrid('W', 'U'));
    assert_eq!(syms[2], ManaSymbol::Phyrexian('W'));
    assert_eq!(syms[3], ManaSymbol::Energy);
    assert_eq!(syms[4], ManaSymbol::Hybrid('2', 'R'));
    assert_eq!(syms[5], ManaSymbol::Generic(12));
    assert_eq!(syms[1].label(), "W/U");
    assert_eq!(syms[2].label(), "W/P");
    assert_eq!(syms[3].label(), "E");
    assert_eq!(syms[2].symbol_id(), "W/P");
    let total: u32 = syms.iter().map(|s| s.cmc()).sum();
    assert_eq!(total, 15);
    let confluence = card("Confluence of Symbols");
    assert_eq!(confluence.colors(), vec!['W', 'U']);
    assert_eq!(confluence.cmc(), 2);
    let mut rainbow = confluence.clone();
    rainbow.mana_cost = "{W}{U}{B}{R}{G}".into();
    assert_eq!(rainbow.colors(), vec!['W', 'U', 'B', 'R', 'G']);
    assert_eq!(rainbow.cmc(), 5);
    // generic / colour / hybrid brackets that are valid.
    assert_eq!(
        parse_mana_cost("{3}{G}{G/U}{U/P}").unwrap().len(),
        4
    );
    for bad in ["{W", "W", "{}", "{Z}", "{W/Q}", "{W/}", "{ P }", "{W/U/V}"] {
        assert_eq!(
            err_code(parse_mana_cost(bad)),
            "bad_mana_cost",
            "cost {bad} should fail"
        );
    }
    let catalog = mana_symbol_catalog();
    assert!(catalog.len() > 40);
    assert!(catalog
        .iter()
        .any(|s| s["id"] == "W/P" && s["kind"] == "phyrexian"));
    assert!(catalog.iter().any(|s| s["id"] == "E" && s["kind"] == "energy"));
    let svg = mana_symbol_svg("W/P").unwrap();
    assert!(svg.contains("data-symbol=\"W/P\""));
    assert!(svg.contains(">W/P<"));
    assert!(svg.contains("E") == false);
    let energy = mana_symbol_svg("E").unwrap();
    assert!(energy.contains("data-symbol=\"E\""));
    assert_eq!(err_code(mana_symbol_svg("Z")), "bad_mana_cost");
}

#[test]
fn p36_validation_error_codes() {
    let base = card("Aether Test Subject");
    base.validate().unwrap();

    let mut c = base.clone();
    c.name = "   ".into();
    assert_eq!(err_code(c.validate()), "missing_name");

    let mut c = base.clone();
    c.type_line = "".into();
    assert_eq!(err_code(c.validate()), "missing_type_line");

    let mut c = base.clone();
    c.rarity = "special".into();
    assert_eq!(err_code(c.validate()), "bad_rarity");

    let mut c = base.clone();
    c.frame = "spaceship".into();
    assert_eq!(err_code(c.validate()), "bad_frame");

    let mut c = base.clone();
    c.frame_style = "futuristic".into();
    assert_eq!(err_code(c.validate()), "bad_frame_style");

    let mut c = base.clone();
    c.border = "purple".into();
    assert_eq!(err_code(c.validate()), "bad_border");

    let mut c = base.clone();
    c.art_color = Some("#12".into());
    assert_eq!(err_code(c.validate()), "bad_colour");

    let mut c = base.clone();
    c.power = None;
    assert_eq!(err_code(c.validate()), "missing_power_toughness");

    let mut c = card("Keeper of Tests");
    c.loyalty = None;
    assert_eq!(err_code(c.validate()), "missing_loyalty");

    let mut c = card("Siege of the Ledger");
    c.defense = None;
    assert_eq!(err_code(c.validate()), "missing_defense");

    let mut c = card("The Test Chronicle");
    c.rules_text = "".into();
    assert_eq!(err_code(c.validate()), "missing_chapters");

    let mut c = card("Day of Fixtures");
    c.back = None;
    assert_eq!(err_code(c.validate()), "missing_back");
    let mut c = card("Day of Fixtures");
    c.back.as_mut().unwrap().name = "".into();
    assert_eq!(err_code(c.validate()), "missing_back");

    let mut c = base.clone();
    c.art_placement.scale = 0.0;
    assert_eq!(err_code(c.validate()), "bad_placement");
    let mut c = base.clone();
    c.watermark_placement.x = 2.0;
    assert_eq!(err_code(c.validate()), "bad_placement");

    let mut c = base.clone();
    c.art_data_url = Some("https://example.com/art.png".into());
    assert_eq!(err_code(c.validate()), "bad_art_image");
    let mut c = base.clone();
    c.art_data_url = Some("data:image/gif;base64,R0lGODlh".into());
    assert_eq!(err_code(c.validate()), "bad_art_image");
    let mut c = base.clone();
    c.watermark_data_url = Some("data:image/png;base64,!!!".into());
    assert_eq!(err_code(c.validate()), "bad_art_image");

    let mut c = base.clone();
    c.template = Some("Not A Slug".into());
    assert_eq!(err_code(c.validate()), "bad_template_ref");
    let mut c = base.clone();
    c.font = Some("bad font".into());
    assert_eq!(err_code(c.validate()), "bad_font_ref");
}

#[test]
fn p36_svg_fixture_byte_parity() {
    let expected = expected();
    let pairs = [
        ("creature-classic", "Aether Test Subject", include_str!("../fixtures/renders/creature-classic.svg")),
        ("confluence-modern", "Confluence of Symbols", include_str!("../fixtures/renders/confluence-modern.svg")),
        ("dfc-classic", "Day of Fixtures", include_str!("../fixtures/renders/dfc-classic.svg")),
        ("saga-classic", "The Test Chronicle", include_str!("../fixtures/renders/saga-classic.svg")),
        ("token-classic", "Construct Token", include_str!("../fixtures/renders/token-classic.svg")),
        ("battle-classic", "Siege of the Ledger", include_str!("../fixtures/renders/battle-classic.svg")),
        ("planeswalker-classic", "Keeper of Tests", include_str!("../fixtures/renders/planeswalker-classic.svg")),
        ("land-classic", "Fixture Glade", include_str!("../fixtures/renders/land-classic.svg")),
    ];
    for (key, name, fixture) in pairs {
        let spec = card(name);
        let svg = render_svg(&spec, None, None).unwrap();
        assert_eq!(svg, fixture, "SVG fixture mismatch for {key}");
        let sha = sha256_hex(svg.as_bytes());
        assert_eq!(
            sha,
            expected["svg"][format!("{key}.svg")]["sha256"].as_str().unwrap(),
            "expected.json sha mismatch for {key}"
        );
        assert_eq!(
            svg.len() as u64,
            expected["svg"][format!("{key}.svg")]["bytes"].as_u64().unwrap()
        );
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"745\" height=\"1040\""));
        assert!(svg.trim_end().ends_with("</svg>"));
    }
}

#[test]
fn p36_png_fixture_hashes_and_dimensions() {
    let expected = expected();
    let names = [
        ("creature-classic", "Aether Test Subject"),
        ("confluence-modern", "Confluence of Symbols"),
        ("dfc-classic", "Day of Fixtures"),
        ("saga-classic", "The Test Chronicle"),
        ("token-classic", "Construct Token"),
        ("battle-classic", "Siege of the Ledger"),
        ("planeswalker-classic", "Keeper of Tests"),
        ("land-classic", "Fixture Glade"),
    ];
    for (key, name) in names {
        let spec = card(name);
        let png = render_png(&spec, None, None).unwrap();
        let sha = sha256_hex(&png);
        let exp = &expected["png"][key];
        assert_eq!(sha, exp["sha256"].as_str().unwrap(), "PNG sha mismatch for {key}");
        assert_eq!(png.len() as u64, exp["bytes"].as_u64().unwrap());
        assert_eq!(png_dimensions(&png), Some((745, 1040)));
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
    // Decode one full rendered PNG to verify the codec and RGBA conversion.
    let img = decode_png_to_rgba(&render_png(&card("Construct Token"), None, None).unwrap()).unwrap();
    assert_eq!((img.w, img.h), (745, 1040));
    assert_eq!(img.rgba.len(), 745 * 1040 * 4);
    // Gold showcase template fixture.
    let templates = fixture_templates().unwrap();
    let tpl = templates.iter().find(|t| t.id == "gold-showcase").unwrap();
    let spec = card("Aether Test Subject");
    let png = render_png(&spec, Some(tpl), None).unwrap();
    let exp = &expected["template"]["gold-showcase"];
    assert_eq!(sha256_hex(&png), exp["sha256"].as_str().unwrap());
    assert_eq!(png.len() as u64, exp["bytes"].as_u64().unwrap());
}

#[test]
fn p36_frames_styles_borders_watermarks_and_overlays() {
    let frames = [
        "creature", "instant", "sorcery", "enchantment", "artifact", "planeswalker", "land",
        "battle", "dfc", "token", "saga",
    ];
    let mut svgs = Vec::new();
    for frame in frames {
        let mut s = crate::CardSpec::default();
        s.name = format!("Frame {}", frame);
        s.type_line = format!("{} Test", frame);
        s.rules_text = "Line one.\nLine two.".into();
        s.frame = frame.into();
        match frame {
            "creature" | "token" | "dfc" => {
                s.power = Some("2".into());
                s.toughness = Some("3".into());
                if frame == "dfc" {
                    s.back = Some(Box::new(crate::SideSpec {
                        name: "Back Side".into(),
                        type_line: "Creature — Back".into(),
                        rules_text: "Back rules.".into(),
                        power: Some("3".into()),
                        toughness: Some("3".into()),
                        ..Default::default()
                    }));
                }
            }
            "planeswalker" => {
                s.loyalty = Some("4".into());
            }
            "battle" => {
                s.defense = Some("5".into());
            }
            _ => {}
        }
        s.set_code = "P36".into();
        s.collector_number = "009".into();
        s.artist = "Port Fixture".into();
        s.validate().unwrap();
        let svg = render_svg(&s, None, None).unwrap();
        assert!(svg.contains(&format!("data-frame=\"{frame}\"")));
        assert!(svg.contains("data-field=\"name\""));
        assert!(svg.contains("data-field=\"type_line\""));
        assert!(svg.contains("data-field=\"rules_text\""));
        let png = render_png(&s, None, None).unwrap();
        assert_eq!(png_dimensions(&png), Some((745, 1040)));
        if frame == "dfc" {
            assert!(svg.contains("Back Side"));
            assert!(svg.contains("data-box=\"dfc-divider\""));
        }
        if frame == "token" {
            assert!(svg.contains("Token "));
        }
        if frame == "saga" {
            assert!(svg.contains(">I<") && svg.contains(">II<"));
        }
        svgs.push(svg);
    }
    // Unique per frame.
    let mut dedup = svgs.clone();
    dedup.sort();
    dedup.dedup();
    assert_eq!(dedup.len(), frames.len());

    let base = card("Aether Test Subject");
    let classic = render_svg(&base, None, None).unwrap();
    let mut modern_spec = base.clone();
    modern_spec.frame_style = "modern".into();
    let modern = render_svg(&modern_spec, None, None).unwrap();
    assert!(classic.contains("data-style=\"classic\""));
    assert!(modern.contains("data-style=\"modern\""));
    assert_ne!(render_png(&base, None, None).unwrap(), render_png(&modern_spec, None, None).unwrap());

    let mut border_svgs = Vec::new();
    for border in ["black", "white", "silver", "gold", "borderless"] {
        let mut s = base.clone();
        s.border = border.into();
        let svg = render_svg(&s, None, None).unwrap();
        assert!(svg.contains(&format!("data-border=\"{border}\"")));
        border_svgs.push(svg);
    }
    border_svgs.sort();
    border_svgs.dedup();
    assert_eq!(border_svgs.len(), 5);

    let wm_svg = classic.clone();
    assert!(wm_svg.contains("data-field=\"watermark\""));
    assert!(wm_svg.contains("PLATFORM"));
    let mut no_wm = base.clone();
    no_wm.watermark = None;
    let no_wm_png = render_png(&no_wm, None, None).unwrap();
    assert_ne!(no_wm_png, render_png(&base, None, None).unwrap());

    let mut overlays = base.clone();
    overlays.foil = true;
    overlays.nyx = true;
    overlays.miracle = true;
    overlays.rare_stamp = false;
    let overlay_svg = render_svg(&overlays, None, None).unwrap();
    assert!(overlay_svg.contains("data-overlay=\"foil\""));
    assert!(overlay_svg.contains("data-overlay=\"nyx\""));
    assert!(overlay_svg.contains("data-overlay=\"miracle\""));
    assert!(!overlay_svg.contains("data-field=\"rarity_stamp\""));
    assert!(classic.contains("data-field=\"rarity_stamp\""));
    assert_ne!(
        render_png(&overlays, None, None).unwrap(),
        render_png(&base, None, None).unwrap()
    );
}

#[test]
fn p36_art_and_watermark_uploads_and_placement() {
    let base = card("Aether Test Subject");
    let base_png = render_png(&base, None, None).unwrap();
    let base_svg = render_svg(&base, None, None).unwrap();

    let mut art = base.clone();
    art.art_data_url = Some(sample_art_png_data_url());
    art.validate().unwrap();
    let art_png = render_png(&art, None, None).unwrap();
    assert_ne!(art_png, base_png);
    let art_svg = render_svg(&art, None, None).unwrap();
    assert!(art_svg.contains("data-art=\"uploaded\""));
    assert!(art_svg.contains("data:image/png;base64,"));
    assert!(!base_svg.contains("data-art=\"uploaded\""));

    let mut moved = art.clone();
    moved.art_placement = crate::ArtPlacement {
        x: 0.2,
        y: 0.2,
        scale: 1.6,
    };
    let moved_png = render_png(&moved, None, None).unwrap();
    assert_ne!(moved_png, art_png);
    let moved_svg = render_svg(&moved, None, None).unwrap();
    assert_ne!(moved_svg, art_svg);

    let mut wm = base.clone();
    wm.watermark_data_url = Some(sample_art_png_data_url());
    wm.watermark_placement = crate::ArtPlacement {
        x: 0.5,
        y: 0.7,
        scale: 0.6,
    };
    let wm_png = render_png(&wm, None, None).unwrap();
    assert_ne!(wm_png, base_png);
    assert_ne!(wm_png, art_png);
    let wm_svg = render_svg(&wm, None, None).unwrap();
    assert!(wm_svg.contains("data-watermark-image=\"true\""));
    let mut wm2 = wm.clone();
    wm2.watermark_placement.x = 0.2;
    assert_ne!(render_png(&wm2, None, None).unwrap(), wm_png);
    assert_ne!(render_svg(&wm2, None, None).unwrap(), wm_svg);

    let mut svg_art = base.clone();
    svg_art.art_data_url = Some(sample_art_svg_data_url());
    svg_art.watermark_data_url = Some(sample_art_svg_data_url());
    let svg_art_svg = render_svg(&svg_art, None, None).unwrap();
    assert!(svg_art_svg.contains("data:image/svg+xml;base64,"));
    let svg_art_png = render_png(&svg_art, None, None).unwrap();
    assert_eq!(png_dimensions(&svg_art_png), Some((745, 1040)));

    // Compressed PNG (dynamic Huffman) payload decodes and composites.
    let compressed_url = format!("data:image/png;base64,{COMPRESSED_PNG_B64}");
    let mut compressed = base.clone();
    compressed.art_data_url = Some(compressed_url.clone());
    compressed.validate().unwrap();
    let png = render_png(&compressed, None, None).unwrap();
    assert_eq!(png_dimensions(&png), Some((745, 1040)));
    assert_ne!(png, base_png);
    assert!(render_svg(&compressed, None, None).unwrap().contains(COMPRESSED_PNG_B64));
    // Remote image URLs are refused.
    let mut remote = base.clone();
    remote.art_data_url = Some("https://example.com/a.png".into());
    assert_eq!(err_code(remote.validate()), "bad_art_image");
}

#[test]
fn p36_compressed_png_decoder_and_codec_roundtrip() {
    let bytes = b64_decode(COMPRESSED_PNG_B64).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let img = decode_png_to_rgba(&bytes).unwrap();
    assert_eq!((img.w, img.h), (8, 8));
    let px = |x: usize, y: usize| {
        let o = (y * 8 + x) * 4;
        [img.rgba[o], img.rgba[o + 1], img.rgba[o + 2], img.rgba[o + 3]]
    };
    assert_eq!(px(0, 0), [0, 0, 128, 255]);
    assert_eq!(px(1, 0), [30, 0, 128, 255]);
    assert_eq!(px(0, 1), [0, 30, 128, 255]);
    assert!(decode_png_to_rgba(b"not a png").is_err());

    // Stored-block PNG encode -> decode roundtrip for RGB and RGBA.
    let rgb = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
    let png = encode_png_rgb(2, 2, &rgb);
    assert_eq!(png_dimensions(&png), Some((2, 2)));
    let dec = decode_png_to_rgba(&png).unwrap();
    assert_eq!((dec.w, dec.h), (2, 2));
    assert_eq!(&dec.rgba[..4], &[255, 0, 0, 255]);
    assert_eq!(&dec.rgba[8..12], &[0, 0, 255, 255]);

    let rgba = vec![10, 20, 30, 255, 40, 50, 60, 128];
    let png = encode_png_rgba(2, 1, &rgba);
    let dec = decode_png_to_rgba(&png).unwrap();
    assert_eq!(&dec.rgba[4..8], &[40, 50, 60, 128]);

    // zlib stored streaming roundtrip across > 65535 bytes.
    let data: Vec<u8> = (0..140_000).map(|i| (i % 251) as u8).collect();
    let z = zlib_store(&data);
    assert_eq!(zlib_inflate(&z).unwrap(), data);
    assert!(zlib_inflate(&[0, 0]).is_err());

    // Base64 roundtrip.
    let raw = b"hello cardconjurer \x00\xff";
    assert_eq!(b64_decode(&b64_encode(raw)).unwrap(), raw);
    assert!(b64_decode("a").is_err());
}

#[test]
fn p36_templates_fonts_and_preview_assets() {
    let templates = fixture_templates().unwrap();
    let base = card("Aether Test Subject");
    let default_svg = render_svg(&base, None, None).unwrap();
    let mut tpl = templates
        .iter()
        .find(|t| t.id == "borderless-wide-art")
        .unwrap()
        .clone();
    tpl.id = "custom-test".into();
    tpl.built_in = false;
    tpl.title_y = Some(44);
    tpl.art_box = Some(crate::Rect {
        x: 60,
        y: 160,
        w: 600,
        h: 260,
    });
    tpl.text_box = Some(crate::Rect {
        x: 60,
        y: 440,
        w: 600,
        h: 430,
    });
    tpl.accent = Some("#336699".into());
    tpl.font = Some("port-serif".into());
    tpl.validate().unwrap();
    let svg = render_svg(&base, Some(&tpl), None).unwrap();
    assert!(svg.contains("data-template=\"custom-test\""));
    assert!(svg.contains("data-font=\"port-serif\""));
    assert!(svg.contains("x=\"60\" y=\"160\" width=\"600\" height=\"260\""));
    assert_ne!(svg, default_svg);
    let png = render_png(&base, Some(&tpl), None).unwrap();
    assert_eq!(png_dimensions(&png), Some((745, 1040)));
    assert_ne!(png, render_png(&base, None, None).unwrap());

    // Font asset switching changes output and preview asset is served standalone.
    let suffix = resolve_font(Some("port-serif")).unwrap();
    assert_eq!(suffix.advance, 9);
    let serif_svg = render_svg(&base, None, Some(&suffix)).unwrap();
    assert!(serif_svg.contains("data-font=\"port-serif\""));
    assert_ne!(serif_svg, default_svg);
    assert_eq!(err_code(resolve_font(Some("missing"))), "font_not_found");
    let preview = crate::render::font_preview_svg(&suffix);
    assert!(preview.contains("data-font=\"port-serif\""));
    assert!(preview.contains("advance=9"));
    assert!(preview.contains("glyphs=95"));
    assert_eq!(crate::render::font_glyph_count(), 95);
    let sans_preview = crate::render::font_preview_svg(&resolve_font(Some("port-sans")).unwrap());
    assert_ne!(preview, sans_preview);

    // Template validation refuses bad geometry.
    for bad in [
        {
            let mut t = tpl.clone();
            t.frame_style = "weird".into();
            t
        },
        {
            let mut t = tpl.clone();
            t.border = "pink".into();
            t
        },
        {
            let mut t = tpl.clone();
            t.art_box = Some(crate::Rect {
                x: 700,
                y: 0,
                w: 100,
                h: 100,
            });
            t
        },
    ] {
        assert_eq!(err_code(bad.validate()), "bad_template");
    }
    let mut bad_accent = tpl.clone();
    bad_accent.accent = Some("nope".into());
    assert_eq!(err_code(bad_accent.validate()), "bad_colour");
}

#[test]
fn p36_pdf_single_and_sheet_layout() {
    let img = render_png_image(&card("Aether Test Subject"), None, None).unwrap();
    let single = single_card_pdf(&[img]).unwrap();
    assert!(is_valid_pdf(&single));
    assert!(single.starts_with(b"%PDF-1.4"));
    let single_text = String::from_utf8_lossy(&single);
    assert!(single_text.contains("/Count 1"));
    assert!(single_text.contains("/Subtype /Image"));
    assert!(single_text.contains("/MediaBox [0 0 595 842]"));
    assert!(single_text.contains("63 x 88 mm"));
    assert_eq!(page_count(1), 1);
    assert_eq!(page_count(9), 1);
    assert_eq!(page_count(10), 2);
    assert_eq!(CARDS_PER_PAGE, 9);

    let small = |seed: u8| RgbImage {
        w: 4,
        h: 4,
        rgb: vec![seed; 4 * 4 * 3],
    };
    let nine: Vec<RgbImage> = (0..9).map(|i| small(i * 10)).collect();
    let sheet = sheet_pdf(&nine).unwrap();
    assert!(is_valid_pdf(&sheet));
    let text = String::from_utf8_lossy(&sheet);
    assert!(text.contains("/Count 1"));
    assert_eq!(text.matches("/Subtype /Image").count(), 9);
    assert!(text.contains("page 1 - cut on the outlines"));

    let ten: Vec<RgbImage> = (0..10).map(|i| small(i * 10)).collect();
    let sheet2 = sheet_pdf(&ten).unwrap();
    assert!(is_valid_pdf(&sheet2));
    let text2 = String::from_utf8_lossy(&sheet2);
    assert!(text2.contains("/Count 2"));
    assert_eq!(text2.matches("/Subtype /Image").count(), 10);
    assert!(text2.contains("page 2 - cut on the outlines"));

    assert_eq!(err_code(sheet_pdf(&[])), "empty_sheet");
    assert_eq!(err_code(single_card_pdf(&[])), "empty_sheet");
}

#[test]
fn p36_store_seed_crud_search_and_persistence() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let app = App::open(&data).unwrap();
    assert_eq!(app.cards_count().unwrap(), 14);
    assert_eq!(app.templates_count().unwrap(), 6);
    let mode_dir = std::fs::metadata(&data).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode_dir, 0o700);
    let mode_db = std::fs::metadata(data.join("port.sqlite3"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode_db, 0o600);
    let prov = app.provenance_value().unwrap();
    let prov_text = serde_json::to_string(&prov).unwrap();
    for h in [
        sha256_hex(crate::FIXTURE_CARDS.as_bytes()),
        sha256_hex(crate::FIXTURE_TEMPLATES.as_bytes()),
        sha256_hex(crate::FIXTURE_FONTS.as_bytes()),
    ] {
        assert!(prov_text.contains(&h), "provenance missing {h}");
    }
    let prov_lines_before = app.provenance_entries().unwrap().len();
    drop(app);
    let mut app = App::open(&data).unwrap();
    assert_eq!(app.cards_count().unwrap(), 14);
    assert_eq!(app.provenance_entries().unwrap().len(), prov_lines_before);

    let status = app.status_value().unwrap();
    assert_eq!(status["port"], "p36-cardconjurer");
    assert_eq!(status["source_policy"]["js_runtime"], false);
    assert_eq!(status["source_policy"]["network"], false);
    assert_eq!(status["source_policy"]["upstream_code_copied"], false);
    assert_eq!(status["source_policy"]["wotc_mana_art_copied"], false);
    assert_eq!(status["fonts"], 2);
    assert!(status["mana_symbols"].as_u64().unwrap() > 40);

    let mut spec = card("Aether Test Subject");
    spec.name = "Test Hero".into();
    let rec = app.create_card(&spec).unwrap();
    assert_eq!(rec.id, 15);
    assert_eq!(rec.slug, "test-hero");
    assert_eq!(rec.name, "Test Hero");
    assert!(app.get_card("15").unwrap().is_some());
    assert!(app.get_card("test-hero").unwrap().is_some());
    assert!(app.get_card("Test Hero").unwrap().is_some());

    let (total, page) = app
        .list_cards(&CardQuery {
            q: Some("hero".into()),
            limit: Some(10),
            offset: Some(0),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(page[0].slug, "test-hero");

    let mut spec2 = spec.clone();
    spec2.name = "Test Hero Renamed".into();
    spec2.frame_style = "modern".into();
    spec2.border = "gold".into();
    let upd = app.update_card("test-hero", &spec2).unwrap().unwrap();
    assert_eq!(upd.id, 15);
    assert_eq!(upd.slug, "test-hero");
    assert_eq!(upd.name, "Test Hero Renamed");
    assert!(app.update_card("missing", &spec).unwrap().is_none());

    let (total, filtered) = app
        .list_cards(&CardQuery {
            style: Some("modern".into()),
            border: Some("gold".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(filtered[0].slug, "test-hero");
    let page = app
        .list_cards(&CardQuery {
            limit: Some(2),
            offset: Some(2),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.0, 15);
    assert_eq!(page.1.len(), 2);
    assert_eq!(page.1[0].id, 3);
    assert_eq!(
        err_code(app.list_cards(&CardQuery {
            limit: Some(-1),
            ..Default::default()
        })),
        "bad_query"
    );

    // Duplicate name gets a unique slug suffix.
    let mut dup = card("Aether Test Subject");
    dup.name = "Test Hero Renamed".into();
    let dup_rec = app.create_card(&dup).unwrap();
    assert_eq!(dup_rec.slug, "test-hero-renamed");
    assert_eq!(app.cards_count().unwrap(), 16);
    assert!(app.delete_card("test-hero-renamed").unwrap());
    assert!(!app.delete_card("test-hero-renamed").unwrap());
    assert!(app.delete_card("15").unwrap());
    assert!(app.get_card("15").unwrap().is_none());
}

#[test]
fn p36_store_templates_crud_and_builtin_protection() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(&dir.path().join("data")).unwrap();
    let list = app.list_templates().unwrap();
    assert_eq!(list.len(), 6);
    assert!(list.iter().all(|t| t.built_in));

    let mut input = crate::Template {
        id: String::new(),
        name: "My Custom Layout".into(),
        frame_style: "modern".into(),
        border: "gold".into(),
        description: "custom".into(),
        frame: Some("creature".into()),
        title_y: Some(34),
        art_box: Some(crate::Rect {
            x: 40,
            y: 140,
            w: 660,
            h: 300,
        }),
        text_box: Some(crate::Rect {
            x: 40,
            y: 460,
            w: 660,
            h: 430,
        }),
        accent: Some("#aa7733".into()),
        font: Some("port-serif".into()),
        built_in: true,
    };
    let created = app.create_template(&input).unwrap();
    assert_eq!(created.id, "my-custom-layout");
    assert_eq!(created.built_in, false);
    assert_eq!(app.templates_count().unwrap(), 7);
    assert_eq!(
        err_code(app.create_template(&input)),
        "template_exists"
    );

    input.name = "Renamed Layout".into();
    input.title_y = Some(40);
    let updated = app
        .update_template("my-custom-layout", &input)
        .unwrap()
        .unwrap();
    assert_eq!(updated.id, "my-custom-layout");
    assert_eq!(updated.name, "Renamed Layout");
    assert_eq!(updated.title_y, Some(40));
    assert!(app.update_template("missing", &input).unwrap().is_none());
    assert_eq!(
        err_code(app.update_template("gold-showcase", &input)),
        "builtin_template_read_only"
    );
    assert_eq!(
        err_code(app.delete_template("gold-showcase")),
        "builtin_template_read_only"
    );
    assert!(app.delete_template("my-custom-layout").unwrap());
    assert!(!app.delete_template("my-custom-layout").unwrap());
    assert_eq!(app.templates_count().unwrap(), 6);

    let mut bad = input.clone();
    bad.id = "Bad ID".into();
    assert_eq!(err_code(app.create_template(&bad)), "bad_template");
}

#[test]
fn p36_store_import_export_roundtrip_and_errors() {
    let dir1 = tempfile::tempdir().unwrap();
    let mut app = App::open(&dir1.path().join("data")).unwrap();
    let mut custom = card("Aether Test Subject");
    custom.name = "Imported Hero".into();
    custom.watermark = Some("PORT".into());
    app.create_card(&custom).unwrap();
    let mut tpl = app.get_template("gold-showcase").unwrap().unwrap();
    tpl.id = "imported-layout".into();
    tpl.name = "Imported Layout".into();
    tpl.built_in = false;
    tpl.title_y = Some(42);
    app.create_template(&tpl).unwrap();
    let state = app.export_state().unwrap();
    assert_eq!(state["schema"], STATE_SCHEMA);
    assert_eq!(state["card_count"], 15);
    assert_eq!(state["template_count"], 7);
    let state_text = serde_json::to_string(&state).unwrap();

    let dir2 = tempfile::tempdir().unwrap();
    let mut app2 = App::open(&dir2.path().join("data")).unwrap();
    let summary = app2.import_payload(&state_text, "test:state").unwrap();
    assert_eq!(summary["card_inserted"], 1);
    assert_eq!(summary["card_updated"], 14);
    assert_eq!(summary["template_inserted"], 1);
    assert_eq!(summary["template_updated"], 0);
    assert_eq!(summary["skipped"], 6);
    assert_eq!(summary["provenance_recorded"], true);
    assert_eq!(summary["sha256"].as_str().unwrap(), sha256_hex(state_text.as_bytes()));
    assert_eq!(app2.cards_count().unwrap(), 15);
    assert_eq!(app2.templates_count().unwrap(), 7);
    assert!(app2.get_card("imported-hero").unwrap().is_some());
    assert!(app2.get_template("imported-layout").unwrap().is_some());
    assert!(app2.get_card("imported-hero").unwrap().unwrap().spec.watermark == Some("PORT".into()));
    assert_eq!(app2.imports_count().unwrap(), 1);
    let prov = app2.provenance_value().unwrap();
    assert!(serde_json::to_string(&prov).unwrap().contains("test:state"));

    // A second import updates without inserting duplicates.
    let summary2 = app2.import_payload(&state_text, "test:state-2").unwrap();
    assert_eq!(summary2["card_inserted"], 0);
    assert_eq!(summary2["card_updated"], 15);
    assert_eq!(summary2["template_inserted"], 0);
    assert_eq!(summary2["template_updated"], 1);
    assert_eq!(app2.cards_count().unwrap(), 15);

    // Single spec and array shapes.
    let dir3 = tempfile::tempdir().unwrap();
    let mut app3 = App::open(&dir3.path().join("data")).unwrap();
    let single = app3
        .import_payload(&format!("{{\"spec\": {}}}", serde_json::to_string(&custom).unwrap()), "test:single")
        .unwrap();
    assert_eq!(single["card_updated"], 0);
    assert_eq!(single["card_inserted"], 1);
    assert!(app3.get_card("imported-hero").unwrap().is_some());
    let mut arr_spec = custom.clone();
    arr_spec.name = "Array Hero".into();
    let arr = app3
        .import_payload(&serde_json::to_string(&vec![arr_spec.clone()]).unwrap(), "test:array")
        .unwrap();
    assert_eq!(arr["card_inserted"], 1);
    assert!(app3.get_card("array-hero").unwrap().is_some());
    let again = app3
        .import_payload(&serde_json::to_string(&vec![arr_spec.clone()]).unwrap(), "test:array")
        .unwrap();
    assert_eq!(again["card_inserted"], 0);
    assert_eq!(again["card_updated"], 1);
    assert_eq!(app3.cards_count().unwrap(), 16);

    // Errors are named and atomic (no partial write).
    for (payload, code) in [
        ("not json", "bad_request"),
        ("{\"foo\": 1}", "bad_request"),
        ("17", "bad_request"),
        (
            &format!("[{}, {{}}]", serde_json::to_string(&arr_spec).unwrap()),
            "bad_request",
        ),
    ] {
        let before = app3.cards_count().unwrap();
        assert_eq!(err_code(app3.import_payload(payload, "test:bad")), code);
        assert_eq!(app3.cards_count().unwrap(), before);
    }
    let before = app3.templates_count().unwrap();
    let bad_tpl = serde_json::to_string(&serde_json::json!({
        "cards": [],
        "templates": [{"id": "x", "name": "X", "frame_style": "nope", "border": "black"}]
    }))
    .unwrap();
    assert_eq!(err_code(app3.import_payload(&bad_tpl, "test:bad-tpl")), "bad_request");
    assert_eq!(app3.templates_count().unwrap(), before);
}

#[test]
fn p36_app_render_cards_and_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(&dir.path().join("data")).unwrap();
    let cat = app.get_card("Aether Test Subject").unwrap().unwrap();

    let (rec, mime, svg) = app.render_card(&cat.id.to_string(), "svg", None).unwrap();
    assert_eq!(rec.id, cat.id);
    assert_eq!(mime, "image/svg+xml");
    assert_eq!(svg, render_svg(&cat.spec, None, None).unwrap().into_bytes());

    let (_, mime, png) = app.render_card("aether-test-subject", "png", None).unwrap();
    assert_eq!(mime, "image/png");
    assert_eq!(png_dimensions(&png), Some((745, 1040)));
    assert_eq!(sha256_hex(&png), sha256_hex(&render_png(&cat.spec, None, None).unwrap()));

    let (_, mime, pdf) = app.render_card(&cat.id.to_string(), "pdf", None).unwrap();
    assert_eq!(mime, "application/pdf");
    assert!(is_valid_pdf(&pdf));

    // Built-in template override and font override.
    let (_, _, tpl_png) = app
        .render_card(&cat.id.to_string(), "png", Some("port-serif"))
        .unwrap();
    assert_ne!(tpl_png, png);
    let (mime2, svg2) = app
        .render_spec(&cat.spec, "svg", Some("borderless-wide-art"), None)
        .unwrap();
    assert_eq!(mime2, "image/svg+xml");
    assert!(String::from_utf8_lossy(&svg2).contains("data-template=\"borderless-wide-art\""));

    // Custom template is resolved from the database for a card referencing it.
    let mut custom_tpl = app.get_template("gold-showcase").unwrap().unwrap();
    custom_tpl.id = "card-layout".into();
    custom_tpl.name = "Card Layout".into();
    custom_tpl.built_in = false;
    app.create_template(&custom_tpl).unwrap();
    let mut spec = card("Aether Test Subject");
    spec.name = "Templated Hero".into();
    spec.template = Some("card-layout".into());
    let created = app.create_card(&spec).unwrap();
    let (_, _, png_tpl) = app.render_card(&created.slug, "png", None).unwrap();
    assert_eq!(png_dimensions(&png_tpl), Some((745, 1040)));
    let (_, _, svg_tpl) = app.render_card(&created.slug, "svg", None).unwrap();
    assert!(String::from_utf8_lossy(&svg_tpl).contains("data-template=\"card-layout\""));

    // Errors.
    assert_eq!(err_code(app.render_card("nope", "png", None)), "not_found");
    assert_eq!(
        err_code(app.render_spec(&cat.spec, "jpeg", None, None)),
        "bad_format"
    );
    assert_eq!(
        err_code(app.render_spec(&cat.spec, "png", Some("no-template"), None)),
        "template_not_found"
    );
    assert_eq!(
        err_code(app.render_spec(&cat.spec, "png", None, Some("no-font"))),
        "font_not_found"
    );
    let mut bad = cat.spec.clone();
    bad.name = "".into();
    assert_eq!(err_code(app.render_spec(&bad, "svg", None, None)), "missing_name");

    // Sheet by ids and specs.
    let sheet = app
        .sheet_pdf_for_ids(&["1".into(), "2".into()], None, None)
        .unwrap();
    assert!(is_valid_pdf(&sheet));
    let text = String::from_utf8_lossy(&sheet);
    assert!(text.contains("/Count 1"));
    assert_eq!(text.matches("/Subtype /Image").count(), 2);
    let specs = vec![cat.spec.clone(), card("Construct Token")];
    let sheet2 = app.sheet_pdf_for_specs(&specs, None, None).unwrap();
    assert!(is_valid_pdf(&sheet2));
    assert_eq!(err_code(app.sheet_pdf_for_ids(&[], None, None)), "empty_sheet");
    assert_eq!(
        err_code(app.sheet_pdf_for_ids(&["missing".into()], None, None)),
        "not_found"
    );
}
