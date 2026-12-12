//! The Alerts window's Scripts tab: subscriptions to Pine `alert()` calls, each with its status and
//! Pause / Re-arm / Delete. A port of `PineAlertListView` (the "Fired" history half needs a stored
//! script-notification log the Rust app does not keep yet).

use super::center::{self, AlertCenterAction};
use crate::i18n::{tr, tr_n};
use crate::model::alert::pine::{PineAlertState, PineAlertSubscription, RearmBlock, ScriptFailure};
use crate::model::chart::session_choice;
use crate::service::keychain::api_keys;
use crate::ui::icons::{self, Icon};
use crate::ui::kit::Tone;
use crate::ui::{kit, theme};
use degenview_market_core::DataSource;
use degenview_market_core::market::session::SessionMode;
use degenview_market_core::market::venue;
use eframe::egui::{self, Id, Pos2, Rect, Sense, Vec2};

/// One script alert as the list shows it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScriptAlertRow {
    pub id: u64,
    pub script_name: String,
    /// The ticker part of the symbol key.
    pub symbol: String,
    pub source: Option<DataSource>,
    pub timeframe: String,
    pub session: SessionMode,
    pub note: String,
    /// Why the script cannot run: the line it fails on and what the compiler or runtime says there.
    pub problem: Option<String>,
    pub webhook_count: usize,
    pub status: &'static str,
    pub tone: Tone,
    pub active: bool,
    /// Why Re-arm is unavailable; `None` when it would work.
    pub rearm_block: Option<RearmBlock>,
    pub created_at_ms: i64,
    /// The alert heading its group of timeframes (`PineAlertSubscription::group`).
    pub group: Option<u64>,
    /// It runs on a hidden feed: one of a group's other timeframes.
    pub on_feed: bool,
    /// For a group's head: every timeframe of the group, its own first, each switched on or off by
    /// a click. Empty for an alert on one timeframe.
    pub timeframes: Vec<TimeframeChip>,
}

/// One timeframe of a group of script alerts, as its row shows it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimeframeChip {
    pub id: u64,
    pub timeframe: String,
    /// The market, when the group watches more than one.
    pub symbol: Option<String>,
    pub active: bool,
}

impl TimeframeChip {
    /// "5m", or "EWYUSDT.P 5m" in a group of several markets.
    pub fn label(&self) -> String {
        match &self.symbol {
            Some(symbol) => format!("{symbol} {}", self.timeframe),
            None => self.timeframe.clone(),
        }
    }
}

/// The rows as the list shows them: a group's other markets and timeframes fold into its head's
/// row as chips, the head's market first, each market's by length; one whose head is gone keeps a
/// row of its own.
pub fn grouped(rows: Vec<ScriptAlertRow>) -> Vec<ScriptAlertRow> {
    let heads: std::collections::HashSet<u64> = rows
        .iter()
        .filter(|row| row.group == Some(row.id))
        .map(|row| row.id)
        .collect();
    let (members, mut shown): (Vec<_>, Vec<_>) = rows.into_iter().partition(|row| {
        row.group
            .is_some_and(|group| group != row.id && heads.contains(&group))
    });
    for head in shown
        .iter_mut()
        .filter(|row| row.group == Some(row.id) && heads.contains(&row.id))
    {
        let mut others: Vec<&ScriptAlertRow> = members
            .iter()
            .filter(|member| member.group == Some(head.id))
            .collect();
        others.sort_by_key(|member| {
            (
                member.symbol != head.symbol,
                member.symbol.clone(),
                degenview_market_core::Timeframe::parse(&member.timeframe)
                    .map_or(i64::MAX, |timeframe| timeframe.nominal_ms()),
            )
        });
        let markets: Vec<&str> = std::iter::once(head.symbol.as_str())
            .chain(others.iter().map(|member| member.symbol.as_str()))
            .fold(Vec::new(), |mut seen, symbol| {
                if !seen.contains(&symbol) {
                    seen.push(symbol);
                }
                seen
            });
        let several = markets.len() > 1;
        let chip = |row: &ScriptAlertRow| TimeframeChip {
            id: row.id,
            timeframe: row.timeframe.clone(),
            symbol: several.then(|| row.symbol.clone()),
            active: row.active,
        };
        let mut chips = vec![chip(head)];
        chips.extend(others.into_iter().map(chip));
        if several {
            // The row names the first market and how many more; the chips name each.
            head.symbol = format!("{} +{}", head.symbol, markets.len() - 1);
        }
        // The row speaks for the group: while any timeframe runs, so does the alert.
        if !head.active
            && let Some(running) = members
                .iter()
                .find(|member| member.group == Some(head.id) && member.active)
        {
            head.status = running.status;
            head.tone = running.tone;
            head.active = true;
        }
        head.timeframes = chips;
    }
    shown
}

