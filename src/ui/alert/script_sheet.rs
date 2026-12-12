//! The Create Script Alert sheet for one script applied to one chart. Pine Studio opens it for the
//! script it shows; the chart opens it from an indicator's menu, without leaving the chart.

use super::pine_editor::{
    self, PineAlertEditorInput, PineAlertEditorOutcome, PineAlertEditorState,
};
use crate::model::alert::pine::{AlertChoices, ArmingFacts, ChartKey, LAST_WEBHOOKS_KEY};
use crate::model::pine::instance::{PineInstance, StoredInput};
use crate::model::webhook::WebhookEndpoint;
use crate::pine::builtins::alert::call::AlertCallSite;
use crate::pine::compiler;
use crate::pine::syntax::token::Limits;
use crate::store::Store;
use crate::store::scripts::hash_source;
use crate::store::scripts::registry::LibraryRegistry;
use eframe::egui;
use std::collections::HashMap;

/// The chart an alert is made on: what it shows, and what a subscription stores of it.
#[derive(Clone, Debug, PartialEq)]
pub struct AlertTarget {
    pub on: ChartKey,
    /// "BTC/USDT".
    pub title: String,
    /// "Binance".
    pub source_name: String,
    /// "1h".
    pub timeframe: String,
    /// `"<SLUG>:<ticker>"`.
    pub symbol_key: String,
    /// The chart draws bars built from price moves (Renko and the like), which only the chart
    /// builds: an alert made there runs on the chart rather than on candles of its own.
    pub price_based: bool,
}

/// The sheet, open for one applied script.
pub struct ScriptAlertSheet {
    pub target: AlertTarget,
    pub instance: PineInstance,
    pub name: String,
    pub source: String,
    pub state: PineAlertEditorState,
    pub call_sites: Vec<AlertCallSite>,
    pub endpoints: Vec<WebhookEndpoint>,
    pub duplicate_exists: bool,
    /// Whoever opened it can search for markets to add (`SheetOutcome::AddSymbol`).
    pub can_add_symbols: bool,
}

/// A script alert to create, as the sheet was filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptAlertRequest {
    pub on: ChartKey,
    pub instance_id: u64,
    pub script_id: Option<String>,
    pub script_name: String,
    pub source: String,
    pub inputs: HashMap<String, StoredInput>,
    pub symbol_key: String,
    pub timeframe: String,
    pub note: String,
    pub webhook_endpoint_ids: Vec<u64>,
    pub choices: AlertChoices,
}

/// How the sheet was left this frame.
pub enum SheetOutcome {
    Create(Box<ScriptAlertRequest>),
    Cancel,
    /// The person went to set up a webhook; the sheet stays open.
    OpenWebhookSettings,
    /// The person wants to search for a market to add; the sheet keeps what it has.
    AddSymbol,
}

impl ScriptAlertSheet {
    /// The sheet for `instance` of the script `name` on `target`, with the webhooks the last
    /// script alert used switched on.
    pub fn open(store: &Store, target: AlertTarget, instance: PineInstance, name: String) -> Self {
        let program = compiler::compile(&instance.source, Limits::default(), &LibraryRegistry);
        let call_sites = if program.is_valid() {
            crate::pine::builtins::alert::call::call_sites(&program.statements)
        } else {
            Vec::new()
        };
        let hash = hash_source(&instance.source);
        let endpoints = store.webhook_endpoints();
        let duplicate_exists = store.pine_subscriptions().iter().any(|subscription| {
            subscription.source_hash == hash
                && subscription.arms(
                    target.on,
                    instance.id,
                    &target.symbol_key,
                    &target.timeframe,
                )
        });
        let last: Vec<u64> = store.setting(LAST_WEBHOOKS_KEY).unwrap_or_default();
        // The endpoints the last script alert used, those that still exist, start switched on.
        let webhook_ids: Vec<u64> = last
            .into_iter()
            .filter(|id| endpoints.iter().any(|endpoint| endpoint.id == *id))
            .collect();
        Self {
            target,
            instance,
            name,
            source: program.source,
            state: PineAlertEditorState::with_webhooks(webhook_ids),
            call_sites,
            endpoints,
            duplicate_exists,
            can_add_symbols: false,
        }
    }

    /// Adds a market the alert also watches; the chart's own is already watched.
    pub fn add_symbol(&mut self, symbol: super::pine_editor::AlertSymbol) {
        if symbol.key != self.target.symbol_key {
            self.state.add_symbol(symbol);
        }
    }

    /// The markets the alert watches: the chart's and those added.
    pub fn symbol_keys(&self) -> Vec<String> {
        std::iter::once(self.target.symbol_key.clone())
            .chain(self.state.symbols.iter().map(|symbol| symbol.key.clone()))
            .collect()
    }

    /// Draws the sheet; `None` while it stays open.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<SheetOutcome> {
        let facts = ArmingFacts {
            loaded: true,
            instance_exists: true,
            source_loaded: true,
            call_sites: self.call_sites.len(),
            duplicate_exists: self.duplicate_exists,
        };
        let input = PineAlertEditorInput {
            chart_title: &self.target.title,
            source_name: &self.target.source_name,
            timeframe: &self.target.timeframe,
            script_name: &self.name,
            facts,
            call_sites: &self.call_sites,
            endpoints: &self.endpoints,
            can_add_symbols: self.can_add_symbols,
        };
        match pine_editor::show(ctx, &mut self.state, &input)? {
            PineAlertEditorOutcome::Create {
                note,
                webhook_endpoint_ids,
                mut choices,
            } => {
                choices.price_based = self.target.price_based;
                Some(SheetOutcome::Create(Box::new(ScriptAlertRequest {
                    on: self.target.on,
                    instance_id: self.instance.id,
                    script_id: self.instance.script_id.clone(),
                    script_name: self.name.clone(),
                    source: self.source.clone(),
                    inputs: self.instance.inputs.clone(),
                    symbol_key: self.target.symbol_key.clone(),
                    timeframe: self.target.timeframe.clone(),
                    note,
                    webhook_endpoint_ids,
                    choices,
                })))
            }
            PineAlertEditorOutcome::Cancel => Some(SheetOutcome::Cancel),
            PineAlertEditorOutcome::OpenWebhookSettings => Some(SheetOutcome::OpenWebhookSettings),
            PineAlertEditorOutcome::AddSymbol => Some(SheetOutcome::AddSymbol),
        }
    }
}
