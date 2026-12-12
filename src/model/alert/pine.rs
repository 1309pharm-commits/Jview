//! A user's request to be notified when one chart's applied Pine script raises `alert()` events,
//! and the rules for when such a request may be created. A port of `PineAlertSubscription` and
//! the blocker logic of `PineAlertEditor`.
//!
//! A subscription is bound to the chart (its tab and its id there), symbol, timeframe and the
//! exact source that was applied, so a different script or a chart showing another market never
//! fires it by accident.

use crate::i18n::tr;
use crate::model::chart::session_choice;
use crate::model::pine::instance::{PineInstance, StoredInput};
use crate::pine::Diagnostic;
use crate::pine::builtins::alert::call::AlertCallSite;
use crate::pine::builtins::alert::frequency::AlertFrequency;
use crate::pine::compiler::program::InputValue;
use degenview_market_core::InstrumentId;
use degenview_market_core::market::session::SessionMode;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;

/// Where a subscription stands.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PineAlertState {
    #[default]
    Active,
    /// Switched off by the user.
    Paused,
    /// The chart no longer has the indicator, with the source, it was armed on. Silent until
    /// the user re-arms it on the script as the chart has it then.
    ScriptChanged,
    /// The saved script it was created from no longer exists.
    ScriptDeleted,
}

/// Why an armed subscription's script cannot run, so its alert cannot fire. Found by running the
/// script, and a fact about this build of the app and the data it was run on rather than about the
/// subscription: never stored.
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptFailure {
    /// The source does not compile.
    Compile(Diagnostic),
    /// The script stopped with a runtime error, on history or on a live bar.
    Runtime(Diagnostic),
}

impl ScriptFailure {
    pub fn diagnostic(&self) -> &Diagnostic {
        match self {
            Self::Compile(diagnostic) | Self::Runtime(diagnostic) => diagnostic,
        }
    }
}

/// Why a switched-off alert cannot be re-armed right now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RearmBlock {
    ScriptDeleted,
    ChartNotOpen,
    /// Its chart shows another market or timeframe.
    OtherMarket,
    /// Its chart shows its market and timeframe over other hours than these, the alert's.
    OtherSession(SessionMode),
    /// Its chart has no copy of its script.
    ScriptNotApplied,
    /// Its chart has several copies of its script, none of them the one it was armed on, so
    /// which to watch is unknown.
    AppliedMoreThanOnce,
    /// Another active alert already watches the indicator it would take.
    AlreadyArmed,
}

impl RearmBlock {
    /// What the user has to do, or why nothing helps.
    pub fn explanation(self) -> String {
        let fixed = match self {
            Self::OtherSession(session) => {
                return tr!(
                    "Switch its chart to the {session} session to re-arm it",
                    session = session_choice::label(session)
                );
            }
            Self::ScriptDeleted => tr!("Script deleted"),
            Self::ChartNotOpen | Self::OtherMarket => {
                tr!("Open its chart on the same market to re-arm it")
            }
            Self::ScriptNotApplied => tr!("Add its script to the chart to re-arm it"),
            Self::AppliedMoreThanOnce => tr!(
                "Its script is on the chart more than once. Remove the extra copies to re-arm it."
            ),
            Self::AlreadyArmed => {
                tr!("This indicator already has an active alert on this chart.")
            }
        };
        fixed.to_owned()
    }
}

/// One chart on one tab. Chart ids start over in every tab, so only the pair names a chart.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ChartKey {
    pub workspace_id: u64,
    pub chart_id: u64,
}

