//! The Jangssi Labor Office's zones, read from its dashboard (`/api/dashboard`): for each of its
//! four futures (BTC, ETH, QQQ and EWY on Binance USD-M), the price and the LONG and SHORT zones
//! its two GTS engines found. The server computes every zone; this only reads them, checks that
//! each one is about the futures contract a chart shows, and says how far the price is from it.
//!
//! Nothing here fetches or draws (`service::office`, `ui::office`, the chart card's zone layer).

mod desk;
pub use desk::ZoneNote;
pub mod etf;
mod pay;
pub mod pilot;
pub use pay::Target;
#[cfg(test)]
mod tests;

use degenview_market_core::exchange::Market;
use degenview_market_core::market::grammar::perpetual::join_market;
use degenview_market_core::{DataSource, InstrumentId};
use serde_json::Value;

/// How long a dashboard stays current after the office built it: the server's own limit
/// (`STALE_AFTER_MS` of its Worker), past which it stops showing zones.
pub const STALE_AFTER_MS: i64 = 90_000;
/// How often the office rebuilds its dashboard, and how often it is asked for.
pub const REFRESH_MS: i64 = 30_000;
/// How far ahead of this device's clock a dashboard may say it was built: the two clocks' drift,
/// as the Worker allows a token's times (60 s). Further ahead is a wrong clock or a wrong answer,
/// and its zones are not shown.
pub const MAX_CLOCK_AHEAD_MS: i64 = 60_000;
/// The most zones of one side an engine shows; more is an answer the office never gives.
const MAX_ZONES_PER_SIDE: usize = 3;

/// The office's markets, in the order it lists them.
pub const SYMBOLS: [&str; 4] = ["BTC", "ETH", "QQQ", "EWY"];

/// The futures contract the office trades for `symbol` (`BTC` → `BTCUSDT`).
pub fn contract(symbol: &str) -> String {
    format!("{symbol}USDT")
}

/// Binance's kind of perpetual for `symbol`'s contract: the crypto pairs are plain perpetuals,
/// the two ETFs' are TradFi perpetuals on the listed share.
pub fn contract_type(symbol: &str) -> &'static str {
    if is_limited(symbol) {
        "TRADIFI_PERPETUAL"
    } else {
        "PERPETUAL"
    }
}

/// Whether the office's v2 GTS engine reads `symbol`'s perpetual only in its LIMITED mode: QQQ
/// and EWY's contracts are young, and outside that mode the engine reads the US-listed ETF.
pub fn is_limited(symbol: &str) -> bool {
    matches!(symbol, "QQQ" | "EWY")
}

/// The chart of `symbol`'s futures: Binance's USD-M perpetual, never the spot pair or an ETF.
pub fn futures_instrument(symbol: &str) -> InstrumentId {
    InstrumentId::new(
        DataSource::Binance,
        join_market(&contract(symbol), Market::Perpetual),
    )
}

/// The office symbol a chart's market is the futures of, if any. Only the exact perpetual
/// (`BTCUSDT.P` on Binance) qualifies: the spot pair `BTCUSDT`, another venue's contract or the
/// US-listed ETF are other markets, and a zone found on one is not drawn on another.
pub fn symbol_for_chart(source: DataSource, chart_symbol: &str) -> Option<&'static str> {
    if source != DataSource::Binance {
        return None;
    }
    SYMBOLS
        .into_iter()
        .find(|symbol| chart_symbol.eq_ignore_ascii_case(&futures_instrument(symbol).symbol))
}

/// Which of the office's two GTS engines found a zone.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Engine {
    V1,
    V2,
}

impl Engine {
    pub const ALL: [Self; 2] = [Self::V1, Self::V2];

    pub fn label(self) -> &'static str {
        match self {
            Self::V1 => "v1",
            Self::V2 => "v2",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    Long,
    Short,
}

impl Side {
    pub fn label(self) -> &'static str {
        match self {
            Self::Long => "LONG",
            Self::Short => "SHORT",
        }
    }
}

