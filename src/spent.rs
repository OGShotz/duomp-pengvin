use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum Part {
    Cars,
    People,
    Others,
    Doors,
    Rest,
}
const NAMES: [&str; 5] = ["cars", "people", "others", "doors", "rest"];

struct Spent {
    part: Part,
    since: Option<Instant>,
    frame: [f32; 5],
    mean: [f32; 5],
    most: f32,
    last: Option<Instant>,
    span: Span,
}
static SPENT: Mutex<Spent> = Mutex::new(NEW);
const NEW: Spent = Spent { part: Part::Rest, since: None, frame: [0.0; 5], mean: [0.0; 5], most: 0.0, last: None, span: ZERO };

/// Some minutes of play for the log: how long the game's pictures took, and how much of that was this mod. Whoever
/// reads the log after an evening can then tell a hitch of the game from one of ours.
struct Span {
    began: Option<Instant>,
    frames: u32,
    /// Pictures that took longer than HITCH, and those of them where we took at least half.
    hitches: [u32; 2],
    longest: f32,
    sum: [f32; 5],
    worst: [f32; 5],
}
const ZERO: Span = Span { began: None, frames: 0, hitches: [0; 2], longest: 0.0, sum: [0.0; 5], worst: [0.0; 5] };
const EVERY: Duration = Duration::from_secs(300);
const HITCH: f32 = 100.0;
/// Longer than this isn't a hitch but a pause, a loading screen or the player looking at another window.
const AWAY: f32 = 2000.0;

impl Span {
    /// `frame` is what we took of the picture that began at `last`, in us.
    fn add(&mut self, last: Option<Instant>, now: Instant, frame: &[f32; 5]) -> Option<String> {
        let began = *self.began.get_or_insert(now);
        let ms = now.saturating_duration_since(last?).as_secs_f32() * 1e3;
        if ms < AWAY {
            let ours: f32 = frame.iter().sum();
            self.frames += 1;
            self.longest = self.longest.max(ms);
            self.hitches[0] += u32::from(ms >= HITCH);
            self.hitches[1] += u32::from(ms >= HITCH && ours * 2e-3 >= ms);
            self.sum.iter_mut().zip(frame).for_each(|(s, f)| *s += f);
            if ours > self.worst.iter().sum() {
                self.worst = *frame;
            }
        }
        if now.saturating_duration_since(began) < EVERY {
            return None;
        }
        let w = std::mem::replace(self, Span { began: Some(now), ..ZERO });
        (w.frames > 0).then(|| w.line())
    }

    fn line(&self) -> String {
        let parts = |v: [f32; 5]| NAMES.iter().zip(v).map(|(n, us)| format!("{n} {:.1}", us / 1e3)).collect::<Vec<_>>().join(", ");
        let each = self.sum.map(|s| s / self.frames as f32);
        format!(
            "time: {} pictures, {} of them over {HITCH:.0} ms ({} by this mod), the longest {:.0} ms; this mod took {:.1} ms of each ({}), at most {:.1} ({})",
            self.frames, self.hitches[0], self.hitches[1], self.longest, each.iter().sum::<f32>() / 1e3, parts(each), self.worst.iter().sum::<f32>() / 1e3, parts(self.worst),
        )
    }
}

fn spent() -> MutexGuard<'static, Spent> {
    SPENT.lock().unwrap_or_else(|e| e.into_inner())
}

impl Spent {
    fn on(&mut self, part: Part, now: Instant) {
        crate::measure::PART.store(part as u8, std::sync::atomic::Ordering::Relaxed);
        if let Some(since) = self.since.replace(now) {
            self.frame[self.part as usize] += now.saturating_duration_since(since).as_secs_f32() * 1e6;
        }
        self.part = part;
    }

    fn end(&mut self, now: Instant) {
        self.on(Part::Rest, now);
        self.since = None;
    }

    /// A line for the log, now and then.
    fn next(&mut self, now: Instant) -> Option<String> {
        let frame = std::mem::take(&mut self.frame);
        crate::measure::frame(&frame);
        let last = self.last.replace(now);
        self.most = self.most.max(frame.iter().sum());
        for (m, f) in self.mean.iter_mut().zip(frame) {
            *m += (f - *m) * 0.05;
        }
        self.span.add(last, now, &frame)
    }

    fn line(&self) -> String {
        let parts: Vec<String> = NAMES.iter().zip(self.mean).map(|(n, m)| format!("{n} {m:.0}")).collect();
        format!("{:.0} us a frame ({}), most {:.0}", self.mean.iter().sum::<f32>(), parts.join(", "), self.most)
    }
}

pub fn on(part: Part) {
    crate::measure::set_tick(true);
    crate::measure::hook();
    spent().on(part, Instant::now());
}
pub fn end() {
    spent().end(Instant::now());
    crate::measure::set_tick(false);
}
/// A new picture begins; now and then this gives a line for the log.
pub fn next() -> Option<String> {
    spent().next(Instant::now())
}
pub fn line() -> String {
    spent().line()
}
pub fn told() {
    spent().most = 0.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_round_of_a_frame_counts_and_the_game_between_them_doesnt() {
        let began = Instant::now();
        let at = |us: u64| began + Duration::from_micros(us);
        let mut s = NEW;
        s.on(Part::Rest, at(0));
        s.on(Part::Cars, at(100));
        s.on(Part::People, at(400));
        s.end(at(450));
        s.on(Part::Rest, at(1450));
        s.on(Part::Cars, at(1460));
        s.end(at(1500));
        assert_eq!(s.frame.map(f32::round), [340.0, 50.0, 0.0, 0.0, 110.0]);
        assert_eq!(s.next(at(1500)), None);
        assert_eq!((s.most.round(), s.mean[0].round(), s.frame), (500.0, 17.0, [0.0; 5]));
        assert!(s.line().contains("cars 17, people 2") && s.line().ends_with("most 500"), "{}", s.line());
    }

    #[test]
    fn a_line_every_five_minutes_tells_our_hitches_from_the_games() {
        let mut now = Instant::now();
        let mut s = NEW;
        assert_eq!(s.next(now), None);
        let mut lines = Vec::new();
        // Each second: 29 pictures of 33 ms with 1 ms of ours, one of 43. Once a hitch of the game, once one of ours, once a pause.
        for second in 0..601u64 {
            for n in 0..30u64 {
                let (ours, all) = match (second, n) { (10, 3) => (1_000, 250_000), (20, 3) => (150_000, 180_000), (30, 3) => (1_000, 60_000_000), (_, 0) => (1_000, 43_000), _ => (1_000, 33_000) };
                s.on(Part::Cars, now);
                s.end(now + Duration::from_micros(ours));
                now += Duration::from_micros(all);
                lines.extend(s.next(now));
            }
        }
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains(", 2 of them over 100 ms (1 by this mod), the longest 250 ms; this mod took 1.0 ms of each (cars 1.0, people 0.0,"), "{}", lines[0]);
        assert!(lines[0].contains("at most 150.0 (cars 150.0,") && lines[1].contains(", 0 of them over") && lines[1].contains("at most 1.0 (cars 1.0"), "{lines:?}");
    }
}
