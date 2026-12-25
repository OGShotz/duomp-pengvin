//! How fast the connection may send. What comes with it is made for downloads: it halves its pace with each packet that
//! gets lost, and takes many ways there and back to dare more. Over a long way with a loss now and then it never came up
//! again: with a ping of 250 and one packet in a hundred lost, 40 in a hundred of what a game sends arrived, 0.8 s late.
//! With this 99 do, as late as the way is long (measured with a pretend line, 25 December 2026).
//!
//! A game sends a small and even stream, and what is late is worth nothing. So a lost packet now and then changes
//! nothing here. Only when much is lost, or everything takes ever longer to arrive, does the line carry no more: then
//! it goes down to what got through.
use std::any::Any;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iroh::endpoint::{Controller, ControllerFactory, RttEstimator};

const START: u64 = 128 * 1024;
const LEAST: u64 = 24 * 1024;
const MOST: u64 = 384 * 1024;
/// Of a hundred packets so many may be lost.
const LOST: f64 = 0.10;
const LOOK: Duration = Duration::from_millis(250);
/// The shortest way is looked for anew after this long, as the line may go another way.
const ANEW: Duration = Duration::from_secs(20);
/// So many looks in a row have to be bad.
const BAD: u8 = 2;

#[derive(Clone, Debug)]
struct Even {
    window: u64,
    mtu: u64,
    since: Option<Instant>,
    came: u64,
    lost: u64,
    /// The shortest way there and back, and the shortest since the last look.
    least: Duration,
    least_at: Option<Instant>,
    now: Duration,
    bad: u8,
}

impl Even {
    fn new(mtu: u16) -> Even {
        Even { window: START, mtu: mtu.into(), since: None, came: 0, lost: 0, least: Duration::MAX, least_at: None, now: Duration::MAX, bad: 0 }
    }

    fn came(&mut self, now: Instant, bytes: u64, way: Duration) {
        self.came += bytes;
        self.now = self.now.min(way);
        if way < self.least || self.least_at.is_none_or(|t| now.duration_since(t) > ANEW) {
            (self.least, self.least_at) = (way, Some(now));
        }
        let took = now.duration_since(*self.since.get_or_insert(now));
        if took < way.max(LOOK) {
            return;
        }
        let much = self.lost > 6 * self.mtu && self.lost as f64 > LOST * (self.lost + self.came) as f64;
        let waits = self.now > self.least.mul_f64(1.3) + Duration::from_millis(50);
        self.bad = if much || waits { self.bad.saturating_add(1) } else { 0 };
        if self.bad >= BAD {
            let through = self.came as f64 / took.as_secs_f64() * self.least.as_secs_f64().max(0.02);
            self.window = ((through * if waits { 0.9 } else { 1.05 }) as u64).clamp(LEAST, self.window.max(LEAST));
        } else if self.bad == 0 {
            self.window = (self.window + self.window / 4 + self.mtu).min(MOST);
        }
        (self.since, self.came, self.lost, self.now) = (Some(now), 0, 0, Duration::MAX);
    }
}

