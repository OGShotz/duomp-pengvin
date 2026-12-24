//! What a player has in the hand or on the back besides weapons: a bag, a cup, something to eat. It hangs on their
//! character in the friend's game too.
//!
//! The game makes each of them as an object of its own and hangs it on the player. Which ones, on which bone and how
//! they are turned is read from the game; the other game makes the same object and hangs it on the friend's character
//! the same way. What they do with it, such as the bite, isn't shown.
//!
//! After FasterMP (held.rs, stash_bag.rs, pool.rs; GPL-3.0-or-later): that bags and drinks are objects on the player,
//! where the game keeps what a thing hangs on, by which bone and how, how the turn of it becomes angles, and that an
//! object made out of the way may be hung on a copy.
//! Read in this build of the game besides: the first thing on somebody and the next one after it (0xB272A6, 0xB27590),
//! so not every object there is has to be looked through; angles are in radians (0x3C36AE1).
use std::sync::OnceLock;

use crate::game::{self, Entity, call, exists, f, xy};
use crate::motion::{distance, wrap};
use crate::{arms, people, safely, world};

pub(crate) const KIND: u8 = 4;
const MOST: usize = 4;
const LONG: usize = 22;
const HEAD: usize = 4;

const LOOK_MS: f64 = 200.0;
const AGAIN_MS: f64 = 1000.0;
const OVER_AGAIN_MS: f64 = 150.0;
const OVER_TIMES: u8 = 4;
const FRESH_MS: f64 = 3500.0;
const WORN: i16 = 535;
const ARM: f32 = 2.0;
const ABOVE: f32 = 20.0;
const APART: f32 = 5.0;
const COMES_MS: f64 = 10_000.0;
const TAKES_MS: f64 = 1000.0;
const TRIES: u8 = 3;
const GOES_MS: f64 = 120_000.0;
const ID_BOX: u64 = 0x8000_0004;

const MAKE: &str = "VI_CREATE_OBJECT_ASYNC";
const FIND: &str = "GET_CLOSEST_OBJECT_OF_TYPE";
const DELETE: &str = "DELETE_OBJECT";
const HANG: &str = "ATTACH_ENTITY_TO_ENTITY";
const LET_GO: &str = "DETACH_ENTITY";
const BONE_AT: &str = "GET_WORLD_POSITION_OF_ENTITY_BONE";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Thing {
    pub model: u64,
    pub bone: i16,
    pub off: [f32; 3],
    pub turn: [f32; 3],
}

impl Thing {
    fn like(&self, o: &Thing) -> bool {
        (self.model, self.bone) == (o.model, o.bone) && distance(self.off, o.off) < 0.03 && (0..3).all(|i| wrap(self.turn[i] - o.turn[i]).abs() < 0.15)
    }
}

fn alike(a: &[Thing], b: &[Thing]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.like(b))
}

const MM: f32 = 1000.0;
const TURNS: f32 = 10_000.0;

fn pack(count: u8, all: &[Thing]) -> Vec<u8> {
    let all = &all[..all.len().min(MOST)];
    let mut b = vec![people::TAG, KIND, count, all.len() as u8];
    for t in all {
        b.extend(t.model.to_le_bytes());
        b.extend(t.bone.to_le_bytes());
        t.off.iter().for_each(|v| b.extend(((v * MM).round() as i16).to_le_bytes()));
        t.turn.iter().for_each(|v| b.extend(((wrap(*v) * TURNS).round() as i16).to_le_bytes()));
    }
    b
}

fn unpack(b: &[u8]) -> Option<(u8, Vec<Thing>)> {
    let n = usize::from(*b.get(3)?);
    if b[..2] != [people::TAG, KIND] || n > MOST || b.len() != HEAD + n * LONG {
        return None;
    }
    let one = |b: &[u8]| {
        let word = |at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
        let three = |from: usize, by: f32| -> [f32; 3] { std::array::from_fn(|i| f32::from(word(from + i * 2)) / by) };
        let t = Thing { model: u64::from_le_bytes(b[..8].try_into().ok()?), bone: word(8), off: three(10, MM), turn: three(16, TURNS) };
        (t.model != 0 && t.bone >= -1 && distance(t.off, [0.0; 3]) <= ARM).then_some(t)
    };
    Some((b[2], b[HEAD..].chunks_exact(LONG).map(one).collect::<Option<_>>()?))
}

