use super::*;
use crate::core::{
    cardkingdom, cardmarket, card_text_sort, group_cards, language_code, natural_cmp,
    parse_text_line, price_color, price_symbol, relative_folder, scryfall_language, theme_label, theme_key,
    theme_scheme, theme_tokens, LANGUAGES, METADATA_SCHEMA, THEME_FALLBACK, THEME_LIST,
};
use std::path::Path;

fn temp_store() -> (tempfile::TempDir, Connection, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let conn = open_db(&dir, &[MIGRATION]).unwrap();
    (tmp, conn, dir)
}

fn seeded_store_with_fixture() -> (tempfile::TempDir, Connection, PathBuf, PathBuf, MetadataDoc) {
    let (tmp, conn, dir) = temp_store();
    seed_if_empty(&conn, &dir).unwrap();
    let coll = dir.join("collection");
    materialize_fixture(&conn, &dir, &coll).unwrap();
    let doc = load_metadata(&conn).unwrap();
    (tmp, conn, dir, coll, doc)
}

fn base_card(edition: &str, number: &str, language: &str, foil: bool, folder: &str) -> Card {
    Card {
        name: String::new(),
        edition: edition.into(),
        number: number.into(),
        language: language.into(),
        foil,
        collection: String::new(),
        folder: folder.into(),
        file: String::new(),
        mtime: 0,
        fsurl: String::new(),
        metadata: json!({}),
    }
}

#[test]
fn p23_filename_convention_and_identifier() {
    let parsed = parse_filename("Sol Ring [c21.263.en].jpg").unwrap();
    assert_eq!(parsed.name, "Sol Ring");
    assert_eq!(parsed.edition, "c21");
    assert_eq!(parsed.number, "263");
    assert_eq!(parsed.language, "en");
    assert!(!parsed.foil);
    let foil = parse_filename("[eld.60.en.f].jpg").unwrap();
    assert_eq!(foil.name, "Unknown");
    assert!(foil.foil);
    let slash = parse_filename("Wear | Tear [m21.10.en].jpg").unwrap();
    assert_eq!(slash.name, "Wear / Tear");
    assert!(parse_filename("Broken [C21].jpg").is_none());
    assert!(parse_filename("notes.txt").is_none());
    assert!(parse_filename("[..en].jpg").is_none());

    let card = base_card("c21", "263", "en", false, ".");
    assert_eq!(card_identifier(&card), "c21.263.en");
    let mut foil_card = card.clone();
    foil_card.foil = true;
    assert_eq!(card_identifier(&foil_card), "c21.263.en.f");
}

#[test]
fn p23_scan_sample_collection_folders_no_manifests() {
    let (_tmp, conn, dir, coll, doc) = seeded_store_with_fixture();
    let mut collection = scan_collection(&coll).unwrap();
    let settings = Settings::default();
    apply_metadata(&mut collection, &doc, &settings);

    assert_eq!(collection.keys().map(String::as_str).collect::<Vec<_>>(),
               vec![".", "Binder", "Binder/Foil", "Binder/Trade", "Sideboard"]);
    assert_eq!(collection_cards(&collection).len(), 7);
    assert!(collection.values().flatten().all(|c| !c.folder.contains(".hidden") && !c.fsurl.contains("/.hidden/")));
    assert_eq!(collection["."].len(), 2);
    assert!(collection["."].iter().all(|c| c.edition == "c21" && c.number == "263"));
    let de = collection["Binder"].iter().find(|c| c.language == "de").unwrap();
    assert_eq!(de.name, "Kultivieren");
    assert_eq!(de.metadata["price"], 0.2);
    let foil = &collection["Binder/Foil"][0];
    assert!(foil.foil);
    assert_eq!(foil.name, "Opt");
    assert_eq!(card_identifier(foil), "eld.60.en.f");

    for card in collection_cards(&collection) {
        assert!(Path::new(&card.fsurl).is_file());
        let sibling_manifest = Path::new(&card.fsurl).with_extension("json");
        assert!(!sibling_manifest.exists(), "unexpected per-card manifest {}", sibling_manifest.display());
    }
    let _ = (conn, dir);
}

#[test]
fn p23_next_card_filename_duplicate_suffix_and_collection_root() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let card = base_card("c21", "263", "en", false, "Binder");
    let (name1, path1) = next_card_filename(root, "Binder", &card, None).unwrap();
    assert_eq!(name1, "[c21.263.en](1).jpg");
    assert!(path1.ends_with("Binder/[c21.263.en](1).jpg"));
    fs::create_dir_all(root.join("Binder")).unwrap();
    fs::write(&path1, b"x").unwrap();
    let (name2, _path2) = next_card_filename(root, "Binder", &card, None).unwrap();
    assert_eq!(name2, "[c21.263.en](2).jpg");
    let (same_name, _) = next_card_filename(root, "Binder", &card, Some(&path1)).unwrap();
    assert_eq!(same_name, name1);
}

#[test]
fn p23_add_card_writes_canonical_file_and_updates_metadata() {
    let (_tmp, conn, dir, coll, doc) = seeded_store_with_fixture();
    let settings = Settings::default();
    let mut card = base_card("eld", "331", "en", false, "Binder/Trade");
    write_card_file(&dir, &coll, &mut card, &doc, &settings, false, false, None, None).unwrap();
    assert_eq!(card.name, "Arcane Signet");
    assert_eq!(card.file, "[eld.331.en](1).jpg");
    assert!(Path::new(&card.fsurl).is_file());
    let bytes = fs::read(&card.fsurl).unwrap();
    assert!(is_jpeg(&bytes));
    assert_eq!(bytes, BACKSIDE.to_vec());
    assert_eq!(card.metadata["price"], 0.45);

    let explicit = fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/images/sol-ring.jpg")).unwrap();
    let mut foil = base_card("c21", "263", "en", true, ".");
    write_card_file(&dir, &coll, &mut foil, &doc, &settings, false, false, Some(&explicit), None).unwrap();
    assert_eq!(foil.file, "[c21.263.en.f](1).jpg");
    assert_eq!(fs::read(&foil.fsurl).unwrap(), explicit);
    let original = coll.join("[c21.263.en].jpg");
    let original_bytes = fs::read(&original).unwrap();
    let mut existing = base_card("c21", "263", "en", false, ".");
    existing.fsurl = original.display().to_string();
    write_card_file(&dir, &coll, &mut existing, &doc, &settings, true, false, None, None).unwrap();
    assert_eq!(existing.file, "[c21.263.en](1).jpg");
    assert!(!original.exists());
    assert_eq!(fs::read(&existing.fsurl).unwrap(), original_bytes);

    let mut bad = base_card("c21", "263", "en", false, "../outside");
    assert!(write_card_file(&dir, &coll, &mut bad, &doc, &settings, false, false, None, None).is_err());
    let mut bad_img = base_card("c21", "263", "en", false, ".");
    assert!(write_card_file(&dir, &coll, &mut bad_img, &doc, &settings, false, false, Some(b"not jpeg"), None)
        .unwrap_err().to_string().contains("not a JPEG"));
    let _ = conn;
}

