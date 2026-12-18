//! The Labor Office page: the office's four futures with their price, the zones its two GTS
//! engines found, how far the price is from them and whether the engines agree, under a line that
//! says how fresh the dashboard is. A market's card opens its perpetual on a chart, where the
//! same zones are drawn. The desktop shows it as a tab; a phone as a page of the tab bar.
//!
//! Everything shown comes from `service::office`'s last answer; `host::office` keeps it coming.

mod converter;
mod pilot;
use crate::clock::now_ms;
use crate::host::office::OfficeHost;
use crate::i18n::tr;
use crate::model::PriceFormat;
use crate::model::office::{
    self, Agreement, Engine, EngineZones, OfficeMarket, OfficeSnapshot, Side, Withheld, Zone,
};
use crate::model::timezone::ChartTimezone;
use crate::service::office::{self as feed, Connection, FetchError, Status};
use crate::service::watchlist_quotes::{WatchlistQuoteBook, WatchlistQuoteCoordinator};
use crate::ui::icons::Icon;
use crate::ui::kit::{self, MEDIUM, REGULAR, SEMIBOLD, size};
use crate::ui::theme;
use degenview_market_core::InstrumentId;
use eframe::egui::{self, Color32, Ui};
use std::sync::{Arc, Mutex};

/// What the person asked of the page.
#[derive(Clone, Debug, PartialEq)]
pub enum OfficeAction {
    /// Show this market on a chart.
    Open(InstrumentId),
}

const PADDING: f32 = 16.0;
const GAP: f32 = 12.0;
/// Wider than this, the cards stand two abreast.
const WIDE: f32 = 760.0;

