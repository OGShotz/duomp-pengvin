//! Where a friend's name stands on the screen. It goes with their character as it is drawn, and evenly: the place that
//! is worked out from their messages shakes by some centimetres, which shows much more in a name than in a character.
//! And it goes out behind walls. How that is looked for, and what doesn't count as a wall, is from FasterMP
//! (nameplates.rs, GPL-3.0-or-later).
use std::collections::BTreeMap;

use crate::game::{self, Entity, call, exists, f, unf, xy, yes};
use crate::link::Id;
use crate::motion::distance;

/// Farther off the name is what they are found by, so it shows through anything.
const WALLS: f32 = 60.0;
const LOOK_MS: f64 = 120.0;
const FADE_MS: f64 = 150.0;
const HEAD: f32 = 0.6;

#[derive(Clone, Copy)]
struct Tag {
    at: [f32; 3],
    when: f64,
    looked: f64,
    seen: bool,
    alpha: f32,
}

#[derive(Default)]
pub struct Tags(BTreeMap<Id, Tag>);

impl Tags {
    /// Where the name of player `id` goes, and how much of it shows. `said` is where their messages say they are.
    pub fn place(&mut self, now: f64, id: Id, said: [f32; 3], vel: [f32; 3], body: Option<Entity>) -> ([f32; 3], f32) {
        let body = body.filter(|e| game::alive(*e));
        let drawn = body.map(game::position).filter(|p| distance(*p, said) < 8.0);
        let looks = |at: [f32; 3]| clear(at, body);
        self.step(now, id, drawn.unwrap_or(said), vel, looks)
    }

    fn step(&mut self, now: f64, id: Id, to: [f32; 3], vel: [f32; 3], looks: impl Fn([f32; 3]) -> bool) -> ([f32; 3], f32) {
        let new = Tag { at: to, when: now, looked: f64::MIN, seen: true, alpha: 1.0 };
        let fresh = self.0.get(&id).is_none_or(|t| now - t.when > 500.0 || distance(t.at, to) > 6.0);
        let t = self.0.entry(id).or_insert(new);
        if fresh { *t = new }
        let gone = (now - t.when).clamp(0.0, 100.0);
        let (dt, share) = ((gone / 1000.0) as f32, (1.0 - (-gone / 80.0).exp()) as f32);
        t.at = std::array::from_fn(|i| {
            let on = t.at[i] + vel[i] * dt;
            on + (to[i] - on) * share
        });
        t.when = now;
        if now - t.looked >= LOOK_MS {
            (t.looked, t.seen) = (now, looks(to));
            if fresh { t.alpha = t.seen.into() }
        }
        let step = (gone / FADE_MS) as f32;
        t.alpha = (t.alpha + if t.seen { step } else { -step }).clamp(0.0, 1.0);
        (t.at, t.alpha)
    }
}

/// A colour with only so much of it showing.
pub fn faded(rgba: u32, alpha: f32) -> u32 {
    rgba & !0xFF | ((rgba & 0xFF) as f32 * alpha.clamp(0.0, 1.0)).round() as u32
}

/// Whether nothing stands between the camera and their head. Yes, too, when that can't be told.
fn clear(at: [f32; 3], body: Option<Entity>) -> bool {
    const LINE: &str = "START_EXPENSIVE_SYNCHRONOUS_SHAPE_TEST_LOS_PROBE";
    const MET: &str = "GET_SHAPE_TEST_RESULT";
    let Some(me) = game::once("player", Entity::default(), game::player) else { return true };
    if distance(game::position(me), at) > WALLS || !exists(LINE) || !exists(MET) {
        return true;
    }
    let Some((eye, _)) = crate::moves::view() else { return true };
    let head = [at[0], at[1], at[2] + HEAD];
    let mine = game::ride(me).map(|r| r.0);
    let but = mine.unwrap_or(me);
    let test = call(LINE, &[xy(eye), f(eye[2]), xy(head), f(head[2]), u64::from(u32::MAX), but.lo, but.hi, 7])[0] & 0xFFFF_FFFF;
    let [mut hit, mut end, mut normal, mut what] = [const { game::Aligned([0; 2]) }; 4];
    let done = call(MET, &[test, &raw mut hit.0 as u64, &raw mut end.0 as u64, &raw mut normal.0 as u64, &raw mut what.0 as u64, 0]);
    if done[0] as u32 != 2 || !yes([hit.0[0], 0]) {
        return true;
    }
    let met = [unf(end.0[0]), unf(end.0[0] >> 32), unf(end.0[1])];
    let what = Entity { lo: what.0[0], hi: what.0[1] }.some();
    let theirs = || body.and_then(game::ride).map(|r| r.0);
    reaches(met, head, what.is_some(), what.is_some_and(|w| Some(w) == body || w == me || Some(w) == mine || Some(w) == theirs()))
}

