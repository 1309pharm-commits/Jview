//! The Create Script Alert sheet opened from an indicator's menu, drawn over the chart: an alert
//! without a trip to Pine Studio.

use super::super::{ChartWorkspace, WorkspaceAction};
use crate::ui::alert::script_sheet::{ScriptAlertSheet, SheetOutcome};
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
        let sheet = ScriptAlertSheet::open(&store, target.alert_target(), applied, name);
        drop(store);
        self.script_alert = Some(Box::new(sheet));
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
        }
    }
}
