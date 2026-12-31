//! How long the popup took to open, step by step: from the click on the icon until it can be seen. An opening that took
//! long leaves one line in PulseTray's own log on this PC, so "it did not open" can be told from "it opened late".
use std::time::{Duration, Instant};

/// Slower than this is worth a line.
const LATE: Duration = Duration::from_millis(700);

pub struct Opening {
    clicked: Instant,
    steps: Vec<(&'static str, Duration)>,
}

impl Opening {
    /// `clicked`: when the taskbar's message came.
    pub fn new(clicked: Instant) -> Self {
        Self { clicked, steps: vec![("queue", clicked.elapsed())] }
    }

    pub fn step(&mut self, name: &'static str) {
        self.steps.push((name, self.clicked.elapsed()));
    }

    /// "1840 ms: queue 12, awake 1310, ..." (each step's own share), or nothing when it was quick.
    pub fn late(&self) -> Option<String> {
        let total = self.steps.last()?.1;
        (total >= LATE).then(|| self.text())
    }

    fn text(&self) -> String {
        let mut before = Duration::ZERO;
        let mut parts = Vec::new();
        for (name, at) in &self.steps {
            parts.push(format!("{name} {}", at.saturating_sub(before).as_millis()));
            before = *at;
        }
        format!("opened {} ms after the click: {}", before.as_millis(), parts.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_opening_tells_where_the_time_went() {
        let ms = Duration::from_millis;
        let mut o = Opening::new(Instant::now());
        o.steps = vec![("queue", ms(40)), ("awake", ms(640)), ("shown", ms(655))];
        assert_eq!(o.late(), None);
        o.steps.push(("visible", ms(900)));
        assert_eq!(o.late().unwrap(), "opened 900 ms after the click: queue 40, awake 600, shown 15, visible 245");
    }
}