fn newer(n: u8, was: u8) -> bool {
    n.wrapping_sub(was) < 128
}

const BESIDE: usize = 0x4EF_D450;
const HUNG: usize = 0x4DE_6250;
const MODELS: usize = 0x76D_5C98;
const OBJECT: u32 = 4;

const CODE: [(usize, &[u8]); 10] = [
    (BESIDE, &[0xB8, 0x11, 5, 0, 0, 0x48, 0x8D, 0x15, 0x54, 0x1F, 0xCC, 5, 0xC4, 0xE2, 0x78, 0xF7, 0xC1, 0x4C, 0x69, 0xC0, 0x38, 2, 0, 0]),
    (HUNG, &[0xB8, 0x11, 5, 0, 0, 0x48, 0x8D, 0x15, 0x54, 0x91, 0xDD, 5, 0xC4, 0xE2, 0x78, 0xF7, 0xC1, 0x4C, 0x69, 0xC0, 0x38, 2, 0, 0]),
    (0xB2_72A6, &[0x48, 0x8B, 0x41, 0x18, 0x48, 0x85, 0xC0, 0x74, 0x5C, 0x48, 0x39, 0xD0]),
    (0xB2_7596, &[0x48, 0x89, 0xC8, 0x48, 0x8B, 0x49, 0x20, 0x48, 0x85, 0xC9, 0x74, 0x25, 0x4C, 0x89, 0xC6, 0x48, 0x89, 0xD7, 0x48, 0x39, 0xF9, 0x74, 0x16, 0x8B, 0x89, 0x9C, 0, 0, 0]),
    (0xAD_F7FE, &[0x48, 0x89, 0x5E, 0x10]),
    (0xAD_F80C, &[0xC5, 0xF9, 0x7E, 0x86, 0x48, 1, 0, 0]),
    (0xAD_F82F, &[0xC5, 0xF8, 0x28, 0x47, 0x20, 0xC5, 0xF8, 0x29, 0x46, 0x50, 0xC5, 0xF8, 0x28, 0x47, 0x30, 0xC5, 0xF8, 0x29, 0x46, 0x60]),
    (0xC5_1659, &[0x48, 0x8B, 0x40, 0x20, 0x48, 0x85, 0xC0, 0x74, 0x16, 0x8B, 0x48, 0x5C]),
    (0x523_F870, &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x57, 0xA7, 0xCF, 0xFF, 0x48, 0x85, 0xC0, 0x74, 0x0C, 0x48, 0x8B, 0x80, 8, 0x1F, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0xC3]),
    (0x4E9_29D0, &[0x81, 0xE1, 0xFF, 0xFF, 0x3F, 0, 0x81, 0xF9, 0xFF, 0xFF, 0x3F, 0]),
];

fn base() -> Option<usize> {
    static KNOWN: OnceLock<Option<usize>> = OnceLock::new();
    *KNOWN.get_or_init(|| {
        let base = world::base();
        let other = base.and_then(|b| CODE.iter().find(|(at, code)| world::code(b + at, code.len()).is_none_or(|c| c != *code)));
        if base.is_none() || other.is_some() {
            game::note(&format!("things in the hand: not in this build of the game, {:X?}", other.map(|o| o.0)));
            return None;
        }
        base
    })
}

fn word(at: usize) -> Option<u32> {
    world::read::<1>(at).map(|w| w[0])
}
fn long(at: usize) -> Option<u64> {
    world::read::<2>(at).map(|[lo, hi]| u64::from(lo) | u64::from(hi) << 32)
}
fn pointer(at: usize) -> Option<usize> {
    long(at).map(|p| p as usize).filter(|p| (0x1_0000..0x8000_0000_0000).contains(p))
}

