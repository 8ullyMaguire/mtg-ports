use super::*;
use serde_json::Value;

fn snapshot() -> InternalSnapshot {
    InternalSnapshot::embedded().expect("embedded fixture parses")
}

fn api() -> V6Standard {
    snapshot().api_v6()
}

fn find_set<'a>(sets: &'a [V6Set], code: &str) -> &'a V6Set {
    sets.iter()
        .find(|s| s.code.as_deref() == Some(code))
        .unwrap_or_else(|| panic!("missing set {code}"))
}

fn synthetic_set(
    name: &str,
    code: Option<&str>,
    enter_rough: &str,
    enter_exact: Option<&str>,
    exit_rough: &str,
    exit_exact: Option<&str>,
) -> V6Set {
    V6Set {
        name: Some(name.to_string()),
        codename: None,
        code: code.map(str::to_string),
        symbol: Symbol::for_code(code),
        enter_date: BiDate {
            exact: enter_exact.map(str::to_string),
            rough: enter_rough.to_string(),
        },
        exit_date: BiDate {
            exact: exit_exact.map(str::to_string),
            rough: exit_rough.to_string(),
        },
    }
}

#[test]
fn embedded_api_v6_matches_expected_fixture_byte_for_byte() {
    let snap = snapshot();
    assert_eq!(snap.sets.len(), 58);
    assert_eq!(snap.bans.len(), 28);
    assert_eq!(snap.api_v6_string(), FIXTURE_STANDARD);

    let value: Value = serde_json::from_str(FIXTURE_STANDARD).unwrap();
    assert_eq!(value["$schema"], API_SCHEMA_URL);
    assert_eq!(value["deprecated"], false);
    assert_eq!(value["sets"].as_array().unwrap().len(), 58);
    assert_eq!(value["bans"].as_array().unwrap().len(), 28);
    let first = &value["sets"][0];
    assert_eq!(first["name"], "Kaladesh");
    assert_eq!(first["codename"], "Lock");
    assert_eq!(first["code"], "KLD");
    assert_eq!(
        first["symbol"]["common"],
        "http://gatherer.wizards.com/Handlers/Image.ashx?type=symbol&size=large&rarity=C&set=KLD"
    );
    assert_eq!(
        first["symbol"]["mythicRare"],
        "http://gatherer.wizards.com/Handlers/Image.ashx?type=symbol&size=large&rarity=M&set=KLD"
    );
    assert_eq!(first["enterDate"]["exact"], "2016-09-30T00:00:00.000");
    assert_eq!(first["enterDate"]["rough"], "September 2016");
    assert_eq!(first["exitDate"]["exact"], "2018-10-05T00:00:00.000");
    assert_eq!(first["exitDate"]["rough"], "Q4 2018");

    let ban = &value["bans"][0];
    for key in [
        "cardName",
        "cardImageUrl",
        "setCode",
        "reason",
        "announcementUrl",
    ] {
        assert!(ban.get(key).is_some(), "ban missing {key}");
    }

    // Nullable code/name fields and upstream symbol template for null code.
    let nul = value["sets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["code"].is_null())
        .expect("fixture has a null-code upcoming set");
    assert_eq!(nul["name"], "Kamigawa: Titanbreach");
    assert_eq!(
        nul["symbol"]["rare"],
        "http://gatherer.wizards.com/Handlers/Image.ashx?type=symbol&size=large&rarity=R&set=null"
    );
}

#[test]
fn schema_fixture_declares_v6_contract() {
    let schema: Value = serde_json::from_str(FIXTURE_SCHEMA).unwrap();
    assert_eq!(
        schema["$id"],
        "https://whatsinstandard.com/api/v6/schema.json"
    );
    let required = schema["required"].as_array().unwrap();
    for key in ["deprecated", "sets", "bans"] {
        assert!(required.iter().any(|v| v == key), "schema missing {key}");
    }
    let date = &schema["definitions"]["date"];
    let date_required = date["required"].as_array().unwrap();
    assert!(date_required.iter().any(|v| v == "exact"));
    assert!(date_required.iter().any(|v| v == "rough"));
}

#[test]
fn date_parsing_and_boundaries() {
    assert_eq!(parse_iso_ms("1970-01-01T00:00:00.000"), Some(0));
    assert_eq!(
        parse_iso_ms("2000-01-01T00:00:00.000"),
        Some(days_from_civil(2000, 1, 1) * DAY_MS)
    );
    assert_eq!(parse_iso_ms("2019-02-29T00:00:00.000"), None);
    assert_eq!(parse_iso_ms("2020-02-29T00:00:00.000").is_some(), true);
    assert_eq!(parse_iso_ms("2020-02-30T00:00:00.000"), None);
    assert_eq!(parse_iso_ms("2020-13-01T00:00:00.000"), None);
    assert_eq!(parse_iso_ms("2020-01-01T24:00:00.000"), None);
    assert_eq!(parse_iso_ms("2020-01-01T00:00:00.1234"), None);
    assert_eq!(parse_iso_ms("not-a-date"), None);

    // Exact enter boundary: hasPassed is <= now.
    let sets = api().sets;
    let kld = find_set(&sets, "KLD");
    let before = parse_iso_ms("2016-09-29T23:59:59.999").unwrap();
    let at_enter = parse_iso_ms("2016-09-30T00:00:00.000").unwrap();
    let at_exit = parse_iso_ms("2018-10-05T00:00:00.000").unwrap();
    let after_exit = parse_iso_ms("2018-10-05T00:00:00.001").unwrap();

    assert!(!kld.has_entered(before));
    assert!(kld.has_entered(at_enter));
    assert!(!kld.is_dropped(at_enter));
    assert!(kld.is_standard(at_enter));
    assert!(before < at_enter && at_enter < at_exit && at_exit < after_exit);
    assert!(kld.is_dropped(at_exit));
    assert!(!kld.is_standard(at_exit));
    assert!(kld.is_dropped(after_exit));

    // Sets with an unknown exact exit date are never considered dropped.
    let woe = find_set(&sets, "WOE");
    assert!(woe.exit_date.exact.is_none());
    assert!(!woe.is_dropped(parse_iso_ms("2035-01-01T00:00:00.000").unwrap()));

    // Rough dates parse by quarter or month name.
    assert_eq!(
        parse_rough_ms("Q1 2029"),
        Some(days_from_civil(2029, 1, 15) * DAY_MS)
    );
    assert_eq!(
        parse_rough_ms("Q4 2029"),
        Some(days_from_civil(2029, 10, 15) * DAY_MS)
    );
    assert_eq!(
        parse_rough_ms("September 2026"),
        Some(days_from_civil(2026, 9, 1) * DAY_MS)
    );
    assert_eq!(parse_rough_ms("Q5 2029"), None);
}

#[test]
fn humanize_and_relative_dates() {
    let early = BiDate {
        exact: None,
        rough: "Q2 2029".into(),
    };
    let late = BiDate {
        exact: None,
        rough: "Q4 2029".into(),
    };
    let exact = BiDate {
        exact: Some("2018-10-05T00:00:00.000".into()),
        rough: "Q4 2018".into(),
    };
    let month = BiDate {
        exact: None,
        rough: "September 2026".into(),
    };
    assert_eq!(early.humanize(), "early 2029");
    assert_eq!(late.humanize(), "late 2029");
    assert_eq!(exact.humanize(), "Friday, October 5, 2018");
    assert_eq!(month.humanize(), "September 2026");

    let now = parse_iso_ms("2026-12-22T12:00:00.000").unwrap();
    assert_eq!(
        BiDate {
            exact: Some("2026-12-24T12:00:00.000".into()),
            rough: "Q4 2026".into()
        }
        .relative_to(now),
        "in 2 days"
    );
    assert_eq!(
        BiDate {
            exact: Some("2026-12-22T09:00:00.000".into()),
            rough: "Q4 2026".into()
        }
        .relative_to(now),
        "3 hours ago"
    );
    assert_eq!(
        BiDate {
            exact: Some("2026-12-22T12:00:00.000".into()),
            rough: "Q4 2026".into()
        }
        .relative_to(now),
        "now"
    );
}

#[test]
fn roundify_orders_chronologically_and_preserves_set_order() {
    let foundations = synthetic_set(
        "Foundations",
        Some("FDN"),
        "Q4 2024",
        Some("2024-11-08T00:00:00.000"),
        "Q1 2030",
        None,
    );
    let lorwyn = synthetic_set(
        "Lorwyn Eclipsed",
        Some("ECL"),
        "Q1 2026",
        Some("2026-01-16T00:00:00.000"),
        "Q1 2029",
        None,
    );
    let nauctis = synthetic_set(
        "Nauctis",
        Some("NAU"),
        "Q1 2027",
        Some("2027-01-29T00:00:00.000"),
        "Q1 2030",
        None,
    );
    let sets = vec![foundations.clone(), lorwyn.clone(), nauctis.clone()];
    let rounds = roundify(&sets);
    assert_eq!(
        rounds
            .iter()
            .map(|r| r.exit_date.rough.as_str())
            .collect::<Vec<_>>(),
        vec!["Q1 2029", "Q1 2030"]
    );
    assert_eq!(rounds[1].sets, vec![foundations, nauctis]);
    assert_eq!(sets[0].code.as_deref(), Some("FDN"));

    let ordered = roundify(&[
        synthetic_set("Later year", None, "Q1 2029", None, "Q1 2030", None),
        synthetic_set("Later quarter", None, "Q1 2029", None, "Q4 2029", None),
        synthetic_set(
            "Exact date",
            None,
            "Q2 2029",
            Some("2029-04-01T00:00:00.000"),
            "Q2 2029",
            Some("2029-04-01T00:00:00.000"),
        ),
    ]);
    assert_eq!(
        ordered
            .iter()
            .map(|r| r.sets[0].name.as_deref().unwrap())
            .collect::<Vec<_>>(),
        vec!["Exact date", "Later quarter", "Later year"]
    );
    assert!(roundify(&[]).is_empty());

    // Upstream round.js regression: 2029 section precedes 2030 with fixture data.
    let now = parse_iso_ms("2026-11-01T00:00:00.000").unwrap();
    let fixture_rounds = relevant_rounds(&roundify(&api().sets), now);
    let dates: Vec<String> = fixture_rounds
        .iter()
        .map(|r| r.exit_date.rough.clone())
        .collect();
    let i2029 = dates.iter().position(|d| d == "Q1 2029");
    let i2030 = dates.iter().position(|d| d == "Q1 2030");
    assert!(i2029.is_some() && i2030.is_some(), "dates: {dates:?}");
    assert!(i2029.unwrap() < i2030.unwrap());
}

#[test]
fn relevant_rounds_keeps_first_two_unreleased_rounds() {
    let now = parse_iso_ms("2026-11-01T00:00:00.000").unwrap();
    let rounds = roundify(&[
        synthetic_set(
            "Dropped",
            Some("DRP"),
            "Q1 1999",
            Some("1999-01-01T00:00:00.000"),
            "Q1 2000",
            Some("2000-01-01T00:00:00.000"),
        ),
        synthetic_set(
            "Upcoming 1",
            Some("UP1"),
            "Q1 2028",
            Some("2028-01-01T00:00:00.000"),
            "Q1 2028",
            None,
        ),
        synthetic_set(
            "Released",
            Some("REL"),
            "Q1 2020",
            Some("2020-01-01T00:00:00.000"),
            "Q1 2029",
            None,
        ),
        synthetic_set(
            "Upcoming 2",
            Some("UP2"),
            "Q1 2030",
            Some("2030-01-01T00:00:00.000"),
            "Q1 2030",
            None,
        ),
        synthetic_set(
            "Upcoming 3",
            Some("UP3"),
            "Q1 2031",
            Some("2031-01-01T00:00:00.000"),
            "Q1 2031",
            None,
        ),
    ]);
    let relevant = relevant_rounds(&rounds, now);
    assert_eq!(
        relevant
            .iter()
            .map(|r| r.exit_date.rough.as_str())
            .collect::<Vec<_>>(),
        vec!["Q1 2028", "Q1 2029", "Q1 2030"]
    );
    assert_eq!(dropped_rounds(&rounds, now).len(), 1);
    assert_eq!(undropped_rounds(&rounds, now).len(), 4);
}

#[test]
fn standard_and_ban_filters_match_upstream_contract() {
    let snap = snapshot();
    let api = snap.api_v6();
    let now = parse_iso_ms("2026-12-22T00:00:00.000").unwrap();

    let standard = standard_sets(&api.sets, now);
    let codes: Vec<&str> = standard
        .iter()
        .filter_map(|s| s.code.as_deref())
        .collect();
    assert!(codes.contains(&"WOE"));
    assert!(codes.contains(&"BLB"));
    assert!(codes.contains(&"FDN"));
    assert!(!codes.contains(&"KLD"), "Kaladesh rotated out in 2018");
    assert!(!codes.contains(&"NAU"), "Nauctis enters after 2026-12-22");

    let unreleased = unreleased_sets(&api.sets, now);
    assert!(unreleased
        .iter()
        .any(|s| s.name.as_deref() == Some("Nauctis: The Sunken Realm")));
    assert!(dropped_sets(&api.sets, now)
        .iter()
        .any(|s| s.code.as_deref() == Some("KLD")));

    let undropped = undropped_sets(&api.sets, now);
    let current = bans_for_sets(&undropped, &api.bans);
    let names: Vec<&str> = current.iter().map(|b| b.card_name.as_str()).collect();
    assert!(
        names.contains(&"Hopeless Nightmare"),
        "WOE ban should still apply"
    );
    assert!(
        !names.contains(&"Rampaging Ferocidon"),
        "XLN ban must be filtered out after rotation"
    );
    assert!(current.len() < api.bans.len());
    assert_eq!(current.len(), 13, "current bans at 2026-12-22");

    // Report carries the same derived lists plus rounds/recently dropped.
    let report = rotation_report(&snap, now);
    assert_eq!(report["counts"]["sets_total"], 58);
    assert_eq!(report["counts"]["bans_total"], 28);
    assert_eq!(
        report["sets"]["standard"].as_array().unwrap().len(),
        standard.len()
    );
    assert_eq!(
        report["bans"].as_array().unwrap().len(),
        current.len()
    );
    assert!(report["rounds"].as_array().unwrap().len() >= 2);
    assert!(report["recentlyDropped"].is_object());
}

#[test]
fn snapshot_import_accepts_internal_and_v6_and_rejects_invalid() {
    // Embedded internal fixture round-trips through parse.
    let parsed = parse_snapshot_json(FIXTURE_INTERNAL).unwrap();
    assert_eq!(parsed.api_v6_string(), FIXTURE_STANDARD);

    // API v6 fixture converts back to an identical v6 document.
    let from_v6 = parse_snapshot_json(FIXTURE_STANDARD).unwrap();
    assert_eq!(from_v6.api_v6_string(), FIXTURE_STANDARD);

    let base = r#"{
      "sets": [{
        "name": "Alpha",
        "codename": null,
        "code": "ABC",
        "enter_date": "2020-01-01T00:00:00.000",
        "rough_enter_date": "January 2020",
        "exit_date": "2022-01-01T00:00:00.000",
        "rough_exit_date": "Q1 2022"
      }],
      "bans": []
    }"#;
    assert!(parse_snapshot_json(base).is_ok());

    let lower_code = base.replace("\"ABC\"", "\"abc\"");
    assert!(parse_snapshot_json(&lower_code)
        .unwrap_err()
        .contains("code must match"));

    let duplicate = r#"{
      "sets": [
        {"name":"A","codename":null,"code":"ABC","enter_date":"2020-01-01T00:00:00.000","rough_enter_date":"January 2020","exit_date":null,"rough_exit_date":"Q1 2022"},
        {"name":"B","codename":null,"code":"ABC","enter_date":"2020-01-01T00:00:00.000","rough_enter_date":"January 2020","exit_date":null,"rough_exit_date":"Q1 2022"}
      ], "bans": [] }"#;
    assert!(parse_snapshot_json(duplicate)
        .unwrap_err()
        .contains("duplicate set code"));

    let reversed = base.replace(
        "\"enter_date\": \"2020-01-01T00:00:00.000\"",
        "\"enter_date\": \"2023-01-01T00:00:00.000\"",
    );
    assert!(parse_snapshot_json(&reversed)
        .unwrap_err()
        .contains("must precede"));

    let bad_rough = base.replace("Q1 2022", "tomorrow");
    assert!(parse_snapshot_json(&bad_rough)
        .unwrap_err()
        .contains("quarter or month"));

    let bad_time = base.replace("2020-01-01T00:00:00.000", "2020-01-01T12:00:00.000");
    assert!(parse_snapshot_json(&bad_time)
        .unwrap_err()
        .contains("midnight"));

    let with_ban = base.replace(
        "\"bans\": []",
        r#""bans": [{
          "card_name": "Test Card",
          "card_image_url": "https://cards.scryfall.io/large/front/x.jpg",
          "set_code": "ABC",
          "reason": "Banned to test imports.",
          "announcement_url": "https://magic.wizards.com/en/news/announcements/test"
        }]"#,
    );
    assert!(parse_snapshot_json(&with_ban).is_ok());

    let bad_set_code = with_ban.replace("\"set_code\": \"ABC\"", "\"set_code\": \"ZZZ\"");
    assert!(parse_snapshot_json(&bad_set_code)
        .unwrap_err()
        .contains("not in sets"));

    let bad_reason = with_ban.replace(
        "Banned to test imports.",
        "Because we felt like it.",
    );
    assert!(parse_snapshot_json(&bad_reason)
        .unwrap_err()
        .contains("reason must start"));

    let bad_url = with_ban.replace(
        "https://magic.wizards.com/en/news/announcements/test",
        "https://example.com/ban",
    );
    assert!(parse_snapshot_json(&bad_url)
        .unwrap_err()
        .contains("official Wizards link"));

    let not_json = parse_snapshot_json("not json").unwrap_err();
    assert!(not_json.contains("invalid JSON"));
    let missing = parse_snapshot_json(r#"{"sets": []}"#).unwrap_err();
    assert!(missing.contains("sets and bans"));
}

