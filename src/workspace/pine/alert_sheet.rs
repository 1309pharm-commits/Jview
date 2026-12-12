//! The Create Script Alert sheet opened from an indicator's menu, drawn over the chart: an alert
//! without a trip to Pine Studio.

use super::super::{ChartWorkspace, WorkspaceAction};
use crate::ui::alert::pine_editor::AlertSymbol;
use crate::ui::alert::script_sheet::{ScriptAlertSheet, SheetOutcome};
use degenview_market_core::{DataSource, InstrumentId};
use eframe::egui;

impl ChartWorkspace {
    /// Opens the sheet for the script `instance` on chart `chart_id`, with the inputs it has now.
    pub(in crate::workspace) fn open_script_alert(&mut self, chart_id: u64, instance: u64) {
        let Some(target) = self.pine_target(chart_id) else {
            return;
        };
        let Some(applied) = target
            .instances
            .iter()
            .find(|applied| applied.id == instance)
            .cloned()
        else {
            return;
        };
        let name = applied.name.clone();
        let Ok(store) = self.store.lock() else {
            return;
        };
        let mut sheet = ScriptAlertSheet::open(&store, target.alert_target(), applied, name);
        drop(store);
        // Markets to add are searched for in this tab's symbol picker.
        sheet.can_add_symbols = true;
        self.script_alert = Some(Box::new(sheet));
        self.alert_symbol_pick = false;
    }

    /// Draws the open sheet, if any, and hands what it made to the app.
    pub(in crate::workspace) fn show_script_alert(
        &mut self,
        ctx: &egui::Context,
        actions: &mut Vec<WorkspaceAction>,
    ) {
        let Some(sheet) = self.script_alert.as_mut() else {
            return;
        };
        // While markets are searched for, the picker is in front and the sheet waits. The frame
        // the picker closes in is skipped too: the Escape that closed it must not close the sheet.
        if self.alert_symbol_pick {
            if !self.symbol_picker.is_open() {
                self.alert_symbol_pick = false;
            }
            return;
        }
        match sheet.show(ctx) {
            None => {}
            Some(SheetOutcome::Create(request)) => {
                actions.push(WorkspaceAction::CreateScriptAlert(request));
                self.script_alert = None;
            }
            Some(SheetOutcome::Cancel) => self.script_alert = None,
            Some(SheetOutcome::OpenWebhookSettings) => {
                actions.push(WorkspaceAction::OpenWebhookSettings);
            }
            Some(SheetOutcome::AddSymbol) => {
                // The picker's watchlist mode, with the alert in the list's place: several markets
                // can be added in a row, and those already watched read as added.
                self.watchlist_pane.clear_picker_target();
                self.symbol_picker.open_for_watchlist(&sheet.name);
                self.alert_symbol_pick = true;
            }
        }
    }

    /// Adds the market picked in the symbol picker to the open sheet.
    pub(in crate::workspace) fn add_pick_to_alert(&mut self, source: DataSource, symbol: &str) {
        if let Some(sheet) = self.script_alert.as_mut() {
            sheet.add_symbol(AlertSymbol {
                key: InstrumentId::new(source, symbol).key(),
                label: source.display_symbol(symbol),
            });
        }
    }

    /// The markets the open sheet watches, for the picker to show as added.
    pub(in crate::workspace) fn alert_instruments(&self) -> Vec<InstrumentId> {
        self.script_alert
            .as_ref()
            .map(|sheet| {
                sheet
                    .symbol_keys()
                    .iter()
                    .filter_map(|key| {
                        let (slug, symbol) = key.split_once(':')?;
                        Some(InstrumentId::new(
                            DataSource::from_watchlist_slug(slug)?,
                            symbol,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}
