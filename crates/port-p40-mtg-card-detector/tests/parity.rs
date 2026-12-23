use port_p40_mtg_card_detector::annotate::green_pixel_count;
use port_p40_mtg_card_detector::png::{decode_png, encode_png};
use port_p40_mtg_card_detector::{
    fixture_catalog, fixture_png, parse_yolo_cfg, App, EMBEDDED_FIXTURES, PORT_ID, VERSION,
    YOLO_WEIGHTS_MISSING,
};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn fixture(rel: &str) -> Vec<u8> {
    fs::read(fixtures_dir().join(rel)).unwrap_or_else(|e| panic!("read fixture {rel}: {e}"))
}

fn fixture_sha(rel: &str) -> String {
    port_core::sha256_hex(&fixture(rel))
}

#[test]
fn p40_png_roundtrip_and_bad_png() {
    let original = decode_png(&fixture("cards/card_a.png")).expect("decode card_a");
    assert_eq!((original.width, original.height), (126, 176));
    let encoded = encode_png(&original);
    let decoded = decode_png(&encoded).expect("decode re-encoded png");
    assert_eq!(original, decoded);
    assert!(decode_png(b"not a png")
        .unwrap_err()
        .starts_with("bad_png:"));
    assert!(decode_png(&[0x89, b'P', b'N', b'G']).is_err());
    let mut corrupt = fixture("cards/card_a.png");
    let mid = corrupt.len() / 2;
    corrupt[mid] ^= 0xff;
    assert!(decode_png(&corrupt).unwrap_err().starts_with("bad_png:"));
}