fn look_up(name: &'static str, at: usize, id: u32) -> Option<usize> {
    // SAFETY: the game's own look-up, its bytes checked by `base`. It takes the number only, only reads, and gives 0
    // for anything it doesn't know.
    unsafe { safely::call(name, at, [id.into()]) }.map(|a| a as usize).filter(|a| *a != 0)
}

fn model_at(base: usize, item: usize) -> Option<u64> {
    let id = word(pointer(item + 0x20)? + 0x5C)? as usize & 0x3F_FFFF;
    let (table, size) = (pointer(base + MODELS)?, word(base + MODELS + 8)? as usize);
    long(pointer(table.checked_add(id.checked_mul(size)?)?)? + 0x60).filter(|m| *m != 0)
}

fn hung_on(on: Entity) -> Option<Vec<Thing>> {
    let base = base()?;
    let holder = world::place_of(on)?;
    let mut all = Vec::new();
    let Some(first) = look_up("the look-up of what is beside it", base + BESIDE, word(holder + 0x9C)?) else { return Some(all) };
    let mut next = pointer(first + 0x18);
    for _ in 0..64 {
        let Some(item) = next else { break };
        let id = word(item + 0x9C)?;
        let beside = look_up("the look-up of what is beside it", base + BESIDE, id)?;
        next = pointer(beside + 0x20);
        if word(item + 0x30)? & 0xFF != OBJECT || world::gun_by(id).is_some() {
            continue;
        }
        let Some(how) = look_up("the look-up of what it hangs on", base + HUNG, id).filter(|h| pointer(h + 0x10) == Some(holder)) else { continue };
        let (Some(at), Some(bone), Some(model)) = (world::read::<8>(how + 0x50), word(how + 0x148), model_at(base, item)) else { continue };
        let v = at.map(f32::from_bits);
        let t = Thing { model, bone: bone as i16, off: [v[0], v[1], v[2]], turn: angles([v[4], v[5], v[6], v[7]]) };
        if v.iter().all(|v| v.is_finite()) && distance(t.off, [0.0; 3]) <= ARM {
            all.push(t);
        }
    }
    all.sort_by_key(|t| (t.model, t.bone));
    all.truncate(MOST);
    Some(all)
}

fn angles([x, y, z, w]: [f32; 4]) -> [f32; 3] {
    [
        (2.0 * (y * z + w * x)).clamp(-1.0, 1.0).asin(),
        (2.0 * (w * y - x * z)).atan2(1.0 - 2.0 * (x * x + y * y)),
        (2.0 * (w * z - x * y)).atan2(1.0 - 2.0 * (x * x + z * z)),
    ]
}

pub fn at_trunk(me: [f32; 3], car: [f32; 3], heading: f32) -> bool {
    let d: [f32; 3] = std::array::from_fn(|i| me[i] - car[i]);
    let (sin, cos) = heading.sin_cos();
    let (right, ahead) = (d[0] * cos + d[1] * sin, d[1] * cos - d[0] * sin);
    right.abs() < 1.4 && (-4.5..-1.5).contains(&ahead) && d[2].abs() < 2.0
}

#[derive(Default)]
struct Mine {
    pace: crate::cars::Every,
    seen: Vec<Thing>,
    told: Vec<Thing>,
    count: u8,
    next: f64,
    over: u8,
    noted: Vec<u64>,
}

