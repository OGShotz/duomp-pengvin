//! The wheel, the gas, the brake and the handbrake as the driver in the other game holds them, for the copy of
//! their car. Without them (an older version, or a car without such controls) they are worked out from how it moves.
//!
//! Where the game keeps them, and that they can be read as well as set, is from FasterMP (carinput.rs,
//! GPL-3.0-or-later), which has it from GotTwoApples by TideOPL (GPL-3.0-or-later).
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use super::Entity;
use super::theirs::{BRAKE, HANDBRAKE, STEERING, THROTTLE};
use crate::signals::TAG;
use crate::world;

const PEDALS: u8 = 4;
/// Told this often while they move, and still told now and then while they don't.
const EACH_MS: f64 = 33.0;
const STILL_MS: f64 = 200.0;
/// Longer without a word, and the copy goes by its movement again.
const OLD_MS: u128 = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pedals {
    /// 1 is full left.
    pub steer: f32,
    /// Below 0 it reverses.
    pub gas: f32,
    pub brake: f32,
    pub hand: bool,
}

const FETCH: usize = 0x4EC_2DA0;
const FETCH_IS: [u8; 16] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xD6, 0x4C, 0x89, 0xC2, 0x4C];

pub fn read(e: Entity) -> Option<Pedals> {
    static SAME: OnceLock<bool> = OnceLock::new();
    let base = world::base()?;
    if !*SAME.get_or_init(|| world::bytes(base + FETCH, 16).is_some_and(|b| b == FETCH_IS)) || !super::theirs::on_road(e) {
        return None;
    }
    crate::safely::locked(|| {
        let controls = world::controls_of(e)?;
        let one = |which: u64| {
            #[repr(C, align(16))]
            struct Value([u32; 4]);
            let mut value = Value([f32::NAN.to_bits(), 0, 0, 0]);
            // SAFETY: the game's own look-up, checked above, with the lock its callers hold; it writes eight bytes
            // of `value` whatever it finds.
            unsafe { crate::safely::call("reading the pedals of a car", base + FETCH, [controls as u64, &raw mut value as u64, which]) }?;
            Some(f32::from_bits(value.0[0])).filter(|v| value.0[1] & 0xFF == 0 && v.is_finite())
        };
        Some(Pedals {
            steer: one(STEERING)?.clamp(-1.0, 1.0),
            gas: one(THROTTLE)?.clamp(-1.0, 1.0),
            brake: one(BRAKE)?.clamp(0.0, 1.0),
            hand: one(HANDBRAKE)? > 0.0,
        })
    })?
}

#[derive(Default)]
pub struct Told {
    last: Option<[u8; 4]>,
    at: f64,
    number: u32,
}

impl Told {
    pub fn due(&mut self, now: f64, me: u32, p: Pedals) -> Option<Vec<u8>> {
        let small = |v: f32| (v * 127.0).round() as i8 as u8;
        let is = [small(p.steer), small(p.gas), (p.brake * 255.0).round() as u8, p.hand.into()];
        let gap = if self.last == Some(is) { STILL_MS } else { EACH_MS };
        // Half a frame early is better than a whole one late.
        if now - self.at < gap - 4.0 && self.last.is_some() {
            return None;
        }
        (self.last, self.at, self.number) = (Some(is), now, self.number.wrapping_add(1));
        let mut b = vec![TAG, PEDALS];
        b.extend(me.to_le_bytes());
        b.extend(self.number.to_le_bytes());
        b.extend(is);
        Some(b)
    }
}

/// From whom, its number, and what they hold.
pub fn decode(b: &[u8]) -> Option<(u32, u32, Pedals)> {
    let b: &[u8; 14] = b.try_into().ok()?;
    let long = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let small = |v: u8| (f32::from(v as i8) / 127.0).clamp(-1.0, 1.0);
    (b[..2] == [TAG, PEDALS] && b[13] <= 1)
        .then(|| (long(2), long(6), Pedals { steer: small(b[10]), gas: small(b[11]), brake: f32::from(b[12]) / 255.0, hand: b[13] == 1 }))
}

static GIVEN: Mutex<Vec<(Entity, Pedals, Instant)>> = Mutex::new(Vec::new());

/// What the driver of this copy holds now.
pub fn give(e: Entity, p: Pedals) {
    let mut all = GIVEN.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|g| g.0 != e && g.2.elapsed().as_millis() < OLD_MS);
    all.push((e, p, Instant::now()));
}
pub(super) fn of(e: Entity) -> Option<Pedals> {
    let all = GIVEN.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|g| g.0 == e && g.2.elapsed().as_millis() < OLD_MS).map(|g| g.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_held_comes_over_and_is_told_no_more_than_needed() {
        let (mut t, mut p) = (Told::default(), Pedals { steer: -0.5, gas: 1.0, brake: 0.25, hand: true });
        let b = t.due(1000.0, 77, p).unwrap();
        let (from, number, got) = decode(&b).unwrap();
        assert_eq!((from, number, got.gas, got.hand), (77, 1, 1.0, true));
        assert!((got.steer + 0.5).abs() < 0.01 && (got.brake - 0.25).abs() < 0.01);
        let told = (1..=600).filter(|i| t.due(1000.0 + f64::from(*i) * 16.0, 77, p).is_some()).count();
        assert!((45..=50).contains(&told), "{told} in ten seconds while nothing moves");
        let told = (1..=600).filter(|i| { p.steer = (*i as f32 * 0.02).sin(); t.due(11_000.0 + f64::from(*i) * 16.0, 77, p).is_some() }).count();
        assert!((240..=312).contains(&told), "{told} in ten seconds while it steers");
        assert!(decode(&b[..13]).is_none() && decode(&[&b[..], &[0]].concat()).is_none());
    }

    #[test]
    fn old_ones_are_not_gone_by() {
        let e = Entity { lo: 0xBED, hi: 0xA15 };
        assert!(of(e).is_none());
        give(e, Pedals { gas: 0.5, ..Pedals::default() });
        assert_eq!(of(e).unwrap().gas, 0.5);
        GIVEN.lock().unwrap().iter_mut().filter(|g| g.0 == e).for_each(|g| g.2 = Instant::now().checked_sub(std::time::Duration::from_millis(600)).unwrap());
        assert!(of(e).is_none());
    }
}