#[test]
fn p40_seed_fixtures_permissions_and_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let app = App::open(&data).unwrap();
    assert_eq!(app.card_count().unwrap(), 3);
    let status = app.status_summary().unwrap();
    assert_eq!(status["port"], PORT_ID);
    assert_eq!(status["version"], VERSION);
    assert_eq!(status["runtime"], "rust-single-binary");
    assert_eq!(status["cards"], 3);
    assert_eq!(
        status["fixtures"].as_array().unwrap().len(),
        EMBEDDED_FIXTURES.len()
    );
    assert_eq!(status["source_policy"]["python_runtime"], false);
    assert_eq!(status["source_policy"]["tensorflow_runtime"], false);
    assert_eq!(status["source_policy"]["opencv_runtime"], false);
    assert_eq!(status["source_policy"]["network"], false);
    assert_eq!(status["source_policy"]["scraping"], false);
    assert_eq!(status["source_policy"]["copied_models"], false);
    assert_eq!(status["source_policy"]["runtime"], "rust-single-binary");
    assert_eq!(status["dataset"]["network"], false);
    assert_eq!(status["dataset"]["scryfall_live_fetch"]["available"], false);
    assert_eq!(status["yolo"]["available"], false);
    assert_eq!(status["yolo"]["missing"], YOLO_WEIGHTS_MISSING);
    assert!(status["yolo"]["asset"].is_null());
    let fixtures = status["fixtures"].as_array().unwrap();
    let card_a = fixtures
        .iter()
        .find(|f| f["path"] == "fixtures/cards/card_a.png")
        .unwrap();
    assert_eq!(card_a["sha256"], fixture_sha("cards/card_a.png"));
    assert!(fixtures
        .iter()
        .any(|f| f["path"] == "fixtures/scenes/scene_one.png"));

    let prov_path = data.join("provenance.jsonl");
    let prov = fs::read_to_string(&prov_path).unwrap();
    for rel in [
        "cards/card_a.png",
        "cards/card_b.png",
        "scenes/scene_one.png",
        "scenes/scene_two.png",
        "index_manifest.json",
        "yolo_tiny.cfg",
    ] {
        assert!(
            prov.contains(&fixture_sha(rel)),
            "missing fixture provenance for {rel}"
        );
    }
    let lines_before = prov.lines().count();
    assert_eq!(lines_before, EMBEDDED_FIXTURES.len());
    assert_eq!(
        fs::metadata(&data).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(data.join("port.sqlite3"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    drop(app);

    // Reopen is idempotent: no duplicate seeding or provenance records.
    let app2 = App::open(&data).unwrap();
    assert_eq!(app2.card_count().unwrap(), 3);
    let prov_after = fs::read_to_string(&prov_path).unwrap();
    assert_eq!(prov_after.lines().count(), lines_before);
    let health = app2.health_extra().unwrap();
    assert_eq!(health["cards"], 3);
    assert_eq!(health["index_entries"], 3);
    assert_eq!(health["fixtures"], EMBEDDED_FIXTURES.len());
    assert_eq!(health["yolo_weights_available"], false);
}

#[test]
fn p40_detect_boxes_and_refusals() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path()).unwrap();

    let one = app.detect_bytes(&fixture("scenes/scene_one.png")).unwrap();
    assert_eq!(one["count"], 1);
    let bx = &one["detections"][0]["box"];
    assert_eq!(bx["x"], 40);
    assert_eq!(bx["y"], 32);
    assert_eq!(bx["width"], 126);
    assert_eq!(bx["height"], 176);
    assert_eq!(one["detections"][0]["fill_ratio"], 1.0);
    assert!(
        one["detections"][0]["detection_confidence"]
            .as_f64()
            .unwrap()
            > 0.9
    );

    let two = app.detect_bytes(&fixture("scenes/scene_two.png")).unwrap();
    assert_eq!(two["count"], 2);
    assert_eq!(two["detections"][0]["box"]["x"], 30);
    assert_eq!(two["detections"][0]["box"]["y"], 40);
    assert_eq!(two["detections"][1]["box"]["x"], 220);
    assert_eq!(two["detections"][1]["box"]["y"], 50);
    assert_eq!(two["detections"][1]["box"]["width"], 126);
    assert_eq!(two["detections"][1]["box"]["height"], 176);

    let scaled = app
        .detect_bytes(&fixture("scenes/scene_scaled.png"))
        .unwrap();
    assert_eq!(scaled["count"], 1);
    assert_eq!(scaled["detections"][0]["box"]["x"], 130);
    assert_eq!(scaled["detections"][0]["box"]["y"], 50);
    assert_eq!(scaled["detections"][0]["box"]["width"], 100);
    assert_eq!(scaled["detections"][0]["box"]["height"], 140);

    let non = app.detect_bytes(&fixture("scenes/non_card.png")).unwrap();
    assert_eq!(non["count"], 0);
    let non_id = app.identify_bytes(&fixture("scenes/non_card.png")).unwrap();
    assert_eq!(non_id["status"], "refused");
    assert_eq!(non_id["reason"], "not_card");
    assert_eq!(non_id["detections"].as_array().unwrap().len(), 0);
    assert!(non_id["detail"].as_str().unwrap().contains("aspect"));

    let err = app.identify_bytes(b"garbage").unwrap_err();
    assert!(format!("{err:#}").starts_with("bad_png:"));
    let err_empty = app.detect_bytes(&[]).unwrap_err();
    assert!(format!("{err_empty:#}").starts_with("bad_png:"));
}