/// The connection form's fields while it is open.
#[derive(Default)]
struct Form {
    url: String,
    client_id: String,
    secret: String,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Page {
    #[default]
    Gts,
    Leaders,
    Weather,
    Etf,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum List {
    #[default]
    Nearby,
    Long,
    Short,
    All,
}
impl List {
    fn includes(self, side: Side) -> bool {
        match self {
            Self::Long => side == Side::Long,
            Self::Short => side == Side::Short,
            _ => true,
        }
    }
}
#[derive(Default)]
pub struct OfficeView {
    form: Option<Form>,
    page: Page,
    list: List,
    converter: converter::Converter,
    #[cfg(windows)]
    browser_error: bool,
}

impl OfficeView {
    /// Draws the page in `ui`'s rectangle and returns what was clicked.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        host: &Arc<Mutex<OfficeHost>>,
        book: &WatchlistQuoteBook,
        coordinator: &WatchlistQuoteCoordinator,
    ) -> Vec<OfficeAction> {
        let mut actions = Vec::new();
        let state = feed::feed();
        let now = now_ms();
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, theme::background());
        #[cfg(windows)]
        let built_in = feed::desktop::Monitor::available();
        #[cfg(not(windows))]
        let built_in = false;
        if !built_in && state.status == Status::NotConfigured && self.form.is_none() {
            self.form = Some(Form::from(&lock(host).connection()));
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(PADDING);
            let id = ui.scope_id().with("desk-pages");
            let width = ui.available_width().min(560.0) - PADDING;
            let weather = if width < 465.0 {
                "Weather"
            } else {
                "Market Weather"
            };
            let etf = if width < 465.0 {
                "ETF"
            } else {
                "ETF Converter"
            };
            kit::segmented_filling(
                ui,
                id,
                &[
                    (Page::Gts, "GTS Zones"),
                    (Page::Leaders, "Leaders"),
                    (Page::Weather, weather),
                    (Page::Etf, etf),
                ],
                &mut self.page,
                width,
            );
        });
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt(("office-body",self.page,self.list))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let room = ui.available_width();
                let width = (room - 2.0 * PADDING).clamp(240.0, 1460.0);
                ui.add_space(PADDING);
                ui.horizontal(|ui| {
                    ui.add_space(((room-width)*0.5).max(PADDING));
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        self.header(ui, host, &state, now);
                        ui.add_space(GAP);
                        if let Some(form) = &mut self.form {
                            let close = connection_form(ui, host, form);
                            if close {
                                self.form = None;
                            }
                            ui.add_space(GAP);
                        }
                        let startup_error=matches!(&state.status, Status::Failed(FetchError::Offline(msg)) if msg.starts_with("PC · ") && msg!="PC · Binance");
                        #[cfg(windows)]
                        let bulletin=lock(host).bulletin();
                        let screen=state.current(now).and_then(|x|x.screen.as_ref()).filter(|s|s.fresh(now));
                        #[cfg(windows)]
                        let pc=state.snapshot.as_ref().is_some_and(|x|x.local) || matches!(&state.status,Status::Failed(FetchError::Offline(msg)) if msg.starts_with("PC · "));
                        #[cfg(windows)]
                        let screen=if pc {bulletin.screen.as_deref().filter(|s|s.fresh(now)).or(screen)}else{screen};
                        #[cfg(not(windows))]
                        let pc=false;
                        // Keep exchange quotes, ETF conversion and zones tied to the original data source.
                        let etf_screen = screen;
                        #[cfg(windows)]
                        let screen = bulletin.independent.as_deref()
                            .filter(|b| pc && b.fresh(now) && screen.is_none_or(|s| b.as_of >= s.as_of))
                            .or(screen);
                        match self.page {
                        Page::Gts=>{
                        if let Some(snapshot) = &state.snapshot {
                            let current = snapshot.is_current(now);
                            ui.label(kit::text("TP1 is the first target candidate. Select a ticker to open its futures chart.",size::CALLOUT,REGULAR,theme::text_secondary()));
                            ui.add_space(6.0);
                            markets(ui,snapshot,current,width,self.list,&mut actions);
                        } else if built_in && self.form.is_none() {
                            ui.horizontal_wrapped(|ui|{
                              for symbol in office::SYMBOLS{
                                if kit::push_button(ui,None,symbol,true).clicked(){
                                  actions.push(OfficeAction::Open(office::futures_instrument(symbol)));
                                }
                              }
                            });
                            ui.label("Select a ticker to open its futures chart. Zones appear once prices are verified.");
                        } else if self.form.is_none() {
                            ui.label(kit::text(
                                tr!("Waiting for the office's first answer"),
                                size::BODY,
                                REGULAR,
                                theme::text_secondary(),
                            ));
                        }
                        ui.add_space(GAP);
                        }
                        Page::Leaders=>{
                        if let Some(screen)=screen{
                            // The watchlist coordinator shares existing Binance subscriptions with chart tabs.
                            let wanted=screen.rows.iter().filter(|r|r.score.is_some()&&r.zones.iter().any(|z|z.low<=r.price)).take(7)
                                .map(|r|office::futures_instrument(&r.ticker)).collect();
                            coordinator.set_sidebar_demand(1<<56,wanted,true);
                            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                            pilot::show(ui,screen,&mut actions,pc,|id|{
                                let q=book.get(id)?;
                                if q.freshness!=crate::model::watchlist::quote::Freshness::Live{return None}
                                office::pilot::fresh_quote(q.last?,q.timestamp_ms?,now)
                            });
                        }else if !startup_error{
                            #[cfg(windows)]
                            let message=if pc && bulletin.stocks_retry>now{format!("Delayed · Retry at {}",kst(bulletin.stocks_retry))}
                            else if pc && !bulletin.progress.is_empty(){bulletin.progress.clone()}
                            else if pc {"Scanning US stocks".to_owned()} else {"Waiting for the web shortlist".to_owned()};
                            #[cfg(not(windows))]
                            let message="Waiting for the web shortlist".to_owned();
                            ui.label(message);
                            ui.add_space(GAP);
                        }
                        }
                        Page::Weather=>{
                            #[cfg(windows)]
                            if pc && screen.is_none_or(|s|s.weekly.is_empty()) {pilot::weather(ui,&bulletin,now,startup_error);ui.add_space(GAP);}
                            if let Some(screen)=screen {
                                pilot::regime(ui,screen,pc,&mut actions);
                            }else{ui.label("Waiting for fresh market data.");}
                        }
                        Page::Etf=>{
                        let quotes=etf_screen.and_then(|s|s.etf.as_ref());
                        #[cfg(windows)]
                        let quotes=if pc {bulletin.etf.as_ref()} else {quotes};
                        self.converter.show(ui,quotes,now);
                        }
                        }

                    });
                });
                ui.add_space(PADDING);
            });
        actions
    }

    /// The title, the freshness line, and the page's controls.
    fn header(&mut self, ui: &mut Ui, host: &Arc<Mutex<OfficeHost>>, state: &feed::Feed, now: i64) {
        #[cfg(windows)]
        let browser = lock(host).browser_active();
        #[cfg(windows)]
        let auto = lock(host).auto_active();
        #[cfg(not(windows))]
        let auto = false;
        ui.horizontal_wrapped(|ui| {
            // The office's own name, a proper noun in every language.
            ui.label(kit::text(
                "Labor Office",
                size::TITLE2,
                SEMIBOLD,
                theme::text_primary(),
            ));
            ui.add_space(8.0);
            #[cfg(windows)]
            if feed::auto::Link::supported() && !browser {
                if !auto || matches!(state.status, Status::Failed(_)) {
                    let name = if auto {
                        tr!("Sign in")
                    } else {
                        tr!("Auto connect")
                    };
                    if kit::push_button(ui, None, name, true).clicked() {
                        self.form = None;
                        self.browser_error = false;
                        lock(host).auto_login(ui.ctx());
                    }
                }
                if auto && kit::push_button(ui, None, tr!("Sign out"), true).clicked() {
                    lock(host).auto_signout(ui.ctx());
                }
            }
            #[cfg(windows)]
            if auto {
                ui.label(kit::text(
                    tr!("Auto connect"),
                    size::BODY,
                    SEMIBOLD,
                    theme::text_secondary(),
                ));
            } else if browser {
                if kit::push_button(ui, None, tr!("Stop browser sync"), true).clicked() {
                    lock(host).use_pc();
                }
            } else if kit::push_button(ui, None, tr!("Browser sync"), true).clicked() {
                let url = lock(host).start_browser(ui.ctx());
                self.browser_error = url.is_none();
                if let Some(url) = url {
                    self.form = None;
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
            kit::open_button(
                ui,
                "Open web",
                "https://zone-nexus-v2.1309pharm.workers.dev/?tab=weather",
            );
            if kit::push_button(ui, Some(Icon::Repeat), "Refresh", true).clicked() {
                lock(host).refresh();
            }
            #[cfg(windows)]
            if !auto
                && !browser
                && feed::desktop::Monitor::available()
                && (self.form.is_some()
                    || state.snapshot.as_ref().is_some_and(|s| !s.local)
                    || matches!(state.status, Status::Failed(FetchError::Unauthorized)))
                && kit::push_button(ui, None, "Local mode", true).clicked()
            {
                lock(host).use_pc();
                self.form = None;
            }
            if !auto
                && kit::push_button(
                    ui,
                    Some(Icon::Key),
                    if cfg!(windows) {
                        "Connect"
                    } else {
                        tr!("Connection")
                    },
                    true,
                )
                .clicked()
            {
                self.form = match self.form {
                    Some(_) => None,
                    None => Some(Form::from(&lock(host).connection())),
                };
            }
        });
        ui.add_space(6.0);
        #[cfg(windows)]
        if self.browser_error {
            ui.label(kit::text(
                tr!("Cannot start browser sync. Close other sessions and try again."),
                size::BODY,
                MEDIUM,
                kit::RED,
            ));
        }
        #[cfg(windows)]
        if browser && state.snapshot.is_none() {
            ui.label(kit::text(
                tr!("Sign in and approve in the browser within 5 minutes. Keep that tab open."),
                size::BODY,
                MEDIUM,
                kit::ORANGE,
            ));
        }
        let (colour, line) =
            if auto && matches!(state.status, Status::Failed(FetchError::Unauthorized)) {
                (
                    kit::ORANGE,
                    tr!("Sign in to renew your Office session.").to_owned(),
                )
            } else {
                freshness(state, now)
            };
        ui.horizontal_wrapped(|ui| {
            let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, colour);
            if let Some(s) = state.current(now)
                && !s.local
                && !matches!(state.status, Status::Failed(_))
            {
                ui.label(kit::text(
                    tr!("Web connected"),
                    size::BODY,
                    SEMIBOLD,
                    kit::GREEN,
                ));
            }
            #[cfg(windows)]
            if browser && state.snapshot.is_some() {
                ui.label(kit::text(
                    tr!("Browser sync"),
                    size::BODY,
                    SEMIBOLD,
                    theme::text_primary(),
                ));
            }
            ui.label(kit::text(
                line,
                size::CALLOUT,
                REGULAR,
                theme::text_secondary(),
            ));
        });
        #[cfg(windows)]
        let home = lock(host)
            .bulletin()
            .independent
            .is_some_and(|s| s.reviewer == "Home" && s.fresh(now));
        #[cfg(not(windows))]
        let home = false;
        if state.snapshot.as_ref().is_some_and(|s| s.local) && self.form.is_none() && home {
            ui.label(kit::text(
                tr!("Home briefing · Local GTS"),
                size::BODY,
                SEMIBOLD,
                kit::GREEN,
            ));
        }
        #[cfg(not(windows))]
        if state.snapshot.as_ref().is_some_and(|s| s.local) && self.form.is_none() && !home {
            ui.label(kit::text(tr!("Local data. Use Connect with a Cloudflare Access reader token to see the web briefing."),size::CALLOUT,REGULAR,kit::ORANGE));
        }
        ui.add_space(6.0);
        #[cfg(windows)]
        if !auto
            && !browser
            && state.snapshot.as_ref().is_some_and(|s| s.local)
            && self.form.is_none()
        {
            ui.label(kit::text(
                tr!("Auto connect remembers your sign-in on this PC. No browser tab needed."),
                size::BODY,
                REGULAR,
                theme::text_secondary(),
            ));
        }
        if self.page != Page::Gts {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let id = ui.scope_id().with("office-zones");
            kit::segmented(
                ui,
                id,
                &[
                    (List::Nearby, "Overview"),
                    (List::Long, "Long"),
                    (List::Short, "Short"),
                    (List::All, "All"),
                ],
                &mut self.list,
            );
            ui.add_space(8.0);
            ui.label("On chart");
            for engine in Engine::ALL {
                let mut shown = feed::shows(engine);
                let label = match engine {
                    Engine::V1 => "v1",
                    Engine::V2 => "v2",
                };
                let tooltip = match engine {
                    Engine::V1 => tr!("v1 zones on charts"),
                    Engine::V2 => tr!("v2 zones on charts"),
                };
                if kit::switch(ui, &mut shown, label)
                    .on_hover_text(tooltip)
                    .clicked()
                {
                    let _ = lock(host).set_shows(engine, shown);
                    ui.ctx().request_repaint();
                }
                ui.label(kit::text(
                    label,
                    size::CALLOUT,
                    REGULAR,
                    theme::text_primary(),
                ));
                ui.add_space(16.0);
            }
        });
    }
}

