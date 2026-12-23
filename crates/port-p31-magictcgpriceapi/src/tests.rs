use super::*;
use serde_json::json;

fn fixture_index() -> PriceIndex {
    let book = parse_price_book(FIXTURE_PRICE_BOOK).expect("fixture parses");
    PriceIndex::new(book.to_observations(1))
}

#[test]
fn money_parsing_and_formatting() {
    assert_eq!(parse_money_cents(&json!("$97.25")).unwrap(), Some(9725));
    assert_eq!(parse_money_cents(&json!("$11.99")).unwrap(), Some(1199));
    assert_eq!(parse_money_cents(&json!(115.2)).unwrap(), Some(11520));
    assert_eq!(parse_money_cents(&json!("$1,234.50")).unwrap(), Some(123450));
    assert_eq!(parse_money_cents(&json!("\u{0024}0.00")).unwrap(), Some(0));
    assert_eq!(parse_money_cents(&Value::Null).unwrap(), None);
    assert_eq!(format_money(9725), "$97.25");
    assert_eq!(format_money(1199), "$11.99");
    assert_eq!(format_money(0), "$0.00");
    assert!(parse_money_cents(&json!("not-a-price")).is_err());
    assert!(parse_money_cents(&json!(-1.5)).is_err());
    assert!(parse_money_cents(&json!(true)).is_err());
}

#[test]
fn empty_cardname_matches_original_empty_arrays() {
    assert_eq!(
        legacy_empty_payload(LegacyEndpoint::Tcgplayer),
        "[\"\", \"\", \"\"]"
    );
    assert_eq!(legacy_empty_payload(LegacyEndpoint::Ebay), "[\"\"]");
    assert_eq!(legacy_empty_payload(LegacyEndpoint::Cfb), "[\"\"]");
    assert_eq!(legacy_empty_payload(LegacyEndpoint::ImageUrl), "[\"\"]");
    // The core quote helper (used by the local CLI) still requires a name;
    // the HTTP legacy layer maps a blank/missing cardname to the arrays above.
    assert_eq!(
        fixture_index()
            .legacy_payload(LegacyEndpoint::Tcgplayer, "  ", "")
            .unwrap_err()
            .code,
        "bad_query"
    );
}

#[test]
fn python_json_dumps_matches_legacy_array_spacing() {
    let body = python_dumps_strings(&[
        "$97.25".to_string(),
        "$115.20".to_string(),
        "$149.98".to_string(),
    ]);
    assert_eq!(body, FIXTURE_EXPECTED_TCGPLAYER);
    assert_eq!(
        python_dumps_strings(&["a\"b".to_string()]),
        "[\"a\\\"b\"]"
    );
    assert_eq!(python_dumps_strings(&["$1".to_string()]), "[\"$1\"]");
}

#[test]
fn embedded_fixture_counts_and_versions() {
    let book = parse_price_book(FIXTURE_PRICE_BOOK).unwrap();
    assert_eq!(book.version.as_deref(), Some("fixture-1"));
    assert_eq!(book.currency, "USD");
    assert_eq!(book.cards.len(), 6);
    assert_eq!(book.observation_count(), 19);
    let index = fixture_index();
    assert_eq!(index.observations().len(), 19);
    let names: std::collections::BTreeSet<&str> = index
        .observations()
        .iter()
        .map(|o| o.card_name.as_str())
        .collect();
    assert_eq!(names.len(), 5);
}

#[test]
fn legacy_payloads_match_documented_examples_bytes() {
    let index = fixture_index();
    assert_eq!(
        index
            .legacy_payload(LegacyEndpoint::Tcgplayer, "Tarmogoyf", "Modern Masters")
            .unwrap(),
        FIXTURE_EXPECTED_TCGPLAYER
    );
    assert_eq!(
        index
            .legacy_payload(LegacyEndpoint::Ebay, "Restoration Angel", "promo")
            .unwrap(),
        FIXTURE_EXPECTED_EBAY
    );
    assert_eq!(
        index
            .legacy_payload(LegacyEndpoint::Cfb, "Dark Confidant", "ravnica")
            .unwrap(),
        FIXTURE_EXPECTED_CFB
    );
    assert_eq!(
        index
            .legacy_payload(LegacyEndpoint::ImageUrl, "Pillar of Flame", "fnmp")
            .unwrap(),
        FIXTURE_EXPECTED_IMAGE
    );
}

