//! Volatile manual long-position estimates. Never sent to a broker or saved.
use super::*;
pub(super) struct Fills {
    prices: [String; 3],
    amounts: [String; 3],
    fee: String,
    floor: String,
}
impl Default for Fills {
    fn default() -> Self {
        Self {
            prices: Default::default(),
            amounts: ["100".into(), "200".into(), "300".into()],
            fee: "0.1".into(),
            floor: String::new(),
        }
    }
}
fn number(s: &str) -> Option<f64> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}
impl Fills {
    fn estimate(&self) -> Option<(f64, f64, Option<f64>)> {
        let mut n = 0.0;
        let mut sum = 0.0;
        let mut empty = false;
        for (p, q) in self.prices.iter().zip(&self.amounts) {
            if p.trim().is_empty() {
                empty = true;
                continue;
            }
            if empty {
                return None;
            }
            let qty = number(q)?;
            n += qty;
            sum += number(p)? * qty;
        }
        let cost = self.fee.trim().parse::<f64>().ok()?;
        if n <= 0.0 || !n.is_finite() || !sum.is_finite() || !(0.0..=100.0).contains(&cost) {
            return None;
        }
        let avg = sum / n;
        let flat = avg * (1.0 + cost / 100.0);
        let pnl = if self.floor.trim().is_empty() {
            None
        } else {
            Some((number(&self.floor)? - flat) * n)
        };
        (flat.is_finite() && pnl.is_none_or(f64::is_finite)).then_some((avg, flat, pnl))
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.collapsing("3분할 본전 계산기", |ui| {
            let field = |ui: &mut Ui, s: &mut String, hint: &str| {
                ui.add(
                    egui::TextEdit::singleline(s)
                        .hint_text(hint)
                        .desired_width(96.0)
                        .char_limit(20),
                );
            };
            for i in 0..3 {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{}차", i + 1));
                    field(ui, &mut self.prices[i], "체결가");
                    ui.label("수량");
                    field(ui, &mut self.amounts[i], "수량");
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("총비용 (%)");
                field(ui, &mut self.fee, "0.1");
                ui.label("존 하단");
                field(ui, &mut self.floor, "선택");
                if kit::push_button(ui, None, "초기화", true).clicked() {
                    *self = Self::default();
                }
            });
            if let Some((avg, flat, pnl)) = self.estimate() {
                ui.label(format!("평단 {avg:.5}  ·  추정 본전 {flat:.5} USDT"));
                if let Some(v) = pnl {
                    ui.label(format!("존 하단 추정 손익 {v:+.2} USDT"));
                }
            } else {
                ui.label("매수 체결가와 수량을 1차부터 입력하세요. 수량은 예시입니다.");
            }
            ui.label("매수 금액 기준 추정치입니다. 실제 수수료와 펀딩 비용을 확인하세요.");
        });
    }
}
