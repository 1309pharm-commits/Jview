//! The home page's markets and the figures it reads from outside the quote feed: what each card
//! lists, and the parsing of CoinGecko's market-wide crypto figures and the US Treasury's daily
//! yield curve. Nothing here fetches or draws (`service::home`, `ui::home`).

use crate::i18n::tr;
use degenview_market_core::{DataSource, InstrumentId};
use serde_json::Value;

/// One market a home card lists: what it is called and the short code beside the name.
#[derive(Clone, Debug, PartialEq)]
pub struct HomeMarket {
    pub instrument: InstrumentId,
    pub name: &'static str,
    pub code: &'static str,
}

fn yahoo(symbol: &str, name: &'static str, code: &'static str) -> HomeMarket {
    HomeMarket {
        instrument: InstrumentId::new(DataSource::Yahoo, symbol),
        name,
        code,
    }
}

/// The index the big chart follows: the Korean market's composite.
pub fn lead_index() -> HomeMarket {
    yahoo("^KS11", tr!("KOSPI Composite"), "KOSPI")
}

/// The major indices card, Korea first, then the US, Asia and Europe.
pub fn indices() -> Vec<HomeMarket> {
    vec![
        yahoo("^KQ11", "KOSDAQ", "KOSDAQ"),
        yahoo("^GSPC", "S&P 500", "SPX"),
        yahoo("^NDX", "Nasdaq 100", "NDX"),
        yahoo("^N225", "Nikkei 225", "NI225"),
        yahoo("000001.SS", tr!("SSE Composite"), "000001"),
        yahoo("^FTSE", "FTSE 100", "UKX"),
    ]
}

/// The dollar against the won, the card's headline.
pub fn won() -> HomeMarket {
    yahoo("USDKRW=X", tr!("USD to KRW"), "USDKRW")
}

/// Commodities under the exchange rate.
pub fn commodities() -> Vec<HomeMarket> {
    vec![
        yahoo("CL=F", tr!("Crude oil"), "CL1!"),
        yahoo("NG=F", tr!("Natural gas"), "NG1!"),
        yahoo("GC=F", tr!("Gold"), "GC1!"),
        yahoo("HG=F", tr!("Copper"), "HG1!"),
    ]
}

/// The coins under the crypto market's totals.
pub fn coins() -> Vec<HomeMarket> {
    vec![
        HomeMarket {
            instrument: InstrumentId::new(DataSource::Binance, "BTCUSDT"),
            name: tr!("Bitcoin"),
            code: "BTCUSDT",
        },
        HomeMarket {
            instrument: InstrumentId::new(DataSource::Binance, "ETHUSDT"),
            name: tr!("Ethereum"),
            code: "ETHUSDT",
        },
    ]
}

/// Every market the page asks the quote feed for.
pub fn quoted() -> Vec<InstrumentId> {
    std::iter::once(lead_index())
        .chain(indices())
        .chain(std::iter::once(won()))
        .chain(commodities())
        .chain(coins())
        .map(|market| market.instrument)
        .collect()
}

/// The crypto market as a whole, from CoinGecko's `/global`.
#[derive(Clone, Debug, PartialEq)]
pub struct CryptoGlobal {
    /// Every coin's market value, in US dollars.
    pub total_usd: f64,
    /// Its change over the last day, in percent.
    pub change_24h: Option<f64>,
    /// Bitcoin's and Ether's shares of it, in percent.
    pub bitcoin: f64,
    pub ether: f64,
}

impl CryptoGlobal {
    /// Everything that is neither bitcoin nor ether, in percent.
    pub fn others(&self) -> f64 {
        (100.0 - self.bitcoin - self.ether).max(0.0)
    }
}

/// CoinGecko's `/api/v3/global` answer read; `None` when it lacks the total or the shares.
pub fn parse_global(text: &str) -> Option<CryptoGlobal> {
    let root: Value = serde_json::from_str(text).ok()?;
    let data = root.get("data")?;
    let share = |coin: &str| data.get("market_cap_percentage")?.get(coin)?.as_f64();
    Some(CryptoGlobal {
        total_usd: data.get("total_market_cap")?.get("usd")?.as_f64()?,
        change_24h: data
            .get("market_cap_change_percentage_24h_usd")
            .and_then(Value::as_f64),
        bitcoin: share("btc")?,
        ether: share("eth").unwrap_or(0.0),
    })
}

