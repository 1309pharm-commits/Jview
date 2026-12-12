//! Hidden candle feeds for script alerts on timeframes no open chart shows.
//!
//! A script alert made for several timeframes is one alert per timeframe: the chart's runs on the
//! chart, and each other one on a feed kept here, a chart workspace that no tab shows, loading and
//! streaming that market's candles at that timeframe as any chart does. One feed serves every alert
//! on its market and timeframe; a feed no active alert needs any more is dropped. They run while the
//! app is open, like the charts.

use crate::host::pine::subscription::ChartFeed;
use crate::model::alert::pine::{
    ChartKey, FEEDS_WORKSPACE, PineAlertState, PineAlertSubscription, feed_chart_id,
};
use crate::model::chart::session_choice;
use crate::store::SharedStore;
use crate::ui::alert::script_sheet::ScriptAlertRequest;
use crate::workspace::ChartWorkspace;
use degenview_market_core::{DataSource, Timeframe};
use std::collections::HashMap;

/// The market and timeframe a hidden feed serves: an alert's `symbol_key` and `timeframe`.
type FeedKey = (String, String);

#[derive(Default)]
pub(super) struct AlertFeeds {
    feeds: HashMap<FeedKey, ChartWorkspace>,
}

/// What a feed for `symbol_key` needs to open its chart: the source and the market's symbol.
fn market_of(symbol_key: &str) -> Option<(DataSource, String)> {
    let (plain, _session) = session_choice::split(symbol_key);
    let (slug, symbol) = plain.split_once(':')?;
    Some((DataSource::from_watchlist_slug(slug)?, symbol.to_owned()))
}

/// Whether a feed can be kept for `symbol_key` on `timeframe`: a market the app can open and a
/// timeframe of candles.
fn can_feed(symbol_key: &str, timeframe: &str) -> bool {
    market_of(symbol_key).is_some() && Timeframe::parse(timeframe).is_ok()
}

/// The subscriptions a filled-in Create Script Alert sheet makes, one per market and timeframe,
/// each with an id from `new_id`.
///
/// Each runs on a hidden feed of its own, with the script and inputs the chart had when it was
/// made, as TradingView keeps a copy of them: the alert goes on whatever the chart shows later, or
/// with the chart closed. Several make one group, under the first one's id. A chart of bars built
/// from price moves cannot be fed that way, so there the chart's timeframe runs on the chart and
/// the others on feeds, as before.
pub(super) fn new_subscriptions(
    request: ScriptAlertRequest,
    mut new_id: impl FnMut() -> u64,
    now_ms: i64,
) -> Vec<PineAlertSubscription> {
    let ScriptAlertRequest {
        on,
        instance_id,
        script_id,
        script_name,
        source,
        inputs,
        symbol_key,
        timeframe,
        note,
        webhook_endpoint_ids,
        choices,
    } = request;
    let mut timeframes = vec![timeframe.clone()];
    for other in &choices.timeframes {
        if !timeframes.contains(other) {
            timeframes.push(other.clone());
        }
    }
    let mut symbols = vec![symbol_key.clone()];
    for other in &choices.symbols {
        if !symbols.contains(other) {
            symbols.push(other.clone());
        }
    }
    let feeds = !choices.price_based && can_feed(&symbol_key, &timeframe);
    let chart = PineAlertSubscription {
        id: new_id(),
        workspace_id: Some(on.workspace_id),
        chart_id: on.chart_id,
        instance_id: Some(instance_id),
        script_id,
        script_name,
        source_hash: crate::store::scripts::hash_source(&source),
        source,
        inputs,
        symbol_key,
        timeframe,
        note,
        state: PineAlertState::Active,
        created_at_ms: now_ms,
        webhook_endpoint_ids,
        frequency: choices.frequency,
        muted_calls: choices.muted_calls,
        group: None,
    };
    // The chart's market first, each market's timeframes the chart's first.
    let pairs: Vec<(&String, &String)> = symbols
        .iter()
        .flat_map(|symbol| timeframes.iter().map(move |timeframe| (symbol, timeframe)))
        .collect();
    let mut made: Vec<PineAlertSubscription> = if feeds {
        pairs
            .into_iter()
            .map(|(symbol, timeframe)| chart.for_market(new_id(), symbol, timeframe))
            .collect()
    } else {
        let others: Vec<PineAlertSubscription> = pairs[1..]
            .iter()
            .map(|(symbol, timeframe)| chart.for_market(new_id(), symbol, timeframe))
            .collect();
        std::iter::once(chart).chain(others).collect()
    };
    let group = (made.len() > 1).then(|| made[0].id);
    for subscription in &mut made {
        subscription.group = group;
    }
    made
}

