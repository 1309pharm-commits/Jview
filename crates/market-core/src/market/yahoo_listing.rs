//! Yahoo Finance listings outside the US, named by suffix: ETFs on supported central-European
//! exchanges, shares and ETFs on the Toronto exchanges (`.TO` the TSX, `.V` TSX Venture), and
//! shares and ETFs on the Korea Exchange (`.KS` KOSPI, `.KQ` KOSDAQ), which Yahoo publishes twenty
//! minutes late.
//!
//! Some indices of those markets and others are listed too, by Yahoo's symbol ([`INDICES`]): the
//! KOSPI and KOSDAQ on Seoul's hours, the Nikkei 225 on Tokyo's (09:00 to 15:30), the Shanghai
//! Composite on Shanghai's (09:30 to 15:00) and the FTSE 100 on London's (08:00 to 16:30). Their
//! lunch breaks and holidays are not modeled; they keep the weekday UTC grid.
//!
//! Korea keeps the weekday UTC grid too: its 09:00 open in Seoul is 00:00 UTC, so UTC-cut
//! intraday candles start where the exchange's do. It trades 09:00 to 15:30 Seoul time, which has
//! no summer time.
//!
//! The Toronto exchanges keep New York's hours on their own calendar (`Grid::Toronto`). The
//! European ones do not use the New York session: we normalize Yahoo's local-midnight daily stamps
//! to UTC dates and use a weekday UTC grid. All of these trade 09:00 to 17:30 in Central European
//! time ([`is_open`]), which says when a quote is current; intraday candles are still cut on UTC,
//! and their holidays are not modeled.

/// Where a supported listing outside the US trades.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    Europe,
    Canada,
    Korea,
    /// Tokyo: an index only.
    Japan,
    /// Shanghai: an index only.
    China,
    /// London: an index only.
    Britain,
}

/// A supported listing outside the US, read from its symbol.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Listing {
    pub region: Region,
    /// What its prices are in.
    pub currency: &'static str,
    /// The exchange as TradingView names it, where the app knows it.
    pub exchange: Option<&'static str>,
    /// An index of the market, not a share or fund on it.
    pub index: bool,
}

/// The indices of markets outside the US that Yahoo charts, by its symbol.
pub const INDICES: [(&str, Region, &str); 5] = [
    ("^KS11", Region::Korea, "KRW"),
    ("^KQ11", Region::Korea, "KRW"),
    ("^N225", Region::Japan, "JPY"),
    ("000001.SS", Region::China, "CNY"),
    ("^FTSE", Region::Britain, "GBP"),
];

/// The suffix Yahoo writes after a ticker of `exchange`, an exchange as TradingView names it.
pub fn suffix_of(exchange: &str) -> Option<&'static str> {
    [("TSX", "TO"), ("TSXV", "V")]
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(exchange.trim()))
        .map(|(_, suffix)| suffix)
}

/// The listing `symbol`'s suffix names; `None` for a US symbol, an unsupported suffix and no
/// ticker before the suffix.
pub fn find(symbol: &str) -> Option<Listing> {
    if let Some((_, region, currency)) = INDICES
        .iter()
        .find(|(listed, ..)| listed.eq_ignore_ascii_case(symbol.trim()))
    {
        return Some(Listing {
            region: *region,
            currency,
            exchange: None,
            index: true,
        });
    }
    let (ticker, suffix) = symbol.rsplit_once('.')?;
    if !is_ticker(ticker) {
        return None;
    }
    let europe = |currency| Listing {
        region: Region::Europe,
        currency,
        exchange: None,
        index: false,
    };
    // A Toronto listing is in Canadian dollars, except the US dollar units, `DLR-U.TO`.
    let canada = |exchange| Listing {
        region: Region::Canada,
        currency: if ticker.to_ascii_uppercase().ends_with("-U") {
            "USD"
        } else {
            "CAD"
        },
        exchange: Some(exchange),
        index: false,
    };
    Some(match suffix.to_ascii_uppercase().as_str() {
        "PA" | "DE" | "AS" | "MI" | "MC" | "BR" | "VI" => europe("EUR"),
        "SW" => europe("CHF"),
        "TO" => canada("TSX"),
        "V" => canada("TSXV"),
        "KS" | "KQ" => Listing {
            region: Region::Korea,
            currency: "KRW",
            exchange: Some("KRX"),
            index: false,
        },
        _ => return None,
    })
}

