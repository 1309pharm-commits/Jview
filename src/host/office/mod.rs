//! Keeps the Labor Office's dashboard coming: one fetch at a time on a worker, every thirty
//! seconds (the office rebuilds it that often), whether or not its page is open, so a chart of
//! one of its futures has its zones. Saving or forgetting the connection starts over at once.

use crate::clock::now_ms;
use crate::model::office::{Engine, OfficeSnapshot, REFRESH_MS};
use crate::service::office::{self, Connection, FetchError, Status};
use crate::service::work_queue::{self, Pending};
use crate::store::SharedStore;
use degenview_market_core::lock::lock;
use eframe::egui;
use std::time::{Duration, Instant};

/// When the next fetch goes out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Next {
    Now,
    At(Instant),
    /// Nothing is asked until the connection changes (none is saved, or one is in flight).
    Idle,
}

pub struct OfficeHost {
    store: SharedStore,
    job: Option<Pending<Result<OfficeSnapshot, FetchError>>>,
    next: Next,
    /// Counts connections: an answer for one replaced since is dropped.
    generation: u64,
    job_generation: u64,
    #[cfg(windows)]
    monitor: office::desktop::Monitor,
    #[cfg(windows)]
    prefer_pc: bool,
    #[cfg(windows)]
    browser: Option<office::browser::Link>,
    #[cfg(windows)]
    auto: Option<office::auto::Link>,
    #[cfg(windows)]
    auto_enabled: bool,
    #[cfg(windows)]
    auto_logout: bool,
}

impl OfficeHost {
    pub fn new(store: SharedStore) -> Self {
        office::load_engines(&lock(&store));
        #[cfg(windows)]
        let auto_enabled = office::auto::Link::supported()
            && lock(&store).setting(office::auto::PREF).unwrap_or(false);
        Self {
            #[cfg(windows)]
            auto_enabled,
            #[cfg(windows)]
            auto: None,
            #[cfg(windows)]
            auto_logout: false,
            store,
            job: None,
            next: Next::Now,
            generation: 0,
            job_generation: 0,
            #[cfg(windows)]
            monitor: office::desktop::Monitor::default(),
            #[cfg(windows)]
            prefer_pc: false,
            #[cfg(windows)]
            browser: None,
        }
    }

