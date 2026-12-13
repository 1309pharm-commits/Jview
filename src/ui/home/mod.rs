//! The home page, a market summary in cards as TradingView's front page has one: the KOSPI's day
//! on a large chart, the major indices, the crypto market's size and bitcoin's share of it, the
//! dollar against the won with commodities under it, and the US Treasury yield curve. A row's
//! click opens its market on a chart. Wide windows lay the cards out in two rows; a phone stacks
//! them in one column.
//!
//! Quotes come from the shared quote feed (the app asks for [`home::quoted`]); the rest is fetched
//! here through `service::work_queue`, each on its own schedule (`Feed`).

use crate::i18n::tr;
use crate::model::PriceFormat;
use crate::model::home::{self, CryptoGlobal, HomeMarket, YieldCurve};
use crate::model::watchlist::quote::WatchlistQuote;
use crate::model::watchlist::quote::{self as quote_text, Direction, compact_number};
use crate::service::home as fetch;
use crate::service::watchlist_quotes::{WatchlistQuoteBook, WatchlistQuoteCoordinator};
use crate::service::work_queue::{self, Pending};
use crate::ui::kit::{self, REGULAR, SEMIBOLD, size, sparkline};
use crate::ui::theme;
use degenview_market_core::{InstrumentId, Kline};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use std::time::{Duration, Instant};

/// What the person asked of the page.
#[derive(Clone, Debug, PartialEq)]
pub enum HomeAction {
    /// Show this market on a chart.
    Open(InstrumentId),
}

/// Wider than this, the cards stand two rows deep; narrower, one column.
const WIDE: f32 = 900.0;
const GAP: f32 = 16.0;
const PADDING: f32 = 16.0;
const ROW_HEIGHT: f32 = 48.0;
const LEAD_HEIGHT: f32 = 420.0;
const LEAD_CHART_HEIGHT: f32 = 300.0;
const LOWER_HEIGHT: f32 = 420.0;
/// Width the price axis of the large chart keeps at its right.
const AXIS_WIDTH: f32 = 64.0;

/// A figure fetched on a schedule: the last good answer stays shown while a newer one is fetched,
/// and through a failure.
struct Feed<T> {
    value: Option<T>,
    error: Option<String>,
    job: Option<Pending<Result<T, String>>>,
    fetched_at: Option<Instant>,
    every: Duration,
}

impl<T: Send + 'static> Feed<T> {
    fn new(every: Duration) -> Self {
        Self {
            value: None,
            error: None,
            job: None,
            fetched_at: None,
            every,
        }
    }

    /// Takes a finished answer, and starts `fetch` when the last one is old enough. A failure
    /// tries again sooner, after a minute.
    fn tick(
        &mut self,
        ctx: &egui::Context,
        fetch: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) {
        if let Some(job) = &mut self.job
            && let Some(answer) = job.poll_or(|| Err(tr!("The request stopped").to_owned()))
        {
            self.job = None;
            match answer {
                Ok(value) => {
                    self.value = Some(value);
                    self.error = None;
                    self.fetched_at = Some(Instant::now());
                }
                Err(error) => {
                    self.error = Some(error);
                    // Retry in a minute rather than after the full interval.
                    self.fetched_at = Some(
                        Instant::now()
                            .checked_sub(self.every.saturating_sub(Duration::from_secs(60)))
                            .unwrap_or_else(Instant::now),
                    );
                }
            }
        }
        let due = self.fetched_at.is_none_or(|at| at.elapsed() >= self.every);
        if self.job.is_none() && due {
            self.job = Some(work_queue::start(Some(ctx.into()), fetch));
        }
        if let Some(at) = self.fetched_at {
            ctx.request_repaint_after(self.every.saturating_sub(at.elapsed()));
        }
    }
}

/// The page's state: what it fetched and when.
pub struct HomeView {
    lead: Feed<Vec<Kline>>,
    won_month: Feed<Vec<f32>>,
    crypto: Feed<CryptoGlobal>,
    curve: Feed<YieldCurve>,
}

