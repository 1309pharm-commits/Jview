//! The sidebar's rows, with drag reorder and its insertion line, and the empty state.

use super::menus::{instrument_menu, menu_width, section_menu, submenu_width};
use super::{
    Drag, LONG_PRESS_SECONDS, REST_SLOP, SWIPE_REMOVES, WatchlistAction, WatchlistSidebarInput,
    WatchlistSidebarState, centered_message,
};
use crate::ui::kit::focus::keys_reach;

use crate::i18n::tr;
use crate::model::watchlist;
use crate::model::watchlist::layout::Row;
use crate::model::watchlist::{EntryId, Watchlist, WatchlistSortKey};
use crate::ui::icons::{self, Icon};
use crate::ui::kit;
use crate::ui::theme;
use crate::ui::watchlist::rows::{self, RowStyle};
use crate::ui::watchlist::style::{self, LEADING_INSET, TRAILING_INSET};
use eframe::egui::{self, Id, Pos2, Rect, Sense, Stroke, Vec2};

pub(super) fn content(
    ui: &mut egui::Ui,
    state: &mut WatchlistSidebarState,
    input: &WatchlistSidebarInput,
    list: &Watchlist,
    rows: &[Row],
    actions: &mut Vec<WatchlistAction>,
) {
    if rows.is_empty() {
        empty_state(ui, state, list, actions);
        return;
    }

    if let Some(key) = rows::column_header(ui, &list.display) {
        let sort = list.display.sort.after_clicking(key);
        actions.push(WatchlistAction::SetSort {
            list: list.id,
            sort,
        });
    }

    // Order on screen is the stored order only in Manual with no filter.
    let derived_order =
        list.display.sort.key != WatchlistSortKey::Manual || state.filter.is_active();
    let mut rects: Vec<Rect> = Vec::with_capacity(rows.len());
    let mut drop_requested = false;
    let mut drop_done = false;
    let mut drag_started = None;
    // A hairline parts two symbol rows unless either is lit (selected or hovered), so a lit
    // row's rounded fill never sits against a line.
    let mut previous_symbol_unlit = false;

    style::scroll_bars(ui);
    // A row held to be moved, or slid to be removed, follows the finger instead of the list.
    let finger_busy = state.touch && (state.drag.is_some() || state.swipe.is_some());
    egui::ScrollArea::vertical()
        .scroll_source(egui::scroll_area::ScrollSource {
            drag: if finger_busy {
                egui::scroll_area::DragScroll::Never
            } else {
                egui::scroll_area::DragScroll::OnTouch
            },
            ..Default::default()
        })
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (index, row) in rows.iter().enumerate() {
                let dragged = state.drag.as_ref().is_some_and(|drag| drag.index == index);
                let mut symbol_unlit = false;
                let response = match row {
                    Row::Section { section, count } => {
                        let response = rows::section_row(ui, section, *count, index == 0, dragged);
                        if response.clicked() {
                            actions.push(WatchlistAction::SetSectionCollapsed {
                                list: list.id,
                                section: section.id,
                                collapsed: !section.is_collapsed,
                            });
                        }
                        let width = submenu_width(ui, &response);
                        kit::context_popup(&response).width(width).show(|ui| {
                            section_menu(
                                ui,
                                state,
                                list,
                                section.id,
                                &section.title,
                                section.is_collapsed,
                                actions,
                            );
                        });
                        response
                    }
                    Row::Instrument { item, .. } => {
                        let selected = state.selected_entry == Some(item.id);
                        let style = RowStyle {
                            display: &list.display,
                            flags: input.flags,
                            quote: input.quote,
                            trend: input.trends.get(&item.instrument.key()),
                            selected,
                            dragged,
                            touch: state.touch,
                            divider: previous_symbol_unlit,
                        };
                        let response = rows::instrument_row(ui, item, &style);
                        symbol_unlit = !selected && !response.hovered();
                        // Beside the values, which a row's extended line goes under.
                        let trailing = Pos2::new(
                            response.rect.right() - TRAILING_INSET - 11.0,
                            response.rect.top() + rows::row_height(&list.display) / 2.0,
                        );
                        // A finger has no hover: the picked row shows its buttons, with a handle
                        // at the end to drag it by.
                        let handle = (state.touch && selected)
                            .then(|| Rect::from_center_size(trailing, Vec2::new(28.0, 32.0)));
                        let more_rect = Rect::from_center_size(
                            trailing - Vec2::new(if handle.is_some() { 30.0 } else { 0.0 }, 0.0),
                            Vec2::splat(22.0),
                        );
                        let more = ui.interact(
                            more_rect,
                            Id::unique(("watchlist-row-more", item.id)),
                            Sense::click(),
                        );
                        let more = crate::ui::accessibility::label(
                            more,
                            tr!("Actions for {name}", name = item.shown_name()),
                        );
                        let popup = kit::menu_popup(&more).width(menu_width(ui, &more));
                        let open = popup.is_open();
                        let shows_more =
                            response.hovered() || more.hovered() || open || handle.is_some();
                        if let Some(handle) = handle {
                            // One opaque plate under both buttons, so the row's values do not
                            // show through between them (the picked row's figures are in the
                            // detail panel under the list).
                            ui.painter().rect_filled(
                                more_rect.union(handle).expand2(Vec2::new(4.0, 0.0)),
                                6.0,
                                theme::chrome(),
                            );
                            let grip = ui.interact(
                                handle,
                                Id::unique(("watchlist-row-handle", item.id)),
                                Sense::drag(),
                            );
                            paint_handle(ui, handle, grip.dragged());
                            if grip.drag_started() {
                                drag_started = Some(index);
                            }
                            if grip.drag_stopped() {
                                drop_requested = true;
                            }
                        }
                        if shows_more {
                            // Opaque, so the row's own trailing text does not show through.
                            ui.painter().rect_filled(more_rect, 6.0, theme::chrome());
                            if open || more.is_pointer_button_down_on() {
                                ui.painter().rect_filled(more_rect, 6.0, theme::ink(26));
                            } else if more.hovered() {
                                ui.painter().rect_filled(more_rect, 6.0, theme::ink(14));
                            }
                            icons::paint(
                                ui.painter(),
                                Rect::from_center_size(more_rect.center(), Vec2::splat(13.0)),
                                Icon::Ellipsis,
                                theme::text_secondary(),
                            );
                        }
                        if state.touch {
                            if let Some(index_started) =
                                touch_gestures(ui, state, &response, item.id, index)
                            {
                                drag_started = Some(index_started);
                            }
                            if state.swipe_removes(item.id, &response) {
                                actions.push(WatchlistAction::RemoveEntry {
                                    list: list.id,
                                    entry: item.id,
                                });
                            }
                            // A tap picks the row; a second, quick one opens it.
                            if response.clicked() && !more.clicked() {
                                let now = ui.input(|input| input.time);
                                state.select_entry(item.id);
                                if state.tap_opens(item.id, now) {
                                    actions.push(WatchlistAction::Open(item.clone()));
                                }
                            }
                        } else if response.clicked() && !more.clicked() {
                            state.select_entry(item.id);
                            actions.push(WatchlistAction::Open(item.clone()));
                        }
                        popup.show(|ui| instrument_menu(ui, state, input, list, item, actions));
                        let width = menu_width(ui, &response);
                        kit::context_popup(&response)
                            .width(width)
                            .show(|ui| instrument_menu(ui, state, input, list, item, actions));
                        response
                    }
                    Row::EmptySection { .. } => rows::empty_section_row(ui),
                };
                previous_symbol_unlit = symbol_unlit;
                rects.push(response.rect);

                if row.entry_id().is_some() {
                    if response.drag_started() {
                        drag_started = Some(index);
                    }
                    if response.drag_stopped() {
                        drop_requested = true;
                    }
                }
            }
        });

    if let Some(index) = drag_started {
        state.drag = Some(Drag {
            index,
            destination: None,
        });
    }
    // A finger's drag drops where it lifts: there is no drag response for it to stop.
    if state.touch && state.drag.is_some() && !ui.input(|input| input.pointer.any_down()) {
        drop_requested = true;
    }
    if let Some(drag) = &mut state.drag {
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let destination = pointer
            .map(|pointer| insertion_index(&rects, pointer.y))
            .or(drag.destination);
        drag.destination = destination;
        if let Some(destination) = destination {
            paint_insertion_line(ui, &rects, destination);
        }
        if drop_requested {
            if let Some(destination) = destination {
                let source = drag.index;
                let dragged_is_symbol = matches!(rows.get(source), Some(Row::Instrument { .. }));
                if derived_order && dragged_is_symbol {
                    if let Some(mv) =
                        watchlist::layout::resolve_section_move(rows, &[source], destination)
                    {
                        actions.push(WatchlistAction::MoveToSectionByDrop { list: list.id, mv });
                    }
                } else if let Some(mv) =
                    watchlist::layout::resolve_move(rows, &[source], destination)
                {
                    actions.push(WatchlistAction::Move { list: list.id, mv });
                }
            }
            drop_done = true;
        }
    }
    if drop_done {
        state.drag = None;
    }
    // Only a row the person picked and that is drawn can be opened or removed from the keyboard,
    // and not on the frame the filter box lets go of focus (its Enter confirms the filter, not a
    // row).
    if keys_reach(ui)
        && state.keys_armed
        && !state.filter_blurred
        && let Some(item) = state.selected_entry.and_then(|id| {
            rows.iter().find_map(|row| match row {
                Row::Instrument { item, .. } if item.id == id => Some(item),
                _ => None,
            })
        })
    {
        if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
            actions.push(WatchlistAction::Open(item.clone()));
        }
        if ui.input(|input| {
            input.key_pressed(egui::Key::Delete) || input.key_pressed(egui::Key::Backspace)
        }) {
            actions.push(WatchlistAction::RemoveEntry {
                list: list.id,
                entry: item.id,
            });
            state.selected_entry = None;
        }
    }
}