#[test]
fn set_matching_by_name_code_and_case() {
    let index = fixture_index();
    let expected = FIXTURE_EXPECTED_TCGPLAYER;
    assert_eq!(
        index
            .legacy_payload(LegacyEndpoint::Tcgplayer, "tarmogoyf", "modern masters")
            .unwrap(),
        expected
    );
    assert_eq!(
        index
            .legacy_payload(LegacyEndpoint::Tcgplayer, "TARMOGOYF", "MMA")
            .unwrap(),
        expected
    );
    let err = index
        .legacy_payload(LegacyEndpoint::Tcgplayer, "Tarmogoyf", "Not A Set")
        .unwrap_err();
    assert_eq!(err.code, "price_not_found");
    let err = index
        .legacy_payload(LegacyEndpoint::Tcgplayer, "Tarmogoyf", "m11")
        .unwrap_err();
    assert_eq!(err.code, "price_not_found");
}

#[test]
fn latest_observation_wins_and_missing_data_is_named() {
    let index = fixture_index();
    // No cardset: latest Tarmogoyf tcgplayer observation is 2026-12-01.
    assert_eq!(
        index
            .legacy_payload(LegacyEndpoint::Tcgplayer, "Tarmogoyf", "")
            .unwrap(),
        FIXTURE_EXPECTED_TCGPLAYER
    );
    // No cardset: latest Lightning Bolt printing is Magic 2011 (2026-12-02).
    assert_eq!(
        index
            .legacy_payload(LegacyEndpoint::Tcgplayer, "Lightning Bolt", "")
            .unwrap(),
        "[\"$1.90\", \"$2.75\", \"$4.25\"]"
    );
    assert_eq!(
        index
            .legacy_payload(LegacyEndpoint::Tcgplayer, "Lightning Bolt", "m10")
            .unwrap(),
        "[\"$1.75\", \"$2.50\", \"$4.00\"]"
    );
    let err = index
        .legacy_payload(LegacyEndpoint::Ebay, "Not A Real Card", "")
        .unwrap_err();
    assert_eq!(err.code, "price_not_found");
    assert!(err.detail.contains("Not A Real Card"));
    let err = index
        .legacy_payload(LegacyEndpoint::Tcgplayer, "   ", "")
        .unwrap_err();
    assert_eq!(err.code, "bad_query");
    let err = index
        .legacy_payload(LegacyEndpoint::ImageUrl, "Nope", "")
        .unwrap_err();
    assert_eq!(err.code, "image_not_found");
}

#[test]
fn history_is_chronological_and_filtered() {
    let index = fixture_index();
    let history = index.history_value("tarmogoyf", "Modern Masters").unwrap();
    assert_eq!(history["object"], "price_history");
    assert_eq!(history["cardname"], "Tarmogoyf");
    assert_eq!(history["count"], 4);
    let series = history["series"].as_array().unwrap();
    assert_eq!(series.len(), 4);
    assert_eq!(series[0]["observed_at"], "2026-11-01");
    assert_eq!(series[0]["low"], "$89.50");
    assert_eq!(series[1]["observed_at"], "2026-12-01");
    assert_eq!(series[1]["low"], "$97.25");
    assert_eq!(series[1]["mid"], "$115.20");
    assert_eq!(series[1]["high"], "$149.98");
    assert!(series.iter().all(|row| row["provider"] != "image"));
    let dates: Vec<&str> = series
        .iter()
        .map(|row| row["observed_at"].as_str().unwrap())
        .collect();
    let mut sorted = dates.clone();
    sorted.sort();
    assert_eq!(dates, sorted);
    // All printings for Lightning Bolt when no set is supplied.
    let bolts = index.history_value("Lightning Bolt", "").unwrap();
    assert_eq!(bolts["count"], 6);
    assert_eq!(bolts["cardset"], Value::Null);
    let err = index.history_value("Missing Card", "").unwrap_err();
    assert_eq!(err.code, "price_not_found");
}

