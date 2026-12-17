//! The phone layout: one page above the tab bar, with Settings laid over both as a sheet.
//!
//! The desktop draws a tab strip at the top of each window and gives every tab a native window of
//! its own. A phone has one surface and a thumb at the bottom, so the same tabs become two fixed
//! pages and the page above them is the whole app. Everything inside a page is the desktop's own
//! code: the chart page is `show_tab` and the watchlist page is the sidebar's list.
//!
//! Settings is a sheet rather than a third page: it is something you open, change and dismiss, and
//! a sheet closes on a tap outside it without a close button to look for. The indicator picker
//! closes the same way.
//!
//! Nothing here is fullscreen: the room the status bar and the gesture bar take is left clear
//! (`crate::safe_area`), so both stay visible and the status bar stays pullable.

use super::DegenViewApp;
use super::tabs::show_tab;
use super::window::WindowEnv;
use crate::i18n::tr;
use crate::ui::icons::{self, Icon};
use crate::ui::{kit, theme};
use eframe::egui;

/// Which page the big area shows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum PhonePage {
    /// The market summary, where the app opens.
    #[default]
    Home,
    Watchlist,
    /// The Labor Office's markets and zones.
    Office,
    Chart,
}

impl PhonePage {
    /// The pages the tab bar offers. Settings is not one of them: it opens over the page as a
    /// sheet, the way the indicator picker does, and closes on a tap outside it.
    pub(super) const ALL: [Self; 4] = [Self::Home, Self::Watchlist, Self::Office, Self::Chart];

    fn label(self) -> &'static str {
        match self {
            Self::Home => tr!("Home"),
            Self::Watchlist => tr!("Watchlist"),
            Self::Office => tr!("Office"),
            Self::Chart => tr!("Chart"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Home => Icon::Gauge,
            Self::Watchlist => Icon::List,
            Self::Office => Icon::Target,
            Self::Chart => Icon::ChartLine,
        }
    }
}

/// Height of the tab bar, not counting the room kept clear for the system's own bar.
const TAB_BAR_HEIGHT: f32 = 52.0;
/// Where the phone's own Settings sheet sits, as a share of the screen: a sheet that leaves the
/// top of the chart showing, so it reads as something laid over the page rather than a new one.
const SETTINGS_SHEET_TOP: f32 = 0.06;
/// The gap between the sheet and the screen's edges.
const SHEET_MARGIN: f32 = 8.0;

impl DegenViewApp {
    /// Whether this launch draws the phone layout.
    pub(super) fn is_phone(&self) -> bool {
        self.ui_mode.is_phone()
    }

    /// Closes `tab` as its X asks. On a phone the one window is the whole app, and closing its
    /// last tab closed the window and with it the app, so a fresh chart takes the tab's place
    /// first, as a browser keeps one tab open.
    pub(super) fn close_tab(&mut self, ctx: &egui::Context, tab: u64) {
        if self.is_phone()
            && let Some(window) = self.tabs.windows().sole_tab_window(tab)
        {
            self.add_tab(Some(window));
        }
        self.tabs.request_close(ctx, tab);
    }

    /// Nothing to ask egui for: the root viewport is the whole app here, so there is no window per
    /// tab and none for Settings. The desktop's `sync_viewports` and its two siblings would create
    /// exactly those.
    pub(super) fn sync_phone_viewports(&self, _ctx: &egui::Context) {}

