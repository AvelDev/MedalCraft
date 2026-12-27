//! When the pictures are taken: a part of the time between two of them, like the open shutter
//! of a camera. Times are in 100 ns of the performance counter.
const SECOND: i128 = 10_000_000;
/// After a longer break the lost pictures are left out.
const MOST_AT_ONCE: i64 = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// The current picture was seen for this part of the open time.
    Add(f32),
    /// The mixed picture is complete.
    Done,
    /// It would be the same as the last one.
    Same,
}

pub struct Shutter {
    fps: i64,
    open: f64,
    start: i64,
    /// Number of the picture that is being made; the first one is 1.
    number: i64,
    /// Everything until here is in it.
    since: i64,
    /// Pictures that a new one still changes: that of its time and the next.
    fresh: u8,
}

impl Shutter {
    pub fn new(fps: u32, open: f64, start: i64) -> Self {
        Self {
            fps: i64::from(fps.max(1)),
            open,
            start,
            number: 1,
            since: start,
            fresh: 2,
        }
    }

    fn end_of(&self, number: i64) -> i64 {
        self.start + (i128::from(number) * SECOND / i128::from(self.fps)) as i64
    }

    /// The end of the picture that is being made.
    pub fn next(&self) -> i64 {
        self.end_of(self.number)
    }

    /// Another picture is seen now; `advance` has to come first.
    pub fn changed(&mut self) {
        self.fresh = 2;
    }

    pub fn advance(&mut self, to: i64, mut act: impl FnMut(Step)) {
        let behind = (i128::from(to - self.next()) * i128::from(self.fps) / SECOND) as i64;
        if behind > MOST_AT_ONCE {
            self.number += behind;
            self.since = self.end_of(self.number - 1);
        }
        loop {
            let end = self.next();
            let length = (end - self.end_of(self.number - 1)) as f64 * self.open;
            let from = self.since.max(end - length as i64);
            let until = to.min(end);
            if until > from {
                act(Step::Add(((until - from) as f64 / length) as f32));
            }
            self.since = self.since.max(until);
            if to < end {
                return;
            }
            if self.open == 0.0 {
                act(Step::Add(1.0));
            }
            act(if self.fresh > 0 {
                Step::Done
            } else {
                Step::Same
            });
            self.fresh = self.fresh.saturating_sub(1);
            self.number += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(s: &mut Shutter, to: i64) -> Vec<Step> {
        let mut all = Vec::new();
        s.advance(to, |step| all.push(step));
        all
    }

    #[test]
    fn pictures_are_weighed_by_the_time_they_were_seen() {
        // 100 ms for a picture.
        let mut s = Shutter::new(10, 1.0, 0);
        assert_eq!(steps(&mut s, 250_000), [Step::Add(0.25)]);
        s.changed();
        assert_eq!(steps(&mut s, 1_000_000), [Step::Add(0.75), Step::Done]);
        // The next one is that picture alone, and then nothing is new.
        assert_eq!(steps(&mut s, 2_000_000), [Step::Add(1.0), Step::Done]);
        assert_eq!(steps(&mut s, 3_000_000), [Step::Add(1.0), Step::Same]);
        assert_eq!(s.next(), 4_000_000);
    }

    #[test]
    fn half_of_the_time_begins_in_the_middle() {
        let mut s = Shutter::new(10, 0.5, 0);
        assert_eq!(steps(&mut s, 400_000), []);
        assert_eq!(steps(&mut s, 750_000), [Step::Add(0.5)]);
        assert_eq!(steps(&mut s, 1_000_000), [Step::Add(0.5), Step::Done]);
    }

    #[test]
    fn without_mixing_the_last_picture_is_taken() {
        let mut s = Shutter::new(60, 0.0, 5);
        assert_eq!(steps(&mut s, 100), []);
        let end = s.next();
        assert_eq!(steps(&mut s, end), [Step::Add(1.0), Step::Done]);
    }

    #[test]
    fn the_pictures_never_drift_and_a_break_is_left_out() {
        let mut s = Shutter::new(144, 1.0, 7);
        let mut done = 0;
        for i in 1..=1000i64 {
            s.advance(7 + i * 10_000_000 / 1000, |step| {
                done += i32::from(!matches!(step, Step::Add(_)));
            });
        }
        assert_eq!(done, 144);
        let all = steps(&mut s, 7 + 60 * 10_000_000);
        assert!(all.len() < 12, "{all:?}");
        assert!(s.next() > 7 + 60 * 10_000_000);
    }
}
