//! What makes a game stumble: the worst turn of the main loop, and what it was busy with. A mean hides it.
use std::time::Instant;

const SPAN: f32 = 10.0;

type Parts = Vec<(&'static str, f32)>;

pub(crate) struct Turns {
    mark: Instant,
    now: Parts,
    /// The worst turn of the ten seconds before, and the one since then.
    worst: [Parts; 2],
    since: Instant,
    /// Milliseconds from reading keys and mouse until the picture that shows it is handed to the screen: a mean of the
    /// last ones, and the worst of the ten seconds before and since then.
    answer: [f32; 3],
}

impl Turns {
    pub fn new() -> Self {
        Self { mark: Instant::now(), now: Vec::new(), worst: Default::default(), since: Instant::now(), answer: [0.0; 3] }
    }

    /// Somebody pressed or moved something at that moment, and the picture that knows of it is on its way.
    pub fn answered(&mut self, since: Instant) {
        let time = since.elapsed().as_secs_f32() * 1e3;
        let mean = &mut self.answer[0];
        *mean = if *mean == 0.0 { time } else { *mean + (time - *mean) * 0.1 };
        self.answer[2] = self.answer[2].max(time);
    }

    /// The time since the last call went into this. `waited` milliseconds of it were spent asleep.
    pub fn part(&mut self, name: &'static str, waited: f32) {
        let time = (self.mark.elapsed().as_secs_f32() * 1e3 - waited).max(0.0);
        self.mark = Instant::now();
        match self.now.iter_mut().find(|p| p.0 == name) {
            Some(part) => part.1 += time,
            None => self.now.push((name, time)),
        }
    }

    /// What this turn was busy with so far.
    pub fn busy(&self) -> &[(&'static str, f32)] {
        &self.now
    }

    /// A turn is over. One that nobody could have noticed doesn't count.
    pub fn end(&mut self, counts: bool) {
        if self.since.elapsed().as_secs_f32() > SPAN {
            self.worst.swap(0, 1);
            self.worst[1].clear();
            self.answer = [self.answer[0], self.answer[2], 0.0];
            self.since = Instant::now();
        }
        if counts && sum(&self.now) > sum(&self.worst[1]) {
            std::mem::swap(&mut self.worst[1], &mut self.now);
        }
        self.now.clear();
        self.mark = Instant::now();
    }

    pub fn words(&self) -> String {
        let [old, new] = &self.worst;
        let worst = if sum(old) > sum(new) { old } else { new };
        let mut parts: Parts = worst.iter().filter(|p| p.1 >= 0.1).copied().collect();
        parts.sort_by(|a, b| b.1.total_cmp(&a.1));
        let parts: Vec<String> = parts.iter().map(|p| format!("{} {:.1}", p.0, p.1)).collect();
        let mut out = if parts.is_empty() { String::new() } else { format!("\nworst turn in 10 s {:.1} ms: {}", sum(worst), parts.join(", ")) };
        let [mean, old, new] = self.answer;
        if old.max(new) > 0.0 {
            // What the graphics card and the screen take comes on top, and only the card's part is known.
            out += &format!("\nfrom keys and mouse to the picture handed over {mean:.1} ms, worst {:.1}", old.max(new));
        }
        out
    }
}

fn sum(parts: &Parts) -> f32 {
    parts.iter().map(|p| p.1).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_worst() {
        let mut t = Turns::new();
        for ms in [1, 12, 2] {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            t.part("ticks", 0.0);
            t.part("picture", 0.0);
            t.end(true);
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
        t.part("ticks", 0.0);
        t.end(false);
        let ms = sum(&t.worst[1]);
        assert!((12.0..30.0).contains(&ms) && t.words().contains("ms: ticks "), "{}", t.words());
    }
}