fn lock(host: &Arc<Mutex<OfficeHost>>) -> std::sync::MutexGuard<'_, OfficeHost> {
    degenview_market_core::lock::lock(host)
}

impl From<&Connection> for Form {
    fn from(connection: &Connection) -> Self {
        Self {
            url: if connection.url.is_empty() {
                "https://zone-nexus-v2.1309pharm.workers.dev".to_owned()
            } else {
                connection.url.clone()
            },
            client_id: connection.client_id.clone(),
            secret: String::new(),
            error: None,
        }
    }
}

/// The address and the service token. Returns whether the form is done with.
fn connection_form(ui: &mut Ui, host: &Arc<Mutex<OfficeHost>>, form: &mut Form) -> bool {
    let mut done = false;
    kit::card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(kit::text(
            tr!("Connect the Labor Office"),
            size::HEADLINE,
            SEMIBOLD,
            theme::text_primary(),
        ));
        kit::field_hint(
            ui,
            tr!("A Cloudflare Access service token made for reading the dashboard. The PC uploader's key is never needed here."),
        );
        ui.add_space(10.0);
        kit::field(
            ui,
            "office-url",
            tr!("Office address"),
            None,
            "https://",
            &mut form.url,
            false,
        );
        ui.add_space(10.0);
        kit::field(
            ui,
            "office-client-id",
            tr!("Access client ID"),
            None,
            "….access",
            &mut form.client_id,
            false,
        );
        ui.add_space(10.0);
        kit::field(
            ui,
            "office-client-secret",
            tr!("Access client secret"),
            Some(tr!("Left empty, the saved secret is kept.")),
            "",
            &mut form.secret,
            true,
        );
        if let Some(error) = &form.error {
            ui.add_space(8.0);
            ui.label(kit::text(error, size::CALLOUT, REGULAR, kit::RED));
        }
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            if kit::push_button(ui, None, tr!("Connect"), true).clicked() {
                let connection = Connection {
                    url: form.url.clone(),
                    client_id: form.client_id.clone(),
                    ..Connection::default()
                };
                if let Err(error) = feed::origin(&connection.url) {
                    form.error = Some(match error {
                        feed::AddressError::NotHttps => {
                            tr!("Only an https:// address is accepted").to_owned()
                        }
                        _ => tr!("Enter only the office's https:// address, without a path, query, # or login").to_owned(),
                    });
                } else if connection.client_id.trim().is_empty() {
                    form.error = Some(tr!("Enter the client ID").to_owned());
                } else {
                    match lock(host).connect(&connection, &form.secret) {
                        Ok(()) => done = true,
                        // Already a sentence for the reader (the address, a new secret needed)
                        // or the store's own failure.
                        Err(error) => form.error = Some(error),
                    }
                }
            }
            if kit::push_button(ui, None, tr!("Forget"), true).clicked() {
                match lock(host).forget() {
                    Ok(()) => *form = Form::default(),
                    Err(error) => form.error = Some(tr!("Could not save: {error}", error = error)),
                }
            }
            if kit::push_button(ui, None, tr!("Cancel"), true).clicked() {
                done = true;
            }
        });
    });
    done
}

