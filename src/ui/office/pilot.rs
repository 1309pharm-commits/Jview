//! Read-only desk. Quotes and signals carry the time of their source bars.
use super::*;
use crate::model::office::pilot::Screen;
pub(super) fn show(ui: &mut Ui, screen: &Screen, actions: &mut Vec<OfficeAction>) {
    ui.add_space(GAP);
    kit::card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let mut focus: Vec<_> = screen
            .rows
            .iter()
            .filter(|r| r.score.is_some() && r.zones.iter().any(|z| z.low <= r.price))
            .collect();
        focus.sort_by(|a, b| {
            b.score
                .unwrap_or_default()
                .total_cmp(&a.score.unwrap_or_default())
                .then_with(|| a.ticker.cmp(&b.ticker))
        });
        focus.truncate(7);
        ui.horizontal_wrapped(|ui| {
            ui.label(kit::text(
                format!("미국 주도주  ·  {}종목", focus.len()),
                size::HEADLINE,
                SEMIBOLD,
                theme::text_primary(),
            ));
            ui.label(kit::text(
                format!("4H  ·  {}   /   지지 존까지 거리", kst(screen.as_of)),
                size::CALLOUT,
                REGULAR,
                theme::text_secondary(),
            ));
        });
        ui.add_space(6.0);
        let metric = |x: Option<f64>| x.map_or_else(|| "—".to_owned(), |v| format!("{v:.1}"));
        let description = |row: &office::pilot::Equity| {
            let mode = match row.mode.as_str() {
                "up" => "상승",
                "down" => "하락",
                "pull" => "눌림",
                _ => "혼조",
            };
            format!(
                "{mode}   ·   강도 {}   ·   15분 RSI {}",
                metric(row.score),
                metric(row.rsi)
            )
        };
        // Keep all tickers one click away. The parent page owns scrolling.
        let wide = ui.available_width() >= 1140.0;
        ui.horizontal_wrapped(|ui| {
            for (idx, row) in focus.iter().enumerate() {
                let gap = row
                    .zones
                    .iter()
                    .filter(|z| z.low <= row.price)
                    .map(|z| z.distance(row.price) * 100.0)
                    .min_by(f64::total_cmp)
                    .unwrap_or_default();
                let proximity = if gap == 0.0 {
                    "존 안".to_owned()
                } else {
                    format!("−{gap:.1}%")
                };
                let title = if wide {
                    format!("{}   {}   {proximity}", idx + 1, row.ticker)
                } else {
                    format!("{}   {}", idx + 1, row.ticker)
                };
                if kit::push_button(ui, None, &title, true)
                    .on_hover_text(format!("{}   ·   지지 {proximity}", description(row)))
                    .clicked()
                {
                    actions.push(OfficeAction::Open(office::futures_instrument(&row.ticker)));
                }
            }
        });
        ui.add_space(6.0);
        ui.collapsing("강도 · RSI · 지지 존", |ui| {
            for row in &focus {
                ui.separator();
                let instrument = office::futures_instrument(&row.ticker);
                let format = PriceFormat::quoted(instrument.source, &instrument.symbol);
                ui.horizontal_wrapped(|ui| {
                    if kit::push_button(ui, None, &row.ticker, true).clicked() {
                        actions.push(OfficeAction::Open(instrument));
                    }
                    ui.label(format!(
                        "{}   ·   {}",
                        format.format(row.price),
                        description(row)
                    ));
                });
                for (zone, note) in row.zones.iter().zip(&row.notes) {
                    let distance = (row.price.clamp(zone.low, zone.high) / row.price - 1.0) * 100.0;
                    ui.label(format!(
                        "{}   {} – {}   ({distance:+.2}%)   ·   {}",
                        zone.grade.as_deref().unwrap_or(""),
                        format.format(zone.low),
                        format.format(zone.high),
                        note
                    ));
                }
            }
        });
        if !screen.review.is_empty() {
            ui.collapsing("AI 브리핑", |ui| {
                for line in &screen.review {
                    ui.label(line);
                }
            });
        }
        ui.collapsing("시장 요약 · 매크로 · 일정", |ui| {
            ui.label(&screen.headline);
            if !screen.brief.is_empty() {
                ui.label(&screen.brief);
            }
            for line in screen.events.iter().chain(&screen.facts) {
                ui.label(line);
            }
        });
    });
    ui.add_space(GAP);
}

#[cfg(windows)]
pub(super) fn weather(ui: &mut Ui, bulletin: &feed::desktop::Bulletin, now: i64, failed: bool) {
    kit::card_frame(false).show(ui,|ui|{
        ui.set_width(ui.available_width());
        let current=bulletin.weekly.as_deref().filter(|w| w.at<=now && w.at>now-604_800_000);
        ui.horizontal_wrapped(|ui|{
            ui.label(kit::text("현장기상대",size::HEADLINE,SEMIBOLD,theme::text_primary()));
            let caption=if let Some(w)=current {
                format!("WX-2  ·  {} 기준 주  ·  {}", w.week, if w.issued {"PC 발행본"}else{"PC 재계산"})
            }else{"WX-2  ·  주간  ·  SPY / QQQ / EWY / BTC / ETH".to_owned()};
            ui.label(kit::text(caption,size::CALLOUT,REGULAR,theme::text_secondary()));
        });
        ui.add_space(4.0);
        if let Some(w)=current {
            ui.label(&w.summary);
            ui.label(kit::text(&w.situation,size::CALLOUT,REGULAR,theme::text_secondary()));
            ui.collapsing("종목별 주간 판정",|ui|{
                for line in &w.assets {ui.label(line);}
                if !w.issued {ui.label("현재 공개 자료로 다시 계산한 결과입니다. 당시 발행본과 차이가 있을 수 있습니다.");}
            });
        }else if failed{
            ui.label("계산기가 시작되지 않았습니다. 상단 오류를 확인한 뒤 Retry를 눌러 주세요.");
        }else if bulletin.retry>now{
            ui.label(format!("이번 주 자료 확인 지연 · {} 재시도",kst(bulletin.retry)));
        }else{
            ui.label("이번 주 발행본을 확인하고 있습니다. 발행본이 없으면 공개 자료로 계산합니다.");
        }
    });
}