#[test]
fn p23_update_card_renames_preserves_image_and_noop_is_stable() {
    let (_tmp, _conn, dir, coll, doc) = seeded_store_with_fixture();
    let settings = Settings::default();
    let explicit = fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/images/sol-ring.jpg")).unwrap();
    let mut card = base_card("c21", "263", "en", false, "Binder");
    write_card_file(&dir, &coll, &mut card, &doc, &settings, false, false, Some(&explicit), None).unwrap();
    let old_fsurl = card.fsurl.clone();
    assert_eq!(card.file, "[c21.263.en](1).jpg");

    let same = update_card_file(&dir, &coll, Path::new(&old_fsurl), "c21", "263", "en", false, "Binder", &doc, &settings).unwrap();
    assert_eq!(same.fsurl, old_fsurl, "no-op update must not rename the card");
    assert!(Path::new(&old_fsurl).is_file());

    let updated = update_card_file(&dir, &coll, Path::new(&old_fsurl), "eld", "331", "de", true, "Binder/Trade", &doc, &settings).unwrap();
    assert_eq!(updated.edition, "eld");
    assert_eq!(updated.number, "331");
    assert_eq!(updated.language, "de");
    assert!(updated.foil);
    assert_eq!(updated.folder, "Binder/Trade");
    assert_eq!(updated.file, "[eld.331.de.f](1).jpg");
    assert!(!Path::new(&old_fsurl).exists(), "old file should be renamed away");
    assert_eq!(fs::read(&updated.fsurl).unwrap(), explicit, "update must preserve image bytes");
    assert_eq!(updated.name, "Arcane Signet");
    assert!(update_card_file(&dir, &coll, Path::new(&updated.fsurl), "eld", "331", "de", true, "../escape", &doc, &settings).is_err());
    assert!(update_card_file(&dir, &coll, Path::new(&old_fsurl), "eld", "331", "de", true, "Binder/Trade", &doc, &settings)
        .unwrap_err().to_string().contains("not_found"));
}

#[test]
fn p23_duplicates_identifier_and_printing_groups() {
    let (_tmp, _conn, _dir, coll, doc) = seeded_store_with_fixture();
    let settings = Settings::default();
    let mut collection = scan_collection(&coll).unwrap();
    apply_metadata(&mut collection, &doc, &settings);
    let value = duplicates_value(&collection);
    assert_eq!(value["total_cards"], 7);
    assert_eq!(value["duplicate_groups"], 1);
    assert_eq!(value["groups"][0]["identifier"], "c21.263.en");
    assert_eq!(value["groups"][0]["count"], 2);
    assert_eq!(value["duplicate_printings"], 2);
    let printings = value["printings"].as_array().unwrap();
    assert_eq!(printings[0]["printing"], "c21.263");
    assert_eq!(printings[1]["printing"], "m21.176");
    assert_eq!(printings[1]["count"], 2);
}

#[test]
fn p23_move_preserves_bytes_and_renames_to_canonical_path() {
    let (_tmp, _conn, dir, coll, doc) = seeded_store_with_fixture();
    let settings = Settings::default();
    let old = coll.join("Binder/[m21.176.en].jpg");
    let old_bytes = fs::read(&old).unwrap();
    let moved = move_card_file(&dir, &coll, &old, "Binder/Trade", &doc, &settings).unwrap();
    assert_eq!(moved.folder, "Binder/Trade");
    assert_eq!(moved.edition, "m21");
    assert_eq!(moved.number, "176");
    assert_eq!(moved.language, "en");
    assert_eq!(moved.name, "Cultivate");
    assert_eq!(moved.file, "[m21.176.en](1).jpg");
    assert!(moved.fsurl.ends_with("Binder/Trade/[m21.176.en](1).jpg"));
    assert!(!old.exists());
    assert_eq!(fs::read(&moved.fsurl).unwrap(), old_bytes);
    let old2 = coll.join("Binder/[m21.176.de].jpg");
    let moved2 = move_card_file(&dir, &coll, &old2, "Binder/Trade", &doc, &settings).unwrap();
    assert_eq!(moved2.file, "[m21.176.de](1).jpg");
    assert!(move_card_file(&dir, &coll, Path::new("/no/such/file.jpg"), "Binder", &doc, &settings).is_err());
    assert!(move_card_file(&dir, &coll, Path::new(&moved.fsurl), "../escape", &doc, &settings).is_err());
}

#[test]
fn p23_delete_card_file_reports_presence() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("[c21.263.en].jpg");
    fs::write(&path, BACKSIDE).unwrap();
    assert!(delete_card_file(&path).unwrap());
    assert!(!path.exists());
    assert!(!delete_card_file(&path).unwrap());
}