/// What a script alert's badge says: whether it can fire now, and if not, why. `dataset` is the
/// `(symbol_key, timeframe)` of the chart the alert was created on, when that chart is open, and
/// `failure` is why its script cannot run, if running it found that it cannot.
pub fn status_of(
    subscription: &PineAlertSubscription,
    dataset: Option<(&str, &str)>,
    failure: Option<&ScriptFailure>,
) -> (&'static str, Tone) {
    match subscription.state {
        PineAlertState::Paused => (tr!("Paused"), Tone::Neutral),
        PineAlertState::ScriptChanged => (tr!("Script changed — re-arm"), Tone::Warning),
        PineAlertState::ScriptDeleted => (tr!("Script deleted"), Tone::Bad),
        PineAlertState::Active => match (failure, dataset) {
            (Some(ScriptFailure::Compile(_)), _) => (tr!("Script doesn't compile"), Tone::Bad),
            (Some(ScriptFailure::Runtime(_)), _) => {
                (tr!("Script stopped with an error"), Tone::Bad)
            }
            // A hidden feed is always there while the app is open.
            (None, _) if subscription.on_feed() => (tr!("Active"), Tone::Good),
            (None, None) => (tr!("Chart not open"), Tone::Neutral),
            (None, Some((key, timeframe))) if subscription.watches(key, timeframe) => {
                (tr!("Active"), Tone::Good)
            }
            // The market and timeframe it watches, so only the hours differ.
            (None, Some((key, timeframe)))
                if subscription.watches(
                    &session_choice::encode(key, session_choice::split(&subscription.symbol_key).1),
                    timeframe,
                ) =>
            {
                (tr!("Other session on chart"), Tone::Warning)
            }
            (None, Some(_)) => (tr!("Other symbol on chart"), Tone::Warning),
        },
    }
}

impl ScriptAlertRow {
    pub fn from_subscription(
        subscription: &PineAlertSubscription,
        dataset: Option<(&str, &str)>,
        failure: Option<&ScriptFailure>,
        rearm_block: Option<RearmBlock>,
    ) -> Self {
        let (status, tone) = status_of(subscription, dataset, failure);
        let (plain, session) = session_choice::split(&subscription.symbol_key);
        // A key's venue is read as everywhere else; one nothing serves still shows its ticker.
        let (source, ticker) = match venue::resolve(plain, api_keys::stock_source()) {
            Some((source, ticker)) => (Some(source), ticker),
            None => (
                None,
                plain
                    .split_once(':')
                    .map_or(plain, |(_, ticker)| ticker)
                    .to_owned(),
            ),
        };
        Self {
            id: subscription.id,
            script_name: subscription.script_name.clone(),
            symbol: ticker,
            source,
            timeframe: subscription.timeframe.clone(),
            session,
            note: subscription.note.clone(),
            problem: failure
                .filter(|_| subscription.is_active())
                .map(ScriptFailure::diagnostic)
                .map(|error| {
                    tr!(
                        "Line {line}: {message}",
                        line = error.range.start.line,
                        message = error.message
                    )
                }),
            webhook_count: subscription.webhook_endpoint_ids.len(),
            status,
            tone,
            active: subscription.is_active(),
            rearm_block,
            created_at_ms: subscription.created_at_ms,
            group: subscription.group,
            on_feed: subscription.on_feed(),
            timeframes: Vec::new(),
        }
    }