impl Default for HomeView {
    fn default() -> Self {
        Self {
            lead: Feed::new(Duration::from_secs(60)),
            won_month: Feed::new(Duration::from_secs(30 * 60)),
            crypto: Feed::new(Duration::from_secs(5 * 60)),
            curve: Feed::new(Duration::from_secs(6 * 60 * 60)),
        }
    }
}

impl HomeView {
    /// Draws the page in `ui`'s rectangle and returns what was clicked.
    pub fn show(&mut self, ui: &mut Ui, quotes: &WatchlistQuoteBook) -> Vec<HomeAction> {
        self.tick(ui.ctx());
        let mut actions = Vec::new();
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, theme::background());
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width();
                let inner = (width - 2.0 * GAP).max(240.0);
                ui.add_space(GAP);
                ui.horizontal(|ui| {
                    ui.add_space(GAP);
                    ui.vertical(|ui| {
                        ui.set_width(inner);
                        ui.label(kit::text(
                            tr!("Market summary"),
                            size::TITLE2 + 5.0,
                            SEMIBOLD,
                            theme::text_primary(),
                        ));
                        ui.add_space(12.0);
                        if inner >= WIDE {
                            self.wide(ui, inner, quotes, &mut actions);
                        } else {
                            self.narrow(ui, inner, quotes, &mut actions);
                        }
                        ui.add_space(GAP);
                    });
                });
            });
        actions
    }

    fn tick(&mut self, ctx: &egui::Context) {
        let lead = home::lead_index().instrument;
        self.lead.tick(ctx, move || fetch::intraday(&lead));
        let won = home::won().instrument;
        self.won_month.tick(ctx, move || fetch::month(&won));
        self.crypto.tick(ctx, fetch::crypto_global);
        let year = current_year();
        self.curve.tick(ctx, move || fetch::yield_curve(year));
    }

    fn wide(
        &self,
        ui: &mut Ui,
        width: f32,
        quotes: &WatchlistQuoteBook,
        actions: &mut Vec<HomeAction>,
    ) {
        let side = (width * 0.32).clamp(300.0, 420.0);
        let lead = width - side - GAP;
        let third = (width - 2.0 * GAP) / 3.0;
        let top = ui.cursor().min;
        self.lead_card(ui, card_rect(top, lead, LEAD_HEIGHT), quotes, actions);
        indices_card(
            ui,
            card_rect(pos2(top.x + lead + GAP, top.y), side, LEAD_HEIGHT),
            quotes,
            actions,
        );
        let below = top.y + LEAD_HEIGHT + GAP;
        self.crypto_card(
            ui,
            card_rect(pos2(top.x, below), third, LOWER_HEIGHT),
            quotes,
            actions,
        );
        self.won_card(
            ui,
            card_rect(pos2(top.x + third + GAP, below), third, LOWER_HEIGHT),
            quotes,
            actions,
        );
        self.curve_card(
            ui,
            card_rect(
                pos2(top.x + 2.0 * (third + GAP), below),
                third,
                LOWER_HEIGHT,
            ),
        );
        ui.allocate_space(vec2(width, LEAD_HEIGHT + GAP + LOWER_HEIGHT));
    }

    fn narrow(
        &self,
        ui: &mut Ui,
        width: f32,
        quotes: &WatchlistQuoteBook,
        actions: &mut Vec<HomeAction>,
    ) {
        let mut y = ui.cursor().min.y;
        let x = ui.cursor().min.x;
        let lead_height = LEAD_HEIGHT - 60.0;
        self.lead_card(
            ui,
            card_rect(pos2(x, y), width, lead_height),
            quotes,
            actions,
        );
        y += lead_height + GAP;
        let indices_height = card_height(home::indices().len());
        indices_card(
            ui,
            card_rect(pos2(x, y), width, indices_height),
            quotes,
            actions,
        );
        y += indices_height + GAP;
        self.crypto_card(
            ui,
            card_rect(pos2(x, y), width, LOWER_HEIGHT),
            quotes,
            actions,
        );
        y += LOWER_HEIGHT + GAP;
        self.won_card(
            ui,
            card_rect(pos2(x, y), width, LOWER_HEIGHT),
            quotes,
            actions,
        );
        y += LOWER_HEIGHT + GAP;
        let curve_height = 300.0;
        self.curve_card(ui, card_rect(pos2(x, y), width, curve_height));
        y += curve_height;
        let top = ui.cursor().min.y;
        ui.allocate_space(vec2(width, y - top));
    }

    /// The KOSPI: its level and move, and today's line in five-minute steps.
    fn lead_card(
        &self,
        ui: &mut Ui,
        rect: Rect,
        quotes: &WatchlistQuoteBook,
        actions: &mut Vec<HomeAction>,
    ) {
        let market = home::lead_index();
        let quote = quotes.get(&market.instrument);
        let inner = paint_card(ui, rect);
        let header = Rect::from_min_size(inner.min, vec2(inner.width(), 64.0));
        let response = ui.interact(header, egui::Id::unique("home-lead"), Sense::click());
        if response.clicked() {
            actions.push(open(&market));
        }
        let painter = ui.painter_at(rect);
        let name_end = paint_name(&painter, ui, header.min, &market, size::TITLE2);
        let _ = name_end;
        let figures_y = header.min.y + 30.0;
        let last = quote_text::last_text(
            quote.as_ref(),
            Some(market.instrument.source),
            PriceFormat::AUTO,
        );
        let last_galley =
            painter.layout_no_wrap(last, FontId::proportional(26.0), theme::text_primary());
        let last_width = last_galley.size().x;
        painter.galley(
            pos2(header.min.x, figures_y),
            last_galley,
            theme::text_primary(),
        );
        painter.text(
            pos2(header.min.x + last_width + 10.0, figures_y + 16.0),
            Align2::LEFT_CENTER,
            quote_text::percent_text(quote.as_ref(), Some(market.instrument.source)),
            FontId::proportional(size::BODY + 2.0),
            direction_color(quote_text::direction(quote.as_ref())),
        );
        let chart = Rect::from_min_max(
            pos2(inner.min.x, header.max.y + 8.0),
            pos2(
                inner.max.x,
                (header.max.y + 8.0 + LEAD_CHART_HEIGHT).min(inner.max.y),
            ),
        );
        match &self.lead.value {
            Some(candles) if candles.len() >= 2 => paint_day(ui, chart, candles, quote.as_ref()),
            _ => paint_waiting(ui, chart, self.lead.error.as_deref()),
        }
    }

    /// The crypto market's size, bitcoin's and ether's shares of it, and the two coins.
    fn crypto_card(
        &self,
        ui: &mut Ui,
        rect: Rect,
        quotes: &WatchlistQuoteBook,
        actions: &mut Vec<HomeAction>,
    ) {
        let inner = paint_card(ui, rect);
        let painter = ui.painter_at(rect);
        card_title(&painter, inner.min, tr!("Crypto market cap"), "TOTAL");
        let mut y = inner.min.y + 30.0;
        match &self.crypto.value {
            Some(global) => {
                painter.text(
                    pos2(inner.min.x, y),
                    Align2::LEFT_TOP,
                    format!("{} USD", compact_number(global.total_usd)),
                    FontId::proportional(22.0),
                    theme::text_primary(),
                );
                if let Some(change) = global.change_24h {
                    painter.text(
                        pos2(inner.min.x, y + 30.0),
                        Align2::LEFT_TOP,
                        format!("{change:+.2}%"),
                        FontId::proportional(size::BODY),
                        signed_color(change),
                    );
                }
                y += 64.0;
                painter.text(
                    pos2(inner.min.x, y),
                    Align2::LEFT_TOP,
                    tr!("Bitcoin dominance"),
                    FontId::proportional(size::BODY),
                    theme::text_primary(),
                );
                y += 22.0;
                let shares = [
                    (tr!("Bitcoin"), global.bitcoin, BITCOIN),
                    (tr!("Ethereum"), global.ether, ETHER),
                    (tr!("Others"), global.others(), theme::text_secondary()),
                ];
                let column = inner.width() / 3.0;
                for (index, (name, share, color)) in shares.iter().enumerate() {
                    let x = inner.min.x + index as f32 * column;
                    painter.circle_filled(pos2(x + 4.0, y + 7.0), 3.5, *color);
                    painter.text(
                        pos2(x + 12.0, y),
                        Align2::LEFT_TOP,
                        *name,
                        FontId::proportional(size::CALLOUT),
                        theme::text_secondary(),
                    );
                    painter.text(
                        pos2(x, y + 18.0),
                        Align2::LEFT_TOP,
                        format!("{share:.2}%"),
                        FontId::proportional(size::BODY),
                        theme::text_primary(),
                    );
                }
                y += 44.0;
                let bar = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), 8.0));
                let mut x = bar.min.x;
                for (_, share, color) in shares {
                    let width = bar.width() * (share / 100.0) as f32;
                    let segment =
                        Rect::from_min_size(pos2(x, bar.min.y), vec2(width, bar.height()));
                    painter.rect_filled(segment.shrink2(vec2(1.0, 0.0)), 2.0, color);
                    x += width;
                }
                y += 24.0;
            }
            None => {
                let waiting = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), 120.0));
                paint_waiting(ui, waiting, self.crypto.error.as_deref());
                y += 130.0;
            }
        }
        for market in home::coins() {
            let row = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), ROW_HEIGHT));
            if market_row(ui, row, &market, quotes).clicked() {
                actions.push(open(&market));
            }
            y += ROW_HEIGHT;
        }
    }

    /// The dollar against the won over a month, and the commodities.
    fn won_card(
        &self,
        ui: &mut Ui,
        rect: Rect,
        quotes: &WatchlistQuoteBook,
        actions: &mut Vec<HomeAction>,
    ) {
        let market = home::won();
        let quote = quotes.get(&market.instrument);
        let inner = paint_card(ui, rect);
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), 150.0));
        if ui
            .interact(head, egui::Id::unique("home-won"), Sense::click())
            .clicked()
        {
            actions.push(open(&market));
        }
        let painter = ui.painter_at(rect);
        card_title(&painter, inner.min, market.name, market.code);
        let y = inner.min.y + 30.0;
        painter.text(
            pos2(inner.min.x, y),
            Align2::LEFT_TOP,
            quote_text::last_text(
                quote.as_ref(),
                Some(market.instrument.source),
                PriceFormat::AUTO,
            ),
            FontId::proportional(20.0),
            theme::text_primary(),
        );
        painter.text(
            pos2(inner.min.x, y + 26.0),
            Align2::LEFT_TOP,
            quote_text::percent_text(quote.as_ref(), Some(market.instrument.source)),
            FontId::proportional(size::BODY),
            direction_color(quote_text::direction(quote.as_ref())),
        );
        let spark = Rect::from_min_max(pos2(inner.min.x, y + 50.0), pos2(inner.max.x, head.max.y));
        if let Some(closes) = &self.won_month.value {
            let color = if sparkline::rising(closes) {
                theme::UP
            } else {
                theme::DOWN
            };
            sparkline::paint_area(&painter, spark, closes, color);
        }
        let mut row_y = head.max.y + 8.0;
        for market in home::commodities() {
            let row =
                Rect::from_min_size(pos2(inner.min.x, row_y), vec2(inner.width(), ROW_HEIGHT));
            if market_row(ui, row, &market, quotes).clicked() {
                actions.push(open(&market));
            }
            row_y += ROW_HEIGHT;
        }
    }

    /// The US Treasury curve, from a month to thirty years.
    fn curve_card(&self, ui: &mut Ui, rect: Rect) {
        let inner = paint_card(ui, rect);
        let painter = ui.painter_at(rect);
        card_title(&painter, inner.min, tr!("US yield curve"), "UST");
        let plot = Rect::from_min_max(
            pos2(inner.min.x + 36.0, inner.min.y + 40.0),
            pos2(inner.max.x - 8.0, inner.max.y - 40.0),
        );
        let Some(curve) = &self.curve.value else {
            paint_waiting(ui, plot, self.curve.error.as_deref());
            return;
        };
        paint_curve(&painter, plot, curve);
        painter.text(
            pos2(inner.min.x, inner.max.y),
            Align2::LEFT_BOTTOM,
            tr!("U.S. Treasury, {date}", date = curve.date.as_str()),
            FontId::proportional(size::CAPTION),
            theme::text_secondary(),
        );
    }
}