#[test]
fn p23_metadata_locale_and_price_resolution() {
    let doc = parse_metadata_doc(FIXTURE_METADATA).unwrap();
    assert_eq!(doc.schema, METADATA_SCHEMA);
    assert_eq!(doc.sets.len(), 5);
    assert_eq!(doc.total_cards(), 7);

    let mut sol_en = base_card("C21", "263", "English", false, ".");
    let meta = doc.query(&mut sol_en, "eur");
    assert_eq!(sol_en.name, "Sol Ring");
    assert_eq!(sol_en.edition, "c21");
    assert_eq!(sol_en.language, "en");
    assert_eq!(meta["price"], 1.1);
    assert_eq!(meta["locales"]["en"]["text"], "{T}: Add {C}{C}.");
    assert_eq!(meta["locales"]["de"]["name"], "Sol-Ring");

    let mut sol_usd = base_card("c21", "263", "en", true, ".");
    let meta_usd = doc.query(&mut sol_usd, "usd");
    assert_eq!(meta_usd["price"], 2.5);
    let mut sol_eur_foil = sol_usd.clone();
    let meta_eur_foil = doc.query(&mut sol_eur_foil, "eur");
    assert_eq!(meta_eur_foil["price"], 2.2);

    let mut cultivate_de = base_card("m21", "176", "de", false, ".");
    let meta_de = doc.query(&mut cultivate_de, "eur");
    assert_eq!(cultivate_de.name, "Kultivieren");
    assert_eq!(meta_de["price"], 0.2);
    assert_eq!(meta_de["locales"]["de"]["type"], "Hexerei");

    assert_eq!(card_price(&[1.25, 2.5, 1.1, 2.2], false, "eur"), 1.1);
    assert_eq!(card_price(&[1.25, 2.5, 1.1, 2.2], false, "usd"), 1.25);
    assert_eq!(card_price(&[0.0, 0.0, 0.0, 0.0], false, "eur"), 0.0);
    assert_eq!(card_price(&[5.0, 0.0, 0.0, 0.0], false, "eur"), 5.0);
    assert_eq!(card_price(&[0.0, 0.0, 0.0, 2.0], true, "usd"), 2.0);
    assert_eq!(cardkingdom(&[1.0, 2.0, 3.0, 4.0], true), 2.0);
    assert_eq!(cardmarket(&[1.0, 2.0, 3.0, 4.0], false), 3.0);
    assert_eq!(price_symbol("usd"), "$");
    assert_eq!(price_symbol("eur"), "€");
    assert_eq!(price_color(10.0), Some("#f22"));
    assert_eq!(price_color(9.99), Some("#f62"));
    assert_eq!(price_color(1.0), Some("#fa2"));
    assert_eq!(price_color(0.99), None);

    let mut unknown = base_card("xxx", "1", "en", false, ".");
    unknown.name = "Unknown".into();
    assert_eq!(doc.query(&mut unknown, "eur"), json!({}));
}

#[test]
fn p23_metadata_sets_printings_search_and_import_validation() {
    let doc = parse_metadata_doc(FIXTURE_METADATA).unwrap();
    let sets = doc.sets_list();
    assert_eq!(sets.len(), 5);
    assert_eq!(sets[0]["edition"], "C21");
    assert_eq!(sets[0]["name"], "Commander 2021");
    assert_eq!(sets[0]["count"], 1);
    let c21 = doc.set_cards("c21");
    assert_eq!(c21.len(), 1);
    assert_eq!(c21[0]["number"], "263");
    let m21 = doc.set_cards("M21");
    assert_eq!(m21.iter().map(|c| c["number"].as_str().unwrap()).collect::<Vec<_>>(), vec!["168", "176"]);

    assert_eq!(doc.search("kultivieren", 10)[0]["name"], "Cultivate");
    let set_hits = doc.search("eldraine", 10);
    assert_eq!(set_hits.len(), 2);
    assert!(doc.search("sol", 10).iter().any(|c| c["edition"] == "C21"));
    assert!(doc.search("", 10).is_empty());
    assert_eq!(doc.search("sol", 1).len(), 1);

    assert!(parse_metadata_value(&json!({})).is_err());
    assert!(parse_metadata_value(&json!({"data": {}})).is_err());
    assert!(parse_metadata_value(&json!({"data": {"C21": {}}})).is_err());
    assert!(parse_metadata_value(&json!({"data": {"C21": {"263": {"rarity": "rare"}}}})).is_err());
    assert!(parse_metadata_value(&json!({"data": {"C21": {"": {"name": "X"}}}})).is_err());
    assert!(parse_metadata_value(&json!({"data": {"C21": {"1": {"name": "X"}}}})).is_ok());

    let (_tmp, conn, dir) = temp_store();
    seed_if_empty(&conn, &dir).unwrap();
    let bare = r#"{"ZZZ":{"9":{"name":"Test Card","rarity":"rare","prices":[1.0,2.0,3.0,4.0]}}}"#;
    let imported = import_metadata_text(&conn, &dir, bare, "test:bare").unwrap();
    assert_eq!(imported["object"], "metadata_import");
    assert_eq!(imported["sets"], 1);
    assert_eq!(imported["cards"], 1);
    assert_eq!(imported["locales"], 0);
    let reloaded = load_metadata(&conn).unwrap();
    assert_eq!(reloaded.sets.len(), 5);
    assert!(reloaded.data.contains_key("ZZZ"));
    assert!(read_provenance(&dir).iter().any(|r| r["source"] == "test:bare"));
}

#[test]
fn p23_themes_settings_defaults_and_token_contract() {
    assert_eq!(THEME_LIST, ["rounded", "legacy", "glass", "cupertino", "oled"]);
    assert_eq!(theme_label("rounded"), "Default");
    assert_eq!(theme_label("legacy"), "Legacy");
    assert_eq!(theme_label("glass"), "Glass");
    assert_eq!(theme_label("cupertino"), "Cupertino");
    assert_eq!(theme_label("oled"), "OLED");
    assert_eq!(theme_key("bogus"), THEME_FALLBACK);
    assert_eq!(theme_scheme("glass"), "light");
    assert_eq!(theme_scheme("oled"), "dark");
    assert_eq!(theme_scheme("rounded"), "system");
    assert_eq!(resolve_theme_mode("glass", "dark", true), "light");
    assert_eq!(resolve_theme_mode("oled", "light", false), "dark");
    assert_eq!(resolve_theme_mode("rounded", "light", true), "light");
    assert_eq!(resolve_theme_mode("rounded", "dark", false), "dark");
    assert_eq!(resolve_theme_mode("legacy", "auto", true), "dark");
    assert_eq!(resolve_theme_mode("legacy", "auto", false), "light");
    for name in THEME_LIST {
        let tokens = theme_tokens(name, "dark");
        assert!(tokens.contains_key("--surface-page"));
        assert!(tokens.contains_key("--font-normal"));
        assert!(tokens.contains_key("--color-notify"));
        assert!(tokens.contains_key("--radius"));
    }
    assert_eq!(theme_tokens("legacy", "light")["--radius"], "0px");
    assert_eq!(theme_tokens("oled", "light")["--surface-page"], "#000000");

    let defaults = Settings::default();
    assert_eq!(defaults.path, "");
    assert_eq!(defaults.language, "de");
    assert_eq!(defaults.currency, "eur");
    assert_eq!(defaults.ui_language, "en");
    assert_eq!(defaults.theme, "rounded");
    assert_eq!(defaults.dark_mode, "auto");
    assert!(defaults.empty_folders);
    let parsed = Settings::from_json(&json!({"language":"en","currency":"usd","theme":"glass","darkMode":"dark","emptyFolders":false}));
    assert_eq!(parsed.language, "en");
    assert_eq!(parsed.currency, "usd");
    assert_eq!(parsed.theme, "glass");
    assert_eq!(parsed.dark_mode, "dark");
    assert!(!parsed.empty_folders);
    assert_eq!(Settings::from_json(&json!({})), Settings::default());
}