    /// The phone layout, drawn in the root viewport: the page, the two tabs under it, and the
    /// Settings sheet over both while it is open.
    ///
    /// The status bar sits over the top of this. egui hands the root `Ui` the whole window
    /// (`Context::viewport_rect`), not the safe part of it, so the app does paint under the status
    /// bar — and that is what a phone app should do, so the bar's translucent background reads as
    /// part of the app rather than as a seam. What must not happen is the *strip's own controls*
    /// landing up there: they would be unreachable under the bar. So the strip is placed below the
    /// top inset, and the room the bar covers is painted in the strip's own colour, which makes the
    /// bar look like the strip's upper margin.
    pub(super) fn ui_phone(&mut self, ui: &mut egui::Ui) {
        let settings_open = self.settings_host.lock().is_ok_and(|host| host.is_open());
        let full = ui.max_rect();
        // How far the status bar reaches down over this window, and how far the gesture bar
        // reaches up. Both come from Android (`crate::safe_area`), and both are zero on a phone
        // that reports none, which leaves the layout as it was.
        let (top_inset, bottom_inset) = crate::safe_area::phone_insets();
        let top_inset = top_inset.min(full.height() * 0.25);
        let bottom_inset = bottom_inset.min(full.height() * 0.25);

        let strip_top = full.top() + top_inset;
        let bar_height = TAB_BAR_HEIGHT;
        let bar = egui::Rect::from_min_max(
            egui::pos2(full.left(), full.bottom() - bottom_inset - bar_height),
            egui::pos2(full.right(), full.bottom() - bottom_inset),
        );

        // The strip's colour under the status bar: the bar reads as the strip's upper margin.
        let status_band = egui::Rect::from_min_max(full.min, egui::pos2(full.right(), strip_top));
        // The gesture bar's room, in the bar's colour too.
        let gesture_band = egui::Rect::from_min_max(
            egui::pos2(full.left(), bar.bottom()),
            egui::pos2(full.right(), full.bottom()),
        );
        let painter = ui.painter();
        painter.rect_filled(status_band, 0.0, theme::chrome());
        painter.rect_filled(gesture_band, 0.0, theme::chrome());
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(full.left(), strip_top),
                egui::pos2(full.right(), bar.top()),
            ),
            0.0,
            theme::background(),
        );

        let mut page_ui = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(
            egui::pos2(full.left(), strip_top),
            egui::pos2(full.right(), bar.top()),
        )));
        match self.phone_page {
            PhonePage::Home => self.phone_home(&mut page_ui),
            PhonePage::Watchlist => self.phone_watchlist(&mut page_ui),
            PhonePage::Office => self.phone_office(&mut page_ui),
            PhonePage::Chart => self.phone_chart(&mut page_ui),
        }
        let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar));
        self.phone_tabs(&mut bar_ui);

        let crash = self
            .crash_notice
            .get_or_insert_with(crate::crash_report::unseen_crash)
            .clone();
        if let Some(report) = crash {
            // Over everything else: it is the first thing seen after the app stopped, and it
            // stays until it is closed.
            self.phone_crash_sheet(ui, full, top_inset, bottom_inset, &report);
            return;
        }
        if self.alerts_open() {
            // The Alerts window is a window of its own on the desktop; a phone has one window, so
            // it is a page over the app. Settings it opens lie over it in turn.
            self.phone_alerts_sheet(ui, full, top_inset, bottom_inset);
        }
        if settings_open {
            self.phone_settings_sheet(ui, full, top_inset);
            // A tap anywhere off the sheet closes it, as the indicator picker closes.
            if ui.input(|input| input.pointer.any_click()) {
                let at = ui.input(|input| input.pointer.interact_pos());
                let inside = at.is_some_and(|at| self.sheet_rect.contains(at));
                if !inside && let Ok(mut host) = self.settings_host.lock() {
                    host.set_open(false);
                }
            }
        } else {
            self.sheet_rect = egui::Rect::NOTHING;
        }
    }

    /// The two tabs. A tap picks the page; the bar keeps its height whatever the page.
    fn phone_tabs(&mut self, ui: &mut egui::Ui) {
        // The room the bar was given, less the strip kept clear for the system's own bar.
        let area = ui.max_rect();
        let bar = egui::Rect::from_min_size(area.min, egui::vec2(area.width(), TAB_BAR_HEIGHT));
        let child = ui.new_child(egui::UiBuilder::new().max_rect(bar));
        let width = bar.width() / PhonePage::ALL.len() as f32;
        for (index, page) in PhonePage::ALL.into_iter().enumerate() {
            let cell = egui::Rect::from_min_size(
                egui::pos2(bar.left() + index as f32 * width, bar.top()),
                egui::vec2(width, bar.height()),
            );
            let selected = self.phone_page == page;
            let response = child
                .interact(
                    cell,
                    egui::Id::unique(("phone-tab", index)),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let response =
                crate::ui::accessibility::label_as(response, egui::Role::RadioButton, page.label());
            if response.clicked() {
                self.phone_page = page;
            }
            paint_tab(
                child.painter(),
                cell,
                page,
                selected,
                response.hovered() || response.is_pointer_button_down_on(),
            );
        }
    }

    /// The window the phone layout draws. There is one, so this is the focused one or, before
    /// anything has taken focus, the first.
    fn phone_window(&self) -> Option<crate::model::tab::windows::TabWindow> {
        self.tabs
            .windows()
            .focused_window()
            .or_else(|| {
                self.tabs
                    .windows()
                    .snapshot()
                    .first()
                    .map(|(window, _)| window.id)
            })
            .and_then(|id| self.tabs.windows().window(id))
    }

    /// Everything a tab's content needs; the same set a desktop window is handed.
    pub(super) fn window_env(&self) -> WindowEnv {
        WindowEnv {
            tabs: self.tabs.shared().clone(),
            portfolio_host: std::sync::Arc::clone(&self.portfolio),
            card_env: self.card_env.clone(),
            paper_host: std::sync::Arc::clone(&self.paper),
            trading_hub: std::sync::Arc::clone(&self.trading_hub),
            alert_host: std::sync::Arc::clone(self.alerts.host()),
            alert_fx: self.alerts.fx_shared().clone(),
            app_actions: std::sync::Arc::clone(&self.actions),
            session_save_error: self.session.error().clone(),
            updates: self.updates.clone(),
            setup: self.setup.clone(),
            snapshots: self.snapshots.clone(),
            liquidations: self.liquidations.clone(),
            fundamentals: self.fundamentals.clone(),
            taker_flow: self.taker_flow.clone(),
            depth: self.depth.clone(),
            mcp_questions: self.mcp.questions().clone(),
            quote_book: self.quote_book.clone(),
            quote_coordinator: self.quote_coordinator.clone(),
        }
    }

    /// The chart page: the tab's strip along the top, exactly as a desktop window draws it, and
    /// the tab's content under it.
    ///
    /// The strip is the official `tab_bar::panel` with the same `TabBar` a window hands over, so
    /// the tabs, their reorder, their menus and the Settings button on it are the app's own — not a
    /// phone-only copy that would drift. On a phone a tap picks a tab, which is what the same hit
    /// test does with a finger.
    fn phone_chart(&mut self, ui: &mut egui::Ui) {
        let Some(window) = self.phone_window() else {
            empty_page(ui, tr!("No chart open"));
            return;
        };
        let env = self.window_env();
        self.phone_tab_strip(ui, &env, &window);
        let Some(content) = env.tabs.content(window.active) else {
            empty_page(ui, tr!("No chart open"));
            return;
        };
        let chart_info = self.focused_chart_info();
        ui.push_id(window.active, |ui| {
            show_tab(ui, &env, window.active, &content, chart_info);
        });
    }

    /// The window's own tab strip, drawn at the top of the page.
    ///
    /// It is the same panel a desktop window opens (`tab_bar::panel`), given the same views and the
    /// same update mark, so everything on it — the tabs, each tab's menu, the drag, the Settings
    /// button, the links — behaves as it does on a desktop. What it cannot do here is tear a tab
    /// into a second window: a phone has one surface, so a detach lands back in this strip.
    fn phone_tab_strip(
        &mut self,
        ui: &mut egui::Ui,
        env: &WindowEnv,
        window: &crate::model::tab::windows::TabWindow,
    ) {
        use crate::ui::window::tab_bar::{self, TabBar, TabView, WindowChoice};
        let views: Vec<TabView> = window
            .tabs
            .iter()
            .filter_map(|id| env.tabs.view(*id))
            .collect();
        let others: Vec<WindowChoice> = env
            .tabs
            .windows()
            .snapshot()
            .into_iter()
            .filter(|(other, _)| other.id != window.id)
            .filter_map(|(other, _)| {
                Some(WindowChoice {
                    id: other.id,
                    title: env.tabs.view(other.active)?.title,
                })
            })
            .collect();
        let update = env.updates.view_for(ui.ctx());
        let host_drag = env.tabs.windows().drag_view(window.id);
        let drag = tab_bar::DragView {
            dragging: host_drag.dragging,
            incoming: host_drag.incoming.and_then(|(tab, slot, left)| {
                Some(tab_bar::Incoming {
                    tab: env.tabs.view(tab)?,
                    slot,
                    left,
                })
            }),
        };
        let output = tab_bar::panel()
            .show(ui, |ui| {
                TabBar {
                    window: window.id,
                    tabs: &views,
                    active: window.active,
                    drag,
                    other_windows: &others,
                    quotes: &env.quote_book,
                    style: env.tabs.titles().style(),
                    update: Some(&update),
                }
                .show(ui)
            })
            .inner;
        let events = output.events;
        if !events.is_empty() {
            env.tabs.windows().apply(window.id, events);
            ui.ctx().request_repaint();
        }
        env.tabs.windows().publish_geometry(
            window.id,
            ui.input(|input| input.viewport().outer_rect),
            None,
            output.strip,
            output.scroll,
            crate::model::tab::saved_window::WindowState::Normal,
        );
    }

    /// The home page, the market summary in one column; a tapped market opens on the chart page.
    fn phone_home(&mut self, ui: &mut egui::Ui) {
        let quotes = self.quote_book.clone();
        let coordinator = self.quote_coordinator.clone();
        let home = self
            .phone_home
            .get_or_insert_with(|| crate::ui::home::HomeTab::new(0, quotes, coordinator));
        let actions = home.ui(ui);
        let ctx = ui.ctx().clone();
        for action in actions {
            match action {
                crate::ui::home::HomeAction::Open(instrument) => {
                    let item = crate::model::watchlist::WatchlistInstrument::from_market(
                        instrument.source,
                        &instrument.symbol,
                        &instrument.symbol,
                    );
                    self.open_from_home(item, &ctx);
                    self.phone_page = PhonePage::Chart;
                    ctx.request_repaint();
                }
            }
        }
    }

    /// The Labor Office page; a tapped market opens its perpetual on the chart page.
    fn phone_office(&mut self, ui: &mut egui::Ui) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
        let actions =
            self.phone_office
                .show(ui, &self.office, &self.quote_book, &self.quote_coordinator);
        let ctx = ui.ctx().clone();
        for action in actions {
            match action {
                crate::ui::office::OfficeAction::Open(instrument) => {
                    let item = crate::model::watchlist::WatchlistInstrument::from_market(
                        instrument.source,
                        &instrument.symbol,
                        &instrument.symbol,
                    );
                    self.open_from_home(item, &ctx);
                    self.phone_page = PhonePage::Chart;
                    ctx.request_repaint();
                }
            }
        }
    }

    /// The watchlist page: the sidebar's own list, filling the page instead of docking to an edge.
    fn phone_watchlist(&mut self, ui: &mut egui::Ui) {
        let Some(window) = self.phone_window() else {
            empty_page(ui, tr!("No watchlist open"));
            return;
        };
        let env = self.window_env();
        let Some(content) = env.tabs.content(window.active) else {
            empty_page(ui, tr!("No watchlist open"));
            return;
        };
        let Ok(mut content) = content.lock() else {
            return;
        };
        // The list lives on a chart tab, where its quotes and its "open in a new tab" request are.
        let super::tabs::TabContent::Chart(workspace) = &mut *content else {
            drop(content);
            empty_page(ui, tr!("Open a chart to see its watchlist"));
            return;
        };
        let ctx = ui.ctx().clone();
        let actions = workspace.show_watchlist_page(ui, &ctx);
        let opened = workspace.take_opened_on_chart();
        drop(content);
        super::tabs::forward_workspace_actions(&env, actions);
        if opened {
            self.phone_page = PhonePage::Chart;
            ctx.request_repaint();
        }
    }

    /// The Settings page, laid over the whole app as a sheet: the window's own page body, a
    /// scrim under it, and no close button — a tap off the sheet closes it, as the indicator
    /// picker closes. The tab bar stays visible under the scrim, dimmed rather than covered.
    fn phone_settings_sheet(&mut self, ui: &mut egui::Ui, full: egui::Rect, top_inset: f32) {
        // Below the status bar: a sheet whose top edge slid under it would have its first row of
        // controls where the bar is, and neither could be touched.
        let sheet = egui::Rect::from_min_max(
            egui::pos2(
                full.left() + SHEET_MARGIN,
                full.top() + top_inset + full.height() * SETTINGS_SHEET_TOP,
            ),
            egui::pos2(full.right() - SHEET_MARGIN, full.bottom() - SHEET_MARGIN),
        );
        self.sheet_rect = sheet;
        let painter = ui.painter();
        painter.rect_filled(full, 0.0, egui::Color32::from_black_alpha(150));
        painter.rect_filled(sheet, 12.0, theme::background());
        painter.rect_stroke(
            sheet,
            12.0,
            egui::Stroke::new(1.0, theme::separator()),
            egui::StrokeKind::Inside,
        );

        // The page draws against the whole screen and then places itself; it is given the sheet's
        // rect here so its own background and scroll area land inside the rounded corner.
        let mut sheet_ui = ui.new_child(egui::UiBuilder::new().max_rect(sheet));
        self.phone_settings(&mut sheet_ui);
    }

    /// The Alerts window's page, over the whole app between the system bars, with a close button
    /// in its title row.
    fn phone_alerts_sheet(
        &mut self,
        ui: &mut egui::Ui,
        full: egui::Rect,
        top_inset: f32,
        bottom_inset: f32,
    ) {
        let page = egui::Rect::from_min_max(
            egui::pos2(full.left(), full.top() + top_inset),
            egui::pos2(full.right(), full.bottom() - bottom_inset),
        );
        ui.painter().rect_filled(page, 0.0, theme::background());
        // Taps meant for the pages under it land on this instead.
        ui.interact(
            page,
            egui::Id::unique("phone_alerts_page"),
            egui::Sense::click(),
        );
        let title = egui::Rect::from_min_size(page.min, egui::vec2(page.width(), 44.0));
        ui.painter().text(
            title.left_center() + egui::vec2(16.0, 0.0),
            egui::Align2::LEFT_CENTER,
            tr!("Alerts"),
            egui::FontId::proportional(kit::size::TITLE2),
            theme::text_primary(),
        );
        let close = egui::Rect::from_center_size(
            title.right_center() - egui::vec2(26.0, 0.0),
            egui::Vec2::splat(36.0),
        );
        if kit::dialog::close_button(ui, egui::Id::unique("phone_alerts_close"), close).clicked() {
            self.close_alerts();
        }
        let body = egui::Rect::from_min_max(egui::pos2(page.left(), title.bottom()), page.max);
        let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body));
        body_ui.set_clip_rect(body);
        self.phone_alerts(&mut body_ui);
    }

    /// What the app saw when it last stopped: the panic's message, where it happened and the
    /// app's own frames, laid over the screen until it is closed.
    ///
    /// A phone shows no dialog at the moment of a crash and keeps `crash.log` in a folder only
    /// the app can open, so this is the one way the report reaches whoever fixes it: a
    /// screenshot, or the text copied.
    fn phone_crash_sheet(
        &mut self,
        ui: &mut egui::Ui,
        full: egui::Rect,
        top_inset: f32,
        bottom_inset: f32,
        report: &str,
    ) {
        let sheet = egui::Rect::from_min_max(
            egui::pos2(
                full.left() + SHEET_MARGIN,
                full.top() + top_inset + SHEET_MARGIN,
            ),
            egui::pos2(
                full.right() - SHEET_MARGIN,
                full.bottom() - bottom_inset - SHEET_MARGIN,
            ),
        );
        let painter = ui.painter();
        painter.rect_filled(full, 0.0, egui::Color32::from_black_alpha(150));
        painter.rect_filled(sheet, 12.0, theme::background());
        painter.rect_stroke(
            sheet,
            12.0,
            egui::Stroke::new(1.0, theme::separator()),
            egui::StrokeKind::Inside,
        );
        // Taps meant for the page under the sheet land on this instead.
        ui.interact(
            full,
            egui::Id::unique("phone_crash_scrim"),
            egui::Sense::click(),
        );

        let mut sheet_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(sheet.shrink(16.0))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut sheet_ui;
        ui.label(kit::text(
            tr!("The app closed unexpectedly last time"),
            kit::size::TITLE2,
            kit::SEMIBOLD,
            theme::text_primary(),
        ));
        ui.add_space(6.0);
        ui.label(kit::text(
            tr!("Take a screenshot of this, or copy it, and send it to whoever is fixing the app."),
            kit::size::BODY,
            kit::REGULAR,
            theme::text_secondary(),
        ));
        ui.add_space(10.0);
        let mut close = false;
        let mut copy = false;
        ui.horizontal(|ui| {
            copy = kit::push_button(ui, None, tr!("Copy"), true).clicked();
            close = kit::push_button(ui, None, tr!("Close"), true).clicked();
        });
        ui.add_space(10.0);
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(report)
                            .monospace()
                            .size(11.0)
                            .color(theme::text_primary()),
                    )
                    .wrap_mode(egui::TextWrapMode::Wrap),
                );
            });
        if copy {
            ui.ctx().copy_text(report.to_owned());
        }
        if close {
            crate::crash_report::mark_crash_seen();
            self.crash_notice = Some(None);
        }
    }

    /// The settings page: the Settings window's own page body, filling the area it is given.
    fn phone_settings(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let handles = self.settings_handles();
        let Ok(mut host) = handles.host.lock() else {
            return;
        };
        let Ok(store) = handles.store.lock() else {
            return;
        };
        let (notifications, health, alerts) = match handles.alert_host.lock() {
            Ok(alert) => (
                alert.settings().clone(),
                alert.health().clone(),
                alert.snapshot().alerts.clone(),
            ),
            Err(_) => (
                crate::model::alert::AlertNotificationSettings::default(),
                crate::model::alert::AlertRuntimeHealth::default(),
                Vec::new(),
            ),
        };
        let subscriptions = store.pine_subscriptions_cached();
        let reference_count = |id| {
            alerts
                .iter()
                .filter(|alert| alert.webhook_endpoint_ids.contains(&id))
                .count()
                + subscriptions
                    .iter()
                    .filter(|subscription| subscription.webhook_endpoint_ids.contains(&id))
                    .count()
        };
        let now = super::now_ms();
        let mcp = {
            let Ok(mcp) = handles.mcp_host.lock() else {
                return;
            };
            (
                mcp.status(),
                mcp.settings().clone(),
                mcp.clients(),
                mcp.global_permissions(),
                mcp.fresh_token().cloned(),
                mcp.load_error().map(str::to_owned),
                mcp.notice().map(str::to_owned),
                mcp.can_reset(),
                mcp.activity(),
                mcp.activity_unreadable(),
                mcp.tls_fingerprint().map(str::to_owned),
            )
        };
        let mcp_input = crate::ui::settings::mcp::McpSettingsInput {
            status: &mcp.0,
            settings: &mcp.1,
            clients: &mcp.2,
            global: &mcp.3,
            fresh_token: mcp
                .4
                .as_ref()
                .map(|fresh| (fresh.client_name.as_str(), fresh.token.as_str())),
            load_error: mcp.5.as_deref(),
            can_reset: mcp.7,
            notice: mcp.6.as_deref(),
            activity: &mcp.8,
            activity_unreadable: mcp.9,
            tls_fingerprint: mcp.10.as_deref(),
            now_ms: now,
            utc_offset_secs: crate::service::system::timezone::local_utc_offset_secs(now),
        };
        let actions = host.show(
            &ctx,
            |state, forms, input, form_inputs| {
                // The phone has no room for the window's 224-point sidebar, so the page fills the
                // screen and is entered from the page's own list of sections.
                crate::ui::settings::window::show_page(ui, state, forms, input, form_inputs)
            },
            &store,
            &notifications,
            &health,
            mcp_input,
            &handles.updates,
            &handles.sync,
            &handles.trading_hub,
            now,
            &reference_count,
        );
        // The page has drawn; its actions are carried out with the same locks released, since one
        // of them may write through the store.
        drop(store);
        drop(host);
        let Ok(store) = handles.store.lock() else {
            return;
        };
        let env = super::window::SettingsActionEnv {
            mcp_host: &handles.mcp_host,
            pine_host: &handles.pine_host,
            store: &store,
            registration: &handles.registration,
            app_actions: &handles.app_actions,
            alerts: &alerts,
            subscriptions: &subscriptions,
        };
        super::window::apply_settings_host_actions(&env, actions, &ctx, now);
    }
}

