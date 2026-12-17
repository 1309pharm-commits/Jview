//! Windows distribution only. The worker runs public-data engines with no UI, no server,
//! no inherited tokens and no IPC beyond its lifetime pipe and private result files.
use super::{FetchError, OfficeSnapshot, read_body};
use crate::model::office::pilot::Screen;
use degenview_market_core::lock::lock;
use std::{
    fs,
    io::{self, Cursor},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
const PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/office.zip"));
const NO_WINDOW: u32 = 0x08000000;
const PROGRAM: [&str; 4] = [
    "node.exe",
    "engine/desktop.mjs",
    "v1-original/gts-zones-v109.js",
    "v1-original/trading-core-engine.js",
];

struct Session {
    child: Child,
    dir: PathBuf,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}
fn start() -> io::Result<Session> {
    let root = crate::paths::cache_dir()
        .ok_or_else(|| io::Error::other("cache"))?
        .join("office");
    fs::create_dir_all(&root)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = root.join(format!("run-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir)?;
    let launched = (|| {
        let mut archive = zip::ZipArchive::new(Cursor::new(PAYLOAD))?;
        for name in PROGRAM {
            let mut data = archive.by_name(name)?;
            let target = dir.join(name);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?
            }
            let mut out = fs::File::create_new(target)?;
            io::copy(&mut data, &mut out)?;
        }
        let mut cmd = Command::new(dir.join("node.exe"));
        cmd.current_dir(&dir)
            .env_clear()
            .creation_flags(NO_WINDOW)
            .arg("engine/desktop.mjs")
            .arg("data")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for k in [
            "SystemRoot",
            "WINDIR",
            "TEMP",
            "TMP",
            "LOCALAPPDATA",
            "USERPROFILE",
        ] {
            if let Some(v) = std::env::var_os(k) {
                cmd.env(k, v);
            }
        }
        cmd.spawn()
    })();
    match launched {
        Ok(child) => Ok(Session { child, dir }),
        Err(e) => {
            let _ = fs::remove_dir_all(dir);
            Err(e)
        }
    }
}
fn read(dir: &Path, name: &str, max: u64) -> Option<String> {
    let file = dir.join("data").join(name);
    if fs::metadata(&file).ok()?.len() > max {
        return None;
    }
    fs::read_to_string(file).ok()
}
#[derive(Clone, Default)]
pub(crate) struct Monitor(Arc<Mutex<Option<Session>>>);
impl Monitor {
    pub(crate) fn available() -> bool {
        !PAYLOAD.is_empty() && !cfg!(test)
    }
    pub(crate) fn poll(&self) -> Result<OfficeSnapshot, FetchError> {
        if !Self::available() {
            return Err(FetchError::NotConfigured);
        }
        let mut guard = lock(&self.0);
        if let Some(s) = guard.as_mut()
            && !matches!(s.child.try_wait(), Ok(None))
        {
            *guard = None
        }
        if guard.is_none() {
            *guard = Some(
                start().map_err(|_| FetchError::Offline("PC · engine startup failed".into()))?,
            );
        }
        let s = guard.as_ref().ok_or(FetchError::NotConfigured)?;
        let Some(body) = read(&s.dir, "dashboard.json", super::MAX_BODY_BYTES) else {
            return Err(FetchError::Offline("PC · Binance".into()));
        };
        let mut snapshot = read_body(&body)?;
        snapshot.local = true;
        snapshot.screen = read(&s.dir, "leaders.json", 160000)
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .and_then(|v| Screen::read(&v));
        Ok(snapshot)
    }
}