/// The dot's colour and the line beside it.
fn freshness(state: &feed::Feed, now: i64) -> (Color32, String) {
    match &state.status {
        Status::NotConfigured => return (theme::text_tertiary(), tr!("Not connected").to_owned()),
        Status::Failed(FetchError::Unauthorized) => {
            return (
                kit::RED,
                tr!("Access refused: check the service token").to_owned(),
            );
        }
        _ => {}
    }
    let Some(snapshot) = &state.snapshot else {
        return match &state.status {
            Status::Failed(FetchError::Offline(s)) if s == "PC · Binance" => (
                theme::text_secondary(),
                "Checking Binance quotes · BTC / ETH / QQQ / EWY".to_owned(),
            ),
            Status::Failed(error) => (kit::RED, error_text(error)),
            _ => (theme::text_tertiary(), tr!("Connecting…").to_owned()),
        };
    };
    let last = kst(snapshot.built_at);
    if snapshot.local && snapshot.is_current(now) {
        let ready = snapshot
            .markets
            .iter()
            .filter(|m| m.price.is_some())
            .count();
        if let Status::Failed(e) = &state.status {
            return (kit::ORANGE, error_text(e));
        }
        return (
            if ready == 4 { kit::GREEN } else { kit::ORANGE },
            format!("Local GTS · {ready}/4 · {last}"),
        );
    }
    match (&state.status, snapshot.is_current(now)) {
        (Status::Failed(error), true) => (
            kit::ORANGE,
            tr!(
                "Retrying · last built {time} · {error}",
                time = last,
                error = error_text(error)
            ),
        ),
        (_, true) => (
            kit::GREEN,
            tr!(
                "Live · built {time} · {seconds} s ago",
                time = last,
                seconds = snapshot.age_ms(now).max(0) / 1_000
            ),
        ),
        (Status::Failed(error), false) => (
            kit::ORANGE,
            tr!(
                "Delayed: zones hidden · last built {time} · {error}",
                time = last,
                error = error_text(error)
            ),
        ),
        (_, false) => (
            kit::ORANGE,
            tr!("Delayed: zones hidden · last built {time}", time = last),
        ),
    }
}

