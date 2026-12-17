use super::*;

/// The office's dashboard at 2026-11-06 04:46Z, GTS entries only (trading-core's
/// `tests/office/fixtures/gts-all-20261106T0446Z.json`, unchanged).
const FIXTURE: &str = include_str!("testdata/gts-all-20261106T0446Z.json");
/// `builtAt` of the fixture.
const BUILT_AT: i64 = 1_793_940_375_728;

fn fixture() -> OfficeSnapshot {
    parse(FIXTURE).expect("the fixture is a dashboard")
}

fn edited(edit: impl FnOnce(&mut Value)) -> OfficeSnapshot {
    let mut root: Value = serde_json::from_str(FIXTURE).unwrap();
    edit(&mut root);
    parse(&root.to_string()).unwrap()
}

#[test]
fn the_fixture_reads_as_the_office_shows_it() {
    let snapshot = fixture();
    assert_eq!(snapshot.built_at, BUILT_AT);
    assert_eq!(snapshot.upload, Upload::Current);
    // The active v2 zones the office listed (checked independently against the web view).
    for (symbol, long, short) in [("BTC", 1, 0), ("ETH", 2, 2), ("QQQ", 0, 2), ("EWY", 0, 1)] {
        let market = snapshot.market(symbol).unwrap();
        assert_eq!(market.v2.count(Side::Long), long, "{symbol} v2 long");
        assert_eq!(market.v2.count(Side::Short), short, "{symbol} v2 short");
    }
    // v1's shown zones.
    for (symbol, long, short) in [("BTC", 2, 2), ("ETH", 1, 3), ("QQQ", 0, 3), ("EWY", 0, 1)] {
        let market = snapshot.market(symbol).unwrap();
        assert_eq!(market.v1.count(Side::Long), long, "{symbol} v1 long");
        assert_eq!(market.v1.count(Side::Short), short, "{symbol} v1 short");
    }
}

#[test]
fn a_zone_keeps_the_servers_bounds_grade_and_confirmation() {
    let snapshot = fixture();
    let btc = snapshot.market("BTC").unwrap();
    let zone = &btc.v2.zones()[0];
    assert_eq!((zone.low, zone.high), (76018.3, 76521.7));
    assert_eq!(zone.side, Side::Long);
    assert_eq!(zone.grade.as_deref(), Some("B"));
    assert_eq!(zone.confirmed_at, Some(1_793_433_600_000));
    let v1 = &btc.v1.zones()[0];
    // v1 writes its instant as text: 2026-09-17T08:00:00.000Z.
    assert_eq!(v1.confirmed_at, Some(1_789_632_000_000));
    assert_eq!(btc.price, Some(75767.7));
    assert_eq!(btc.price_at, Some(1_793_940_375_003));
}

#[test]
fn agreements_come_from_the_offices_relations_on_the_shown_zones() {
    let snapshot = fixture();
    let eth = snapshot.market("ETH").unwrap();
    let agreement = |engine: Engine, id: &str| {
        eth.engine(engine)
            .zones()
            .iter()
            .find(|zone| zone.id == id)
            .unwrap()
            .agreement
    };
    // SHOWN v1 long against both ACTIVE v2 longs: 0.296 (overlap) and 0.654 (same).
    assert_eq!(
        agreement(Engine::V1, "v111:long:1793750400000"),
        Some(Agreement::Same)
    );
    assert_eq!(
        agreement(Engine::V2, "ETHUSDT:4h:long:1793750400000"),
        Some(Agreement::Same)
    );
    assert_eq!(
        agreement(Engine::V2, "ETHUSDT:4h:long:1793635200000"),
        Some(Agreement::Overlap)
    );
    // A v2 short only an EXTRA v1 candidate matches is not marked: that candidate is not shown.
    assert_eq!(
        agreement(Engine::V2, "ETHUSDT:4h:short:1791864000000"),
        None
    );
    assert!(eth.has_overlap());
}