impl Mine {
    fn look(&mut self, now: f64, me: Entity) -> Option<Vec<u8>> {
        if self.pace.may(now, LOOK_MS) {
            let is = if game::dead(me) || game::in_vehicle(me) { Some(Vec::new()) } else { hung_on(me) };
            if let Some(is) = is {
                self.note(&is);
                let twice = alike(&self.seen, &is);
                self.seen = is;
                if twice && !alike(&self.seen, &self.told) {
                    self.told = self.seen.clone();
                    self.count = self.count.wrapping_add(1);
                    (self.next, self.over) = (now, if self.told.is_empty() { OVER_TIMES } else { 0 });
                    arms::told("in the hand or on the back", &format!("{} things", self.told.len()));
                }
            }
        }
        if now < self.next {
            return None;
        }
        self.next = now + AGAIN_MS;
        if self.told.is_empty() {
            self.over = self.over.checked_sub(1)?;
            self.next = now + OVER_AGAIN_MS;
        }
        Some(pack(self.count, &self.told))
    }

    fn note(&mut self, is: &[Thing]) {
        for t in is {
            if self.noted.len() < 64 && !self.noted.contains(&t.model) {
                self.noted.push(t.model);
                game::note(&format!("on the player: model {:016X}, bone {}, off {:.2?}, turned {:.2?}", t.model, t.bone, t.off, t.turn));
                #[cfg(feature = "dev")]
                if let Some(at) = game::player().map(game::position) {
                    let r = call(FIND, &[xy(at), f(at[2]), f(3.0), t.model, 0, 0, 0]);
                    let e = Entity { lo: r[0], hi: r[1] };
                    let seen = e.some().map(|e| (game::yes(call("IS_ENTITY_VISIBLE", &[e.lo, e.hi])), game::position(e)));
                    game::note(&format!("on the player: that one is visible, at {seen:.2?}, the player at {at:.2?}"));
                }
            }
        }
    }
}

struct Shown {
    is: Thing,
    slot: usize,
    asked: Option<([f32; 3], f64)>,
    e: Option<Entity>,
    on: Option<Entity>,
    at: f64,
    tries: u8,
    held: bool,
    over: Option<f64>,
}

impl Shown {
    fn new(is: Thing, slot: usize) -> Shown {
        Shown { is, slot, asked: None, e: None, on: None, at: 0.0, tries: 0, held: false, over: None }
    }

    fn give_up(&mut self, why: &str) {
        self.tries = TRIES;
        arms::told("their thing isn't shown", &format!("model {:016X}, bone {}: {why}", self.is.model, self.is.bone));
    }

    fn round(&mut self, now: f64, body: Option<Entity>, owns: bool) -> bool {
        if let Some(e) = self.e {
            if !game::alive(e) {
                (self.e, self.asked, self.on, self.tries) = (None, None, None, self.tries + 1);
                return self.over.is_none();
            }
            return match (self.over, body) {
                (Some(since), _) => self.end(now, since, e, owns),
                (None, Some(b)) => {
                    self.hang(now, e, b);
                    true
                }
                (None, None) => true,
            };
        }
        let Some((spot, since)) = self.asked else {
            if let (None, Some(b), true, true) = (self.over, body, owns, self.tries < TRIES) {
                self.make(now, b);
            }
            return self.over.is_none();
        };
        if owns {
            let r = call(FIND, &[xy(spot), f(spot[2]), f(2.0), self.is.model, 0, 0, 0]);
            let e = Entity { lo: r[0], hi: r[1] }.some();
            self.e = e.filter(|e| game::alive(*e) && game::model(*e) == self.is.model && game::belongs_here(*e) && !game::hangs(*e) && arms::claim(*e));
            if let Some(e) = self.e {
                call("SET_ENTITY_COLLISION", &[e.lo, e.hi, 0, 0, 0]);
                return true;
            }
        }
        if now - since > COMES_MS {
            self.asked = None;
            self.give_up("it never came");
        }
        true
    }

    fn make(&mut self, now: f64, body: Entity) {
        if !game::object_model(self.is.model) {
            return self.give_up("no object of this game");
        }
        if !game::model_ready(self.is.model) {
            return;
        }
        if hung_on(body).is_some_and(|all| all.iter().any(|t| t.model == self.is.model)) {
            return self.give_up("they have one already");
        }
        let p = game::position(body);
        let spot = [p[0] + self.slot as f32 * APART, p[1], p[2] + ABOVE];
        call(MAKE, &[self.is.model, xy(spot), f(spot[2]), 0, 0, 0, 0, 0, 0, 0, ID_BOX]);
        self.asked = Some((spot, now));
    }