/// The quote-demand owner for the home page's markets: clear of the tab strip (`1 << 60`), the
/// financials (`1 << 59`), the portfolio cards, the alert sheet and the alert runtime.
const HOME_QUOTE_OWNER: u64 = 1 << 58;

/// The home page as a tab: the page and the quote feed it reads.
pub struct HomeTab {
    id: u64,
    view: HomeView,
    quotes: WatchlistQuoteBook,
    coordinator: WatchlistQuoteCoordinator,
}

impl HomeTab {
    pub fn new(
        id: u64,
        quotes: WatchlistQuoteBook,
        coordinator: WatchlistQuoteCoordinator,
    ) -> Self {
        Self {
            id,
            view: HomeView::default(),
            quotes,
            coordinator,
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn title(&self) -> &'static str {
        tr!("Home")
    }

    /// Draws the page, keeping its markets' quotes coming while it shows.
    pub fn ui(&mut self, ui: &mut Ui) -> Vec<HomeAction> {
        self.coordinator
            .set_sidebar_demand(HOME_QUOTE_OWNER, home::quoted(), true);
        self.view.show(ui, &self.quotes)
    }
}

impl Drop for HomeTab {
    fn drop(&mut self) {
        self.coordinator.release(HOME_QUOTE_OWNER);
    }
}

/// Bitcoin's and ether's colours in the dominance bar: data, not decoration.
const BITCOIN: Color32 = kit::ORANGE;
const ETHER: Color32 = Color32::from_rgb(132, 117, 222);

fn current_year() -> i32 {
    let now = jiff::Timestamp::now().as_millisecond();
    local_time(now).map_or(2026, |time| i32::from(time.year()))
}

fn card_height(rows: usize) -> f32 {
    2.0 * PADDING + 34.0 + rows as f32 * ROW_HEIGHT
}

fn card_rect(min: Pos2, width: f32, height: f32) -> Rect {
    Rect::from_min_size(min, vec2(width, height))
}

/// A card's flat surface and hairline; returns the room inside its padding.
fn paint_card(ui: &Ui, rect: Rect) -> Rect {
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(10), theme::surface());
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, theme::separator()),
        StrokeKind::Inside,
    );
    rect.shrink(PADDING)
}

