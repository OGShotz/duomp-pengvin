//! The friend's punches and kicks, seen here: their character swings at whoever they swing at.
//!
//! The blow itself is told and done elsewhere (vitals.rs, people.rs). The swing here is the game's own melee for one of
//! its characters, and must not hurt anyone a second time: while it runs, blows by characters the game leads do no
//! damage. That is one number for all of them (0x6DD58B8, read where a blow's damage is worked out, 0x3BA551B), so it
//! is put back as soon as the swing is over, whatever ended it.
//!
//! After FasterMP (combat.rs and world.rs, `melee` and `ai_melee_damage`; GPL-3.0-or-later), where it runs in this
//! build of the game: the block of TASK_MELEE, the number, and that a swing begins when the game says so.
use crate::game::{self, Entity, call, exists};
use crate::motion::distance;
use crate::people;

pub const KIND: u8 = 2;
const PERFORMS: &str = "IS_PED_PERFORMING_MELEE_ACTION";
const TARGET: &str = "GET_MELEE_TARGET_FOR_PED";
const SWING: &str = "TASK_MELEE";
const NO_HARM: &str = "SET_AI_MELEE_WEAPON_DAMAGE_MODIFIER";
const HARM: &str = "RESET_AI_MELEE_WEAPON_DAMAGE_MODIFIER";

const FRESH_MS: f64 = 600.0;
const APART_MS: f64 = 1200.0;
const MOST_MS: f64 = 1000.0;
const BEGIN_MS: f64 = 300.0;
const STUCK_MS: f64 = 3000.0;
const NAMED_MS: f64 = 400.0;
const REACH: f32 = 2.5;
const HIT_MS: f64 = 1200.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    You,
    Person(u16),
    Player(crate::link::Id),
}

fn pack(count: u8, at: At) -> Vec<u8> {
    let (who, id) = match at {
        At::You => (1, 0),
        At::Person(id) => (2, id),
        At::Player(id) => (4, id.into()),
    };
    [&[people::TAG, KIND, count, who][..], &id.to_le_bytes()].concat()
}
fn unpack(b: &[u8]) -> Option<(u8, At)> {
    match *b {
        [people::TAG, KIND, count, 1, 0, 0] => Some((count, At::You)),
        [people::TAG, KIND, count, 2, a, b] => Some((count, At::Person(u16::from_le_bytes([a, b])))),
        [people::TAG, KIND, count, 4, id, 0] => Some((count, At::Player(id))),
        _ => None,
    }
}
pub fn told_to(p: &[u8], to: crate::link::Id) -> Vec<u8> {
    match unpack(p) {
        Some((count, At::Player(id))) if id == to => pack(count, At::You),
        _ => p.to_vec(),
    }
}
thread_local! {
    static SWINGING: std::cell::RefCell<Vec<Entity>> = const { std::cell::RefCell::new(Vec::new()) };
}
fn harmless(who: Entity, on: bool) {
    let others = SWINGING.with_borrow_mut(|all| {
        all.retain(|e| *e != who && game::alive(*e));
        let others = !all.is_empty();
        if on {
            all.push(who);
        }
        others
    });
    if on {
        call(NO_HARM, &[0]);
    } else if !others {
        call(HARM, &[]);
    }
}

fn shoved(count: u8) -> Vec<u8> {
    vec![people::TAG, KIND, count, 3, 0, 0]
}

fn swings(e: Entity) -> bool {
    game::yes(call(PERFORMS, &[e.lo, e.hi, -1i64 as u64, 0]))
}
fn fights(e: Entity) -> bool {
    swings(e) || game::yes(call("IS_PED_IN_MELEE_COMBAT", &[e.lo, e.hi]))
}
fn works() -> bool {
    [PERFORMS, TARGET, SWING, NO_HARM, HARM, "IS_PED_IN_MELEE_COMBAT"].into_iter().all(|n| exists(n) && !game::is_broken(n))
}

fn swing(e: Entity, other: Entity) {
    #[repr(C, align(16))]
    struct Block([u64; 10]);
    let mut block = Block([0; 10]);
    block.0[..4].copy_from_slice(&[e.lo, e.hi, other.lo, other.hi]);
    game::ordered(e);
    call(SWING, &[&raw mut block.0 as u64]);
}