    fn hang(&mut self, now: f64, e: Entity, body: Entity) {
        if self.on != Some(body) {
            if self.on.is_some() {
                game::visible(e, true);
            }
            (self.on, self.tries, self.at, self.held) = (Some(body), 0, f64::MIN, false);
        }
        if game::hangs_on(e, body) {
            if !std::mem::replace(&mut self.held, true) {
                arms::told("their thing hangs on them", &format!("model {:016X}, bone {}, after {:.0} ms", self.is.model, self.is.bone, now - self.at));
            }
            return;
        }
        if self.tries >= TRIES || now - self.at < TAKES_MS || !game::still(e) || !game::still(body) {
            return;
        }
        if self.is.bone >= 0 && !has_bone(body, self.is.bone) {
            game::visible(e, false);
            return self.give_up("no such bone");
        }
        (self.at, self.tries, self.held) = (now, self.tries + 1, false);
        let (t, bone) = (self.is, i64::from(self.is.bone) as u64);
        call(HANG, &[e.lo, e.hi, body.lo, body.hi, bone, xy(t.off), f(t.off[2]), xy(t.turn), f(t.turn[2]), 0, 0, 0, 0, 2]);
        if self.tries == TRIES && !game::hangs_on(e, body) {
            game::visible(e, false);
            self.give_up("it doesn't stay on them");
        }
    }

    fn end(&self, now: f64, since: f64, e: Entity, owns: bool) -> bool {
        game::visible(e, false);
        if owns && game::belongs_here(e) && game::still(e) {
            if game::hangs(e) {
                call(LET_GO, &[e.lo, e.hi, 1, 1]);
            }
            let mut handed = game::Aligned([e.lo, e.hi]);
            call(DELETE, &[&raw mut handed.0 as u64]);
            return game::alive(e);
        }
        now - since < GOES_MS
    }
}

fn has_bone(e: Entity, bone: i16) -> bool {
    let r = call(BONE_AT, &[e.lo, e.hi, bone as u64]);
    distance([game::unf(r[0]), game::unf(r[0] >> 32), game::unf(r[1])], game::position(e)) < 2.5
}

fn works() -> bool {
    [MAKE, FIND, DELETE, HANG, LET_GO, BONE_AT, "SET_ENTITY_COLLISION", "GET_ENTITY_ATTACHED_TO"].iter().all(|n| exists(n) && !game::is_broken(n))
}

#[derive(Default)]
pub struct Things {
    mine: Mine,
    heard: Option<(u8, Vec<Thing>, f64)>,
    shown: Vec<Shown>,
}

impl Things {
    pub fn look(&mut self, now: f64, me: Entity) -> Option<Vec<u8>> {
        self.mine.look(now, me)
    }

    pub fn hear(&mut self, p: &[u8], now: f64) {
        let Some((count, what)) = unpack(p) else { return };
        if self.heard.as_ref().is_some_and(|h| now - h.2 < FRESH_MS && !newer(count, h.0)) {
            return;
        }
        self.heard = Some((count, what, now));
    }

    #[cfg(feature = "dev")]
    pub fn hear_for_test(&mut self, what: Vec<Thing>, now: f64) {
        let count = self.heard.as_ref().map_or(1, |h| h.0.wrapping_add(1));
        self.heard = Some((count, what, now));
    }

    #[cfg(feature = "dev")]
    pub fn last_told(&self) -> Vec<Thing> {
        self.mine.told.clone()
    }

    pub fn holds(&self) -> bool {
        self.mine.seen.iter().any(|t| t.bone != WORN)
    }