fn card_title(painter: &egui::Painter, at: Pos2, title: &str, code: &str) {
    let galley = painter.layout_no_wrap(
        title.to_owned(),
        FontId::proportional(size::BODY + 2.0),
        theme::text_primary(),
    );
    let width = galley.size().x;
    painter.galley(at, galley, theme::text_primary());
    paint_code(painter, pos2(at.x + width + 8.0, at.y + 1.0), code);
}

/// The short code in a faint capsule, as TradingView marks a symbol.
fn paint_code(painter: &egui::Painter, at: Pos2, code: &str) -> f32 {
    let galley = painter.layout_no_wrap(
        code.to_owned(),
        FontId::proportional(size::CAPTION),
        theme::text_secondary(),
    );
    let capsule = Rect::from_min_size(at, galley.size() + vec2(10.0, 4.0));
    painter.rect_filled(capsule, CornerRadius::same(4), theme::surface_selected());
    painter.galley(at + vec2(5.0, 2.0), galley, theme::text_secondary());
    capsule.width()
}

/// A market's name with its code beside it; returns where the code ends.
fn paint_name(painter: &egui::Painter, _ui: &Ui, at: Pos2, market: &HomeMarket, size: f32) -> f32 {
    let galley = painter.layout_no_wrap(
        market.name.to_owned(),
        FontId::proportional(size),
        theme::text_primary(),
    );
    let width = galley.size().x;
    painter.galley(at, galley, theme::text_primary());
    let code = paint_code(painter, pos2(at.x + width + 8.0, at.y + 2.0), market.code);
    at.x + width + 8.0 + code
}

