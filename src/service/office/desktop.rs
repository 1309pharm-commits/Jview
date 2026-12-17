//! Windows distribution only. The worker runs public-data engines with no UI, no server,
//! no inherited tokens and no IPC beyond its lifetime pipe and private result files.
use super::{FetchError, OfficeSnapshot, read_body};
use crate::model::office::pilot::Screen;
use degenview_market_core::lock::lock;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
const MANIFEST: &str = include_str!(concat!(env!("OUT_DIR"), "/office.sha256"));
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
fn explain(step: &str, e: io::Error) -> String {
    match e.raw_os_error() {
        Some(code) => format!("{step} · Windows {code}"),
        None => format!("{step} · {:?}", e.kind()),
    }
}
// No executable is written to the cache. Use only the four files shipped next to this build.
fn verify(runtime: &Path) -> Result<(), String> {
    let mut lines = MANIFEST.lines();
    for name in PROGRAM {
        let expected = lines
            .next()
            .and_then(|l| l.split_once("  "))
            .filter(|(_, path)| *path == name)
            .ok_or_else(|| "배포 파일 목록 오류".to_string())?
            .0;
        let mut file = fs::File::open(runtime.join(name)).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                format!("runtime/{name} 없음 · ZIP 전체를 풀어 주세요")
            } else {
                explain(name, e)
            }
        })?;
        let mut hash = Sha256::new();
        io::copy(&mut file, &mut hash).map_err(|e| explain(name, e))?;
        if format!("{:x}", hash.finalize()) != expected {
            return Err(format!(
                "runtime/{name} 버전 불일치 · 새 폴더에 ZIP 전체를 풀어 주세요"
            ));
        }
    }
    Ok(())
}
fn start() -> Result<Session, String> {
    let runtime = std::env::current_exe()
        .map_err(|e| explain("앱 위치", e))?
        .with_file_name("runtime");
    verify(&runtime)?;
    let root = crate::paths::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("office");
    fs::create_dir_all(&root).map_err(|e| explain("데이터 폴더", e))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = root.join(format!("run-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir).map_err(|e| explain("세션 생성", e))?;
    let launched = (|| {
        let mut cmd = Command::new(runtime.join("node.exe"));
        cmd.current_dir(&runtime)
            .env_clear()
            .creation_flags(NO_WINDOW)
            .arg(runtime.join("engine").join("desktop.mjs"))
            .arg(dir.join("data"))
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
            Err(explain("계산기 실행", e))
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
#[derive(Default, Clone)]
pub(crate) struct Bulletin {
    pub independent: Option<Arc<Screen>>,
    pub weekly: Option<Arc<Weekly>>,
    pub retry: i64,
    pub stocks_retry: i64,
    pub progress: String,
    pub etf: Option<crate::model::office::etf::Closes>,
    pub screen: Option<Arc<Screen>>,
}
#[derive(serde::Deserialize)]
pub(crate) struct Weekly {
    pub at: i64,
    pub week: String,
    pub issued: bool,
    pub summary: String,
    pub situation: String,
    pub assets: [String; 5],
}
fn json(dir: &Path, name: &str, max: u64) -> Option<serde_json::Value> {
    serde_json::from_str(&read(dir, name, max)?).ok()
}
fn retry(data: &Option<serde_json::Value>) -> i64 {
    data.as_ref()
        .and_then(|v| v["retry"].as_i64())
        .unwrap_or_default()
}
#[derive(Clone, Default)]
pub(crate) struct Monitor(
    Arc<Mutex<Option<Session>>>,
    Arc<Mutex<Bulletin>>,
    Arc<Mutex<Option<Arc<Screen>>>>,
);
impl Monitor {
    pub(crate) fn available() -> bool {
        !MANIFEST.is_empty() && !cfg!(test)
    }
    pub(crate) fn bulletin(&self) -> Bulletin {
        let mut bulletin = lock(&self.1).clone();
        bulletin.independent = lock(&self.2).clone();
        bulletin
    }
    // This is a distinct input, never an OfficeSnapshot or a source of chart zones.
    // File IO runs in the poll job. Neither credentials nor browser data are read.
    pub(crate) fn read_briefing(&self) {
        let read = || {
            let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
            let home = base.join("ZoneNexusV2FreeUploader").join("web-office");
            let json = |file: PathBuf| {
                let meta = file.symlink_metadata().ok()?;
                if !meta.is_file() || meta.len() > 160_000 {
                    return None;
                }
                serde_json::from_slice::<serde_json::Value>(&fs::read(file).ok()?).ok()
            };
            let now = crate::clock::now_ms();
            // A current uploader file supersedes the retired independent briefing.
            if let Some(feed) = json(home.join("feed.json"))
                && let Some(screen) =
                    Screen::home(&feed, json(home.join("daily.json")).as_ref(), now)
            {
                return Some(Arc::new(screen));
            }
            let v = json(base.join("JangssiBriefing").join("desk").join("feed.json"))?;
            let mut screen = Screen::read(&v)?;
            if !screen.fresh(now) {
                return None;
            }
            screen.reviewer = "Independent";
            Some(Arc::new(screen))
        };
        *lock(&self.2) = read();
    }
    pub(crate) fn poll(&self) -> Result<OfficeSnapshot, FetchError> {
        if !Self::available() {
            return Err(FetchError::NotConfigured);
        }
        let mut guard = lock(&self.0);
        let failed = |reason: String| FetchError::Offline(format!("PC · {reason}"));
        if let Some(s) = guard.as_mut() {
            match s.child.try_wait() {
                Ok(None) => {}
                other => {
                    *guard = None;
                    *lock(&self.1) = Bulletin::default();
                    return Err(failed(match other {
                        Ok(Some(status)) => format!("계산기 종료 · {status}"),
                        Err(e) => explain("실행 상태", e),
                        _ => unreachable!(),
                    }));
                }
            }
        }
        if guard.is_none() {
            *guard = Some(start().map_err(failed)?)
        }
        let s = guard.as_ref().ok_or(FetchError::NotConfigured)?;
        let w = json(&s.dir, "weather.json", 16384);
        let screen = json(&s.dir, "leaders.json", 200000).and_then(|v| Screen::read(&v));
        let status = json(&s.dir, "stock-status.json", 512);
        let field = |k: &str| status.as_ref()?.get(k)?.as_u64();
        let progress = if let Some(done) = field("cash") {
            format!("US daily bars  {done} / 144")
        } else if let (Some(done), Some(total)) = (field("checked"), field("total")) {
            format!("Checking futures support  ·  {done} / {total}")
        } else if status.as_ref().is_some_and(|x| x["empty"] == true) {
            "No eligible support zones for the top candidates.".to_owned()
        } else {
            String::new()
        };
        *lock(&self.1) = Bulletin {
            independent: None,
            progress,
            etf: json(&s.dir, "etf.json", 1024).and_then(|v| serde_json::from_value(v).ok()),
            retry: retry(&w),
            stocks_retry: retry(&status),
            weekly: w.and_then(|v| serde_json::from_value(v).ok()).map(Arc::new),
            screen: screen.clone().map(Arc::new),
        };
        let Some(body) = read(&s.dir, "dashboard.json", super::MAX_BODY_BYTES) else {
            return Err(failed("Binance".into()));
        };
        let mut snapshot = read_body(&body)?;
        snapshot.local = true;
        snapshot.screen = screen;
        Ok(snapshot)
    }
}