/// The row boundary the pointer is nearest to: before the first row whose middle is
/// below it, or the end.
pub(super) fn insertion_index(rects: &[Rect], pointer_y: f32) -> usize {
    rects
        .iter()
        .position(|rect| rect.center().y > pointer_y)
        .unwrap_or(rects.len())
}

fn paint_insertion_line(ui: &egui::Ui, rects: &[Rect], destination: usize) {
    let Some(first) = rects.first() else {
        return;
    };
    let y = match rects.get(destination) {
        Some(rect) => rect.top(),
        None => rects.last().map_or(first.top(), |rect| rect.bottom()),
    };
    let painter = ui.painter();
    let (left, right) = (first.left() + LEADING_INSET, first.right() - TRAILING_INSET);
    painter.line_segment(
        [Pos2::new(left, y), Pos2::new(right, y)],
        Stroke::new(2.0, theme::ACCENT),
    );
    painter.circle_filled(Pos2::new(left, y), 3.0, theme::ACCENT);
}

fn empty_state(
    ui: &mut egui::Ui,
    state: &mut WatchlistSidebarState,
    list: &Watchlist,
    actions: &mut Vec<WatchlistAction>,
) {
    if state.filter.is_active() {
        centered_message(
            ui,
            Icon::Magnifier,
            tr!("No Matches"),
            &tr!("Nothing in {name} matches this filter.", name = list.name),
        );
        ui.vertical_centered(|ui| {
            if ui.button(tr!("Clear Filter")).clicked() {
                state.clear_filter();
            }
        });
    } else {
        centered_message(
            ui,
            Icon::Star,
            tr!("No Symbols"),
            tr!("Add a stock, crypto, or prediction-market item to follow it here."),
        );
        ui.vertical_centered(|ui| {
            if ui.button(tr!("Add Symbol")).clicked() {
                actions.push(WatchlistAction::AddSymbol {
                    list: Some(list.id),
                });
            }
        });
    }
}

