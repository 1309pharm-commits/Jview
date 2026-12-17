//! Read-only desk. Quotes and signals carry the time of their source bars.
use super::*;
use crate::model::office::pilot::Screen;
pub(super) fn show(ui: &mut Ui, screen: &Screen, actions: &mut Vec<OfficeAction>, local: bool) {
    insight(ui, screen, true, local);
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
                format!("US Leaders  ·  {}", focus.len()),
                size::HEADLINE,
                SEMIBOLD,
                theme::text_primary(),
            ));
            ui.label(kit::text(
                "4H  /  Select a ticker to open its chart",
                size::CALLOUT,
                REGULAR,
                theme::text_secondary(),
            ));
        });
        if focus.is_empty() {
            ui.label("No qualifying support zones.");
            return;
        }
        ui.add_space(6.0);
        let wide = ui.available_width() >= 760.;
        let medium = ui.available_width() >= 490.;
        let metric = |x: Option<f64>| x.map_or_else(|| "—".to_owned(), |v| format!("{v:.1}"));
        let mode = |r: &office::pilot::Equity| match r.mode.as_str() {
            "up" => "Up",
            "down" => "Down",
            "pull" => "Pullback",
            _ => "Mixed",
        };
        egui::Grid::new("office_ranked")
            .spacing([if wide { 22. } else { 9. }, 7.])
            .min_col_width(10.)
            .striped(true)
            .show(ui, |ui| {
                for (text, visible) in [
                    ("#", true),
                    ("Ticker", true),
                    ("Trend", true),
                    ("Score", true),
                    ("Price", medium),
                    ("RSI 15m", medium),
                    ("Support", wide),
                    ("Gap", true),
                ] {
                    if visible {
                        ui.label(kit::text(
                            text,
                            size::CALLOUT,
                            MEDIUM,
                            theme::text_secondary(),
                        ));
                    }
                }
                ui.end_row();
                for (idx, row) in focus.iter().enumerate() {
                    let Some(zone) = row
                        .zones
                        .iter()
                        .filter(|z| z.low <= row.price)
                        .min_by(|a, b| a.distance(row.price).total_cmp(&b.distance(row.price)))
                    else {
                        continue;
                    };
                    let instrument = office::futures_instrument(&row.ticker);
                    let fmt = PriceFormat::quoted(instrument.source, &instrument.symbol);
                    let support = format!("{} – {}", fmt.format(zone.low), fmt.format(zone.high));
                    let gap = zone.distance(row.price) * 100.;
                    ui.label((idx + 1).to_string());
                    if kit::push_button(ui, None, &row.ticker, true)
                        .on_hover_text(&support)
                        .clicked()
                    {
                        actions.push(OfficeAction::Open(instrument));
                    }
                    let color = match row.mode.as_str() {
                        "up" => kit::GREEN,
                        "down" => kit::RED,
                        _ => theme::text_secondary(),
                    };
                    ui.label(kit::text(mode(row), size::CALLOUT, MEDIUM, color));
                    ui.label(metric(row.score));
                    if medium {
                        ui.label(fmt.format(row.price));
                        ui.label(metric(row.rsi));
                    }
                    if wide {
                        ui.label(support);
                    }
                    if gap == 0. {
                        ui.label(kit::text("In zone", size::CALLOUT, SEMIBOLD, kit::GREEN));
                    } else {
                        ui.label(format!("−{gap:.1}%"));
                    }
                    ui.end_row();
                }
            });
        ui.add_space(6.);
        if !screen.plans.is_empty() {
            ui.separator();
            ui.label(kit::text(
                "GPT · Scenarios",
                size::HEADLINE,
                SEMIBOLD,
                theme::text_primary(),
            ));
            let key = ui.scope_id().with("office-scenario");
            let mut ticker = ui
                .data(|d| d.get_temp::<String>(key))
                .filter(|t| screen.plans.iter().any(|p| p.ticker == *t))
                .unwrap_or_else(|| screen.plans[0].ticker.clone());
            ui.horizontal_wrapped(|ui| {
                for row in &focus {
                    if ui
                        .selectable_label(ticker == row.ticker, &row.ticker)
                        .clicked()
                    {
                        ticker = row.ticker.clone();
                    }
                }
            });
            if let Some((plan, row)) = screen
                .plans
                .iter()
                .zip(&screen.rows)
                .find(|(p, _)| p.ticker == ticker)
            {
                let title = if let Ok(i) = usize::try_from(plan.zone_index) {
                    let z = &row.zones[i];
                    let inst = office::futures_instrument(&row.ticker);
                    let fmt = PriceFormat::quoted(inst.source, &inst.symbol);
                    format!(
                        "{}   ·   {}   ·   {} – {}",
                        row.ticker,
                        plan.style,
                        fmt.format(z.low),
                        fmt.format(z.high)
                    )
                } else {
                    format!("{}   ·   Wait", row.ticker)
                };
                ui.label(kit::text(
                    title,
                    size::BODY,
                    SEMIBOLD,
                    theme::text_primary(),
                ));
                ui.label(&plan.reason);
                ui.label(format!("Confirm   ·   {}", plan.confirm));
                ui.label(format!("Invalid if   ·   {}", plan.cancel));
            }
            ui.data_mut(|d| d.insert_temp(key, ticker));
            ui.add_space(6.);
        }
        ui.collapsing("All zones & signals", |ui| {
            for row in &focus {
                ui.separator();
                let instrument = office::futures_instrument(&row.ticker);
                let format = PriceFormat::quoted(instrument.source, &instrument.symbol);
                ui.label(format!(
                    "{}   {}   ·   {}   ·   RSI 15m  {}",
                    row.ticker,
                    format.format(row.price),
                    mode(row),
                    metric(row.rsi)
                ));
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
    });
    ui.add_space(GAP);
}

