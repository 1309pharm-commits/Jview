use super::*;
use crate::model::office::etf::{Closes, estimate, positive};

#[derive(Default)]
pub(super) struct Converter {
    second: bool,
    forms: [Pair; 2],
}
#[derive(Default)]
struct Pair {
    manual: bool,
    prices: [String; 2],
    reverse: bool,
    targets: [[String; 2]; 2],
}
fn number(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|x| positive(*x))
}
fn field(ui: &mut Ui, s: &mut String, hint: &str) {
    ui.add(
        egui::TextEdit::singleline(s)
            .hint_text(hint)
            .desired_width(110.0)
            .char_limit(16),
    );
}
impl Converter {
    pub(super) fn show(&mut self, ui: &mut Ui, quotes: Option<&Closes>, now: i64) {
        kit::card_frame(false).show(ui,|ui|{
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui|{
                ui.label(kit::text("ETF Converter",size::HEADLINE,SEMIBOLD,theme::text_primary()));
                let id=ui.scope_id().with("etf-pair");
                kit::segmented(ui,id,&[(false,"QQQ ↔ TQQQ"),(true,"SOXX ↔ SOXL")],&mut self.second);
            });
            let names=if self.second{["SOXX","SOXL"]}else{["QQQ","TQQQ"]};
            let form=&mut self.forms[self.second as usize];
            let automatic=quotes.and_then(|q|q.pair(self.second,now).map(|p|(&q.day,p)));
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui|{
                let _=kit::switch(ui,&mut form.manual,"Manual");
                ui.label("Manual prices");
                if !form.manual{
                    if let Some((day,[a,b]))=automatic{
                        ui.label(format!("US close · {day}   {} ${a:.2}    {} ${b:.2}",names[0],names[1]));
                    }else{
                        ui.label("동일 거래일의 종가를 확인할 수 없으면 두 기준가를 Manual하세요.");
                    }
                }
            });
            let pair=if form.manual{
                ui.horizontal_wrapped(|ui|{
                    for (name,price) in names.iter().zip(&mut form.prices){
                        ui.label(*name);field(ui,price,"Close");
                    }
                });
                number(&form.prices[0]).zip(number(&form.prices[1])).map(|(a,b)|[a,b])
            }else{automatic.map(|(_,p)|p)};
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui|{
                if kit::push_button(ui,None,"Reverse",true).clicked(){form.reverse=!form.reverse;}
                let dir=usize::from(form.reverse);
                ui.label(format!("{} → {}",names[dir],names[1-dir]));
                let values=&mut form.targets[dir];
                field(ui,&mut values[0],"Target / Low");
                field(ui,&mut values[1],"High (optional)");
                if kit::push_button(ui,None,"Clear",true).clicked(){*values=Default::default();}
                if values.iter().all(|v|v.trim().is_empty()){return}
                let Some(pair)=pair else{ui.label("두 기준가가 필요합니다.");return};
                let zone=!values[1].trim().is_empty();
                let Some(lo)=number(&values[0]) else{ui.label("목표가나 하단을 확인하세요.");return};
                let Some(hi)=(if zone{number(&values[1])}else{Some(lo)}).filter(|v|*v>=lo)
                    else{ui.label("상단은 하단 이상이어야 합니다.");return};
                let Some((from,to))=estimate(pair,form.reverse,lo).zip(estimate(pair,form.reverse,hi))
                    else{ui.label("일일 3배 추정 범위를 벗어났습니다.");return};
                let text=if zone{format!("${from:.2} – ${to:.2}")}else{format!("${from:.2}")};
                ui.label(kit::text(format!("{} estimate  {text}",names[1-dir]),size::HEADLINE,SEMIBOLD,theme::text_primary()));
            });
            ui.label(kit::text("미국 현물 ETF의 같은 거래일 기준 추정치입니다. 선물 가격, 여러 날의 복리와 추적 오차는 반영하지 않습니다.",size::CALLOUT,REGULAR,theme::text_secondary()));
        });
    }
}
