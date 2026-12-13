//! What the home page fetches beside the quote feed, each a blocking request for a worker thread
//! (`ui::home` starts them through `service::work_queue`): the lead index's day in five-minute
//! candles, the exchange rate's month of daily closes, the crypto market's totals and the US
//! Treasury yield curve.

use crate::model::home::{self, CryptoGlobal, YieldCurve};
use crate::service::net::http::{self, Retry};
use degenview_market_core::{InstrumentId, Kline, Timeframe};

/// CoinGecko's market-wide figures; free, no key.
const COINGECKO_GLOBAL: &str = "https://api.coingecko.com/api/v3/global";

/// Candles enough for one full session in five-minute bars, and a little of the day before so a
/// chart opened before the bell still shows a line.
const INTRADAY_CANDLES: u32 = 100;
/// A month of daily closes, for a sparkline.
const MONTH_CANDLES: u32 = 30;

/// The newest session of `instrument` in five-minute candles: only the last trading day's, so the
/// chart reads as today's line.
pub fn intraday(instrument: &InstrumentId) -> Result<Vec<Kline>, String> {
    let candles = crate::service::fetch_klines(
        instrument.source,
        &instrument.symbol,
        Timeframe::MINUTE_5,
        INTRADAY_CANDLES,
    )
    .map_err(|error| crate::service::provider_message::message(&error))?;
    Ok(last_session(candles))
}

/// The candles of the newest run that has no gap longer than four hours: one exchange session,
/// whatever the market's hours.
fn last_session(candles: Vec<Kline>) -> Vec<Kline> {
    const GAP_MS: i64 = 4 * 60 * 60 * 1000;
    let start = candles
        .windows(2)
        .rposition(|pair| pair[1].open_time - pair[0].open_time > GAP_MS)
        .map_or(0, |at| at + 1);
    candles[start..].to_vec()
}

/// A month of daily closes of `instrument`.
pub fn month(instrument: &InstrumentId) -> Result<Vec<f32>, String> {
    crate::service::glance_klines(
        instrument.source,
        &instrument.symbol,
        Timeframe::DAY_1,
        MONTH_CANDLES,
    )
    .map(|candles| candles.iter().map(|candle| candle.close as f32).collect())
    .map_err(|error| crate::service::provider_message::message(&error))
}

pub fn crypto_global() -> Result<CryptoGlobal, String> {
    let text = http::get_text(COINGECKO_GLOBAL, &[], Retry::Transient)
        .map_err(|error| error.to_string())?;
    home::parse_global(&text).ok_or_else(|| "CoinGecko answered without its totals".to_owned())
}

/// The Treasury's daily par yield curve for `year`'s file, newest day first.
fn treasury_url(year: i32) -> String {
    format!(
        "https://home.treasury.gov/resource-center/data-chart-center/interest-rates/daily-treasury-rates.csv/{year}/all?type=daily_treasury_yield_curve&field_tdr_date_value={year}&page&_format=csv"
    )
}

/// The newest US Treasury curve: this year's file, or last year's in the first days of January,
/// before this year has a day.
pub fn yield_curve(year: i32) -> Result<YieldCurve, String> {
    let mut last_error = String::new();
    for year in [year, year - 1] {
        match http::get_text(&treasury_url(year), &[], Retry::Transient) {
            Ok(text) => {
                if let Some(curve) = home::parse_yield_curve(&text) {
                    return Ok(curve);
                }
                last_error = format!("The Treasury had no curve for {year}");
            }
            Err(error) => last_error = error.to_string(),
        }
    }
    Err(last_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candle(minutes: i64) -> Kline {
        Kline {
            open_time: minutes * 60_000,
            close_time: minutes * 60_000 + 299_999,
            open: 1.0,
            high: 1.0,
            low: 1.0,
            close: 1.0,
            volume: 0.0,
        }
    }

    #[test]
    fn the_session_starts_after_the_last_overnight_gap() {
        // Yesterday's last two bars, the night, then today's three.
        let night = 18 * 60;
        let candles = vec![
            candle(0),
            candle(5),
            candle(5 + night),
            candle(10 + night),
            candle(15 + night),
        ];
        let session = last_session(candles);
        assert_eq!(session.len(), 3);
        assert_eq!(session[0].open_time, (5 + night) * 60_000);
        // A market with no gap keeps every bar.
        assert_eq!(last_session(vec![candle(0), candle(5)]).len(), 2);
        assert!(last_session(Vec::new()).is_empty());
    }
}