impl Controller for Even {
    fn on_ack(&mut self, now: Instant, _sent: Instant, bytes: u64, _number: u64, _idle: bool, way: &RttEstimator) {
        self.came(now, bytes, way.get());
    }
    fn on_congestion_event(&mut self, _now: Instant, _sent: Instant, all: bool, _marked: bool, lost: u64, _number: u64) {
        self.lost += lost;
        if all {
            self.window = LEAST;
        }
    }
    fn on_mtu_update(&mut self, mtu: u16) {
        self.mtu = mtu.into();
    }
    fn window(&self) -> u64 {
        self.window
    }
    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }
    fn initial_window(&self) -> u64 {
        START
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[derive(Debug)]
pub struct Evenly;
impl ControllerFactory for Evenly {
    fn build(self: Arc<Self>, _now: Instant, mtu: u16) -> Box<dyn Controller> {
        Box::new(Even::new(mtu))
    }
}

/// What waits to go out at most: a tenth of a second or two. When it is full the oldest makes room, as it is worth
/// least by then.
pub const WAITS: usize = 24 * 1024;

const BODY: u8 = 62;
const CARS: u8 = 2;
const PEOPLE: u8 = 5;

/// Whether a message still goes when only `room` bytes are left for what waits: the bodies of people in the street
/// are the first to stay behind, then those of players, then the street itself. Players, their voices and all that is
/// told only once always go.
pub fn goes(message: &[u8], room: usize) -> bool {
    let taken = WAITS.saturating_sub(room);
    // One that is for a single player has their address before it.
    let message = match message {
        [crate::state::kind::TO, _, rest @ ..] => rest,
        all => all,
    };
    let most = match message {
        [BODY, 2, ..] => WAITS / 4,
        [BODY, ..] => WAITS / 2,
        [CARS, ..] | [PEOPLE, 0, ..] => WAITS * 3 / 4,
        _ => return true,
    };
    taken <= most
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends `rate` bytes a second over a line of `way` ms there and back that loses `loss` and carries `room` bytes a
    /// second: the window afterwards.
    fn after(way: u64, loss: f64, rate: u64, room: u64) -> u64 {
        let (mut c, began) = (Even::new(1200), Instant::now());
        let (mut seed, mut waits) = (5u32, 0.0f64);
        for i in 0..2400u64 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let now = began + Duration::from_millis(i * 16);
            // What doesn't fit through waits before it, up to 200 ms, and is lost beyond.
            let sends = (rate * 16 / 1000).min(c.window() * 16 / (way + waits as u64));
            waits = (waits - 16.0).max(0.0);
            let takes = sends as f64 / room as f64 * 1000.0;
            let over = waits + takes > 200.0;
            waits += if over { 0.0 } else { takes };
            if over || f64::from(seed >> 8) / f64::from(1u32 << 24) < loss {
                c.on_congestion_event(now, now, false, false, sends, 0);
            } else {
                c.came(now, sends, Duration::from_millis(way + waits as u64));
            }
        }
        c.window()
    }

    #[test]
    fn a_lost_packet_now_and_then_changes_nothing_and_a_full_line_does() {
        for (way, loss) in [(40, 0.0), (250, 0.01), (300, 0.02), (300, 0.05)] {
            assert_eq!(after(way, loss, 170_000, 10_000_000), MOST, "{way} ms, {loss} lost");
        }
        // Room for 60 KB a second only: what goes over then is about that, not the 170 that were to go.
        let window = after(250, 0.005, 170_000, 60_000);
        assert!((LEAST..45_000).contains(&window), "{window}");
        // And it comes up again once there is room.
        let mut c = Even::new(1200);
        c.on_congestion_event(Instant::now(), Instant::now(), true, false, 9000, 0);
        assert_eq!(c.window(), LEAST);
        let began = Instant::now();
        (0..400).for_each(|i| c.came(began + Duration::from_millis(i * 16), 1500, Duration::from_millis(200)));
        assert_eq!(c.window(), MOST);
    }

    #[test]
    fn what_matters_least_stays_behind_first() {
        assert_eq!((BODY, PEOPLE), (crate::pose::TAG, crate::people::TAG));
        let kinds: [&[u8]; 6] = [&[BODY, 2, 0], &[crate::state::kind::TO, 3, BODY, 1], &[PEOPLE, 0], &[CARS, 0], &[1, 0], &[crate::voice::TAG, 1]];
        let left = |room: usize| kinds.map(|k| goes(k, room));
        assert_eq!(left(WAITS), [true; 6]);
        assert_eq!(left(WAITS * 5 / 8), [false, true, true, true, true, true]);
        assert_eq!(left(WAITS * 3 / 8), [false, false, true, true, true, true]);
        assert_eq!(left(0), [false, false, false, false, true, true]);
    }
}
