//! The Labor Office's zones on a chart of one of its futures: a translucent band per zone, green
//! for LONG and red for SHORT, from the bar its structure was confirmed on to the plot's right
//! edge. The office computes them (`model::office`); nothing here recomputes a zone, and they are
//! not drawings: nothing the person draws or saves touches them.
//!
//! A zone is a price band, so it stands at the same prices on every timeframe; only where it
//! starts moves to the bar of that timeframe holding its confirmation. v2's border is solid, v1's
//! dashed; a zone both engines found at nearly the same place has a heavy border.

use super::*;
use crate::model::office::{self, Agreement, ChartLayer, Engine, Side, Zone};
use crate::service::office as feed;

/// The band's fill, about 85 % transparent, under the bars.
const FILL_ALPHA: u8 = 38;
const BORDER_ALPHA: u8 = 150;
const LABEL_SIZE: f32 = 10.5;
const LABEL_PAD: f32 = 4.0;

/// What a frame needs to place a zone in time.
pub(super) struct ZoneFrame<'a> {
    pub plot: Rect,
    pub bars: &'a [Kline],
    /// The first bar shown, an index into `bars`.
    pub start: usize,
    /// A bar's centre, counted from the first bar shown.
    pub x_for_index: &'a dyn Fn(i64) -> f32,
    pub slot_width: f32,
    pub scale: &'a PriceScale,
}

impl ChartCard {
    /// Paints the office's zones for `symbol` on `source`, if the chart is one of its futures and
    /// a current dashboard has some. In a replay, whatever bar it has reached, a note says why
    /// there are none; the zones come back when the replay ends.
    pub(super) fn paint_office_zones(
        &self,
        painter: &egui::Painter,
        frame: &ZoneFrame,
        symbol: &str,
        source: DataSource,
        replay_active: bool,
    ) {
        if source != DataSource::Binance {
            return;
        }
        let Some(snapshot) = feed::current(crate::clock::now_ms()) else {
            return;
        };
        let layer = if office::symbol_for_chart(source, symbol).is_some() {
            office::chart_layer(&snapshot, source, symbol, replay_active, feed::shows)
        } else if let Some(row) = snapshot
            .screen
            .as_ref()
            .filter(|s| s.fresh(crate::clock::now_ms()))
            .and_then(|s| s.chart(source, symbol))
        {
            if replay_active {
                ChartLayer::HiddenInReplay
            } else if feed::shows(Engine::V2) {
                ChartLayer::Zones(row.zones.iter().collect())
            } else {
                ChartLayer::Nothing
            }
        } else {
            return;
        };
        match layer {
            ChartLayer::Nothing => {}
            ChartLayer::HiddenInReplay => {
                let area = self.below_header(frame.plot);
                painter.text(
                    area.left_bottom() + egui::vec2(LABEL_PAD * 2.0, -LABEL_PAD * 2.0),
                    egui::Align2::LEFT_BOTTOM,
                    tr!("Office zones are hidden during a replay"),
                    egui::FontId::proportional(LABEL_SIZE),
                    theme::text_secondary(),
                );
            }
            ChartLayer::Zones(zones) => {
                let clipped = painter.with_clip_rect(frame.plot);
                let mut labels = Vec::new();
                for zone in zones {
                    self.paint_zone(&clipped, frame, zone, &mut labels);
                }
            }
        }
    }

    /// Paints one band and its label. `labels` holds where the labels painted so far stand: two
    /// zones at nearly the same price would write over each other, so a label that would meet one
    /// moves down below it.
    fn paint_zone(
        &self,
        painter: &egui::Painter,
        frame: &ZoneFrame,
        zone: &Zone,
        labels: &mut Vec<Rect>,
    ) {
        let [r, g, b] = match zone.side {
            Side::Long => self.appearance.bullish,
            Side::Short => self.appearance.bearish,
        };
        let (top, bottom) = {
            let (a, b) = (frame.scale.y(zone.high), frame.scale.y(zone.low));
            (a.min(b), a.max(b))
        };
        let left = zone_left(
            frame.plot,
            frame.bars,
            frame.start,
            frame.x_for_index,
            frame.slot_width,
            zone.confirmed_at,
        );
        let band = Rect::from_min_max(
            egui::pos2(left, top),
            egui::pos2(frame.plot.right(), bottom.max(top + 1.0)),
        );
        if !band.intersects(frame.plot) {
            return;
        }
        painter.rect_filled(
            band,
            0.0,
            Color32::from_rgba_unmultiplied(r, g, b, FILL_ALPHA),
        );
        let common = zone.agreement == Some(Agreement::Same);
        let border = Stroke::new(
            if common { 2.0 } else { 1.0 },
            Color32::from_rgba_unmultiplied(r, g, b, if common { 255 } else { BORDER_ALPHA }),
        );
        let corners = [
            band.left_top(),
            band.right_top(),
            band.right_bottom(),
            band.left_bottom(),
            band.left_top(),
        ];
        if zone.engine == Engine::V1 && !common {
            painter.extend(egui::Shape::dashed_line(&corners, border, 5.0, 3.0));
        } else {
            painter.add(egui::Shape::line(corners.to_vec(), border));
        }
        let format = self.price_format();
        let mut label = zone_label(zone, &format.format(zone.low), &format.format(zone.high));
        if let Some(first) = zone.pay.as_ref().and_then(|v| v.first()) {
            label.push_str(&format!("  ·  TP1 {}", first.label()));
        }
        let font = egui::FontId::proportional(LABEL_SIZE);
        let colour = Color32::from_rgb(r, g, b);
        let galley = painter.layout_no_wrap(label, font, colour);
        // Inside the band at its right when it is tall enough, else just above it.
        let mut pos = if band.height() >= galley.size().y + LABEL_PAD {
            egui::pos2(
                band.right() - galley.size().x - LABEL_PAD,
                band.top() + LABEL_PAD / 2.0,
            )
        } else {
            egui::pos2(
                band.right() - galley.size().x - LABEL_PAD,
                band.top() - galley.size().y - 1.0,
            )
        };
        let mut place = Rect::from_min_size(pos, galley.size());
        while let Some(taken) = labels.iter().find(|taken| taken.intersects(place)) {
            pos.y = taken.bottom() + 1.0;
            place = Rect::from_min_size(pos, galley.size());
        }
        labels.push(place);
        painter.galley(pos, galley, colour);
    }
}

