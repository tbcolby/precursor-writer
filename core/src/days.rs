//! Words written on each day, whatever they were written in.

use serde::{Deserialize, Serialize};

/// Days kept.
const MAX_DAYS: usize = 400;

/// `(day, words)`, oldest first. Days count from 1 January 1970.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Days(Vec<(u32, u32)>);

impl Days {
    /// Put damaged or hand-made data in order.
    pub fn tidy(&mut self) {
        self.0.sort_unstable_by_key(|d| d.0);
        self.0.dedup_by_key(|d| d.0);
        let extra = self.0.len().saturating_sub(MAX_DAYS);
        self.0.drain(..extra);
    }

    /// `more` words on `day`. Taking words out again counts against the day, down to nothing.
    pub fn add(&mut self, day: u32, more: i64) {
        let sum = |n: u32| u32::try_from((i64::from(n) + more).max(0)).unwrap_or(u32::MAX);
        match self.0.iter_mut().find(|d| d.0 == day) {
            Some(d) => d.1 = sum(d.1),
            None if more > 0 => {
                self.0.push((day, sum(0)));
                self.tidy();
            }
            None => {}
        }
    }

    /// Add the words of `other`, day by day.
    pub fn join(&mut self, other: &Days) { other.0.iter().for_each(|d| self.add(d.0, i64::from(d.1))) }

    pub fn on(&self, day: u32) -> u32 { self.0.iter().find(|d| d.0 == day).map_or(0, |d| d.1) }

    /// The last `n` days, today last.
    pub fn last(&self, today: u32, n: u32) -> Vec<u32> { (0..n).rev().map(|b| today.checked_sub(b).map_or(0, |d| self.on(d))).collect() }

    /// Days in a row with something written. Today may still be empty.
    pub fn streak(&self, today: u32) -> u32 {
        let mut day = if self.on(today) > 0 { Some(today) } else { today.checked_sub(1) };
        let mut n = 0;
        while let Some(d) = day.filter(|d| self.on(*d) > 0) {
            n += 1;
            day = d.checked_sub(1);
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_add_up_and_come_off() {
        let mut d = Days::default();
        d.add(10, 50);
        d.add(10, -20);
        assert_eq!(d.on(10), 30);
        d.add(10, -90);
        assert_eq!(d.on(10), 0);
        d.add(11, -5);
        assert_eq!(d, Days(vec![(10, 0)]), "an empty day isn't noted");
        d.add(11, 5);
        d.add(12, 5);
        assert_eq!((d.streak(12), d.streak(13), d.streak(14)), (2, 2, 0));
        assert_eq!(d.last(12, 4), [0, 0, 5, 5]);
        for i in 0..900 {
            d.add(i, 1);
        }
        assert_eq!(d.0.len(), MAX_DAYS);
    }
}