/// How a zone stands against a zone of the other engine on the same side, as the office judges
/// it (`relations`, intersection over union): nearly the same place, or partly overlapping.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Agreement {
    Overlap,
    Same,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub id: String,
    pub engine: Engine,
    pub side: Side,
    pub low: f64,
    pub high: f64,
    /// The office's grade (`A`, `B`, `C`), when it gives one.
    pub grade: Option<String>,
    /// When the structure the zone stands on was confirmed, in Unix milliseconds: the zone is
    /// drawn from there on.
    pub confirmed_at: Option<i64>,
    /// The strongest agreement with a zone of the other engine.
    pub agreement: Option<Agreement>,
    /// Missing pay record and a confirmed empty plan are different.
    pub pay: Option<Vec<Target>>,
}

impl Zone {
    /// How far `price` is from the zone, as a share of the price: zero inside it, positive
    /// outside whichever side it lies.
    pub fn distance(&self, price: f64) -> f64 {
        if !(price.is_finite() && price > 0.0) {
            return f64::NAN;
        }
        if price < self.low {
            (self.low - price) / price
        } else if price > self.high {
            (price - self.high) / price
        } else {
            0.0
        }
    }

    pub fn contains(&self, price: f64) -> bool {
        price >= self.low && price <= self.high
    }
}

/// Why an engine's zones for a market are not shown.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Withheld {
    /// The office has not answered for it yet.
    Waiting,
    /// The engine reported an error or stale input (the office's code).
    Unavailable(String),
    /// The engine judged another product: the US-listed ETF, or a contract that is not this
    /// market's perpetual. Its zones are not about the futures chart.
    OtherProduct(String),
    /// The answer did not have the shape the office's contract promises.
    Malformed,
}

/// One engine's answer for one market.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineZones {
    Ready(Vec<Zone>),
    Withheld(Withheld),
}

impl EngineZones {
    pub fn zones(&self) -> &[Zone] {
        match self {
            Self::Ready(zones) => zones,
            Self::Withheld(_) => &[],
        }
    }

    pub fn count(&self, side: Side) -> usize {
        self.zones().iter().filter(|zone| zone.side == side).count()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OfficeMarket {
    pub symbol: &'static str,
    /// The futures contract's last price, as the office read it.
    pub price: Option<f64>,
    /// When that price traded, Unix milliseconds.
    pub price_at: Option<i64>,
    pub notes: Vec<ZoneNote>,
    pub v1: EngineZones,
    pub v2: EngineZones,
}

impl OfficeMarket {
    pub fn engine(&self, engine: Engine) -> &EngineZones {
        match engine {
            Engine::V1 => &self.v1,
            Engine::V2 => &self.v2,
        }
    }

    /// Every zone shown, both engines.
    pub fn zones(&self) -> impl Iterator<Item = &Zone> {
        self.v1.zones().iter().chain(self.v2.zones())
    }

    /// Whether a zone of one engine lies on a zone of the other.
    pub fn has_overlap(&self) -> bool {
        self.zones().any(|zone| zone.agreement.is_some())
    }
}

/// What the server said of the PC that uploads the dashboard.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Upload {
    /// The body is the PC's own upload.
    Current,
    /// The PC's uploads stopped: the server sends a placeholder without zones.
    Stale,
    /// Nothing was ever uploaded.
    Missing,
}

/// One dashboard, read.
#[derive(Clone, Debug, PartialEq)]
pub struct OfficeSnapshot {
    /// When the office built it, Unix milliseconds.
    pub built_at: i64,
    pub upload: Upload,
    pub markets: Vec<OfficeMarket>,
    pub screen: Option<pilot::Screen>,
    pub local: bool,
}

impl OfficeSnapshot {
    pub fn market(&self, symbol: &str) -> Option<&OfficeMarket> {
        self.markets.iter().find(|market| market.symbol == symbol)
    }

    /// How old it is at `now`, in milliseconds.
    pub fn age_ms(&self, now: i64) -> i64 {
        now - self.built_at
    }

    /// Whether its zones may still be shown at `now`: the upload is current and the office built
    /// it within the server's limit. Past that, the zones describe a market that has moved on; a
    /// build time further ahead than [`MAX_CLOCK_AHEAD_MS`] is not believed either.
    pub fn is_current(&self, now: i64) -> bool {
        let age = self.age_ms(now);
        self.upload == Upload::Current && (-MAX_CLOCK_AHEAD_MS..=STALE_AFTER_MS).contains(&age)
    }
}

/// Why a body is not a dashboard.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ParseError {
    #[error("not JSON")]
    NotJson,
    #[error("not the office's dashboard")]
    NotDashboard,
}

