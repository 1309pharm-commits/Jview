//! The Jangssi Labor Office's dashboard: where it is, how the app proves who it is, the fetch, and
//! the last answer every view and chart reads.
//!
//! The office's Worker sits behind Cloudflare Access. The app signs its requests with an Access
//! *service token* (a client id and secret made for reading), never the PC uploader's write key:
//! the Worker's only write path needs that key, and the app never holds it. The address and the
//! client id are this device's own settings (`office.connection`, unsynced); the secret goes to
//! the system's secret store where there is one (Windows Credential Manager, the macOS Keychain,
//! the Secret Service, or a private encrypted file protected by Android Keystore).
//! None of these keys syncs (`sync::record::policy`).
//!
//! The secret only ever goes to the address and client id it was entered with: the connection
//! records that pair, and a secret saved for another one is never sent. The request is HTTPS only
//! and follows no redirect (`http::get_raw_credentialed`).
//!
//! The fetch runs on a worker (`host::office` schedules it); the answer is parsed there and
//! published here as an `Arc`, so a frame only clones a pointer.

#[cfg(test)]
mod tests;

use crate::i18n::tr;
use crate::model::office::{self, Engine, OfficeSnapshot, ParseError};
use crate::service::keychain::webhook_secrets::{Scope, is_disabled, platform};
use crate::service::net::http;
use crate::store::Store;
use degenview_market_core::lock::{lock, read, write};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use ureq::http::Uri;

const CONNECTION_KEY: &str = "office.connection";
const ENGINES_KEY: &str = "office.engines";
/// Legacy setting name, reserved by the sync exclusion test.
#[cfg(test)]
const SECRET_SETTING_KEY: &str = "office.access_secret";
const SECRET_SCOPE: Scope = Scope {
    service: "es.nico.degenview.office",
    shared_group: false,
};
const SECRET_ACCOUNT: &str = "access-client-secret-v1";
/// The dashboard is a few megabytes of JSON once inflated.
const MAX_BODY_BYTES: u64 = 32 * 1024 * 1024;

/// Where the office is and the service token's public half.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Connection {
    /// The Worker's origin, `https://host[:port]`.
    pub url: String,
    /// The Access service token's client id.
    pub client_id: String,
    /// The origin and client id the saved secret was entered with ([`binding`]); empty while no
    /// secret was. The secret goes nowhere else.
    pub secret_for: String,
}

impl Connection {
    pub fn load(store: &Store) -> Self {
        store.setting(CONNECTION_KEY).unwrap_or_default()
    }

    pub fn is_complete(&self) -> bool {
        origin(&self.url).is_ok() && !self.client_id.trim().is_empty()
    }

    /// The dashboard's address, while the address is one the token may go to.
    fn dashboard_url(&self) -> Option<String> {
        origin(&self.url)
            .ok()
            .map(|origin| format!("{origin}/api/dashboard"))
    }

    /// Whether the saved secret was entered for this address and client id.
    fn secret_is_for_it(&self) -> bool {
        origin(&self.url).is_ok_and(|origin| self.secret_for == binding(&origin, &self.client_id))
    }
}

/// What the saved secret is tied to: the origin and the client id, together.
fn binding(origin: &str, client_id: &str) -> String {
    format!("{origin} {}", client_id.trim())
}

/// Why an address is not one the token may go to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AddressError {
    /// Not `https://`: the secret would cross the network in the clear.
    NotHttps,
    /// Unparsable, no host, an empty or zero port, or a host with escapes or spaces.
    Invalid,
    /// `user:password@` before the host.
    UserInfo,
    /// A path other than `/`: the app adds `/api/dashboard` itself.
    Path,
    Query,
    Fragment,
}

