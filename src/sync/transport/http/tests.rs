//! The link against a stand-in for `sync-server/src/index.js` (whose own tests are
//! `sync-server/test/server.test.mjs`): the same records, tags and change log, answered as JSON.

use super::*;
use crate::sync::record::policy::EntityKind;
use crate::sync::record::{RecordName, SyncRecord};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Cloud {
    records: BTreeMap<String, Value>,
    /// (seq, kind, name, writer)
    log: Vec<(u64, &'static str, String, String)>,
    next_tag: u64,
    zone: bool,
    token: String,
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Cloud>>);

impl Fake {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Cloud {
            zone: true,
            token: "secret".into(),
            ..Default::default()
        })))
    }
}

fn query(url: &str, key: &str) -> u64 {
    url.split(['?', '&'])
        .find_map(|part| part.strip_prefix(&format!("{key}=")))
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

fn query_text(url: &str, key: &str) -> String {
    url.split(['?', '&'])
        .find_map(|part| part.strip_prefix(&format!("{key}=")))
        .unwrap_or_default()
        .to_owned()
}

impl Server for Fake {
    fn call(
        &mut self,
        method: &str,
        url: &str,
        token: &str,
        body: Option<&str>,
    ) -> Result<(u16, String), String> {
        let mut cloud = self.0.lock().unwrap();
        if token != cloud.token {
            return Ok((401, "{}".into()));
        }
        let path = url.split("https://sync.test").nth(1).unwrap_or_default();
        let route = path.split('?').next().unwrap_or_default();
        let answer = match (method, route) {
            ("GET", "/v1/account") => json!({ "user_hash": "me" }),
            ("POST", "/v1/zone") => {
                cloud.zone = true;
                json!({})
            }
            ("POST", "/v1/send") => {
                let body: Value = serde_json::from_str(body.unwrap()).unwrap();
                let device = body["device"].as_str().unwrap().to_owned();
                let (mut saved, mut failed) = (Vec::new(), Vec::new());
                for change in body["changes"].as_array().unwrap() {
                    let name = change["name"].as_str().unwrap().to_owned();
                    let held = change["tag"].as_u64();
                    match cloud.records.get(&name) {
                        Some(server) if held != server["tag"].as_u64() => {
                            failed.push(json!({ "seq": change["seq"], "name": name,
                                "kind": "ServerRecordChanged", "record": server.clone() }));
                            continue;
                        }
                        None if held.is_some() => {
                            failed.push(json!({ "seq": change["seq"], "name": name,
                                "kind": "UnknownItem" }));
                            continue;
                        }
                        _ => {}
                    }
                    cloud.next_tag += 1;
                    let tag = cloud.next_tag;
                    let mut record = change["record"].clone();
                    record["name"] = json!(name);
                    record["tag"] = json!(tag);
                    cloud.records.insert(name.clone(), record);
                    let seq = cloud.log.len() as u64 + 1;
                    cloud.log.push((seq, "saved", name.clone(), device.clone()));
                    saved.push(json!({ "seq": change["seq"], "name": name, "tag": tag }));
                }
                json!({ "saved": saved, "deleted": [], "failed": failed })
            }
            ("GET", "/v1/fetch") => {
                let since = query(path, "since");
                let limit = query(path, "limit") as usize;
                let device = query_text(path, "device");
                let unseen: Vec<_> = cloud.log.iter().filter(|e| e.0 > since).collect();
                let more = unseen.len() > limit;
                let page: Vec<_> = unseen.into_iter().take(limit).collect();
                let mut records = Vec::new();
                for (_, _, name, writer) in &page {
                    if since > 0 && *writer == device {
                        continue;
                    }
                    if let Some(record) = cloud.records.get(name) {
                        records.push(record.clone());
                    }
                }
                let next = page.last().map_or(since, |entry| entry.0);
                json!({ "records": records, "deletions": [], "next": next, "more": more,
                    "zone_event": null })
            }
            _ => return Ok((404, "{}".into())),
        };
        Ok((200, answer.to_string()))
    }
}

fn link(fake: &Fake, device: &str) -> Link {
    let mut link = Link::new(
        Config {
            url: "https://sync.test".into(),
            token: "secret".into(),
            device: device.into(),
        },
        Box::new(fake.clone()),
    );
    link.handle(TransportCommand::Start {
        zone: "DegenView".into(),
        engine_state: None,
    });
    link.handle(TransportCommand::AccountCheck);
    link
}

fn change(seq: i64, id: &str, text: &str, tag: Option<u64>) -> StagedChange {
    let name = RecordName::new(EntityKind::Watchlist, id).unwrap();
    StagedChange {
        outbox_seq: seq,
        name: name.clone(),
        op: StagedOp::Save {
            record: SyncRecord {
                name,
                schema_version: 1,
                revision: 1,
                origin_device: "pc".into(),
                modified_ms: 1,
                payload: text.as_bytes().to_vec(),
            },
            system_fields: tag.map(|tag| tag.to_le_bytes().to_vec()),
        },
    }
}

fn send(link: &mut Link, changes: Vec<StagedChange>) -> TransportEvent {
    link.handle(TransportCommand::Stage {
        account_hash: "me".into(),
        changes,
    });
    link.handle(TransportCommand::Send).remove(0)
}

#[test]
fn the_account_is_the_servers_and_a_wrong_token_is_no_account() {
    let fake = Fake::new();
    let mut pc = link(&fake, "pc");
    assert_eq!(
        pc.handle(TransportCommand::AccountCheck),
        [TransportEvent::Account(AccountStatus::Available {
            user_hash: "me".into()
        })]
    );
    pc.config.as_mut().unwrap().token = "wrong".into();
    assert_eq!(
        pc.handle(TransportCommand::AccountCheck),
        [TransportEvent::Account(AccountStatus::NoAccount)]
    );
}

#[test]
fn what_one_device_saves_the_other_fetches_and_a_stale_save_comes_back_with_the_servers_copy() {
    let fake = Fake::new();
    let mut pc = link(&fake, "pc");
    let mut phone = link(&fake, "phone");
    let TransportEvent::Sent { saved, failed, .. } =
        send(&mut pc, vec![change(1, "a", "one", None)])
    else {
        panic!("not sent");
    };
    assert!(failed.is_empty());
    assert_eq!(saved[0].outbox_seq, 1);
    let events = phone.handle(TransportCommand::Fetch { id: 9 });
    let TransportEvent::Fetched { records, .. } = &events[0] else {
        panic!("nothing fetched: {events:?}");
    };
    assert_eq!(records[0].payload, b"one");
    assert_eq!(records[0].system_fields, saved[0].system_fields);
    assert!(matches!(
        events.last(),
        Some(TransportEvent::FetchComplete { id: 9 })
    ));
    // The phone saves over a version it never saw: the server's copy comes back to merge.
    let TransportEvent::Sent { failed, .. } = send(&mut phone, vec![change(2, "a", "two", None)])
    else {
        panic!("not sent");
    };
    assert_eq!(failed[0].kind, ErrorKind::ServerRecordChanged);
    assert_eq!(failed[0].server_record.as_ref().unwrap().payload, b"one");
}

#[test]
fn a_fetch_pages_through_a_long_log_and_skips_the_devices_own_writes_after_its_first() {
    let fake = Fake::new();
    let mut pc = link(&fake, "pc");
    let mut phone = link(&fake, "phone");
    let first = phone.handle(TransportCommand::Fetch { id: 1 });
    assert!(matches!(first[0], TransportEvent::State(_)));
    let many: Vec<_> = (0..(PAGE as i64 + 5))
        .map(|i| change(i, &format!("w{i}"), "x", None))
        .collect();
    send(&mut pc, many);
    send(&mut phone, vec![change(900, "mine", "y", None)]);
    let events = phone.handle(TransportCommand::Fetch { id: 2 });
    let TransportEvent::Fetched { records, .. } = &events[0] else {
        panic!("nothing fetched");
    };
    assert_eq!(
        records.len(),
        PAGE as usize + 5,
        "every page, none of its own"
    );
    let TransportEvent::State(state) = &events[1] else {
        panic!("no checkpoint");
    };
    assert_eq!(
        u64::from_le_bytes(state.as_slice().try_into().unwrap()),
        PAGE as u64 + 6
    );
}

#[test]
fn a_stage_for_another_account_is_dropped() {
    let fake = Fake::new();
    let mut pc = link(&fake, "pc");
    pc.handle(TransportCommand::Stage {
        account_hash: "someone else".into(),
        changes: vec![change(1, "a", "one", None)],
    });
    let TransportEvent::Sent { saved, .. } = pc.handle(TransportCommand::Send).remove(0) else {
        panic!("not sent");
    };
    assert!(saved.is_empty());
}

#[test]
fn an_unreachable_server_fails_every_staged_record_as_the_network() {
    struct Down;
    impl Server for Down {
        fn call(
            &mut self,
            _: &str,
            _: &str,
            _: &str,
            _: Option<&str>,
        ) -> Result<(u16, String), String> {
            Err("offline".into())
        }
    }
    let fake = Fake::new();
    let mut pc = link(&fake, "pc");
    pc.server = Box::new(Down);
    let TransportEvent::Sent { failed, .. } = send(&mut pc, vec![change(1, "a", "one", None)])
    else {
        panic!("not sent");
    };
    assert_eq!(failed[0].kind, ErrorKind::Network);
    assert!(matches!(
        pc.handle(TransportCommand::Fetch { id: 3 })[0],
        TransportEvent::FetchFailed {
            kind: ErrorKind::Network,
            ..
        }
    ));
}

/// Turning sync off stops the engine and turning it on starts it again on the same transport:
/// the transport still answers after a `Stop`.
#[test]
fn the_transport_answers_again_after_a_stop() {
    let fake = Fake::new();
    let link = link(&fake, "phone");
    let (commands, rx) = std::sync::mpsc::channel();
    let (seen, events) = std::sync::mpsc::channel();
    let sink: crate::sync::transport::EventSink = std::sync::Arc::new(move |event| {
        let _ = seen.send(event);
    });
    let thread = std::thread::spawn(move || super::serve(link, &rx, &sink));
    commands.send(TransportCommand::Stop).unwrap();
    commands
        .send(TransportCommand::Start {
            zone: "zone".into(),
            engine_state: None,
        })
        .unwrap();
    commands.send(TransportCommand::AccountCheck).unwrap();
    let wait = std::time::Duration::from_secs(10);
    assert!(matches!(
        events.recv_timeout(wait).unwrap(),
        TransportEvent::Ready
    ));
    assert!(matches!(
        events.recv_timeout(wait).unwrap(),
        TransportEvent::Account(AccountStatus::Available { .. })
    ));
    drop(commands);
    thread.join().unwrap();
}