#[test]
fn p40_fingerprints_and_matching() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path()).unwrap();

    let one = app
        .identify_bytes(&fixture("scenes/scene_one.png"))
        .unwrap();
    assert_eq!(one["status"], "matched");
    assert_eq!(one["matches"], 1);
    assert_eq!(one["refusals"], 0);
    let r = &one["detections"][0]["result"];
    assert_eq!(r["status"], "matched");
    assert_eq!(r["card"]["name"], "Fixture Card A");
    assert_eq!(r["dhash_distance"], 0);
    assert_eq!(r["ahash_distance"], 0);
    assert_eq!(r["color_delta"], 0);
    assert_eq!(r["combined_distance"], 0);
    assert_eq!(r["confidence"], 1.0);

    let two = app
        .identify_bytes(&fixture("scenes/scene_two.png"))
        .unwrap();
    assert_eq!(two["status"], "matched");
    assert_eq!(two["matches"], 2);
    assert_eq!(
        two["detections"][0]["result"]["card"]["name"],
        "Fixture Card A"
    );
    assert_eq!(
        two["detections"][1]["result"]["card"]["name"],
        "Fixture Card B"
    );
    assert_eq!(two["detections"][1]["result"]["confidence"], 1.0);

    // Degraded brightness and scaled card still match within threshold.
    let degraded = app
        .identify_bytes(&fixture("scenes/scene_degraded.png"))
        .unwrap();
    assert_eq!(degraded["status"], "matched", "degraded: {degraded}");
    assert_eq!(
        degraded["detections"][0]["result"]["card"]["name"],
        "Fixture Card C"
    );
    assert!(
        degraded["detections"][0]["result"]["confidence"]
            .as_f64()
            .unwrap()
            > 0.5
    );
    let scaled = app
        .identify_bytes(&fixture("scenes/scene_scaled.png"))
        .unwrap();
    assert_eq!(scaled["status"], "matched", "scaled: {scaled}");
    assert_eq!(
        scaled["detections"][0]["result"]["card"]["name"],
        "Fixture Card C"
    );
    assert!(
        scaled["detections"][0]["result"]["confidence"]
            .as_f64()
            .unwrap()
            > 0.7
    );

    // Unknown pattern is refused without card/confidence fields.
    let unknown = app
        .identify_bytes(&fixture("scenes/scene_unknown.png"))
        .unwrap();
    assert_eq!(unknown["status"], "refused");
    assert_eq!(unknown["detections"][0]["result"]["status"], "refused");
    assert_eq!(unknown["detections"][0]["result"]["reason"], "unknown_card");
    assert!(unknown["detections"][0]["result"]["card"].is_null());
    assert!(unknown["detections"][0]["result"]["confidence"].is_null());

    // Importing a second entry with the same image makes the match ambiguous.
    let dup = json!({
        "cards": [
            {"name": "Fixture Card A Duplicate", "set_code": "p40", "collector_number": "901", "image": "cards/card_a.png"}
        ]
    });
    let imported = app
        .import_manifest(&dup.to_string(), Some(&fixtures_dir()), "test:dup")
        .unwrap();
    assert_eq!(imported["inserted"], 1);
    let ambiguous = app
        .identify_bytes(&fixture("scenes/scene_one.png"))
        .unwrap();
    assert_eq!(ambiguous["status"], "refused");
    assert_eq!(
        ambiguous["detections"][0]["result"]["reason"],
        "ambiguous_match"
    );
}

#[test]
fn p40_index_import_export_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let mut app = App::open(&data).unwrap();

    // Import embedded manifest (path-based images): updates existing 3, inserts 0.
    let raw = fs::read_to_string(fixtures_dir().join("index_manifest.json")).unwrap();
    let imp = app
        .import_manifest(&raw, Some(&fixtures_dir()), "test:manifest")
        .unwrap();
    assert_eq!(imp["cards"], 3);
    assert_eq!(imp["updated"], 3);
    assert_eq!(imp["inserted"], 0);
    assert_eq!(imp["provenance_recorded"], true);
    assert_eq!(imp["manifest_sha256"], fixture_sha("index_manifest.json"));

    // Import an extra user-supplied card referencing a local image.
    let extra = json!({
        "cards": [
            {"name": "Imported Card A2", "set_code": "imp", "collector_number": "9", "image": "cards/card_a.png"}
        ]
    });
    let imp2 = app
        .import_manifest(&extra.to_string(), Some(&fixtures_dir()), "test:extra")
        .unwrap();
    assert_eq!(imp2["inserted"], 1);
    assert_eq!(imp2["updated"], 0);
    assert_eq!(app.card_count().unwrap(), 4);
    let idx = app.list_cards(Some("imported")).unwrap();
    assert_eq!(idx["total"], 1);
    assert_eq!(idx["cards"][0]["name"], "Imported Card A2");
    let idx_set = app.list_cards(Some("p40")).unwrap();
    assert_eq!(idx_set["total"], 3);

    // Export manifest (base64 images) and round-trip into a fresh data dir.
    let exported = app.export_manifest().unwrap();
    assert_eq!(exported["count"], 4);
    assert!(exported["cards"][0]["image_png_base64"].as_str().is_some());
    let data2 = dir.path().join("data2");
    let mut app2 = App::open(&data2).unwrap();
    let re = app2
        .import_manifest(&exported.to_string(), None, "test:roundtrip")
        .unwrap();
    assert_eq!(re["updated"], 3);
    assert_eq!(re["inserted"], 1);
    assert_eq!(app2.card_count().unwrap(), 4);
    let exported2 = app2.export_manifest().unwrap();
    assert_eq!(exported["cards"], exported2["cards"]);

    // Directory export writes manifest + image files; card image endpoint data matches.
    let out_dir = dir.path().join("exported");
    let ex_dir = app.export_dir(&out_dir).unwrap();
    assert_eq!(ex_dir["exported"], true);
    assert_eq!(ex_dir["cards"], 4);
    let files = ex_dir["files"].as_array().unwrap();
    assert!(files.iter().any(|f| f["path"] == "manifest.json"));
    assert!(files.iter().any(|f| f["path"] == "images/card_1.png"));
    let card1 = fs::read(out_dir.join("images/card_1.png")).unwrap();
    assert_eq!(
        port_core::sha256_hex(&card1),
        fixture_sha("cards/card_a.png")
    );
    let (img_bytes, mime) = app.card_image(1).unwrap();
    assert_eq!(mime, "image/png");
    assert_eq!(img_bytes, card1);
    assert!(app.card_image(999).is_err());

    // Provenance records manifest/image hashes.
    let prov = fs::read_to_string(data.join("provenance.jsonl")).unwrap();
    assert!(prov.contains(&fixture_sha("index_manifest.json")));
    assert!(prov.contains("test:manifest"));
    assert!(prov.contains("test:extra:image:Imported Card A2"));
    assert!(prov.contains(&fixture_sha("cards/card_a.png")));

    // Invalid manifests are rejected with bad_request.
    let bad_json = app
        .import_manifest("{not json", None, "test:bad")
        .unwrap_err();
    assert!(format!("{bad_json:#}").starts_with("bad_request:"));
    let no_cards = app.import_manifest("{}", None, "test:bad").unwrap_err();
    assert!(format!("{no_cards:#}").starts_with("bad_request:"));
    let bad_img = app
        .import_manifest(
            &json!({"cards":[{"name":"Bad","image_png_base64":"!!!notbase64"}]}).to_string(),
            None,
            "test:bad",
        )
        .unwrap_err();
    assert!(format!("{bad_img:#}").starts_with("bad_request:"));
}