fn error_text(error: &FetchError) -> String {
    match error {
        FetchError::NotConfigured => tr!("Not connected").to_owned(),
        FetchError::Offline(reason) if reason == "PC · Binance" => {
            "Checking Binance quotes · BTC / ETH / QQQ / EWY".to_owned()
        }
        FetchError::Offline(reason) if reason.starts_with("PC · ") => reason.clone(),
        FetchError::Offline(reason) => tr!("Offline ({reason})", reason = reason),
        FetchError::Unauthorized => tr!("Access refused: check the service token").to_owned(),
        FetchError::Server(status) => tr!("The office answered HTTP {status}", status = status),
        FetchError::NotDashboard(_) => tr!("The answer is not the office's dashboard").to_owned(),
    }
}

/// `2026-11-06 13:46:15 KST`: the office keeps Korean time.
fn kst(epoch_ms: i64) -> String {
    let offset = ChartTimezone::Seoul
        .offset_at(epoch_ms)
        .unwrap_or(9 * 3_600);
    format!(
        "{} KST",
        crate::format::timestamp_seconds_with_offset(epoch_ms, offset)
    )
}

/// The four markets, two abreast on a wide page.
fn markets(
    ui: &mut Ui,
    snapshot: &OfficeSnapshot,
    current: bool,
    width: f32,
    list: List,
    actions: &mut Vec<OfficeAction>,
) {
    let columns = if width >= 1380.0 {
        4
    } else if width >= WIDE {
        2
    } else {
        1
    };
    let card_width = (width - GAP * (columns - 1) as f32) / columns as f32;
    for row in snapshot.markets.chunks(columns) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for market in row {
                ui.vertical(|ui| {
                    ui.set_width(card_width);
                    let opened = market_card(ui, market, current, list);
                    if opened {
                        actions.push(OfficeAction::Open(office::futures_instrument(
                            market.symbol,
                        )));
                    }
                    if current && list == List::Nearby {
                        let now = now_ms();
                        if market.notes.iter().any(|n| n.expires > now) {
                            ui.push_id(market.symbol, |ui| {
                                ui.collapsing(tr!("Zone analysis"), |ui| {
                                    for z in ladder(market) {
                                        let Some(n) =
                                            market.notes.iter().find(|n| n.matches(z, now))
                                        else {
                                            continue;
                                        };
                                        ui.separator();
                                        ui.label(kit::text(
                                            format!(
                                                "{}   {}   ·   {} – {}   ·   {}",
                                                z.engine.label(),
                                                z.side.label(),
                                                z.low,
                                                z.high,
                                                n.focus
                                            ),
                                            size::BODY,
                                            SEMIBOLD,
                                            theme::text_primary(),
                                        ));
                                        if let Some((reading, test)) = &n.gpt {
                                            pilot::condition(ui, "GPT", reading, kit::GREEN);
                                            pilot::condition(ui, tr!("Confirm"), test, kit::GREEN);
                                        } else {
                                            pilot::condition(
                                                ui,
                                                tr!("Confirm"),
                                                &n.test,
                                                kit::GREEN,
                                            );
                                        }
                                        pilot::condition(
                                            ui,
                                            tr!("Invalid if"),
                                            &n.invalid,
                                            kit::RED,
                                        );
                                    }
                                });
                            });
                        }
                    }
                });
            }
        });
        ui.add_space(GAP);
    }
}

