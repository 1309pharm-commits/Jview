use super::*;
use crate::model::office::{STALE_AFTER_MS, Upload};

fn connection(url: &str, client_id: &str) -> Connection {
    Connection {
        url: url.into(),
        client_id: client_id.into(),
        ..Connection::default()
    }
}

#[test]
fn only_an_https_address_receives_the_token() {
    assert!(origin("https://office.example.workers.dev").is_ok());
    assert!(origin("  https://office.example.com/  ").is_ok());
    assert!(origin("http://office.example.com").is_err());
    assert!(origin("https://").is_err());
    assert!(origin("office.example.com").is_err());
    assert!(origin("https://office example.com").is_err());
}

#[test]
fn the_address_is_read_with_the_uri_parser_down_to_its_origin() {
    for (url, expected) in [
        (
            "https://office.example.com",
            Ok("https://office.example.com"),
        ),
        (
            "HTTPS://Office.Example.COM/",
            Ok("https://office.example.com"),
        ),
        (
            "https://office.example.com:443",
            Ok("https://office.example.com"),
        ),
        (
            "https://office.example.com:8443/",
            Ok("https://office.example.com:8443"),
        ),
        ("http://office.example.com", Err(AddressError::NotHttps)),
        ("ftp://office.example.com", Err(AddressError::NotHttps)),
        ("office.example.com", Err(AddressError::NotHttps)),
        ("//office.example.com", Err(AddressError::NotHttps)),
        (
            "https://user:pass@office.example.com",
            Err(AddressError::UserInfo),
        ),
        (
            "https://user@office.example.com",
            Err(AddressError::UserInfo),
        ),
        (
            "https://office.example.com/api/dashboard",
            Err(AddressError::Path),
        ),
        ("https://office.example.com/x", Err(AddressError::Path)),
        (
            "https://office.example.com/?next=evil",
            Err(AddressError::Query),
        ),
        ("https://office.example.com?", Err(AddressError::Query)),
        (
            "https://office.example.com/#top",
            Err(AddressError::Fragment),
        ),
        ("https://office.example.com:", Err(AddressError::Invalid)),
        ("https://office.example.com:0", Err(AddressError::Invalid)),
        (
            "https://office.example.com:99999",
            Err(AddressError::Invalid),
        ),
        ("https://of%66ice.example.com", Err(AddressError::Invalid)),
        ("https://office.exa mple.com", Err(AddressError::Invalid)),
        (
            "https://office.example.com\n",
            Ok("https://office.example.com"),
        ),
        (
            "https://office.example.com\u{0}x",
            Err(AddressError::Invalid),
        ),
        ("", Err(AddressError::Invalid)),
    ] {
        assert_eq!(origin(url).as_deref(), expected.as_deref(), "{url:?}");
    }
}

#[test]
fn the_dashboard_is_at_the_workers_api_path() {
    assert_eq!(
        connection("https://office.example.com/", "id").dashboard_url(),
        Some("https://office.example.com/api/dashboard".to_owned())
    );
    assert_eq!(
        connection("http://office.example.com", "id").dashboard_url(),
        None
    );
}