fn insight(ui: &mut Ui, screen: &Screen, leaders: bool, local: bool) {
    let d = screen.digest.as_ref();
    let ai = |index: usize| {
        screen
            .review
            .get(index)
            .map(String::as_str)
            .filter(|x| !x.trim().is_empty())
    };
    let independent = screen.reviewer == "Independent";
    let bulletin = screen.bulletin.as_ref().filter(|_| independent || !local);
    let prior = bulletin
        .and_then(|b| b.prior.as_ref())
        .filter(|_| screen.review.is_empty());
    let lead = ai(if leaders { 3 } else { 0 })
        .or_else(|| prior.map(|a| a[if leaders { 2 } else { 0 }].as_str()));
    let source = if lead.is_some() {
        screen.reviewer
    } else if d.is_some() {
        "Rules"
    } else {
        "Snapshot"
    };
    let source = if independent {
        if prior.is_some() {
            "Independent · GPT (previous)".to_owned()
        } else if lead.is_some() {
            "Independent · GPT".to_owned()
        } else {
            format!("Independent · {source} · {}", screen.status)
        }
    } else if prior.is_some() {
        format!("Web · GPT (previous) · {}", screen.status)
    } else if lead.is_some() {
        format!("Web · {source}")
    } else if local {
        format!("PC · {source} · GPT requires web feed")
    } else {
        format!("Web · {source} · {}", screen.status)
    };
    let headline = lead
        .or_else(|| {
            d.map(|x| {
                if leaders {
                    x.leaders[0].as_str()
                } else {
                    x.market[0].as_str()
                }
            })
        })
        .unwrap_or(if leaders {
            "종목별 강도와 추세를 함께 확인하세요."
        } else {
            &screen.headline
        });
    let evidence = d
        .map(|x| if leaders { &x.leaders[1] } else { &x.market[1] })
        .unwrap_or(&screen.brief);
    let cross = if let Some(old) = prior {
        Some(old[1].as_str())
    } else if leaders {
        ai(2)
    } else {
        ai(1).or_else(|| d.map(|x| x.market[2].as_str()))
    };
    let watch = ai(4).or_else(|| prior.map(|a| a[3].as_str())).or_else(|| {
        d.map(|x| {
            if leaders {
                x.leaders[2].as_str()
            } else {
                x.market[3].as_str()
            }
        })
    });
    kit::card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(kit::text(
                if leaders {
                    "Leadership"
                } else {
                    "Market Weather"
                },
                size::HEADLINE,
                SEMIBOLD,
                theme::text_primary(),
            ));
            ui.label(kit::text(
                format!("{source}   ·   4H {}", kst(screen.as_of)),
                size::CALLOUT,
                MEDIUM,
                theme::text_secondary(),
            ));
        });
        if let Some(b) = bulletin {
            ui.label(kit::text(
                format!("{}   ·   {}", b.title, kst(b.at)),
                size::CALLOUT,
                MEDIUM,
                theme::text_secondary(),
            ));
        }
        ui.add_space(7.);
        ui.label(kit::text(
            headline,
            size::TITLE2,
            SEMIBOLD,
            theme::text_primary(),
        ));
        ui.add_space(4.);
        ui.label(kit::text(
            evidence,
            size::BODY,
            REGULAR,
            theme::text_secondary(),
        ));
        if let Some(b) = bulletin {
            for mark in &b.marks {
                ui.label(kit::text(
                    mark.as_str(),
                    size::CALLOUT,
                    REGULAR,
                    theme::text_secondary(),
                ));
            }
        }
        for (label, line) in [
            (
                if leaders && prior.is_none() {
                    "Zone review"
                } else {
                    "Cross-check"
                },
                cross,
            ),
            ("Watch", watch),
        ] {
            if let Some(text) = line {
                ui.add_space(7.);
                ui.label(kit::text(
                    label,
                    size::CALLOUT,
                    SEMIBOLD,
                    if label == "Watch" {
                        kit::ORANGE
                    } else {
                        theme::text_secondary()
                    },
                ));
                ui.label(kit::text(text, size::BODY, REGULAR, theme::text_primary()));
            }
        }
    });
    ui.add_space(GAP);
}
pub(super) fn regime(ui: &mut Ui, screen: &Screen, local: bool) {
    if let Some((heading, details)) = screen.weekly.split_first() {
        ui.label(heading);
        if let Some((summary, rows)) = details.split_first() {
            ui.label(summary);
            ui.collapsing("Weekly outlook", |ui| {
                for line in rows {
                    ui.label(line);
                }
            });
        }
        ui.add_space(GAP);
    } else if !local {
        ui.label("WX-2 · No weekly issue in this feed");
    }
    insight(ui, screen, false, local);
    if let Some(desk) = &screen.outlook {
        ui.label(kit::text(
            "Four markets  ·  Binance USDⓈ-M  ·  4H close",
            size::HEADLINE,
            SEMIBOLD,
            theme::text_primary(),
        ));
        let columns = if ui.available_width() >= 760. { 2 } else { 1 };
        for pair in desk.rows.chunks(columns) {
            ui.columns(columns, |cols| {
                for (card, row) in cols.iter_mut().zip(pair) {
                    kit::card_frame(false).show(card, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(kit::text(
                            format!("{}   ·   {}   /   {}", row.s, row.stance, row.source),
                            size::HEADLINE,
                            SEMIBOLD,
                            theme::text_primary(),
                        ));
                        ui.label(kit::text(
                            row.basis.as_str(),
                            size::CALLOUT,
                            MEDIUM,
                            theme::text_secondary(),
                        ));
                        if let Some(week) = screen
                            .weekly
                            .iter()
                            .find(|line| line.starts_with(&format!("{} ", row.s)))
                        {
                            let badge = week.split(" · ").next().unwrap_or(week);
                            ui.label(kit::text(
                                format!("WX-2  ·  {badge}"),
                                size::CALLOUT,
                                MEDIUM,
                                theme::text_secondary(),
                            ));
                        }
                        ui.label(kit::text(
                            row.reason.as_str(),
                            size::BODY,
                            REGULAR,
                            theme::text_primary(),
                        ));
                        if row.source != "Missing" {
                            ui.label(kit::text(
                                format!("Watch   {}", row.confirm),
                                size::BODY,
                                REGULAR,
                                theme::text_primary(),
                            ));
                            ui.label(kit::text(
                                format!("Invalidation   {}", row.cancel),
                                size::BODY,
                                REGULAR,
                                theme::text_secondary(),
                            ));
                        }
                    });
                }
            });
            ui.add_space(GAP);
        }
    }
    ui.label(kit::text(
        "Macro drivers",
        size::HEADLINE,
        SEMIBOLD,
        theme::text_primary(),
    ));
    ui.label(kit::text(
        "Change vs. previous observation  ·  Dates vary by series",
        size::CALLOUT,
        REGULAR,
        theme::text_secondary(),
    ));
    if let Some(d) = screen.digest.as_ref().filter(|d| !d.groups.is_empty()) {
        for g in &d.groups {
            ui.add_space(5.);
            kit::card_frame(false).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(kit::text(
                    &g.title,
                    size::BODY,
                    SEMIBOLD,
                    theme::text_primary(),
                ));
                ui.label(&g.summary);
                ui.push_id(&g.title, |ui| {
                    ui.collapsing("Data & sources", |ui| {
                        let wide = ui.available_width() > 520.;
                        egui::Grid::new("macro")
                            .min_col_width(10.)
                            .striped(true)
                            .spacing([12., 5.])
                            .show(ui, |ui| {
                                for [label, level, change, day, source] in &g.rows {
                                    ui.label(label);
                                    ui.label(level);
                                    ui.label(change);
                                    if wide {
                                        ui.label(day);
                                        ui.label(source);
                                    }
                                    ui.end_row();
                                    if !wide {
                                        ui.label(kit::text(
                                            day,
                                            size::CALLOUT,
                                            REGULAR,
                                            theme::text_secondary(),
                                        ));
                                        ui.label(source);
                                        ui.end_row();
                                    }
                                }
                            });
                    });
                });
            });
        }
    } else if !screen.facts.is_empty() {
        ui.collapsing("Observations & sources", |ui| {
            for fact in &screen.facts {
                ui.label(fact);
            }
        });
    } else {
        ui.label("Waiting for observations.");
    }
    ui.add_space(GAP);

    if !screen.events.is_empty() {
        ui.label(kit::text(
            "Upcoming events",
            size::HEADLINE,
            SEMIBOLD,
            theme::text_primary(),
        ));
        for event in &screen.events {
            ui.label(event);
        }
        ui.add_space(GAP);
    }
}

#[cfg(windows)]
pub(super) fn weather(ui: &mut Ui, bulletin: &feed::desktop::Bulletin, now: i64, failed: bool) {
    kit::card_frame(false).show(ui,|ui|{
        ui.set_width(ui.available_width());
        let current=bulletin.weekly.as_deref().filter(|w| w.at<=now && w.at>now-604_800_000);
        ui.horizontal_wrapped(|ui|{
            ui.label(kit::text("Weekly outlook",size::HEADLINE,SEMIBOLD,theme::text_primary()));
            let caption=if let Some(w)=current {
                format!("WX-2  ·  Week of {}  ·  {}", w.week, if w.issued {"Published"}else{"Recalculated"})
            }else{"WX-2  ·  Weekly  ·  SPY / QQQ / EWY / BTC / ETH".to_owned()};
            ui.label(kit::text(caption,size::CALLOUT,REGULAR,theme::text_secondary()));
        });
        ui.add_space(4.0);
        if let Some(w)=current {
            ui.label(&w.summary);
            ui.label(kit::text(&w.situation,size::CALLOUT,REGULAR,theme::text_secondary()));
            ui.collapsing("By asset",|ui|{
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