// One nearest zone per engine and side, in descending price order.
fn ladder(market: &OfficeMarket) -> Vec<&Zone> {
    let Some(price) = market.price else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(4);
    for engine in Engine::ALL {
        for side in [Side::Short, Side::Long] {
            if let Some(z) = market
                .engine(engine)
                .zones()
                .iter()
                .filter(|z| z.side == side)
                .min_by(|a, b| a.distance(price).total_cmp(&b.distance(price)))
            {
                out.push(z);
            }
        }
    }
    out.sort_by(|a, b| b.low.midpoint(b.high).total_cmp(&a.low.midpoint(a.high)));
    out
}

/// One market's card. Returns whether it was clicked.
fn market_card(ui: &mut Ui, market: &OfficeMarket, current: bool, list: List) -> bool {
    let instrument = office::futures_instrument(market.symbol);
    let format = PriceFormat::quoted(instrument.source, &instrument.symbol);
    let id = ui.scope_id().with(("office-market", market.symbol));
    let inner = kit::card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(kit::text(
                market.symbol,
                size::TITLE2,
                SEMIBOLD,
                theme::text_primary(),
            ));
            if list != List::Nearby
                || !current
                || market.zones().next().is_none()
                || market.price.is_none()
            {
                let price = market
                    .price
                    .map_or_else(|| "—".to_owned(), |x| format.format(x));
                ui.label(kit::text(
                    price,
                    size::TITLE2,
                    MEDIUM,
                    theme::text_primary(),
                ));
            }
        });
        if let Some(at) = market.price_at {
            ui.label(kit::text(
                kst(at),
                size::CALLOUT,
                REGULAR,
                theme::text_secondary(),
            ));
        }
        ui.add_space(4.0);
        if !current {
            ui.label(kit::text(
                tr!("Zones hidden: the dashboard is out of date"),
                size::CALLOUT,
                REGULAR,
                kit::ORANGE,
            ));
            return;
        }
        if market.has_overlap()
            && market
                .zones()
                .any(|z| list.includes(z.side) && z.agreement.is_some())
        {
            ui.label(kit::text(
                "v1 + v2 overlap",
                size::CALLOUT,
                MEDIUM,
                theme::text_secondary(),
            ))
            .on_hover_text(tr!("v1 and v2 zones overlap"));
        }
        if list == List::Nearby
            && let Some(price) = market.price
            && market.zones().next().is_some()
        {
            let current_line = |ui: &mut Ui| {
                ui.add_space(3.);
                egui::Frame::new()
                    .fill(kit::ORANGE.gamma_multiply(0.10))
                    .inner_margin(egui::Margin::symmetric(8, 7))
                    .corner_radius(5.)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(kit::text(
                            format!("{}    {} USDT", tr!("Current price"), format.format(price)),
                            size::TITLE2,
                            SEMIBOLD,
                            kit::ORANGE,
                        ));
                    });
                ui.add_space(5.);
            };
            let mut pending = true;
            for z in ladder(market) {
                if pending && z.low.midpoint(z.high) <= price {
                    current_line(ui);
                    pending = false;
                }
                ui.horizontal_wrapped(|ui| {
                    let color = if z.side == Side::Long {
                        kit::GREEN
                    } else {
                        kit::RED
                    };
                    ui.label(kit::text(
                        format!(
                            "{}  {}  {}",
                            z.engine.label(),
                            z.side.label(),
                            z.grade.as_deref().unwrap_or("")
                        ),
                        size::BODY,
                        SEMIBOLD,
                        color,
                    ));
                    ui.label(kit::text(
                        format!("{} – {}", format.format(z.low), format.format(z.high)),
                        14.,
                        MEDIUM,
                        theme::text_primary(),
                    ));
                    let gap = (price.clamp(z.low, z.high) / price - 1.) * 100.;
                    let distance = if z.contains(price) {
                        "In zone".to_owned()
                    } else {
                        format!("{gap:+.2}%")
                    };
                    ui.label(kit::text(
                        distance,
                        size::CALLOUT,
                        MEDIUM,
                        if z.contains(price) {
                            kit::ORANGE
                        } else {
                            theme::text_secondary()
                        },
                    ));
                });
                pay_row(ui, z, true);
                ui.add_space(3.);
                ui.separator();
                ui.add_space(3.);
            }
            if pending {
                current_line(ui);
            }
            for engine in Engine::ALL {
                if matches!(market.engine(engine), EngineZones::Withheld(_)) {
                    engine_rows(ui, market, engine, format, list);
                }
            }
            return;
        }
        for engine in Engine::ALL {
            ui.add_space(6.0);
            engine_rows(ui, market, engine, format, list);
        }
    });
    let response = ui
        .interact(inner.response.rect, id, egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let response = response.on_hover_text(tr!(
        "{symbol} · Binance USD-M perpetual",
        symbol = instrument.symbol
    ));
    let response = crate::ui::accessibility::label_as(
        response,
        egui::Role::Button,
        &tr!("Open {symbol} on a chart", symbol = instrument.symbol),
    );
    response.clicked()
}

