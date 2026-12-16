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
}

impl OfficeHost {
    pub fn new(store: SharedStore) -> Self {
        office::load_engines(&lock(&store));
        Self {
            store,
            job: None,
            next: Next::Now,
            generation: 0,
            job_generation: 0,
        }
    }

    /// Once a frame: takes an answer, and asks again when one is due.
    pub fn tick(&mut self, ctx: &egui::Context) {
        if let Some(job) = &mut self.job
            && let Some(answer) =
                job.poll_or(|| Err(FetchError::Offline("the request stopped".to_owned())))
        {
            self.job = None;
            if self.job_generation == self.generation {
                self.next = if answer == Err(FetchError::NotConfigured) {
                    Next::Idle
                } else {
                    Next::At(Instant::now() + Duration::from_millis(REFRESH_MS as u64))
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
        self.job = Some(work_queue::start(Some(ctx.into()), move || {
            #[cfg(debug_assertions)]
            if let Some(answer) = fixture_answer() {
                return answer;
            }
            // Reading the secret may block on the system's store: here, not on a frame.
            let credentials = office::credentials(&lock(&store));
            match credentials {
                Some(credentials) => office::fetch(&credentials),
                None => Err(FetchError::NotConfigured),
            }
        }));
    }

    /// Saves a connection (an empty secret keeps the saved one) and connects again at once.
    pub fn connect(&mut self, connection: &Connection, secret: &str) -> Result<(), String> {
        office::save(&lock(&self.store), connection, secret)?;
        self.restart();
        Ok(())
    }

    /// Forgets the connection and its secret.
    pub fn forget(&mut self) -> Result<(), String> {
        office::forget(&lock(&self.store))?;
        self.restart();
        Ok(())
    }

    /// Asks again now, as after a change of connection or a "Retry".
    pub fn restart(&mut self) {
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

    /// `connect` and `forget` both start over through `restart`; it is called alone here because
    /// the test secret is one value for the whole process, which the service's own tests use.
    #[test]
    fn a_changed_connection_drops_the_last_offices_zones_at_once() {
        let mut host = OfficeHost::new(Arc::new(Mutex::new(Store::open_in_memory().unwrap())));
        let now = now_ms();
        office::publish(
            Ok(OfficeSnapshot {
                built_at: now,
                upload: Upload::Current,
                markets: Vec::new(),
            }),
            now,
        );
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