fn open(market: &HomeMarket) -> HomeAction {
    HomeAction::Open(market.instrument.clone())
}

fn direction_color(direction: Direction) -> Color32 {
    match direction {
        Direction::Up => theme::UP,
        Direction::Down => theme::DOWN,
        Direction::Flat => theme::text_secondary(),
    }
}

fn signed_color(value: f64) -> Color32 {
    if value > 0.0 {
        theme::UP
    } else if value < 0.0 {
        theme::DOWN
    } else {
        theme::text_secondary()
    }
}

fn indices_card(
    ui: &mut Ui,
    rect: Rect,
    quotes: &WatchlistQuoteBook,
    actions: &mut Vec<HomeAction>,
) {
    let inner = paint_card(ui, rect);
    let painter = ui.painter_at(rect);
    painter.text(
        inner.min,
        Align2::LEFT_TOP,
        tr!("Major indices"),
        FontId::proportional(size::BODY + 2.0),
        theme::text_primary(),
    );
    let mut y = inner.min.y + 34.0;
    for market in home::indices() {
        let row = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), ROW_HEIGHT));
        if row.max.y > inner.max.y + 1.0 {
            break;
        }
        if market_row(ui, row, &market, quotes).clicked() {
            actions.push(open(&market));
        }
        y += ROW_HEIGHT;
    }
}

