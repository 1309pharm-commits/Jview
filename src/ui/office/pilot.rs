//! Read-only desk. Quotes and signals carry the time of their source bars.
use super::*;
use crate::model::office::pilot::Screen;
pub(super) fn show(
    ui: &mut Ui,
    screen: &Screen,
    actions: &mut Vec<OfficeAction>,
    local: bool,
    quote: impl Fn(&InstrumentId) -> Option<(f64, i64)>,
) {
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
        if focus.is_empty() {
            ui.label("No qualifying support zones.");
            return;
        }
        // Keep all shortlisted symbols reachable above a single dossier.
        let key = ui.scope_id().with("office-scenario");
        let mut selected = ui
            .data(|d| d.get_temp::<String>(key))
            .filter(|s| focus.iter().any(|r| r.ticker == *s))
            .unwrap_or_else(|| focus[0].ticker.clone());
        let metric = |x: Option<f64>| x.map_or_else(|| "—".to_owned(), |v| format!("{v:.1}"));
        let mode = |r: &office::pilot::Equity| match r.mode.as_str() {
            "up" => "Up",
            "down" => "Down",
            "pull" => "Pullback",
            _ => "Mixed",
        };
        title(ui,&format!("US Leaders    ·    {}      /      {}",focus.len(),tr!("Distance to support")));
        ui.add_space(8.);
        // Fit seven quotes on one row at desktop widths. Preserve the same rank order on phones.
        let cols=((ui.available_width()+6.)/135.).floor().clamp(2.,7.) as usize;
        let cols=cols.min(focus.len());
        for (line, group) in focus.chunks(cols).enumerate(){
            ui.spacing_mut().item_spacing.x=6.;ui.columns(cols,|cards|{
                for (n,(card,r)) in cards.iter_mut().zip(group).enumerate(){
                    let id=office::futures_instrument(&r.ticker);
                    let fmt=PriceFormat::quoted(id.source,&id.symbol);
                    let active=selected==r.ticker;
                    let tick=quote(&id);
                    let z=r.zones.iter().filter(|z|z.low<=r.price).max_by(|a,b|a.high.total_cmp(&b.high));
                    let tint=if active{kit::ORANGE}else{theme::text_secondary().gamma_multiply(0.30)};
                    let response=egui::Frame::new().corner_radius(7.).stroke((1.,tint))
                     .fill(if active{kit::ORANGE.gamma_multiply(0.12)}else{theme::text_secondary().gamma_multiply(0.055)})
                     .inner_margin(egui::Margin::symmetric(8,8)).show(card,|ui|{
                        ui.set_width((ui.available_width()-1.).floor());
                        ui.label(kit::text(format!("{:02}   {}",line*cols+n+1,r.ticker),size::TITLE2,SEMIBOLD,if active{ink(ui,kit::ORANGE)}else{theme::text_primary()}));
                        caption(ui,&format!("{}  ·  {}",mode(r),metric(r.score)));
                        ui.add_space(2.);
                        let value=tick.map_or_else(||tr!("No quote").to_string(),|(p,_)|fmt.format(p));
                        ui.label(kit::text(value,size::HEADLINE+2.,MEDIUM,theme::text_primary()));
                        if let (Some((price,_)),Some(z))=(tick,z){
                            ui.label(kit::text(zone_distance(price,z),size::CALLOUT,MEDIUM,ink(ui,if price<z.low{kit::RED}else{kit::GREEN})));
                        }else{caption(ui,"—");}
                    }).response;
                    let click=card.interact(response.rect,key.with(&r.ticker),egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if click.hovered()||click.has_focus(){card.painter().rect_stroke(response.rect,7.,(1.,kit::ORANGE),egui::StrokeKind::Inside);}
                    if click.clicked(){selected=r.ticker.clone();}
                }
            });
            ui.add_space(6.);
        }
        ui.add_space(4.);
        if let Some(row) = focus.iter().copied().find(|r| r.ticker == selected) {
            let inst = office::futures_instrument(&row.ticker);
            let fmt = PriceFormat::quoted(inst.source, &inst.symbol);
            let tick=quote(&inst);
            let extra = screen.context.iter().find(|c| c.ticker == selected);
            ui.horizontal_wrapped(|ui| {
                chart(ui, &selected, actions);
                if let Some(profile) = company(&selected) {
                    body(ui, profile);
                }
            });
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                if let Some((price,at))=tick{
                    ui.label(kit::text(format!("{}   {} USDT",tr!("Last price"),fmt.format(price)),size::TITLE2+3.,SEMIBOLD,theme::text_primary()));
                    caption(ui,&kst(at));
                }else{caption(ui,tr!("No quote"));}
            });
            ui.horizontal_wrapped(|ui|{
                let color=match row.mode.as_str(){"up"=>kit::GREEN,"down"=>kit::RED,_=>theme::text_secondary()};
                ui.label(kit::text(mode(row), 14., MEDIUM, color));
                caption(
                    ui,
                    &format!(
                        "Score  {}     ·     4H  {} USDT     ·     RSI 15m  {}     ·     {}",
                        metric(row.score),
                        fmt.format(row.price),
                        metric(row.rsi),kst(screen.as_of)
                    ),
                );
            });
            ui.add_space(8.);
            let plan = screen.plans.iter().find(|p| p.ticker == selected);
            let reference=plan.and_then(|x|usize::try_from(x.zone_index).ok()).and_then(|idx|row.zones.get(idx))
                .or_else(||row.zones.iter().filter(|z|z.low<=row.price).max_by(|a,b|a.high.total_cmp(&b.high)));
            let scenario = |ui: &mut Ui| {
                if let Some(plan) = plan {
                    let range = usize::try_from(plan.zone_index)
                        .ok()
                        .and_then(|i| row.zones.get(i))
                        .map(|z| format!("    ·    {} – {}", fmt.format(z.low), fmt.format(z.high)))
                        .unwrap_or_default();
                    title(
                        ui,
                        &format!("GPT · Scenarios    /    {}{}", plan.style, range),
                    );
                    ui.add_space(6.);
                    body(ui, &plan.reason);
                    condition(ui, tr!("Confirm"), &plan.confirm, kit::GREEN);
                    condition(ui, tr!("Invalid if"), &plan.cancel, kit::RED);
                } else {
                    caption(ui, tr!("No GPT scenario for this briefing."));
                }
            };
            let evidence = |ui: &mut Ui| {
                if let Some(c) = extra {
                    if let Some(f) = &c.factors {
                        title(ui, tr!("Why it ranked"));
                        caption(
                            ui,
                            &format!(
                                "{}   ·   20D {:+.1}%   ·   MA20 {:+.1}%",
                                c.cash_day, f.return20, f.ma20
                            ),
                        );
                        ui.add_space(6.);
                        body(ui,&format!("{} 항목이 가장 높고 {} 항목이 가장 낮습니다.",f.ranked[0].0,f.ranked[4].0));
                        ui.add_space(6.);
                        for (name, value) in f.ranked {
                            ui.horizontal_wrapped(|ui| {
                                let tint = if value >= 50. {
                                    kit::GREEN
                                } else {
                                    kit::ORANGE
                                };
                                let (rect, _) = ui
                                    .allocate_exact_size(egui::vec2(80., 5.), egui::Sense::hover());
                                ui.painter().rect_filled(
                                    rect,
                                    2.,
                                    theme::text_secondary().gamma_multiply(0.22),
                                );
                                ui.painter().rect_filled(
                                    egui::Rect::from_min_size(
                                        rect.min,
                                        egui::vec2(rect.width() * value as f32 / 100., 5.),
                                    ),
                                    2.,
                                    tint,
                                );
                                body(ui, &format!("{value:5.1}    {name}"));
                            });
                        }
                    }
                    if let Some(date) = &c.earnings {
                        condition(ui, tr!("Expected earnings (US)"), date, kit::ORANGE);
                    }
                }
            };
            if let Some(z)=reference{
                let hi=fmt.format(z.high);
                let lo=fmt.format(z.low);
                let gap=tick.map_or_else(||"—".to_owned(),|(price,_)|zone_distance(price,z));
                ui.add_space(8.);
                band(ui,kit::ORANGE,|ui|{
                    ui.horizontal_wrapped(|ui|{
                        title(ui,tr!("15m checklist"));
                        ui.label(kit::text(format!("{}  {} – {}    ·    {}",z.grade.as_deref().unwrap_or(""),lo,hi,gap),size::HEADLINE+2.,SEMIBOLD,ink(ui,kit::ORANGE)));
                    });
                    condition(ui,tr!("Confirm"),&format!("구간 터치 후 15분봉이 {hi} 위에서 마감하고 다음 봉 저가도 {hi} 이상인지 확인합니다."),kit::GREEN);
                    condition(ui,tr!("Invalid if"),&format!("15분봉이 {lo} 아래에서 마감하면 반등 가설을 보류합니다. GTS 존 무효 판정과는 별개입니다."),kit::RED);
                });
            }
            ui.add_space(10.);
            if extra.is_some_and(|x| x.factors.is_some() || x.earnings.is_some()){
                if ui.available_width() >= 810. {
                    ui.columns(2, |cols| {
                        band(&mut cols[0],kit::ORANGE,evidence);
                        band(&mut cols[1],kit::GREEN,scenario);
                    });
                } else {
                    band(ui,kit::GREEN,scenario);
                    ui.add_space(8.);
                    band(ui,kit::ORANGE,evidence);
                }
            }else{band(ui,kit::GREEN,scenario);}
        }
        ui.data_mut(|d| d.insert_temp(key, selected));
        ui.add_space(6.);
        ui.collapsing("All zones & signals", |ui| {
            for row in &focus {
                ui.separator();
                let instrument = office::futures_instrument(&row.ticker);
                let format = PriceFormat::quoted(instrument.source, &instrument.symbol);
                let tick=quote(&instrument);
                ui.label(format!(
                    "{}   {}   ·   {}   ·   RSI 15m  {}   ·   {}",
                    row.ticker,
                    tick.map_or_else(||"—".to_owned(),|(p,at)|format!("{}  {}",format.format(p),kst(at))),
                    mode(row),
                    metric(row.rsi),kst(screen.as_of)
                ));
                for (zone, note) in row.zones.iter().zip(&row.notes) {
                    let distance=tick.map_or_else(||"—".to_owned(),|(p,_)|zone_distance(p,zone));
                    ui.label(format!(
                        "{}   {} – {}   ({distance})   ·   {}",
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

fn zone_distance(price: f64, z: &Zone) -> String {
    if z.contains(price) {
        return "In zone".to_owned();
    }
    if price < z.low {
        return format!(
            "{}  {:+.2}%",
            tr!("Below support"),
            (price / z.low - 1.) * 100.
        );
    }
    format!("{:+.2}%", (z.high / price - 1.) * 100.)
}
fn ink(ui: &Ui, tint: Color32) -> Color32 {
    if ui.visuals().dark_mode {
        return tint;
    }
    if tint == kit::ORANGE {
        Color32::from_rgb(147, 86, 0)
    } else if tint == kit::RED {
        Color32::from_rgb(177, 36, 41)
    } else if tint == kit::GREEN {
        Color32::from_rgb(0, 111, 78)
    } else {
        tint
    }
}
fn band(ui: &mut Ui, tint: Color32, contents: impl FnOnce(&mut Ui)) {
    let rect = egui::Frame::new()
        .corner_radius(6.)
        .inner_margin(egui::Margin::symmetric(13, 12))
        .fill(theme::text_secondary().gamma_multiply(0.075))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        })
        .response
        .rect;
    ui.painter().rect_filled(
        egui::Rect::from_min_size(rect.min, egui::vec2(3., rect.height())),
        2.,
        tint,
    );
}
fn caption(ui: &mut Ui, text: &str) {
    ui.label(kit::text(
        text,
        size::CALLOUT + 1.,
        REGULAR,
        theme::text_secondary(),
    ));
}
fn body(ui: &mut Ui, text: &str) {
    ui.label(kit::text(text, 15., REGULAR, theme::text_primary()));
}
fn title(ui: &mut Ui, text: &str) {
    ui.label(kit::text(
        text,
        size::TITLE2,
        SEMIBOLD,
        theme::text_primary(),
    ));
}
fn chart(ui: &mut Ui, s: &str, actions: &mut Vec<OfficeAction>) {
    if kit::push_button(ui, None, &format!("{}  ·  {}", s, tr!("Chart")), true).clicked() {
        actions.push(OfficeAction::Open(office::futures_instrument(s)));
    }
}
pub(super) fn condition(ui: &mut Ui, label: &str, text: &str, tint: Color32) {
    ui.add_space(5.);
    ui.separator();
    ui.add_space(3.);
    let label = kit::text(label, size::HEADLINE, SEMIBOLD, ink(ui, tint));
    if ui.available_width() >= 425. {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(105.);
                ui.label(label);
            });
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                body(ui, text);
            });
        });
    } else {
        ui.label(label);
        body(ui, text);
    }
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
    let home = screen.reviewer == "Home";
    let bulletin = screen
        .bulletin
        .as_ref()
        .filter(|_| home || independent || !local);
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
    let source = if home {
        if prior.is_some() {
            "Home · GPT (previous)".to_owned()
        } else if lead.is_some() {
            "Home · GPT".to_owned()
        } else {
            format!("Home · Rules · {}", screen.status)
        }
    } else if independent {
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
    let cross = if leaders {
        None
    } else if let Some(old) = prior {
        Some(old[1].as_str())
    } else {
        ai(1).or_else(|| d.map(|x| x.market[2].as_str()))
    };
    let watch = if leaders {
        d.map(|x| x.leaders[2].as_str())
    } else {
        ai(4)
            .or_else(|| prior.map(|a| a[3].as_str()))
            .or_else(|| d.map(|x| x.market[3].as_str()))
    };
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
            caption(ui, &format!("{}    ·    {}", b.title, kst(b.at)));
        }
        ui.add_space(10.);
        band(ui, kit::GREEN, |ui| {
            let text = headline.strip_prefix("주도주 해석 · ").unwrap_or(headline);
            if let Some(i) = text.find(". ") {
                ui.label(kit::text(
                    &text[..=i],
                    size::TITLE2 + 3.,
                    SEMIBOLD,
                    theme::text_primary(),
                ));
                ui.add_space(5.);
                body(ui, &text[i + 2..]);
            } else {
                ui.label(kit::text(
                    text,
                    size::TITLE2 + 3.,
                    SEMIBOLD,
                    theme::text_primary(),
                ));
            }
            ui.add_space(4.);
            caption(ui, evidence);
            if !leaders && let Some(b) = bulletin {
                for mark in &b.marks {
                    caption(ui, mark);
                }
            }
            if let Some(text) = cross {
                condition(
                    ui,
                    "Macro",
                    text.strip_prefix("거시 위험 · ").unwrap_or(text),
                    theme::text_secondary(),
                );
            }
            if let Some(text) = watch {
                condition(
                    ui,
                    "Watch",
                    text.strip_prefix("판단 전환 조건 · ").unwrap_or(text),
                    kit::ORANGE,
                );
            }
        });
    });
    ui.add_space(GAP);
}

