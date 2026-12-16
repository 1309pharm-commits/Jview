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
        chart_layer(&snapshot, DataSource::Binance, "ETHUSDT.P", None, all)
    else {
        panic!("ETH's perpetual has zones");
    };
    // v1: 1 long + 3 short; v2: 2 long + 2 short.
    assert_eq!(zones.len(), 8);
    let ChartLayer::Zones(v2) = chart_layer(
        &snapshot,
        DataSource::Binance,
        "ETHUSDT.P",
        None,
        |engine| engine == Engine::V2,
    ) else {
        panic!("v2 alone");
    };
    assert_eq!(v2.len(), 4);
    assert!(v2.iter().all(|zone| zone.engine == Engine::V2));
    assert_eq!(
        chart_layer(&snapshot, DataSource::Binance, "ETHUSDT.P", None, |_| false),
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
            chart_layer(&snapshot, source, symbol, None, |_| true),
            ChartLayer::Nothing,
            "{source:?} {symbol}"
        );
    }
}

#[test]
fn a_replay_before_the_dashboard_hides_its_zones() {
    let snapshot = fixture();
    assert_eq!(
        chart_layer(
            &snapshot,
            DataSource::Binance,
            "BTCUSDT.P",
            Some(BUILT_AT - 1),
            |_| true
        ),
        ChartLayer::HiddenInReplay
    );
    // A replay that has reached the dashboard's time shows them.
    assert!(matches!(
        chart_layer(
            &snapshot,
            DataSource::Binance,
            "BTCUSDT.P",
            Some(BUILT_AT),
            |_| true
        ),
        ChartLayer::Zones(_)
    ));
}