/// Whether `text` is shaped like a ticker of these exchanges: letters and digits (`3USL`), with a
/// hyphen before a class, unit or series (`AP-UN`, `ENB-PF-A`).
fn is_ticker(text: &str) -> bool {
    text.len() <= 20
        && text
            .split('-')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Quote currency for a supported listing outside the US.
pub fn currency(symbol: &str) -> Option<&'static str> {
    find(symbol).map(|listing| listing.currency)
}

/// Whether `symbol` is a supported European ETF listing.
pub fn is_european(symbol: &str) -> bool {
    find(symbol).is_some_and(|listing| listing.region == Region::Europe)
}

/// Whether `symbol` is a listing on the Korea Exchange.
pub fn is_korean(symbol: &str) -> bool {
    find(symbol).is_some_and(|listing| listing.region == Region::Korea)
}

/// The offset from UTC of the exchange a weekday-UTC listing trades on, at `t_ms`; `None` for one
/// on another grid.
fn local_offset_ms(symbol: &str, t_ms: i64) -> Option<i64> {
    match find(symbol)?.region {
        Region::Europe => Some(offset_ms(t_ms)),
        // London keeps the EU's summer-time dates, an hour behind Central European time.
        Region::Britain => Some(offset_ms(t_ms) - HOUR_MS),
        Region::Korea | Region::Japan => Some(KOREA_OFFSET_MS),
        Region::China => Some(CHINA_OFFSET_MS),
        Region::Canada => None,
    }
}

/// The UTC midnight of the local trading date to which a European or Korean listing's daily
/// candle belongs.
pub fn day_open_ms(symbol: &str, stamp_ms: i64) -> Option<i64> {
    let offset = local_offset_ms(symbol, stamp_ms)?;
    Some((stamp_ms + offset).div_euclid(DAY_MS) * DAY_MS)
}

/// Whether the exchange `symbol` is listed on trades at `t_ms`: a weekday from 09:00 to 17:30
/// Central European time (the continuous session of Paris, Amsterdam, Brussels, Frankfurt's Xetra,
/// Milan, Madrid, Vienna and Zurich). Holidays count as weekdays. `false` for a symbol that is not
/// a supported European listing.
pub fn is_open(symbol: &str, t_ms: i64) -> bool {
    let Some(offset) = local_offset_ms(symbol, t_ms) else {
        return false;
    };
    let Some(region) = find(symbol).map(|listing| listing.region) else {
        return false;
    };
    let half = HOUR_MS / 2;
    let hours = match region {
        Region::Europe => 9 * HOUR_MS..17 * HOUR_MS + half,
        Region::Korea | Region::Japan => 9 * HOUR_MS..15 * HOUR_MS + half,
        Region::China => 9 * HOUR_MS + half..15 * HOUR_MS,
        Region::Britain => 8 * HOUR_MS..16 * HOUR_MS + half,
        Region::Canada => return false,
    };
    let local = t_ms + offset;
    let into_day = local.rem_euclid(DAY_MS);
    crate::market::session::is_weekday(local.div_euclid(DAY_MS)) && hours.contains(&into_day)
}

/// Seoul's offset from UTC, and Tokyo's: nine hours, all year.
const KOREA_OFFSET_MS: i64 = 9 * HOUR_MS;
/// Shanghai's: eight hours, all year.
const CHINA_OFFSET_MS: i64 = 8 * HOUR_MS;

/// How late Yahoo publishes the Korea Exchange's prices.
pub const KOREA_DELAY_MINUTES: u64 = 20;

/// Central European time's offset from UTC at `t_ms`: one hour, two in summer time.
fn offset_ms(t_ms: i64) -> i64 {
    let (year, _, _) = crate::calendar::civil_from_days(t_ms.div_euclid(DAY_MS));
    let daylight = eu_dst_start_ms(year) <= t_ms && t_ms < eu_dst_end_ms(year);
    if daylight { 2 * HOUR_MS } else { HOUR_MS }
}

const DAY_MS: i64 = 86_400_000;
const HOUR_MS: i64 = 3_600_000;

fn eu_dst_start_ms(year: i64) -> i64 {
    last_sunday(year, 3) * DAY_MS + HOUR_MS
}

fn eu_dst_end_ms(year: i64) -> i64 {
    last_sunday(year, 10) * DAY_MS + HOUR_MS
}