#[test]
fn rotation_report_infers_next_exact_rotation_and_rounds_relative_months() {
    let snap = snapshot();
    let now = parse_iso_ms("2026-12-22T00:00:00.000").unwrap();
    let report = rotation_report(&snap, now);
    let rounds = report["rounds"].as_array().unwrap();
    assert_eq!(rounds.len(), 4);
    assert_eq!(rounds[0]["sets"][0]["code"], "WOE");
    assert_eq!(
        rounds[0]["exitDate"]["exact"],
        "2027-01-29T00:00:00.000",
        "next exact set entry triggers the earliest undropped round"
    );
    assert_eq!(rounds[0]["exitDate"]["rough"], "Q1 2027");
    assert_eq!(rounds[0]["humanizedExitDate"], "Friday, January 29, 2027");
    assert_eq!(rounds[1]["exitDate"]["exact"], Value::Null);
    assert_eq!(rounds[1]["humanizedExitDate"], "early 2028");
    assert_eq!(rounds[2]["humanizedExitDate"], "early 2029");
    assert_eq!(rounds[3]["humanizedExitDate"], "early 2030");
    assert_eq!(
        report["recentlyDropped"]["humanizedExitDate"],
        "Friday, July 25, 2025"
    );

    // Month and year relative labels round to nearest unit like the live UI
    // (e.g. Dec 23 2026 -> Nov 12 2027 renders as "in 11 months").
    let now = parse_iso_ms("2026-12-23T00:00:00.000").unwrap();
    let relative = |exact: &str| BiDate {
        exact: Some(exact.to_string()),
        rough: "Q1 2030".into(),
    }
    .relative_to(now);
    assert_eq!(relative("2027-01-29T00:00:00.000"), "in 1 month");
    assert_eq!(relative("2027-04-02T00:00:00.000"), "in 3 months");
    assert_eq!(relative("2027-05-28T00:00:00.000"), "in 5 months");
    assert_eq!(relative("2027-07-31T00:00:00.000"), "in 7 months");
    assert_eq!(relative("2027-09-24T00:00:00.000"), "in 9 months");
    assert_eq!(relative("2027-11-12T00:00:00.000"), "in 11 months");
}

#[test]
fn fixture_hashes_are_stable_and_nonempty() {
    let hashes = fixture_hashes();
    assert_eq!(hashes.len(), 3);
    for (name, sha, bytes) in hashes {
        assert!(name.starts_with("fixtures/"));
        assert_eq!(sha.len(), 64);
        assert!(bytes > 100);
    }
}