/// Reads `/api/dashboard`'s body.
pub fn parse(body: &str) -> Result<OfficeSnapshot, ParseError> {
    let root: Value = serde_json::from_str(body).map_err(|_| ParseError::NotJson)?;
    if root.get("schema").and_then(Value::as_i64) != Some(1)
        || root.get("mode").and_then(Value::as_str) != Some("LIVE_V2_READ_ONLY")
    {
        return Err(ParseError::NotDashboard);
    }
    let built_at = root
        .get("builtAt")
        .and_then(Value::as_str)
        .and_then(iso_ms)
        .ok_or(ParseError::NotDashboard)?;
    let upload = match root.pointer("/upload/state").and_then(Value::as_str) {
        None | Some("FRESH") => Upload::Current,
        Some("MISSING") => Upload::Missing,
        Some(_) => Upload::Stale,
    };
    // The server builds its placeholder on each request: the office's own build is the last one
    // it uploaded, which is what "last built" means to a reader.
    let built_at = match upload {
        Upload::Stale => root
            .pointer("/upload/lastBuiltAt")
            .and_then(Value::as_str)
            .and_then(iso_ms)
            .unwrap_or(built_at),
        Upload::Current | Upload::Missing => built_at,
    };
    let screen = pilot::Screen::dashboard(&root, built_at);
    let markets = SYMBOLS
        .into_iter()
        .map(|symbol| {
            let mut market = read_market(&root, symbol);
            if upload == Upload::Current && root["localReplay"] != true {
                market.notes = desk::read(&root, &market, built_at, screen.as_ref());
            }
            market
        })
        .collect();
    Ok(OfficeSnapshot {
        built_at,
        upload,
        markets,
        screen,
        local: false,
    })
}

fn read_market(root: &Value, symbol: &'static str) -> OfficeMarket {
    let v2_entry = root
        .get("entries")
        .and_then(Value::as_array)
        .and_then(|entries| gts_entry(entries, symbol));
    let v1_entry = root
        .pointer("/office/v1/entries")
        .and_then(Value::as_array)
        .and_then(|entries| gts_entry(entries, symbol));
    let mut v2 = v2_zones(v2_entry, symbol);
    let mut v1 = v1_zones(v1_entry, symbol);
    mark_agreements(root, symbol, &mut v1, &mut v2);
    pay::attach(root, symbol, &mut v1);
    pay::attach(root, symbol, &mut v2);
    // The price is the futures contract's: the v2 entry's quote when its zones are the
    // contract's, else the v1 engine's (always the contract), never an ETF's close.
    let (price, price_at) = match (&v2, v2_entry) {
        (EngineZones::Ready(_), Some(entry)) => (
            entry.pointer("/quote/price").and_then(Value::as_f64),
            entry.pointer("/quote/sourceAt").and_then(Value::as_i64),
        ),
        _ => match (&v1, v1_entry) {
            (EngineZones::Ready(_), Some(entry)) => (
                entry.pointer("/result/price").and_then(Value::as_f64),
                entry
                    .get("inputsAsOf")
                    .and_then(Value::as_str)
                    .and_then(iso_ms),
            ),
            _ => (None, None),
        },
    };
    OfficeMarket {
        notes: Vec::new(),
        symbol,
        price: price.filter(|price| price.is_finite() && *price > 0.0),
        price_at,
        v1,
        v2,
    }
}

fn gts_entry<'a>(entries: &'a [Value], symbol: &str) -> Option<&'a Value> {
    entries.iter().find(|entry| {
        entry.get("symbol").and_then(Value::as_str) == Some(symbol)
            && entry.get("strategy").and_then(Value::as_str) == Some("GTS")
    })
}

/// The engine's own status, before its zones are read.
fn entry_status(entry: Option<&Value>) -> Result<&Value, Withheld> {
    let entry = entry.ok_or(Withheld::Waiting)?;
    match entry.get("status").and_then(Value::as_str) {
        Some("available") => {}
        Some("loading") | None => return Err(Withheld::Waiting),
        Some(_) => {
            let code = entry
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("UNAVAILABLE");
            return Err(Withheld::Unavailable(code.to_owned()));
        }
    }
    entry
        .get("result")
        .filter(|result| result.is_object())
        .ok_or(Withheld::Malformed)
}