fn last_sunday(year: i64, month: i64) -> i64 {
    let next_month = if month == 12 {
        crate::calendar::days_from_civil(year + 1, 1, 1)
    } else {
        crate::calendar::days_from_civil(year, month + 1, 1)
    };
    let last = next_month - 1;
    last - (last + 4).rem_euclid(7)
}

#[cfg(test)]
mod tests {
    use super::currency;

    const DAY_MS: i64 = 86_400_000;
    const HOUR_MS: i64 = 3_600_000;

    #[test]
    fn maps_yahoo_exchange_suffixes_to_quote_currencies() {
        for (symbol, expected) in [("DCAM.PA", "EUR"), ("VUSA.AS", "EUR"), ("SPY.SW", "CHF")] {
            assert_eq!(currency(symbol), Some(expected), "{symbol}");
        }
        assert_eq!(currency("SPY"), None);
        assert_eq!(currency("EWJ.T"), None);
    }

    #[test]
    fn the_indices_abroad_are_listed_on_their_markets_hours() {
        use super::{Region, find, is_open};
        let listing = find("^ks11").expect("kospi");
        assert_eq!(
            (listing.region, listing.currency, listing.index),
            (Region::Korea, "KRW", true)
        );
        assert_eq!(
            find("000001.SS").map(|listing| listing.region),
            Some(Region::China)
        );
        // Not a share of Shanghai's: only the index is listed.
        assert_eq!(find("600000.SS"), None);
        assert!(!find("005930.KS").expect("samsung").index);
        // Monday 2026-12-14, in UTC.
        let monday = 20_801 * DAY_MS;
        let at = |hours: f64| monday + (hours * HOUR_MS as f64) as i64;
        for (symbol, open, shut) in [
            // Seoul and Tokyo 09:00 to 15:30 are 00:00 to 06:30 UTC.
            ("^KS11", 0.0, 6.5),
            ("^N225", 0.0, 6.5),
            // Shanghai 09:30 to 15:00 are 01:30 to 07:00 UTC.
            ("000001.SS", 1.5, 7.0),
            // London in winter, 08:00 to 16:30, is UTC.
            ("^FTSE", 8.0, 16.5),
        ] {
            assert!(is_open(symbol, at(open)), "{symbol} opens");
            assert!(is_open(symbol, at(shut) - 1), "{symbol} trades");
            assert!(!is_open(symbol, at(shut)), "{symbol} shuts");
            assert!(!is_open(symbol, at(open) - 1), "{symbol} before");
        }
        // London's summer: 08:00 is 07:00 UTC (Monday 2026-06-15).
        let june = 20_619 * DAY_MS;
        assert!(is_open("^FTSE", june + 7 * HOUR_MS));
        assert!(!is_open("^FTSE", june + 7 * HOUR_MS - 1));
    }

    #[test]
    fn a_toronto_suffix_names_its_exchange_and_currency() {
        use super::{Region, find, is_european, suffix_of};
        for (symbol, exchange, currency) in [
            ("RY.TO", "TSX", "CAD"),
            ("ry.to", "TSX", "CAD"),
            ("AP-UN.TO", "TSX", "CAD"),
            ("DEF.V", "TSXV", "CAD"),
            ("DLR-U.TO", "TSX", "USD"),
        ] {
            let listing = find(symbol).expect(symbol);
            assert_eq!(listing.region, Region::Canada, "{symbol}");
            assert_eq!(listing.exchange, Some(exchange), "{symbol}");
            assert_eq!(listing.currency, currency, "{symbol}");
            assert!(!is_european(symbol));
        }
        assert_eq!(suffix_of("tsx"), Some("TO"));
        assert_eq!(suffix_of("TSXV"), Some("V"));
        assert_eq!(suffix_of("NYSE"), None);
    }

    #[test]
    fn a_suffix_without_a_ticker_names_no_listing() {
        use super::find;
        for symbol in ["3USL.MI", "ENB-PF-A.TO"] {
            assert!(find(symbol).is_some(), "{symbol}");
        }
        for symbol in [".TO", "-.TO", "RY-.TO", "A B.TO", "RY.TO.TO", "TO"] {
            assert_eq!(find(symbol), None, "{symbol}");
        }
    }

