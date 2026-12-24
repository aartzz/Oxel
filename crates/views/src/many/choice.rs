//! Selection follows issues when the list changes order.

use std::collections::HashSet;

use super::plan::Target;

type Key = (String, u64);

fn key(row: &Target) -> Key {
    (row.repo.to_ascii_lowercase(), row.number)
}

#[derive(Default)]
pub(super) struct Choice {
    pub rows: Vec<Target>,
    chosen: HashSet<Key>,
    anchor: Option<Key>,
}

impl Choice {
    pub fn set_rows(&mut self, rows: Vec<Target>) {
        let shown: HashSet<_> = rows.iter().map(key).collect();
        self.chosen.retain(|k| shown.contains(k));
        self.anchor = self.anchor.take().filter(|k| shown.contains(k));
        self.rows = rows;
    }

    pub fn len(&self) -> usize {
        self.chosen.len()
    }

    pub fn has(&self, i: usize) -> bool {
        self.rows.get(i).is_some_and(|r| self.chosen.contains(&key(r)))
    }

    pub fn targets(&self) -> Vec<Target> {
        self.rows.iter().filter(|r| self.chosen.contains(&key(r))).cloned().collect()
    }

    pub fn clear(&mut self) {
        self.chosen.clear();
        self.anchor = None;
    }

    pub fn all(&mut self) {
        let full = self.len() == self.rows.len();
        self.clear();
        if !full {
            self.chosen.extend(self.rows.iter().map(key));
        }
    }

    pub fn toggle(&mut self, i: usize, shift: bool) {
        let Some(row) = self.rows.get(i) else { return };
        if shift
            && let Some(anchor) = &self.anchor
            && let Some(at) = self.rows.iter().position(|r| key(r) == *anchor)
        {
            let on = self.chosen.contains(anchor);
            for row in &self.rows[at.min(i)..=at.max(i)] {
                if on {
                    self.chosen.insert(key(row));
                } else {
                    self.chosen.remove(&key(row));
                }
            }
        } else {
            let k = key(row);
            if !self.chosen.remove(&k) {
                self.chosen.insert(k.clone());
            }
            self.anchor = Some(k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rows(numbers: &[u64]) -> Vec<Target> {
        numbers.iter().map(|&number| Target { number, ..Default::default() }).collect()
    }

    #[test]
    fn shift_without_anchor_toggles_one_then_extends_up() {
        let mut c = Choice::default();
        c.set_rows(rows(&[1, 2, 3, 4]));
        c.toggle(3, true);
        assert_eq!(c.targets(), rows(&[4]));
        c.toggle(1, true);
        assert_eq!(c.targets(), rows(&[2, 3, 4]));
        c.toggle(1, false);
        c.toggle(2, true);
        assert_eq!(c.targets(), rows(&[4]));
    }

    #[test]
    fn ranges_use_the_current_order_and_forget_missing_rows() {
        let mut c = Choice::default();
        c.set_rows(rows(&[1, 2, 3]));
        c.toggle(1, false);
        c.set_rows(rows(&[2, 4, 1, 3]));
        assert_eq!(c.targets(), rows(&[2]));
        c.toggle(2, true);
        assert_eq!(c.targets(), rows(&[2, 4, 1]));
        c.set_rows(rows(&[1, 3]));
        c.toggle(1, true);
        assert_eq!(c.targets(), rows(&[1, 3]));
    }

    #[test]
    fn all_fills_a_partial_choice_then_clears_it() {
        let mut c = Choice::default();
        let mut items = rows(&[1, 1]);
        items[1].repo = "other".into();
        c.set_rows(items);
        c.toggle(0, false);
        assert!(!c.has(1));
        c.all();
        assert_eq!(c.len(), 2);
        c.all();
        assert_eq!(c.len(), 0);
        c.toggle(1, false);
        c.clear();
        assert_eq!(c.len(), 0);
    }
}