#[test]
fn cards_value_lists_printings_and_latest_quotes() {
    let all = fixture_index().cards_value(None);
    assert_eq!(all["object"], "card_list");
    assert_eq!(all["count"], 6);
    let cards = all["cards"].as_array().unwrap();
    let tarmogoyf = cards
        .iter()
        .find(|c| c["name"] == "Tarmogoyf")
        .expect("Tarmogoyf printing");
    assert_eq!(tarmogoyf["set"], "Modern Masters");
    assert_eq!(tarmogoyf["set_code"], "mma");
    assert_eq!(tarmogoyf["latest"]["tcgplayer"]["low"], "$97.25");
    assert_eq!(tarmogoyf["latest"]["ebay"]["price"], "$99.00");
    assert_eq!(tarmogoyf["latest"]["cfb"]["price"], "$110.00");
    assert!(tarmogoyf["image_url"].as_str().unwrap().contains("mma"));
    let filtered = fixture_index().cards_value(Some("lightning"));
    assert_eq!(filtered["count"], 2);
    let filtered_set = fixture_index().cards_value(Some("m11"));
    assert_eq!(filtered_set["count"], 1);
    assert_eq!(filtered_set["cards"][0]["set_code"], "m11");
}

#[test]
fn flat_legacy_price_book_shape_parses_and_validates() {
    let raw = r#"[
        {"cardname":"Smoke Card","cardset":"smk","provider":"tcgplayer","low":"$1.00","mid":"$1.50","high":"$2.00","observed_at":"2026-12-15","image_url":"https://fixtures.invalid/smk.jpg"},
        {"cardname":"Smoke Card","cardset":"smk","provider":"ebay","price":"$1.25","observed_at":"2026-12-15"},
        {"cardname":"Smoke Card","cardset":"smk","provider":"cfb","price":1.4,"observed_at":"2026-12-15"}
    ]"#;
    let book = parse_price_book(raw).unwrap();
    assert_eq!(book.cards.len(), 1);
    assert_eq!(book.cards[0].quotes.len(), 3);
    assert_eq!(book.cards[0].set_code, "smk");
    assert_eq!(book.cards[0].image_url.as_deref(), Some("https://fixtures.invalid/smk.jpg"));
    assert_eq!(book.observation_count(), 3);
    let index = PriceIndex::new(book.to_observations(1));
    assert_eq!(
        index
            .legacy_payload(LegacyEndpoint::Tcgplayer, "Smoke Card", "smk")
            .unwrap(),
        "[\"$1.00\", \"$1.50\", \"$2.00\"]"
    );
    assert_eq!(
        index
            .legacy_payload(LegacyEndpoint::Cfb, "Smoke Card", "smk")
            .unwrap(),
        "[\"$1.40\"]"
    );
    // Undated quotes are parsed and retained, but dated observations win.
    let undated = parse_price_book(
        r#"[{"cardname":"Old","provider":"ebay","price":"$1.00"}]"#,
    )
    .unwrap();
    assert_eq!(undated.cards[0].quotes[0].observed_at, "undated");
    assert!(parse_price_book(
        r#"[{"cardname":"Bad","provider":"shop","price":"$1.00"}]"#
    )
    .unwrap_err()
    .contains("unknown provider"));
    assert!(parse_price_book(r#"[{"provider":"ebay","price":"$1.00"}]"#)
        .unwrap_err()
        .contains("card name"));
    assert!(parse_price_book(
        r#"[{"cardname":"NoHigh","provider":"tcgplayer","low":"$1","mid":"$2"}]"#
    )
    .unwrap_err()
    .contains("low, mid and high"));
    assert!(parse_price_book("[]").unwrap_err().contains("no cards"));
    assert!(parse_price_book("not json").unwrap_err().contains("invalid price book JSON"));
    assert!(parse_price_book(r#"{"cards":[]}"#).unwrap_err().contains("no cards"));
    assert!(parse_price_book(r#"{"entries":[]}"#).unwrap_err().contains("no cards"));
}

#[test]
fn canonical_book_validation_and_entries_alias() {
    let raw = r#"{
      "version": "entries-v1",
      "currency": "eur",
      "entries": [
        {"name":"Entry Card","set":"Entry Set","set_code":"ent","quotes":[
          {"provider":"ebay","date":"2026-01-02","price":"3.50"}
        ]}
      ]
    }"#;
    let book = parse_price_book(raw).unwrap();
    assert_eq!(book.version.as_deref(), Some("entries-v1"));
    assert_eq!(book.currency, "EUR");
    assert_eq!(book.cards[0].quotes[0].currency, "EUR");
    assert_eq!(book.cards[0].quotes[0].observed_at, "2026-01-02");
    assert_eq!(book.cards[0].quotes[0].price_cents, Some(350));
    assert!(parse_price_book(r#"{"cards":[{"name":"NoQuotes"}]}"#)
        .unwrap_err()
        .contains("quotes array"));
    assert!(parse_price_book(
        r#"{"cards":[{"name":"Empty","quotes":[]}]}"#
    )
    .unwrap_err()
    .contains("at least one quote"));
}

#[test]
fn cache_ttl_keys_and_stats() {
    assert_eq!(
        legacy_cache_key(LegacyEndpoint::Tcgplayer, "Tarmogoyf", "Modern Masters"),
        "TCG Tarmogoyf Modern Masters"
    );
    assert_eq!(
        legacy_cache_key(LegacyEndpoint::ImageUrl, "Pillar of Flame", "fnmp"),
        "Image Pillar of Flame fnmp"
    );
    assert_eq!(
        legacy_cache_key(LegacyEndpoint::Ebay, "Restoration Angel", ""),
        "Ebay Restoration Angel"
    );
    assert_eq!(
        legacy_cache_key(LegacyEndpoint::Cfb, "Dark Confidant", "ravnica"),
        "CFB Dark Confidant ravnica"
    );
    let mut cache = QuoteCache::new(CACHE_TTL_SECONDS * 1000);
    assert_eq!(cache.ttl_seconds(), 300);
    let key_a = legacy_cache_key(LegacyEndpoint::Tcgplayer, "Tarmogoyf", "Modern Masters");
    let key_b = legacy_cache_key(LegacyEndpoint::Tcgplayer, "Tarmogoyf", "mma");
    assert!(cache.get(&key_a, 1000).is_none());
    cache.insert(&key_a, "[\"$97.25\"]", 1000);
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.get(&key_a, 1000).as_deref(), Some("[\"$97.25\"]"));
    assert_eq!(
        cache.get(&key_a, 1000 + 299_999).as_deref(),
        Some("[\"$97.25\"]")
    );
    // At exactly 300 seconds the entry expires (now >= expires_at).
    assert!(cache.get(&key_a, 1000 + 300_000).is_none());
    assert!(cache.get(&key_b, 2000).is_none());
    let (len, hits, misses) = cache.stats();
    assert_eq!(len, 0);
    assert_eq!(hits, 2);
    assert_eq!(misses, 3);
    cache.insert(&key_a, "one", 5000);
    cache.insert(&key_b, "two", 5000);
    assert_eq!(cache.len(), 2);
    cache.clear();
    assert_eq!(cache.len(), 0);
}

#[test]
fn cache_clear_invalidates_after_import() {
    let mut cache = QuoteCache::default();
    let key = legacy_cache_key(LegacyEndpoint::Ebay, "Restoration Angel", "promo");
    cache.insert(&key, "[\"$11.99\"]", 10);
    assert!(cache.get(&key, 20).is_some());
    cache.clear();
    assert!(cache.get(&key, 30).is_none());
    let (len, hits, misses) = cache.stats();
    assert_eq!(len, 0);
    assert_eq!(hits, 1);
    assert_eq!(misses, 1);
}

#[test]
fn fixture_hashes_and_migration_tables() {
    let hashes = fixture_hashes();
    assert_eq!(hashes.len(), 6);
    assert!(hashes
        .iter()
        .any(|(name, _, _)| name == "fixtures/price-book.json"));
    assert!(hashes
        .iter()
        .any(|(name, _, _)| name == "migrations/0001_init.sql"));
    assert!(MIGRATION_SQL.contains("price_book_snapshots"));
    assert!(MIGRATION_SQL.contains("price_observations"));
    assert!(STATE_SCHEMA.starts_with("port-p31-magictcgpriceapi"));
}
