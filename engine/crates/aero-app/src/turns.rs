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
    /// Milliseconds from one picture to the next, for the last ones, and how much of it was spent asleep.
    gaps: std::collections::VecDeque<[f32; 2]>,
    shown: Option<Instant>,
    /// What one picture's turns were busy with, as a mean that follows slowly.
    usual: Parts,
    sum: Parts,
}

/// Pictures that `gaps` remembers: some seconds.
const GAPS: usize = 512;

impl Turns {
    pub fn new() -> Self {
        Self { mark: Instant::now(), now: Vec::new(), worst: Default::default(), since: Instant::now(), answer: [0.0; 3], gaps: Default::default(), shown: None, usual: Vec::new(), sum: Vec::new() }
    }

    /// A picture went to the screen, and this turn slept `waited` milliseconds for the graphics card or the screen.
    pub fn shown(&mut self, waited: f32) {
        let now = Instant::now();
        // After a while without any, the time since the last one says nothing about how fast they come.
        if let Some(gap) = self.shown.replace(now).map(|last| (now - last).as_secs_f32() * 1e3).filter(|gap| *gap < 1000.0) {
            if self.gaps.len() == GAPS {
                self.gaps.pop_front();
            }
            self.gaps.push_back([gap, waited.min(gap)]);
            for &(name, time) in &self.sum {
                match self.usual.iter_mut().find(|p| p.0 == name) {
                    Some(part) => part.1 += (time - part.1) * 0.02,
                    None => self.usual.push((name, time)),
                }
            }
        }
        self.sum.clear();
    }

    /// What the player sees of it all: how many pictures come each second, and how evenly.
    fn pace(&self) -> String {
        if self.gaps.len() < 30 {
            return String::new();
        }
        let count = self.gaps.len();
        let [whole, asleep] = self.gaps.iter().fold([0.0; 2], |sum, g| [sum[0] + g[0], sum[1] + g[1]]);
        let mut gaps: Vec<f32> = self.gaps.iter().map(|g| g[0]).collect();
        gaps.sort_by(|a, b| b.total_cmp(a));
        let worst = gaps.iter().take(count.div_ceil(100));
        let low = 1000.0 * count.div_ceil(100) as f32 / worst.sum::<f32>();
        format!("\n{:.0} pictures a second, {low:.0} in the slowest hundredth, longest gap {:.1} ms. Each waits {:.1} ms and takes the processor {:.1}: {}", 1000.0 * count as f32 / whole, gaps[0], asleep / count as f32, (whole - asleep) / count as f32, list(&self.usual, 0.05))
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
        for &(name, time) in &self.now {
            match self.sum.iter_mut().find(|p| p.0 == name) {
                Some(part) => part.1 += time,
                None => self.sum.push((name, time)),
            }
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
        let parts = list(worst, 0.1);
        let mut out = if parts.is_empty() { String::new() } else { format!("\nworst turn in 10 s {:.1} ms: {parts}", sum(worst)) };
        out.insert_str(0, &self.pace());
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

/// Those that took at least so many milliseconds, the longest first.
fn list(parts: &Parts, least: f32) -> String {
    let mut parts: Parts = parts.iter().filter(|p| p.1 >= least).copied().collect();
    parts.sort_by(|a, b| b.1.total_cmp(&a.1));
    parts.iter().map(|p| format!("{} {:.1}", p.0, p.1)).collect::<Vec<_>>().join(", ")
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

    #[test]
    fn tells_how_evenly_pictures_come() {
        let mut t = Turns::new();
        assert!(!t.words().contains("pictures a second"), "nothing to tell yet");
        t.gaps.extend((0..200).map(|i| if i % 100 == 0 { [50.0, 10.0] } else { [10.0, 6.0] }));
        let words = t.words();
        assert!(words.contains("96 pictures a second, 20 in the slowest hundredth, longest gap 50.0 ms"), "{words}");
    }
}