/// A stored `symbol_key`, spelled as the market's key is now (`InstrumentId::current_key`).
fn symbol_key_now<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let key = String::deserialize(deserializer)?;
    Ok(InstrumentId::current_key(&key).unwrap_or(key))
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PineAlertSubscription {
    pub id: u64,
    /// The tab holding the chart. `None` for rows saved before alerts named their tab, until a
    /// chart running their indicator is open.
    #[serde(default)]
    pub workspace_id: Option<u64>,
    pub chart_id: u64,
    /// The applied indicator this alert watches. Two instances of one script, with different
    /// inputs, are separate alerts.
    #[serde(default)]
    pub instance_id: Option<u64>,
    #[serde(default)]
    pub script_id: Option<String>,
    pub script_name: String,
    /// The script source the subscription runs. Stored with the row so the runtime host can run it
    /// without a separate script store. Empty for rows saved before sources were persisted.
    #[serde(default)]
    pub source: String,
    /// Input overrides captured from the applied instance when the alert was armed.
    #[serde(default)]
    pub inputs: HashMap<String, StoredInput>,
    /// `"<source>:<ticker>"`, matching the dataset's symbol key.
    #[serde(deserialize_with = "symbol_key_now")]
    pub symbol_key: String,
    pub timeframe: String,
    pub source_hash: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub state: PineAlertState,
    pub created_at_ms: i64,
    /// Webhook endpoints this alert also posts to. Ids, never URLs, so renaming or disabling an
    /// endpoint needs no change here. Alerts saved before webhooks existed have none.
    #[serde(default)]
    pub webhook_endpoint_ids: Vec<u64>,
    /// How often the alert may notify, chosen when it was created: `None` keeps each call's own
    /// (`alert()`'s `freq`, every update for `alertcondition()`). A choice only ever narrows a call:
    /// a script that notifies once per bar close is not made to notify on every update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency: Option<AlertFrequency>,
    /// The calls this alert does not notify for, by [`call_key`]. A call the script gains later
    /// notifies until it is switched off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted_calls: Vec<String>,
    /// The alert made with it for several timeframes at once: the id of the one armed on the
    /// chart. The others run on a hidden feed of their own timeframe ([`FEEDS_WORKSPACE`]) and
    /// follow that one's script.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<u64>,
}

/// The workspace id a script alert for another timeframe runs on: no tab has it, and the app
/// keeps a hidden feed of candles for each market and timeframe such alerts watch.
pub const FEEDS_WORKSPACE: u64 = u64::MAX - 7;

/// The hidden feed's chart id for `symbol_key` on `timeframe`: the same every run, so an alert
/// finds its feed again after a restart.
pub fn feed_chart_id(symbol_key: &str, timeframe: &str) -> u64 {
    // FNV-1a, a hash that does not change between builds.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in symbol_key.bytes().chain([0]).chain(timeframe.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash >> 1
}

impl PineAlertSubscription {
    /// Whether it runs on a hidden feed rather than an open chart.
    pub fn on_feed(&self) -> bool {
        self.workspace_id == Some(FEEDS_WORKSPACE)
    }

    /// The indicator a hidden feed runs for it: its own script and inputs, under the instance id
    /// it was made with.
    pub fn feed_instance(&self) -> PineInstance {
        let mut instance = PineInstance::new(
            self.instance_id.unwrap_or(self.id),
            self.script_id.clone(),
            &self.script_name,
            &self.source,
        );
        instance.inputs = self.inputs.clone();
        instance
    }

    /// The same alert on `symbol_key` at `timeframe`, on its hidden feed, under `id`, in this one's
    /// group.
    pub fn for_market(&self, id: u64, symbol_key: &str, timeframe: &str) -> Self {
        Self {
            id,
            workspace_id: Some(FEEDS_WORKSPACE),
            chart_id: feed_chart_id(symbol_key, timeframe),
            instance_id: Some(id),
            symbol_key: symbol_key.to_owned(),
            timeframe: timeframe.to_owned(),
            group: Some(self.id),
            ..self.clone()
        }
    }
}

impl PineAlertSubscription {
    pub fn is_active(&self) -> bool {
        self.state == PineAlertState::Active
    }

    /// The chart this alert watches, once it knows its tab.
    pub fn chart(&self) -> Option<ChartKey> {
        self.workspace_id.map(|workspace_id| ChartKey {
            workspace_id,
            chart_id: self.chart_id,
        })
    }

    pub fn is_on(&self, chart: ChartKey) -> bool {
        self.chart() == Some(chart)
    }

    /// Whether this alert is armed on that indicator for that market. Only one alert at a time
    /// may be, or every signal would be sent twice.
    pub fn arms(
        &self,
        chart: ChartKey,
        instance_id: u64,
        symbol_key: &str,
        timeframe: &str,
    ) -> bool {
        self.is_active()
            && self.is_on(chart)
            && self.instance_id == Some(instance_id)
            && self.watches(symbol_key, timeframe)
    }

    /// Whether this is the market the subscription was created for.
    pub fn watches(&self, symbol_key: &str, timeframe: &str) -> bool {
        self.symbol_key == symbol_key && self.timeframe == timeframe
    }

    /// Arms the alert again on `instance` of `chart`, taking its source and inputs: the same
    /// indicator as before, or its script applied anew, edited or not.
    pub fn rearm_on(&mut self, chart: ChartKey, instance: &PineInstance, source_hash: String) {
        self.workspace_id = Some(chart.workspace_id);
        self.chart_id = chart.chart_id;
        self.instance_id = Some(instance.id);
        self.script_id = instance.script_id.clone();
        self.script_name = instance.name.clone();
        self.source = instance.source.to_string();
        self.inputs = instance.inputs.clone();
        self.source_hash = source_hash;
        self.state = PineAlertState::Active;
    }