/// One market as a list row: name and code on the left, price and move on the right.
fn market_row(
    ui: &mut Ui,
    row: Rect,
    market: &HomeMarket,
    quotes: &WatchlistQuoteBook,
) -> egui::Response {
    let response = ui
        .interact(
            row,
            egui::Id::unique(("home-row", market.instrument.key())),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter_at(row);
    if response.hovered() {
        painter.rect_filled(row.expand2(vec2(6.0, 0.0)), 6.0, theme::surface_selected());
    }
    let quote = quotes.get(&market.instrument);
    let source = Some(market.instrument.source);
    let middle = row.center().y;
    let name_width = (row.width() * 0.55).max(80.0);
    let name = kit::galley(
        ui,
        market.name,
        size::BODY,
        REGULAR,
        theme::text_primary(),
        name_width,
    );
    painter.galley(pos2(row.min.x, middle - 16.0), name, theme::text_primary());
    paint_code(&painter, pos2(row.min.x, middle + 3.0), market.code);
    painter.text(
        pos2(row.max.x, middle - 8.0),
        Align2::RIGHT_CENTER,
        quote_text::last_text(quote.as_ref(), source, PriceFormat::AUTO),
        FontId::proportional(size::BODY),
        theme::text_primary(),
    );
    painter.text(
        pos2(row.max.x, middle + 10.0),
        Align2::RIGHT_CENTER,
        quote_text::percent_text(quote.as_ref(), source),
        FontId::proportional(size::CALLOUT),
        direction_color(quote_text::direction(quote.as_ref())),
    );
    painter.hline(
        row.x_range(),
        row.max.y - 0.5,
        Stroke::new(1.0, theme::separator()),
    );
    response
}

/// What a card shows while its figures load, or why they did not.
fn paint_waiting(ui: &Ui, rect: Rect, error: Option<&str>) {
    let text = match error {
        Some(error) => tr!("Couldn’t load: {error}", error = error),
        None => tr!("Loading…").to_owned(),
    };
    ui.painter_at(rect).text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(size::CALLOUT),
        theme::text_secondary(),
    );
}

/// The day as an area under its close, coloured by the day's move, with the price axis at the
/// right and the hours under it.
fn paint_day(ui: &Ui, rect: Rect, candles: &[Kline], quote: Option<&WatchlistQuote>) {
    let painter = ui.painter_at(rect);
    let plot = Rect::from_min_max(rect.min, pos2(rect.max.x - AXIS_WIDTH, rect.max.y - 20.0));
    let closes: Vec<f32> = candles.iter().map(|candle| candle.close as f32).collect();
    let low = closes.iter().copied().fold(f32::INFINITY, f32::min);
    let high = closes.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let color = match quote_text::direction(quote) {
        Direction::Up => theme::UP,
        Direction::Down => theme::DOWN,
        Direction::Flat if closes.last() >= closes.first() => theme::UP,
        Direction::Flat => theme::DOWN,
    };
    sparkline::paint_area(&painter, plot, &closes, color);
    // Four prices up the axis, from the day's low to its high.
    for step in 0..4 {
        let fraction = step as f32 / 3.0;
        let price = low + (high - low) * fraction;
        let y = plot.max.y - plot.height() * fraction;
        painter.text(
            pos2(rect.max.x, y),
            Align2::RIGHT_CENTER,
            PriceFormat::AUTO.format(f64::from(price)),
            FontId::proportional(size::CAPTION),
            theme::text_secondary(),
        );
    }
    // The hours along the bottom, on the hour.
    let first = candles[0].open_time;
    let last = candles[candles.len() - 1].open_time;
    let span = (last - first).max(1) as f32;
    let mut hour = (first / 3_600_000 + 1) * 3_600_000;
    while hour <= last {
        let x = plot.min.x + plot.width() * ((hour - first) as f32 / span);
        painter.text(
            pos2(x, rect.max.y),
            Align2::CENTER_BOTTOM,
            hour_label(hour),
            FontId::proportional(size::CAPTION),
            theme::text_secondary(),
        );
        hour += 3_600_000;
    }
}