    #[test]
    fn a_daily_stamp_around_the_clock_changes_keeps_its_trading_date() {
        let day = crate::calendar::days_from_civil;
        // Monday 30 March 2026, the day after summer time began: local midnight is 22:00 UTC the
        // evening before, and the exchange's open 07:00 UTC.
        for stamp in [
            day(2026, 3, 30) * DAY_MS - 2 * HOUR_MS,
            day(2026, 3, 30) * DAY_MS + 7 * HOUR_MS,
        ] {
            assert_eq!(
                super::day_open_ms("DCAM.PA", stamp),
                Some(day(2026, 3, 30) * DAY_MS)
            );
        }
        // Friday 23 October, still summer time, and Monday 26 October, the day after it ended.
        assert_eq!(
            super::day_open_ms("DCAM.PA", day(2026, 10, 23) * DAY_MS - 2 * HOUR_MS),
            Some(day(2026, 10, 23) * DAY_MS)
        );
        assert_eq!(
            super::day_open_ms("DCAM.PA", day(2026, 10, 26) * DAY_MS - HOUR_MS),
            Some(day(2026, 10, 26) * DAY_MS)
        );
    }

    #[test]
    fn the_exchanges_trade_from_nine_to_half_past_five_central_european_time() {
        let day = crate::calendar::days_from_civil;
        let at =
            |date: i64, hour: i64, minute: i64| date * DAY_MS + hour * HOUR_MS + minute * 60_000;
        // Wednesday 2 December 2026, winter time: 09:00 local is 08:00 UTC.
        let winter = day(2026, 12, 2);
        assert!(!super::is_open("DCAM.PA", at(winter, 7, 59)));
        assert!(super::is_open("DCAM.PA", at(winter, 8, 0)));
        assert!(super::is_open("DCAM.PA", at(winter, 16, 29)));
        assert!(!super::is_open("DCAM.PA", at(winter, 16, 30)));
        // Wednesday 1 July 2026, summer time: 09:00 local is 07:00 UTC.
        let summer = day(2026, 7, 1);
        assert!(!super::is_open("DCAM.PA", at(summer, 6, 59)));
        assert!(super::is_open("DCAM.PA", at(summer, 7, 0)));
        assert!(!super::is_open("DCAM.PA", at(summer, 15, 30)));
        // Not at the weekend, and not for a symbol that is no European listing.
        assert!(!super::is_open("DCAM.PA", at(day(2026, 12, 5), 12, 0)));
        assert!(!super::is_open("AAPL", at(winter, 12, 0)));
    }

    #[test]
    fn maps_a_daily_stamp_to_the_central_european_trading_date_across_dst() {
        let day = crate::calendar::days_from_civil;
        assert_eq!(
            super::day_open_ms("DCAM.PA", day(2026, 1, 5) * DAY_MS - HOUR_MS),
            Some(day(2026, 1, 5) * DAY_MS)
        );
        assert_eq!(
            super::day_open_ms("DCAM.PA", day(2026, 7, 6) * DAY_MS - 2 * HOUR_MS),
            Some(day(2026, 7, 6) * DAY_MS)
        );
    }

    #[test]
    fn a_korean_suffix_names_the_exchange_its_hours_and_its_trading_date() {
        use super::{Region, find, is_open};
        for symbol in ["005930.KS", "035720.KQ", "069500.ks"] {
            let listing = find(symbol).expect(symbol);
            assert_eq!(listing.region, Region::Korea, "{symbol}");
            assert_eq!(listing.currency, "KRW");
            assert_eq!(listing.exchange, Some("KRX"));
        }
        let day = crate::calendar::days_from_civil;
        // Friday 11 December 2026: 09:00 Seoul is 00:00 UTC, 15:30 Seoul is 06:30 UTC.
        let friday = day(2026, 12, 11) * DAY_MS;
        assert!(is_open("005930.KS", friday));
        assert!(is_open("005930.KS", friday + 6 * HOUR_MS + 29 * 60_000));
        assert!(!is_open("005930.KS", friday + 6 * HOUR_MS + HOUR_MS / 2));
        assert!(!is_open("005930.KS", friday - 60_000));
        // Saturday morning in Seoul.
        assert!(!is_open("005930.KS", friday + DAY_MS + HOUR_MS));
        // Yahoo stamps a day at local midnight, 15:00 UTC the evening before.
        assert_eq!(
            super::day_open_ms("005930.KS", friday - 9 * HOUR_MS),
            Some(friday)
        );
    }
}