/// The v2 engine (`entries`): its result names the contract it read. BTC and ETH are read on
/// their plain perpetuals; QQQ and EWY only count when the office ran them LIMITED on the TradFi
/// perpetual, which the entry (`gtsMode`), the result (`mode`) and the contract's own type
/// (`marketData.contractType`) all say. Outside LIMITED the office reads the US-listed ETF, whose
/// zones are not the futures chart's. A field the office always writes that is missing or of an
/// unknown value is a malformed answer; a known value for another product is another product.
fn v2_zones(entry: Option<&Value>, symbol: &str) -> EngineZones {
    let result = match entry_status(entry) {
        Ok(result) => result,
        Err(withheld) => return EngineZones::Withheld(withheld),
    };
    match v2_product(entry, result, symbol) {
        Ok(()) => read_sides(result.get("zones"), Engine::V2),
        Err(withheld) => EngineZones::Withheld(withheld),
    }
}

fn v2_product(entry: Option<&Value>, result: &Value, symbol: &str) -> Result<(), Withheld> {
    let (Some(source), Some(contract_symbol)) = (text(result, "/source"), text(result, "/symbol"))
    else {
        return Err(Withheld::Malformed);
    };
    let other = || Withheld::OtherProduct(format!("{source} {contract_symbol}"));
    if source != "BINANCE_FUTURES" || contract_symbol != contract(symbol) {
        return Err(other());
    }
    let result_limited = match text(result, "/mode") {
        Some("gts-limited") => true,
        Some("gts") => false,
        _ => return Err(Withheld::Malformed),
    };
    let entry_limited = match entry.and_then(|entry| entry.get("gtsMode")) {
        None => false,
        Some(mode) if mode.as_str() == Some("LIMITED") => true,
        Some(_) => return Err(Withheld::Malformed),
    };
    if result_limited != entry_limited {
        return Err(Withheld::Malformed);
    }
    if result_limited != is_limited(symbol) {
        return Err(other());
    }
    match (text(result, "/marketData/contractType"), result_limited) {
        // A plain perpetual's snapshot carries no contract data; LIMITED's always does.
        (None, false) => Ok(()),
        (None, true) => Err(Withheld::Malformed),
        (Some(kind), _) if kind == contract_type(symbol) => Ok(()),
        (Some(_), _) => Err(other()),
    }
}

/// The text at `pointer` in `value`, if there is text there.
fn text<'v>(value: &'v Value, pointer: &str) -> Option<&'v str> {
    value.pointer(pointer).and_then(Value::as_str)
}

/// The v1 engine (`office.v1.entries`): its product names the venue, the contract and its kind,
/// each of which must be `symbol`'s perpetual. A product without them is a malformed answer.
fn v1_zones(entry: Option<&Value>, symbol: &str) -> EngineZones {
    let result = match entry_status(entry) {
        Ok(result) => result,
        Err(withheld) => return EngineZones::Withheld(withheld),
    };
    let field = |name: &str| {
        entry
            .and_then(|entry| entry.pointer(&format!("/product/{name}")))
            .and_then(Value::as_str)
    };
    let (Some(venue), Some(contract_symbol), Some(currency), Some(kind)) = (
        field("venue"),
        field("symbol"),
        field("currency"),
        field("contractType"),
    ) else {
        return EngineZones::Withheld(Withheld::Malformed);
    };
    if venue != "BINANCE_USDM"
        || contract_symbol != contract(symbol)
        || currency != "USDT"
        || kind != contract_type(symbol)
    {
        return EngineZones::Withheld(Withheld::OtherProduct(format!(
            "{venue} {contract_symbol} {kind}"
        )));
    }
    read_sides(result.get("zones"), Engine::V1)
}

fn read_sides(zones: Option<&Value>, engine: Engine) -> EngineZones {
    let mut out = Vec::new();
    for (key, side) in [("long", Side::Long), ("short", Side::Short)] {
        let Some(list) = zones
            .and_then(|zones| zones.get(key))
            .and_then(Value::as_array)
        else {
            return EngineZones::Withheld(Withheld::Malformed);
        };
        if list.len() > MAX_ZONES_PER_SIDE {
            return EngineZones::Withheld(Withheld::Malformed);
        }
        for zone in list {
            match read_zone(zone, engine, side) {
                Some(zone) => out.push(zone),
                None => return EngineZones::Withheld(Withheld::Malformed),
            }
        }
    }
    EngineZones::Ready(out)
}

