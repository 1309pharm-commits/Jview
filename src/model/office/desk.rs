//! Bind display-only commentary to an already accepted zone and quote.
//! Commentary never creates a price, target or chart overlay.
use super::{Engine, OfficeMarket, STALE_AFTER_MS, Side, Zone, pilot::Screen};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct ZoneNote {
    pub id: String,
    pub engine: Engine,
    pub side: Side,
    pub expires: i64,
    pub focus: String,
    pub test: String,
    pub invalid: String,
    pub gpt: Option<(String, String)>,
}
impl ZoneNote {
    pub fn matches(&self, z: &Zone, now: i64) -> bool {
        now < self.expires && self.engine == z.engine && self.side == z.side && self.id == z.id
    }
}
pub(super) fn read(
    root: &Value,
    market: &OfficeMarket,
    built: i64,
    screen: Option<&Screen>,
) -> Vec<ZoneNote> {
    let (Some(price), Some(at), Some(rows)) =
        (market.price, market.price_at, root["officeDesk"].as_array())
    else {
        return Vec::new();
    };
    let mut matches = rows.iter().filter(|m| m["s"] == market.symbol);
    let Some(row) = matches.next() else {
        return Vec::new();
    };
    let expires = built.min(at).saturating_add(STALE_AFTER_MS);
    if rows.len() > 4
        || matches.next().is_some()
        || row["price"].as_f64() != Some(price)
        || row["at"].as_i64() != Some(at)
        || row["expires"].as_i64() != Some(expires)
        || expires <= built
    {
        return Vec::new();
    }
    let Some(notes) = row["notes"].as_array().filter(|x| x.len() <= 12) else {
        return Vec::new();
    };
    let reviewed = screen
        .filter(|s| {
            s.fresh(built) && s.review.len() == 5 && root["officePilot"]["aiState"] == "ready"
        })
        .and_then(|s| s.bulletin.as_ref())
        .filter(|b| b.at <= built)
        .map(|b| b.at);
    market
        .zones()
        .filter_map(|z| {
            let version = if z.engine == Engine::V1 { 1 } else { 2 };
            let side = if z.side == Side::Long {
                "long"
            } else {
                "short"
            };
            let mut candidates = notes
                .iter()
                .filter(|n| n["id"] == z.id && n["v"] == version && n["side"] == side);
            let n = candidates.next()?;
            if candidates.next().is_some() {
                return None;
            }
            let comment = &n["gpt"];
            let text = |v: &Value| super::pilot::plain(v, 900);
            let gpt = reviewed
                .filter(|t| comment["at"].as_i64() == Some(*t))
                .and_then(|_| Some((text(&comment["reading"])?, text(&comment["test"])?)));
            Some(ZoneNote {
                id: z.id.clone(),
                engine: z.engine,
                side: z.side,
                expires,
                focus: text(&n["focus"])?,
                test: text(&n["test"])?,
                invalid: text(&n["invalid"])?,
                gpt,
            })
        })
        .collect()
}