#[test]
fn p23_settings_update_rescan_and_embed_assets() {
    let (_tmp, conn, dir) = temp_store();
    seed_if_empty(&conn, &dir).unwrap();
    let (s, rescan) = update_settings(&conn, &json!({"language":"en"})).unwrap();
    assert_eq!(s.language, "en");
    assert!(rescan);
    let (s, rescan) = update_settings(&conn, &json!({"currency":"usd","theme":"oled","darkMode":"purple","emptyFolders":false})).unwrap();
    assert_eq!(s.currency, "usd");
    assert!(rescan);
    assert_eq!(s.theme, "oled");
    assert_eq!(s.dark_mode, "auto");
    assert!(!s.empty_folders);
    let (s, rescan) = update_settings(&conn, &json!({"theme":"glass","darkMode":"dark"})).unwrap();
    assert!(!rescan);
    assert_eq!(s.theme, "glass");
    assert_eq!(s.dark_mode, "dark");
    assert_eq!(read_settings(&conn).unwrap(), s);
    let value = settings_value(&s);
    assert_eq!(value["object"], "settings");
    assert_eq!(value["themeResolved"], "light");
    assert_eq!(value["themes"].as_array().unwrap().len(), 5);

    assert!(CrateAssets::get("index.html").is_some());
    assert!(CrateAssets::get("app.js").is_some());
    assert!(CrateAssets::get("style.css").is_some());
    let binding = CrateAssets::get("index.html").unwrap();
    let html = std::str::from_utf8(&binding.data).unwrap();
    assert!(html.contains("P23 macaco local port"));
    assert!(html.contains("<form"));
    assert!(html.contains("aria-label"));
    assert!(html.contains("theme"));
    assert!(html.contains("class=\"library\""));
    assert!(html.contains("id=\"grid\""));
    assert!(html.contains("id=\"filter-popover\""));
    assert!(html.contains("id=\"statistics-popover\""));
    assert!(html.contains("id=\"detail-panel\""));
    assert!(!html.contains("http://") && !html.contains("https://"));
    let js = CrateAssets::get("app.js").unwrap();
    let js = std::str::from_utf8(&js.data).unwrap();
    for needle in ["/api/collection/open", "/api/cards", "/api/search", "/api/cache/import", "/api/export", "/api/settings"] {
        assert!(js.contains(needle), "app.js must wire {needle}");
    }
    assert!(!js.contains("http://") && !js.contains("https://"));
    let css = CrateAssets::get("style.css").unwrap();
    let css = std::str::from_utf8(&css.data).unwrap();
    for needle in ["#5a5a5a", "overflow-x: auto", "@media", "focus-visible"] {
        assert!(css.contains(needle), "style.css must keep {needle}");
    }
    assert!(!css.contains("http://") && !css.contains("https://"));
}

#[test]
fn p23_text_import_macaco_manabox_deckstats() {
    let lines = import_text(FIXTURE_IMPORT_MACACO, ".");
    assert_eq!(lines.len(), 3);
    let folder_line = &lines[0];
    assert_eq!(folder_line.folder, "Binder");
    assert_eq!(folder_line.edition.as_deref(), Some("c21"));
    assert_eq!(folder_line.number.as_deref(), Some("263"));
    assert_eq!(folder_line.language.as_deref(), Some("en"));
    assert_eq!(folder_line.name.as_deref(), Some("Sol Ring"));
    let foil_line = &lines[2];
    assert_eq!(foil_line.edition.as_deref(), Some("eld"));
    assert_eq!(foil_line.number.as_deref(), Some("60"));
    assert!(foil_line.foil);

    let manabox = import_text(FIXTURE_IMPORT_MANABOX, "Inbox");
    assert_eq!(manabox.len(), 3);
    assert_eq!(manabox[0].name.as_deref(), Some("Sol Ring"));
    assert_eq!(manabox[0].edition.as_deref(), Some("c21"));
    assert_eq!(manabox[0].number.as_deref(), Some("263"));
    assert!(!manabox[0].foil);
    assert_eq!(manabox[1].name.as_deref(), Some("Sol Ring"));
    assert_eq!(manabox[2].edition.as_deref(), Some("eld"));
    assert!(manabox[2].foil);

    let deckstats = import_text(FIXTURE_IMPORT_DECKSTATS, ".");
    assert_eq!(deckstats.len(), 4);
    assert_eq!(deckstats[0].edition.as_deref(), Some("c21"));
    assert_eq!(deckstats[0].number.as_deref(), Some("263"));
    assert_eq!(deckstats[0].folder, ".");
    assert_eq!(deckstats[1].folder, ".");
    assert_eq!(deckstats[2].folder, "Sideboard");
    assert!(deckstats[2].foil);
    assert_eq!(deckstats[3].folder, "Maybeboard");
    assert_eq!(deckstats[3].name.as_deref(), Some("Cathar Commando"));

    let parsed = parse_text_line(r"Trade\: Binder: 2x Wear | Tear [m21.10.en]", "x").unwrap();
    assert_eq!(parsed.folder, "Trade: Binder");
    assert_eq!(parsed.name.as_deref(), Some("Wear | Tear"));
    assert!(parse_text_line("0x Opt [eld.60.en]", ".").is_none());
    assert!(parse_text_line("1 [BAD] NoHash", ".").is_none());
    assert!(parse_text_line("//Main", ".").is_none());
    assert!(parse_text_line("", ".").is_none());
}