fn hour_label(ms: i64) -> String {
    local_time(ms)
        .map(|time| format!("{:02}:{:02}", time.hour(), time.minute()))
        .unwrap_or_default()
}

/// `ms` on this computer's clock.
fn local_time(ms: i64) -> Option<jiff::civil::DateTime> {
    let offset = crate::service::system::timezone::local_utc_offset_secs(ms);
    let offset = jiff::tz::Offset::from_seconds(i32::try_from(offset).ok()?).ok()?;
    let at = jiff::Timestamp::from_millisecond(ms).ok()?;
    Some(offset.to_datetime(at))
}

/// The curve as dots joined by a line, each maturity placed by the square root of its years so
/// the short end does not crowd into the left edge; a few maturities labelled under it.
fn paint_curve(painter: &egui::Painter, plot: Rect, curve: &YieldCurve) {
    let low = curve
        .points
        .iter()
        .map(|point| point.percent)
        .fold(f64::INFINITY, f64::min);
    let high = curve
        .points
        .iter()
        .map(|point| point.percent)
        .fold(f64::NEG_INFINITY, f64::max);
    let pad = ((high - low) * 0.15).max(0.05);
    let (low, high) = (low - pad, high + pad);
    let longest = curve
        .points
        .iter()
        .map(|point| point.years.sqrt())
        .fold(0.0_f32, f32::max)
        .max(f32::EPSILON);
    let place = |years: f32, percent: f64| {
        pos2(
            plot.min.x + plot.width() * (years.sqrt() / longest),
            plot.max.y - plot.height() * ((percent - low) / (high - low)) as f32,
        )
    };
    let color = theme::text_primary();
    for step in 0..3 {
        let percent = low + (high - low) * f64::from(step) / 2.0;
        let y = place(0.0, percent).y;
        painter.hline(plot.x_range(), y, Stroke::new(1.0, theme::separator()));
        painter.text(
            pos2(plot.min.x - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{percent:.2}%"),
            FontId::proportional(size::CAPTION),
            theme::text_secondary(),
        );
    }
    let points: Vec<Pos2> = curve
        .points
        .iter()
        .map(|point| place(point.years, point.percent))
        .collect();
    painter.add(Shape::line(points.clone(), Stroke::new(1.5, color)));
    for (point, at) in curve.points.iter().zip(&points) {
        painter.circle_filled(*at, 2.5, color);
        if matches!(
            point.label.as_str(),
            "1M" | "6M" | "2Y" | "5Y" | "10Y" | "30Y"
        ) {
            painter.text(
                pos2(at.x, plot.max.y + 6.0),
                Align2::CENTER_TOP,
                &point.label,
                FontId::proportional(size::CAPTION),
                theme::text_secondary(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page draws at a phone's width and a desktop's without panicking, before anything has
    /// loaded.
    #[test]
    fn the_page_draws_narrow_and_wide_before_anything_loads() {
        for width in [380.0, 1400.0] {
            let ctx = egui::Context::default();
            let mut view = HomeView::default();
            let book = WatchlistQuoteBook::default();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 900.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let _ = view.show(ui, &book);
            });
            output.textures_delta.clear();
        }
    }
}
