//! Display only. Resolve the same (symbol, engine, zone id) as the web field card.
use super::{Engine, EngineZones, MAX_CLOCK_AHEAD_MS, STALE_AFTER_MS, Side, Zone, iso_ms};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub price: f64,
    pub basis: String,
    decimals: usize,
}
impl Target {
    pub fn label(&self) -> String {
        format!("{:.*}", self.decimals, self.price)
    }
}
pub(super) fn attach(root: &Value, symbol: &str, zones: &mut EngineZones) {
    let EngineZones::Ready(zones) = zones else {
        return;
    };
    let field = &root["fieldOps"];
    let Some(built) = root["builtAt"].as_str().and_then(iso_ms) else {
        return;
    };
    let Some(at) = field["updatedAt"].as_str().and_then(iso_ms) else {
        return;
    };
    if field["schema"] != 1
        || field["venue"] != "Binance"
        || !(-MAX_CLOCK_AHEAD_MS..=STALE_AFTER_MS).contains(&built.saturating_sub(at))
    {
        return;
    }
    for zone in zones {
        let engine = match zone.engine {
            Engine::V1 => "GTS_V1",
            Engine::V2 => "GTS_V2",
        };
        let key = format!("{symbol}|{engine}|{}", zone.id);
        zone.pay = read(&field["zones"][&key]["pay"], zone, engine);
    }
}
fn read(p: &Value, z: &Zone, engine: &str) -> Option<Vec<Target>> {
    let long = z.side == Side::Long;
    let mut edge = if long { z.high } else { z.low };
    if p["engine"] != engine || p["from"].as_f64()? != edge {
        return None;
    }
    let extras = p["extra"].as_array()?;
    if extras.len() > 2 {
        return None;
    }
    let first = p.get("tp1")?;
    if first.is_null() {
        return (extras.is_empty() && p["candidates"] == 0).then(Vec::new);
    }
    let tick = p["tick"].as_f64().filter(|v| *v > 0.0);
    let mut out = Vec::new();
    for v in std::iter::once(first).chain(extras) {
        let price = v["price"].as_f64()?;
        if !price.is_finite() || price <= 0.0 || (if long { price <= edge } else { price >= edge })
        {
            return None;
        }
        let list = v["basis"].as_array()?;
        if list.is_empty() || list.len() > 16 {
            return None;
        }
        let basis = list
            .iter()
            .map(|b| {
                b.as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 160 && !s.chars().any(char::is_control))
            })
            .collect::<Option<Vec<_>>>()?
            .join(" · ");
        let decimals = tick
            .map(|t| (-t.log10()).round().clamp(0., 10.) as usize)
            .unwrap_or(if price >= 1000.0 {
                1
            } else if price >= 10.0 {
                2
            } else {
                4
            });
        out.push(Target {
            price,
            basis,
            decimals,
        });
        edge = price;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn pay_needs_the_exact_zone_edge_direction_engine_and_clock() {
        for side in [Side::Long, Side::Short] {
            let long = side == Side::Long;
            let edge = if long { 101.0 } else { 100.0 };
            let delta = if long { 2.0 } else { -2.0 };
            let stamp = "2026-12-17T00:00:00Z";
            let make = || {
                EngineZones::Ready(vec![Zone {
                    id: "id".into(),
                    engine: Engine::V2,
                    side,
                    low: 100.,
                    high: 101.,
                    grade: None,
                    confirmed_at: None,
                    agreement: None,
                    pay: None,
                }])
            };
            let mut root = json!({"builtAt":stamp,"fieldOps":{"schema":1,"venue":"Binance","updatedAt":stamp,"zones":{
               "BTC|GTS_V2|id":{"pay":{"engine":"GTS_V2","from":edge,"tick":0.01,"tp1":{"price":edge+delta,"basis":["first"]},"extra":[{"price":edge+2.*delta,"basis":["second"]}]}}
            }}});
            let mut z = make();
            attach(&root, "BTC", &mut z);
            let plan = z.zones()[0].pay.as_ref().unwrap();
            assert_eq!(plan.len(), 2);
            assert_eq!(plan[0].label(), if long { "103.00" } else { "98.00" });
            let absent = |data: &Value, symbol: &str| {
                let mut other = make();
                attach(data, symbol, &mut other);
                assert!(other.zones()[0].pay.is_none());
            };
            absent(&root, "ETH");
            for (path, bad) in [
                ("/fieldOps/updatedAt", json!("2026-12-16T23:58:00Z")),
                ("/fieldOps/zones/BTC|GTS_V2|id/pay/from", json!(0)),
                ("/fieldOps/zones/BTC|GTS_V2|id/pay/engine", json!("GTS_V1")),
                (
                    "/fieldOps/zones/BTC|GTS_V2|id/pay/tp1/price",
                    json!(edge - delta),
                ),
                (
                    "/fieldOps/zones/BTC|GTS_V2|id/pay/extra/0/price",
                    json!(edge + delta),
                ),
            ] {
                let mut wrong = root.clone();
                *wrong.pointer_mut(path).unwrap() = bad;
                absent(&wrong, "BTC");
            }
            root["fieldOps"]["zones"]["BTC|GTS_V2|id"]["pay"] =
                json!({"engine":"GTS_V2","from":edge,"tp1":null,"candidates":0,"extra":[]});
            let mut empty = make();
            attach(&root, "BTC", &mut empty);
            assert_eq!(empty.zones()[0].pay, Some(vec![]));
        }
    }
}