#[test]
fn p23_text_export_grouping_and_formats() {
    let (_tmp, _conn, _dir, coll, doc) = seeded_store_with_fixture();
    let settings = Settings::default();
    let mut collection = scan_collection(&coll).unwrap();
    apply_metadata(&mut collection, &doc, &settings);
    let txt = macaco_export_map(&collection);
    assert!(txt.contains(".: 2x Sol Ring [c21.263.en]\r\n"));
    assert!(txt.contains("Binder: 1x Kultivieren [m21.176.de]\r\n"));
    assert!(txt.contains("Binder: 1x Cultivate [m21.176.en]\r\n"));
    assert!(txt.contains("Binder/Foil: 1x Opt [eld.60.en.f]\r\n"));
    assert!(txt.contains("Binder/Trade: 1x Arcane Signet [eld.331.en]\r\n"));
    assert!(txt.contains("Sideboard: 1x Cathar Commando [mid.19.en]\r\n"));
    assert_eq!(txt.matches("Sol Ring [c21.263.en]").count(), 1);
    let dot = txt.find(".: 2x Sol Ring").unwrap();
    let binder = txt.find("Binder: 1x Kultivieren").unwrap();
    assert!(dot < binder);

    let cards = collection_cards(&collection);
    let manabox = manabox_cards_export(&cards);
    assert!(manabox.contains("2 Sol Ring (C21) 263\r\n"));
    assert!(manabox.contains("1 Opt (ELD) 60 F\r\n"));
    assert!(manabox.contains("2 Kultivieren (M21) 176\r\n"));
    let deckstats = deckstats_export_map(&collection);
    assert!(deckstats.starts_with("//Main\r\n"));
    assert!(deckstats.contains("2 [C21#263] Sol Ring\r\n"));
    assert!(deckstats.contains("1 [ELD#60] Opt *F*\r\n"));

    let folder_only = export_text_value(&collection, "macaco", Some("Sideboard")).unwrap();
    assert_eq!(folder_only["text"], "1x Cathar Commando [mid.19.en]\r\n");
    assert_eq!(resolve_export_format("auto", "my-deckstats-export.txt").unwrap(), "deckstats");
    assert_eq!(resolve_export_format("auto", "manabox.txt").unwrap(), "manabox");
    assert_eq!(resolve_export_format("auto", "cards.txt").unwrap(), "macaco");
    assert_eq!(resolve_export_format("TEXT", "x").unwrap(), "macaco");
    assert!(resolve_export_format("csv", "x").is_err());
    let forder = export_text_value(&collection, "deckstats", Some("Binder/Foil")).unwrap();
    assert_eq!(forder["text"], "//Main\r\n1 [ELD#60] Opt *F*\r\n");
    assert!(export_text_value(&collection, "macaco", Some("Nope")).unwrap()["text"].as_str().unwrap().is_empty());
}

#[test]
fn p23_import_text_flow_counts_and_provenance() {
    let (_tmp, conn, dir, coll, doc) = seeded_store_with_fixture();
    let settings = Settings::default();
    let raw = format!("{}\n{}", FIXTURE_IMPORT_MACACO, FIXTURE_IMPORT_MANABOX);
    let summary = import_text_flow(&conn, &dir, &doc, &settings, &coll, &raw, "Inbox", "test:import").unwrap();
    assert_eq!(summary["object"], "text_import");
    assert_eq!(summary["cards"], 6);
    assert_eq!(summary["folders"]["Binder"], 2);
    assert_eq!(summary["folders"]["Inbox"], 3);
    let appended = scan_collection(&coll).unwrap();
    assert_eq!(collection_cards(&appended).len(), 13);
    assert!(read_provenance(&dir).iter().any(|r| r["source"] == "test:import" && r["sha256"] == sha256_hex(raw.as_bytes())));
    assert!(import_text_flow(&conn, &dir, &doc, &settings, &coll, "//empty\n", "Inbox", "test:empty").is_err());
}

fn fixture_collection() -> (tempfile::TempDir, BTreeMap<String, Vec<Card>>) {
    let (tmp, _conn, _dir, coll, doc) = seeded_store_with_fixture();
    let settings = Settings::default();
    let mut collection = scan_collection(&coll).unwrap();
    apply_metadata(&mut collection, &doc, &settings);
    (tmp, collection)
}

#[test]
fn p23_filter_grammar_cmc_rarity_type_color_and_text() {
    let (_tmp, collection) = fixture_collection();
    let all = collection_cards(&collection);
    let q = |text: &str| FilterState::from_text(text).view(&all);
    assert_eq!(q("sol ring").len(), 2);
    assert_eq!(q("KULTIVIEREN").len(), 2);
    assert_eq!(q("artifact").len(), 4);
    assert_eq!(q("rarity=common").len(), 4);
    assert_eq!(q("rarity=uncommon").len(), 3);
    assert_eq!(q("type=Instant").len(), 1);
    assert_eq!(q("type=instant").len(), 1);
    assert_eq!(q("cmc=3").len(), 2);
    assert_eq!(q("cmc=1+").len(), 7);
    assert_eq!(q("cmc=2-").len(), 5);
    assert_eq!(q("cmc=2+").len(), 4);
    assert_eq!(q("edition=M21").len(), 2);
    assert_eq!(q("color=U").len(), 1);
    assert_eq!(q("color=u").len(), 1);
    assert_eq!(q("color=W").len(), 1);
    assert_eq!(q("color=G").len(), 2);
    assert_eq!(q("color=m").len(), 0);
    assert_eq!(q("color=c").len(), 3);
    assert_eq!(q("edition=m21 rarity=common").len(), 2);
    assert_eq!(q("nothingmatches").len(), 0);
    assert_eq!(q("rarity=rare").len(), 0);
    assert_eq!(FilterState::from_text("").view(&all).len(), 7);

    let state = FilterState::from_text("cmc=3+ sort=name order=desc");
    assert_eq!(state.tags["cmc"], vec!["3+"]);
    assert_eq!(state.tags["sort"], vec!["name"]);
    assert_eq!(state.tags["order"], vec!["desc"]);
    assert_eq!(state.to_text(), "cmc=3+ sort=name order=desc");
    let sorted = state.view(&all);
    assert_eq!(sorted[0].name, "Kultivieren");
    assert_eq!(sorted[1].name, "Cultivate");

    let rarity_sorted = FilterState::from_text("sort=rarity order=desc").view(&all);
    assert_eq!(rarity_sorted[0].metadata["rarity"], "uncommon");
    let asc = FilterState::from_text("sort=rarity order=asc").view(&all);
    assert_eq!(asc[0].metadata["rarity"], "common");

    let cmc_edge = FilterState::from_text("cmc=1+");
    assert!(cmc_edge.check(&{
        let mut c = base_card("m21", "168", "en", false, ".");
        c.metadata = json!({"cmc": 1.0, "rarity":"common", "types":["Instant"], "color":["R"], "name":"Shock"});
        c
    }));
    let cmc_below = FilterState::from_text("cmc=2+");
    assert!(!cmc_below.check(&{
        let mut c = base_card("m21", "168", "en", false, ".");
        c.metadata = json!({"cmc": 1.0, "rarity":"common", "types":["Instant"], "color":["R"], "name":"Shock"});
        c
    }));
}

