use super::*;

#[test]
fn only_an_https_address_receives_the_token() {
    assert!(valid_url("https://office.example.workers.dev"));
    assert!(valid_url("  https://office.example.com/  "));
    assert!(!valid_url("http://office.example.com"));
    assert!(!valid_url("https://"));
    assert!(!valid_url("office.example.com"));
    assert!(!valid_url("https://office example.com"));
}

#[test]
fn the_dashboard_is_at_the_workers_api_path() {
    let connection = Connection {
        url: "https://office.example.com/".into(),
        client_id: "id".into(),
    };
    assert_eq!(
        connection.dashboard_url(),
        "https://office.example.com/api/dashboard"
    );
}

#[test]
fn access_refusals_and_its_sign_in_page_read_as_unauthorized() {
    assert_eq!(classify_status(401), FetchError::Unauthorized);
    assert_eq!(classify_status(403), FetchError::Unauthorized);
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
fn the_secret_never_shows_in_debug_output() {
    let credentials = Credentials {
        connection: Connection {
            url: "https://office.example.com".into(),
            client_id: "client".into(),
        },
        secret: "very-secret-value".into(),
    };
    assert!(!format!("{credentials:?}").contains("very-secret-value"));
}

#[test]
fn a_connection_needs_an_address_and_a_client_id() {
    let mut connection = Connection {
        url: "https://office.example.com".into(),
        client_id: String::new(),
    };
    assert!(!connection.is_complete());
    connection.client_id = "client.access".into();
    assert!(connection.is_complete());
}