/// A line that ends where it was to go has met nothing: a hat, a raised hand, or for the map only the very place.
fn reaches(met: [f32; 3], head: [f32; 3], thing: bool, theirs: bool) -> bool {
    theirs || !met.iter().all(|v| v.is_finite()) || distance(met, head) <= if thing { 0.45 } else { 0.12 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_goes_evenly_with_one_whose_place_shakes() {
        let (mut t, mut last, mut worst, mut raw) = (Tags::default(), None::<f32>, 0.0f32, (0.0f32, None::<f32>));
        for frame in 0..600u32 {
            let now = f64::from(frame) * 16.667;
            let shake = if frame % 4 < 2 { 0.06 } else { -0.06 };
            let real = (now / 1000.0) as f32 * 12.0;
            let ([x, ..], a) = t.step(now, 1, [real + shake, 0.0, 5.0], [12.0, 0.0, 0.0], |_| true);
            assert!((x - real).abs() < 0.05 || frame < 30, "{x} for {real}");
            assert_eq!(a, 1.0);
            if let Some(l) = last { worst = worst.max((x - l - 0.2).abs()) }
            if let Some(l) = raw.1 { raw.0 = raw.0.max((real + shake - l - 0.2).abs()) }
            (last, raw.1) = (Some(x), Some(real + shake));
        }
        assert!(worst < raw.0 / 4.0, "{worst} of {}", raw.0);
        // Put elsewhere, it is there at once.
        assert_eq!(t.step(10_016.0, 1, [900.0, 0.0, 5.0], [0.0; 3], |_| true).0, [900.0, 0.0, 5.0]);
    }

    #[test]
    fn behind_a_wall_it_goes_out_and_comes_back_without_blinking() {
        let mut t = Tags::default();
        let mut alpha = |frame: u32, clear: bool| t.step(f64::from(frame) * 16.0, 2, [0.0; 3], [0.0; 3], |_| clear).1;
        assert_eq!(alpha(0, true), 1.0);
        let out: Vec<f32> = (1..30).map(|i| alpha(i, false)).collect();
        assert!(out[0] == 1.0 && out[12] < 0.9 && out[12] > 0.0 && out[28] == 0.0, "{out:?}");
        let back: Vec<f32> = (30..60).map(|i| alpha(i, true)).collect();
        assert!(back[29] == 1.0 && back.windows(2).all(|w| w[1] >= w[0]), "{back:?}");
        assert_eq!(t.step(0.0, 3, [0.0; 3], [0.0; 3], |_| false).1, 0.0, "met behind a wall");
    }

    #[test]
    fn only_something_on_the_way_is_a_wall() {
        let head = [10.0, 0.0, 1.6];
        assert!(!reaches([5.0, 0.0, 1.5], head, false, false) && !reaches([5.0, 0.0, 1.5], head, true, false));
        assert!(reaches([5.0, 0.0, 1.5], head, true, true) && reaches([9.7, 0.0, 1.6], head, true, false));
        assert!(!reaches([9.7, 0.0, 1.6], head, false, false), "the wall they lean on");
        assert_eq!((faded(0xFFB3_D1FF, 0.5), faded(0x0000_00C0, 0.0)), (0xFFB3_D180, 0));
    }
}