#[test]
fn p23_statistics_reads_types_prices_mana_and_icon() {
    let (_tmp, collection) = fixture_collection();
    let all = collection_cards(&collection);
    let stats = stats_read(&all, ".");
    assert_eq!(stats["title"], "Collection");
    assert_eq!(stats["cards"], 7);
    assert_eq!(stats["icon"], "M");
    assert_eq!(stats["types"]["Artifact"], 3);
    assert_eq!(stats["types"]["Sorcery"], 2);
    assert_eq!(stats["types"]["Instant"], 1);
    assert_eq!(stats["types"]["Creature"], 1);
    assert_eq!(stats["price"]["num"], 7);
    assert_eq!(stats["price"]["min"], 0.09);
    assert_eq!(stats["price"]["max"], 1.1);
    assert!((stats["price"]["sum"].as_f64().unwrap() - 3.29).abs() < 1e-9);
    assert!((stats["price"]["avg"].as_f64().unwrap() - 3.29 / 7.0).abs() < 1e-9);
    assert_eq!(stats["mana"]["num"], 7);
    assert_eq!(stats["mana"]["values"]["1"], 3);
    assert_eq!(stats["mana"]["values"]["2"], 2);
    assert_eq!(stats["mana"]["values"]["3"], 2);
    assert_eq!(stats["mana"]["sum"], 13.0);
    assert_eq!(stats_read(&collection["Binder"], "Binder")["title"], "Binder");

    let mut mono = base_card("m21", "168", "en", false, ".");
    mono.metadata = json!({"cmc": 1, "price": 0.0, "types":["Instant"], "color":["R"]});
    assert_eq!(stats_read(&[mono.clone()], ".")["icon"], "R");
    mono.metadata["color"] = json!(["W", "U"]);
    assert_eq!(stats_read(&[mono.clone()], ".")["icon"], "WU");
    mono.metadata["color"] = json!([]);
    assert_eq!(stats_read(&[mono], ".")["icon"], "C");
}

#[test]
fn p23_directory_stats_and_natural_sort() {
    let (_tmp, collection) = fixture_collection();
    let mut cards = collection_cards(&collection);
    cards.sort_by(card_text_sort);
    assert_eq!(cards[0].edition, "c21");
    assert_eq!(cards[0].number, "263");
    let mut a = base_card("m21", "9", "en", false, ".");
    let mut b = base_card("m21", "10", "en", false, ".");
    a.name = "Nine".into();
    b.name = "Ten".into();
    assert_eq!(card_text_sort(&a, &b), std::cmp::Ordering::Less);
    assert_eq!(natural_cmp("10", "2"), std::cmp::Ordering::Greater);
    assert_eq!(natural_cmp("A2", "A10"), std::cmp::Ordering::Less);
    assert_eq!(natural_cmp("007", "7"), std::cmp::Ordering::Greater);
    let grouped = group_cards(&[a.clone(), b.clone(), a.clone()], card_identifier);
    assert_eq!(grouped.len(), 2);
    assert_eq!(grouped[0].len(), 2);
    assert_eq!(grouped[0][0].number, "9");
    assert_eq!(grouped[1][0].number, "10");
}

#[test]
fn p23_image_urls_cache_keys_and_jpeg_validation() {
    let mut card = base_card("c21", "263", "sp", false, ".");
    assert_eq!(scryfall_language("sp"), "es");
    assert_eq!(scryfall_language("jp"), "ja");
    assert_eq!(scryfall_language("kr"), "ko");
    assert_eq!(scryfall_language("cs"), "zhs");
    assert_eq!(scryfall_language("ct"), "zht");
    assert_eq!(scryfall_language("en"), "en");
    assert_eq!(
        scryfall_image_url(&card, true, false),
        "https://api.scryfall.com/cards/c21/263/es?format=image&version=small"
    );
    assert_eq!(
        scryfall_image_url(&card, false, true),
        "https://api.scryfall.com/cards/c21/263/en?format=image&version=border_crop"
    );
    let (full, preview) = cache_paths(Path::new("/data"), &card);
    assert!(full.ends_with("images/full_[c21.263.sp].jpg"));
    assert!(preview.ends_with("images/preview_[c21.263.sp].jpg"));
    card.foil = true;
    assert!(cache_paths(Path::new("/data"), &card).0.ends_with("full_[c21.263.sp.f].jpg"));

    assert_eq!(
        parse_cache_name("full_[c21.263.en].jpg"),
        Some(("full", "c21.263.en".to_string(), "c21".to_string()))
    );
    assert_eq!(
        parse_cache_name("preview_[eld.60.en.f].jpg"),
        Some(("preview", "eld.60.en.f".to_string(), "eld".to_string()))
    );
    assert!(parse_cache_name("other.jpg").is_none());
    assert!(parse_cache_name("full_[].jpg").is_none());
    assert!(valid_cache_name_for_delete("full_[c21.263.en].jpg"));
    assert!(valid_cache_name_for_delete("preview_[eld.60.en.f].jpg"));
    assert!(!valid_cache_name_for_delete("../port.sqlite3"));
    assert!(!valid_cache_name_for_delete("full_[a].jpg/../x"));
    assert!(!valid_cache_name_for_delete("full_[].jpg"));

    assert!(is_jpeg(BACKSIDE));
    assert!(!is_jpeg(b"\xff\xd8"));
    assert!(!is_jpeg(b"not-image"));
    assert!(is_jpeg(&[0xff, 0xd8, 0xff, 0xe0]));
    assert_eq!(language_code("German"), "de");
    assert_eq!(language_code("English"), "en");
    assert_eq!(language_code("en"), "en");
    assert_eq!(LANGUAGES.len(), 17);
}