    pub fn input_values(&self) -> HashMap<String, InputValue> {
        self.inputs
            .iter()
            .map(|(id, value)| (id.clone(), value.clone().into()))
            .collect()
    }
}

/// The webhook endpoints the last script alert was created with, offered again on the next.
/// Per computer, as the endpoints are.
pub const LAST_WEBHOOKS_KEY: &str = "pineAlert.lastWebhooks";

/// What the person chose for a new script alert beyond its note and endpoints.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlertChoices {
    pub frequency: Option<AlertFrequency>,
    pub muted_calls: Vec<String>,
    /// Other timeframes to watch the same script on (`Timeframe::interval` spellings), besides
    /// the chart's.
    pub timeframes: Vec<String>,
    /// Other markets to watch the same script on (`symbol_key`s), besides the chart's, each on
    /// every timeframe.
    pub symbols: Vec<String>,
    /// The chart draws bars built from price moves, which only it builds: the alert runs on the
    /// chart rather than on candles of its own.
    pub price_based: bool,
}

/// A call's name in a subscription's `muted_calls`: its title, else its message, when they are plain
/// strings, so it keeps its name when the script is edited around it; else its place among the
/// script's calls.
pub fn call_key(site: &AlertCallSite, index: usize) -> String {
    match (&site.title, &site.message) {
        (Some(title), _) => format!("title:{title}"),
        (None, Some(message)) => format!("message:{message}"),
        (None, None) => format!("call:{index}"),
    }
}

/// Whether `frequency`, chosen for an alert, lets an event through that its call raised under
/// `own`: a choice only narrows. `once_per_bar` asks whether the call has not already notified on
/// this bar.
pub fn admits(chosen: Option<AlertFrequency>, is_confirmed: bool, first_on_bar: bool) -> bool {
    match chosen {
        None | Some(AlertFrequency::All) => true,
        Some(AlertFrequency::OncePerBar) => first_on_bar,
        Some(AlertFrequency::OncePerBarClose) => is_confirmed,
    }
}

/// The message an `alertcondition()` without one of its own sends: the script, the condition's
/// title, the market and timeframe, and the price, as `GJ Miracle · LONG · BTCUSDT 15m @ 97250.5`.
pub fn condition_message(
    script: &str,
    title: &str,
    ticker: &str,
    timeframe: &str,
    price: Option<&str>,
) -> String {
    let mut text = format!("{script} · {title} · {ticker} {timeframe}");
    if let Some(price) = price {
        text.push_str(" @ ");
        text.push_str(price);
    }
    text
}

/// How a call's frequency reads in the UI, rather than its Pine constant.
pub fn frequency_name(frequency: AlertFrequency) -> &'static str {
    match frequency {
        AlertFrequency::All => tr!("Every update"),
        AlertFrequency::OncePerBar => tr!("Once per bar"),
        AlertFrequency::OncePerBarClose => tr!("Once per bar close"),
    }
}

/// What one `alert()` / `alertcondition()` line says in the sheet's list.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallRow {
    /// The title, else the message, else a note that the script sets it.
    pub headline: String,
    /// The message under a title.
    pub detail: Option<String>,
    pub frequency: &'static str,
    pub line: usize,
    /// "alertcondition()" or "alert()".
    pub help: &'static str,
    pub is_condition: bool,
}

pub fn call_row(site: &AlertCallSite) -> CallRow {
    CallRow {
        headline: site
            .title
            .clone()
            .or_else(|| site.message.clone())
            .unwrap_or_else(|| tr!("Message set by the script").to_owned()),
        detail: site.title.as_ref().and(site.message.clone()),
        frequency: site.frequency.map_or(tr!("Set by script"), frequency_name),
        line: site.range.start.line,
        help: if site.is_condition {
            "alertcondition()"
        } else {
            "alert()"
        },
        is_condition: site.is_condition,
    }
}

/// Why a script alert cannot be created yet.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Blocker {
    pub title: &'static str,
    pub detail: &'static str,
}

/// What the sheet knows about the chart and the applied indicator.
#[derive(Clone, Copy, Debug)]
pub struct ArmingFacts {
    /// False until the applied script has been compiled; nothing is blocked while it is unknown.
    pub loaded: bool,
    /// The indicator is still applied to the chart.
    pub instance_exists: bool,
    /// The indicator's script has been loaded on the chart (its source hash is known).
    pub source_loaded: bool,
    pub call_sites: usize,
    /// An active alert on this chart already watches this indicator and market.
    pub duplicate_exists: bool,
}

