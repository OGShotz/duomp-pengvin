//! How long the messages of each player are under way: half of what the connection says for there and back. What a
//! message tells is that much older than it looks, so the players, their cars and everything they share are shown
//! that much further on. The idea, and that only half of it is good on foot, are from FasterMP's puppets.rs (lead).
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::link::{Id, MOST_PLAYERS, Status};

/// Beyond this a guess is worse than being late.
const MOST_MS: f64 = 185.0;
/// How much it changes in a millisecond, so nothing jumps.
const PACE: f64 = 0.06;

static TRIP: [AtomicU32; MOST_PLAYERS] = [const { AtomicU32::new(0) }; MOST_PLAYERS];

/// The way of player `id`'s messages to here, in milliseconds. 0: not known, or not to be made up for.
pub fn of(id: Id) -> f64 {
    TRIP.get(usize::from(id)).map_or(0.0, |t| f64::from(f32::from_bits(t.load(Relaxed))))
}

fn nearer(was: f64, to: f64, gone: f64) -> f64 { was + (to - was).clamp(-PACE * gone, PACE * gone) }

/// Once per frame, `gone` milliseconds after the last.
pub fn tick(on: bool, s: &Status, gone: f64) {
    for (t, way) in TRIP.iter().zip(s.ways) {
        let to = way.filter(|_| on && s.connected).map_or(0.0, |w| f64::from(w).clamp(0.0, MOST_MS));
        t.store((nearer(f64::from(f32::from_bits(t.load(Relaxed))), to, gone.clamp(0.0, 100.0)) as f32).to_bits(), Relaxed);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_ping_that_jumps_moves_nothing_at_once() {
        let mut at = 0.0;
        (0..60).for_each(|_| at = super::nearer(at, 80.0, 16.0));
        assert!((57.0..58.0).contains(&at), "{at}");
        (0..60).for_each(|_| at = super::nearer(at, 80.0, 16.0));
        assert_eq!(at, 80.0);
        assert_eq!(super::nearer(at, 0.0, 10.0), 79.4);
        assert_eq!(super::of(200), 0.0);
    }
}
