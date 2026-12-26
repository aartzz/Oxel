use std::collections::HashMap;

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Uses(HashMap<String, (u64, u64)>);

impl Uses {
    pub fn score(&self, key: &str, now: u64) -> u64 {
        let Some(&(count, last)) = self.0.get(key) else { return 0 };
        let weight = match now.saturating_sub(last) {
            0..3600 => 16,
            3600..86400 => 8,
            86400..604800 => 4,
            604800..2592000 => 2,
            _ => 1,
        };
        count.saturating_mul(weight)
    }

    pub fn record(&mut self, key: String, now: u64) {
        let (count, last) = self.0.entry(key).or_default();
        *count = count.saturating_add(1);
        *last = now;
        if self.0.len() > 300 {
            let oldest = self.0.keys().min_by_key(|k| (self.score(k, now), self.0[*k].1)).unwrap().clone();
            self.0.remove(&oldest);
        }
    }
}

#[test]
fn frequency_and_age() {
    let mut uses = Uses::default();
    for i in 0..301 {
        uses.record(i.to_string(), i);
    }
    assert_eq!(uses.0.len(), 300);
    assert_eq!(uses.score("0", 300), 0);
    uses.record("1".into(), 301);
    assert!(uses.score("1", 301) > uses.score("2", 301));
    uses.record("3".into(), 90000);
    assert!(uses.score("3", 90000) > uses.score("1", 90000));
}
