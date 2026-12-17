//! Approximation over one US regular session. Both ETFs need the same base close.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Closes {
    pub day: String,
    pub end: i64,
    pub next: i64,
    pub prices: [Option<f64>; 4],
}
pub fn positive(p: f64) -> bool {
    p.is_finite() && p > 0.0
}
impl Closes {
    pub fn pair(&self, second: bool, now: i64) -> Option<[f64; 2]> {
        if now < self.end
            || now >= self.next
            || self.end < 1_700_000_000_000
            || self.next - self.end > 7 * 86400000
        {
            return None;
        }
        let i = if second { 2 } else { 0 };
        let pair = [self.prices[i]?, self.prices[i + 1]?];
        pair.into_iter().all(positive).then_some(pair)
    }
}
pub fn estimate(pair: [f64; 2], reverse: bool, target: f64) -> Option<f64> {
    if !positive(target) || !pair.into_iter().all(positive) {
        return None;
    }
    let [base, leveraged] = pair;
    let value = if reverse {
        base * (1.0 + (target / leveraged - 1.0) / 3.0)
    } else {
        leveraged * (1.0 + 3.0 * (target / base - 1.0))
    };
    positive(value).then_some(value)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prices_and_both_edges_round_trip() {
        for pair in [[600.0, 50.0], [200.0, 23.0]] {
            for change in [-0.08, -0.01, 0.0, 0.06] {
                let target = pair[0] * (1.0 + change);
                let result = estimate(pair, false, target).unwrap();
                assert!((result - pair[1] * (1.0 + change * 3.0)).abs() < 1e-8);
                assert!((estimate(pair, true, result).unwrap() - target).abs() < 1e-8);
            }
        }
        assert!(estimate([600., 50.], false, 390.).is_none());
        assert!(estimate([0., 20.], true, 30.).is_none());
        assert!(estimate([200., 40.], false, f64::INFINITY).is_none());
    }
    #[test]
    fn reference_prices_expire_together_but_pairs_are_independent() {
        let p = Closes {
            day: "2026-12-16".into(),
            end: 1797454800000,
            next: 1797541200000,
            prices: [Some(600.), None, Some(200.), Some(23.)],
        };
        assert!(p.pair(false, p.end).is_none());
        assert_eq!(p.pair(true, p.end), Some([200., 23.]));
        assert!(p.pair(true, p.next).is_none());
        assert!(p.pair(true, p.end - 1).is_none());
    }
}