#[test]
fn p40_transform_data_deterministic() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(&dir.path().join("data")).unwrap();
    let out1 = dir.path().join("transform1");
    let out2 = dir.path().join("transform2");
    let t1 = app.transform_execute(40, &out1).unwrap();
    let t2 = app.transform_execute(40, &out2).unwrap();
    assert_eq!(t1["ok"], true);
    assert_eq!(t1["written"], true);
    assert_eq!(t1["seed"], 40);
    assert_eq!(t1["images"], 2);
    assert_eq!(t1["labels"]["train_cards"], 2);
    assert_eq!(t1["labels"]["test_cards"], 1);
    assert_eq!(t1["files"], t2["files"]);
    assert_eq!(t1["labels"]["labels_sha256"], t2["labels"]["labels_sha256"]);
    for rel in [
        "images/train_001.png",
        "images/test_001.png",
        "labels.json",
        "train.txt",
        "test.txt",
    ] {
        assert!(out1.join(rel).exists(), "missing transform file {rel}");
        assert_eq!(
            fs::read(out1.join(rel)).unwrap(),
            fs::read(out2.join(rel)).unwrap()
        );
    }
    assert_eq!(
        fs::read_to_string(out1.join("train.txt")).unwrap(),
        "images/train_001.png\n"
    );
    assert_eq!(
        fs::read_to_string(out1.join("test.txt")).unwrap(),
        "images/test_001.png\n"
    );
    let labels: Value =
        serde_json::from_str(&fs::read_to_string(out1.join("labels.json")).unwrap()).unwrap();
    let train_cards = labels["images"][0]["cards"].as_array().unwrap();
    assert_eq!(labels["images"][0]["file"], "images/train_001.png");
    assert_eq!(labels["images"][0]["width"], 416);
    assert_eq!(labels["images"][0]["height"], 416);
    // seed 40 => offset 40 % 17 = 6
    assert_eq!(train_cards[0]["name"], "Fixture Card A");
    assert_eq!(train_cards[0]["bbox"], json!([38, 64, 126, 176]));
    assert_eq!(train_cards[1]["name"], "Fixture Card B");
    assert_eq!(train_cards[1]["bbox"], json!([230, 96, 126, 176]));
    assert_eq!(labels["images"][1]["cards"][0]["name"], "Fixture Card C");
    assert_eq!(
        labels["images"][1]["cards"][0]["bbox"],
        json!([134, 120, 126, 176])
    );

    // Generated training image is a valid PNG and yields the labeled boxes.
    let train_img = fs::read(out1.join("images/train_001.png")).unwrap();
    let decoded = decode_png(&train_img).unwrap();
    assert_eq!((decoded.width, decoded.height), (416, 416));
    let detected = app.detect_bytes(&train_img).unwrap();
    assert_eq!(detected["count"], 2);
    assert_eq!(detected["detections"][0]["box"]["x"], 38);
    assert_eq!(detected["detections"][0]["box"]["y"], 64);
    assert_eq!(detected["detections"][1]["box"]["x"], 230);
    assert_eq!(detected["detections"][1]["box"]["y"], 96);
    let identified = app.identify_bytes(&train_img).unwrap();
    assert_eq!(identified["status"], "matched");
    assert_eq!(identified["matches"], 2);

    let t3 = app
        .transform_execute(41, &dir.path().join("transform3"))
        .unwrap();
    assert_ne!(t1["files"], t3["files"]);
}