#[derive(Default)]
struct Mine {
    was: bool,
    health: u16,
    hit_at: Option<f64>,
    count: u8,
    again: Option<(f64, At)>,
    open: Option<f64>,
    told_at: Option<f64>,
}

impl Mine {
    fn look(&mut self, now: f64, me: Entity, who: impl Fn(Entity) -> Option<At>) -> Option<Vec<u8>> {
        let health = game::health(me);
        if health < std::mem::replace(&mut self.health, health) {
            self.hit_at = Some(now);
        }
        let is = swings(me);
        let begins = !std::mem::replace(&mut self.was, is) && is;
        let goes_on = is && self.told_at.is_some_and(|t| now - t >= APART_MS);
        if (begins || goes_on) && self.hit_at.is_none_or(|t| now - t > HIT_MS) {
            self.open.get_or_insert(now);
        }
        if !is || self.open.is_some_and(|t| now - t > NAMED_MS) {
            self.open = None;
        }
        if !is {
            self.told_at = None;
        }
        if self.open.is_some() {
            let r = call(TARGET, &[me.lo, me.hi]);
            if let Some(at) = (Entity { lo: r[0], hi: r[1] }).some().and_then(who) {
                (self.open, self.told_at) = (None, Some(now));
                self.count = self.count.wrapping_add(1);
                self.again = Some((now + 100.0, at));
                crate::arms::told("swing told", &format!("{at:?}"));
                return Some(pack(self.count, at));
            }
        }
        let (_, at) = self.again.take_if(|a| now >= a.0)?;
        Some(pack(self.count, at))
    }
}

#[derive(Default)]
struct Shove {
    was: Option<(Entity, bool)>,
    at_them: Option<f64>,
    again: Option<(f64, u8)>,
    told: Option<f64>,
}

impl Shove {
    const NEAR: f32 = 3.0;
    const TOUCH: f32 = 1.6;
    const AFTER_MS: f64 = 1200.0;

    fn look(&mut self, now: f64, me: Entity, body: Option<Entity>, count: &mut u8) -> Option<Vec<u8>> {
        if let Some((_, n)) = self.again.take_if(|a| now >= a.0) {
            return Some(shoved(n));
        }
        let Some(e) = body.filter(|e| game::alive(*e) && !game::dead(*e)) else {
            self.was = None;
            return None;
        };
        let lies = game::limp(e);
        let stood = self.was.replace((e, lies)) == Some((e, false));
        let off = distance(game::position(me), game::position(e));
        if !(off < Self::NEAR) || game::in_vehicle(me) {
            self.at_them = None;
            return None;
        }
        let r = game::once("melee target", me, || call(TARGET, &[me.lo, me.hi]));
        if game::once("swings", me, || swings(me)) || (Entity { lo: r[0], hi: r[1] }) == e || off < Self::TOUCH && game::gait(me) >= 2 {
            self.at_them = Some(now);
        }
        if !(stood && lies) || self.at_them.is_none_or(|t| now - t > Self::AFTER_MS) || self.told.is_some_and(|t| now - t < FALLS_MS) {
            return None;
        }
        *count = count.wrapping_add(1);
        (self.told, self.again) = (Some(now), Some((now + 100.0, *count)));
        crate::arms::told("knocked the friend over", &format!("{off:.1} m away, swings {}", swings(me)));
        Some(shoved(*count))
    }
}

const FALLS_MS: f64 = 4000.0;

struct Going {
    who: Entity,
    since: f64,
    ended: Option<(f64, f64)>,
}

#[derive(Default)]
pub struct Swings {
    mine: Mine,
    heard: Option<u8>,
    heard_fall: Option<u8>,
    next: Option<(At, f64)>,
    going: Option<Going>,
    last: Option<f64>,
    shove: Shove,
    fallen: Option<f64>,
    fell: Option<f64>,
}

impl Swings {
    pub fn look(&mut self, now: f64, me: Entity, who: impl Fn(Entity) -> Option<At>) -> Option<Vec<u8>> {
        works().then(|| self.mine.look(now, me, who)).flatten()
    }