/// One engine's line and its zones.
fn engine_rows(
    ui: &mut Ui,
    market: &OfficeMarket,
    engine: Engine,
    format: PriceFormat,
    list: List,
) {
    let zones = market.engine(engine);
    let title = match zones {
        EngineZones::Ready(_) if list == List::Long || list == List::Short => {
            let side = if list == List::Long {
                Side::Long
            } else {
                Side::Short
            };
            format!(
                "{}    ·    {}   {}",
                engine.label(),
                side.label(),
                zones.count(side)
            )
        }
        EngineZones::Ready(_) => tr!(
            "{engine} · LONG {long} · SHORT {short}",
            engine = engine.label(),
            long = zones.count(Side::Long),
            short = zones.count(Side::Short)
        ),
        EngineZones::Withheld(withheld) => tr!(
            "{engine} · {reason}",
            engine = engine.label(),
            reason = withheld_text(withheld)
        ),
    };
    ui.label(kit::text(
        title,
        size::CALLOUT,
        SEMIBOLD,
        theme::text_primary(),
    ));
    for zone in zones.zones().iter().filter(|z| list.includes(z.side)) {
        ui.add_space(5.0);
        zone_row(ui, zone, market.price, format);
        pay_row(ui, zone, false);
        ui.add_space(4.0);
    }
}