pub(super) fn regime(ui: &mut Ui, screen: &Screen, local: bool, actions: &mut Vec<OfficeAction>) {
    if let [heading, summary, rows @ ..] = screen.weekly.as_slice() {
        ui.horizontal_wrapped(|ui| {
            ui.label(kit::text("WX-2", size::BODY, SEMIBOLD, kit::ORANGE));
            body(ui, summary);
        });
        ui.collapsing("Weekly outlook", |ui| {
            caption(ui, heading);
            for line in rows {
                body(ui, line);
            }
        });
        ui.add_space(7.);
    } else if !local {
        caption(ui, "WX-2 · No weekly issue in this feed");
    }
    insight(ui, screen, false, local);
    if let Some(desk) = &screen.outlook {
        let columns = if ui.available_width() >= 1520. {
            4
        } else if ui.available_width() >= 760. {
            2
        } else {
            1
        };
        for pair in desk.rows.chunks(columns) {
            ui.columns(columns, |cols| {
                for (card, row) in cols.iter_mut().zip(pair) {
                    kit::card_frame(false).show(card, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            chart(ui, &row.s, actions);
                            ui.label(kit::text(
                                &row.stance,
                                size::TITLE2,
                                SEMIBOLD,
                                ink(ui, kit::ORANGE),
                            ));
                            caption(ui, &row.source);
                        });
                        ui.add_space(4.);
                        body(ui, &row.reason);
                        if row.source != "Missing" {
                            condition(ui, tr!("Confirm"), &row.confirm, kit::GREEN);
                            condition(ui, tr!("Invalid if"), &row.cancel, kit::RED);
                        }
                        ui.add_space(4.);
                        ui.separator();
                        caption(ui, &row.basis);
                        if let Some(week) = screen
                            .weekly
                            .iter()
                            .find(|line| line.starts_with(&format!("{} ", row.s)))
                        {
                            caption(
                                ui,
                                &format!("WX-2    {}", week.split(" · ").next().unwrap_or(week)),
                            );
                        }
                    });
                }
            });
            ui.add_space(GAP);
        }
    }
    if !screen.events.is_empty() {
        band(ui, kit::ORANGE, |ui| {
            title(ui, "Upcoming events");
            for event in &screen.events {
                body(ui, event);
            }
        });
        ui.add_space(GAP);
    }
    ui.collapsing("Macro drivers", |ui| {
        caption(
            ui,
            "Change vs. previous observation  ·  Dates vary by series",
        );
        if let Some(d) = &screen.digest
            && !d.groups.is_empty()
        {
            for g in &d.groups {
                ui.add_space(6.);
                title(ui, &g.title);
                body(ui, &g.summary);
                ui.push_id(&g.title, |ui| {
                    ui.collapsing("Data & sources", |ui| {
                        for [name, level, change, day, source] in &g.rows {
                            ui.horizontal_wrapped(|ui| {
                                body(ui, &format!("{name}   {level}   {change}"));
                                caption(ui, &format!("{day}  ·  {source}"));
                            });
                        }
                    });
                });
            }
        } else if screen.facts.is_empty() {
            ui.label("Waiting for observations.");
        } else {
            for fact in &screen.facts {
                ui.label(fact);
            }
        }
    });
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