/// A page with nothing to show: the words, centred, in the page's own colours.
fn empty_page(ui: &mut egui::Ui, message: &str) {
    ui.centered_and_justified(|ui| {
        ui.add(egui::Label::new(kit::text(
            message,
            kit::size::BODY,
            kit::REGULAR,
            theme::text_secondary(),
        )));
    });
}

/// One tab: its icon over its name, tinted by whether it is the page showing.
fn paint_tab(
    painter: &egui::Painter,
    cell: egui::Rect,
    page: PhonePage,
    selected: bool,
    hovered: bool,
) {
    if selected || hovered {
        let fill = if selected {
            theme::selected_tint(false)
        } else {
            kit::primary(0.05)
        };
        painter.rect_filled(cell.shrink2(egui::vec2(6.0, 6.0)), 10.0, fill);
    }
    let tint = if selected {
        theme::text_primary()
    } else {
        theme::text_secondary()
    };
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(cell.center().x, cell.top() + 20.0),
        egui::vec2(18.0, 18.0),
    );
    icons::paint(painter, icon_rect, page.icon(), tint);
    painter.text(
        egui::pos2(cell.center().x, cell.top() + 38.0),
        egui::Align2::CENTER_CENTER,
        page.label(),
        egui::FontId::proportional(kit::size::CAPTION),
        tint,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tabs_are_the_four_pages_and_the_app_opens_home() {
        assert_eq!(
            PhonePage::ALL,
            [
                PhonePage::Home,
                PhonePage::Watchlist,
                PhonePage::Office,
                PhonePage::Chart
            ]
        );
        assert_eq!(PhonePage::default(), PhonePage::Home);
    }

    #[test]
    fn every_page_has_a_label() {
        for page in PhonePage::ALL {
            assert!(!page.label().is_empty());
        }
    }
}