    /// Once a frame: takes an answer, and asks again when one is due.
    pub fn tick(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        if self.auto_enabled || self.auto_logout {
            self.tick_auto(ctx);
            return;
        }
        #[cfg(windows)]
        if let Some(link) = &self.browser {
            use std::sync::mpsc::TryRecvError;
            match link.inbox.try_recv() {
                Ok(snapshot) => office::publish(Ok(snapshot), now_ms()),
                Err(TryRecvError::Disconnected) => {
                    let reason = link.reason();
                    self.browser = None;
                    self.next = Next::Idle;
                    office::reset();
                    office::set_status(Status::Failed(FetchError::Offline(reason.into())));
                }
                Err(TryRecvError::Empty) => {}
            }
            ctx.request_repaint_after(Duration::from_secs(1));
            return;
        }
        if let Some(job) = &mut self.job
            && let Some(answer) =
                job.poll_or(|| Err(FetchError::Offline("the request stopped".to_owned())))
        {
            self.job = None;
            if self.job_generation == self.generation {
                let delay = REFRESH_MS as u64;
                #[cfg(windows)]
                let delay = if answer.as_ref().is_ok_and(|x| x.local)
                    || matches!(&answer,Err(FetchError::Offline(r)) if r.starts_with("PC ·"))
                {
                    if matches!(&answer,Err(FetchError::Offline(r)) if r=="PC · Binance") {
                        1000
                    } else {
                        5000
                    }
                } else {
                    delay
                };
                self.next = if answer == Err(FetchError::NotConfigured) {
                    Next::Idle
                } else {
                    Next::At(Instant::now() + Duration::from_millis(delay))
                };
                office::publish(answer, now_ms());
                ctx.request_repaint();
            } else {
                self.next = Next::Now;
            }
        }
        if self.job.is_some() {
            return;
        }
        match self.next {
            Next::Now => self.start(ctx),
            Next::At(at) if Instant::now() >= at => self.start(ctx),
            Next::At(at) => ctx.request_repaint_after(at - Instant::now()),
            Next::Idle => {}
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        if office::feed().snapshot.is_none() {
            office::set_status(Status::Connecting);
        }
        let store = self.store.clone();
        self.job_generation = self.generation;
        self.next = Next::Idle;
        // Android's application handle is thread-local. Lend it to the credentials
        // read only, never to the network operation or another job in the pool.
        #[cfg(target_os = "android")]
        let android = crate::paths::android_app();
        #[cfg(windows)]
        let (monitor, prefer_pc) = (self.monitor.clone(), self.prefer_pc);
        self.job = Some(work_queue::start(Some(ctx.into()), move || {
            #[cfg(debug_assertions)]
            if let Some(answer) = fixture_answer() {
                return answer;
            }
            #[cfg(windows)]
            monitor.read_briefing();
            #[cfg(windows)]
            if prefer_pc {
                return monitor.poll();
            }
            // Reading the secret may block on the system's store: here, not on a frame.
            #[cfg(target_os = "android")]
            let credentials =
                crate::paths::with_android_app(android, || office::credentials(&lock(&store)));
            #[cfg(not(target_os = "android"))]
            let credentials = office::credentials(&lock(&store));
            match credentials {
                // A connected office owns the entire snapshot, including missing fields.
                Some(credentials) => office::fetch(&credentials),
                #[cfg(windows)]
                None if Connection::load(&lock(&store)).is_complete() => {
                    Err(FetchError::Unauthorized)
                }
                #[cfg(windows)]
                None => monitor.poll(),
                #[cfg(not(windows))]
                None => Err(FetchError::NotConfigured),
            }
        }));
    }

    #[cfg(windows)]
    pub(crate) fn bulletin(&self) -> office::desktop::Bulletin {
        self.monitor.bulletin()
    }

    #[cfg(windows)]
    pub fn auto_active(&self) -> bool {
        self.auto_enabled || self.auto_logout
    }

    #[cfg(windows)]
    fn auto_preference(&mut self, on: bool) -> bool {
        if lock(&self.store)
            .set_setting(office::auto::PREF, &on)
            .is_err()
        {
            office::set_status(Status::Failed(FetchError::Offline(
                "Auto · could not save setting".into(),
            )));
            return false;
        }
        self.auto_enabled = on;
        true
    }

    #[cfg(windows)]
    pub fn auto_login(&mut self, ctx: &egui::Context) {
        if self.auto_logout || !self.auto_preference(true) {
            return;
        }
        self.prefer_pc = false;
        self.restart();
        self.job = None;
        self.monitor = office::desktop::Monitor::default();
        office::set_status(Status::Connecting);
        if self.auto.as_ref().is_none_or(|l| !l.request("login")) {
            self.auto = office::auto::Link::start(ctx.into(), true);
        }
    }

    #[cfg(windows)]
    pub fn auto_signout(&mut self, ctx: &egui::Context) {
        if self.auto_logout || !self.auto_preference(false) {
            return;
        }
        self.auto_logout = true;
        office::reset();
        office::set_status(Status::Connecting);
        if self.auto.is_none() {
            self.auto = office::auto::Link::start(ctx.into(), false);
        }
        if self.auto.as_ref().is_none_or(|l| !l.request("logout")) {
            self.auto_logout = false;
            self.auto = None;
            self.next = Next::Idle;
            office::set_status(Status::Failed(FetchError::Offline(
                "Auto · sign-out could not be confirmed".into(),
            )));
        }
    }

    #[cfg(windows)]
    fn tick_auto(&mut self, ctx: &egui::Context) {
        use office::auto::Event;
        use std::sync::mpsc::TryRecvError;
        ctx.request_repaint_after(Duration::from_secs(1));
        if self.auto.is_none() {
            if self.next == Next::Idle {
                return;
            }
            office::set_status(Status::Connecting);
            self.auto = office::auto::Link::start(ctx.into(), false);
            self.next = Next::Idle;
        }
        let Some(link) = &self.auto else {
            office::set_status(Status::Failed(FetchError::Offline(
                "Auto · cannot start sign-in".into(),
            )));
            return;
        };
        match link.inbox.try_recv() {
            Ok(Event::Cleared) => {
                self.auto_logout = false;
                self.use_pc();
            }
            Ok(_) if self.auto_logout => {}
            Ok(Event::Dashboard(board)) => office::publish(Ok(*board), now_ms()),
            Ok(Event::Error(error)) => office::publish(Err(error), now_ms()),
            Err(TryRecvError::Disconnected) => {
                self.auto = None;
                self.next = Next::Idle;
                if self.auto_logout {
                    self.auto_logout = false;
                    office::set_status(Status::Failed(FetchError::Offline(
                        "Auto · sign-out could not be confirmed".into(),
                    )));
                } else if !matches!(office::feed().status, Status::Failed(_)) {
                    office::reset();
                    office::set_status(Status::Failed(FetchError::Offline(
                        "Auto · select Sign in".into(),
                    )));
                } else {
                    let status = office::feed().status.clone();
                    office::reset();
                    office::set_status(status);
                }
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    #[cfg(windows)]
    pub fn browser_active(&self) -> bool {
        self.browser.is_some()
    }
    #[cfg(windows)]
    pub fn start_browser(&mut self, ctx: &egui::Context) -> Option<String> {
        let (link, url) = office::browser::Link::start(ctx.into())?;
        self.restart();
        self.job = None;
        self.monitor = office::desktop::Monitor::default();
        self.browser = Some(link);
        office::set_status(Status::Connecting);
        Some(url)
    }
    #[cfg(windows)]
    pub fn use_pc(&mut self) {
        if self.auto_enabled && !self.auto_preference(false) {
            return;
        }
        self.auto = None;
        self.auto_logout = false;
        self.prefer_pc = true;
        self.restart();
    }
    /// Saves a connection (an empty secret keeps the saved one) and connects again at once.
    pub fn connect(&mut self, connection: &Connection, secret: &str) -> Result<(), String> {
        let before = self.connection();
        let result = office::save(&lock(&self.store), connection, secret);
        #[cfg(windows)]
        if result.is_ok() {
            self.prefer_pc = false;
            self.monitor = office::desktop::Monitor::default();
        }
        self.settle(&before, result)
    }

    /// Forgets the connection and its secret.
    pub fn forget(&mut self) -> Result<(), String> {
        let before = self.connection();
        let result = office::forget(&lock(&self.store));
        self.settle(&before, result)
    }

    /// After a save or a forget: starts over (the last dashboard dropped, an answer in flight
    /// for the old connection ignored) when it succeeded or changed the saved connection before
    /// failing. A failure that changed nothing, such as a mistyped address, keeps what is shown.
    fn settle(&mut self, before: &Connection, result: Result<(), String>) -> Result<(), String> {
        if result.is_ok() || self.connection() != *before {
            self.restart();
        }
        result
    }

    /// Asks again now, as after a change of connection or a "Retry".
    pub fn refresh(&mut self) {
        #[cfg(windows)]
        if self.auto_enabled {
            if self.auto.as_ref().is_none_or(|link| !link.request("read")) {
                self.auto = None;
                self.next = Next::Now;
            }
            return;
        }
        #[cfg(windows)]
        if let Some(link) = &self.browser {
            link.refresh();
            return;
        }
        self.restart();
    }
    pub fn restart(&mut self) {
        #[cfg(windows)]
        {
            self.browser = None;
        }
        office::reset();
        self.generation += 1;
        self.next = Next::Now;
    }

    pub fn connection(&self) -> Connection {
        Connection::load(&lock(&self.store))
    }

    pub fn set_shows(&self, engine: Engine, shown: bool) -> Result<(), String> {
        office::set_shows(&lock(&self.store), engine, shown)
    }
}

/// Development builds only: `DEGENVIEW_OFFICE_FIXTURE=<dashboard.json>` reads the dashboard from a
/// file instead of the office, dated now, so the page and the zones on charts can be looked at
/// without a service token. Release builds leave this out.
#[cfg(debug_assertions)]
fn fixture_answer() -> Option<Result<OfficeSnapshot, FetchError>> {
    let path = std::env::var_os("DEGENVIEW_OFFICE_FIXTURE")?;
    let answer = std::fs::read_to_string(&path)
        .map_err(|error| FetchError::Offline(error.to_string()))
        .and_then(|body| crate::model::office::parse(&body).map_err(FetchError::NotDashboard))
        .map(|mut snapshot| {
            // A recorded dashboard reads as built now; a server placeholder keeps its own times.
            if snapshot.upload == crate::model::office::Upload::Current {
                snapshot.built_at = now_ms();
            }
            snapshot
        });
    Some(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::office::Upload;
    use crate::store::Store;
    use std::sync::{Arc, Mutex};

    fn publish_now() -> i64 {
        let now = now_ms();
        office::publish(
            Ok(OfficeSnapshot {
                built_at: now,
                upload: Upload::Current,
                markets: Vec::new(),
                screen: None,
                local: false,
            }),
            now,
        );
        now
    }

    /// The feed is one value for the process: the tests that publish into it take turns.
    static FEED_TURN: Mutex<()> = Mutex::new(());

    #[test]
    fn a_failed_save_or_forget_starts_over_only_when_it_changed_the_connection() {
        let _turn = degenview_market_core::lock::lock(&FEED_TURN);
        let store = Arc::new(Mutex::new(Store::open_in_memory().unwrap()));
        let mut host = OfficeHost::new(Arc::clone(&store));
        let now = publish_now();
        let generation = host.generation;

        // A mistyped address fails before anything is written: what is shown stays.
        let typo = Connection {
            url: "http://office.example.com".into(),
            client_id: "client.access".into(),
            ..Connection::default()
        };
        assert!(host.connect(&typo, "").is_err());
        assert_eq!(host.generation, generation);
        assert!(office::current(now).is_some());

        // A step that failed after the saved connection changed (the secret store refusing,
        // say): the old dashboard goes and an answer in flight for it will be dropped.
        let before = host.connection();
        lock(&store)
            .set_setting(
                "office.connection",
                &Connection {
                    url: "https://new.example.com".into(),
                    client_id: "client.access".into(),
                    ..Connection::default()
                },
            )
            .unwrap();
        assert!(host.settle(&before, Err("refused".into())).is_err());
        assert_ne!(host.generation, generation);
        assert!(office::current(now).is_none());
        assert_eq!(host.next, Next::Now);
    }

    #[test]
    fn an_answer_in_flight_for_a_replaced_connection_is_dropped() {
        let _turn = degenview_market_core::lock::lock(&FEED_TURN);
        let ctx = egui::Context::default();
        let mut host = OfficeHost::new(Arc::new(Mutex::new(Store::open_in_memory().unwrap())));
        office::reset();
        host.tick(&ctx); // a fetch for the first connection: it will answer "not set up"
        assert!(host.job.is_some());
        host.restart();
        let now = publish_now(); // what the new connection shows meanwhile
        let deadline = Instant::now() + Duration::from_secs(10);
        while host.job_generation != host.generation && Instant::now() < deadline {
            host.tick(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            host.job_generation, host.generation,
            "the old fetch never answered"
        );
        // Published, the old "not set up" would have emptied the feed: it was dropped, and a
        // fetch for the new connection went out in its place.
        assert!(office::current(now).is_some());
        assert!(host.job.is_some());
    }

    /// `connect` and `forget` both start over through `restart`; it is called alone here because
    /// the test secret is one value for the whole process, which the service's own tests use.
    #[test]
    fn a_changed_connection_drops_the_last_offices_zones_at_once() {
        let _turn = degenview_market_core::lock::lock(&FEED_TURN);
        let mut host = OfficeHost::new(Arc::new(Mutex::new(Store::open_in_memory().unwrap())));
        let now = publish_now();
        assert!(office::current(now).is_some());
        let generation = host.generation;
        host.restart();
        assert!(office::current(now).is_none());
        assert_eq!(office::feed().status, Status::NotConfigured);
        // An answer still in flight for the old connection is dropped when it lands.
        assert_ne!(host.generation, generation);
        assert_eq!(host.next, Next::Now);
    }
}