/// The office's origin, `https://host[:port]` with the host in lower case and the default port
/// left out, read with the URI parser: the one address the token is sent to.
pub fn origin(url: &str) -> Result<String, AddressError> {
    let text = url.trim();
    if text.is_empty() || text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AddressError::Invalid);
    }
    if text.contains('#') {
        return Err(AddressError::Fragment);
    }
    let uri: Uri = text.parse().map_err(|_| AddressError::Invalid)?;
    match uri.scheme_str() {
        Some(scheme) if scheme.eq_ignore_ascii_case("https") => {}
        _ => return Err(AddressError::NotHttps),
    }
    let authority = uri.authority().ok_or(AddressError::Invalid)?;
    if authority.as_str().contains('@') {
        return Err(AddressError::UserInfo);
    }
    let host = authority.host();
    if host.is_empty() || host.contains('%') {
        return Err(AddressError::Invalid);
    }
    // The port as written: the parser takes any digits, but gives no number for one past 65535.
    let port = match authority.as_str().strip_prefix(host) {
        Some("") => None,
        Some(written) => match written.strip_prefix(':').map(str::parse::<u16>) {
            Some(Ok(port)) if port != 0 => Some(port),
            _ => return Err(AddressError::Invalid),
        },
        None => return Err(AddressError::Invalid),
    };
    if uri.query().is_some() || text.contains('?') {
        return Err(AddressError::Query);
    }
    if !matches!(uri.path(), "" | "/") {
        return Err(AddressError::Path);
    }
    let port = match port {
        None | Some(443) => String::new(),
        Some(port) => format!(":{port}"),
    };
    Ok(format!("https://{}{port}", host.to_ascii_lowercase()))
}

/// What a fetch needs: the connection and the secret, read on the worker.
#[derive(Clone)]
pub struct Credentials {
    pub connection: Connection,
    secret: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("connection", &self.connection)
            .finish_non_exhaustive()
    }
}

/// Only platforms with a native secret store may use this connection.
pub const TOKEN_ALLOWED: bool = cfg!(any(
    target_os = "android",
    target_os = "macos",
    target_os = "linux",
    windows
));
static MEMORY_SECRET: Mutex<Option<String>> = Mutex::new(None);

fn in_memory() -> bool {
    cfg!(test) || (!cfg!(target_os = "android") && is_disabled())
}

fn read_secret(_: &Store) -> Option<String> {
    if in_memory() {
        return lock(&MEMORY_SECRET).clone();
    }
    platform::read(SECRET_SCOPE, SECRET_ACCOUNT)
}

fn write_secret(_: &Store, secret: &str) -> Result<(), String> {
    if in_memory() {
        *lock(&MEMORY_SECRET) = Some(secret.to_owned());
        return Ok(());
    }
    platform::write(SECRET_SCOPE, SECRET_ACCOUNT, secret).map_err(|error| error.to_string())
}

fn delete_secret(_: &Store) -> Result<(), String> {
    if in_memory() {
        *lock(&MEMORY_SECRET) = None;
        return Ok(());
    }
    platform::delete(SECRET_SCOPE, SECRET_ACCOUNT).map_err(|error| error.to_string())
}

pub fn save(store: &Store, connection: &Connection, secret: &str) -> Result<(), String> {
    save_on(store, connection, secret, TOKEN_ALLOWED)
}

fn save_on(
    store: &Store,
    connection: &Connection,
    secret: &str,
    token_allowed: bool,
) -> Result<(), String> {
    if !token_allowed {
        return Err(tr!("The office connection is not available on Android yet").to_owned());
    }
    let origin = origin(&connection.url).map_err(|_| {
        tr!("Enter only the office's https:// address, without a path, query, # or login")
            .to_owned()
    })?;
    let client_id = connection.client_id.trim();
    if client_id.is_empty() {
        return Err(tr!("Enter the client ID").to_owned());
    }
    let wanted = binding(&origin, client_id);
    let connection = |secret_for: &str| Connection {
        url: origin.clone(),
        client_id: client_id.to_owned(),
        secret_for: secret_for.to_owned(),
    };
    let put = |connection: &Connection| {
        store
            .set_setting(CONNECTION_KEY, connection)
            .map_err(|error| could_not_save(error.to_string()))
    };
    let secret = secret.trim();
    if secret.is_empty() {
        if Connection::load(store).secret_for != wanted {
            return Err(
                tr!("A new address or client ID needs its secret entered again").to_owned(),
            );
        }
        return put(&connection(&wanted));
    }
    // The new address first, naming no secret, then the secret, then the pair: a failure at any
    // step leaves a connection that names no secret, so nothing is sent until it is saved again.
    put(&connection(""))?;
    write_secret(store, secret).map_err(could_not_save)?;
    put(&connection(&wanted))
}

fn could_not_save(error: String) -> String {
    tr!("Could not save: {error}", error = error)
}

