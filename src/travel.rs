//! The way to a friend: their place loads first, the player waits, then goes there once, and is told "there"
//! only when they are.
//!
//! Loading a place from afar with the game's focus, two equal looks at the ground 0.4 s apart, a height
//! within 0.1 m of 0 being no ground, and landing on water: FasterMP's tp.rs (GPL-3.0-or-later).
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::game::{self, Aligned, Entity};
use crate::motion::distance;
use crate::world;

const LOAD_MS: f64 = 3000.0;
const READY_MS: f64 = 1500.0;
const STEADY_MS: f64 = 400.0;
const LOOK_MS: f64 = 100.0;
const ARRIVE_MS: f64 = 3000.0;
const STAY_MS: f64 = 300.0;
const NEAR: f32 = 100.0;
const MOVED: f32 = 40.0;
const STANDS: f32 = 3.0;
const AWAY: f32 = 20.0;

const SET_FOCUS: &str = "SET_FOCUS_POS_AND_VEL";
const CLEAR_FOCUS: &str = "CLEAR_FOCUS";
const GROUND: &str = "GET_GROUND_Z_AND_NORMAL_FOR_3D_COORD";
const WATER: &str = "GET_WATER_HEIGHT_NO_WAVES";
const FREEZE: &str = "FREEZE_ENTITY_POSITION";
const ENTER: &str = "INPUT_ENTER";

pub fn somewhere(p: [f32; 3]) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() <= 50_000.0) && p[0].hypot(p[1]) >= 1.0
}

fn real(found: bool, z: f32) -> Option<f32> {
    (found && z.is_finite() && (0.1..5000.0).contains(&z.abs())).then_some(z)
}

