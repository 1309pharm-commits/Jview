//! The connection to DejaView's own sync server (`sync-server/`, a Cloudflare Worker over D1), for
//! builds without iCloud: Windows and Android. It answers the core's commands as CloudKit does as
//! far as the core can tell, as `MockCloud` defines that; the server keeps the same records,
//! change tags and change log.
//!
//! The server's address and token are this device's own (`setting` keys under `selfhost_sync.`,
//! which never sync): `configure` reads them at start-up, and the Settings page writes them.

use super::{
    AccountStatus, ErrorKind, EventSink, RawRecord, SendFailure, SentDeleted, SentSaved,
    StagedChange, StagedOp, SyncTransport, TransportCommand, TransportEvent, TransportFactory,
    ZoneEvent,
};
use crate::i18n::tr;
use crate::model::encoding::{base64_decode, base64_encode};
use crate::service::net::http::{self as net, Raw};
use crate::store::Store;
use serde_json::{Value, json};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, PoisonError};

/// The server's address, e.g. `https://dejaview-sync.me.workers.dev`.
pub const URL_KEY: &str = "selfhost_sync.url";
/// The password every device signs in with (the server's `SYNC_TOKEN`).
pub const TOKEN_KEY: &str = "selfhost_sync.token";
/// This install's own name on the server, so a fetch leaves out what it wrote itself.
const DEVICE_KEY: &str = "selfhost_sync.device";

/// Log entries asked for per fetch request.
const PAGE: u32 = 200;
/// The most an answer may hold: a page of records of up to 900 KB each, base64.
const MAX_ANSWER_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub url: String,
    pub token: String,
    pub device: String,
}

static CONFIG: Mutex<Option<Config>> = Mutex::new(None);

/// Reads this device's server settings, giving it a name on the server the first time.
pub fn configure(store: &Store) {
    let url: String = store.setting(URL_KEY).unwrap_or_default();
    let token: String = store.setting(TOKEN_KEY).unwrap_or_default();
    let device = match store.setting::<String>(DEVICE_KEY) {
        Some(device) if !device.is_empty() => device,
        _ => {
            let device = crate::store::sync::new_device_id();
            let _ = store.set_setting(DEVICE_KEY, &device);
            device
        }
    };
    let url = url.trim().trim_end_matches('/').to_owned();
    let token = token.trim().to_owned();
    *CONFIG.lock().unwrap_or_else(PoisonError::into_inner) =
        (!url.is_empty() && !token.is_empty()).then_some(Config { url, token, device });
}

/// The saved server address and token, empty when none is set. Never touches the store.
pub fn saved() -> (String, String) {
    config()
        .map(|config| (config.url, config.token))
        .unwrap_or_default()
}