/// The active alerts that run on hidden feeds, by the feed they need.
fn wanted(
    subscriptions: &[PineAlertSubscription],
) -> HashMap<FeedKey, Vec<&PineAlertSubscription>> {
    let mut wanted: HashMap<FeedKey, Vec<&PineAlertSubscription>> = HashMap::new();
    for subscription in subscriptions
        .iter()
        .filter(|subscription| subscription.on_feed() && subscription.is_active())
    {
        wanted
            .entry((
                subscription.symbol_key.clone(),
                subscription.timeframe.clone(),
            ))
            .or_default()
            .push(subscription);
    }
    wanted
}

/// What a feed opens a chart workspace with: everything a tab's would get.
pub(super) struct FeedDeps<'a> {
    pub watchlist: &'a std::sync::Arc<std::sync::Mutex<crate::store::watchlist::WatchlistStore>>,
    pub quote_book: &'a crate::service::watchlist_quotes::WatchlistQuoteBook,
    pub quote_coordinator: &'a crate::service::watchlist_quotes::WatchlistQuoteCoordinator,
    pub store: &'a SharedStore,
}

impl AlertFeeds {
    /// Opens the feeds `subscriptions` need and drops the rest, brings each one's candles up to
    /// date, and gives each as a chart feed carrying the alerts that run on it.
    pub(super) fn update(
        &mut self,
        subscriptions: &[PineAlertSubscription],
        deps: &FeedDeps<'_>,
        ctx: &egui::Context,
    ) -> Vec<ChartFeed> {
        let wanted = wanted(subscriptions);
        self.feeds.retain(|key, _| wanted.contains_key(key));
        let mut feeds = Vec::new();
        for (key, alerts) in wanted {
            let (symbol_key, timeframe) = &key;
            if !self.feeds.contains_key(&key) {
                let (Some((source, symbol)), Ok(parsed)) =
                    (market_of(symbol_key), Timeframe::parse(timeframe))
                else {
                    continue;
                };
                let workspace = ChartWorkspace::alert_feed(
                    feed_chart_id(symbol_key, timeframe),
                    &symbol,
                    source,
                    parsed,
                    std::sync::Arc::clone(deps.watchlist),
                    deps.quote_book.clone(),
                    deps.quote_coordinator.clone(),
                    deps.store.clone(),
                    ctx,
                );
                self.feeds.insert(key.clone(), workspace);
            }
            let Some(workspace) = self.feeds.get_mut(&key) else {
                continue;
            };
            workspace.update_market_data(ctx);
            let Some(chart) = workspace.charts_candles().into_iter().next() else {
                continue;
            };
            feeds.push(ChartFeed {
                on: ChartKey {
                    workspace_id: FEEDS_WORKSPACE,
                    chart_id: feed_chart_id(symbol_key, timeframe),
                },
                symbol_key: symbol_key.clone(),
                timeframe: timeframe.clone(),
                bars: chart.bars,
                run: chart.run,
                instances: alerts.iter().map(|alert| alert.feed_instance()).collect(),
            });
        }
        feeds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feed_reads_its_market_from_the_alert_key() {
        let binance = DataSource::from_watchlist_slug("binance").expect("a source");
        let key = degenview_market_core::InstrumentId::new(binance, "BTCUSDT").key();
        let (source, symbol) = market_of(&key).expect("a market");
        assert_eq!(source, binance);
        assert_eq!(symbol, "BTCUSDT");
        assert!(market_of("no-colon").is_none());
    }

    fn request(timeframe: &str, others: &[&str], price_based: bool) -> ScriptAlertRequest {
        ScriptAlertRequest {
            on: ChartKey {
                workspace_id: 3,
                chart_id: 4,
            },
            instance_id: 5,
            script_id: Some("ganjang".into()),
            script_name: "ganjang".into(),
            source: "//@version=6\nindicator(\"g\")\nalert(\"x\")".into(),
            inputs: std::collections::HashMap::new(),
            symbol_key: degenview_market_core::InstrumentId::new(DataSource::Binance, "BTCUSDT")
                .key(),
            timeframe: timeframe.into(),
            note: String::new(),
            webhook_endpoint_ids: vec![9],
            choices: crate::model::alert::pine::AlertChoices {
                timeframes: others.iter().map(|other| (*other).to_owned()).collect(),
                price_based,
                ..Default::default()
            },
        }
    }

    fn ids() -> impl FnMut() -> u64 {
        let mut next = 100;
        move || {
            next += 1;
            next
        }
    }

    #[test]
    fn a_new_alert_runs_on_its_own_feed_whatever_the_chart_shows_later() {
        let made = new_subscriptions(request("15m", &[], false), ids(), 1);
        assert_eq!(made.len(), 1);
        let alert = &made[0];
        assert!(alert.on_feed(), "not bound to the chart it was made on");
        assert_eq!(alert.timeframe, "15m");
        assert_eq!(alert.chart_id, feed_chart_id(&alert.symbol_key, "15m"));
        assert_eq!(alert.group, None);
        assert_eq!(alert.webhook_endpoint_ids, [9]);
        assert!(!alert.source_hash.is_empty());
    }

    #[test]
    fn several_timeframes_make_one_group_under_the_first_each_on_a_feed() {
        let made = new_subscriptions(request("15m", &["5m", "15m", "1h"], false), ids(), 1);
        let timeframes: Vec<&str> = made.iter().map(|s| s.timeframe.as_str()).collect();
        assert_eq!(
            timeframes,
            ["15m", "5m", "1h"],
            "the chart's own once, first"
        );
        assert!(made.iter().all(PineAlertSubscription::on_feed));
        assert!(made.iter().all(|s| s.group == Some(made[0].id)));
        assert!(made.iter().all(|s| s.instance_id == Some(s.id)));
    }

    #[test]
    fn on_a_chart_of_price_built_bars_the_charts_timeframe_stays_on_the_chart() {
        let made = new_subscriptions(request("15m", &["1h"], true), ids(), 1);
        assert_eq!(made.len(), 2);
        assert!(!made[0].on_feed());
        assert_eq!(made[0].workspace_id, Some(3));
        assert_eq!(made[0].instance_id, Some(5));
        assert!(made[1].on_feed());
        assert!(made.iter().all(|s| s.group == Some(made[0].id)));
    }

    #[test]
    fn each_market_runs_on_every_timeframe_the_charts_first() {
        let mut asked = request("15m", &["5m"], false);
        let ewy = degenview_market_core::InstrumentId::new(DataSource::Binance, "EWYUSDT").key();
        asked.choices.symbols = vec![ewy.clone(), asked.symbol_key.clone()];
        let chart = asked.symbol_key.clone();
        let made = new_subscriptions(asked, ids(), 1);
        let pairs: Vec<(&str, &str)> = made
            .iter()
            .map(|s| (s.symbol_key.as_str(), s.timeframe.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                (chart.as_str(), "15m"),
                (chart.as_str(), "5m"),
                (ewy.as_str(), "15m"),
                (ewy.as_str(), "5m"),
            ],
            "the chart's market once, first"
        );
        assert!(
            made.iter()
                .all(|s| s.chart_id == feed_chart_id(&s.symbol_key, &s.timeframe))
        );
        assert!(made.iter().all(|s| s.group == Some(made[0].id)));
    }
}