fn landing(at: [f32; 3], ground: Option<f32>, water: Option<f32>, beside: bool) -> Option<([f32; 3], bool)> {
    if ground.is_some_and(|g| (at[2] - g).abs() <= STANDS) {
        return Some(if beside { ([at[0] + 2.5, at[1], at[2] + 0.6], true) } else { ([at[0], at[1], at[2] + 0.2], true) });
    }
    match (ground, water) {
        (g, Some(w)) if g.map_or(at[2] - w <= STANDS, |g| w > g + 0.3) => Some(([at[0] + if beside { 5.0 } else { 0.0 }, at[1], w + 1.0], false)),
        (Some(g), _) => Some(([at[0], at[1], g + 1.0], true)),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Loading,
    Sent([f32; 3], f64, Option<f64>),
}

pub struct Seen {
    pub here: [f32; 3],
    pub friend: ([f32; 3], bool),
    pub ready: bool,
    pub ground: Option<Option<f32>>,
    pub water: Option<f32>,
    pub off: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Wait,
    Go([f32; 3], bool),
    There(&'static str),
    Failed(&'static str),
}

pub struct Trip {
    pub me: Entity,
    pub racing: bool,
    from: [f32; 3],
    to: [f32; 3],
    began: f64,
    far: bool,
    blind: bool,
    taken: bool,
    again: bool,
    stage: Stage,
    look_at: f64,
    steady: Option<(f32, f64)>,
    water: Option<f32>,
    /// Along with a friend whose game moved them: there at once, and held there until the ground is.
    pub along: bool,
}

impl Trip {
    pub fn along(now: f64, me: Entity, from: [f32; 3], to: [f32; 3]) -> Option<Trip> {
        Trip::new(now, me, from, to, false).map(|t| Trip { blind: true, along: true, ..t })
    }

    pub fn new(now: f64, me: Entity, from: [f32; 3], to: [f32; 3], racing: bool) -> Option<Trip> {
        let far = distance(from, to) > NEAR;
        somewhere(to).then_some(Trip { me, racing, from, to, began: now, far, blind: false, taken: false, again: false, stage: Stage::Loading, look_at: 0.0, steady: None, water: None, along: false })
    }

    pub fn loading(&self) -> bool {
        self.stage == Stage::Loading
    }

    pub fn step(&mut self, now: f64, s: &Seen) -> Step {
        if s.off {
            return Step::Failed(game::TELEPORT_OFF);
        }
        if let Stage::Sent(to, at, since) = &mut self.stage {
            let there = (s.here[0] - to[0]).hypot(s.here[1] - to[1]) < 4.0 && (s.here[2] - to[2]).abs() < 4.0;
            *since = since.filter(|_| there).or(there.then_some(now));
            return match since {
                Some(t) if now - *t >= STAY_MS => Step::There(if (to[2] - self.to[2]).abs() > 10.0 { "Teleported as near to your friend as it goes" } else { "Teleported to your friend" }),
                None if now - *at >= ARRIVE_MS => Step::Failed("The game didn't take you to your friend. Try again"),
                _ => Step::Wait,
            };
        }
        if distance(s.here, self.from) > MOVED {
            return Step::Failed("Not taken to your friend: you were moved somewhere else");
        }
        match s.ground {
            Some(Some(g)) if self.steady.is_none_or(|b| (b.0 - g).abs() >= 0.2) => self.steady = Some((g, now)),
            Some(None) => self.steady = None,
            _ => {}
        }
        if s.ground.is_some() {
            self.water = s.water;
        }
        let waited = now - self.began;
        let ground = self.steady.filter(|b| now - b.1 >= STEADY_MS).map(|b| b.0);
        let (at, riding) = s.friend;
        let beside = riding && (at[0] - self.to[0]).hypot(at[1] - self.to[1]) < 5.0;
        let theirs = ground.is_some_and(|g| self.to[2] - g <= STANDS);
        let to = if self.blind {
            landing(self.to, Some(self.to[2]), None, beside)
        } else if theirs || waited >= LOAD_MS {
            landing(self.to, ground, self.water, beside)
        } else {
            return Step::Wait;
        };
        match to {
            None => Step::Failed("Couldn't go to your friend: the ground there didn't load. Try again in a moment"),
            Some(_) if s.ready && !self.again && somewhere(at) && distance(at, self.to) > AWAY => {
                (self.again, self.taken, self.to, self.began) = (true, false, at, now);
                (self.look_at, self.steady, self.water) = (now, None, None);
                self.far |= distance(self.from, at) > NEAR;
                Step::Wait
            }
            Some((to, dry)) if s.ready => {
                self.stage = Stage::Sent(to, now, None);
                Step::Go(to, dry)
            }
            Some(_) if waited >= LOAD_MS + READY_MS => Step::Failed("Couldn't go to your friend: stand still, then try again"),
            _ => Step::Wait,
        }
    }

    pub fn look(&mut self, now: f64, friend: ([f32; 3], bool)) -> Seen {
        let mut seen = Seen { here: game::position(self.me), friend, ready: false, ground: None, water: None, off: game::teleport_off() };
        if self.loading() && !seen.off {
            self.look_ahead(now, &mut seen);
            seen.off = game::teleport_off();
        }
        seen
    }

    fn look_ahead(&mut self, now: f64, seen: &mut Seen) {
        let (me, friend) = (self.me, seen.friend);
        seen.ready = !game::in_vehicle(me) && game::entering(me).is_none() && game::steady(me) && game::still(me);
        if !self.taken && !self.blind {
            self.blind = ![SET_FOCUS, CLEAR_FOCUS, GROUND, FREEZE].iter().all(|n| game::exists(n)) || self.far && focus().is_some_and(storys);
            if self.far && !self.blind && seen.ready {
                let z = if friend.1 { self.to[2].min(60.0) } else { self.to[2] };
                take(me, [self.to[0], self.to[1], z]);
                self.taken = true;
            }
        }
        if !self.blind && now >= self.look_at {
            self.look_at = now + LOOK_MS;
            game::load_ground(self.to);
            seen.ground = Some(ground(self.to));
            seen.water = water(self.to);
        }
    }
}

fn ground(p: [f32; 3]) -> Option<f32> {
    let (mut z, mut slope) = (Aligned([0; 2]), Aligned([0; 2]));
    let found = game::yes(game::call(GROUND, &[game::xy(p), game::f(p[2] + 0.5), &raw mut z.0 as u64, &raw mut slope.0 as u64]));
    real(found, game::unf(z.0[0]))
}

/// The top of the water there. Asked from 200 m: from 450 m the game says there is none (FasterMP).
fn water(p: [f32; 3]) -> Option<f32> {
    if !game::exists(WATER) {
        return None;
    }
    let mut z = Aligned([game::f(f32::NAN), 0]);
    let found = game::yes(game::call(WATER, &[game::xy(p), game::f(200.0), &raw mut z.0 as u64]));
    Some(game::unf(z.0[0])).filter(|z| found && z.is_finite() && z.abs() < 5000.0)
}

const FOCUS: usize = 0xAB5_6F20;
const FOCUS_AT: usize = 0xAB5_6F30;
const CLEARS: usize = 0x588_5500;
const CLEARS_IS: [u8; 11] = [0xC7, 0x05, 0x16, 0x1A, 0x2D, 0x05, 0, 0, 0, 0, 0xC3];

fn focus() -> Option<(u32, [f32; 3])> {
    static SAME: OnceLock<bool> = OnceLock::new();
    let base = world::base()?;
    if !*SAME.get_or_init(|| {
        let same = world::code(base + CLEARS, CLEARS_IS.len()).is_some_and(|b| b == CLEARS_IS);
        if !same {
            game::note("travel: the game's focus isn't where expected: not looked at");
        }
        same
    }) {
        return None;
    }
    let [kind] = world::read::<1>(base + FOCUS)?;
    Some((kind, world::read::<3>(base + FOCUS_AT)?.map(f32::from_bits)))
}

struct Taken {
    focus: Option<[f32; 3]>,
    held: Option<Entity>,
    since: Option<Instant>,
    next: Option<Instant>,
}
static TAKEN: Mutex<Taken> = Mutex::new(Taken { focus: None, held: None, since: None, next: None });

const HELD_MS: u128 = 3000;

fn frees(ground: bool, waited: u128, now: bool, calm: bool) -> bool {
    calm && (ground || now || waited >= HELD_MS)
}

pub fn holds() -> bool {
    TAKEN.lock().unwrap_or_else(|e| e.into_inner()).held.is_some()
}

pub fn no_car() {
    if holds() {
        bar_cars();
    }
}

pub fn bar_cars() {
    if game::exists("DISABLE_CONTROL_ACTION") {
        game::call("DISABLE_CONTROL_ACTION", &[0, (game::hash(ENTER) as u32).into(), 1]);
    }
}

fn storys(f: (u32, [f32; 3])) -> bool {
    let set = TAKEN.lock().unwrap_or_else(|e| e.into_inner()).focus;
    f.0 != 0 && !set.is_some_and(|at| ours(at, Some(f)))
}

fn ours(at: [f32; 3], now: Option<(u32, [f32; 3])>) -> bool {
    now.is_none_or(|(kind, p)| kind == 2 && distance(p, at) < 1.0)
}

fn hold(t: &mut Taken, me: Entity) {
    if t.held.is_none() && !(game::exists("_IS_ENTITY_FROZEN") && game::yes(game::call("_IS_ENTITY_FROZEN", &[me.lo, me.hi]))) {
        t.held = Some(me);
        game::call(FREEZE, &[me.lo, me.hi, 1]);
    }
}

/// The player stays where they were put until the ground is there, or [`let_go`] is told that it must be now.
pub fn stay(me: Entity) {
    if game::exists(FREEZE) {
        let mut t = TAKEN.lock().unwrap_or_else(|e| e.into_inner());
        hold(&mut t, me);
        (t.since, t.next) = (None, None);
    }
}

fn take(me: Entity, at: [f32; 3]) {
    let mut t = TAKEN.lock().unwrap_or_else(|e| e.into_inner());
    hold(&mut t, me);
    (t.focus, t.since, t.next) = (Some(at), None, None);
    game::call(SET_FOCUS, &[game::xy(at), game::f(at[2]), 0, 0]);
    drop(t);
    no_car();
}

pub fn let_go(now: bool) {
    let mut t = TAKEN.lock().unwrap_or_else(|e| e.into_inner());
    if t.focus.is_none() && t.held.is_none() || !now && t.next.is_some_and(|n| Instant::now() < n) {
        return;
    }
    let waited = t.since.get_or_insert_with(Instant::now).elapsed().as_millis();
    if let Some(at) = t.focus {
        if ours(at, focus()) {
            game::call(CLEAR_FOCUS, &[]);
        }
        t.focus = t.focus.filter(|_| focus().is_some_and(|f| ours(at, Some(f))));
    }
    if let Some(e) = t.held {
        let alive = game::can_undo(e);
        let known = game::entering_known();
        let free = alive && frees(known && game::road_there(e), waited, now, !known || game::still(e) && game::entering(e).is_none());
        if free {
            game::call(FREEZE, &[e.lo, e.hi, 0]);
        }
        let still = alive && (!free || game::exists("_IS_ENTITY_FROZEN") && game::yes(game::call("_IS_ENTITY_FROZEN", &[e.lo, e.hi])));
        t.held = t.held.filter(|_| still);
    }
    t.next = (t.focus.is_some() || t.held.is_some()).then(|| Instant::now() + std::time::Duration::from_millis(200));
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: [f32; 3] = [0.0, 500.0, 5.0];
    const THERE: [f32; 3] = [2000.0, 500.0, 11.0];

    fn trip() -> Trip {
        Trip::new(0.0, Entity { lo: 1, hi: 0 }, HOME, THERE, false).unwrap()
    }
    fn seen(ground: Option<f32>) -> Seen {
        Seen { here: HOME, friend: (THERE, false), ready: true, ground: Some(ground), water: None, off: false }
    }
    fn run(t: &mut Trip, from: f64, mut s: impl FnMut(f64) -> Seen) -> (f64, Step) {
        (0..100).map(|i| from + f64::from(i) * 100.0).map(|now| (now, t.step(now, &s(now)))).find(|r| r.1 != Step::Wait).unwrap_or((f64::MAX, Step::Wait))
    }

    #[test]
    fn along_with_a_friend_the_player_goes_as_soon_as_they_are_out_of_the_vehicle() {
        let mut t = Trip::along(0.0, Entity { lo: 1, hi: 0 }, HOME, THERE).unwrap();
        let sits = |ready| Seen { friend: (THERE, true), ready, ground: None, ..seen(None) };
        assert_eq!(t.step(0.0, &sits(false)), Step::Wait);
        assert_eq!(t.step(100.0, &sits(true)), Step::Go([2002.5, 500.0, 11.6], true));
        assert!(Trip::along(0.0, Entity::default(), HOME, [0.0; 3]).is_none());
    }

    #[test]
    fn nowhere_is_no_place_to_go_to() {
        for p in [[0.0; 3], [0.4, -0.5, 0.3], [f32::NAN, 5.0, 1.0], [5.0, f32::INFINITY, 1.0], [900.0, 5.0, f32::NAN], [90_000.0, 0.0, 0.0]] {
            assert!(!somewhere(p), "{p:?}");
            assert!(Trip::new(0.0, Entity::default(), HOME, p, false).is_none());
        }
        assert!(somewhere(THERE) && somewhere([0.0, 40.0, 0.0]));
    }

    #[test]
    fn a_height_at_0_or_none_found_is_ground_not_loaded() {
        assert_eq!([0.0, 0.05, -0.09, f32::NAN, 1e9].map(|z| real(true, z)), [None; 5]);
        assert_eq!((real(false, 31.5), real(true, 31.5), real(true, -4.0)), (None, Some(31.5), Some(-4.0)));
    }

    #[test]
    fn the_player_goes_once_when_the_ground_read_the_same_for_a_while_and_then_is_there() {
        let mut t = trip();
        let (at, step) = run(&mut t, 0.0, |now| seen(if now < 1000.0 { None } else if now < 1200.0 { Some(3.0) } else { Some(10.0) }));
        assert_eq!((at, step), (1600.0, Step::Go([2000.0, 500.0, 11.2], true)));
        assert_eq!(t.step(1700.0, &seen(None)), Step::Wait);
        let (at, step) = run(&mut t, 1800.0, |_| Seen { here: THERE, ..seen(None) });
        assert_eq!((at, step), (2100.0, Step::There("Teleported to your friend")));
    }

    #[test]
    fn a_player_who_did_not_get_there_or_did_not_stay_is_told_so() {
        let mut t = trip();
        let (at, step) = run(&mut t, 0.0, |_| seen(Some(10.0)));
        assert!(matches!(step, Step::Go(..)));
        let (end, step) = run(&mut t, at, |now| Seen { here: if now == at + 100.0 { THERE } else { [2000.0, 500.0, -40.0] }, ..seen(None) });
        assert!(matches!(step, Step::Failed(_)) && end >= at + ARRIVE_MS, "{end} {step:?}");
    }

    #[test]
    fn a_trip_ends_at_any_step_once_the_game_failed_and_never_says_there() {
        let off = |here| Seen { here, off: true, ..seen(Some(10.0)) };
        let ends = Step::Failed(game::TELEPORT_OFF);
        assert_eq!(trip().step(0.0, &off(HOME)), ends);
        let mut t = trip();
        let (at, step) = run(&mut t, 0.0, |_| seen(Some(10.0)));
        assert!(matches!(step, Step::Go(..)));
        assert_eq!(t.step(at + 100.0, &Seen { here: THERE, ..seen(None) }), Step::Wait);
        assert_eq!(t.step(at + 1000.0, &off(THERE)), ends);
    }

    #[test]
    fn ground_that_does_not_load_or_never_reads_the_same_ends_it_without_a_move() {
        let (at, step) = run(&mut trip(), 0.0, |_| seen(None));
        assert!(matches!(step, Step::Failed(_)) && at == LOAD_MS, "{at} {step:?}");
        let (at, step) = run(&mut trip(), 0.0, |now| seen(Some((now / 100.0) as f32 + 1.0)));
        assert!(matches!(step, Step::Failed(_)) && at == LOAD_MS, "{at} {step:?}");
    }

    #[test]
    fn a_busy_player_or_one_moved_by_something_else_is_left_alone() {
        let (at, step) = run(&mut trip(), 0.0, |_| Seen { ready: false, ..seen(Some(10.0)) });
        assert!(matches!(step, Step::Failed(_)) && at == LOAD_MS + READY_MS);
        let (_, step) = run(&mut trip(), 0.0, |_| Seen { here: [0.0, 900.0, 5.0], ..seen(Some(10.0)) });
        assert!(matches!(step, Step::Failed(_)));
    }

    #[test]
    fn the_landing_is_the_friends_own_spot_or_the_ground_or_the_water_below() {
        let at = [10.0, 20.0, 30.0];
        assert_eq!(landing(at, Some(29.0), None, false), Some(([10.0, 20.0, 30.2], true)));
        assert_eq!(landing(at, Some(29.0), Some(28.9), false), Some(([10.0, 20.0, 30.2], true)));
        assert_eq!(landing(at, Some(29.2), None, true), Some(([12.5, 20.0, 30.6], true)));
        assert_eq!(landing(at, Some(4.0), None, false), Some(([10.0, 20.0, 5.0], true)));
        assert_eq!(landing(at, Some(-9.0), Some(0.2), false), Some(([10.0, 20.0, 1.2], false)));
        assert_eq!(landing(at, Some(4.0), Some(0.0), false), Some(([10.0, 20.0, 5.0], true)));
        assert_eq!(landing([10.0, 20.0, -0.4], None, Some(0.0), false), Some(([10.0, 20.0, 1.0], false)));
        assert_eq!(landing(at, None, None, false), None);
        assert_eq!(landing(at, None, Some(0.0), false), None);
        assert_eq!(landing([10.0, 20.0, 1.0], Some(-9.0), Some(0.0), true), Some(([15.0, 20.0, 1.0], false)));
    }

    #[test]
    fn water_seen_with_the_last_look_still_counts_in_the_frames_between() {
        let mut t = trip();
        t.step(0.0, &Seen { water: Some(9.0), ..seen(Some(2.0)) });
        assert_eq!(t.step(450.0, &Seen { ground: None, ..seen(None) }), Step::Wait);
        assert_eq!(t.step(LOAD_MS, &Seen { ground: None, ..seen(None) }), Step::Go([2000.0, 500.0, 10.0], false));
    }

    #[test]
    fn the_street_below_a_friend_on_a_bridge_is_not_taken_while_the_bridge_may_still_load() {
        let (at, step) = run(&mut trip(), 0.0, |now| seen(Some(if now < 2000.0 { 3.0 } else { 10.0 })));
        assert_eq!((at, step), (2400.0, Step::Go([2000.0, 500.0, 11.2], true)));
        let (at, step) = run(&mut trip(), 0.0, |_| seen(Some(3.0)));
        assert_eq!((at, step), (LOAD_MS, Step::Go([2000.0, 500.0, 4.0], true)));
    }

    #[test]
    fn a_friend_driving_fast_is_aimed_at_once_more_and_only_once() {
        let friend = |now: f64| [2000.0 + now as f32 * 0.055, 500.0, 11.0];
        let mut t = trip();
        let (at, step) = run(&mut t, 0.0, |now| Seen { friend: (friend(now), true), ..seen((now >= 2000.0).then_some(10.0)) });
        let Step::Go(to, true) = step else { panic!("{step:?}") };
        assert!(at < LOAD_MS && distance(to, friend(at)) < 35.0, "{at} {to:?}");
        let (_, step) = run(&mut trip(), 0.0, |_| Seen { friend: ([0.0; 3], false), ..seen(Some(10.0)) });
        assert_eq!(step, Step::Go([2000.0, 500.0, 11.2], true));
        let (_, step) = run(&mut trip(), 0.0, |now| Seen { friend: ([2500.0, 500.0, 11.0], false), ..seen((now <= 400.0).then_some(10.0)) });
        assert!(matches!(step, Step::Failed(_)), "{step:?}");
    }

    #[test]
    fn where_the_story_has_the_focus_it_goes_straight_there_as_before() {
        let mut t = trip();
        t.blind = true;
        assert_eq!(t.step(0.0, &Seen { ground: None, ..seen(None) }), Step::Go([2000.0, 500.0, 11.2], true));
    }

    #[test]
    fn the_player_is_held_until_there_is_ground_but_never_for_long() {
        assert!(!frees(false, 0, false, true) && !frees(false, HELD_MS - 1, false, true));
        assert!(frees(true, 0, false, true) && frees(false, HELD_MS, false, true) && frees(false, 0, true, true));
    }

    #[test]
    fn a_player_getting_into_a_car_is_not_let_go_until_that_is_over_however_long_it_takes() {
        assert!(!frees(true, 0, false, false) && !frees(false, HELD_MS * 10, false, false) && !frees(true, HELD_MS, true, false));
        assert_eq!(game::hash(ENTER) as u32, 0xCEFD_9220);
    }

    #[test]
    fn a_focus_someone_else_set_is_not_ended_and_an_unknown_one_is() {
        assert!(ours(THERE, None) && ours(THERE, Some((2, THERE))));
        assert!(!ours(THERE, Some((0, THERE))) && !ours(THERE, Some((1, THERE))) && !ours(THERE, Some((2, HOME))));
        assert!(!ours(THERE, Some((2, [f32::NAN; 3]))));
    }
}