#[test]
fn p23_cache_import_fallback_and_validation() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path();
    let jpeg = fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/images/sol-ring.jpg")).unwrap();
    let card = base_card("c21", "263", "en", false, ".");

    assert_eq!(card_image_bytes(data_dir, &card, false, false).unwrap(), BACKSIDE.to_vec());
    assert!(!data_dir.join("images").exists());

    let paths = store_cache_bytes(data_dir, &card, &jpeg, "both").unwrap();
    assert_eq!(paths.len(), 2);
    for path in &paths {
        assert_eq!(fs::read(path).unwrap(), jpeg);
        assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let entries = list_cache_entries(data_dir);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["identifier"], "c21.263.en");
    assert_eq!(entries[1]["identifier"], "c21.263.en");
    assert_eq!(card_image_bytes(data_dir, &card, true, false).unwrap(), jpeg);
    assert_eq!(cached_image_path(data_dir, &card, Some(false)).unwrap(), paths[0]);
    assert_eq!(cached_image_path(data_dir, &card, Some(true)).unwrap(), paths[1]);

    fs::write(&paths[0], b"broken").unwrap();
    fs::remove_file(&paths[1]).unwrap();
    assert_eq!(card_image_bytes(data_dir, &card, false, false).unwrap(), BACKSIDE.to_vec());

    fs::write(&paths[0], &jpeg).unwrap();
    assert_eq!(card_image_bytes(data_dir, &card, false, true).unwrap(), BACKSIDE.to_vec());

    let plain = base_card("eld", "60", "en", false, ".");
    fs::create_dir_all(data_dir.join("images")).unwrap();
    fs::write(cache_paths(data_dir, &plain).0, &jpeg).unwrap();
    let foil = base_card("eld", "60", "en", true, ".");
    assert_eq!(card_image_bytes(data_dir, &foil, false, false).unwrap(), jpeg);
    assert_eq!(fs::read(cache_paths(data_dir, &foil).0).unwrap(), jpeg);

    let (_tmp2, conn, dir) = temp_store();
    seed_if_empty(&conn, &dir).unwrap();
    assert!(import_image_bytes(&conn, &dir, "c21", "263", "en", false, "full", b"nope").is_err());
    assert!(import_image_bytes(&conn, &dir, "c21", "263", "en", false, "bogus", &jpeg).is_err());
    let imported = import_image_bytes(&conn, &dir, "C21", "263", "English", false, "full", &jpeg).unwrap();
    assert_eq!(imported["identifier"], "c21.263.en");
    assert_eq!(imported["variant"], "full");
    assert_eq!(imported["bytes"], jpeg.len());
    let entries = list_cache_entries(&dir);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["kind"], "full");
    assert_eq!(entries[0]["size"], jpeg.len() as u64);

    let check = cache_check_value(&dir, &BTreeMap::new());
    assert!(check["entries"][0]["problem"].is_null());
    fs::create_dir_all(dir.join("images")).unwrap();
    fs::write(dir.join("images/full_[x.1.en].jpg"), BACKSIDE).unwrap();
    fs::write(dir.join("images/full_[x.2.en].jpg"), b"").unwrap();
    fs::write(dir.join("images/preview_[x.3.en].jpg"), b"bad").unwrap();
    fs::write(dir.join("images/ignored.jpg"), BACKSIDE).unwrap();
    let check = cache_check_value(&dir, &BTreeMap::new());
    let problems: BTreeMap<String, Value> = check["entries"].as_array().unwrap().iter()
        .map(|e| (e["name"].as_str().unwrap().to_string(), e["problem"].clone())).collect();
    assert_eq!(problems["full_[x.1.en].jpg"], "backside");
    assert_eq!(problems["full_[x.2.en].jpg"], "empty");
    assert_eq!(problems["preview_[x.3.en].jpg"], "broken");

    let payload = cache_delete_value(&dir, &BTreeMap::new(), &["full_[x.1.en].jpg".into(), "../port.sqlite3".into()]).unwrap();
    assert_eq!(payload["removed"], json!(["full_[x.1.en].jpg"]));
    assert!(!dir.join("images/full_[x.1.en].jpg").exists());
}

#[test]
fn p23_images_plan_skips_owned_and_cached_and_declares_network_blocked() {
    let (_tmp, _conn, _dir, coll, doc) = seeded_store_with_fixture();
    let settings = Settings::default();
    let mut collection = scan_collection(&coll).unwrap();
    apply_metadata(&mut collection, &doc, &settings);
    let (_tmp2, _conn2, data_dir) = temp_store();
    let plan = images_plan_value(&doc, &settings, &collection, &data_dir, "C21");
    assert_eq!(plan["object"], "download_plan");
    assert_eq!(plan["edition"], "C21");
    assert_eq!(plan["total"], 0);
    assert_eq!(plan["missing"], json!([]));
    assert_eq!(plan["status"], "blocked");
    assert_eq!(plan["network"], "disabled");
    assert!(plan["reason"].as_str().unwrap().contains("network_disabled"));

    let plan = images_plan_value(&doc, &settings, &collection, &data_dir, "M21");
    assert_eq!(plan["total"], 1);
    assert_eq!(plan["missing"][0], json!({"edition":"m21","number":"168","language":"de","foil":false}));

    let cached = base_card("m21", "168", "de", false, ".");
    fs::create_dir_all(data_dir.join("images")).unwrap();
    fs::write(cache_paths(&data_dir, &cached).0, BACKSIDE).unwrap();
    let plan = images_plan_value(&doc, &settings, &collection, &data_dir, "M21");
    assert_eq!(plan["total"], 0);

    let plan = images_plan_value(&doc, &settings, &collection, &data_dir, "ZZZ");
    assert_eq!(plan["total"], 0);
}