fn config() -> Option<Config> {
    CONFIG
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Whether `url` and `token` reach a sync server that takes the token: the Settings page's test.
pub fn check(url: &str, token: &str) -> Result<(), String> {
    let url = url.trim().trim_end_matches('/');
    let auth = format!("Bearer {}", token.trim());
    match net::get_raw(
        &format!("{url}/v1/account"),
        &[("Authorization", &auth)],
        64 * 1024,
    ) {
        Ok(raw) if raw.status == 200 => Ok(()),
        Ok(raw) if raw.status == 401 => Err(tr!("The server refused the token.").to_owned()),
        Ok(raw) => Err(tr!("The server answered {status}.", status = raw.status)),
        Err(error) => Err(error.to_string()),
    }
}

/// Makes the connection to the sync server, when this device has one set.
pub struct HttpFactory;

impl TransportFactory for HttpFactory {
    fn environment(&self) -> Result<String, String> {
        match config() {
            Some(config) => Ok(format!("Self-hosted {}", config.url)),
            None => Err(tr!(
                "Enter your sync server's address and token above, then press Connect."
            )
            .to_owned()),
        }
    }

    fn create(&self, events: EventSink) -> Box<dyn SyncTransport + Send> {
        let (tx, rx) = mpsc::channel();
        let config = config();
        let _ = std::thread::Builder::new()
            .name("degenview-sync-http".into())
            .spawn(move || run(config, &rx, &events));
        Box::new(HttpTransport { tx })
    }
}

/// Hands commands to the thread that talks to the server, so `send` never blocks.
struct HttpTransport {
    tx: Sender<TransportCommand>,
}

impl SyncTransport for HttpTransport {
    fn send(&mut self, command: TransportCommand) {
        let _ = self.tx.send(command);
    }
}

fn run(config: Option<Config>, rx: &Receiver<TransportCommand>, events: &EventSink) {
    let link = Link {
        config,
        server: Box::new(Http),
        checkpoint: 0,
        staged: Vec::new(),
        account: None,
    };
    serve(link, rx, events);
}

/// Answers commands until the transport is dropped. `Stop` only pauses: the core stops the
/// engine when sync is turned off and starts it again on this same transport when it is turned
/// back on, so a thread that ended at `Stop` left sync checking the server forever.
pub(crate) fn serve(mut link: Link, rx: &Receiver<TransportCommand>, events: &EventSink) {
    while let Ok(command) = rx.recv() {
        for event in link.handle(command) {
            events(event);
        }
    }
}

/// How the link reaches the server; a test puts the server's own logic here.
pub(crate) trait Server: Send {
    /// `(status, body)`, or why the request did not get an answer.
    fn call(
        &mut self,
        method: &str,
        url: &str,
        token: &str,
        body: Option<&str>,
    ) -> Result<(u16, String), String>;
}

struct Http;

impl Server for Http {
    fn call(
        &mut self,
        method: &str,
        url: &str,
        token: &str,
        body: Option<&str>,
    ) -> Result<(u16, String), String> {
        let auth = format!("Bearer {token}");
        let headers = [("Authorization", auth.as_str())];
        let answer: Result<Raw, net::Error> = match (method, body) {
            ("GET", _) => net::get_raw(url, &headers, MAX_ANSWER_BYTES),
            ("DELETE", _) => net::delete_raw(url, &headers, MAX_ANSWER_BYTES),
            (_, body) => net::post_json_raw(url, &headers, body.unwrap_or("{}"), MAX_ANSWER_BYTES),
        };
        answer
            .map(|raw| (raw.status, raw.body))
            .map_err(|error| error.to_string())
    }
}

/// The transport's state: where this device's fetches have reached, what waits to be sent, and the
/// account the server answered with.
pub(crate) struct Link {
    pub(crate) config: Option<Config>,
    pub(crate) server: Box<dyn Server>,
    checkpoint: u64,
    staged: Vec<StagedChange>,
    account: Option<String>,
}

/// A request that got no useful answer, as the core needs to react to it.
struct Failure {
    kind: ErrorKind,
    message: String,
}

impl Link {
    #[cfg(test)]
    pub(crate) fn new(config: Config, server: Box<dyn Server>) -> Self {
        Self {
            config: Some(config),
            server,
            checkpoint: 0,
            staged: Vec::new(),
            account: None,
        }
    }

    pub(crate) fn handle(&mut self, command: TransportCommand) -> Vec<TransportEvent> {
        match command {
            TransportCommand::Start { engine_state, .. } => {
                self.checkpoint = engine_state
                    .as_deref()
                    .and_then(|bytes| bytes.try_into().ok())
                    .map_or(0, u64::from_le_bytes);
                self.staged.clear();
                vec![TransportEvent::Ready]
            }
            TransportCommand::AccountCheck => match self.request("GET", "/v1/account", None) {
                Ok(answer) => {
                    let hash = answer["user_hash"].as_str().unwrap_or_default().to_owned();
                    self.account = Some(hash.clone());
                    vec![TransportEvent::Account(AccountStatus::Available {
                        user_hash: hash,
                    })]
                }
                Err(failure) if failure.kind == ErrorKind::AccountUnavailable => {
                    vec![TransportEvent::Account(AccountStatus::NoAccount)]
                }
                Err(failure) if failure.kind == ErrorKind::Network => vec![
                    TransportEvent::Network { available: false },
                    TransportEvent::Account(AccountStatus::TemporarilyUnavailable),
                ],
                Err(_) => vec![TransportEvent::Account(AccountStatus::CouldNotDetermine)],
            },
            TransportCommand::EnsureZone => match self.request("POST", "/v1/zone", Some("{}")) {
                Ok(_) => Vec::new(),
                Err(failure) => vec![failure.into_error()],
            },
            TransportCommand::Stage {
                account_hash,
                changes,
            } => {
                // Never stage data bound to one account for another account's server.
                if self.account.as_deref() == Some(account_hash.as_str()) {
                    for change in changes {
                        self.staged.retain(|existing| existing.name != change.name);
                        self.staged.push(change);
                    }
                }
                Vec::new()
            }
            TransportCommand::Send => self.send_staged(),
            TransportCommand::Fetch { id } => self.fetch(id),
            TransportCommand::DeleteZone => match self.request("DELETE", "/v1/zone", None) {
                Ok(_) => vec![TransportEvent::ZoneDeleted],
                Err(failure) => vec![failure.into_error()],
            },
            TransportCommand::Stop => Vec::new(),
        }
    }

    fn request(&mut self, method: &str, path: &str, body: Option<&str>) -> Result<Value, Failure> {
        let Some(config) = self.config.clone() else {
            return Err(Failure {
                kind: ErrorKind::AccountUnavailable,
                message: tr!("No sync server is set on this device.").to_owned(),
            });
        };
        let url = format!("{}{path}", config.url);
        let (status, text) = self
            .server
            .call(method, &url, &config.token, body)
            .map_err(|message| Failure {
                kind: ErrorKind::Network,
                message,
            })?;
        if !(200..300).contains(&status) {
            return Err(Failure {
                kind: kind_of_status(status),
                message: format!(
                    "HTTP {status}: {}",
                    text.chars().take(200).collect::<String>()
                ),
            });
        }
        serde_json::from_str(&text).map_err(|error| Failure {
            kind: ErrorKind::Unknown,
            message: error.to_string(),
        })
    }

    fn device(&self) -> String {
        self.config
            .as_ref()
            .map(|config| config.device.clone())
            .unwrap_or_default()
    }

    fn send_staged(&mut self) -> Vec<TransportEvent> {
        let staged = std::mem::take(&mut self.staged);
        if staged.is_empty() {
            return vec![TransportEvent::Sent {
                saved: Vec::new(),
                deleted: Vec::new(),
                failed: Vec::new(),
            }];
        }
        let changes: Vec<Value> = staged.iter().map(wire_change).collect();
        let body = json!({ "device": self.device(), "changes": changes }).to_string();
        let answer = match self.request("POST", "/v1/send", Some(&body)) {
            Ok(answer) => answer,
            Err(failure) => {
                // Nothing reached the server: every record failed the same way.
                let failed = staged
                    .iter()
                    .map(|change| SendFailure {
                        outbox_seq: change.outbox_seq,
                        name: change.name.render(),
                        kind: failure.kind,
                        retry_after_s: None,
                        message: failure.message.clone(),
                        server_record: None,
                    })
                    .collect();
                return vec![TransportEvent::Sent {
                    saved: Vec::new(),
                    deleted: Vec::new(),
                    failed,
                }];
            }
        };
        let list = |key: &str| answer[key].as_array().cloned().unwrap_or_default();
        let saved = list("saved")
            .iter()
            .map(|entry| SentSaved {
                outbox_seq: entry["seq"].as_i64().unwrap_or_default(),
                name: entry["name"].as_str().unwrap_or_default().to_owned(),
                system_fields: entry["tag"]
                    .as_u64()
                    .unwrap_or_default()
                    .to_le_bytes()
                    .to_vec(),
            })
            .collect();
        let deleted = list("deleted")
            .iter()
            .map(|entry| SentDeleted {
                outbox_seq: entry["seq"].as_i64().unwrap_or_default(),
                name: entry["name"].as_str().unwrap_or_default().to_owned(),
            })
            .collect();
        let failed = list("failed")
            .iter()
            .map(|entry| {
                let kind = kind_of_name(entry["kind"].as_str().unwrap_or_default());
                SendFailure {
                    outbox_seq: entry["seq"].as_i64().unwrap_or_default(),
                    name: entry["name"].as_str().unwrap_or_default().to_owned(),
                    kind,
                    retry_after_s: None,
                    message: format!("{kind:?}"),
                    server_record: raw_record(&entry["record"]),
                }
            })
            .collect();
        vec![TransportEvent::Sent {
            saved,
            deleted,
            failed,
        }]
    }

    /// Pages through the log from the checkpoint, then says where it ended. Nothing of a failed
    /// fetch is reported but the failure.
    fn fetch(&mut self, id: u64) -> Vec<TransportEvent> {
        let device = self.device();
        let mut since = self.checkpoint;
        let mut records = Vec::new();
        let mut deletions: Vec<String> = Vec::new();
        let mut zone_deleted = false;
        loop {
            let path = format!("/v1/fetch?since={since}&device={device}&limit={PAGE}");
            let answer = match self.request("GET", &path, None) {
                Ok(answer) => answer,
                Err(failure) => {
                    return vec![TransportEvent::FetchFailed {
                        id,
                        kind: failure.kind,
                        message: failure.message,
                    }];
                }
            };
            zone_deleted |= answer["zone_event"].as_str() == Some("deleted");
            for record in answer["records"].as_array().into_iter().flatten() {
                if let Some(record) = raw_record(record) {
                    deletions.retain(|name| name != &record.name);
                    records.retain(|known: &RawRecord| known.name != record.name);
                    records.push(record);
                }
            }
            for name in answer["deletions"].as_array().into_iter().flatten() {
                if let Some(name) = name.as_str() {
                    records.retain(|known: &RawRecord| known.name != name);
                    if !deletions.iter().any(|known| known == name) {
                        deletions.push(name.to_owned());
                    }
                }
            }
            since = answer["next"].as_u64().unwrap_or(since);
            if !answer["more"].as_bool().unwrap_or(false) {
                break;
            }
        }
        let mut events = Vec::new();
        if zone_deleted {
            events.push(TransportEvent::Zone(ZoneEvent::Deleted));
        }
        if !records.is_empty() || !deletions.is_empty() {
            events.push(TransportEvent::Fetched { records, deletions });
        }
        self.checkpoint = since;
        events.push(TransportEvent::State(since.to_le_bytes().to_vec()));
        events.push(TransportEvent::FetchComplete { id });
        events
    }
}

impl Failure {
    fn into_error(self) -> TransportEvent {
        TransportEvent::Error {
            kind: self.kind,
            message: self.message,
        }
    }
}

fn wire_change(change: &StagedChange) -> Value {
    let name = change.name.render();
    match &change.op {
        StagedOp::Delete => json!({ "seq": change.outbox_seq, "name": name, "op": "delete" }),
        StagedOp::Save {
            record,
            system_fields,
        } => {
            let tag = system_fields
                .as_deref()
                .and_then(|bytes| bytes.try_into().ok())
                .map(u64::from_le_bytes);
            json!({
                "seq": change.outbox_seq,
                "name": name,
                "op": "save",
                "tag": tag,
                "record": {
                    "schema_version": record.schema_version,
                    "revision": record.revision,
                    "origin_device": record.origin_device,
                    "modified_ms": record.modified_ms,
                    "payload": base64_encode(&record.payload),
                },
            })
        }
    }
}

fn raw_record(value: &Value) -> Option<RawRecord> {
    let name = value["name"].as_str()?;
    Some(RawRecord {
        name: name.to_owned(),
        schema_version: u32::try_from(value["schema_version"].as_u64()?).ok()?,
        revision: value["revision"].as_u64()?,
        origin_device: value["origin_device"].as_str()?.to_owned(),
        modified_ms: value["modified_ms"].as_i64()?,
        payload: base64_decode(value["payload"].as_str()?)?,
        system_fields: value["tag"].as_u64()?.to_le_bytes().to_vec(),
    })
}

fn kind_of_status(status: u16) -> ErrorKind {
    match status {
        401 | 403 => ErrorKind::AccountUnavailable,
        409 => ErrorKind::ServerRecordChanged,
        410 => ErrorKind::ChangeTokenExpired,
        413 => ErrorKind::TooLarge,
        429 => ErrorKind::RateLimited,
        500..=599 => ErrorKind::Network,
        _ => ErrorKind::Unknown,
    }
}

fn kind_of_name(name: &str) -> ErrorKind {
    match name {
        "ServerRecordChanged" => ErrorKind::ServerRecordChanged,
        "UnknownItem" => ErrorKind::UnknownItem,
        "ZoneNotFound" => ErrorKind::ZoneNotFound,
        "TooLarge" => ErrorKind::TooLarge,
        _ => ErrorKind::Unknown,
    }
}

#[cfg(test)]
mod tests;
