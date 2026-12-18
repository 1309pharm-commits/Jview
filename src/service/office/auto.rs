//! Windows auto-connect. The dedicated WebView2 profile owns the Access session.
//! No app secrets or URLs are passed through the pipes, only fixed commands and
//! bounded, length-prefixed dashboard responses. Only this build's helper runs.
use super::{FetchError, MAX_BODY_BYTES, OfficeSnapshot, read_body};
use crate::service::notify::Notify;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::Duration;
const MANIFEST: &str = include_str!(concat!(env!("OUT_DIR"), "/office.sha256"));
const FILES: [&str; 3] = [
    "auto/OfficeLogin.exe",
    "auto/Microsoft.Web.WebView2.Core.dll",
    "auto/WebView2Loader.dll",
];
pub(crate) const PREF: &str = "office.auto_login";
pub(crate) enum Event {
    Dashboard(Box<OfficeSnapshot>),
    Error(FetchError),
    Cleared,
}
pub(crate) struct Link {
    commands: SyncSender<&'static str>,
    pub inbox: Receiver<Event>,
}
impl Link {
    pub fn supported() -> bool {
        !cfg!(test)
            && MANIFEST
                .lines()
                .any(|l| l.split_once("  ").is_some_and(|(_, n)| n == FILES[0]))
    }
    pub fn start(wake: Notify, interactive: bool) -> Option<Self> {
        let (commands, rx) = mpsc::sync_channel(4);
        let (out, inbox) = mpsc::sync_channel(3);
        std::thread::Builder::new()
            .name("office-access".to_owned())
            .spawn(move || {
                let result = run(rx, &out, &wake);
                if let Err(msg) = result {
                    let _ = out.try_send(Event::Error(FetchError::Offline(msg)));
                }
                drop(out);
                wake.notify();
            })
            .ok()?;
        let link = Self { commands, inbox };
        link.request(if interactive { "login" } else { "read" });
        Some(link)
    }
    pub fn request(&self, cmd: &'static str) -> bool {
        self.commands.try_send(cmd).is_ok()
    }
}
// Retry only transient startup errors on the background thread. Verify the
// original manifest again before every spawn. Never retry authentication here.
fn retry_launch<T>(
    mut attempt: impl FnMut() -> io::Result<T>,
    mut wait: impl FnMut(Duration),
) -> io::Result<T> {
    for delay in [450, 1500] {
        match attempt() {
            Err(e)
                if matches!(e.raw_os_error(), Some(32 | 33 | 170 | 231 | 1237))
                    || matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                    ) =>
            {
                wait(Duration::from_millis(delay));
            }
            result => return result,
        }
    }
    attempt()
}
fn launch() -> Result<Child, String> {
    retry_launch(try_launch, std::thread::sleep).map_err(|e| match e.raw_os_error() {
        Some(code) => format!("Auto · OfficeLogin.exe · Windows {code}"),
        None if e.kind() == io::ErrorKind::InvalidData => {
            "Auto · extract the complete ZIP into a new folder".to_owned()
        }
        None => format!("Auto · OfficeLogin.exe · {:?}", e.kind()),
    })
}
fn try_launch() -> io::Result<Child> {
    let runtime = std::env::current_exe()?.with_file_name("runtime");
    for name in FILES {
        let expected = MANIFEST
            .lines()
            .filter_map(|l| l.split_once("  "))
            .find(|(_, n)| *n == name)
            .ok_or(io::ErrorKind::InvalidData)?
            .0;
        let mut file = std::fs::File::open(runtime.join(name))?;
        let mut hash = Sha256::new();
        io::copy(&mut file, &mut hash)?;
        if format!("{:x}", hash.finalize()) != expected {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    let dir = runtime.join("auto");
    let mut cmd = Command::new(dir.join("OfficeLogin.exe"));
    cmd.current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env_clear();
    for k in [
        "SystemRoot",
        "WINDIR",
        "TEMP",
        "TMP",
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "CommonProgramFiles",
        "SystemDrive",
        "USERNAME",
        "USERDOMAIN",
        "COMSPEC",
        "OS",
        "PROCESSOR_ARCHITECTURE",
        "NUMBER_OF_PROCESSORS",
    ] {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd.spawn()
}
// Never display an arbitrary WebView string, URL, credential or server body.
fn stage_status(body: &str) -> Option<String> {
    let (stage, number) = body.split_once(':')?;
    if number.is_empty() || number.len() > 3 || !number.bytes().all(|v| v.is_ascii_digit()) {
        return None;
    }
    let code = number.parse::<u16>().ok()?;
    match (stage, code) {
        ("PAGE", 400..=599) => Some(format!("Auto · web page HTTP {code}")),
        ("API", 100..=599) => Some(format!("Auto · dashboard HTTP {code}")),
        ("NAV", 0..=999) => Some(format!("Auto · WebView navigation {code}")),
        _ => None,
    }
}

fn packet(input: &mut impl Read) -> io::Result<Event> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let size = u32::from_le_bytes(header);
    if size == 0 || u64::from(size) > MAX_BODY_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; size as usize];
    input.read_exact(&mut bytes)?;
    let body = std::str::from_utf8(&bytes).map_err(|_| io::ErrorKind::InvalidData)?;
    let fail = |reason: &str| Event::Error(FetchError::Offline(reason.into()));
    if let Some(label) = stage_status(body) {
        return Ok(fail(&label));
    }
    Ok(match body {
        "LOGIN" => Event::Error(FetchError::Unauthorized),
        "CLEARED" => Event::Cleared,
        "ENGINE" => fail("Auto · check Microsoft Edge WebView2 Runtime"),
        "ORIGIN" => fail("Auto · unexpected login destination blocked"),
        "NETWORK" | "FETCH" => fail("Auto · dashboard request failed, retrying"),
        "EMPTY" => fail("Auto · dashboard response empty"),
        "LIMIT" => fail("Auto · dashboard exceeds 32 MiB"),
        "SCRIPT" => fail("Auto · WebView transfer failed, retrying"),

        "TIMEOUT" => fail("Auto · no reply, retrying"),
        "FORMAT" => fail("Auto · expected a JSON dashboard"),
        _ => match read_body(body) {
            Ok(board) if !board.local => Event::Dashboard(Box::new(board)),
            _ => fail("Auto · invalid dashboard"),
        },
    })
}
fn run(
    commands: Receiver<&'static str>,
    out: &SyncSender<Event>,
    wake: &Notify,
) -> Result<(), String> {
    let stopped = "Auto · session ended, select Sign in";
    let mut child = launch()?;
    let mut input = child.stdin.take().ok_or(stopped)?;
    let mut output = child.stdout.take().ok_or(stopped)?;
    let (tx, rx) = mpsc::sync_channel(2);
    let reader = std::thread::Builder::new()
        .name("office-read".into())
        .spawn(move || {
            while let Ok(event) = packet(&mut output) {
                if tx.send(event).is_err() {
                    break;
                }
            }
        });
    let result: Result<(), &str> = (|| {
        reader.map_err(|_| stopped)?;
        let mut signing_out = false;
        loop {
            match commands.recv_timeout(Duration::from_millis(150)) {
                Ok(cmd) => {
                    if cmd == "logout" {
                        signing_out = true;
                    }
                    writeln!(input, "{cmd}").map_err(|_| stopped)?;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            match rx.try_recv() {
                Ok(event) => {
                    let done = matches!(event, Event::Cleared);
                    if !signing_out || done {
                        out.send(event).map_err(|_| stopped)?;
                        wake.notify();
                    }
                    if done {
                        return Ok(());
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => return Err(stopped),
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    })();
    drop(input);
    for _ in 0..20 {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return result.map_err(String::from);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    result.map_err(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transient_startup_retries_stop_after_success() {
        let mut attempts = 0;
        let mut waits = Vec::new();
        let value = retry_launch(
            || {
                attempts += 1;
                if attempts == 1 {
                    Err(io::Error::from_raw_os_error(32))
                } else {
                    Ok(7)
                }
            },
            |d| waits.push(d),
        );
        assert_eq!(value.unwrap(), 7);
        assert_eq!(attempts, 2);
        assert_eq!(waits.len(), 1);
    }
    #[test]
    fn persistent_locks_are_bounded_and_bad_bundles_or_denials_stop_immediately() {
        for (code, expected) in [(33, 3), (5, 1), (193, 1), (1260, 1)] {
            let mut count = 0;
            let error = retry_launch::<()>(
                || {
                    count += 1;
                    Err(io::Error::from_raw_os_error(code))
                },
                |_| {},
            )
            .unwrap_err();
            assert_eq!(count, expected);
            assert_eq!(error.raw_os_error(), Some(code));
        }
        assert!(
            retry_launch::<()>(|| Err(io::ErrorKind::InvalidData.into()), |_| panic!()).is_err()
        );
    }
    #[test]
    fn bounded_diagnostics_distinguish_web_page_dashboard_and_navigation() {
        for (body, part) in [
            ("PAGE:403", "web page HTTP 403"),
            ("API:503", "dashboard HTTP 503"),
            ("NAV:7", "navigation 7"),
        ] {
            assert!(stage_status(body).unwrap().contains(part));
        }
        for invalid in [
            "API:777",
            "NAV:0007",
            "PAGE:200",
            "API:403?token",
            "API:xyz",
            "HOST:403",
            "API:+40",
        ] {
            assert_eq!(stage_status(invalid), None);
        }
    }
    #[test]
    fn rejects_oversized_truncated_empty_and_invalid_utf8() {
        for bytes in [
            vec![0; 4],
            vec![1, 0, 0, 0],
            vec![255; 4],
            vec![1, 0, 0, 0, 255],
        ] {
            assert!(packet(&mut bytes.as_slice()).is_err());
        }
    }
    #[test]
    fn separates_session_expiry_from_network_failure_and_signout() {
        let mut stream = &b"\x05\0\0\0LOGIN\x07\0\0\0NETWORK\x07\0\0\0CLEARED"[..];
        assert!(matches!(
            packet(&mut stream),
            Ok(Event::Error(FetchError::Unauthorized))
        ));
        assert!(matches!(
            packet(&mut stream),
            Ok(Event::Error(FetchError::Offline(_)))
        ));
        assert!(matches!(packet(&mut stream), Ok(Event::Cleared)));
    }
}