    /// "BTCUSDT · 1h · 2 webhooks", or the note in place of the market. An alert that cannot run
    /// says why where its webhooks would be counted. A group names only the market: its chips say
    /// the timeframes.
    pub fn detail(&self) -> String {
        let base = if self.note.is_empty() {
            let market = if self.timeframes.is_empty() {
                format!("{} · {}", self.symbol, self.timeframe)
            } else {
                self.symbol.clone()
            };
            if self.session.is_regular() {
                market
            } else {
                format!("{market} · {}", session_choice::label(self.session))
            }
        } else {
            self.note.clone()
        };
        if let Some(problem) = &self.problem {
            return format!("{base} · {problem}");
        }
        match self.webhook_count {
            0 => base,
            n => tr_n!(
                n,
                "{base} · {count} webhook",
                "{base} · {count} webhooks",
                base = base
            ),
        }
    }
}

/// Rows matching the search (script name or symbol), newest first.
pub fn rows_for<'a>(rows: &'a [ScriptAlertRow], search: &str) -> Vec<&'a ScriptAlertRow> {
    let needle = search.trim().to_lowercase();
    let mut found: Vec<&ScriptAlertRow> = rows
        .iter()
        .filter(|row| {
            needle.is_empty()
                || row.script_name.to_lowercase().contains(&needle)
                || row.symbol.to_lowercase().contains(&needle)
        })
        .collect();
    found.sort_by_key(|row| std::cmp::Reverse(row.created_at_ms));
    found
}

pub fn view(
    ui: &mut egui::Ui,
    search: &str,
    all: &[ScriptAlertRow],
    actions: &mut Vec<AlertCenterAction>,
) {
    let rows = rows_for(all, search);
    let footer_height = 45.0;
    let body_height = (ui.available_height() - footer_height).max(60.0);
    let query = search.trim();
    if rows.is_empty() {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), body_height), Sense::hover());
        if all.is_empty() || query.is_empty() {
            kit::empty_state(
                ui,
                rect,
                Icon::AngleBrackets,
                tr!("No Script Alerts"),
                tr!("Apply a script with alert() calls, then create an alert from it."),
            );
        } else {
            kit::empty_state(
                ui,
                rect,
                Icon::Magnifier,
                &tr!("No Results for “{query}”", query = query),
                tr!("Check the spelling or try a new search."),
            );
        }
    } else {
        ui.allocate_ui(Vec2::new(ui.available_width(), body_height), |ui| {
            center::card_scroll(ui, body_height, |ui| {
                center::day_header(ui, tr!("Alerts"), rows.len());
                for row in rows {
                    card(ui, row, actions);
                }
            });
        });
    }
    if kit::footer_bar(
        ui,
        Icon::AngleBrackets,
        tr!("Script alerts are created from alert() calls in your scripts."),
        Icon::AngleBrackets,
        tr!("Open Pine Studio"),
        true,
        tr!("Write and manage the scripts whose alert() calls appear here"),
    ) {
        actions.push(AlertCenterAction::OpenPineStudio);
    }
}

