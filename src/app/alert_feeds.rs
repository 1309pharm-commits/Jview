//! Hidden candle feeds for script alerts on timeframes no open chart shows.
//!
//! A script alert made for several timeframes is one alert per timeframe: the chart's runs on the
//! chart, and each other one on a feed kept here, a chart workspace that no tab shows, loading and
//! streaming that market's candles at that timeframe as any chart does. One feed serves every alert
//! on its market and timeframe; a feed no active alert needs any more is dropped. They run while the
//! app is open, like the charts.

use crate::host::pine::subscription::ChartFeed;
use crate::model::alert::pine::{ChartKey, FEEDS_WORKSPACE, PineAlertSubscription, feed_chart_id};
use crate::model::chart::session_choice;
use crate::store::SharedStore;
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

    /// How many hidden feeds are open, for tests.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.feeds.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feed_reads_its_market_from_the_alert_key() {
        let (source, symbol) = market_of("binance:BTCUSDT").expect("a market");
        assert_eq!(source.watchlist_slug(), "binance");
        assert_eq!(symbol, "BTCUSDT");
        assert!(market_of("no-colon").is_none());
    }
}