fn withheld_text(withheld: &Withheld) -> String {
    match withheld {
        Withheld::Unavailable(code) if code.contains("CLOCK_") => {
            "Exchange clock delayed · Retrying".to_owned()
        }
        Withheld::Unavailable(code) if code.contains("NETWORK") || code.contains("HTTP_") => {
            format!("Quote unavailable · {code}")
        }
        Withheld::Waiting => tr!("waiting for the office").to_owned(),
        Withheld::Unavailable(code) => tr!("unavailable ({code})", code = code),
        Withheld::OtherProduct(product) => tr!(
            "computed on another product ({product}): not drawn on the futures chart",
            product = product
        ),
        Withheld::Malformed => tr!("answer out of contract: not shown").to_owned(),
    }
}

fn pay_row(ui: &mut Ui, zone: &Zone, compact: bool) {
    let Some(plan) = zone.pay.as_ref() else {
        ui.label(kit::text(
            "TP1 · No data",
            size::CALLOUT,
            REGULAR,
            theme::text_secondary(),
        ));
        return;
    };
    if plan.is_empty() {
        ui.label(kit::text(
            "TP1 · No target",
            size::CALLOUT,
            REGULAR,
            theme::text_secondary(),
        ));
    }
    for (i, target) in plan.iter().take(if compact { 1 } else { 3 }).enumerate() {
        let title = ["TP1", "TP2", "TP3"][i];
        let color = if i == 0 {
            kit::ORANGE
        } else {
            theme::text_secondary()
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(kit::text(
                format!("{title}   {}", target.label()),
                size::BODY,
                MEDIUM,
                color,
            ))
            .on_hover_text(&target.basis);
            if !compact {
                ui.label(kit::text(
                    &target.basis,
                    size::CALLOUT,
                    REGULAR,
                    theme::text_secondary(),
                ));
            }
        });
    }
}

fn zone_row(ui: &mut Ui, zone: &Zone, price: Option<f64>, format: PriceFormat) {
    let colour = match zone.side {
        Side::Long => kit::GREEN,
        Side::Short => kit::RED,
    };
    let range = format!("{}–{}", format.format(zone.low), format.format(zone.high));
    let distance = match price.map(|price| (zone.distance(price), price)) {
        Some((distance, price)) if zone.contains(price) && distance == 0.0 => {
            tr!("price inside").to_owned()
        }
        Some((distance, _)) if distance.is_finite() => {
            tr!(
                "{percent}% away",
                percent = format!("{:.2}", distance * 100.0)
            )
        }
        _ => String::new(),
    };
    let agreement = match zone.agreement {
        Some(Agreement::Same) => tr!("common zone").to_owned(),
        Some(Agreement::Overlap) => tr!("overlaps the other engine").to_owned(),
        None => String::new(),
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(kit::text(
            zone.side.label(),
            size::CALLOUT,
            SEMIBOLD,
            colour,
        ));
        ui.label(kit::text(
            zone.grade.as_deref().unwrap_or("–"),
            size::CALLOUT,
            MEDIUM,
            theme::text_primary(),
        ));
        ui.label(kit::text(
            range,
            size::CALLOUT,
            REGULAR,
            theme::text_primary(),
        ));
        for extra in [distance, agreement] {
            if !extra.is_empty() {
                ui.label(kit::text(
                    extra,
                    size::CALLOUT,
                    REGULAR,
                    theme::text_secondary(),
                ));
            }
        }
    });
}

/// The page as a tab of its own on the desktop.
pub struct OfficeTab {
    id: u64,
    view: OfficeView,
    host: Arc<Mutex<OfficeHost>>,
}

impl OfficeTab {
    pub fn new(id: u64, host: Arc<Mutex<OfficeHost>>) -> Self {
        Self {
            id,
            view: OfficeView::default(),
            host,
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn title(&self) -> &'static str {
        "Labor Office"
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        book: &WatchlistQuoteBook,
        coordinator: &WatchlistQuoteCoordinator,
    ) -> Vec<OfficeAction> {
        // Repaints as the dashboard ages, so the freshness line and the hiding of stale zones
        // move without input.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
        self.view.show(ui, &self.host, book, coordinator)
    }
}