/// One maturity on the yield curve.
#[derive(Clone, Debug, PartialEq)]
pub struct YieldPoint {
    /// As the chart labels it: "1M", "10Y".
    pub label: String,
    /// The maturity in years, which places the point along the chart.
    pub years: f32,
    /// The yield, in percent.
    pub percent: f64,
}

/// The day's curve, with the date the Treasury gives it (as it writes it: "12/11/2026").
#[derive(Clone, Debug, PartialEq)]
pub struct YieldCurve {
    pub date: String,
    pub points: Vec<YieldPoint>,
}

/// A column of the Treasury's file as a maturity: "1 Mo" is a month, "1.5 Month" six weeks,
/// "10 Yr" ten years.
fn maturity(header: &str) -> Option<(String, f32)> {
    let header = header.trim().trim_matches('"');
    let (number, unit) = header.split_once(' ')?;
    let count: f32 = number.parse().ok()?;
    if unit.starts_with("Mo") {
        let label = if count.fract() == 0.0 {
            format!("{}M", count as u32)
        } else {
            format!("{count}M")
        };
        Some((label, count / 12.0))
    } else if unit.starts_with("Yr") {
        Some((format!("{}Y", count as u32), count))
    } else {
        None
    }
}

/// The newest day of the Treasury's daily par yield curve file (newest row first), its maturities
/// in order; a maturity with no figure that day is left out. `None` when the file has no day.
pub fn parse_yield_curve(csv: &str) -> Option<YieldCurve> {
    let mut lines = csv.lines().filter(|line| !line.trim().is_empty());
    let header: Vec<&str> = lines.next()?.split(',').collect();
    let row: Vec<&str> = lines.next()?.split(',').collect();
    let date = row.first()?.trim().trim_matches('"').to_owned();
    let points: Vec<YieldPoint> = header
        .iter()
        .zip(&row)
        .skip(1)
        .filter_map(|(name, value)| {
            let (label, years) = maturity(name)?;
            let percent: f64 = value.trim().trim_matches('"').parse().ok()?;
            Some(YieldPoint {
                label,
                years,
                percent,
            })
        })
        .collect();
    (!points.is_empty()).then_some(YieldCurve { date, points })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_global_figures_read_coingeckos_answer() {
        let text = r#"{"data":{"total_market_cap":{"usd":1.72e12,"btc":3.6e7},
            "market_cap_percentage":{"btc":55.9,"eth":10.49,"usdt":5.1},
            "market_cap_change_percentage_24h_usd":-1.25}}"#;
        let global = parse_global(text).unwrap();
        assert_eq!(global.total_usd, 1.72e12);
        assert_eq!(global.change_24h, Some(-1.25));
        assert_eq!((global.bitcoin, global.ether), (55.9, 10.49));
        assert!((global.others() - 33.61).abs() < 1e-9);
        assert_eq!(parse_global(r#"{"data":{}}"#), None);
        assert_eq!(parse_global("not json"), None);
    }

    #[test]
    fn the_curve_is_the_newest_day_in_maturity_order() {
        let csv = "Date,\"1 Mo\",\"1.5 Month\",\"2 Mo\",\"3 Mo\",\"1 Yr\",\"10 Yr\",\"30 Yr\"\n\
                   12/11/2026,4.29,4.32,,4.37,4.69,4.88,5.26\n\
                   12/10/2026,4.29,4.32,4.38,4.36,4.70,4.93,5.30\n";
        let curve = parse_yield_curve(csv).unwrap();
        assert_eq!(curve.date, "12/11/2026");
        let labels: Vec<&str> = curve.points.iter().map(|p| p.label.as_str()).collect();
        // The empty 2-month figure is left out.
        assert_eq!(labels, ["1M", "1.5M", "3M", "1Y", "10Y", "30Y"]);
        assert_eq!(curve.points[4].percent, 4.88);
        assert!((curve.points[0].years - 1.0 / 12.0).abs() < 1e-6);
        assert_eq!(parse_yield_curve("Date,\"1 Mo\"\n"), None);
    }

    #[test]
    fn every_listed_market_is_quoted_once() {
        let quoted = quoted();
        let mut keys: Vec<String> = quoted.iter().map(InstrumentId::key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), quoted.len());
        assert_eq!(quoted[0], lead_index().instrument);
    }
}
