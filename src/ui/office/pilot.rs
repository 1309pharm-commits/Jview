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
        ui.label(kit::text(
            format!(
                "{}  ·  관찰 {}종목",
                screen.headline.split(" · ").next().unwrap_or_default(),
                focus.len()
            ),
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
                for row in focus.iter().filter(|x| x.ticker.contains(&filter)) {
                    count += 1;
                    ui.separator();
                    let instrument = office::futures_instrument(&row.ticker);
                    let format = PriceFormat::quoted(instrument.source, &instrument.symbol);
                    ui.horizontal_wrapped(|ui| {
                        if kit::push_button(ui, None, &row.ticker, true).clicked() {
                            actions.push(OfficeAction::Open(instrument));
                        }
                        let sign = match row.mode.as_str() {
                            "up" => "상승",
                            "down" => "하락",
                            "pull" => "눌림",
                            _ => "혼조",
                        };
                        ui.label(kit::text(
                            format!(
                                "{}  ·  강도 {}  ·  {}  ·  RSI 15m {}",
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
                    ui.label(format!(
                        "표시할 종목 없음  ·  검색 대상 {}종목",
                        focus.len()
                    ));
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