    pub fn shove(&mut self, now: f64, me: Entity, body: Option<Entity>) -> Option<Vec<u8>> {
        works().then(|| self.shove.look(now, me, body, &mut self.mine.count)).flatten()
    }

    /// Whether the friend knocked the player over and it hasn't been shown yet.
    pub fn to_fall(&mut self, now: f64) -> bool {
        if self.fallen.take_if(|t| now - *t > FRESH_MS).is_some() {
            crate::arms::told("own fall left out", "the player was busy");
        }
        self.fallen.is_some()
    }

    pub fn fall(&mut self, now: f64, me: Entity) {
        if self.to_fall(now) && self.fell.is_none_or(|t| now - t >= FALLS_MS) && free(me) {
            (self.fallen, self.fell) = (None, Some(now));
            crate::moves::fall_over(me, false);
            crate::arms::told("own fall by the friend", "as they saw it");
        }
    }

    pub fn hear(&mut self, p: &[u8], now: f64) {
        if let [people::TAG, KIND, count, 3, 0, 0] = *p {
            if self.heard_fall.replace(count) != Some(count) {
                self.fallen = Some(now);
            }
            return;
        }
        if let Some((count, at)) = unpack(p)
            && self.heard.replace(count) != Some(count)
        {
            self.next = Some((at, now));
            crate::arms::told("swing heard", &format!("{at:?}"));
        }
    }

    pub fn run(&mut self, now: f64, body: Option<Entity>, find: impl Fn(At) -> Option<Entity>) -> bool {
        if let Some(g) = &mut self.going {
            let there = game::alive(g.who);
            let over = body != Some(g.who) || now - g.since > MOST_MS || now - g.since > BEGIN_MS && !swings(g.who);
            if !there || over && !fights(g.who) {
                self.over();
                return false;
            }
            if over && g.ended.is_none_or(|e| now - e.1 > 500.0) {
                g.ended = Some((g.ended.map_or(now, |e| e.0), now));
                quit(g.who);
            }
            return body == Some(g.who);
        }
        let Some((at, _)) = self.next.filter(|n| now - n.1 < FRESH_MS) else {
            if let Some((at, _)) = self.next.take() {
                let why = match body {
                    None => "their character isn't free".into(),
                    Some(e) if !free(e) => format!("busy: steady {} down {} still {}", game::steady(e), game::down(e), game::still(e)),
                    Some(e) => format!("{:.1?} m from whom it was for", find(at).map(|o| distance(game::position(e), game::position(o)))),
                };
                crate::arms::told("swing not shown", &format!("{at:?}: {why}"));
            }
            return false;
        };
        let Some(e) = body.filter(|e| works() && self.last.is_none_or(|t| now - t >= APART_MS) && free(*e)) else { return false };
        let Some(other) = find(at).filter(|o| *o != e && game::alive(*o) && !game::dead(*o) && !game::in_vehicle(*o)) else { return false };
        if !(distance(game::position(e), game::position(other)) < REACH) {
            return false;
        }
        (self.next, self.last) = (None, Some(now));
        harmless(e, true);
        self.going = Some(Going { who: e, since: now, ended: None });
        swing(e, other);
        crate::arms::told("swing shown", &format!("{at:?}"));
        true
    }

    pub fn at_work(&self) -> bool {
        self.going.is_some()
    }

    pub fn stuck(&self, now: f64) -> Option<Entity> {
        self.going.as_ref().filter(|g| g.ended.is_some_and(|e| now - e.0 > STUCK_MS)).map(|g| g.who)
    }

    /// The friend is gone. One who comes back counts from 1 again: what was heard last mustn't hide their first swing.
    pub fn stop(&mut self) {
        self.over();
        (self.heard, self.heard_fall) = (None, None);
    }

    /// Each is told twice, so what was heard last stays known here, or the second would show it again.
    fn over(&mut self) {
        (self.next, self.fallen) = (None, None);
        if let Some(g) = self.going.take() {
            quit(g.who);
            harmless(g.who, false);
        }
    }
}

fn free(e: Entity) -> bool {
    game::alive(e) && game::steady(e) && !game::down(e) && !game::falling(e) && !game::in_vehicle(e) && game::entering(e).is_none() && game::still(e)
}