fn menu(ui: &mut egui::Ui, row: &ScriptAlertRow, actions: &mut Vec<AlertCenterAction>) {
    if row.active {
        if kit::menu_item(ui, Icon::PauseFill, tr!("Pause"), true, false) {
            actions.push(AlertCenterAction::PauseScript(row.id));
            ui.close();
        }
    } else {
        let enabled = row.rearm_block.is_none();
        let response =
            ui.scope(|ui| kit::menu_item(ui, Icon::PlayFill, tr!("Re-arm"), enabled, false));
        if let Some(block) = row.rearm_block {
            response.response.on_hover_text(block.explanation());
        }
        if response.inner {
            actions.push(AlertCenterAction::RearmScript(row.id));
            ui.close();
        }
    }
    if kit::menu_item(ui, Icon::ArrowUpRightSquare, tr!("Webhooks…"), true, false) {
        actions.push(AlertCenterAction::EditScriptWebhooks(row.id));
        ui.close();
    }
    kit::menu_separator(ui);
    if kit::menu_item(ui, Icon::Trash, tr!("Delete"), true, true) {
        actions.push(AlertCenterAction::DeleteScript(row.id));
        ui.close();
    }
}

fn card(ui: &mut egui::Ui, row: &ScriptAlertRow, actions: &mut Vec<AlertCenterAction>) {
    let (rect, response) = center::card(ui, Id::unique(("script-alert-card", row.id)));
    let center_y = rect.center().y;
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    if !row.active {
        inner.multiply_opacity(0.7);
    }
    let ui = &mut inner;

    // A script glyph in a tinted disc, the market's source badged on the corner.
    let icon = center::icon_rect(rect);
    ui.painter().circle_filled(
        icon.center(),
        icon.width() / 2.0,
        theme::with_alpha(kit::ACCENT, 0.14),
    );
    icons::paint(
        ui.painter(),
        Rect::from_center_size(icon.center(), Vec2::splat(15.0)),
        Icon::AngleBrackets,
        kit::ACCENT,
    );
    if let Some(source) = row.source {
        kit::source_badge(ui, icon, source);
    }

    let more = Rect::from_min_size(
        Pos2::new(rect.right() - 14.0 - 26.0, center_y - 13.0),
        Vec2::splat(26.0),
    );
    center::more_button(
        ui,
        more,
        Id::unique(("script-alert-more", row.id)),
        &script_menu(),
        |ui| {
            menu(ui, row, actions);
        },
    );
    let badge = kit::paint_status_badge(ui, more.left() - 8.0, center_y, row.status, row.tone);
    // A group's timeframes, right to left before the badge: a click switches one on or off.
    let mut left = badge.left();
    for chip in row.timeframes.iter().rev() {
        let tint = if chip.active {
            kit::GREEN
        } else {
            theme::text_tertiary()
        };
        let icon = if chip.active {
            Icon::PlayFill
        } else {
            Icon::PauseFill
        };
        let drawn = kit::paint_chip(ui, left - 6.0, center_y, icon, &chip.label(), tint);
        let clicked = ui
            .interact(
                drawn,
                Id::unique(("script-alert-timeframe", chip.id)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(if chip.active {
                tr!("Click to pause this timeframe")
            } else {
                tr!("Click to resume this timeframe")
            })
            .clicked();
        if clicked {
            actions.push(AlertCenterAction::ToggleScriptTimeframe {
                id: chip.id,
                on: !chip.active,
            });
        }
        left = drawn.left();
    }
    // The card cuts a long diagnostic short; the badge has all of it.
    if let Some(problem) = &row.problem {
        ui.interact(
            badge,
            Id::unique(("script-alert-problem", row.id)),
            Sense::hover(),
        )
        .on_hover_text(problem);
    }

    center::identity(
        ui,
        rect,
        icon.right() + 3.0 + 12.0,
        left - 12.0,
        &row.script_name,
        &row.detail(),
        |_, _, _| 0.0,
    );

    let rows = script_menu().map(|label| (label, None));
    kit::fitted_context_menu(ui, &response, &rows, |ui| {
        menu(ui, row, actions);
    });
}

/// Every row the script alert menu can show, for sizing it.
fn script_menu() -> [&'static str; 4] {
    [
        tr!("Pause"),
        tr!("Re-arm"),
        tr!("Webhooks\u{2026}"),
        tr!("Delete"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::{Diagnostic, DiagnosticCategory, SourceRange};

    fn subscription(state: PineAlertState) -> PineAlertSubscription {
        PineAlertSubscription {
            id: 4,
            workspace_id: Some(1),
            chart_id: 1,
            instance_id: None,
            script_id: None,
            script_name: "Momentum".into(),
            source: String::new(),
            inputs: Default::default(),
            symbol_key: "binance:BTCUSDT".into(),
            timeframe: "1h".into(),
            source_hash: "h".into(),
            note: String::new(),
            state,
            created_at_ms: 5,
            webhook_endpoint_ids: vec![1, 2],
            frequency: None,
            muted_calls: Vec::new(),
            group: None,
        }
    }

    #[test]
    fn the_badge_says_why_an_alert_cannot_fire() {
        let active = subscription(PineAlertState::Active);
        assert_eq!(
            status_of(&active, None, None),
            ("Chart not open", Tone::Neutral)
        );
        assert_eq!(
            status_of(&active, Some(("binance:BTCUSDT", "1h")), None),
            ("Active", Tone::Good)
        );
        assert_eq!(
            status_of(&active, Some(("binance:ETHUSDT", "1h")), None),
            ("Other symbol on chart", Tone::Warning)
        );
        assert_eq!(
            status_of(&active, Some(("binance:BTCUSDT@extended", "1h")), None),
            ("Other session on chart", Tone::Warning)
        );
        // Another timeframe is not told apart by its hours.
        assert_eq!(
            status_of(&active, Some(("binance:BTCUSDT@extended", "1d")), None),
            ("Other symbol on chart", Tone::Warning)
        );
        assert_eq!(
            status_of(&subscription(PineAlertState::Paused), None, None),
            ("Paused", Tone::Neutral)
        );
        assert_eq!(
            status_of(&subscription(PineAlertState::ScriptChanged), None, None).0,
            "Script changed — re-arm"
        );
        assert_eq!(
            status_of(&subscription(PineAlertState::ScriptDeleted), None, None),
            ("Script deleted", Tone::Bad)
        );
    }

    #[test]
    fn a_row_knows_the_venue_of_every_source_a_key_can_name() {
        for source in DataSource::ALL {
            let mut alert = subscription(PineAlertState::Active);
            alert.symbol_key = format!("{}:X", source.watchlist_slug());
            let row = ScriptAlertRow::from_subscription(&alert, None, None, None);
            assert_eq!(row.source, Some(source));
        }
    }

    fn undeclared() -> Diagnostic {
        use crate::pine::syntax::token::SourcePosition;
        Diagnostic::error(
            "PINE2001",
            DiagnosticCategory::Semantic,
            "Undeclared identifier 'nope'",
            SourceRange::new(
                SourcePosition::new(4, 6, 40),
                SourcePosition::new(4, 10, 44),
            ),
        )
    }

    #[test]
    fn an_armed_alert_whose_script_does_not_compile_says_so_and_why() {
        let active = subscription(PineAlertState::Active);
        let error = ScriptFailure::Compile(undeclared());
        // Whatever its chart shows: it cannot fire anywhere.
        for dataset in [
            None,
            Some(("binance:BTCUSDT", "1h")),
            Some(("binance:ETHUSDT", "1h")),
        ] {
            assert_eq!(
                status_of(&active, dataset, Some(&error)),
                ("Script doesn't compile", Tone::Bad)
            );
        }
        let row = ScriptAlertRow::from_subscription(&active, None, Some(&error), None);
        assert_eq!(
            row.detail(),
            "BTCUSDT · 1h · Line 4: Undeclared identifier 'nope'"
        );
        // A switched-off alert reads as switched off.
        let paused = subscription(PineAlertState::Paused);
        let row = ScriptAlertRow::from_subscription(&paused, None, Some(&error), None);
        assert_eq!((row.status, row.problem), ("Paused", None));
    }

    #[test]
    fn an_armed_alert_whose_script_stopped_says_so_and_why() {
        let active = subscription(PineAlertState::Active);
        let mut error = undeclared();
        error.category = DiagnosticCategory::Runtime;
        error.message = "Index 5 is out of bounds".into();
        let failure = ScriptFailure::Runtime(error);
        for dataset in [
            None,
            Some(("binance:BTCUSDT", "1h")),
            Some(("binance:ETHUSDT", "1h")),
        ] {
            assert_eq!(
                status_of(&active, dataset, Some(&failure)),
                ("Script stopped with an error", Tone::Bad)
            );
        }
        let row = ScriptAlertRow::from_subscription(&active, None, Some(&failure), None);
        assert_eq!(
            row.detail(),
            "BTCUSDT · 1h · Line 4: Index 5 is out of bounds"
        );
        let paused = subscription(PineAlertState::Paused);
        let row = ScriptAlertRow::from_subscription(&paused, None, Some(&failure), None);
        assert_eq!((row.status, row.problem), ("Paused", None));
    }

    #[test]
    fn a_row_reads_market_webhooks_and_why_it_cannot_be_re_armed() {
        let paused = subscription(PineAlertState::Paused);
        let open =
            ScriptAlertRow::from_subscription(&paused, Some(("binance:BTCUSDT", "1h")), None, None);
        assert_eq!(open.detail(), "BTCUSDT · 1h · 2 webhooks");
        assert!(open.rearm_block.is_none() && !open.active);
        let blocked = ScriptAlertRow::from_subscription(
            &paused,
            None,
            None,
            Some(RearmBlock::ScriptNotApplied),
        );
        assert_eq!(
            blocked.rearm_block.map(RearmBlock::explanation),
            Some("Add its script to the chart to re-arm it".to_owned())
        );
        let mut noted = subscription(PineAlertState::Active);
        noted.note = "Breakout".into();
        noted.webhook_endpoint_ids = vec![1];
        assert_eq!(
            ScriptAlertRow::from_subscription(&noted, None, None, None).detail(),
            "Breakout · 1 webhook"
        );
    }

    #[test]
    fn a_groups_timeframes_fold_into_its_heads_row_shortest_first() {
        let mut head = subscription(PineAlertState::Active);
        head.group = Some(head.id);
        let hour = head.for_market(80, &head.symbol_key, "4h");
        let mut five = head.for_market(81, &head.symbol_key, "5m");
        five.state = PineAlertState::Paused;
        let mut lone = subscription(PineAlertState::Active);
        lone.id = 99;
        let row =
            |s: &PineAlertSubscription| ScriptAlertRow::from_subscription(s, None, None, None);
        let rows = grouped(vec![row(&head), row(&hour), row(&five), row(&lone)]);
        assert_eq!(
            rows.len(),
            2,
            "the head and the lone alert; the members fold in"
        );
        let chips: Vec<(&str, bool)> = rows[0]
            .timeframes
            .iter()
            .map(|chip| (chip.timeframe.as_str(), chip.active))
            .collect();
        assert_eq!(chips, [("1h", true), ("5m", false), ("4h", true)]);
        assert!(
            !rows[0].detail().contains(" · 1h"),
            "the chips say the timeframes"
        );
        assert!(rows[1].timeframes.is_empty());
        // A member on its own feed is active whenever it is armed: no chart needs to be open.
        assert_eq!(row(&hour).status, tr!("Active"));

        // A member whose head is gone keeps a row of its own.
        let orphans = grouped(vec![row(&hour)]);
        assert_eq!(orphans.len(), 1);
    }

    #[test]
    fn a_group_made_on_feeds_folds_under_its_first_and_runs_while_any_timeframe_does() {
        let chart = subscription(PineAlertState::Active);
        let mut first = chart.for_market(70, &chart.symbol_key, "15m");
        let mut five = chart.for_market(71, &chart.symbol_key, "5m");
        first.group = Some(first.id);
        five.group = Some(first.id);
        first.state = PineAlertState::Paused;
        let row =
            |s: &PineAlertSubscription| ScriptAlertRow::from_subscription(s, None, None, None);
        let rows = grouped(vec![row(&first), row(&five)]);
        assert_eq!(rows.len(), 1, "one row for the alert");
        let chips: Vec<(&str, bool)> = rows[0]
            .timeframes
            .iter()
            .map(|chip| (chip.timeframe.as_str(), chip.active))
            .collect();
        assert_eq!(chips, [("15m", false), ("5m", true)]);
        assert!(rows[0].active, "5m still runs");
        assert_eq!(rows[0].status, tr!("Active"));
        assert!(rows[0].timeframes.iter().all(|chip| chip.symbol.is_none()));
    }

    #[test]
    fn a_group_of_several_markets_names_each_on_its_chips() {
        let chart = subscription(PineAlertState::Active);
        let mut first = chart.for_market(70, &chart.symbol_key, "15m");
        first.group = Some(first.id);
        let other = first.for_market(71, "BINANCE:EWYUSDT", "5m");
        let own_five = first.for_market(72, &chart.symbol_key, "5m");
        let row =
            |s: &PineAlertSubscription| ScriptAlertRow::from_subscription(s, None, None, None);
        let head_symbol = row(&first).symbol;
        let rows = grouped(vec![row(&first), row(&other), row(&own_five)]);
        assert_eq!(rows.len(), 1);
        let labels: Vec<String> = rows[0]
            .timeframes
            .iter()
            .map(TimeframeChip::label)
            .collect();
        assert_eq!(
            labels,
            [
                format!("{head_symbol} 15m"),
                format!("{head_symbol} 5m"),
                format!("{} 5m", row(&other).symbol),
            ],
            "the chart's market first"
        );
        assert_eq!(rows[0].symbol, format!("{head_symbol} +1"));
    }

    #[test]
    fn search_matches_name_or_symbol_newest_first() {
        let mut rows = vec![
            ScriptAlertRow::from_subscription(
                &subscription(PineAlertState::Active),
                None,
                None,
                None,
            ),
            ScriptAlertRow::from_subscription(
                &subscription(PineAlertState::Active),
                None,
                None,
                None,
            ),
        ];
        rows[1].script_name = "Trend".into();
        rows[1].created_at_ms = 9;
        let names = |search: &str| -> Vec<String> {
            rows_for(&rows, search)
                .iter()
                .map(|r| r.script_name.clone())
                .collect()
        };
        assert_eq!(names(""), ["Trend", "Momentum"]);
        assert_eq!(names("mom"), ["Momentum"]);
        assert_eq!(names("btc"), ["Trend", "Momentum"]);
        assert!(names("zzz").is_empty());
    }

    #[test]
    fn the_list_draws_headlessly_empty_populated_and_searched() {
        let row = |state, dataset, failure: Option<&ScriptFailure>, block| {
            ScriptAlertRow::from_subscription(&subscription(state), dataset, failure, block)
        };
        let open = Some(("binance:BTCUSDT", "1h"));
        let rows = [
            row(PineAlertState::Active, open, None, None),
            row(
                PineAlertState::Paused,
                None,
                None,
                Some(RearmBlock::ChartNotOpen),
            ),
            row(
                PineAlertState::Active,
                None,
                Some(&ScriptFailure::Compile(undeclared())),
                None,
            ),
            row(
                PineAlertState::Active,
                None,
                Some(&ScriptFailure::Runtime(undeclared())),
                None,
            ),
        ];
        let ctx = egui::Context::default();
        for (search, list) in [("", &rows[..0]), ("", &rows[..]), ("zzz", &rows[..])] {
            let mut actions = Vec::new();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                view(ui, search, list, &mut actions);
            });
            output.textures_delta.clear();
            assert!(actions.is_empty(), "nothing was clicked");
        }
    }
}