pub fn blocker(facts: ArmingFacts) -> Option<Blocker> {
    if !facts.loaded {
        return None;
    }
    if !facts.instance_exists {
        return Some(Blocker {
            title: tr!("Indicator removed"),
            detail: tr!("This indicator is no longer applied to the chart."),
        });
    }
    if !facts.source_loaded {
        return Some(Blocker {
            title: tr!("Script not loaded"),
            detail: tr!("The indicator's script hasn't loaded yet. Try again in a moment."),
        });
    }
    if facts.call_sites == 0 {
        return Some(Blocker {
            title: tr!("No alerts in this script"),
            detail: tr!("The script has no alert() or alertcondition() calls."),
        });
    }
    if facts.duplicate_exists {
        return Some(Blocker {
            title: tr!("Already armed"),
            detail: tr!("This indicator already has an active alert on this chart."),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::syntax::token::{SourcePosition, SourceRange};

    fn site(is_condition: bool, title: Option<&str>, message: Option<&str>) -> AlertCallSite {
        AlertCallSite {
            frequency: Some(AlertFrequency::OncePerBar),
            is_condition,
            range: SourceRange::new(SourcePosition::new(7, 1, 0), SourcePosition::new(7, 9, 8)),
            title: title.map(str::to_owned),
            message: message.map(str::to_owned),
            has_message: message.is_some(),
        }
    }

    #[test]
    fn a_subscription_a_release_saved_under_a_requoted_pair_watches_the_pairs_chart() {
        let mut stored = subscription();
        stored.symbol_key = "BINANCE:SUSDTUSDT".into();

        let back: PineAlertSubscription =
            serde_json::from_value(serde_json::to_value(&stored).unwrap()).unwrap();

        assert_eq!(back.symbol_key, "BINANCE:SUSDT");
        assert!(back.watches("BINANCE:SUSDT", &back.timeframe));
    }

    fn subscription() -> PineAlertSubscription {
        PineAlertSubscription {
            id: 1,
            workspace_id: Some(7),
            chart_id: 2,
            instance_id: Some(3),
            script_id: None,
            script_name: "RSI".into(),
            source: String::new(),
            inputs: HashMap::new(),
            symbol_key: "BINANCE:BTCUSDT".into(),
            timeframe: "1h".into(),
            source_hash: "abc".into(),
            note: String::new(),
            state: PineAlertState::Active,
            created_at_ms: 0,
            webhook_endpoint_ids: vec![9],
            frequency: None,
            muted_calls: Vec::new(),
            group: None,
        }
    }

    fn facts() -> ArmingFacts {
        ArmingFacts {
            loaded: true,
            instance_exists: true,
            source_loaded: true,
            call_sites: 2,
            duplicate_exists: false,
        }
    }

    #[test]
    fn a_subscription_watches_one_market_and_timeframe() {
        let alert = subscription();
        assert!(alert.is_active());
        assert!(alert.watches("BINANCE:BTCUSDT", "1h"));
        assert!(!alert.watches("BINANCE:BTCUSDT", "4h"));
        assert!(!alert.watches("COINBASE:BTC-USD", "1h"));
        let paused = PineAlertSubscription {
            state: PineAlertState::Paused,
            ..alert
        };
        assert!(!paused.is_active());
    }

    #[test]
    fn old_rows_without_webhooks_still_decode() {
        let json = r#"{"id":1,"chart_id":2,"script_name":"RSI","symbol_key":"BINANCE:BTCUSDT",
            "timeframe":"1h","source_hash":"abc","created_at_ms":5}"#;
        let decoded: PineAlertSubscription = serde_json::from_str(json).unwrap();
        assert!(decoded.webhook_endpoint_ids.is_empty());
        assert_eq!((decoded.workspace_id, decoded.chart()), (None, None));
        assert_eq!(decoded.state, PineAlertState::Active);
        assert_eq!(decoded.note, "");
        assert!(decoded.inputs.is_empty());
        let round_trip: PineAlertSubscription =
            serde_json::from_str(&serde_json::to_string(&subscription()).unwrap()).unwrap();
        assert_eq!(round_trip, subscription());
        assert_eq!(
            serde_json::to_string(&PineAlertState::ScriptChanged).unwrap(),
            "\"scriptChanged\""
        );
    }

    #[test]
    fn frequencies_read_in_words() {
        assert_eq!(frequency_name(AlertFrequency::All), "Every update");
        assert_eq!(frequency_name(AlertFrequency::OncePerBar), "Once per bar");
        assert_eq!(
            frequency_name(AlertFrequency::OncePerBarClose),
            "Once per bar close"
        );
    }

    #[test]
    fn call_rows_prefer_the_title_and_say_when_the_script_decides() {
        let row = call_row(&site(true, Some("Cross up"), Some("RSI crossed")));
        assert_eq!(row.headline, "Cross up");
        assert_eq!(row.detail.as_deref(), Some("RSI crossed"));
        assert_eq!(
            (row.line, row.help, row.is_condition),
            (7, "alertcondition()", true)
        );
        assert_eq!(row.frequency, "Once per bar");
        let message_only = call_row(&site(false, None, Some("Buy now")));
        assert_eq!(
            (message_only.headline.as_str(), message_only.detail),
            ("Buy now", None)
        );
        assert_eq!(message_only.help, "alert()");
        let computed = call_row(&AlertCallSite {
            frequency: None,
            ..site(false, None, None)
        });
        assert_eq!(computed.headline, "Message set by the script");
        assert_eq!(computed.frequency, "Set by script");
    }

    #[test]
    fn nothing_blocks_until_the_script_is_known_then_the_first_problem_wins() {
        assert_eq!(
            blocker(ArmingFacts {
                loaded: false,
                instance_exists: false,
                ..facts()
            }),
            None
        );
        assert_eq!(blocker(facts()), None);
        let removed = blocker(ArmingFacts {
            instance_exists: false,
            source_loaded: false,
            ..facts()
        });
        assert_eq!(removed.unwrap().title, "Indicator removed");
        assert_eq!(
            blocker(ArmingFacts {
                source_loaded: false,
                ..facts()
            })
            .unwrap()
            .title,
            "Script not loaded"
        );
        let empty = blocker(ArmingFacts {
            call_sites: 0,
            duplicate_exists: true,
            ..facts()
        });
        assert_eq!(empty.unwrap().title, "No alerts in this script");
        let duplicate = blocker(ArmingFacts {
            duplicate_exists: true,
            ..facts()
        })
        .unwrap();
        assert_eq!(duplicate.title, "Already armed");
        assert!(duplicate.detail.contains("already has an active alert"));
    }

    #[test]
    fn a_call_is_named_by_its_title_then_its_message_then_its_place() {
        assert_eq!(
            call_key(&site(true, Some("LONG"), Some("m")), 3),
            "title:LONG"
        );
        assert_eq!(call_key(&site(false, None, Some("Buy")), 3), "message:Buy");
        assert_eq!(call_key(&site(false, None, None), 3), "call:3");
    }

    #[test]
    fn a_chosen_frequency_only_narrows_what_a_call_raises() {
        assert!(admits(None, false, false));
        assert!(admits(Some(AlertFrequency::All), false, false));
        assert!(!admits(Some(AlertFrequency::OncePerBarClose), false, true));
        assert!(admits(Some(AlertFrequency::OncePerBarClose), true, false));
        assert!(admits(Some(AlertFrequency::OncePerBar), false, true));
        assert!(!admits(Some(AlertFrequency::OncePerBar), true, false));
    }

    #[test]
    fn a_condition_without_a_message_names_the_script_title_market_and_price() {
        assert_eq!(
            condition_message("GJ Miracle", "LONG", "BTCUSDT", "15m", Some("97250.5")),
            "GJ Miracle · LONG · BTCUSDT 15m @ 97250.5"
        );
        assert_eq!(
            condition_message("GJ", "SHORT", "QQQ", "1h", None),
            "GJ · SHORT · QQQ 1h"
        );
    }

    #[test]
    fn the_new_choices_are_left_out_of_rows_that_do_not_make_them() {
        let json = r#"{"id":1,"chart_id":2,"script_name":"s","symbol_key":"binance:BTCUSDT",
            "timeframe":"1h","source_hash":"abc","created_at_ms":5}"#;
        let stored: PineAlertSubscription = serde_json::from_str(json).unwrap();
        assert_eq!(stored.frequency, None);
        assert!(stored.muted_calls.is_empty());
        let written = serde_json::to_value(&stored).unwrap();
        assert!(written.get("frequency").is_none() && written.get("muted_calls").is_none());
        let mut chosen = stored;
        chosen.frequency = Some(AlertFrequency::OncePerBarClose);
        chosen.muted_calls = vec!["title:SHORT".into()];
        let written = serde_json::to_value(&chosen).unwrap();
        assert_eq!(written["frequency"], "once_per_bar_close");
        assert_eq!(
            serde_json::from_value::<PineAlertSubscription>(written).unwrap(),
            chosen
        );
    }
}