#[test]
fn the_us_listed_etf_is_never_the_futures_charts() {
    // Outside LIMITED mode the office computes QQQ's v2 zones on the Yahoo ETF.
    let snapshot = edited(|root| {
        let entry = &mut root["entries"][2];
        entry.as_object_mut().unwrap().remove("gtsMode");
        let result = &mut entry["result"];
        result["source"] = "YAHOO_CASH_ETF".into();
        result["symbol"] = "QQQ".into();
        result["mode"] = "gts".into();
        entry["quote"]["price"] = 600.0.into();
    });
    let qqq = snapshot.market("QQQ").unwrap();
    assert!(matches!(
        qqq.v2,
        EngineZones::Withheld(Withheld::OtherProduct(_))
    ));
    // The price is the perpetual's (v1's), not the ETF's close.
    assert_eq!(qqq.price, Some(656.33));
    assert_eq!(qqq.v1.count(Side::Short), 3);
}

#[test]
fn a_v1_product_that_is_not_the_perpetual_is_withheld() {
    let snapshot = edited(|root| {
        root["office"]["v1"]["entries"][0]["product"]["contractType"] = "CURRENT_QUARTER".into();
    });
    assert!(matches!(
        snapshot.market("BTC").unwrap().v1,
        EngineZones::Withheld(Withheld::OtherProduct(_))
    ));
}

#[test]
fn a_stale_engine_or_upload_shows_no_zones() {
    let snapshot = edited(|root| {
        let entry = &mut root["entries"][0];
        entry["status"] = "error".into();
        entry["error"] = "INPUT_STALE_REFRESH_REQUIRED".into();
        entry["result"] = Value::Null;
    });
    assert_eq!(
        snapshot.market("BTC").unwrap().v2,
        EngineZones::Withheld(Withheld::Unavailable("INPUT_STALE_REFRESH_REQUIRED".into()))
    );
    let stale = edited(|root| {
        root["upload"] = serde_json::json!({"state": "STALE", "reason": "V2_UPLOAD_STALE"});
    });
    assert_eq!(stale.upload, Upload::Stale);
    assert!(!stale.is_current(BUILT_AT));
}

#[test]
fn the_servers_placeholder_reports_the_last_upload_it_had() {
    // `staleDocument` in trading-core's free adapter: built per request, no results.
    let body = r#"{"schema":1,"mode":"LIVE_V2_READ_ONLY","builtAt":"2026-11-06T05:00:00.000Z",
        "entries":[{"symbol":"BTC","strategy":"GTS","status":"error","quality":"stale",
            "error":"V2_UPLOAD_STALE","result":null,"freshness":{"state":"STALE"}}],
        "upload":{"state":"STALE","reason":"V2_UPLOAD_STALE",
            "lastBuiltAt":"2026-11-06T04:46:16.000Z","ageMs":840000}}"#;
    let snapshot = parse(body).unwrap();
    assert_eq!(snapshot.upload, Upload::Stale);
    assert_eq!(snapshot.built_at, 1_793_940_376_000);
    assert!(!snapshot.is_current(snapshot.built_at));
    assert!(
        snapshot
            .markets
            .iter()
            .all(|market| market.zones().next().is_none())
    );
}

#[test]
fn a_dashboard_is_current_for_the_servers_ninety_seconds() {
    let snapshot = fixture();
    assert!(snapshot.is_current(BUILT_AT + STALE_AFTER_MS));
    assert!(!snapshot.is_current(BUILT_AT + STALE_AFTER_MS + 1));
}

#[test]
fn a_build_time_beyond_the_clocks_drift_ahead_is_not_current() {
    let snapshot = fixture();
    // The office's clock a little ahead of this device's: still shown.
    assert!(snapshot.is_current(BUILT_AT - MAX_CLOCK_AHEAD_MS));
    // Further ahead (a wrong clock, or an answer that is not what it says): never shown, however
    // long it would otherwise stay "fresh".
    assert!(!snapshot.is_current(BUILT_AT - MAX_CLOCK_AHEAD_MS - 1));
    assert!(!snapshot.is_current(BUILT_AT - 86_400_000));
}

#[test]
fn more_zones_than_the_office_shows_is_a_malformed_answer() {
    let snapshot = edited(|root| {
        let long = root["entries"][1]["result"]["zones"]["long"].clone();
        let list = root["entries"][1]["result"]["zones"]["long"]
            .as_array_mut()
            .unwrap();
        list.extend(long.as_array().unwrap().iter().cloned());
    });
    assert_eq!(
        snapshot.market("ETH").unwrap().v2,
        EngineZones::Withheld(Withheld::Malformed)
    );
}