/// The handle a picked row is dragged by on a touch screen: three short lines, brighter while
/// held.
fn paint_handle(ui: &egui::Ui, rect: Rect, held: bool) {
    let color = if held {
        theme::text_primary()
    } else {
        theme::text_secondary()
    };
    let center = rect.center();
    for step in [-5.0, 0.0, 5.0] {
        ui.painter().hline(
            (center.x - 7.0)..=(center.x + 7.0),
            center.y + step,
            egui::Stroke::new(1.5, color),
        );
    }
}

/// A finger on a picked-up row: resting on it lifts it to be dragged (returns its index), and
/// sliding it left shows the red band that removes it once the finger lets go far enough.
fn touch_gestures(
    ui: &egui::Ui,
    state: &mut WatchlistSidebarState,
    response: &egui::Response,
    id: EntryId,
    index: usize,
) -> Option<usize> {
    if !response.is_pointer_button_down_on() || state.drag.is_some() {
        return None;
    }
    let (origin, now, pressed_at, at) = ui.input(|input| {
        (
            input.pointer.press_origin(),
            input.time,
            input.pointer.press_start_time(),
            input.pointer.latest_pos(),
        )
    });
    let (Some(origin), Some(at)) = (origin, at) else {
        return None;
    };
    let moved = at - origin;
    let sliding = state.swipe.is_some_and(|(row, _)| row == id);
    if sliding || (moved.x < -REST_SLOP && moved.x.abs() > 1.5 * moved.y.abs()) {
        let offset = moved.x.min(0.0);
        state.swipe = Some((id, offset));
        paint_swipe(ui, response.rect, offset);
        ui.ctx().request_repaint();
        return None;
    }
    if moved.length() <= REST_SLOP {
        // Keep the clock running while the finger rests, so the lift happens without moving.
        ui.ctx().request_repaint();
        if pressed_at.is_some_and(|start| now - start >= LONG_PRESS_SECONDS) {
            return Some(index);
        }
    }
    None
}

/// The red band a row slid left uncovers, with what letting go would do.
fn paint_swipe(ui: &egui::Ui, row: Rect, offset: f32) {
    let band = Rect::from_min_max(Pos2::new(row.right() + offset, row.top()), row.max);
    if band.width() <= 0.0 {
        return;
    }
    let removes = -offset >= row.width() * SWIPE_REMOVES;
    let painter = ui.painter().with_clip_rect(row);
    painter.rect_filled(
        band,
        0.0,
        if removes {
            theme::DOWN
        } else {
            theme::DOWN.gamma_multiply(0.6)
        },
    );
    painter.text(
        Pos2::new(band.right() - 16.0, band.center().y),
        egui::Align2::RIGHT_CENTER,
        tr!("Remove"),
        egui::FontId::proportional(14.0),
        egui::Color32::WHITE,
    );
}