fn read_zone(zone: &Value, engine: Engine, side: Side) -> Option<Zone> {
    let bounds = zone.get("z")?.as_array()?;
    let (low, high) = match bounds.as_slice() {
        [low, high] => (low.as_f64()?, high.as_f64()?),
        _ => return None,
    };
    if !(low.is_finite() && high.is_finite() && low > 0.0 && low < high) {
        return None;
    }
    let id = zone.get("id")?.as_str()?.to_owned();
    // v2 dates the structure in milliseconds; v1 writes the instant as text.
    let confirmed_at = zone
        .pointer("/structure/confirmedAt")
        .and_then(Value::as_i64)
        .or_else(|| {
            zone.get("confirmedAt")
                .and_then(Value::as_str)
                .and_then(iso_ms)
        });
    let grade = zone
        .get("grade")
        .and_then(Value::as_str)
        .filter(|grade| !grade.is_empty())
        .map(str::to_owned);
    Some(Zone {
        id,
        engine,
        side,
        low,
        high,
        grade,
        confirmed_at,
        agreement: None,
        pay: None,
    })
}

/// Marks the zones the office found on the same place in both engines. Only a comparison the
/// office made on the same product counts (`basis`); a `NOT_COMPARED` market has none.
fn mark_agreements(root: &Value, symbol: &str, v1: &mut EngineZones, v2: &mut EngineZones) {
    let Some(relation) = root.pointer(&format!("/office/relations/{symbol}")) else {
        return;
    };
    let basis = relation.get("basis").and_then(Value::as_str).unwrap_or("");
    if !basis.starts_with("SAME_PRODUCT") {
        return;
    }
    let (EngineZones::Ready(v1), EngineZones::Ready(v2)) = (v1, v2) else {
        return;
    };
    let pairs = relation
        .get("pairs")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for pair in pairs {
        let text = |name: &str| pair.get(name).and_then(Value::as_str).unwrap_or("");
        // The zones shown, not the extra candidates either engine keeps aside.
        if text("v1List") != "SHOWN" || text("v2List") != "ACTIVE" {
            continue;
        }
        let agreement = match text("cls") {
            "SAME" => Agreement::Same,
            "OVERLAP" => Agreement::Overlap,
            _ => continue,
        };
        for (zones, id) in [(&mut *v1, text("v1Id")), (&mut *v2, text("v2Id"))] {
            if let Some(zone) = zones.iter_mut().find(|zone| zone.id == id) {
                zone.agreement = zone.agreement.max(Some(agreement));
            }
        }
    }
}

/// An RFC 3339 instant (`2026-11-06T04:46:15.728Z`) in Unix milliseconds.
fn iso_ms(text: &str) -> Option<i64> {
    text.parse::<jiff::Timestamp>()
        .ok()
        .map(|instant| instant.as_millisecond())
}

/// What a chart draws of the office's zones.
#[derive(Debug, PartialEq)]
pub enum ChartLayer<'a> {
    /// The chart is not one of the office's futures, or nothing is shown.
    Nothing,
    /// The chart is in a replay: the office's zones are the ones it sees now, which a replayed
    /// past never had.
    HiddenInReplay,
    Zones(Vec<&'a Zone>),
}

/// The zones a chart of `chart_symbol` on `source` draws from `snapshot`. `replaying` says the
/// chart is in a replay; `shows` says which engines the person has switched on.
pub fn chart_layer<'a>(
    snapshot: &'a OfficeSnapshot,
    source: DataSource,
    chart_symbol: &str,
    replaying: bool,
    shows: impl Fn(Engine) -> bool,
) -> ChartLayer<'a> {
    let Some(market) =
        symbol_for_chart(source, chart_symbol).and_then(|symbol| snapshot.market(symbol))
    else {
        return ChartLayer::Nothing;
    };
    // A dashboard is live: it has no zones of the past, so none of a replay's bars may show one,
    // whatever the replay has reached.
    if replaying {
        return ChartLayer::HiddenInReplay;
    }
    let zones: Vec<&Zone> = market.zones().filter(|zone| shows(zone.engine)).collect();
    if zones.is_empty() {
        ChartLayer::Nothing
    } else {
        ChartLayer::Zones(zones)
    }
}