#[test]
fn p40_yolo_cfg_and_blocked_weights() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path()).unwrap();
    let cfg = String::from_utf8(fixture("yolo_tiny.cfg")).unwrap();
    let status = app.yolo_status(&cfg).unwrap();
    assert_eq!(status["ok"], true);
    assert_eq!(status["config"]["blocks"], 5);
    assert_eq!(
        status["config"]["sections"],
        json!(["net", "convolutional", "maxpool", "convolutional", "region"])
    );
    assert_eq!(status["config"]["net"]["width"], 416);
    assert_eq!(status["config"]["net"]["height"], 416);
    assert_eq!(status["config"]["net"]["channels"], 3);
    assert_eq!(status["config"]["net"]["batch"], 1);
    assert_eq!(status["config"]["filters"], json!([16, 18]));
    assert_eq!(status["config"]["region"]["classes"], 1);
    assert_eq!(status["config"]["region"]["num"], 5);
    assert_eq!(status["config"]["region"]["coords"], 4);
    assert_eq!(
        status["config"]["region"]["anchors"]
            .as_array()
            .unwrap()
            .len(),
        10
    );
    assert_eq!(status["weights"]["available"], false);
    assert!(status["weights"]["asset"].is_null());
    assert_eq!(status["weights"]["missing"], YOLO_WEIGHTS_MISSING);
    assert!(status["weights"]["reason"]
        .as_str()
        .unwrap()
        .contains("LICENSE"));

    let parsed = parse_yolo_cfg(&cfg).unwrap();
    assert_eq!(parsed["blocks"], 5);
    assert!(parse_yolo_cfg("").is_err());
    let malformed = parse_yolo_cfg("width=416\n").unwrap_err();
    assert!(format!("{malformed:#}").starts_with("bad_request:"));

    let infer = app
        .yolo_infer(&fixture("scenes/scene_one.png"))
        .unwrap_err();
    let msg = format!("{infer:#}");
    assert!(msg.starts_with("blocked_missing_weights:"));
    assert!(msg.contains(YOLO_WEIGHTS_MISSING));
}

#[test]
fn p40_limitations_and_status_policy() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path()).unwrap();
    let lim = app.limitations().unwrap();
    assert_eq!(lim["count"], 5);
    let ids: Vec<&str> = lim["limitations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        vec![
            "obscured_cards",
            "lighting_glare",
            "skewed_cards",
            "overlapping_cards",
            "yolo_model"
        ]
    );
    assert_eq!(
        lim["documented_in"],
        "crates/port-p40-mtg-card-detector/NOTICE.md#limitations"
    );
    let status = app.status_summary().unwrap();
    assert_eq!(status["limitations"]["count"], 5);
    assert_eq!(status["yolo_config"]["net"]["width"], 416);
    assert_eq!(status["yolo_config"]["filters"], json!([16, 18]));
    assert_eq!(status["dataset"]["cards"], 3);
    assert_eq!(status["dataset"]["import_manifest"], true);
    assert_eq!(status["provenance"]["file"], "provenance.jsonl");
}