    pub fn run(&mut self, now: f64, body: Option<Entity>) {
        let body = body.filter(|b| game::alive(*b) && !game::dead(*b));
        let want: &[Thing] = self.heard.as_ref().filter(|h| body.is_some() && now - h.2 < FRESH_MS).map_or(&[], |h| &h.1);
        if want.is_empty() && self.shown.is_empty() {
            return;
        }
        let mut left: Vec<Thing> = want.to_vec();
        for s in self.shown.iter_mut().filter(|s| s.over.is_none()) {
            match left.iter().position(|t| t.like(&s.is)) {
                Some(i) => drop(left.swap_remove(i)),
                None => s.over = Some(now),
            }
        }
        for t in left {
            let free = (0..MOST * 2).find(|i| self.shown.iter().all(|s| s.slot != *i));
            if let Some(slot) = free.filter(|_| works()) {
                self.shown.push(Shown::new(t, slot));
            }
        }
        if self.shown.is_empty() {
            return;
        }
        let owns = game::owns_things();
        self.shown.retain_mut(|s| s.round(now, body, owns));
    }

    pub fn say_again(&mut self) {
        self.mine.next = f64::MIN;
    }
    pub fn done(&self) -> bool {
        self.shown.is_empty()
    }

    pub fn stop(&mut self) {
        (self.mine, self.heard) = (Mine { noted: std::mem::take(&mut self.mine.noted), ..Mine::default() }, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUP: Thing = Thing { model: 0xCC8B_2EC5_037E_818D, bone: 71, off: [0.05, -0.02, 0.1], turn: [0.1, -1.5, 3.0] };

    #[test]
    fn it_survives_the_trip_and_old_versions_pass_over_it() {
        let bag = Thing { model: 5, bone: -1, ..Thing::default() };
        for all in [vec![], vec![CUP], vec![CUP, bag, CUP, bag]] {
            let p = pack(9, &all);
            let (n, got) = unpack(&p).unwrap();
            assert!(n == 9 && alike(&got, &all) && p.len() == HEAD + all.len() * LONG);
            assert!((0..p.len()).all(|n| unpack(&p[..n]).is_none()) && unpack(&[&p[..], &[0]].concat()).is_none());
            assert!(people::Crowd::decode(&p).is_none() && people::Hits::decode(&p).is_none());
        }
        assert_eq!(unpack(&pack(1, &[CUP; 9])).unwrap().1.len(), MOST);
        for bad in [Thing { model: 0, ..CUP }, Thing { bone: -2, ..CUP }, Thing { off: [9.0, 0.0, 0.0], ..CUP }] {
            assert!(unpack(&pack(1, &[bad])).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn the_angles_make_the_same_turn_again() {
        let times = |a: [f32; 4], b: [f32; 4]| [
            a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
            a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
            a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
            a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
        ];
        for want in [[0.0f32; 3], [0.4, -2.0, 1.0], [-1.2, 0.3, -3.0], [0.0, 0.0, 1.5]] {
            let about = |i: usize| {
                let mut q = [0.0, 0.0, 0.0, (want[i] / 2.0).cos()];
                q[i] = (want[i] / 2.0).sin();
                q
            };
            let got = angles(times(times(about(2), about(0)), about(1)));
            assert!((0..3).all(|i| wrap(got[i] - want[i]).abs() < 0.001), "{want:?} {got:?}");
        }
    }

    #[test]
    fn the_trunk_is_behind_a_car_and_the_doors_are_not() {
        let car = [100.0, 200.0, 20.0];
        for heading in [0.0f32, 1.0, -2.5] {
            let (sin, cos) = heading.sin_cos();
            let at = |right: f32, ahead: f32| at_trunk([car[0] + right * cos - ahead * sin, car[1] + right * sin + ahead * cos, car[2]], car, heading);
            assert!(at(0.0, -2.8) && at(0.8, -3.2) && at(-0.8, -2.4));
            assert!(!at(1.3, 0.2) && !at(-1.5, -0.9) && !at(0.0, 2.8) && !at(0.0, -5.5) && !at(2.0, -2.5));
        }
    }
}
