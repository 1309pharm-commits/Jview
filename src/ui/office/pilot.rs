//! Read-only desk. Quotes and signals carry the time of their source bars.
use super::*;
use crate::model::office::pilot::Screen;
pub(super) fn show(
    ui: &mut Ui,
    screen: &Screen,
    query: &mut String,
    actions: &mut Vec<OfficeAction>,
) {
    ui.add_space(GAP);
    kit::card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(kit::text(
            &screen.headline,
            size::BODY,
            SEMIBOLD,
            theme::text_primary(),
        ));
        ui.label(kit::text(
            format!("4H · {}", kst(screen.as_of)),
            size::CALLOUT,
            REGULAR,
            theme::text_secondary(),
        ));
        if !screen.brief.is_empty() {
            ui.label(&screen.brief);
        }
        if !screen.facts.is_empty() {
            ui.collapsing("매크로 지표와 기준일", |ui| {
                for fact in &screen.facts {
                    ui.label(fact);
                }
            });
        }
        for event in &screen.events {
            ui.label(kit::text(
                event,
                size::CALLOUT,
                REGULAR,
                theme::text_secondary(),
            ));
        }
        ui.add_space(8.0);
        kit::search_field(
            ui,
            ui.scope_id().with("equities"),
            query,
            tr!("Search"),
            ui.available_width(),
        );
        let filter = query.trim().to_ascii_uppercase();
        let metric = |x: Option<f64>| x.map_or_else(|| "—".to_owned(), |v| format!("{v:.1}"));
        let mut count = 0;
        egui::ScrollArea::vertical()
            .id_salt("office-equity-list")
            .max_height(315.0)
            .show(ui, |ui| {
                for row in screen.rows.iter().filter(|x| x.ticker.contains(&filter)) {
                    count += 1;
                    ui.separator();
                    let instrument = office::futures_instrument(&row.ticker);
                    let format = PriceFormat::quoted(instrument.source, &instrument.symbol);
                    ui.horizontal_wrapped(|ui| {
                        if kit::push_button(ui, None, &row.ticker, true).clicked() {
                            actions.push(OfficeAction::Open(instrument));
                        }
                        let sign = match row.mode.as_str() {
                            "up" => "↗",
                            "down" => "↘",
                            "pull" => "↗ ↙",
                            _ => "↔",
                        };
                        ui.label(kit::text(
                            format!(
                                "{}  {}  ·  {}  ·  RSI 15m {}",
                                sign,
                                metric(row.score),
                                format.format(row.price),
                                metric(row.rsi)
                            ),
                            size::CALLOUT,
                            REGULAR,
                            theme::text_secondary(),
                        ));
                    });
                    for (zone, note) in row.zones.iter().zip(&row.notes) {
                        let nearest = row.price.clamp(zone.low, zone.high);
                        let distance = (nearest / row.price - 1.0) * 100.0;
                        ui.label(kit::text(
                            format!(
                                "{}  {} – {}  ({distance:+.2}%)  ·  {}",
                                zone.grade.as_deref().unwrap_or(""),
                                format.format(zone.low),
                                format.format(zone.high),
                                note
                            ),
                            size::CALLOUT,
                            REGULAR,
                            theme::text_secondary(),
                        ));
                    }
                }
                if count == 0 {
                    ui.label(format!("0 / {}", screen.rows.len()));
                }
            });
    });
    ui.add_space(GAP);
}