#[test]
fn access_refusals_its_sign_in_page_and_redirects_read_as_unauthorized() {
    for status in [301, 302, 303, 307, 308, 401, 403] {
        assert_eq!(
            classify_status(status),
            FetchError::Unauthorized,
            "{status}"
        );
    }
    assert_eq!(classify_status(503), FetchError::Server(503));
    assert_eq!(
        read_body("<!DOCTYPE html><title>Sign in ・ Cloudflare Access</title>"),
        Err(FetchError::Unauthorized)
    );
    assert_eq!(
        read_body(r#"{"error":"V2_DASHBOARD_UNAVAILABLE"}"#),
        Err(FetchError::NotDashboard(ParseError::NotDashboard))
    );
}

#[test]
fn the_secret_never_shows_in_debug_output_or_errors() {
    let credentials = Credentials {
        connection: connection("https://office.example.com", "client"),
        secret: "very-secret-value".into(),
    };
    assert!(!format!("{credentials:?}").contains("very-secret-value"));
    for error in [
        FetchError::NotConfigured,
        FetchError::Unauthorized,
        FetchError::Server(500),
        FetchError::Offline("timed out".into()),
    ] {
        assert!(!format!("{error} {error:?}").contains("very-secret-value"));
    }
}

#[test]
fn a_connection_needs_an_address_and_a_client_id() {
    let mut connection = connection("https://office.example.com", "");
    assert!(!connection.is_complete());
    connection.client_id = "client.access".into();
    assert!(connection.is_complete());
}

/// Every step against one store and the in-memory secret (tests never reach the system's store),
/// in order: the secret is one value for the whole process.
#[test]
fn a_secret_goes_only_to_the_address_and_client_id_it_was_entered_for() {
    let store = Store::open_in_memory().unwrap();
    let first = connection("https://office.example.com/", "client.access");
    assert!(
        save(&store, &first, "").is_err(),
        "no secret was ever entered"
    );
    assert!(credentials(&store).is_none());

    save(&store, &first, "  s3cr3t  ").unwrap();
    let saved = credentials(&store).unwrap();
    assert_eq!(saved.connection.url, "https://office.example.com");
    assert_eq!(saved.secret, "s3cr3t");
    // An empty secret keeps the saved one for the same address and client id.
    save(
        &store,
        &connection("https://OFFICE.example.com:443", "client.access"),
        "",
    )
    .unwrap();
    assert_eq!(credentials(&store).unwrap().secret, "s3cr3t");

    // Another server, another port or another client id: refused without a new secret, and the
    // saved connection is left as it was.
    for other in [
        connection("https://evil.example.com", "client.access"),
        connection("https://office.example.com:8443", "client.access"),
        connection("https://office.example.com", "other.access"),
    ] {
        assert!(save(&store, &other, "").is_err(), "{other:?}");
        let kept = credentials(&store).unwrap();
        assert_eq!(kept.connection.url, "https://office.example.com");
        assert_eq!(kept.connection.client_id, "client.access");
    }

    // A connection edited behind the app's back (or saved by an older build) names no secret.
    let mut edited = Connection::load(&store);
    edited.url = "https://evil.example.com".into();
    store.set_setting(CONNECTION_KEY, &edited).unwrap();
    assert!(credentials(&store).is_none());
    let stolen = Credentials {
        connection: edited,
        secret: "s3cr3t".into(),
    };
    assert_eq!(fetch(&stolen), Err(FetchError::NotConfigured));

    // A new address with its own secret is connected; forgetting drops both.
    save(
        &store,
        &connection("https://new.example.com", "client.access"),
        "n3w",
    )
    .unwrap();
    assert_eq!(credentials(&store).unwrap().secret, "n3w");
    assert!(
        save(
            &store,
            &connection("http://new.example.com", "client.access"),
            "n3w"
        )
        .is_err()
    );
    forget(&store).unwrap();
    assert!(credentials(&store).is_none());
}

#[test]
fn the_office_settings_never_sync() {
    use crate::sync::record::policy::{SettingPolicy, setting_policy};
    for key in [CONNECTION_KEY, SECRET_SETTING_KEY, ENGINES_KEY] {
        assert_eq!(setting_policy(key), SettingPolicy::Local, "{key}");
    }
}

fn dashboard(built_at: i64) -> OfficeSnapshot {
    OfficeSnapshot {
        built_at,
        upload: Upload::Current,
        markets: Vec::new(),
        screen: None,
        local: false,
    }
}

#[test]
fn a_network_failure_keeps_the_zones_only_while_they_are_current() {
    let mut feed = Feed::default();
    feed.take(Ok(dashboard(1_000)), 1_000);
    feed.take(Err(FetchError::Offline("timed out".into())), 31_000);
    assert!(matches!(
        feed.status,
        Status::Failed(FetchError::Offline(_))
    ));
    assert!(feed.current(1_000 + STALE_AFTER_MS).is_some());
    assert!(feed.current(1_000 + STALE_AFTER_MS + 1).is_none());
    feed.take(Err(FetchError::Server(503)), 61_000);
    assert!(feed.current(61_000).is_some());
    assert!(feed.current(1_000 + STALE_AFTER_MS + 1).is_none());
}

#[test]
fn a_refused_token_or_a_dropped_setup_hides_the_zones_at_once() {
    let mut feed = Feed::default();
    feed.take(Ok(dashboard(1_000)), 1_000);
    feed.take(Err(FetchError::Unauthorized), 2_000);
    assert_eq!(feed.status, Status::Failed(FetchError::Unauthorized));
    assert!(feed.snapshot.is_none());
    assert!(feed.current(2_000).is_none());

    feed.take(Ok(dashboard(3_000)), 3_000);
    assert!(feed.current(3_000).is_some());
    feed.take(Err(FetchError::NotConfigured), 4_000);
    assert!(feed.snapshot.is_none());
    assert_eq!(feed.status, Status::NotConfigured);
}

#[test]
fn a_stale_upload_shows_no_zones_even_when_just_received() {
    let mut feed = Feed::default();
    feed.take(
        Ok(OfficeSnapshot {
            upload: Upload::Stale,
            ..dashboard(1_000)
        }),
        1_000,
    );
    assert_eq!(feed.status, Status::Connected);
    assert!(feed.current(1_000).is_none());
}

#[test]
fn where_the_token_is_not_allowed_it_is_neither_saved_nor_sent() {
    let store = Store::open_in_memory().unwrap();
    let wanted = connection("https://office.example.com", "client.access");
    assert!(save_on(&store, &wanted, "s3cr3t", false).is_err());
    assert_eq!(
        Connection::load(&store),
        Connection::default(),
        "nothing was written"
    );
    // A complete connection left from before is not used either.
    store
        .set_setting(
            CONNECTION_KEY,
            &Connection {
                secret_for: binding("https://office.example.com", "client.access"),
                ..wanted
            },
        )
        .unwrap();
    assert!(credentials_on(&store, false).is_none());
    assert_eq!(
        TOKEN_ALLOWED,
        cfg!(any(
            target_os = "android",
            target_os = "macos",
            target_os = "linux",
            windows
        ))
    );
    store
        .set_setting(SECRET_SETTING_KEY, &"legacy-plaintext")
        .unwrap();
    assert_ne!(read_secret(&store).as_deref(), Some("legacy-plaintext"));
}

#[test]
fn a_body_the_server_keeps_fresh_by_heartbeats_still_ages_by_its_own_build_time() {
    // When the PC's next result differs only in its read-time fields (`builtAt`, ages), it sends
    // a heartbeat instead of the body: the Worker keeps serving the old body, unchanged and
    // without an `upload` block, as fresh. That body says when its zones were computed, and
    // only that counts here: past the ninety seconds the zones are hidden, though the server
    // answered and calls the upload fresh.
    let body = r#"{"schema":1,"mode":"LIVE_V2_READ_ONLY",
        "builtAt":"2026-11-06T04:46:15.728Z","entries":[]}"#;
    let built_at = 1_793_940_375_728;
    let mut feed = Feed::default();
    feed.take(
        office::parse(body).map_err(|_| FetchError::Server(0)),
        built_at + 120_000,
    );
    assert_eq!(feed.status, Status::Connected);
    let snapshot = feed.snapshot.clone().unwrap();
    assert_eq!(snapshot.upload, Upload::Current);
    assert_eq!(snapshot.built_at, built_at);
    assert!(feed.current(built_at + STALE_AFTER_MS).is_some());
    assert!(feed.current(built_at + 120_000).is_none());
}