#[test]
fn p23_fixture_manifest_and_provenance() {
    let (_tmp, conn, dir, coll, doc) = seeded_store_with_fixture();
    let manifest: Value = serde_json::from_str(FIXTURE_MANIFEST).unwrap();
    assert_eq!(manifest["object"], "sample_collection");
    assert_eq!(manifest["files"].as_array().unwrap().len(), 10);
    for entry in manifest["files"].as_array().unwrap() {
        let rel = entry["path"].as_str().unwrap();
        let bytes = fs::read(coll.join(rel)).unwrap();
        assert_eq!(entry["size"], bytes.len());
        assert_eq!(entry["sha256"], sha256_hex(&bytes), "hash mismatch for {rel}");
    }
    let prov = provenance_value(&conn, &dir).unwrap();
    assert_eq!(prov["object"], "provenance");
    assert_eq!(prov["embedded_fixture"], "embedded:fixtures/metadata.json");
    assert_eq!(prov["embedded_fixture_sha256"], sha256_hex(FIXTURE_METADATA.as_bytes()));
    assert_eq!(prov["sets_fixture_sha256"], sha256_hex(FIXTURE_SETS.as_bytes()));
    assert_eq!(prov["sample_manifest_sha256"], sha256_hex(FIXTURE_MANIFEST.as_bytes()));
    assert_eq!(prov["metadata_source"], "embedded:fixtures/metadata.json");
    assert!(prov["records"].as_array().unwrap().iter().any(|r| r["source"] == "embedded:fixtures/metadata.json"));
    assert!(prov["records"].as_array().unwrap().iter().any(|r| r["source"] == "fixture:sample-collection"));
    assert!(prov["notice"].as_str().unwrap().contains("clean-room"));
    assert!(prov["attribution"].as_str().unwrap().contains("never scrapes"));
    assert!(NOTICE_TEXT.contains("MIT") && NOTICE_TEXT.contains("network"));
    let _ = doc;
    let imports = imports_value(&conn).unwrap();
    assert!(imports["total"].as_u64().unwrap() >= 2);
    let stats = stats_value(&conn, &dir).unwrap();
    assert_eq!(stats["sets"], 5);
    assert_eq!(stats["metadata_cards"], 7);
    assert_eq!(stats["network"], "disabled");
    assert_eq!(stats["metadata_fixture_sha256"], sha256_hex(FIXTURE_METADATA.as_bytes()));
}

#[test]
fn p23_b64_roundtrip_and_jpeg_payload() {
    let jpeg = fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/images/sol-ring.jpg")).unwrap();
    let encoded = core::b64_encode(&jpeg);
    assert!(encoded.starts_with("/9j/"));
    assert_eq!(b64_decode(&encoded).unwrap(), jpeg);
    assert_eq!(core::b64_encode(b""), "");
    assert_eq!(b64_decode("").unwrap(), Vec::<u8>::new());
    assert_eq!(b64_decode("TWFu").unwrap(), b"Man");
    assert!(b64_decode("!!!!").is_err());
}

#[test]
fn p23_delver_backup_import_fallbacks_and_images() {
    let (_tmp, conn, dir, coll, doc) = seeded_store_with_fixture();
    let settings = Settings::default();
    let mapping_path = dir.join("mapping.sqlite");
    let mapping = Connection::open(&mapping_path).unwrap();
    mapping.execute_batch("CREATE TABLE editions (_id INTEGER PRIMARY KEY, tl_abb TEXT); CREATE TABLE cards (_id INTEGER PRIMARY KEY, number TEXT, edition INTEGER);").unwrap();
    mapping.execute("INSERT INTO editions VALUES (1,'C21')", []).unwrap();
    mapping.execute("INSERT INTO editions VALUES (2,'ELD')", []).unwrap();
    mapping.execute("INSERT INTO cards VALUES (10,'263',1)", []).unwrap();
    mapping.execute("INSERT INTO cards VALUES (11,'60',2)", []).unwrap();
    let backup_path = dir.join("delver.sqlite");
    let backup = Connection::open(&backup_path).unwrap();
    backup.execute_batch("CREATE TABLE lists (_id INTEGER PRIMARY KEY, name TEXT); CREATE TABLE cards (_id INTEGER PRIMARY KEY, list INTEGER, card INTEGER, foil INTEGER, language TEXT, quantity INTEGER, image BLOB);").unwrap();
    backup.execute("INSERT INTO lists VALUES (1,'Trade/Binder')", []).unwrap();
    backup.execute("INSERT INTO lists VALUES (2,NULL)", []).unwrap();
    let jpeg = fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/images/sol-ring.jpg")).unwrap();
    backup.execute("INSERT INTO cards VALUES (1,1,10,0,'English',2,?1)", params![jpeg]).unwrap();
    backup.execute("INSERT INTO cards VALUES (2,2,11,1,NULL,NULL,NULL)", []).unwrap();
    backup.execute("INSERT INTO cards VALUES (3,3,999,0,NULL,1,NULL)", []).unwrap();
    drop(backup);

    let summary = import_delver_flow(&conn, &dir, &doc, &settings, &coll, &backup_path, &mapping_path, "Inbox", "test:delver").unwrap();
    assert_eq!(summary["object"], "delver_import");
    assert_eq!(summary["cards"], 3);
    assert_eq!(summary["folders"]["Trade-Binder"], 2);
    assert_eq!(summary["folders"]["Unknown List"], 1);
    let mut scanned = scan_collection(&coll).unwrap();
    apply_metadata(&mut scanned, &doc, &settings);
    let cards = collection_cards(&scanned);
    assert_eq!(cards.iter().filter(|c| c.folder == "Trade-Binder").count(), 2);
    let trade_card = cards.iter().find(|c| c.folder == "Trade-Binder").unwrap();
    assert_eq!(trade_card.edition, "c21");
    assert_eq!(trade_card.number, "263");
    assert_eq!(trade_card.language, "en");
    assert_eq!(fs::read(&trade_card.fsurl).unwrap(), jpeg);
    let unknown = cards.iter().find(|c| c.folder == "Unknown List").unwrap();
    assert_eq!(unknown.name, "Opt");
    assert_eq!(unknown.language, "en");
    assert!(unknown.foil);
    assert_eq!(fs::read(&unknown.fsurl).unwrap(), BACKSIDE.to_vec());
    assert!(read_provenance(&dir).iter().any(|r| r["source"] == "test:delver"));

    let err = import_delver_flow(&conn, &dir, &doc, &settings, &coll, &backup_path, &dir.join("nope.sqlite"), "Inbox", "test:delver2").unwrap_err().to_string();
    assert!(err.contains("delver_mapping_missing"));
}

#[test]
fn p23_folder_escaping_and_relative_helpers() {
    assert_eq!(core::folder_escape("Binder"), "Binder");
    assert_eq!(core::folder_escape(r"A\B"), "A/B");
    assert_eq!(core::folder_escape("Trade: Binder"), r"Trade\: Binder");
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(relative_folder(tmp.path(), tmp.path()), ".");
    assert_eq!(relative_folder(tmp.path(), &tmp.path().join("Binder/Trade")), "Binder/Trade");
}
