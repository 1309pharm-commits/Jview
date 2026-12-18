//! Temporary, read-only connection to the user's signed-in office page.
//! The capability is generated per click. No session cookie, account token or
//! journal travels over the socket. It accepts one page and never reconnects.
use crate::model::office::OfficeSnapshot;
use crate::service::notify::Notify;
use sha2::{Digest, Sha256};
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use tungstenite::handshake::server::{Request, Response};
use tungstenite::{Message, WebSocket, accept_hdr_with_config, protocol::WebSocketConfig};

const ADDRESS: &str = "127.0.0.1:47863";
const SITE: &str = "https://zone-nexus-v2.1309pharm.workers.dev";
const LIMIT: usize = super::MAX_BODY_BYTES as usize;

#[derive(Default)]
struct Control {
    cancel: AtomicBool,
    refresh: AtomicBool,
    reason: std::sync::Mutex<Option<&'static str>>,
}
pub(crate) struct Link {
    control: Arc<Control>,
    pub inbox: Receiver<OfficeSnapshot>,
}
impl Drop for Link {
    fn drop(&mut self) {
        self.control.cancel.store(true, Ordering::Release);
    }
}
impl Control {
    fn stage(&self, message: &'static str) {
        if let Ok(mut value) = self.reason.lock() {
            *value = Some(message);
        }
    }
}
impl Link {
    pub fn reason(&self) -> &'static str {
        self.control
            .reason
            .lock()
            .ok()
            .and_then(|s| *s)
            .unwrap_or("Browser sync stopped")
    }
    pub fn refresh(&self) {
        self.control.refresh.store(true, Ordering::Release);
    }
    pub fn start(wake: Notify) -> Option<(Self, String)> {
        let listener = TcpListener::bind(ADDRESS).ok()?;
        listener.set_nonblocking(true).ok()?;
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).ok()?;
        let key = format!("{:x}", Sha256::digest(bytes));
        let url = format!("{SITE}/?dejaview=1#{key}");
        let control = Arc::new(Control::default());
        let (out, inbox) = mpsc::sync_channel(2);
        let link = Self {
            control: control.clone(),
            inbox,
        };
        std::thread::Builder::new()
            .name("office-browser".into())
            .spawn(move || {
                run(listener, &key, &control, out, &wake);
                wake.notify();
            })
            .ok()?;
        Some((link, url))
    }
}
fn proof(role: &str, key: &str) -> String {
    format!("{:x}", Sha256::digest(format!("{role}/{key}").as_bytes()))
}
fn allowed(req: &Request) -> bool {
    req.uri().to_string() == "/office-v1"
        && [("origin", SITE), ("host", ADDRESS)]
            .iter()
            .all(|(name, value)| {
                let mut vals = req.headers().get_all(*name).iter();
                vals.next()
                    .is_some_and(|v| v.as_bytes() == value.as_bytes())
                    && vals.next().is_none()
            })
}
fn pair(stream: TcpStream, key: &str) -> Option<WebSocket<TcpStream>> {
    // Winsock can inherit the listener's nonblocking mode. The HTTP upgrade and
    // the second proof are separate reads; both must wait for browser I/O.
    stream.set_nonblocking(false).ok()?;
    let timeout = Some(Duration::from_secs(5));
    stream.set_read_timeout(timeout).ok()?;
    stream.set_write_timeout(timeout).ok()?;
    let cfg = WebSocketConfig::default()
        .max_message_size(Some(128))
        .max_frame_size(Some(128));
    let mut socket = accept_hdr_with_config(
        stream,
        |req: &Request, response: Response| {
            if allowed(req) {
                Ok(response)
            } else {
                Err(http::Response::builder().status(403).body(None).unwrap())
            }
        },
        Some(cfg),
    )
    .ok()?;
    socket.send(Message::text(proof("desktop", key))).ok()?;
    let Message::Text(answer) = socket.read().ok()? else {
        return None;
    };
    if !bool::from(answer.as_bytes().ct_eq(proof("page", key).as_bytes())) {
        return None;
    }
    socket.set_config(|c| {
        c.max_message_size = Some(LIMIT);
        c.max_frame_size = Some(LIMIT)
    });
    socket
        .get_mut()
        .set_read_timeout(Some(Duration::from_millis(500)))
        .ok()?;
    Some(socket)
}
fn run(
    listener: TcpListener,
    key: &str,
    control: &Control,
    out: SyncSender<OfficeSnapshot>,
    wake: &Notify,
) {
    let deadline = Instant::now() + Duration::from_secs(300);
    let stopped = || control.cancel.load(Ordering::Acquire);
    control.stage("Browser · approval timed out before the browser reached this PC");
    let mut socket = loop {
        if stopped() || Instant::now() >= deadline {
            return;
        }
        match listener.accept() {
            Ok((stream, addr)) if addr.ip().is_loopback() => {
                control.stage("Browser · pairing failed, use the newest tab on this PC");
                if let Some(s) = pair(stream, key) {
                    break s;
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100))
            }
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            _ => {
                control.stage("Browser · local listener stopped");
                return;
            }
        }
    };
    control.stage("Browser · no dashboard for 60 seconds");
    drop(listener);
    let mut next = Instant::now();
    let mut received = next;
    let mut waiting = false;
    while !stopped() && received.elapsed() < Duration::from_secs(60) {
        if !waiting && (control.refresh.swap(false, Ordering::AcqRel) || Instant::now() >= next) {
            if socket.send(Message::text("refresh")).is_err() {
                control.stage("Browser · refresh failed");
                break;
            }
            next = Instant::now() + Duration::from_secs(30);
            waiting = true;
        }
        match socket.read() {
            Ok(Message::Text(body)) if waiting => {
                let Ok(snapshot) = super::read_body(&body) else {
                    control.stage("Browser · invalid dashboard");
                    break;
                };
                if stopped() || out.try_send(snapshot).is_err() {
                    break;
                }
                received = Instant::now();
                waiting = false;
                wake.notify();
                if socket.send(Message::text("received")).is_err() {
                    break;
                }
            }
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            _ => {
                control.stage("Browser · connection closed by the browser or network");
                break;
            }
        }
    }
    let _ = socket.close(None);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delayed_proof_on_an_inherited_nonblocking_socket() {
        use tungstenite::client::IntoClientRequest;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let worker = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_nonblocking(true).unwrap();
            pair(stream, "test").is_some()
        });
        let mut req = format!("ws://{ADDRESS}/office-v1")
            .into_client_request()
            .unwrap();
        req.headers_mut().insert("origin", SITE.parse().unwrap());
        let stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        let (mut socket, _) = tungstenite::client(req, stream).unwrap();
        assert_eq!(
            socket.read().unwrap(),
            Message::text(proof("desktop", "test"))
        );
        // The server must wait even when the browser cannot send its proof yet.
        std::thread::sleep(Duration::from_millis(80));
        socket.send(Message::text(proof("page", "test"))).unwrap();
        assert!(worker.join().unwrap());
    }
    #[test]
    fn only_the_office_origin_on_this_socket() {
        let req = |host: &str, origin: &str, path: &str| {
            Request::builder()
                .uri(path)
                .header("host", host)
                .header("origin", origin)
                .body(())
                .unwrap()
        };
        assert!(allowed(&req(ADDRESS, SITE, "/office-v1")));
        assert!(!allowed(&req(ADDRESS, "https://example.com", "/office-v1")));
        assert!(!allowed(&req("localhost", SITE, "/office-v1")));
        assert!(!allowed(&req(ADDRESS, SITE, "/")));
        assert_ne!(proof("page", "example"), proof("desktop", "example"));
    }
}