#[test]
fn a_body_that_is_not_the_dashboard_is_refused() {
    assert_eq!(parse("<html>Sign in</html>"), Err(ParseError::NotJson));
    assert_eq!(
        parse(r#"{"schema":1,"mode":"OTHER","builtAt":"2026-11-06T04:46:15.728Z"}"#),
        Err(ParseError::NotDashboard)
    );
}

#[test]
fn distance_is_zero_inside_and_a_share_of_the_price_outside() {
    let zone = Zone {
        id: "z".into(),
        engine: Engine::V2,
        side: Side::Short,
        low: 110.0,
        high: 120.0,
        grade: None,
        confirmed_at: None,
        agreement: None,
        pay: None,
    };
    assert_eq!(zone.distance(115.0), 0.0);
    assert!((zone.distance(100.0) - 0.1).abs() < 1e-12);
    assert!((zone.distance(125.0) - 0.04).abs() < 1e-12);
    assert!(zone.distance(0.0).is_nan());
}

#[test]
fn only_the_binance_perpetual_is_an_office_chart() {
    assert_eq!(
        symbol_for_chart(DataSource::Binance, "BTCUSDT.P"),
        Some("BTC")
    );
    assert_eq!(
        symbol_for_chart(DataSource::Binance, "ewyusdt.p"),
        Some("EWY")
    );
    assert_eq!(symbol_for_chart(DataSource::Binance, "BTCUSDT"), None);
    assert_eq!(symbol_for_chart(DataSource::Bybit, "BTCUSDT.P"), None);
    assert_eq!(symbol_for_chart(DataSource::Yahoo, "QQQ"), None);
    assert_eq!(symbol_for_chart(DataSource::Binance, "SOLUSDT.P"), None);
    assert_eq!(futures_instrument("QQQ").symbol, "QQQUSDT.P");
}

#[test]
fn a_futures_chart_draws_the_zones_of_the_engines_switched_on() {
    let snapshot = fixture();
    let all = |_| true;
    let ChartLayer::Zones(zones) =
        chart_layer(&snapshot, DataSource::Binance, "ETHUSDT.P", false, all)
    else {
        panic!("ETH's perpetual has zones");
    };
    // v1: 1 long + 3 short; v2: 2 long + 2 short.
    assert_eq!(zones.len(), 8);
    let ChartLayer::Zones(v2) = chart_layer(
        &snapshot,
        DataSource::Binance,
        "ETHUSDT.P",
        false,
        |engine| engine == Engine::V2,
    ) else {
        panic!("v2 alone");
    };
    assert_eq!(v2.len(), 4);
    assert!(v2.iter().all(|zone| zone.engine == Engine::V2));
    assert_eq!(
        chart_layer(&snapshot, DataSource::Binance, "ETHUSDT.P", false, |_| {
            false
        }),
        ChartLayer::Nothing
    );
}

#[test]
fn the_spot_pair_and_other_venues_draw_nothing() {
    let snapshot = fixture();
    for (source, symbol) in [
        (DataSource::Binance, "BTCUSDT"),
        (DataSource::Bybit, "BTCUSDT.P"),
        (DataSource::Yahoo, "QQQ"),
        (DataSource::Yahoo, "EWY"),
    ] {
        assert_eq!(
            chart_layer(&snapshot, source, symbol, false, |_| true),
            ChartLayer::Nothing,
            "{source:?} {symbol}"
        );
    }
}

#[test]
fn a_replay_hides_the_zones_whatever_bar_it_has_reached() {
    let snapshot = fixture();
    let layer = |replaying| {
        chart_layer(
            &snapshot,
            DataSource::Binance,
            "BTCUSDT.P",
            replaying,
            |_| true,
        )
    };
    // A dashboard is live: a replay, even one past the dashboard's own time, never shows it.
    assert_eq!(layer(true), ChartLayer::HiddenInReplay);
    // The replay ended: the same snapshot's zones are back.
    assert!(matches!(layer(false), ChartLayer::Zones(_)));
    // A chart that is not the office's draws nothing, replay or not.
    assert_eq!(
        chart_layer(&snapshot, DataSource::Binance, "BTCUSDT", true, |_| true),
        ChartLayer::Nothing
    );
}

/// The index of `symbol`'s GTS entry in the list at `pointer`.
fn gts_index(root: &Value, pointer: &str, symbol: &str) -> usize {
    root.pointer(pointer)
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .position(|entry| entry["symbol"] == symbol && entry["strategy"] == "GTS")
        .unwrap()
}

fn v2_with(symbol: &str, edit: impl Fn(&mut Value)) -> EngineZones {
    let snapshot = edited(|root| {
        let index = gts_index(root, "/entries", symbol);
        edit(&mut root["entries"][index]);
    });
    snapshot.market(symbol).unwrap().v2.clone()
}

fn v1_with(symbol: &str, edit: impl Fn(&mut Value)) -> EngineZones {
    let snapshot = edited(|root| {
        let index = gts_index(root, "/office/v1/entries", symbol);
        edit(&mut root["office"]["v1"]["entries"][index]);
    });
    snapshot.market(symbol).unwrap().v1.clone()
}

fn is_other_product(zones: &EngineZones) -> bool {
    matches!(zones, EngineZones::Withheld(Withheld::OtherProduct(_)))
}

const MALFORMED: EngineZones = EngineZones::Withheld(Withheld::Malformed);

#[test]
fn each_market_has_its_own_kind_of_perpetual() {
    assert_eq!(contract_type("BTC"), "PERPETUAL");
    assert_eq!(contract_type("ETH"), "PERPETUAL");
    assert_eq!(contract_type("QQQ"), "TRADIFI_PERPETUAL");
    assert_eq!(contract_type("EWY"), "TRADIFI_PERPETUAL");
    // The fixture's four markets, both engines, pass as the office wrote them.
    let snapshot = fixture();
    for symbol in SYMBOLS {
        let market = snapshot.market(symbol).unwrap();
        assert!(matches!(market.v1, EngineZones::Ready(_)), "{symbol} v1");
        assert!(matches!(market.v2, EngineZones::Ready(_)), "{symbol} v2");
    }
}

#[test]
fn the_etfs_v2_zones_need_the_futures_contract_and_both_limited_marks() {
    for symbol in ["QQQ", "EWY"] {
        // The entry's LIMITED mark gone: the result says LIMITED, the entry does not.
        let unmarked = v2_with(symbol, |entry| {
            entry.as_object_mut().unwrap().remove("gtsMode");
        });
        assert_eq!(unmarked, MALFORMED, "{symbol} without the entry's mark");
        // The result's mark gone: the entry says LIMITED, the result does not.
        let result_unmarked = v2_with(symbol, |entry| entry["result"]["mode"] = "gts".into());
        assert_eq!(
            result_unmarked, MALFORMED,
            "{symbol} without the result's mark"
        );
        // Neither mark: a full GTS run, which reads the ETF, never the perpetual.
        let full = v2_with(symbol, |entry| {
            entry.as_object_mut().unwrap().remove("gtsMode");
            entry["result"]["mode"] = "gts".into();
        });
        assert!(is_other_product(&full), "{symbol} without LIMITED");
        // LIMITED on another venue's or another market's contract.
        let spot = v2_with(symbol, |entry| {
            entry["result"]["source"] = "BINANCE_SPOT".into();
        });
        assert!(is_other_product(&spot), "{symbol} spot");
        let other = v2_with(symbol, |entry| {
            entry["result"]["symbol"] = "SPYUSDT".into();
        });
        assert!(is_other_product(&other), "{symbol} another contract");
        // The contract a plain perpetual instead of the TradFi one.
        let crypto_kind = v2_with(symbol, |entry| {
            entry["result"]["marketData"]["contractType"] = "PERPETUAL".into();
        });
        assert!(is_other_product(&crypto_kind), "{symbol} contract type");
        // The contract's kind missing.
        let no_kind = v2_with(symbol, |entry| {
            entry["result"]["marketData"]
                .as_object_mut()
                .unwrap()
                .remove("contractType");
        });
        assert_eq!(no_kind, MALFORMED, "{symbol} without its contract type");
        // An unknown mark.
        let odd = v2_with(symbol, |entry| entry["gtsMode"] = "FULL".into());
        assert_eq!(odd, MALFORMED, "{symbol} unknown mark");
    }
}

#[test]
fn the_crypto_v2_zones_are_the_plain_perpetuals() {
    for symbol in ["BTC", "ETH"] {
        // Marked LIMITED: the office never runs a crypto pair so.
        let limited = v2_with(symbol, |entry| {
            entry["gtsMode"] = "LIMITED".into();
            entry["result"]["mode"] = "gts-limited".into();
        });
        assert!(is_other_product(&limited), "{symbol} LIMITED");
        // A TradFi contract's data on a crypto pair.
        let tradfi = v2_with(symbol, |entry| {
            entry["result"]["marketData"] =
                serde_json::json!({"contractType": "TRADIFI_PERPETUAL"});
        });
        assert!(is_other_product(&tradfi), "{symbol} TradFi");
        // Its own kind written out is accepted.
        let plain = v2_with(symbol, |entry| {
            entry["result"]["marketData"] = serde_json::json!({"contractType": "PERPETUAL"});
        });
        assert!(matches!(plain, EngineZones::Ready(_)), "{symbol} PERPETUAL");
    }
}

#[test]
fn a_v2_result_without_its_product_fields_is_malformed() {
    for field in ["source", "symbol", "mode"] {
        let zones = v2_with("BTC", |entry| {
            entry["result"].as_object_mut().unwrap().remove(field);
        });
        assert_eq!(zones, MALFORMED, "{field}");
    }
    let unknown_mode = v2_with("BTC", |entry| entry["result"]["mode"] = "hrs".into());
    assert_eq!(unknown_mode, MALFORMED);
}

#[test]
fn a_v1_product_of_the_wrong_kind_or_without_its_fields_is_withheld() {
    // Each market's contract type is its own: the crypto pair's kind on an ETF and back.
    let qqq = v1_with("QQQ", |entry| {
        entry["product"]["contractType"] = "PERPETUAL".into();
    });
    assert!(is_other_product(&qqq));
    let btc = v1_with("BTC", |entry| {
        entry["product"]["contractType"] = "TRADIFI_PERPETUAL".into();
    });
    assert!(is_other_product(&btc));
    let venue = v1_with("ETH", |entry| entry["product"]["venue"] = "BYBIT".into());
    assert!(is_other_product(&venue));
    for field in ["venue", "symbol", "currency", "contractType"] {
        let zones = v1_with("EWY", |entry| {
            entry["product"].as_object_mut().unwrap().remove(field);
        });
        assert_eq!(zones, MALFORMED, "{field}");
    }
    let no_product = v1_with("BTC", |entry| {
        entry.as_object_mut().unwrap().remove("product");
    });
    assert_eq!(no_product, MALFORMED);
}

#[test]
fn commentary_cannot_reassign_a_zone_or_extend_a_quote() {
    let unedited = fixture();
    let btc = unedited.market("BTC").unwrap();
    let zone = &btc.v2.zones()[0];
    let at = btc.price_at.unwrap();
    let expires = at + STALE_AFTER_MS;
    let desk = serde_json::json!([{"s":"BTC","at":at,"expires":expires,"price":btc.price,
        "notes":[{"id":zone.id,"v":2,"side":"long","focus":"Support","test":"Recover",
        "invalid":"Below","gpt":{"reading":"Invalid source","test":"Watch","at":at}}]}]);
    let with_desk = edited(|root| root["officeDesk"] = desk.clone());
    let notes = &with_desk.market("BTC").unwrap().notes;
    assert_eq!(notes.len(), 1);
    assert!(notes[0].gpt.is_none());
    assert!(notes[0].matches(zone, expires - 1));
    assert!(!notes[0].matches(zone, expires));
    assert!(!notes[0].matches(&btc.v1.zones()[0], at));
    for (path, wrong) in [
        ("/0/at", (at - 1).into()),
        ("/0/expires", (expires + 1).into()),
        ("/0/price", 1.into()),
        ("/0/notes/0/side", "short".into()),
        ("/0/notes/0/id", "OTHER".into()),
        ("/0/notes/0/v", 1.into()),
    ] {
        let bad = edited(|root| {
            root["officeDesk"] = desk.clone();
            *root["officeDesk"].pointer_mut(path).unwrap() = wrong;
        });
        assert_eq!(bad.market("BTC").unwrap(), btc);
    }
    let stale = edited(|root| {
        root["officeDesk"] = desk;
        root["upload"] = serde_json::json!({"state":"STALE"});
    });
    assert!(stale.market("BTC").unwrap().notes.is_empty());
}