/// Forgets the connection and its secret.
pub fn forget(store: &Store) -> Result<(), String> {
    store
        .remove_setting(CONNECTION_KEY)
        .map_err(|error| error.to_string())?;
    delete_secret(store)
}

/// The saved connection with its secret, or `None` while either is missing or the secret was
/// entered for another address or client id. May block on the system's store: call it on a
/// worker.
pub fn credentials(store: &Store) -> Option<Credentials> {
    credentials_on(store, TOKEN_ALLOWED)
}

fn credentials_on(store: &Store, token_allowed: bool) -> Option<Credentials> {
    if !token_allowed {
        return None;
    }
    let connection = Connection::load(store);
    if !connection.is_complete() || !connection.secret_is_for_it() {
        return None;
    }
    let secret = read_secret(store).filter(|secret| !secret.trim().is_empty())?;
    Some(Credentials { connection, secret })
}

/// Why a fetch gave no dashboard.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum FetchError {
    /// No address, client id or secret is saved.
    #[error("not set up")]
    NotConfigured,
    /// The network failed or the server did not answer.
    #[error("{0}")]
    Offline(String),
    /// Access refused the token, answered with its sign-in page, or redirected (never followed).
    #[error("access refused")]
    Unauthorized,
    /// The Worker answered with an error status.
    #[error("HTTP {0}")]
    Server(u16),
    /// The body is not the office's dashboard.
    #[error("{0}")]
    NotDashboard(ParseError),
}

/// Fetches and reads the dashboard. Blocking: runs on a worker.
pub fn fetch(credentials: &Credentials) -> Result<OfficeSnapshot, FetchError> {
    if !credentials.connection.secret_is_for_it() {
        return Err(FetchError::NotConfigured);
    }
    let url = credentials
        .connection
        .dashboard_url()
        .ok_or(FetchError::NotConfigured)?;
    let headers = [
        (
            "CF-Access-Client-Id",
            credentials.connection.client_id.trim(),
        ),
        ("CF-Access-Client-Secret", credentials.secret.trim()),
        ("Accept", "application/json"),
    ];
    let answer =
        http::get_raw_credentialed(&url, &headers, MAX_BODY_BYTES).map_err(
            |error| match error {
                http::Error::Status(status) => classify_status(status),
                other => FetchError::Offline(other.to_string()),
            },
        )?;
    if answer.status != 200 {
        return Err(classify_status(answer.status));
    }
    read_body(&answer.body)
}

/// Explicit Windows-only local equity monitor. Never loads a dashboard fixture.
/// A configured remote connection always wins. The sidecar must keep its pulse fresh.
pub(crate) fn local_screen() -> Result<OfficeSnapshot, FetchError> {
    #[cfg(windows)]
    if std::env::var_os("JVIEW_EQUITY_MONITOR").as_deref() == Some(std::ffi::OsStr::new("1")) {
        let offline = || FetchError::Offline("local screen".to_owned());
        let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or_else(offline)?)
            .join("ZoneNexusV2FreeUploader")
            .join("pilot");
        let path = dir.join("pulse.json");
        if std::fs::metadata(&path).map_err(|_| offline())?.len() > 160000 {
            return Err(offline());
        }
        let body = std::fs::read(path).map_err(|_| offline())?;
        let value: serde_json::Value = serde_json::from_slice(&body).map_err(|_| offline())?;
        let built_at = value["pulse"]
            .as_i64()
            .filter(|v| *v > 0)
            .ok_or_else(offline)?;
        let screen = office::pilot::Screen::read(&value).ok_or_else(offline)?;
        if !screen.fresh(built_at) {
            return Err(offline());
        }
        return Ok(OfficeSnapshot {
            built_at,
            upload: office::Upload::Current,
            markets: vec![],
            screen: Some(screen),
            local: true,
        });
    }
    Err(FetchError::NotConfigured)
}
fn classify_status(status: u16) -> FetchError {
    match status {
        // A redirect is Access sending the request to its sign-in page, or something moving it
        // elsewhere: it is not followed, and the token is treated as not accepted.
        300..=399 | 401 | 403 => FetchError::Unauthorized,
        status => FetchError::Server(status),
    }
}

