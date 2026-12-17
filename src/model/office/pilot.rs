//! The optional US equity screen is isolated from the four live instruments.
//! Its 4-hour clock cannot be advanced by re-uploading the dashboard.
use super::{DataSource, Engine, SYMBOLS, Side, Zone, futures_instrument};
use serde_json::Value;
use std::collections::HashSet;
const H: i64 = 3_600_000;
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub digest: Option<Digest>,
    pub context: Vec<CompanyContext>,
    pub outlook: Option<Outlook>,
    pub as_of: i64,
    pub headline: String,
    pub brief: String,
    pub review: Vec<String>,
    pub bulletin: Option<Bulletin>,
    pub plans: Vec<Scenario>,
    pub status: &'static str,
    pub reviewer: &'static str,
    pub weekly: Vec<String>,
    pub etf: Option<super::etf::Closes>,
    pub facts: Vec<String>,
    pub events: Vec<String>,
    pub rows: Vec<Equity>,
}
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outlook {
    #[serde(rename = "asOf")]
    pub as_of: i64,
    pub rows: [MarketNote; 4],
}
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarketNote {
    pub s: String,
    pub source: String,
    pub stance: String,
    pub basis: String,
    pub reason: String,
    pub confirm: String,
    pub cancel: String,
}
impl Outlook {
    fn read(v: &Value, at: i64, reviewed: bool) -> Option<Self> {
        let note = serde_json::from_value::<Self>(v.clone()).ok()?;
        if note.as_of != at {
            return None;
        }
        let valid = note
            .rows
            .iter()
            .zip(["QQQ", "EWY", "BTC", "ETH"])
            .all(|(r, s)| {
                r.s == s
                    && matches!(r.source.as_str(), "Rules" | "GPT" | "Missing")
                    && (r.source != "GPT" || reviewed)
                    && matches!(
                        r.stance.as_str(),
                        "눌림 대기" | "당일 반등 관찰" | "관망" | "자료 대기"
                    )
                    && (r.source == "Missing") == (r.stance == "자료 대기")
                    && [&r.basis, &r.reason, &r.confirm, &r.cancel]
                        .iter()
                        .all(|x| {
                            !x.trim().is_empty()
                                && x.chars().count() <= 180
                                && !x.chars().any(|c| c.is_control() || c == '<' || c == '>')
                        })
            });
        valid.then_some(note)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Equity {
    pub ticker: String,
    pub mode: String,
    pub score: Option<f64>,
    pub rsi: Option<f64>,
    pub price: f64,
    pub zones: Vec<Zone>,
    pub notes: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Digest {
    #[serde(rename = "asOf")]
    pub as_of: i64,
    pub market: [String; 4],
    pub leaders: [String; 3],
    pub groups: Vec<MacroGroup>,
}
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroGroup {
    pub title: String,
    pub summary: String,
    pub rows: Vec<[String; 5]>,
}
impl Digest {
    fn valid(&self) -> bool {
        let ok = |s: &str, n| {
            !s.trim().is_empty() && s.chars().count() <= n && !s.chars().any(char::is_control)
        };
        self.market.iter().chain(&self.leaders).all(|s| ok(s, 400))
            && self.groups.len() <= 5
            && self.groups.iter().all(|g| {
                ok(&g.title, 40)
                    && ok(&g.summary, 260)
                    && g.rows.len() <= 5
                    && g.rows.iter().flatten().all(|x| ok(x, 60))
            })
    }
}
fn line(value: &Value, max: usize) -> Option<String> {
    let s = value.as_str()?;
    (s.len() <= max && !s.chars().any(char::is_control)).then(|| s.to_owned())
}
fn percentile(value: &Value) -> Option<Option<f64>> {
    if value.is_null() {
        return Some(None);
    }
    value
        .as_f64()
        .filter(|v| (0.0..=100.0).contains(v))
        .map(Some)
}
fn read_equity(row: &Value, at: i64) -> Option<Equity> {
    let ticker = line(&row["s"], 8)?;
    let mode = line(&row["mode"], 10)?;
    let price = row["price"].as_f64()?;
    if ticker.is_empty()
        || !ticker.bytes().all(|b| b.is_ascii_uppercase())
        || SYMBOLS.contains(&ticker.as_str())
        || row["venue"] != "BINANCE_USDM"
        || row["type"] != "TRADIFI_PERPETUAL"
        || row["quote"] != "USDT"
        || row["contract"].as_str()? != format!("{ticker}USDT")
        || !matches!(mode.as_str(), "pull" | "up" | "down" | "mixed")
        || price <= 0.0
        || row["volume"].as_f64()? < 1e6
    {
        return None;
    }
    let bars = row["bars"].as_u64()?;
    let cells = row["zones"].as_array()?;
    if cells.len() > 3 || (!cells.is_empty() && bars < 500) {
        return None;
    }
    let mut zones = Vec::new();
    let mut notes = Vec::new();
    for (index, z) in cells.iter().enumerate() {
        let low = z["lo"].as_f64()?;
        let high = z["hi"].as_f64()?;
        let when = z["at"].as_i64()?;
        let grade = z["grade"].as_str()?;
        let evidence = z["evidence"].as_array()?;
        if low <= 0.0
            || low > high
            || high < price * 0.001
            || high > price * 1000.0
            || when <= 0
            || when > at
            || when % (4 * H) != 0
            || !matches!(grade, "A" | "B" | "C")
            || evidence.is_empty()
            || evidence.len() > 9
        {
            return None;
        }
        let mut why = Vec::new();
        for item in evidence {
            let code = line(item, 20)?;
            if !matches!(
                code.as_str(),
                "4h:EMA120"
                    | "4h:EMA200"
                    | "4h:EMA240"
                    | "1d:EMA120"
                    | "1d:EMA200"
                    | "1d:EMA240"
                    | "4h:VP:poc"
                    | "4h:VP:val"
                    | "4h:VP:vah"
            ) {
                return None;
            }
            why.push(code);
        }
        notes.push(why.join(" · "));
        zones.push(Zone {
            id: format!("screen:{ticker}:{index}"),
            engine: Engine::V2,
            side: Side::Long,
            low,
            high,
            grade: Some(grade.to_owned()),
            confirmed_at: Some(when),
            agreement: None,
            pay: None,
        });
    }
    Some(Equity {
        ticker,
        mode,
        score: percentile(&row["score"])?,
        rsi: percentile(&row["rsi"])?,
        price,
        zones,
        notes,
    })
}
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Scenario {
    pub ticker: String,
    pub style: String,
    pub zone_index: i64,
    pub reason: String,
    pub confirm: String,
    pub cancel: String,
}
impl Scenario {
    fn valid(&self, row: &Equity) -> bool {
        if row.ticker != self.ticker
            || ![&self.reason, &self.confirm, &self.cancel].iter().all(|s| {
                (3..=100).contains(&s.trim().chars().count())
                    && !s
                        .chars()
                        .any(|c| c.is_control() || c.is_ascii_digit() || matches!(c, '<' | '>'))
            })
        {
            return false;
        }
        match self.style.as_str() {
            "Wait" => return self.zone_index == -1,
            "Pullback" if matches!(row.mode.as_str(), "pull" | "up") => {}
            "Day rebound" => {}
            _ => return false,
        }
        usize::try_from(self.zone_index)
            .ok()
            .and_then(|i| row.zones.get(i))
            .is_some_and(|z| z.low <= row.price)
    }
}
// The briefing clock is independent of the last confirmed 4h candle.
// Historical market notes never supply a zone index to a new set of rows.
#[derive(Clone, Debug, PartialEq)]
pub struct Bulletin {
    pub at: i64,
    pub title: String,
    pub marks: Vec<String>,
    pub prior: Option<[String; 4]>,
}
impl Bulletin {
    fn read(value: &Value, anchor: i64) -> Option<Self> {
        let at = value["at"].as_i64()?;
        if !(anchor - 8 * H..anchor + 4 * H).contains(&at) {
            return None;
        }
        let title = line(&value["title"], 160)?;
        let rows = value["marks"].as_array()?;
        if rows.len() > 8 || title.is_empty() {
            return None;
        }
        let marks = rows
            .iter()
            .map(|v| line(v, 480))
            .collect::<Option<Vec<_>>>()?;
        let prior = if at < anchor {
            value["prior"]
                .as_array()
                .filter(|a| a.len() == 4)
                .and_then(|a| a.iter().map(|v| line(v, 900)).collect::<Option<Vec<_>>>())
                .and_then(|a| a.try_into().ok())
        } else {
            None
        };
        Some(Self {
            at,
            title,
            marks,
            prior,
        })
    }
}
// Optional web details are keyed by the US cash session and the confirmed futures bar.
// Do not let a partial or stale company record invalidate prices, scenarios or other tickers.
#[derive(Clone, Debug, PartialEq)]
pub struct CompanyContext {
    pub ticker: String,
    pub cash_day: String,
    pub factors: Option<Factors>,
    pub earnings: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Factors {
    pub ma20: f64,
    pub return20: f64,
    pub ranked: [(&'static str, f64); 5],
}
// A stale tick must not move a zone or stand in for a confirmed bar.
pub fn fresh_quote(price: f64, at: i64, now: i64) -> Option<(f64, i64)> {
    (price.is_finite() && price > 0. && (-5000..=30000).contains(&now.saturating_sub(at)))
        .then_some((price, at))
}
pub(super) fn plain(v: &Value, max: usize) -> Option<String> {
    line(v, max).filter(|s| {
        !s.trim().is_empty()
            && !s.contains(['<', '>'])
            && !s
                .chars()
                .any(|c| matches!(c as u32,0x202a..=0x202e|0x2066..=0x2069))
    })
}
fn unique<'a>(batch: &'a Value, feed: &Value, ticker: &str) -> Option<&'a Value> {
    if batch["cashDay"] != feed["cashDay"] || batch["asOf"] != feed["asOf"] {
        return None;
    }
    let rows = batch["rows"].as_array().filter(|xs| xs.len() <= 7)?;
    let mut matches = rows.iter().filter(|x| x["s"] == ticker);
    let row = matches.next()?;
    matches.next().is_none().then_some(row)
}
impl Factors {
    fn read(x: &Value, score: Option<f64>) -> Option<Self> {
        if x["score"].as_f64()? != score? {
            return None;
        }
        let mut ranked = [
            ("중장기 수익률", "rs"),
            ("하락일 방어력", "defense"),
            ("동종 기업 참여도", "breadth"),
            ("변동성 수축", "compression"),
            ("거래대금 흐름", "flow"),
        ]
        .map(|(name, key)| (name, x["ranks"][key].as_f64().unwrap_or(-1.)));
        if ranked.iter().any(|(_, v)| !(0.0..=100.).contains(v)) {
            return None;
        }
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        Some(Self {
            ma20: x["ma20"].as_f64()?,
            return20: x["return20"].as_f64()?,
            ranked,
        })
    }
}
fn day(v: &Value) -> Option<String> {
    let text = plain(v, 10)?;
    let date = text.parse::<jiff::civil::Date>().ok()?;
    (date.to_string() == text).then_some(text)
}
impl Screen {
    /// Read only the uploader's published briefing. The cash cache supplies optional ranks,
    /// never a price, contract, GTS overlay or scenario.
    #[cfg(any(windows, test))]
    pub fn home(feed: &Value, daily: Option<&Value>, now: i64) -> Option<Self> {
        let mut s = Self::read(feed)?;
        if !s.fresh(now) {
            return None;
        }
        s.reviewer = "Home";
        if let Some(day) = day(&feed["cashDay"])
            && let Some(d) = daily
            && d["day"] == day
            && d["benchmark"]["day"] == day
            && let Some(q) = d["benchmark"]["trend"].as_f64()
            && let Some(rows) = d["rows"].as_array().filter(|a| a.len() <= 300)
        {
            for r in &s.rows {
                let factors = (|| {
                    let mut matched = rows.iter().filter(|x| x["s"] == r.ticker);
                    let x = matched.next()?;
                    if matched.next().is_some() {
                        return None;
                    }
                    let trend = x["trend"].as_f64()?;
                    let mode = if q > 0. && trend > 0. {
                        if x["dip"].as_f64()? <= -0.03 {
                            "pull"
                        } else {
                            "up"
                        }
                    } else if q < 0. && trend < 0. {
                        "down"
                    } else {
                        "mixed"
                    };
                    if mode != r.mode {
                        return None;
                    }
                    let pct = |v: f64| (v * 1000. + 0.5).floor() / 10.;
                    let score = |k: &str| {
                        x["scores"][k]
                            .as_f64()
                            .filter(|n| (0.0..=1.).contains(n))
                            .map(pct)
                    };
                    let mut ranks = serde_json::Map::new();
                    for key in ["rs", "defense", "breadth", "compression", "flow"] {
                        ranks.insert(key.into(), score(key)?.into());
                    }
                    Factors::read(
                        &serde_json::json!({"ranks":ranks,"score":score("blend")?,"ma20":pct(trend),"return20":pct(x["ret20"].as_f64()?)}),
                        r.score,
                    )
                })();
                if factors.is_some() {
                    s.context.push(CompanyContext {
                        ticker: r.ticker.clone(),
                        cash_day: day.clone(),
                        factors,
                        earnings: None,
                    });
                }
            }
        }
        Some(s)
    }
    pub(super) fn dashboard(root: &Value, built: i64) -> Option<Self> {
        let feed = &root["officePilot"];
        let mut screen = Self::read(feed)?;
        if root["localReplay"] == true || !screen.fresh(built) {
            return Some(screen);
        }
        let Some(cash_day) = day(&feed["cashDay"]) else {
            return Some(screen);
        };
        let batch = &root["officeEvents"];
        let event_at = batch["at"]
            .as_i64()
            .filter(|at| (screen.as_of..=built).contains(at));
        for equity in screen.rows.iter().take(7) {
            let s = &equity.ticker;
            let factors = unique(&root["officeSelection"], feed, s)
                .and_then(|x| Factors::read(x, equity.score));
            let mut context = CompanyContext {
                ticker: s.clone(),
                cash_day: cash_day.clone(),
                factors,
                earnings: None,
            };
            if event_at.is_some()
                && let Some(row) = unique(batch, feed, s)
            {
                context.earnings = day(&row["date"]).filter(|d| d >= &cash_day);
            }
            screen.context.push(context);
        }
        Some(screen)
    }

    pub fn read(value: &Value) -> Option<Self> {
        let as_of = value["asOf"].as_i64()?;
        let cutoff = value["cutoff"].as_i64()?;
        let items = value["items"].as_array()?;
        if value["schema"] != 1
            || !(1_700_000_000_000..4_000_000_000_000).contains(&as_of)
            || cutoff <= 0
            || cutoff % (24 * H) != 0
            || as_of % (4 * H) != 0
            || !(0..120 * H).contains(&(as_of - cutoff))
            || items.is_empty()
            || items.len() > 143
        {
            return None;
        }
        let rows = items
            .iter()
            .map(|v| read_equity(v, as_of))
            .collect::<Option<Vec<_>>>()?;
        let mut seen = HashSet::new();
        if !rows.iter().all(|row| seen.insert(row.ticker.as_str())) {
            return None;
        }
        let events = value["events"].as_array()?;
        if events.len() > 4 {
            return None;
        }
        let review: Vec<String> = (value["review"]["asOf"].as_i64() == Some(as_of)
            && value["review"]["provider"] == "openai"
            && value.get("aiState").is_none_or(|v| v == "ready"))
        .then(|| value["review"]["lines"].as_array())
        .flatten()
        .filter(|v| matches!(v.len(), 3 | 5))
        .and_then(|v| {
            v.iter()
                .map(|x| line(x, 900).filter(|x| !x.trim().is_empty()))
                .collect::<Option<Vec<_>>>()
        })
        .unwrap_or_default();
        let plans = if review.len() == 5 && rows.len() <= 7 {
            serde_json::from_value::<Vec<Scenario>>(value["review"]["plans"].clone())
                .ok()
                .filter(|p| {
                    p.len() == rows.len() && p.iter().zip(&rows).all(|(plan, row)| plan.valid(row))
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Some(Self {
            context: Vec::new(),
            outlook: Outlook::read(&value["outlook"], as_of, review.len() == 5),
            bulletin: Bulletin::read(&value["bulletin"], as_of),
            review,
            plans,
            reviewer: "GPT",
            status: match value["aiState"].as_str() {
                Some("scheduled") => "Between briefings",
                Some("off") => "GPT off",
                Some("pending") => "GPT pending",
                Some("failed") => "GPT unavailable",
                Some("limited") => "GPT skipped · Insufficient data",
                _ => "No GPT report",
            },
            as_of,
            rows,
            digest: serde_json::from_value::<Digest>(value["digest"].clone())
                .ok()
                .filter(|d| d.as_of == as_of && d.valid()),
            weekly: value["weekly"]
                .as_array()
                .filter(|xs| xs.len() == 8)
                .and_then(|xs| xs.iter().map(|x| line(x, 1500)).collect::<Option<Vec<_>>>())
                .unwrap_or_default(),
            etf: serde_json::from_value(value["etf"].clone()).ok(),
            facts: value["facts"]
                .as_array()
                .into_iter()
                .flatten()
                .take(32)
                .filter_map(|x| line(x, 180))
                .collect(),
            headline: line(&value["headline"], 180)?,
            brief: line(&value["brief"], 1600)?,
            events: events.iter().map(|v| line(v, 160)).collect::<Option<_>>()?,
        })
    }
    pub fn fresh(&self, now: i64) -> bool {
        (self.as_of..self.as_of + 4 * H + H / 2).contains(&now)
    }
    pub fn chart(&self, source: DataSource, symbol: &str) -> Option<&Equity> {
        if source != DataSource::Binance {
            return None;
        }
        let ticker = symbol.strip_suffix("USDT.P")?;
        self.rows
            .iter()
            .find(|x| x.ticker == ticker && futures_instrument(&x.ticker).symbol == symbol)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn extra_details_are_session_and_symbol_bound() {
        let feed = json!({"asOf":42,"cashDay":"2026-12-16"});
        let row = json!({"s":"ABC","score":90,"ma20":-1,"return20":8,"ranks":{"rs":70,"flow":42,"defense":92,"breadth":55,"compression":80}});
        let mut batch = json!({"asOf":42,"cashDay":"2026-12-16","rows":[row]});
        let matched = unique(&batch, &feed, "ABC").unwrap();
        assert_eq!(Factors::read(matched, Some(90.)).unwrap().ranked[0].1, 92.);
        assert!(Factors::read(matched, Some(91.)).is_none());
        assert!(unique(&batch, &feed, "XYZ").is_none());
        batch["cashDay"] = json!("2026-12-15");
        assert!(unique(&batch, &feed, "ABC").is_none());
        batch["cashDay"] = feed["cashDay"].clone();
        batch["rows"] = json!([row, row]);
        assert!(unique(&batch, &feed, "ABC").is_none());
        assert!(fresh_quote(263.56, 10000, 40000).is_some());
        assert!(fresh_quote(263.56, 10000, 40001).is_none());
        assert!(fresh_quote(0., 40000, 40000).is_none());
        assert!(fresh_quote(263.56, 50000, 40000).is_none());
    }
    #[test]
    fn screen_requires_a_fresh_exact_contract_and_complete_zones() {
        let at = 1_800_000_000_000i64 / (24 * H) * (24 * H);
        let mut data = json!({"schema":1,"asOf":at,"cutoff":at,"headline":"test","brief":"","events":[],
        "items":[{"s":"ABC","contract":"ABCUSDT","type":"TRADIFI_PERPETUAL","venue":"BINANCE_USDM",
        "quote":"USDT","mode":"pull","score":89.2,"price":100.0,"rsi":38.0,"volume":1e7,"bars":500,
        "zones":[{"at":at-4*H,"lo":95.0,"hi":98.0,"grade":"A","evidence":["4h:EMA200","4h:VP:val"]}]}]});
        let screen = Screen::read(&data).unwrap();
        assert_eq!(Screen::home(&data, None, at).unwrap().reviewer, "Home");
        assert!(Screen::home(&data, None, at + 5 * H).is_none());
        let mut desk = data.clone();
        let notes=["QQQ","EWY","BTC","ETH"].map(|s|json!({"s":s,"source":"Rules","stance":"관망","reason":"혼조","basis":"4H","confirm":"지지 확인","cancel":"저점 이탈"}));
        desk["outlook"] = json!({"asOf":at,"rows":notes});
        assert_eq!(
            Screen::read(&desk).unwrap().outlook.unwrap().rows[1].s,
            "EWY"
        );
        desk["outlook"]["rows"][1]["source"] = json!("GPT");
        assert!(Screen::read(&desk).unwrap().outlook.is_none());
        desk["outlook"]["rows"][1]["source"] = json!("Rules");
        desk["outlook"]["asOf"] = json!(at - 4 * H);
        assert!(Screen::read(&desk).unwrap().outlook.is_none());
        desk["outlook"]["asOf"] = json!(at);
        desk["outlook"]["rows"][1]["s"] = json!("QQQ");
        assert!(Screen::read(&desk).unwrap().outlook.is_none());
        let mut timed = data.clone();
        timed["bulletin"] = json!({"at":at-H,"title":"US Close","marks":["QQQ"],"prior":["Market","Macro","Leaders","Watch"]});
        let timed_screen = Screen::read(&timed).unwrap();
        assert!(timed_screen.plans.is_empty());
        assert!(timed_screen.bulletin.unwrap().prior.is_some());
        timed["bulletin"]["at"] = json!(at + 4 * H);
        assert!(Screen::read(&timed).unwrap().bulletin.is_none());
        let mut enriched = data.clone();
        enriched["review"] =
            json!({"asOf":at,"provider":"openai","lines":["market","macro","support"]});
        enriched["etf"] =
            json!({"day":"2026-12-16","prices":[500,45,null,null],"end":at,"next":at+24*H});
        let reviewed = Screen::read(&enriched).unwrap();
        assert_eq!(reviewed.review.len(), 3);
        assert_eq!(reviewed.rows, screen.rows);
        assert_eq!(reviewed.etf.unwrap().pair(false, at), Some([500., 45.]));
        enriched["digest"] =
            json!({"asOf":at,"market":["a","b","c","d"],"leaders":["a","b","c"],"groups":[]});
        assert!(Screen::read(&enriched).unwrap().digest.is_some());
        enriched["digest"]["asOf"] = json!(at - 4 * H);
        assert!(Screen::read(&enriched).unwrap().digest.is_none());
        enriched["digest"]["asOf"] = json!(at);
        enriched["digest"]["leaders"][1] = json!("bad\nline");
        let clean = Screen::read(&enriched).unwrap();
        assert!(clean.digest.is_none());
        assert_eq!(clean.rows, screen.rows);
        enriched["review"] = json!({"asOf":at,"provider":"openai","lines":["market","macro","zone","leaders","watch"],"plans":[{"ticker":"ABC","style":"Pullback","zoneIndex":0,"reason":"추세 유지","confirm":"지지 구간 회복","cancel":"구간 하단 이탈"}]});
        assert_eq!(Screen::read(&enriched).unwrap().plans.len(), 1);
        enriched["review"]["plans"][0]["ticker"] = json!("OTHER");
        assert!(Screen::read(&enriched).unwrap().plans.is_empty());
        enriched["review"]["plans"][0]["ticker"] = json!("ABC");
        enriched["review"]["plans"][0]["zoneIndex"] = json!(1);
        assert!(Screen::read(&enriched).unwrap().plans.is_empty());
        enriched["review"]["plans"][0]["zoneIndex"] = json!(0);
        enriched["review"]["provider"] = json!("anthropic");
        assert!(Screen::read(&enriched).unwrap().review.is_empty());
        enriched["review"]["provider"] = json!("openai");
        enriched["review"]["asOf"] = json!(at - 4 * H);
        assert!(Screen::read(&enriched).unwrap().plans.is_empty());
        assert!(Screen::read(&enriched).unwrap().review.is_empty());
        assert!(screen.fresh(at));
        assert!(!screen.fresh(at - 1));
        assert!(!screen.fresh(at + 4 * H + H / 2));
        assert_eq!(
            screen
                .chart(DataSource::Binance, "ABCUSDT.P")
                .unwrap()
                .zones
                .len(),
            1
        );
        assert!(screen.chart(DataSource::Bybit, "ABCUSDT.P").is_none());
        assert!(screen.chart(DataSource::Binance, "ABCUSDT").is_none());
        data["items"][0]["bars"] = json!(499);
        assert!(Screen::read(&data).is_none());
        data["items"][0]["bars"] = json!(500);
        data["items"][0]["contract"] = json!("DEFUSDT");
        assert!(Screen::read(&data).is_none());
    }
}