#[test]
fn p40_annotate_draws_green_boxes_and_labels() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path()).unwrap();
    let input = fixture("scenes/scene_one.png");
    let (png, meta) = app.annotate_bytes(&input, "identify").unwrap();
    assert_eq!(meta["status"], "matched");
    assert_eq!(meta["matches"], 1);
    assert_eq!(
        meta["detections"][0]["result"]["card"]["name"],
        "Fixture Card A"
    );
    assert_eq!(meta["annotated"]["mode"], "identify");
    assert_eq!(meta["annotated"]["width"], 360);
    assert_eq!(meta["annotated"]["height"], 240);
    assert_eq!(meta["annotated"]["boxes"], 1);
    assert_eq!(meta["annotated"]["format"], "png");
    assert_eq!(meta["annotated"]["bytes"], png.len());

    let decoded = decode_png(&png).unwrap();
    let original = decode_png(&input).unwrap();
    assert_eq!((decoded.width, decoded.height), (360, 240));
    assert!(green_pixel_count(&decoded) > 200);
    // 3px green box on the detected rectangle corners.
    assert_eq!(decoded.get(40, 32), [0, 255, 0]);
    assert_eq!(decoded.get(40 + 126 - 1, 32 + 176 - 1), [0, 255, 0]);
    // Label band above the box is green with white bitmap text pixels.
    assert_eq!(decoded.get(40, 12), [0, 255, 0]);
    let band_white = (12..32)
        .flat_map(|y| (40..120).map(move |x| (x, y)))
        .filter(|&(x, y)| decoded.get(x, y) == [255, 255, 255])
        .count();
    assert!(
        band_white > 10,
        "expected white label text pixels, got {band_white}"
    );
    // Pixels outside boxes/labels remain untouched.
    assert_eq!(decoded.get(0, 0), original.get(0, 0));
    assert_eq!(decoded.get(359, 239), original.get(359, 239));

    // Two-card scene draws two boxes and one label per match.
    let (png_two, meta_two) = app
        .annotate_bytes(&fixture("scenes/scene_two.png"), "identify")
        .unwrap();
    assert_eq!(meta_two["annotated"]["boxes"], 2);
    assert_eq!(meta_two["matches"], 2);
    let decoded_two = decode_png(&png_two).unwrap();
    assert!(green_pixel_count(&decoded_two) > green_pixel_count(&decoded));

    // Detect mode labels generic boxes without matching the index.
    let (png_detect, meta_detect) = app.annotate_bytes(&input, "detect").unwrap();
    assert_eq!(meta_detect["annotated"]["mode"], "detect");
    assert_eq!(meta_detect["annotated"]["boxes"], 1);
    assert_eq!(meta_detect["count"], 1);
    assert!(green_pixel_count(&decode_png(&png_detect).unwrap()) > 200);

    // A non-card image draws nothing and preserves pixels exactly.
    let non_card = fixture("scenes/non_card.png");
    let (png_non, meta_non) = app.annotate_bytes(&non_card, "identify").unwrap();
    assert_eq!(meta_non["annotated"]["boxes"], 0);
    let decoded_non = decode_png(&png_non).unwrap();
    assert_eq!(green_pixel_count(&decoded_non), 0);
    assert_eq!(decoded_non, decode_png(&non_card).unwrap());

    // Refusals and malformed input keep explicit error semantics.
    let err = app.annotate_bytes(&input, "bogus").unwrap_err();
    assert!(format!("{err:#}").starts_with("bad_query:"));
    let err = app.annotate_bytes(b"nope", "identify").unwrap_err();
    assert!(format!("{err:#}").starts_with("bad_png:"));

    // Fixture catalog and safe fixture lookup for the demo UI.
    let cat = fixture_catalog();
    assert_eq!(cat["scene_count"], 6);
    assert_eq!(cat["card_count"], 5);
    let scene_urls: Vec<&str> = cat["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["url"].as_str().unwrap())
        .collect();
    assert!(scene_urls.contains(&"/api/fixtures/scenes/scene_one.png"));
    assert_eq!(
        fixture_png("scenes/scene_one.png").unwrap(),
        input.as_slice()
    );
    assert_eq!(
        fixture_png("cards/card_a.png").unwrap(),
        fixture("cards/card_a.png").as_slice()
    );
    assert!(fixture_png("../index_manifest.json").is_none());
    assert!(fixture_png("index_manifest.json").is_none());
    assert!(fixture_png("scenes/nope.png").is_none());
}