/// A 200 that is not JSON is Access's sign-in page: the token was not accepted.
fn read_body(body: &str) -> Result<OfficeSnapshot, FetchError> {
    match office::parse(body) {
        Ok(snapshot) => Ok(snapshot),
        Err(ParseError::NotJson) if body.trim_start().starts_with('<') => {
            Err(FetchError::Unauthorized)
        }
        Err(error) => Err(FetchError::NotDashboard(error)),
    }
}

// MARK: The last answer

/// How the feed stands.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum Status {
    #[default]
    NotConfigured,
    /// The first request since the app started or the connection changed is out.
    Connecting,
    /// The last request answered.
    Connected,
    /// The last request failed; the last good dashboard, if any, is kept but ages.
    Failed(FetchError),
}

#[derive(Clone, Debug, Default)]
pub struct Feed {
    pub status: Status,
    /// The last dashboard read, whatever happened since.
    pub snapshot: Option<Arc<OfficeSnapshot>>,
    /// When the last request answered, Unix milliseconds.
    pub received_at: Option<i64>,
}

impl Feed {
    /// The dashboard whose zones may be shown at `now`: current, by the server's limit.
    pub fn current(&self, now: i64) -> Option<&Arc<OfficeSnapshot>> {
        self.snapshot
            .as_ref()
            .filter(|snapshot| snapshot.is_current(now))
    }
}

static FEED: LazyLock<RwLock<Feed>> = LazyLock::new(|| RwLock::new(Feed::default()));

/// The feed as it stands.
pub fn feed() -> Feed {
    read(&FEED).clone()
}

/// The dashboard a chart may draw at `now`, if any.
pub fn current(now: i64) -> Option<Arc<OfficeSnapshot>> {
    read(&FEED).current(now).cloned()
}

pub fn set_status(status: Status) {
    let mut feed = write(&FEED);
    feed.status = status;
}

impl Feed {
    /// Takes a fetch's answer at `now`. A network or server failure keeps the last dashboard,
    /// which [`Feed::current`] stops offering once it is older than the server's limit; a refused
    /// token drops it at once (the access behind it is gone), and so does a missing setup.
    fn take(&mut self, answer: Result<OfficeSnapshot, FetchError>, now: i64) {
        match answer {
            Ok(snapshot) => {
                self.snapshot = Some(Arc::new(snapshot));
                self.status = Status::Connected;
                self.received_at = Some(now);
            }
            Err(FetchError::NotConfigured) => *self = Feed::default(),
            Err(FetchError::Unauthorized) => {
                *self = Feed {
                    status: Status::Failed(FetchError::Unauthorized),
                    ..Feed::default()
                };
            }
            Err(error) => self.status = Status::Failed(error),
        }
    }
}

/// Takes a fetch's answer at `now`.
pub fn publish(answer: Result<OfficeSnapshot, FetchError>, now: i64) {
    write(&FEED).take(answer, now);
}

/// Forgets the last dashboard: a new connection is another office.
pub fn reset() {
    *write(&FEED) = Feed::default();
}

// MARK: Which engines charts show

static SHOW_V1: AtomicBool = AtomicBool::new(true);
static SHOW_V2: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
struct Engines {
    v1: bool,
    v2: bool,
}

impl Default for Engines {
    fn default() -> Self {
        Self { v1: true, v2: true }
    }
}

fn flag(engine: Engine) -> &'static AtomicBool {
    match engine {
        Engine::V1 => &SHOW_V1,
        Engine::V2 => &SHOW_V2,
    }
}

/// Whether charts draw `engine`'s zones. Cheap: read on every frame.
pub fn shows(engine: Engine) -> bool {
    flag(engine).load(Ordering::Relaxed)
}

/// Reads the saved choice at start-up.
pub fn load_engines(store: &Store) {
    let engines: Engines = store.setting(ENGINES_KEY).unwrap_or_default();
    SHOW_V1.store(engines.v1, Ordering::Relaxed);
    SHOW_V2.store(engines.v2, Ordering::Relaxed);
}

/// Shows or hides `engine`'s zones on every chart and saves the choice.
pub fn set_shows(store: &Store, engine: Engine, shown: bool) -> Result<(), String> {
    flag(engine).store(shown, Ordering::Relaxed);
    let engines = Engines {
        v1: shows(Engine::V1),
        v2: shows(Engine::V2),
    };
    store
        .set_setting(ENGINES_KEY, &engines)
        .map_err(|error| error.to_string())
}