/// Where a zone's band starts: the bar holding its confirmation, or the plot's left edge when
/// that bar is panned off to the left or older than the loaded history.
fn zone_left(
    plot: Rect,
    bars: &[Kline],
    start: usize,
    x_for_index: &dyn Fn(i64) -> f32,
    slot_width: f32,
    confirmed_at: Option<i64>,
) -> f32 {
    let Some(at) = confirmed_at else {
        return plot.left();
    };
    let index = bars
        .partition_point(|bar| bar.open_time <= at)
        .saturating_sub(1);
    if index <= start {
        return plot.left();
    }
    let x = x_for_index(index as i64 - start as i64) - slot_width / 2.0;
    x.clamp(plot.left(), plot.right())
}

/// `v2 LONG B · 76,018–76,522`, with `common` when both engines found it.
fn zone_label(zone: &Zone, low: &str, high: &str) -> String {
    let grade = zone.grade.as_deref().unwrap_or("–");
    if zone.id.starts_with("screen:") {
        return format!("GTS 4H · {grade} · {low} – {high}");
    }
    match zone.agreement {
        Some(Agreement::Same) => tr!(
            "{engine} {side} {grade} · {low}–{high} · common",
            engine = zone.engine.label(),
            side = zone.side.label(),
            grade = grade,
            low = low,
            high = high
        ),
        _ => tr!(
            "{engine} {side} {grade} · {low}–{high}",
            engine = zone.engine.label(),
            side = zone.side.label(),
            grade = grade,
            low = low,
            high = high
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-04 16:00 UTC: the structure ETH's second v2 long zone stands on was confirmed.
    const CONFIRMED: i64 = 1_793_808_000_000;
    const MINUTE: i64 = 60_000;

    fn bars(period: i64, count: i64, first: i64) -> Vec<Kline> {
        (0..count)
            .map(|index| {
                let open_time = first + index * period;
                Kline {
                    open_time,
                    open: 1.0,
                    high: 1.0,
                    low: 1.0,
                    close: 1.0,
                    volume: 0.0,
                    close_time: open_time + period - 1,
                }
            })
            .collect()
    }

    /// The band starts at the left edge of the bar holding the confirmation, on every timeframe.
    #[test]
    fn the_band_starts_at_the_bar_holding_the_confirmation_on_every_timeframe() {
        let plot = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(10_000.0, 500.0));
        let slot = 4.0;
        for minutes in [5, 15, 60, 240] {
            let period = minutes * MINUTE;
            // Two days of bars before the confirmation, one after; the 4H bar holding 16:00 opens
            // at 16:00, the others at the confirmation or just before it.
            let first = CONFIRMED - 48 * 60 * MINUTE;
            let all = bars(period, (72 * 60 * MINUTE) / period, first);
            let x_for_index = |index: i64| index as f32 * slot + slot / 2.0;
            let left = zone_left(plot, &all, 0, &x_for_index, slot, Some(CONFIRMED));
            let holding = all
                .iter()
                .position(|bar| bar.open_time <= CONFIRMED && CONFIRMED <= bar.close_time)
                .unwrap();
            assert_eq!(left, holding as f32 * slot, "{minutes}m");
            assert!(all[holding].open_time <= CONFIRMED);
        }
    }

    #[test]
    fn a_band_older_than_the_bars_shown_starts_at_the_plots_left_edge() {
        let plot = Rect::from_min_max(egui::pos2(10.0, 0.0), egui::pos2(1_000.0, 500.0));
        let all = bars(60 * MINUTE, 100, CONFIRMED + 60 * MINUTE);
        let x_for_index = |index: i64| 10.0 + index as f32 * 4.0;
        assert_eq!(
            zone_left(plot, &all, 0, &x_for_index, 4.0, Some(CONFIRMED)),
            10.0
        );
        // Panned so the confirmation bar is off to the left.
        let all = bars(60 * MINUTE, 100, CONFIRMED - 10 * 60 * MINUTE);
        assert_eq!(
            zone_left(plot, &all, 50, &x_for_index, 4.0, Some(CONFIRMED)),
            10.0
        );
        assert_eq!(zone_left(plot, &all, 0, &x_for_index, 4.0, None), 10.0);
    }
}
