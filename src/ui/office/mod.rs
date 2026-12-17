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
}

impl OfficeView {
    /// Draws the page in `ui`'s rectangle and returns what was clicked.
    pub fn show(&mut self, ui: &mut Ui, host: &Arc<Mutex<OfficeHost>>) -> Vec<OfficeAction> {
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
            let weather = if width < 340.0 {
                "기상대"
            } else {
                "현장기상대"
            };
            let etf = if width < 340.0 { "ETF" } else { "ETF 변환" };
            kit::segmented_filling(
                ui,
                id,
                &[
                    (Page::Gts, "GTS 존"),
                    (Page::Leaders, "주도주"),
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
                let width = (ui.available_width() - 2.0 * PADDING).max(240.0);
                ui.add_space(PADDING);
                ui.horizontal(|ui| {
                    ui.add_space(PADDING);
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
                        match self.page {
                        Page::Gts=>{
                        if let Some(snapshot) = &state.snapshot {
                            let current = snapshot.is_current(now);
                            ui.label(kit::text("일당은 첫 번째 TP 후보입니다. 종목을 누르면 선물 차트가 열립니다.",size::CALLOUT,REGULAR,theme::text_secondary()));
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
                            ui.label("종목을 누르면 선물 차트가 열립니다. 시세를 확인한 후 존이 표시됩니다.");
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
                            pilot::show(ui,screen,&mut actions);
                        }else if !startup_error{
                            #[cfg(windows)]
                            let message=if pc && bulletin.stocks_retry>now{format!("자료 확인 지연 · {} 재시도",kst(bulletin.stocks_retry))}
                            else if pc && !bulletin.progress.is_empty(){bulletin.progress.clone()}
                            else if pc {"미국 주도주 확인 중".to_owned()} else {"웹 주도주 자료 대기 중".to_owned()};
                            #[cfg(not(windows))]
                            let message="웹 주도주 자료 대기 중".to_owned();
                            ui.label(message);
                            ui.add_space(GAP);
                        }
                        }
                        Page::Weather=>{
                            if let Some(screen)=screen {
                                pilot::regime(ui,screen);
                            }else{ui.label("장세 해석에 필요한 최신 시장 자료를 기다리고 있습니다.");}
                            #[cfg(windows)]
                            if pc {pilot::weather(ui,&bulletin,now,startup_error);}
                        }
                        Page::Etf=>{
                        let quotes=screen.and_then(|s|s.etf.as_ref());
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
        ui.horizontal_wrapped(|ui| {
            // The office's own name, a proper noun in every language.
            ui.label(kit::text(
                "장씨인력사무소",
                size::TITLE2,
                SEMIBOLD,
                theme::text_primary(),
            ));
            ui.add_space(8.0);
            kit::open_button(
                ui,
                "현장기상대 열기",
                "https://zone-nexus-v2.1309pharm.workers.dev/?tab=weather",
            );
            if kit::push_button(ui, Some(Icon::Repeat), "새로고침", true).clicked() {
                lock(host).restart();
            }
            #[cfg(windows)]
            if feed::desktop::Monitor::available()
                && (self.form.is_some()
                    || state.snapshot.as_ref().is_some_and(|s| !s.local)
                    || matches!(state.status, Status::Failed(FetchError::Unauthorized)))
                && kit::push_button(ui, None, "PC 자동 계산", true).clicked()
            {
                lock(host).use_pc();
                self.form = None;
            }
            if kit::push_button(
                ui,
                Some(Icon::Key),
                if cfg!(windows) {
                    "웹 연결"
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
        let (colour, line) = freshness(state, now);
        ui.horizontal_wrapped(|ui| {
            let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, colour);
            ui.label(kit::text(
                line,
                size::CALLOUT,
                REGULAR,
                theme::text_secondary(),
            ));
        });
        ui.add_space(6.0);
        if self.page != Page::Gts {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let id = ui.scope_id().with("office-zones");
            kit::segmented(
                ui,
                id,
                &[
                    (List::Nearby, "요약"),
                    (List::Long, "롱 존"),
                    (List::Short, "숏 존"),
                    (List::All, "전체"),
                ],
                &mut self.list,
            );
            ui.add_space(8.0);
            ui.label("차트 표시");
            for engine in Engine::ALL {
                let mut shown = feed::shows(engine);
                let label = match engine {
                    Engine::V1 => "v1 존",
                    Engine::V2 => "v2 존",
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
            if cfg!(windows) {"운영 서버 연결 · PC 자동 계산에는 필요하지 않습니다"}else{tr!("Connect the Labor Office")},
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
        ui.horizontal(|ui| {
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
                "바이낸스 시세 확인 중 · BTC / ETH / QQQ / EWY".to_owned(),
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
            format!("PC 임시 모드 · {ready}/4 · {last}"),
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
            "바이낸스 시세 확인 중 · BTC / ETH / QQQ / EWY".to_owned()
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
                    if market_card(ui, market, current, list) {
                        actions.push(OfficeAction::Open(office::futures_instrument(
                            market.symbol,
                        )));
                    }
                });
            }
        });
        ui.add_space(GAP);
    }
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
            let price = market
                .price
                .map_or_else(|| "—".to_owned(), |x| format.format(x));
            ui.label(kit::text(
                price,
                size::TITLE2,
                MEDIUM,
                theme::text_primary(),
            ));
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
                "v1 · v2 중첩",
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
            for side in [Side::Long, Side::Short] {
                if let Some(z) = market
                    .zones()
                    .filter(|z| z.side == side)
                    .min_by(|a, b| a.distance(price).total_cmp(&b.distance(price)))
                {
                    ui.horizontal_wrapped(|ui| {
                        let (name, color) = if side == Side::Long {
                            ("지지", kit::GREEN)
                        } else {
                            ("저항", kit::RED)
                        };
                        ui.label(kit::text(
                            format!("{} {name}", z.engine.label()),
                            size::CALLOUT,
                            SEMIBOLD,
                            color,
                        ));
                        ui.label(kit::text(
                            format!("{} – {}", format.format(z.low), format.format(z.high)),
                            size::BODY,
                            MEDIUM,
                            theme::text_primary(),
                        ));
                        let dist = if z.contains(price) {
                            "존 안".to_owned()
                        } else {
                            format!("{:.2}%", z.distance(price) * 100.0)
                        };
                        ui.label(kit::text(
                            dist,
                            size::CALLOUT,
                            REGULAR,
                            theme::text_secondary(),
                        ));
                    });
                    pay_row(ui, z, true);
                    ui.add_space(6.0);
                }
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
            "거래소 시간 확인 지연 · 자동 재시도 중".to_owned()
        }
        Withheld::Unavailable(code) if code.contains("NETWORK") || code.contains("HTTP_") => {
            format!("시세 수신 실패 · {code}")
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
            "일당   ·   자료 없음",
            size::CALLOUT,
            REGULAR,
            theme::text_secondary(),
        ));
        return;
    };
    if plan.is_empty() {
        ui.label(kit::text(
            "일당   ·   후보 없음",
            size::CALLOUT,
            REGULAR,
            theme::text_secondary(),
        ));
    }
    for (i, target) in plan.iter().take(if compact { 1 } else { 3 }).enumerate() {
        let title = ["일당   TP1", "추가   TP2", "추가   TP3"][i];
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
        "장씨인력사무소"
    }

    pub fn ui(&mut self, ui: &mut Ui) -> Vec<OfficeAction> {
        // Repaints as the dashboard ages, so the freshness line and the hiding of stale zones
        // move without input.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
        self.view.show(ui, &self.host)
    }
}