fn quit(e: Entity) {
    if game::alive(e) && !game::dead(e) && !game::down(e) && !game::in_vehicle(e) && fights(e) {
        game::finish(e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::pretend::{self, Thing};

    fn at(x: f32) -> Thing {
        Thing { pos: [x, 0.0, 0.0], hp: 100, most: 100, ..Thing::default() }
    }
    fn change(e: Entity, f: impl FnOnce(&mut Thing)) {
        pretend::with(|w| f(w.all.get_mut(&e).unwrap()));
    }
    fn fists() -> f32 {
        pretend::with(|w| w.fists)
    }
    #[test]
    fn a_push_is_told_once_and_one_who_just_falls_is_not() {
        let _game = pretend::start();
        let me = pretend::with(|w| w.me);
        let friend = pretend::add(at(1.2));
        let mut s = Swings::default();
        let go = |s: &mut Swings, ms: f64| {
            let mut out = Vec::new();
            for _ in 0..(ms / 16.0) as u32 {
                pretend::step(16.0);
                out.extend(s.shove(pretend::time().unwrap().1, me, Some(friend)));
            }
            out
        };
        assert!(go(&mut s, 200.0).is_empty());
        let ms = pretend::time().unwrap().1;
        change(friend, |t| t.limp = ms + 500.0);
        assert!(go(&mut s, 5000.0).is_empty());
        let ms = pretend::time().unwrap().1;
        change(me, |t| (t.melee, t.target) = (ms + 400.0, friend));
        assert!(go(&mut s, 300.0).is_empty());
        let ms = pretend::time().unwrap().1;
        change(friend, |t| t.limp = ms + 1000.0);
        let told = go(&mut s, 3000.0);
        assert!(told.len() == 2 && told[0] == told[1] && told[0][3] == 3, "{told:?}");
        assert_eq!(unpack(&told[0]), None, "older versions pass over it");
        let mut o = Swings::default();
        let falls = || pretend::often("_0x54B629567F80CD9A") + pretend::often("SET_PED_TO_RAGDOLL");
        let was = falls();
        for p in &told {
            let now = pretend::time().unwrap().1;
            o.hear(p, now);
            o.fall(now, me);
            pretend::step(16.0);
        }
        assert_eq!(falls() - was, 1);
    }

    fn seen(s: &mut Swings, count: u8, ms: f64, e: Entity, other: Entity) -> (u32, f64) {
        let was = pretend::often(SWING);
        let mut now = pretend::time().unwrap().1;
        s.hear(&pack(count, At::You), now);
        let (end, mut harmless) = (now + ms, 0.0);
        while now < end {
            pretend::step(16.0);
            now += 16.0;
            s.run(now, Some(e), |_| Some(other));
            assert!(pretend::with(|w| w.all[&e].melee) <= now || fists() == 0.0, "a swing that hurts");
            harmless += if fists() == 0.0 { 16.0 } else { 0.0 };
        }
        (pretend::often(SWING) - was, harmless)
    }

    #[test]
    fn a_swing_survives_the_trip_and_bad_ones_and_old_versions_do_nothing() {
        for a in [At::You, At::Person(0), At::Person(900), At::Person(u16::MAX)] {
            let p = pack(9, a);
            assert_eq!(unpack(&p), Some((9, a)));
            assert!((0..p.len()).all(|n| unpack(&p[..n]).is_none()) && unpack(&[&p[..], &[0]].concat()).is_none());
            assert!(people::Crowd::decode(&p).is_none() && people::Hits::decode(&p).is_none());
        }
        assert!([0, 3, 255].iter().all(|k| unpack(&[people::TAG, KIND, 1, *k, 0, 0]).is_none()));
    }

    #[test]
    fn a_punch_is_seen_at_once_hurts_nobody_and_ends_by_itself() {
        let _game = pretend::start();
        let (e, me) = (pretend::add(at(0.0)), pretend::add(at(1.0)));
        let mut s = Swings::default();
        let (n, harmless) = seen(&mut s, 1, 48.0, e, me);
        assert_eq!((n, harmless > 0.0), (1, true));
        let (n, harmless) = seen(&mut s, 1, 3000.0, e, me);
        assert!(n == 0 && harmless < 1000.0 && fists() == 1.0 && s.going.is_none(), "{harmless}");
        assert_eq!(pretend::often(HARM), 1);
    }

    #[test]
    fn a_swing_told_twice_is_shown_once_and_one_who_comes_back_counts_from_the_start() {
        let _game = pretend::start();
        let (e, me) = (pretend::add(at(0.0)), pretend::add(at(1.0)));
        let mut s = Swings::default();
        assert_eq!(seen(&mut s, 1, 48.0, e, me).0, 1);
        // Their body goes while it swings, and the second telling comes after that.
        s.run(pretend::time().unwrap().1, None, |_| Some(me));
        s.run(pretend::time().unwrap().1, None, |_| Some(me));
        assert_eq!(seen(&mut s, 1, 5000.0, e, me).0, 0);
        s.stop();
        assert_eq!(seen(&mut s, 1, 48.0, e, me).0, 1);
    }

    #[test]
    fn as_long_as_one_players_character_swings_no_blow_does_harm() {
        let _game = pretend::start();
        let (a, b, me) = (pretend::add(at(0.0)), pretend::add(at(2.0)), pretend::add(at(1.0)));
        let (mut s, mut t) = (Swings::default(), Swings::default());
        let begin = |s: &mut Swings, e| {
            let now = pretend::time().unwrap().1;
            s.hear(&pack(1, At::You), now);
            assert!(s.run(now, Some(e), |_| Some(me)));
        };
        begin(&mut s, a);
        begin(&mut t, b);
        assert_eq!(fists(), 0.0);
        s.stop();
        assert!(fists() == 0.0 && t.going.is_some());
        t.stop();
        assert_eq!((fists(), pretend::often(HARM)), (1.0, 1));
        begin(&mut Swings { last: None, ..Swings::default() }, a);
        pretend::with(|w| { w.all.remove(&a); w.order.retain(|e| *e != a) });
        let ms = pretend::time().unwrap().1;
        change(b, |t| t.melee = 0.0);
        pretend::step(3000.0);
        t = Swings::default();
        let _ = ms;
        begin(&mut t, b);
        t.stop();
        assert_eq!(fists(), 1.0);
    }

    #[test]
    fn whoever_is_swung_at_is_you_to_themself_and_a_number_to_the_rest() {
        let p = pack(7, At::Player(3));
        assert_eq!((unpack(&told_to(&p, 3)), unpack(&told_to(&p, 2))), (Some((7, At::You)), Some((7, At::Player(3)))));
        let street = pack(7, At::Person(3));
        assert_eq!(told_to(&street, 3), street);
        let mut s = Swings::default();
        s.hear(&p, 0.0);
        s.hear(&shoved(7), 0.0);
        assert!(s.next.is_some() && s.fallen.is_some());
    }

    #[test]
    fn swings_are_paced_and_a_late_one_is_left_out() {
        let _game = pretend::start();
        let (e, me) = (pretend::add(at(0.0)), pretend::add(at(1.0)));
        let mut s = Swings::default();
        let n: u32 = (1..=60).map(|i| seen(&mut s, i, 100.0, e, me).0).sum();
        assert!((4..=6).contains(&n), "{n} in nearly seven seconds");
        change(e, |t| t.limp = f64::MAX);
        seen(&mut s, 70, 1500.0, e, me);
        change(e, |t| t.limp = 0.0);
        assert_eq!(seen(&mut s, 70, 1500.0, e, me).0, 0);
    }

    #[test]
    fn nobody_swings_who_lies_is_dead_sits_in_a_car_or_is_too_far_off() {
        type Change = fn(&mut Thing);
        let cases: [(&str, bool, Change); 5] = [
            ("lying", true, |t| t.limp = f64::MAX), ("dead", true, |t| t.dead = true), ("fighting already", true, |t| t.melee = f64::MAX),
            ("too far off", false, |t| t.pos = [9.0, 0.0, 0.0]), ("at a dead one", false, |t| t.dead = true),
        ];
        for (what, theirs, how) in cases {
            let _game = pretend::start();
            let (e, me) = (pretend::add(at(0.0)), pretend::add(at(1.0)));
            change(if theirs { e } else { me }, how);
            let mut s = Swings::default();
            assert_eq!((pretend::often(SWING), fists()), (0, 1.0));
            s.hear(&pack(1, At::You), pretend::time().unwrap().1);
            assert!(!s.run(pretend::time().unwrap().1, Some(e), |_| Some(me)), "{what}");
            assert_eq!((pretend::often(SWING), fists()), (0, 1.0), "{what}");
        }
        let _game = pretend::start();
        let (e, me) = (pretend::add(at(0.0)), pretend::add(at(1.0)));
        let car = pretend::add(Thing { car: true, ..Thing::default() });
        change(car, |t| t.seats[0] = e);
        assert_eq!(seen(&mut Swings::default(), 1, 500.0, e, me).0, 0);
    }

    #[test]
    fn whatever_ends_a_swing_blows_do_harm_again() {
        type End = fn(&mut Swings, Entity);
        let ends: [(&str, End); 4] = [
            ("the friend left", |s, _| s.stop()), ("deleted", |_, e| pretend::remove(e)),
            ("died", |_, e| change(e, |t| (t.dead, t.melee) = (true, 0.0))), ("knocked over", |_, e| change(e, |t| (t.limp, t.melee) = (f64::MAX, 0.0))),
        ];
        for (what, end) in ends {
            let _game = pretend::start();
            let (e, me) = (pretend::add(at(0.0)), pretend::add(at(1.0)));
            let mut s = Swings::default();
            seen(&mut s, 1, 100.0, e, me);
            assert_eq!(fists(), 0.0, "{what}");
            end(&mut s, e);
            for _ in 0..30 {
                pretend::step(16.0);
                s.run(pretend::time().unwrap().1, None, |_| None);
            }
            assert_eq!((fists(), s.going.is_none()), (1.0, true), "{what}");
        }
    }

    #[test]
    fn one_who_fights_on_does_no_harm_and_is_made_again() {
        let _game = pretend::start();
        let (e, me) = (pretend::add(at(0.0)), pretend::add(at(1.0)));
        let mut s = Swings::default();
        seen(&mut s, 1, 100.0, e, me);
        for _ in 0..300 {
            change(e, |t| t.melee = f64::MAX);
            pretend::step(16.0);
            s.run(pretend::time().unwrap().1, Some(e), |_| Some(me));
            assert_eq!(fists(), 0.0);
        }
        assert!(s.stuck(pretend::time().unwrap().1) == Some(e) && pretend::often("CLEAR_PED_TASKS") <= 9);
    }

    #[test]
    fn a_swing_is_told_as_it_begins_and_once_more_but_not_being_hit() {
        let _game = pretend::start();
        let (me, other) = (pretend::add(at(0.0)), pretend::add(at(1.0)));
        let mut m = Swings::default();
        let mut look = |ms: f64| {
            pretend::step(ms);
            m.look(pretend::time().unwrap().1, me, |e| (e == other).then_some(At::Person(5)))
        };
        assert_eq!(look(16.0), None);
        change(me, |t| (t.melee, t.target) = (f64::MAX, other));
        assert_eq!(look(16.0), Some(pack(1, At::Person(5))));
        assert_eq!([look(50.0), look(60.0), look(16.0), look(500.0)], [None, Some(pack(1, At::Person(5))), None, None]);
        for n in 2..5 {
            change(me, |t| t.melee = 0.0);
            assert_eq!(look(400.0), None);
            change(me, |t| t.melee = f64::MAX);
            assert_eq!([look(16.0), look(110.0)], [Some(pack(n, At::Person(5))), Some(pack(n, At::Person(5)))]);
        }
        change(me, |t| t.melee = 0.0);
        look(2000.0);
        change(me, |t| (t.melee, t.hp) = (f64::MAX, 80));
        assert_eq!([look(16.0), look(200.0)], [None, None]);
        change(me, |t| t.melee = 0.0);
        look(2000.0);
        change(me, |t| (t.melee, t.target) = (f64::MAX, Entity::default()));
        assert_eq!(look(16.0), None);
    }
}
