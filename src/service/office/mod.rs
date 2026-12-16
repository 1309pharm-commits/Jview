//! The Jangssi Labor Office's dashboard: where it is, how the app proves who it is, the fetch, and
//! the last answer every view and chart reads.
//!
//! The office's Worker sits behind Cloudflare Access. The app signs its requests with an Access
//! *service token* (a client id and secret made for reading), never the PC uploader's write key:
//! the Worker's only write path needs that key, and the app never holds it. The address and the
//! client id are this device's own settings (`office.connection`, unsynced); the secret goes to
//! the system's secret store where there is one (Windows Credential Manager, the macOS Keychain,
//! the Secret Service). A platform without one (Android) keeps it in the device's own setting,
//! as the self-hosted sync keeps its token.
//!
//! The fetch runs on a worker (`host::office` schedules it); the answer is parsed there and
//! published here as an `Arc`, so a frame only clones a pointer.

#[cfg(test)]
mod tests;

use crate::model::office::{self, Engine, OfficeSnapshot, ParseError};
use crate::service::keychain::webhook_secrets::{Scope, is_disabled, platform};
use crate::service::net::http;
use crate::store::Store;
use degenview_market_core::lock::{lock, read, write};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock};

const CONNECTION_KEY: &str = "office.connection";
const ENGINES_KEY: &str = "office.engines";
/// Where the secret lives on a platform without a secret store: a device-local setting.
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
    /// The Worker's address, `https://…` without a path.
    pub url: String,
    /// The Access service token's client id.
    pub client_id: String,
}

impl Connection {
    pub fn load(store: &Store) -> Self {
        store.setting(CONNECTION_KEY).unwrap_or_default()
    }

    pub fn is_complete(&self) -> bool {
        valid_url(&self.url) && !self.client_id.trim().is_empty()
    }

    /// The dashboard's address.
    fn dashboard_url(&self) -> String {
        format!("{}/api/dashboard", self.url.trim().trim_end_matches('/'))
    }
}

/// Whether `url` is an address the app will send the token to: HTTPS only, so the secret never
/// crosses the network in the clear.
pub fn valid_url(url: &str) -> bool {
    let url = url.trim();
    url.strip_prefix("https://")
        .is_some_and(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace))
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

/// The secret while the secret store is off (tests, `DEGENVIEW_NO_KEYCHAIN`).
static MEMORY_SECRET: Mutex<Option<String>> = Mutex::new(None);

fn has_secret_store() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

/// The saved secret. May block on the system's store: call it on a worker.
fn read_secret(store: &Store) -> Option<String> {
    if is_disabled() {
        return lock(&MEMORY_SECRET).clone();
    }
    if has_secret_store() {
        platform::read(SECRET_SCOPE, SECRET_ACCOUNT)
    } else {
        store.setting(SECRET_SETTING_KEY)
    }
}

fn write_secret(store: &Store, secret: &str) -> Result<(), String> {
    if is_disabled() {
        *lock(&MEMORY_SECRET) = Some(secret.to_owned());
        return Ok(());
    }
    if has_secret_store() {
        platform::write(SECRET_SCOPE, SECRET_ACCOUNT, secret).map_err(|error| error.to_string())
    } else {
        store
            .set_setting(SECRET_SETTING_KEY, &secret)
            .map_err(|error| error.to_string())
    }
}

fn delete_secret(store: &Store) -> Result<(), String> {
    if is_disabled() {
        *lock(&MEMORY_SECRET) = None;
        return Ok(());
    }
    if has_secret_store() {
        platform::delete(SECRET_SCOPE, SECRET_ACCOUNT).map_err(|error| error.to_string())
    } else {
        store
            .remove_setting(SECRET_SETTING_KEY)
            .map_err(|error| error.to_string())
    }
}

/// Saves the connection, and the secret when one is given (an empty one keeps what is saved).
pub fn save(store: &Store, connection: &Connection, secret: &str) -> Result<(), String> {
    let connection = Connection {
        url: connection.url.trim().trim_end_matches('/').to_owned(),
        client_id: connection.client_id.trim().to_owned(),
    };
    store
        .set_setting(CONNECTION_KEY, &connection)
        .map_err(|error| error.to_string())?;
    let secret = secret.trim();
    if secret.is_empty() {
        Ok(())
    } else {
        write_secret(store, secret)
    }
}

/// Forgets the connection and its secret.
pub fn forget(store: &Store) -> Result<(), String> {
    store
        .remove_setting(CONNECTION_KEY)
        .map_err(|error| error.to_string())?;
    delete_secret(store)
}

/// The saved connection with its secret, or `None` while either is missing. May block on the
/// system's store: call it on a worker.
pub fn credentials(store: &Store) -> Option<Credentials> {
    let connection = Connection::load(store);
    if !connection.is_complete() {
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
    /// Access refused the token, or answered with its sign-in page.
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
    let url = credentials.connection.dashboard_url();
    let headers = [
        (
            "CF-Access-Client-Id",
            credentials.connection.client_id.trim(),
        ),
        ("CF-Access-Client-Secret", credentials.secret.trim()),
        ("Accept", "application/json"),
    ];
    let answer = http::get_raw(&url, &headers, MAX_BODY_BYTES).map_err(|error| match error {
        http::Error::Status(status) => classify_status(status),
        other => FetchError::Offline(other.to_string()),
    })?;
    if answer.status != 200 {
        return Err(classify_status(answer.status));
    }
    read_body(&answer.body)
}

fn classify_status(status: u16) -> FetchError {
    match status {
        401 | 403 => FetchError::Unauthorized,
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

/// Takes a fetch's answer at `now`.
pub fn publish(answer: Result<OfficeSnapshot, FetchError>, now: i64) {
    let mut feed = write(&FEED);
    match answer {
        Ok(snapshot) => {
            feed.snapshot = Some(Arc::new(snapshot));
            feed.status = Status::Connected;
            feed.received_at = Some(now);
        }
        Err(FetchError::NotConfigured) => {
            *feed = Feed::default();
        }
        Err(error) => feed.status = Status::Failed(error),
    }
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