// Static company descriptions from the Labor Office web glossary. Never used for ranking.
fn company(s: &str) -> Option<&'static str> {
    Some(match s {
        "INTC" => "인텔   ·   PC와 서버용 프로세서 설계 및 반도체 위탁 생산",
        "NVDA" => "엔비디아   ·   인공지능 연산용 GPU와 데이터센터 네트워크",
        "TSM" => "TSMC   ·   고객사가 설계한 반도체를 위탁 생산하는 파운드리",
        "MU" => "마이크론   ·   D램과 낸드플래시 등 메모리 반도체",
        "AVGO" => "브로드컴   ·   통신·맞춤형 반도체와 인프라 소프트웨어",
        "AMD" => "AMD   ·   서버·PC용 CPU와 GPU",
        "QCOM" => "퀄컴   ·   스마트폰 칩과 무선통신 기술 라이선스",
        "MRVL" => "마벨 테크놀로지   ·   데이터센터용 통신·저장장치 반도체",
        "ARM" => "Arm   ·   모바일·서버용 프로세서 설계 및 기술 라이선스",
        "CRDO" => "크레도   ·   데이터센터 내부의 고속 연결용 칩과 케이블",
        "AXTI" => "AXT   ·   광통신·전자소자에 쓰이는 화합물 반도체 기판",
        "ALAB" => "아스테라 랩스   ·   서버와 가속기 사이의 고속 연결 반도체",
        "TXN" => "텍사스 인스트루먼트   ·   산업·자동차용 아날로그 반도체와 임베디드 칩",
        "STM" => "ST마이크로일렉트로닉스   ·   자동차·산업용 전력 반도체와 제어칩",
        "AMAT" => "어플라이드 머티어리얼즈   ·   반도체 박막 증착 등 공정 장비",
        "ASML" => "ASML   ·   반도체 회로를 웨이퍼에 전사하는 노광 장비",
        "LRCX" => "램리서치   ·   반도체 식각·증착 장비",
        "KLAC" => "KLA   ·   반도체 불량 검사와 공정 계측 장비",
        "TER" => "테라다인   ·   반도체 자동 시험 장비와 산업용 로봇",
        "PLTR" => "팔란티어   ·   기업·정부의 데이터 통합과 의사결정 소프트웨어",
        "ORCL" => "오라클   ·   데이터베이스와 기업용 클라우드",
        "MSFT" => "마이크로소프트   ·   애저 클라우드와 업무용 소프트웨어",
        "NOW" => "서비스나우   ·   기업 내 IT 서비스와 업무 처리 자동화",
        "CRM" => "세일즈포스   ·   고객·영업 관리용 클라우드 소프트웨어",
        "ADBE" => "어도비   ·   디자인·영상 편집과 문서 소프트웨어",
        "SNOW" => "스노우플레이크   ·   클라우드 기반 데이터 저장·분석",
        "APP" => {
            "앱러빈   ·   앱 개발사와 광고주에게 광고 집행·성과 최적화 도구를 제공하고 앱 내 광고 수익화를 지원합니다."
        }
        "DDOG" => "데이터독   ·   클라우드 서비스의 성능·장애·보안 모니터링",
        "TEAM" => "아틀라시안   ·   지라 등 개발·프로젝트 협업 도구",
        "MDB" => "몽고DB   ·   문서형 데이터베이스와 클라우드 운영 서비스",
        "GTLB" => "깃랩   ·   코드 관리와 소프트웨어 빌드·배포 자동화",
        "PATH" => "유아이패스   ·   반복적인 사무 작업을 자동화하는 소프트웨어",
        "ACN" => "액센츄어   ·   기업 경영 컨설팅과 IT 시스템 구축·운영",
        "SNPS" => "시놉시스   ·   반도체 설계 자동화 도구와 설계 자산",
        "PANW" => {
            "팔로알토 네트웍스   ·   기업의 네트워크와 클라우드를 보호합니다. 방화벽 장비와 보안 구독 서비스를 판매합니다."
        }
        "NET" => "클라우드플레어   ·   웹 트래픽 보안과 콘텐츠 전송 네트워크",
        "ZS" => "지스케일러   ·   기업용 클라우드 보안과 접근 통제",
        "AKAM" => "아카마이   ·   콘텐츠 전송과 웹 보안·클라우드 서비스",
        "LITE" => "루멘텀   ·   광통신 부품과 레이저",
        "CSCO" => "시스코   ·   기업용 네트워크 장비와 보안",
        "COHR" => "코히런트   ·   광통신 부품과 산업용 레이저·소재",
        "GLW" => "코닝   ·   광섬유·광케이블과 디스플레이용 특수 유리",
        "CIEN" => "시에나   ·   통신망용 광전송 장비와 소프트웨어",
        "AAOI" => "어플라이드 옵토일렉트로닉스   ·   데이터센터·통신망용 광모듈",
        "ANET" => "아리스타 네트웍스   ·   데이터센터 네트워크 스위치와 운영 소프트웨어",
        "NOK" => "노키아   ·   이동통신 기지국과 광통신 네트워크 장비",
        "AAPL" => "애플   ·   아이폰·맥 등 소비자 기기와 디지털 서비스",
        "WDC" => "웨스턴디지털   ·   데이터센터와 PC용 하드디스크",
        "DELL" => "델 테크놀로지스   ·   기업용 서버·스토리지와 PC",
        "IBM" => "IBM   ·   기업용 하이브리드 클라우드·메인프레임과 컨설팅",
        "HPE" => "휴렛팩커드 엔터프라이즈   ·   기업용 서버·스토리지와 네트워크 장비",
        "SMCI" => "슈퍼마이크로컴퓨터   ·   데이터센터용 서버와 랙 통합 시스템",
        "FLEX" => "플렉스   ·   전자제품 위탁 설계·제조",
        "GPRO" => "고프로   ·   액션 카메라와 영상 편집 서비스",
        "CRWV" => "코어위브   ·   인공지능 학습과 추론을 위한 GPU 클라우드",
        "NBIS" => "네비우스   ·   인공지능용 클라우드 컴퓨팅 인프라",
        "IREN" => "아이렌   ·   데이터센터 운영과 인공지능 연산 인프라",
        "APLD" => "어플라이드 디지털   ·   고성능 연산용 데이터센터 개발과 임대",
        "HUT" => "헛 8   ·   전력 인프라와 데이터센터 운영",
        "CAT" => "캐터필러   ·   건설·광산 중장비와 발전용 엔진",
        "FLNC" => "플루언스 에너지   ·   전력망용 에너지 저장 시스템과 제어 소프트웨어",
        "BE" => "블룸에너지   ·   고체산화물 연료전지를 이용한 현장 발전 설비",
        "ETN" => "이튼   ·   전력 분배·보호·관리 장비",
        "GEV" => "GE 버노바   ·   발전 터빈과 전력망 장비",
        "VRT" => "버티브   ·   데이터센터 전원과 냉각 장비",
        "RKLB" => "로켓랩   ·   우주 발사 서비스와 위성 부품·제작",
        "ASTS" => "AST 스페이스모바일   ·   일반 휴대폰과 직접 연결하는 위성 통신망 개발",
        "ONDS" => "온다스   ·   자율 드론과 무인 시스템",
        "RDW" => "레드와이어   ·   우주선 부품과 항공우주 시스템",
        "HOOD" => "로빈후드   ·   개인 투자자용 주식·옵션·디지털자산 거래 서비스",
        "JPM" => "JP모건 체이스   ·   예금·대출과 투자은행·자산관리",
        "V" => "비자   ·   카드 결제를 연결하고 처리하는 글로벌 결제망",
        "BRKB" => "버크셔 해서웨이 B주   ·   보험·철도·에너지 등 사업과 지분 투자",
        "BX" => "블랙스톤   ·   사모펀드·부동산 등 대체투자 자산 운용",
        "SOFI" => "소파이   ·   온라인 대출과 예금·투자 서비스",
        "PYPL" => "페이팔   ·   온라인 결제와 송금",
        "GS" => "골드만삭스   ·   인수합병 자문·증권 거래와 자산관리",
        "BAC" => "뱅크오브아메리카   ·   소매·기업 금융과 투자은행",
        "IBKR" => "인터랙티브 브로커스   ·   글로벌 증권 거래 중개 플랫폼",
        "FRHC" => "프리덤 홀딩   ·   증권 중개와 금융 서비스",
        "NU" => "누 홀딩스   ·   중남미 디지털 금융과 신용카드·대출",
        "MSTR" => "스트래티지   ·   비트코인 보유 전략과 기업용 분석 소프트웨어",
        "CRCL" => "서클   ·   달러 연동 스테이블코인 USDC 발행과 결제 인프라",
        "COIN" => "코인베이스   ·   디지털자산 거래 중개와 수탁",
        "BMNR" => "비트마인   ·   이더리움 등 디지털자산 보유와 운용",
        "MARA" => "마라 홀딩스   ·   비트코인 채굴과 디지털 연산 인프라",
        "LLY" => "일라이 릴리   ·   당뇨·비만 등 치료제 개발과 판매",
        "NVO" => "노보 노디스크   ·   당뇨·비만 치료제 등 의약품",
        "HIMS" => "힘스앤허스   ·   비대면 진료와 소비자 대상 건강관리 서비스",
        "MRNA" => {
            "모더나   ·   메신저 RNA를 이용해 백신과 치료제를 개발하는 바이오 기업입니다. 감염병 백신을 판매합니다."
        }
        "TEM" => "템퍼스 AI   ·   유전체 검사와 임상 데이터 분석을 통한 정밀의료",
        "MRK" => "머크   ·   항암제와 백신 등 의약품",
        "UNH" => "유나이티드헬스   ·   건강보험과 의료 서비스",
        "VKTX" => "바이킹 테라퓨틱스   ·   비만 등 대사질환 치료제 연구개발",
        "MDT" => "메드트로닉   ·   심장·당뇨·수술용 의료기기",
        "ABBV" => "애브비   ·   면역질환·신경계 등 전문의약품",
        "AMGN" => "암젠   ·   바이오 의약품 개발과 판매",
        "PFE" => "화이자   ·   백신과 전문의약품",
        "JNJ" => "존슨앤드존슨   ·   의약품과 의료기기",
        "TWST" => "트위스트 바이오사이언스   ·   합성 DNA와 유전체 분석 제품",
        "XOM" => "엑슨모빌   ·   원유·가스 개발과 정유·화학",
        "EQT" => "EQT   ·   미국 천연가스 개발과 생산",
        "OXY" => "옥시덴털 페트롤리엄   ·   석유·천연가스 개발과 생산",
        "VST" => "비스트라   ·   발전소 운영과 소매 전력 판매",
        "CEG" => "콘스텔레이션 에너지   ·   원자력 등 발전소 운영과 전력 공급",
        "CCJ" => "카메코   ·   우라늄 채굴과 원전 연료 공급",
        "OKLO" => "오클로   ·   차세대 소형 원자로와 발전 사업 개발",
        "SMR" => "뉴스케일파워   ·   소형 모듈 원자로 설계",
        "USAR" => "USA 레어어스   ·   희토류 개발과 영구자석 제조 사업",
        "CRML" => "크리티컬 메탈스   ·   리튬·희토류 등 광물 자원 개발",
        "MP" => "MP 머티리얼스   ·   희토류 채굴·가공과 자석 제조",
        "AMZN" => "아마존   ·   전자상거래·물류와 AWS 클라우드",
        "BABA" => "알리바바   ·   중국 전자상거래와 클라우드",
        "HD" => "홈디포   ·   주택 수리·건축 자재 소매",
        "EBAY" => "이베이   ·   온라인 상품 거래 중개",
        "SHOP" => {
            "쇼피파이   ·   판매자가 온라인 상점을 만들고 오프라인 매장과 함께 관리하도록 돕습니다. 구독과 결제 등 판매자 서비스로 수익을 냅니다."
        }
        "PDD" => "PDD 홀딩스   ·   핀둬둬와 테무 등 전자상거래 플랫폼",
        "CVNA" => "카바나   ·   온라인 중고차 매매",
        "NKE" => "나이키   ·   스포츠 신발과 의류",
        "MELI" => "메르카도리브레   ·   중남미 전자상거래와 결제 서비스",
        "UBER" => "우버   ·   차량 호출과 배달 중개 플랫폼",
        "TSLA" => "테슬라   ·   전기차와 에너지 저장 시스템",
        "RIVN" => "리비안   ·   전기 픽업트럭·SUV와 상용차",
        "NIO" => "니오   ·   전기차와 배터리 교환 서비스",
        "WMT" => {
            "월마트   ·   대형 매장과 온라인몰에서 식료품과 생활용품을 판매합니다. 창고형 회원제 매장 샘스클럽도 운영합니다."
        }
        "COST" => "코스트코   ·   회원제 창고형 할인 매장",
        "KO" => {
            "코카콜라   ·   탄산음료와 생수 등 음료 브랜드를 보유하고, 원액과 완제품을 판매합니다. 병입 파트너가 생산과 유통을 맡기도 합니다."
        }
        "WEN" => "웬디스   ·   햄버거 중심의 외식 매장과 프랜차이즈",
        "MCD" => "맥도날드   ·   패스트푸드 매장 운영과 프랜차이즈",
        "META" => "메타 플랫폼스   ·   소셜 네트워크와 디지털 광고",
        "GOOGL" => "알파벳   ·   구글 검색·유튜브 광고와 클라우드",
        "DIS" => {
            "월트 디즈니   ·   영화·방송 콘텐츠를 만들고 디즈니플러스, 스포츠 미디어와 테마파크를 운영합니다."
        }
        "NFLX" => "넷플릭스   ·   영상 콘텐츠 제작과 스트리밍 구독·광고",
        "ZM" => "줌   ·   화상 회의와 업무 협업 도구",
        "SONY" => "소니   ·   게임·음악·영화와 이미지센서",
        "TTWO" => "테이크투 인터랙티브   ·   콘솔·PC·모바일 게임 제작과 유통",
        "RDDT" => "레딧   ·   관심사별 온라인 커뮤니티와 광고",
        "DJT" => "트럼프 미디어   ·   트루스 소셜 등 미디어 서비스",
        "AMC" => "AMC 엔터테인먼트   ·   영화관 운영",
        "RUM" => "럼블   ·   온라인 동영상 플랫폼과 클라우드 서비스",
        "DKNG" => "드래프트킹스   ·   온라인 스포츠 베팅과 게임 서비스",
        "GME" => "게임스톱   ·   게임기·게임 소프트웨어와 관련 상품 소매",
        "IONQ" => "아이온큐   ·   이온 트랩 기반 양자컴퓨터와 관련 서비스",
        _ => return None,
    })
}
