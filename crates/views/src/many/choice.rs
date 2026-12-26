//! Selection follows issues when the list changes order. A list in groups can have an issue twice: both
//! rows are chosen, and it counts once.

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
    /// Where the last click was, and on what.
    anchor: Option<(usize, Key)>,
}

impl Choice {
    pub fn set_rows(&mut self, rows: Vec<Target>) {
        let shown: HashSet<_> = rows.iter().map(key).collect();
        self.chosen.retain(|k| shown.contains(k));
        // Of two rows with the same issue, the one nearer to where the click was.
        self.anchor = self.anchor.take().and_then(|(was, k)| {
            let places = rows.iter().enumerate().filter(|(_, r)| key(r) == k).map(|(at, _)| at);
            places.min_by_key(|at| at.abs_diff(was)).map(|at| (at, k))
        });
        self.rows = rows;
    }

    pub fn len(&self) -> usize {
        self.chosen.len()
    }

    pub fn has(&self, i: usize) -> bool {
        self.rows.get(i).is_some_and(|r| self.chosen.contains(&key(r)))
    }

    pub fn targets(&self) -> Vec<Target> {
        let mut seen = HashSet::new();
        self.rows.iter().filter(|r| self.chosen.contains(&key(r)) && seen.insert(key(r))).cloned().collect()
    }

    /// Whether every row is chosen.
    pub fn full(&self) -> bool {
        !self.rows.is_empty() && self.rows.iter().all(|r| self.chosen.contains(&key(r)))
    }

    pub fn clear(&mut self) {
        self.chosen.clear();
        self.anchor = None;
    }

    pub fn all(&mut self) {
        let full = self.full();
        self.clear();
        if !full {
            self.chosen.extend(self.rows.iter().map(key));
        }
    }

    pub fn toggle(&mut self, i: usize, shift: bool) {
        let Some(row) = self.rows.get(i) else { return };
        if shift && let Some((at, anchor)) = &self.anchor {
            let on = self.chosen.contains(anchor);
            for row in &self.rows[i.min(*at)..=i.max(*at)] {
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
            self.anchor = Some((i, k));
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
    fn a_row_in_two_groups_counts_once() {
        let mut c = Choice::default();
        c.set_rows(rows(&[1, 2, 1, 3]));
        c.toggle(2, false);
        assert!(c.has(0) && c.has(2));
        c.toggle(3, true);
        assert_eq!(c.targets(), rows(&[1, 3]), "the range starts where the click was");
        c.set_rows(rows(&[1, 9, 2, 1, 3]));
        c.toggle(4, true);
        assert_eq!(c.targets(), rows(&[1, 3]), "and moves with its row");
        c.set_rows(rows(&[1, 2, 1, 3]));
        c.all();
        assert_eq!((c.len(), c.full()), (3, true));
        c.all();
        assert_eq!(c.len(), 0);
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
