//! The world's doors: one that a player opens, slams, kicks in or picks does the same in everyone's game.
//!
//! The game knows each door by a number that is the same in every game. Where its list of doors is, how one
//! is read, and unlocking one and taking that back are from FasterMP (door_probe.rs, forced_doors.rs;
//! GPL-3.0-or-later); that these numbers are 64 bits long is from LuzLink (MIT). The rest was read in the
//! game's own code, and every place of it used here is compared before the first use.
//!
//! Whose doing it is: a door that moves is told of by the player at it. With several at it, by the nearest,
//! and of two as near by the one with the lower number; each next one waits a little longer for that and
//! tells it if nothing comes, as the nearer ones may only stand there. Each time someone takes a door its
//! turn goes up by one: the higher turn counts, and of two the same the lower player number's, so all games
//! end up with the same one telling, and the rest only follow. Whoever told of a door last keeps it in mind
//! as long as it isn't simply shut, sees to it that its closing by itself is told too, and tells it again to
//! players who come near later. How far it stands open is only good for a minute after that player last saw
//! it: it may have shut by itself since. That its lock is off stays known for longer.
//!
//! A lock comes off for the others when a player took it off: a door that offers to be picked or forced, whose lock
//! went with this game's player at it. One that merely stands open in someone's story stays as each game has it.
//! But one that moves with a player at it moves for everyone, also where a script or the story keeps it as it is, as
//! nearly all gates and garage doors are kept (told by a tester, 2026-12-23): what the scripts have set stays, and is
//! overruled by the game's highest layer, which nothing else uses, until nobody is there or a mission begins.
//! One torn off its hinges can't be torn off elsewhere: there it swings open.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::arms::told;
use crate::game::{self, Entity};
use crate::link::{Id, Seat};
use crate::motion::distance;
use crate::world;

pub const TAG: u8 = crate::state::kind::DOORS;
const DOORS: u8 = 1;
const ENTRY: usize = 27;
const IN_ONE: usize = 8;

const WATCHED: f32 = 45.0;
const CLOSE: f32 = 12.0;
const REACH: f32 = 2.5;
const REACH_DRIVING: f32 = 4.5;
const REACH_WIDE: f32 = 8.0;
const REACH_WIDE_DRIVING: f32 = 12.0;
const WIDEST: f32 = 20.0;
const DOUBLE: f32 = 8.0;
const AS_NEAR: f32 = 0.15;
const SHOWN: f32 = 60.0;
const FAR: f32 = 70.0;

const MOVED: f32 = 0.03;
const SHUT: f32 = 0.02;
const TAKEN: f32 = 0.1;
const TUGS: u8 = 3;

const LOOK_MS: f64 = 100.0;
const IDLE_MS: f64 = 400.0;
const FAR_MS: f64 = 1500.0;
const LOOKS_A_FRAME: usize = 4;
const THEIRS_MS: f64 = 350.0;
const NEXT_MS: f64 = 150.0;
const REST_MS: f64 = 250.0;
const REST_TIMES: u8 = 6;
const STILL_OPEN_MS: f64 = 2000.0;
const STILL_OPEN_FOR_MS: f64 = 60_000.0;
const ORDER_MS: f64 = 120.0;
const AGAIN_MS: f64 = 400.0;
const SELDOM_MS: f64 = 1000.0;
const QUICK_TRIES: u8 = 6;
const GIVE_UP_MS: f64 = 20_000.0;
const SEEN_MS: f64 = 60_000.0;
const KEPT_MS: f64 = 1_800_000.0;
const QUIET_MS: f64 = 3000.0;
const LEFT: f32 = 25.0;
const SHUT_FIRST_MS: f64 = 1500.0;
const BUSY_MS: f64 = 500.0;
const LOST_MS: f64 = 1500.0;

const MOST: usize = 128;
const MOST_UNLOCKED: usize = 32;
const UNLOCKS: u8 = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Told {
    pub id: u64,
    pub at: [f32; 3],
    turn: u16,
    n: u16,
    open: f32,
    forced: bool,
    rests: bool,
    only: bool,
}

impl Told {
    fn put(&self, out: &mut Vec<u8>) {
        out.extend(self.id.to_le_bytes());
        self.at.iter().for_each(|v| out.extend(v.to_le_bytes()));
        out.extend(self.turn.to_le_bytes());
        out.extend(self.n.to_le_bytes());
        out.extend(((self.open.clamp(-1.0, 1.0) * 10_000.0) as i16).to_le_bytes());
        out.push(u8::from(self.forced) | u8::from(self.rests) << 1 | u8::from(self.only) << 2);
    }

    fn get(b: &[u8; ENTRY]) -> Option<Told> {
        let two = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        let id = u64::from_le_bytes(b[..8].try_into().ok()?);
        let at: [f32; 3] = std::array::from_fn(|i| f32::from_le_bytes(std::array::from_fn(|k| b[8 + i * 4 + k])));
        let open = f32::from(two(24) as i16) / 10_000.0;
        let ok = id != 0 && at.iter().all(|v| v.is_finite() && v.abs() < 50_000.0) && (-1.0..=1.0).contains(&open) && (b[26] < 4 || b[26] == 7);
        ok.then_some(Told { id, at, turn: two(20), n: two(22), open, forced: b[26] & 1 != 0, rests: b[26] & 2 != 0, only: b[26] & 4 != 0 })
    }
}

fn encode(all: &[Told]) -> Vec<u8> {
    let mut out = vec![TAG, DOORS];
    all.iter().take(IN_ONE).for_each(|t| t.put(&mut out));
    out
}

fn decode(p: &[u8]) -> Vec<Told> {
    match p {
        [TAG, DOORS, rest @ ..] if rest.len() % ENTRY == 0 && rest.len() <= IN_ONE * ENTRY => {
            rest.chunks_exact(ENTRY).filter_map(|e| Told::get(e.try_into().ok()?)).collect()
        }
        _ => Vec::new(),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Look {
    open: f32,
    locked: bool,
    busy: bool,
    broken: bool,
    held: bool,
    can_force: bool,
    story: bool,
}

type Mark = [u32; 13];

enum Unlock {
    Later,
    No,
    Done(Mark),
}

trait Here {
    fn look(&mut self, id: u64) -> Option<Look>;
    fn swing(&mut self, id: u64, to: f32);
    fn unlock(&mut self, id: u64) -> Unlock;
    fn overrule(&mut self, id: u64) -> Unlock;
    fn give_back(&mut self, owed: &Owed, at_once: bool) -> bool;
}

#[derive(Clone, Copy, Debug)]
struct Near {
    id: u64,
    at: [f32; 3],
    other: Option<[f32; 3]>,
    wide: bool,
}

#[derive(Clone, Copy, Debug)]
struct Telling {
    said: f32,
    said_at: f64,
    moved_at: f64,
    rest: u8,
}

#[derive(Clone, Copy, Debug)]
struct Following {
    to: f32,
    speed: f32,
    forced: bool,
    only: bool,
    heard: f64,
    rests: Option<f64>,
    ordered: Option<(f64, f32)>,
    tries: u8,
}

#[derive(Clone, Copy, Debug)]
struct Shared {
    open: f32,
    seen: f64,
    forced: bool,
}

#[derive(Clone, Debug)]
struct Known {
    id: u64,
    at: [f32; 3],
    other: Option<[f32; 3]>,
    wide: bool,
    turn: u16,
    n: u16,
    by: Option<Id>,
    tugs: u8,
    active: f64,
    due: f64,
    was: Option<Look>,
    base: f32,
    opened: bool,
    unsaid: Option<f64>,
    telling: Option<Telling>,
    following: Option<Following>,
    shared: Option<Shared>,
    applied: Option<f32>,
    unlocks: u8,
    around: u8,
    again: (u8, f64),
}

fn goal(to: f32, speed: f32) -> f32 {
    let ahead = (to + speed * 0.25).clamp(-1.0, 1.0);
    if ahead * to > 0.0 { ahead } else { 0.0 }
}

impl Known {
    fn new(id: u64, at: [f32; 3]) -> Known {
        Known {
            id, at, other: None, wide: false, turn: 0, n: 0, by: None, tugs: 0, active: f64::MIN, due: 0.0, was: None, base: 0.0, opened: false, unsaid: None,
            telling: None, following: None, shared: None, applied: None, unlocks: 0, around: 0, again: (0, 0.0),
        }
    }

    fn say(&mut self, now: f64, open: f32, rests: bool) -> Told {
        let forced = self.forced() || std::mem::take(&mut self.opened);
        self.shared = Some(Shared { open, seen: now, forced });
        self.tell(now, Some(open), rests)
    }

    fn tell(&mut self, now: f64, open: Option<f32>, rests: bool) -> Told {
        (self.n, self.active) = (self.n.wrapping_add(1), now);
        Told { id: self.id, at: self.at, turn: self.turn, n: self.n, open: open.unwrap_or(0.0), forced: self.forced(), rests, only: open.is_none() }
    }

    fn forced(&self) -> bool {
        self.shared.is_some_and(|s| s.forced)
    }

    fn stands(&self, now: f64) -> Option<f32> {
        self.shared.filter(|s| now - s.seen <= SEEN_MS).map(|s| s.open)
    }

    fn differs(&self, now: f64) -> bool {
        self.forced() || self.stands(now).is_some_and(|o| o.abs() > MOVED)
    }

    fn settle(&mut self, now: f64, open: f32, me: Id) {
        self.applied = self.following.take().map(|f| f.to).filter(|to| (to - open).abs() <= MOVED);
        self.base = open;
        self.watch_on(now, open, me);
    }

    fn watch_on(&mut self, now: f64, open: f32, me: Id) {
        if self.by == Some(me) && open.abs() > MOVED {
            self.telling = Some(Telling { said: open, said_at: now, moved_at: now - STILL_OPEN_FOR_MS, rest: REST_TIMES });
        }
    }

    fn as_shared(&mut self, now: f64) {
        let (to, forced) = (self.stands(now), self.forced());
        let follow = Following { to: to.unwrap_or(0.0), speed: 0.0, forced, only: to.is_none(), heard: now, rests: Some(now), ordered: None, tries: 0 };
        self.following = (forced || to.is_some()).then_some(follow);
    }

    fn gone(&mut self) {
        (self.was, self.telling, self.unsaid, self.opened) = (None, None, None, false);
    }

    fn newer(&self, now: f64, t: &Told, from: Id) -> bool {
        let ahead = |a: u16, b: u16| a.wrapping_sub(b) as i16;
        let turn = ahead(t.turn, self.turn);
        let Some(by) = self.by else { return true };
        turn > 0
            || turn == 0 && if from == by { ahead(t.n, self.n) > 0 } else { from < by }
            || turn < 0 && now - self.active > QUIET_MS
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Player {
    pub id: Id,
    pub at: [f32; 3],
    pub driving: bool,
}

struct Players<'a> {
    id: Id,
    me: [f32; 3],
    driving: bool,
    others: &'a [Player],
    connected: bool,
}

fn reach(driving: bool, k: &Known) -> f32 {
    match (driving, k.wide) {
        (false, false) => REACH,
        (true, false) => REACH_DRIVING,
        (false, true) => REACH_WIDE,
        (true, true) => REACH_WIDE_DRIVING,
    }
}

fn gap(p: [f32; 3], at: [f32; 3], other: Option<[f32; 3]>) -> f32 {
    let Some(b) = other else { return distance(p, at) };
    let dot = |f: &dyn Fn(usize) -> f32| (0..3).map(f).sum::<f32>();
    let long = dot(&|i| (b[i] - at[i]).powi(2));
    let along = if long > 0.0 { (dot(&|i| (p[i] - at[i]) * (b[i] - at[i])) / long).clamp(0.0, 1.0) } else { 0.0 };
    distance(p, std::array::from_fn(|i| at[i] + (b[i] - at[i]) * along))
}

impl Players<'_> {
    fn at_it(&self, k: &Known) -> bool {
        gap(self.me, k.at, k.other) <= reach(self.driving, k)
    }
    fn before(&self, k: &Known) -> u32 {
        let d = gap(self.me, k.at, k.other);
        self.others.iter().filter(|o| {
            let theirs = gap(o.at, k.at, k.other);
            theirs <= reach(o.driving, k) && (theirs < d - AS_NEAR || theirs <= d + AS_NEAR && o.id < self.id)
        }).count() as u32
    }
    fn wait(&self, k: &Known) -> f64 {
        match self.before(k) {
            0 => 0.0,
            n => THEIRS_MS + NEXT_MS * f64::from(n - 1),
        }
    }
    fn around(&self, at: [f32; 3]) -> u8 {
        self.others.iter().filter(|o| o.id < 8 && distance(o.at, at) <= SHOWN).fold(0, |all, o| all | 1 << o.id)
    }
}

#[derive(Clone, Copy, Debug)]
struct Owed {
    id: u64,
    at: [f32; 3],
    mark: Mark,
    over: bool,
    was: f32,
}

#[derive(Default)]
struct Share {
    me: Id,
    here: Option<([f32; 3], bool)>,
    known: Vec<Known>,
    unlocked: Vec<Owed>,
    out: Vec<Told>,
    sent_at: f64,
    back_at: f64,
    ends: Option<f64>,
    counts: [u32; 4],
}

impl Share {
    fn entry(&mut self, now: f64, id: u64, at: [f32; 3]) -> Option<&mut Known> {
        if let Some(i) = self.known.iter().position(|k| k.id == id) {
            return self.known.get_mut(i);
        }
        if self.known.len() >= MOST {
            let idle = |k: &Known| k.telling.is_none_or(|t| t.rest >= REST_TIMES) && k.following.is_none();
            let all = self.known.iter().enumerate().filter(|(_, k)| idle(k));
            let (i, _) = all.min_by(|(_, a), (_, b)| a.differs(now).cmp(&b.differs(now)).then(a.active.total_cmp(&b.active)))?;
            self.known.swap_remove(i);
        }
        self.known.push(Known { due: now, ..Known::new(id, at) });
        self.known.last_mut()
    }

    fn hear(&mut self, now: f64, from: Id, t: Told) {
        let (me, here) = (self.me, self.here);
        if from == me {
            return;
        }
        let Some(k) = self.entry(now, t.id, t.at) else { return };
        if distance(k.at, t.at) > if k.wide { WIDEST } else { 3.0 } || !k.newer(now, &t, from) {
            return;
        }
        let theirs = k.turn == t.turn && k.by == Some(from);
        let to = if t.open.abs() < SHUT { 0.0 } else { t.open };
        let forced = t.forced || k.forced();
        let new = forced != k.forced();
        (k.turn, k.n, k.by, k.active) = (t.turn, t.n, Some(from), now);
        if t.only {
            (k.telling, k.unsaid, k.opened, k.again.0) = (None, None, false, 0);
            if new {
                k.shared = Some(k.shared.map_or(Shared { open: 0.0, seen: f64::MIN, forced }, |s| Shared { forced, ..s }));
                match &mut k.following {
                    Some(f) => f.forced = true,
                    None => k.as_shared(now),
                }
                k.due = k.due.min(now);
            }
            return;
        }
        let done = k.following.is_none() && k.applied.is_some_and(|a| (a - to).abs() < 0.01) && !new;
        if theirs && t.rests && done && here.is_some_and(|(p, driving)| gap(p, k.at, k.other) <= reach(driving, k)) {
            return;
        }
        let was = k.following.filter(|_| theirs);
        let gone = was.filter(|f| f.rests.is_none()).map_or(0.0, |f| now - f.heard);
        let speed = was.filter(|_| !t.rests && (30.0..600.0).contains(&gone)).map_or(0.0, |f| ((t.open - f.to) / gone as f32 * 1000.0).clamp(-4.0, 4.0));
        let same = k.following.filter(|f| t.rests && f.rests.is_some() && !f.only && (f.to - to).abs() < 0.01);
        k.following = Some(Following {
            to, speed, forced, only: false, heard: now, rests: t.rests.then(|| same.and_then(|f| f.rests).unwrap_or(now)),
            ordered: was.and_then(|f| f.ordered), tries: same.map_or(0, |f| f.tries),
        });
        (k.telling, k.unsaid, k.opened, k.shared, k.again.0) = (None, None, false, Some(Shared { open: to, seen: now, forced }), 0);
        k.due = k.due.min(now);
    }

    fn let_go(&mut self, now: f64, id: Id, heir: Id) {
        let me = self.me;
        for k in self.known.iter_mut().filter(|k| k.by == Some(id)) {
            k.by = Some(heir);
            match &mut k.following {
                Some(f) => (f.speed, f.rests) = (0.0, f.rests.or(Some(now))),
                None => {
                    if let Some(l) = k.was {
                        k.watch_on(now, l.open, me);
                    }
                }
            }
        }
    }

    fn rest(&mut self, began: f64) {
        for k in &mut self.known {
            k.gone();
            k.following = k.following.filter(|f| f.heard > began);
        }
        self.out.clear();
        self.unlocked.retain(|u| u.over);
    }

    fn load(&mut self) {
        self.stop();
        self.unlocked.retain(|u| u.over);
    }

    fn mission(&mut self, first: bool) {
        if first {
            self.known.clear();
        }
        self.idle();
    }

    fn hand_over(&mut self, now: f64, here: &mut impl Here) {
        if !self.unlocked.iter().any(|u| u.over) {
            self.ends = None;
            return;
        }
        let since = *self.ends.get_or_insert(now);
        if now - self.back_at < LOOK_MS {
            return;
        }
        self.back_at = now;
        self.unlocked.retain(|u| {
            if !u.over {
                return true;
            }
            if now - since < SHUT_FIRST_MS && here.look(u.id).is_some_and(|l| (l.open - u.was).abs() > MOVED && !l.locked && !l.broken) {
                here.swing(u.id, u.was);
                return true;
            }
            !here.give_back(u, true)
        });
    }

    fn idle(&mut self) {
        self.out.clear();
        for k in &mut self.known {
            k.gone();
            k.following = None;
        }
    }

    fn stop(&mut self) {
        self.known.clear();
        self.out.clear();
    }

    fn run(&mut self, now: f64, p: &Players, near: &[Near], here: &mut impl Here) -> Vec<Told> {
        (self.me, self.here) = (p.id, Some((p.me, p.driving)));
        for n in near.iter().filter(|n| distance(n.at, p.me) <= WATCHED) {
            if let Some(k) = self.entry(now, n.id, n.at) {
                (k.other, k.wide) = (n.other, n.wide);
            }
        }
        self.known.retain(|k| {
            k.telling.is_some() || k.following.is_some() || distance(k.at, p.me) <= WATCHED + 3.0
                || now - k.active < if k.differs(now) { KEPT_MS } else { STILL_OPEN_FOR_MS }
        });
        self.back(now, p, here);
        if !p.connected {
            self.idle();
            return Vec::new();
        }
        let mut say: Vec<Told> = self.known.iter_mut().filter_map(|k| again(k, now, p)).collect();
        let mut due: Vec<usize> = (0..self.known.len()).filter(|i| self.known[*i].due <= now).collect();
        due.sort_by(|a, b| self.known[*a].due.total_cmp(&self.known[*b].due));
        for i in due.into_iter().take(LOOKS_A_FRAME) {
            let k = &mut self.known[i];
            let far = distance(k.at, p.me);
            let lively = k.telling.is_some_and(|t| t.rest < REST_TIMES) || k.following.is_some() || k.unsaid.is_some() || gap(p.me, k.at, k.other) <= reach(p.driving, k) + 1.0;
            k.due = now + if lively { LOOK_MS } else if far <= CLOSE || k.telling.is_some() { IDLE_MS } else { FAR_MS };
            let Some(l) = (if far <= SHOWN { here.look(k.id) } else { None }) else {
                k.gone();
                k.following = k.following.filter(|f| now - f.heard < LOST_MS);
                continue;
            };
            if k.was.is_none() {
                k.base = if p.at_it(k) && !l.held { 0.0 } else { l.open };
                if k.following.is_none() && k.shared.is_some() {
                    k.as_shared(now);
                }
            }
            if k.following.is_some() {
                follow(k, now, p, l, here, &mut self.unlocked, &mut self.counts);
            } else if l.locked && k.was.is_some_and(|w| !w.locked) && k.unlocks < UNLOCKS && self.unlocked.iter().any(|u| u.id == k.id) {
                k.as_shared(now);
            } else if let Some(t) = watch(k, now, p, l, self.unlocked.iter().any(|u| u.over && u.id == k.id)) {
                self.counts[0] += u32::from(t.n == 1);
                say.push(t);
            }
            k.was = Some(l);
            if let (Some(_), Some(s)) = (k.telling, &mut k.shared) {
                s.seen = now;
            }
        }
        for t in say {
            match self.out.iter_mut().find(|o| o.id == t.id) {
                Some(o) => *o = t,
                None => self.out.push(t),
            }
        }
        self.out.retain(|o| !self.known.iter().any(|k| k.id == o.id && k.by != Some(p.id)));
        if self.out.is_empty() || now - self.sent_at < LOOK_MS {
            return Vec::new();
        }
        self.sent_at = now;
        self.out.drain(..self.out.len().min(IN_ONE)).collect()
    }

    fn back(&mut self, now: f64, p: &Players, here: &mut impl Here) {
        if self.unlocked.is_empty() || now - self.back_at < 1000.0 {
            return;
        }
        self.back_at = now;
        let gone = |u: &Owed| {
            let far = |d: f32| distance(u.at, p.me) > d && !p.others.iter().any(|o| distance(o.at, u.at) <= d);
            let used = || self.known.iter().any(|k| k.id == u.id && (k.following.is_some() || k.stands(now).is_some_and(|o| (o - u.was).abs() > MOVED)));
            if u.over { far(LEFT) && !used() } else { distance(u.at, p.me) > FAR }
        };
        let Some(i) = self.unlocked.iter().position(gone) else { return };
        let u = self.unlocked.remove(i);
        if u.over && here.look(u.id).is_some_and(|l| (l.open - u.was).abs() > MOVED && !l.busy && !l.locked && !l.broken) {
            here.swing(u.id, u.was);
        }
        if !here.give_back(&u, false) {
            self.unlocked.push(u);
            self.back_at = now - 900.0;
        }
    }
}

fn again(k: &mut Known, now: f64, p: &Players) -> Option<Told> {
    let around = p.around(k.at);
    let came = around & !std::mem::replace(&mut k.around, around) != 0;
    if k.by != Some(p.id) || !k.differs(now) || k.following.is_some() || k.telling.is_some_and(|t| t.rest < REST_TIMES) {
        k.again.0 = 0;
        return None;
    }
    if came {
        k.again = (REST_TIMES, now);
    }
    if k.again.0 == 0 || now < k.again.1 {
        return None;
    }
    k.again = (k.again.0 - 1, now + REST_MS);
    let open = k.stands(now);
    Some(k.tell(now, open, true))
}

fn watch(k: &mut Known, now: f64, p: &Players, l: Look, over: bool) -> Option<Told> {
    k.opened |= k.was.is_some_and(|w| w.locked && !w.held && !w.story && (w.can_force || l.broken)) && !l.locked && !l.story && p.at_it(k);
    if let Some(mut t) = k.telling {
        let (moves, open) = ((l.open - t.said).abs() > 0.01, l.open.abs() > MOVED);
        if moves && t.rest > 0 && now - *k.unsaid.get_or_insert(now) < p.wait(k) {
            return None;
        }
        k.unsaid = None;
        if moves {
            (t.moved_at, t.rest) = (now, 0);
        }
        let rests = now - t.moved_at >= REST_MS;
        let stays = open && p.at_it(k) && now - t.moved_at < STILL_OPEN_FOR_MS;
        let wait = if !rests { LOOK_MS - 1.0 } else if t.rest < REST_TIMES { REST_MS } else if stays { STILL_OPEN_MS } else { f64::INFINITY };
        let say = k.opened || rests && t.rest == 0 || now - t.said_at >= wait;
        if say {
            (t.said, t.said_at) = (l.open, now);
            t.rest = if rests { (t.rest + 1).min(REST_TIMES) } else { 0 };
        }
        let over = rests && t.rest >= REST_TIMES && !open;
        (k.telling, k.base) = ((!over).then_some(t), l.open);
        return say.then(|| k.say(now, l.open, rests));
    }
    let taken = now - k.active < QUIET_MS && k.by.is_some_and(|b| b != p.id);
    if (l.open - k.base).abs() <= if taken { TAKEN } else { MOVED } && !k.opened {
        k.unsaid = None;
        return None;
    }
    if !p.at_it(k) || taken && (k.tugs >= TUGS || over && !l.busy) {
        (k.base, k.opened, k.unsaid) = (l.open, false, None);
        return None;
    }
    let wait = p.wait(k);
    if wait > 0.0 && now - *k.unsaid.get_or_insert(now) < wait {
        return None;
    }
    (k.unsaid, k.applied, k.around) = (None, None, p.around(k.at));
    k.tugs = if taken { k.tugs + 1 } else { 0 };
    (k.turn, k.n, k.by) = (k.turn.wrapping_add(1), 0, Some(p.id));
    k.telling = Some(Telling { said: l.open, said_at: now, moved_at: now, rest: 0 });
    Some(k.say(now, l.open, false))
}

fn follow(k: &mut Known, now: f64, p: &Players, l: Look, here: &mut impl Here, unlocked: &mut Vec<Owed>, counts: &mut [u32; 4]) {
    let Some(mut f) = k.following else { return };
    if f.rests.is_none() && now - f.heard > LOST_MS {
        (f.rests, f.speed) = (Some(now), 0.0);
    }
    if f.only {
        f.to = l.open;
    }
    k.following = Some(f);
    if l.locked {
        let owed = unlocked.iter().any(|u| u.id == k.id);
        k.unlocks = if owed { k.unlocks } else { 0 };
        let may = k.unlocks < UNLOCKS && (owed || unlocked.len() < MOST_UNLOCKED);
        let (mut over, mut how) = (false, if may && f.forced && !l.story { here.unlock(k.id) } else { Unlock::No });
        if may && matches!(how, Unlock::No) && !f.only && (l.open - f.to).abs() > MOVED {
            (over, how) = (true, here.overrule(k.id));
        }
        match how {
            Unlock::Done(mark) => {
                (k.unlocks, counts[1]) = (k.unlocks + 1, counts[1] + 1);
                let was = unlocked.iter().find(|u| u.id == k.id && u.over).map_or(l.open, |u| u.was);
                unlocked.retain(|u| u.id != k.id);
                unlocked.push(Owed { id: k.id, at: k.at, mark, over, was });
            }
            Unlock::Later => {}
            Unlock::No if f.rests.is_some() => k.settle(now, l.open, p.id),
            Unlock::No => {}
        }
        return;
    }
    let goal = goal(f.to, f.speed);
    let there = (l.open - goal).abs() <= MOVED && (goal != 0.0 || l.open.abs() <= SHUT);
    if let Some(since) = f.rests {
        if there || l.broken || now - since > GIVE_UP_MS {
            counts[if there { 2 } else { 3 }] += 1;
            return k.settle(now, l.open, p.id);
        }
        if l.busy && p.at_it(k) && p.before(k) == 0 && k.tugs < TUGS {
            (k.following, k.base) = (None, f.to);
            return;
        }
    }
    let wait = match f.ordered {
        None => 0.0,
        Some((_, to)) if (to - goal).abs() > SHUT => ORDER_MS,
        Some(_) if f.tries < QUICK_TRIES => AGAIN_MS,
        Some(_) => SELDOM_MS,
    };
    if !there && !l.busy && !l.broken && f.ordered.is_none_or(|o| now - o.0 >= wait) {
        f.ordered = Some((now, goal));
        f.tries = f.tries.saturating_add(1);
        here.swing(k.id, goal);
    }
    k.following = Some(f);
}

const LIST: usize = 0x7C2_2880;
const ROOM: usize = 0x7C2_2DF0;
const THINGS: usize = 0xABB_E2E8;
const DOOR_IS: usize = 0x633_F2B0;
const THING_IS: usize = 0x633_E180;
const SHAPE_IS: usize = 0x653_5930;
const BUCKET: usize = 0x110;

const LOCKED: u32 = 1;
const CAN_FORCE: u32 = 0x1FC2;
const BROKEN: u32 = 0x8_0000;
const IN_USE: u32 = 0x10_0000;
const STUCK: u32 = 0x20_0000;
const LAYERS: std::ops::RangeInclusive<usize> = 7..=12;
const OURS: usize = 7;
const OVER: usize = 12;

const SWING: usize = 0x1DD_F9A0;
const FLAGS: usize = 0x17C_A700;

const CODE: &[(usize, &[u8])] = &[
    (0x68_67F6, &[0x8B, 0x15, 0x84, 0xC0, 0x59, 0x07]),
    (0x68_6807, &[0x48, 0x8B, 0x05, 0x7A, 0xC0, 0x59, 0x07]),
    (0x68_6814, &[0x41, 0x80, 0xE0, 0x7F, 0xC1, 0xE9, 0x07]),
    (0x68_6825, &[0x21, 0xD1, 0x4C, 0x69, 0xC1, 0x10, 0x01, 0x00, 0x00]),
    (0x3CE_3B52, &[0x8B, 0x4E, 0x2C, 0xE8, 0x86, 0x68, 0x7C, 0x01]),
    (0x3CE_2964, &[0xE8, 0x97, 0x3D, 0x9A, 0xFC, 0x48, 0x85, 0xC0, 0x74, 0x12, 0x0F, 0xB7, 0x80, 0xE4, 0, 0, 0, 0xC5, 0xF9, 0x6E, 0xC0, 0xC4, 0xE2, 0x79]),
    (0x2C1_7F30, &[0x89, 0xCA, 0x81, 0xE2, 0, 0, 0x28, 0, 0x81, 0xFA, 0, 0, 0x08, 0, 0x74, 0x0C, 0x89, 0xC8, 0x25, 0x01, 0, 0x30, 0, 0x75, 0x03, 0xB0, 0x01, 0xC3]),
    (0x3CE_103E, &[0x8A, 0x40, 0x36, 0x24, 0x10, 0xC0, 0xE8, 0x04]),
    (SWING, &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x20, 0xC5, 0xF8]),
    (0x5BE_71D9, &[0xE9, 0xC2, 0x87, 0x1F, 0xFC]),
    (0x1DD_FA12, &[0xC6, 0x86, 0x00, 0x01, 0, 0, 0x04, 0x88, 0x9E, 0x01, 0x01, 0, 0]),
    (FLAGS, &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x8B, 0x05, 0x1D, 0xE4, 0x63, 0x05, 0x65, 0x4C, 0x8B, 0x0C, 0x25, 0x58, 0, 0, 0]),
    (0x17C_A57F, &[0x44, 0x0F, 0xB6, 0xC3, 0x48, 0x8D, 0x54, 0x24, 0x24, 0x48, 0x89, 0xC1, 0x41, 0x83, 0xC0, 0x07, 0x89, 0x3A, 0x89, 0x72, 0x04, 0x89, 0x6A, 0x08, 0xE8, 0x64, 0x01, 0, 0]),
    (0x3CD_6F2F, &[0x48, 0x8D, 0x3D, 0xAA, 0xD5, 0xDF, 0x06, 0x48, 0x89, 0xF9, 0xE8, 0x02, 0xDC, 0x32, 0xFC]),
    (0x3CD_6F63, &[0xE9, 0x48, 0x6B, 0x0C, 0x01]),
    (0x3CD_5FFF, &[0x48, 0x8D, 0x3D, 0xDA, 0xE4, 0xDF, 0x06, 0x48, 0x89, 0xF9, 0xE8, 0x32, 0xEB, 0x32, 0xFC]),
    (0x3CD_603A, &[0xE9, 0x71, 0x7A, 0x0C, 0x01]),
    (0x135_EF45, &[0x48, 0x8B, 0x0D, 0xA4, 0x3E, 0x8C, 0x06, 0x8B, 0x51, 0x0C]),
    (0x135_EF5C, &[0x48, 0x8B, 0x41, 0x28, 0x44, 0x8B, 0x49, 0x30]),
    (0x3AE_966A, &[0x8B, 0x47, 0x20, 0xFF, 0xC8, 0x66, 0x83, 0xF8, 0x02]),
    (0x3AE_7A52, &[0x48, 0x8B, 0x48, 0x18, 0xE8, 0x15, 0xD8, 0x87, 0x01]),
    (0x135_EFAE, &[0x41, 0x80, 0x7C, 0x19, 0x22, 0x00]),
];

static BROKE: AtomicBool = AtomicBool::new(false);

fn base() -> Option<usize> {
    static BASE: OnceLock<Option<usize>> = OnceLock::new();
    BASE.get_or_init(|| {
        let base = world::base()?;
        let other = CODE.iter().find(|(at, is)| world::code(base + at, is.len()).is_none_or(|b| b != *is));
        let Some((at, _)) = other else { return crate::safely::scripts_lock().map(|_| base) };
        told("doors", &format!("not shared: the game's code at {at:X} isn't as expected"));
        None
    }).filter(|_| !BROKE.load(Relaxed))
}

fn bytes(at: usize, n: usize) -> Option<Vec<u8>> {
    #[cfg(test)]
    tests::READS.with(|r| r.set(r.get() + 1));
    world::bytes(at, n)
}

fn long(b: &[u8], at: usize) -> usize {
    b.get(at..at + 8).and_then(|b| b.try_into().ok()).map_or(0, usize::from_le_bytes)
}
fn word(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes)
}
fn pointer(p: usize) -> Option<usize> {
    (0x1_0000..0x8000_0000_0000).contains(&p).then_some(p)
}

fn half(h: u16) -> f32 {
    let (sign, e, m) = (if h & 0x8000 != 0 { -1.0 } else { 1.0 }, i32::from(h >> 10 & 31), f32::from(h & 1023));
    match e {
        0 => sign * m * 2f32.powi(-24),
        31 => f32::NAN,
        _ => sign * (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    }
}

fn doors_in(bucket: &[u8]) -> impl Iterator<Item = (u64, usize)> + '_ {
    let (marks, pairs) = bucket.split_at(bucket.len().min(16));
    marks.iter().zip(pairs.chunks_exact(16)).filter_map(|(mark, pair)| {
        let id = long(pair, 0) as u64;
        (*mark < 128 && id != 0 && id as u8 & 127 == *mark).then_some((id, pointer(long(pair, 8))?))
    })
}

struct Record(Vec<u8>, usize);

impl Record {
    const SIZE: usize = 0x108;

    fn id(&self) -> u64 {
        long(&self.0, 16) as u64
    }
    fn flags(&self) -> u32 {
        word(&self.0, 0x34)
    }
    fn thing(&self) -> Option<u32> {
        Some(word(&self.0, 0x2C)).filter(|h| h & 0x1_FFFF != 0x1_FFFF)
    }
    fn hinged(&self) -> bool {
        matches!(word(&self.0, 0x20) as u16, 1 | 2)
    }
    fn moves(&self) -> bool {
        word(&self.0, 0x20) as u16 != 0
    }
    fn layer(&self, n: usize, flag: u32) -> Option<bool> {
        let at = 0x40 + n * 8;
        (word(&self.0, at) & flag != 0).then(|| word(&self.0, at + 4) & flag != 0)
    }
    fn held(&self) -> bool {
        let wants = |flag| LAYERS.into_iter().rev().find_map(|n| self.layer(n, flag)) == Some(true);
        self.flags() & (LOCKED | STUCK | BROKEN) == STUCK || wants(LOCKED) || wants(STUCK)
    }
    fn story(&self) -> bool {
        LAYERS.into_iter().filter(|n| ![OURS, OVER].contains(n)).any(|n| word(&self.0, 0x40 + n * 8) != 0)
    }
    fn overruled(&self) -> u32 {
        [LOCKED, STUCK].into_iter().filter(|f| self.layer(OVER, *f) == Some(false)).fold(0, |a, f| a | f)
    }
    fn kept(&self) -> bool {
        self.0.get(0x22).is_some_and(|k| *k != 0)
    }
    fn other(&self) -> Option<u64> {
        Some(long(&self.0, 0x18) as u64).filter(|id| *id != 0)
    }
    fn may_unlock(&self) -> bool {
        let free = [LOCKED, STUCK].into_iter().filter(|f| self.flags() & f != 0).all(|f| self.free(f));
        !self.held() && !self.story() && free && self.flags() & CAN_FORCE != 0
    }
    fn give_back(&self, mark: &Mark) -> Option<Act> {
        self.look().filter(|l| l.open.abs() <= SHUT && !l.busy && self.mark() == *mark)?;
        let ours = [LOCKED, STUCK].into_iter().filter(|f| self.layer(OURS, *f) == Some(false)).fold(0, |a, f| a | f);
        Some(Act::Flags([0, 0, ours]))
    }
    fn hand_back(&self, was: f32, at_once: bool) -> Option<Act> {
        self.look().filter(|l| at_once || (l.open - was).abs() <= MOVED && !l.busy)?;
        Some(Act::Over([0, 0, self.overruled()])).filter(|_| self.overruled() != 0)
    }
    fn mark(&self) -> Mark {
        std::array::from_fn(|i| word(&self.0, if i < 12 { 0x40 + OURS * 8 + i * 4 } else { 0xD8 }))
    }
    fn free(&self, flag: u32) -> bool {
        LAYERS.into_iter().all(|n| self.layer(n, flag).is_none())
    }
    fn look(&self) -> Option<Look> {
        let (flags, open) = (self.flags(), half(word(&self.0, 0xE4) as u16));
        let broken = flags & (BROKEN | STUCK) == BROKEN;
        (open.is_finite() && open.abs() < 1.5).then(|| Look {
            open: open.clamp(-1.0, 1.0),
            locked: flags & (LOCKED | STUCK) != 0 && !broken,
            busy: flags & IN_USE != 0,
            broken,
            held: self.held(),
            can_force: flags & CAN_FORCE != 0,
            story: self.story(),
        })
    }
}

struct List {
    base: usize,
    buckets: u32,
    table: usize,
    things: (usize, usize, u32),
}

impl List {
    fn open() -> Option<List> {
        let base = base()?;
        let head = bytes(base + LIST, 16)?;
        let buckets = word(&head, 0);
        let things = bytes(pointer(long(&bytes(base + THINGS, 8)?, 0))?, 52)?;
        let ok = buckets.is_power_of_two() && buckets <= 4096 && word(&things, 8) == 0x110 && word(&things, 48) == 0x1_FFFF;
        ok.then_some(List { base, buckets, table: pointer(long(&head, 8))?, things: (pointer(long(&things, 0))?, pointer(long(&things, 40))?, word(&things, 12)) })
    }

    fn bucket(&self, n: u32) -> Option<Vec<u8>> {
        bytes(self.table + (n & (self.buckets - 1)) as usize * BUCKET, BUCKET)
    }

    fn find(&self, id: u64) -> Option<Record> {
        let first = id as u32 >> 7;
        for n in 0..self.buckets.min(16) {
            let b = self.bucket(first.wrapping_add(n))?;
            if let Some((_, at)) = doors_in(&b).find(|d| d.0 == id) {
                return self.record(id, at);
            }
            if b[..16].contains(&0x80) {
                return None;
            }
        }
        None
    }

    fn record(&self, id: u64, at: usize) -> Option<Record> {
        let r = Record(bytes(at, Record::SIZE)?, at);
        (long(&r.0, 0) == self.base + DOOR_IS && r.id() == id).then_some(r)
    }

    fn place(&self, r: &Record) -> Option<[f32; 3]> {
        let handle = r.thing()?;
        let i = handle & 0x1_FFFF;
        let (room, marks, most) = self.things;
        let mark = word(&bytes(marks + i as usize * 4, 4).filter(|_| i < most)?, 0);
        if mark & 0x1_FFFF != 0x1_FFFF || mark & 0x7FE_0000 != handle & 0xFFFE_0000 {
            return None;
        }
        let thing = bytes(room + i as usize * 0x110, 0x40)?;
        let shape = bytes(pointer(long(&thing, 0x38)).filter(|_| long(&thing, 0) == self.base + THING_IS)?, 0x9C)?;
        let at: [f32; 3] = std::array::from_fn(|k| f32::from_bits(word(&shape, 0x90 + k * 4)));
        (long(&shape, 0) == self.base + SHAPE_IS && at.iter().all(|v| v.is_finite())).then_some(at)
    }

    fn usable(&self, id: u64) -> Option<Record> {
        self.find(id).filter(|r| r.moves() && r.kept() && self.place(r).is_some())
    }

    fn other(&self, r: &Record, at: [f32; 3]) -> Option<[f32; 3]> {
        self.place(&self.find(r.other()?)?).filter(|o| distance(*o, at) <= DOUBLE)
    }
}

#[derive(Clone, Copy)]
enum Act {
    Swing(f32),
    Flags([u32; 3]),
    Over([u32; 3]),
}

/// The one place where a function of the game is called. `None` if it broke.
///
/// # Safety
/// `to` is the one of the game's two functions for this kind of `act`, `door` a loaded door's record, and this
/// thread holds the scripts' lock.
unsafe fn does(to: usize, door: usize, act: &Act) -> Option<u64> {
    use crate::safely::call;
    // SAFETY: by the caller. The masks are only read, and only during the call. The door isn't swung at once, but by
    // its own swing; and with 2 it stops at whoever is in the way and lets go, where 0 pushes through.
    unsafe {
        match act {
            Act::Swing(ratio) => call("swinging a door", to, [door as u64, crate::game::f(*ratio), 0, 2]),
            Act::Flags(masks) => call("the flags of a door", to, [door as u64, masks.as_ptr() as u64, OURS as u64]),
            Act::Over(masks) => call("the flags of a door", to, [door as u64, masks.as_ptr() as u64, OVER as u64]),
        }
    }
}

fn with(id: u64, act: impl FnOnce(&Record) -> Option<Act>) -> Option<()> {
    let base = base()?;
    crate::safely::locked(|| {
        let r = List::open()?.usable(id)?;
        let act = act(&r)?;
        let to = if matches!(act, Act::Swing(_)) { SWING } else { FLAGS };
        // SAFETY: the game's own functions, their first bytes and how they are handed these compared in `base()`.
        // `r` was copied just now, under the lock, from a loaded door in the game's own list.
        let done = unsafe { does(base + to, r.1, &act) };
        if done.is_none() && !BROKE.swap(true, Relaxed) {
            told("doors", &format!("not shared any more until the game is started again: its code at {to:X} broke with {id:016X}"));
        }
        done.map(drop)
    })?
}

struct Real {
    list: List,
    me: Entity,
}

impl Here for Real {
    fn look(&mut self, id: u64) -> Option<Look> {
        self.list.usable(id)?.look()
    }

    fn swing(&mut self, id: u64, to: f32) {
        if world::physics_at_work() || !to.is_finite() {
            return;
        }
        let may = |r: &Record| !r.held() && r.look().is_some_and(|l| !l.locked && !l.busy && !l.broken);
        if with(id, |r| may(r).then_some(Act::Swing(to.clamp(-1.0, 1.0)))).is_some() {
            told("doors: swung as another's", &format!("{id:016X} to {to:.2}"));
        }
    }

    fn unlock(&mut self, id: u64) -> Unlock {
        let Some(r) = self.list.usable(id) else { return Unlock::Later };
        if !r.may_unlock() {
            return Unlock::No;
        }
        if world::physics_at_work() || !game::owns_things() {
            return Unlock::Later;
        }
        if with(id, |r| r.may_unlock().then(|| Act::Flags([r.flags() & (LOCKED | STUCK), 0, 0]))).is_none() {
            return Unlock::Later;
        }
        let Some(after) = self.list.usable(id) else { return Unlock::Later };
        told("doors: unlocked as another's", &format!("{id:016X} flags {:08X}, now {:08X}", r.flags(), after.flags()));
        Unlock::Done(after.mark())
    }

    fn overrule(&mut self, id: u64) -> Unlock {
        let Some(r) = self.list.usable(id) else { return Unlock::Later };
        if r.look().is_none_or(|l| l.broken) {
            return Unlock::No;
        }
        if world::physics_at_work() || !game::owns_things() {
            return Unlock::Later;
        }
        if with(id, |r| r.look().filter(|l| !l.broken && !l.busy).map(|_| Act::Over([LOCKED | STUCK, 0, 0]))).is_none() {
            return Unlock::Later;
        }
        let Some(after) = self.list.usable(id) else { return Unlock::Later };
        told("doors: moves for another, whatever the scripts here want", &format!("{id:016X} flags {:08X}, now {:08X}, layers {:X?}", r.flags(), after.flags(), after.mark()));
        if after.flags() & (LOCKED | STUCK) != 0 { Unlock::No } else { Unlock::Done(after.mark()) }
    }

    fn give_back(&mut self, owed: &Owed, at_once: bool) -> bool {
        let (id, mark) = (owed.id, &owed.mark);
        let indoors = || !game::exists("GET_INTERIOR_FROM_ENTITY") || !game::exists("IS_VALID_INTERIOR") || crate::ambience::interior_of(self.me) != 0;
        if !at_once && indoors() || world::physics_at_work() || !game::owns_things() {
            return false;
        }
        if self.list.find(id).is_none_or(|r| if owed.over { r.overruled() == 0 } else { r.mark() != *mark }) {
            told("doors: no lock to give back", &format!("{id:016X}"));
            return true;
        }
        let given = with(id, |r| if owed.over { r.hand_back(owed.was, at_once) } else { r.give_back(mark) }).is_some();
        if !given {
            told("doors: its lock waits", &format!("{id:016X} here {} {:?}", self.list.usable(id).is_some(), self.list.find(id).and_then(|r| r.look())));
        }
        if given {
            told("doors: the lock given back", &format!("{id:016X}, overruled {}, at once {at_once}", owed.over));
        }
        given
    }
}

struct Room {
    items: usize,
    marks: usize,
    most: usize,
    used: u32,
}

impl Room {
    fn open(base: usize) -> Option<Room> {
        let b = bytes(pointer(long(&bytes(base + ROOM, 8)?, 0))?, 52)?;
        let r = Room { items: pointer(long(&b, 0))?, marks: pointer(long(&b, 40))?, most: word(&b, 12) as usize, used: word(&b, 48) };
        (word(&b, 8) as usize == Room::EACH && r.most <= 1 << 17 && r.used != 0).then_some(r)
    }
    const EACH: usize = 0x130;

    fn loaded(&self, from: usize, n: usize) -> Vec<Record> {
        let n = n.min(self.most.saturating_sub(from));
        let Some(marks) = bytes(self.marks + from * 4, n * 4).filter(|_| n > 0) else { return Vec::new() };
        let used = |i: &usize| word(&marks, i * 4) & self.used == self.used;
        let (Some(a), Some(b)) = ((0..n).find(used), (0..n).rfind(used)) else { return Vec::new() };
        let first = self.items + (from + a) * Room::EACH;
        let Some(all) = bytes(first, (b - a) * Room::EACH + Record::SIZE) else { return Vec::new() };
        (a..=b).filter(used).filter_map(|i| {
            let r = all.get((i - a) * Room::EACH..)?.get(..Record::SIZE)?;
            (word(r, 0x2C) & 0x1_FFFF != 0x1_FFFF).then(|| Record(r.to_vec(), first + (i - a) * Room::EACH))
        }).collect()
    }
}

#[cfg(feature = "dev")]
pub fn list_for_test(me: [f32; 3], far: f32) {
    let Some((list, room)) = List::open().and_then(|l| Some((Room::open(l.base)?, l))).map(|(r, l)| (l, r)) else { return crate::game::note("doors: no list") };
    let mut all: Vec<(f32, String)> = room.loaded(0, room.most).into_iter().filter(|r| long(&r.0, 0) == list.base + DOOR_IS && r.id() != 0).filter_map(|r| {
        let at = list.place(&r)?;
        let d = distance(at, me);
        (d <= far).then(|| (d, format!("{:016X} kind {} open {:.2} kept {} held {} flags {:08X} layers {:X?} {d:.1} m at {at:.1?}: {:?}", r.id(), word(&r.0, 0x20) as u16, half(word(&r.0, 0xE4) as u16), r.kept(), r.held(), r.flags(), r.mark(), r.look())))
    }).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    crate::game::note(&format!("doors: {} within {far} m", all.len()));
    all.iter().take(60).for_each(|a| crate::game::note(&format!("doors: {}", a.1)));
}

#[cfg(feature = "dev")]
pub fn swing_for_test(id: u64, to: f32) {
    let over = with(id, |r| r.look().filter(|l| l.locked).map(|_| Act::Over([LOCKED | STUCK, 0, 0])));
    crate::game::note(&format!("swing: {id:016X} to {to}: {:?}, overruled {over:?}, layers {:X?}", with(id, |_| Some(Act::Swing(to))), List::open().and_then(|l| l.find(id)).map(|r| r.mark())));
}

#[derive(Default)]
struct Finder {
    next: usize,
    due: f64,
    ran: f64,
    found: Vec<Near>,
    near: Vec<Near>,
}

impl Finder {
    const EACH_MS: f64 = 16.0;
    const PLACES: usize = 64;
    const LOOKS: usize = 4;
    const MOST: usize = 64;

    fn run(&mut self, now: f64, list: &List, room: impl FnOnce() -> Option<Room>, me: [f32; 3]) {
        if now < self.due {
            return;
        }
        self.due = now + Self::EACH_MS;
        // A frame of a slow game stands for more than one: at 20 a second as much is gone through in a second as at
        // 30, so the doors of a place just come to are known as soon. At 30 and more a second as it always was, and
        // never more than three times as much at once.
        let gap = if self.ran > 0.0 { now - self.ran } else { 0.0 };
        self.ran = now;
        let times = if gap > 40.0 && gap.is_finite() { (gap / (1000.0 / 30.0)).min(3.0) } else { 1.0 };
        let (places, looks) = ((Self::PLACES as f64 * times).round() as usize, (Self::LOOKS as f64 * times).round() as usize);
        let Some(room) = room() else { return };
        if self.next >= room.most {
            self.next = 0;
            self.near = std::mem::take(&mut self.found);
            self.near.sort_by(|a, b| distance(a.at, me).total_cmp(&distance(b.at, me)));
            self.near.truncate(Self::MOST);
            return;
        }
        let from = self.next;
        self.next += places;
        let all = room.loaded(from, places);
        let doors = all.into_iter().filter(|r| long(&r.0, 0) == list.base + DOOR_IS && r.id() != 0 && r.moves());
        for (n, r) in doors.enumerate() {
            if n == looks {
                self.next = (r.1 - room.items) / Room::EACH;
                return;
            }
            if let Some(at) = list.place(&r).filter(|at| distance(*at, me) <= WATCHED + 3.0)
                && self.found.len() < 256
            {
                let near = Near { id: r.id(), at, other: list.other(&r, at), wide: !r.hinged() };
                self.found.push(near);
                if !self.near.iter().any(|n| n.id == near.id) && self.near.len() < Self::MOST {
                    self.near.push(near);
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Doors {
    share: Share,
    finder: Finder,
    seats: Vec<Seat>,
    busy: Option<String>,
    looked: Option<f64>,
    loads: bool,
    ran: f64,
    heard: u32,
    sent: u32,
}

impl Doors {
    pub fn lobby(&mut self, now: f64, me: Id, seats: &[Seat]) {
        let others = || seats.iter().filter(|s| s.id != me);
        if self.share.me == me && self.seats.iter().eq(others()) {
            return;
        }
        let heir = others().map(|s| s.id).min().map_or(me, |o| o.min(me));
        for s in self.seats.iter().filter(|s| !others().any(|o| o == *s)) {
            self.share.let_go(now, s.id, heir);
        }
        self.seats = others().copied().collect();
        if self.share.me != me || self.seats.is_empty() {
            self.share.me = me;
            self.share.stop();
            self.finder = Finder::default();
        }
    }

    pub fn loading(&mut self) {
        if !std::mem::replace(&mut self.loads, true) {
            self.share.load();
            self.finder = Finder::default();
        }
    }

    pub fn hear(&mut self, now: f64, from: Id, packet: &[u8], on: bool) -> bool {
        if packet.first() != Some(&TAG) {
            return false;
        }
        let on = on && self.seats.iter().any(|s| s.id == from);
        for t in decode(packet).into_iter().filter(|_| on) {
            self.heard = self.heard.wrapping_add(1);
            self.share.hear(now, from, t);
        }
        true
    }

    pub fn run(&mut self, now: f64, me: Entity, here: [f32; 3], driving: bool, others: &[Player], on: bool) -> Option<Vec<u8>> {
        if now - self.ran > 500.0 {
            self.share.rest(self.ran);
            self.finder = Finder::default();
        }
        (self.ran, self.loads) = (now, false);
        let connected = on && !self.seats.is_empty();
        if !connected && self.share.unlocked.is_empty() {
            self.share.idle();
            return None;
        }
        let list = List::open()?;
        if self.looked.is_none_or(|t| now - t >= BUSY_MS) {
            self.looked = Some(now);
            let why = crate::missions::why();
            if why != self.busy {
                told("doors, mission", why.as_deref().unwrap_or("none runs, doors are shared"));
                if why.is_some() {
                    self.share.mission(self.busy.is_none());
                }
                self.busy = why;
            }
        }
        if self.busy.is_some() {
            self.share.mission(false);
            self.share.hand_over(now, &mut Real { list, me });
            return None;
        }
        self.share.ends = None;
        if connected {
            self.finder.run(now, &list, || Room::open(list.base), here);
        }
        let near = if connected { self.finder.near.as_slice() } else { &[] };
        let say = self.share.run(now, &Players { id: self.share.me, me: here, driving, others, connected }, near, &mut Real { list, me });
        if say.is_empty() {
            return None;
        }
        for t in say.iter().filter(|t| t.n == 1) {
            told("doors: used by this player", &format!("{:016X} at {:.1} {:.1} {:.1}, open {:.2}, forced {}", t.id, t.at[0], t.at[1], t.at[2], t.open, t.forced));
        }
        self.sent = self.sent.wrapping_add(1);
        Some(encode(&say))
    }

    pub fn why_off(&self) -> Option<&'static str> {
        if BROKE.load(Relaxed) { Some("the game refused one") } else { base().is_none().then_some("this VODKA version or another mod changed the game's code for them") }
    }
    pub fn in_mission(&self) -> bool {
        self.busy.is_some()
    }

    pub fn status(&self) -> String {
        let s = &self.share;
        let [used, unlocked, followed, gave_up] = s.counts;
        format!("doors: near {}  known {}  remembered {}  used here {used}  as another's {followed}  gave up {gave_up}  unlocked {unlocked} (owed a lock {})  packets {} heard {}{}{}",
            self.finder.near.len(), s.known.len(), s.known.iter().filter(|k| k.differs(self.ran)).count(), s.unlocked.len(), self.sent, self.heard,
            self.busy.as_ref().map_or(String::new(), |w| format!("  not now: {w}")),
            if BROKE.load(Relaxed) { "  broke: off until the game is started again" } else if base().is_none() { "  not in this game build" } else { "" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    std::thread_local! {
        pub(super) static READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    const ID: u64 = 0x8243_671F_9FF0_5674;
    const AT: [f32; 3] = [100.0, 200.0, 5.0];
    const NEXT: u64 = 0x1111;

    fn off(x: f32) -> [f32; 3] {
        [AT[0] + x, AT[1], AT[2]]
    }
    fn place(id: u64) -> [f32; 3] {
        if id == ID { AT } else { off(20.0) }
    }
    fn near(id: u64) -> Near {
        Near { id, at: place(id), other: None, wide: false }
    }

    #[derive(Clone, Default)]
    struct Door {
        gone: bool,
        open: f32,
        goal: Option<f32>,
        lock: bool,
        held: bool,
        story: bool,
        lifted: bool,
        over: bool,
        weak: bool,
        hand: bool,
        wall: bool,
        spring: bool,
        orders: u32,
        lowest: f32,
        highest: f32,
        later: u32,
        tries: u32,
        inside: bool,
        touched: bool,
    }

    impl Door {
        fn locked(&self) -> bool {
            (self.lock && !self.lifted || self.held) && !self.over
        }
        fn step(&mut self, ms: f32) {
            if self.spring && !self.hand {
                self.goal = self.goal.or(Some(0.0));
            }
            if let Some(g) = self.goal.filter(|_| !self.wall && !self.hand) {
                let most = 3.0 * ms / 1000.0;
                self.open += (g - self.open).clamp(-most, most);
                self.goal = self.goal.filter(|_| self.open != g);
            }
        }
    }

    #[derive(Default)]
    struct Fake([Door; 2]);

    impl Fake {
        fn of(&mut self, id: u64) -> &mut Door {
            assert!(id == ID || id == NEXT);
            &mut self.0[usize::from(id == NEXT)]
        }
    }

    impl Here for Fake {
        fn look(&mut self, id: u64) -> Option<Look> {
            if id != ID && id != NEXT {
                return None;
            }
            let d = self.of(id);
            (!d.gone).then(|| Look { open: d.open, locked: d.locked(), busy: d.hand, broken: false, held: d.held && !d.over, can_force: d.weak, story: d.story })
        }
        fn swing(&mut self, id: u64, to: f32) {
            let d = self.of(id);
            assert!(!d.gone && !d.locked() && (!d.held || d.over), "an order to a door that must be left alone");
            assert!((-1.0..=1.0).contains(&to));
            (d.goal, d.orders) = (Some(to), d.orders + 1);
            (d.lowest, d.highest) = (d.lowest.min(to), d.highest.max(to));
        }
        fn unlock(&mut self, id: u64) -> Unlock {
            let d = self.of(id);
            if !d.weak || d.story || d.held {
                return Unlock::No;
            }
            d.tries += 1;
            if d.later > 0 {
                d.later -= 1;
                return Unlock::Later;
            }
            d.lifted = true;
            Unlock::Done([1; 13])
        }
        fn overrule(&mut self, id: u64) -> Unlock {
            let d = self.of(id);
            d.over = true;
            Unlock::Done([2; 13])
        }
        fn give_back(&mut self, owed: &Owed, at_once: bool) -> bool {
            let d = self.of(owed.id);
            if !at_once && (d.inside || (d.open - owed.was).abs() > MOVED) {
                return false;
            }
            if owed.over {
                d.over = false;
                return true;
            }
            assert_eq!(owed.mark, [1; 13]);
            d.lifted &= d.touched;
            true
        }
    }

    struct Side {
        share: Share,
        doors: Fake,
        wide: bool,
        slid: f32,
        me: [f32; 3],
        out: bool,
        packets: u32,
        said: u32,
    }

    fn new_side() -> Side {
        Side { share: Share::default(), doors: Fake::default(), me: off(-6.0), out: false, wide: false, slid: 0.0, packets: 0, said: 0 }
    }

    struct Games {
        now: f64,
        sides: Vec<Side>,
        line: Vec<(f64, usize, Id, Vec<u8>)>,
        lose: u32,
        late: f64,
        dice: u32,
        passed: u32,
    }

    impl Games {
        fn new(n: usize, lose: u32, late: f64) -> Games {
            let side = |i| Side { share: Share::default(), doors: Fake::default(), me: off(if i == 0 { 1.0 } else { -6.0 }), out: false, wide: false, slid: 0.0, packets: 0, said: 0 };
            let mut t = Games { now: 10_000.0, sides: (0..n).map(side).collect(), line: Vec::new(), lose, late, dice: 7, passed: 0 };
            t.run(1000.0, |_, _| {});
            t
        }

        fn run(&mut self, ms: f64, mut hands: impl FnMut(f64, &mut [Side])) {
            let (end, began) = (self.now + ms, self.now);
            while self.now < end {
                self.now += 16.0;
                hands(self.now - began, &mut self.sides);
                let all: Vec<Player> = self.sides.iter().enumerate().filter(|s| !s.1.out).map(|(i, s)| Player { id: i as Id, at: s.me, driving: false }).collect();
                for i in 0..self.sides.len() {
                    let (now, s) = (self.now, &mut self.sides[i]);
                    if s.out {
                        continue;
                    }
                    s.doors.0.iter_mut().for_each(|d| d.step(16.0));
                    let others: Vec<Player> = all.iter().filter(|o| o.id != i as Id).copied().collect();
                    let p = Players { id: i as Id, me: s.me, driving: false, others: &others, connected: !others.is_empty() };
                    let near: Vec<Near> = [ID, NEXT].into_iter().filter(|id| !s.doors.of(*id).gone && distance(place(*id), s.me) < WATCHED).map(|id| Near { wide: s.wide, at: [place(id)[0], place(id)[1] + s.slid, place(id)[2]], ..near(id) }).collect();
                    let said = s.share.run(now, &p, &near, &mut s.doors);
                    if said.is_empty() {
                        continue;
                    }
                    (s.packets, s.said) = (s.packets + 1, s.said + said.len() as u32);
                    let packet = encode(&said);
                    for o in &others {
                        self.passed += 1;
                        self.dice = self.dice.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                        if self.dice >> 16 & 0xFF >= self.lose * 256 / 100 {
                            self.line.push((now + self.late, o.id.into(), i as Id, packet.clone()));
                        }
                    }
                }
                let now = self.now;
                let due: Vec<_> = self.line.extract_if(.., |l| l.0 <= now).collect();
                for (_, to, from, packet) in due {
                    if !self.sides[to].out && !self.sides[usize::from(from)].out {
                        decode(&packet).into_iter().for_each(|t| self.sides[to].share.hear(now, from, t));
                    }
                }
            }
        }

        fn leave(&mut self, i: usize) {
            self.sides[i].out = true;
            let heir = self.sides.iter().position(|s| !s.out).unwrap() as Id;
            let now = self.now;
            self.sides.iter_mut().filter(|s| !s.out).for_each(|s| s.share.let_go(now, i as Id, heir));
        }

        fn open(&self) -> Vec<f32> {
            self.sides.iter().filter(|s| !s.out).map(|s| s.doors.0[0].open).collect()
        }
        fn door(&mut self, i: usize) -> &mut Door {
            &mut self.sides[i].doors.0[0]
        }
        fn all_at(&self, to: f32) -> bool {
            self.open().iter().all(|o| (o - to).abs() < 0.05)
        }
    }

    fn push(s: &mut Side, to: f32, t: f64) {
        s.doors.0[0].open = to * (t as f32 / 400.0).min(1.0);
    }

    #[test]
    fn a_door_one_opens_swings_open_for_everyone_and_shut_again() {
        for n in [2, 6] {
            let mut t = Games::new(n, 0, 60.0);
            t.run(1000.0, |at, s| push(&mut s[0], 0.8, at));
            assert!(t.all_at(0.8), "{:?}", t.open());
            assert!(t.sides[1..].iter().all(|s| s.said == 0), "who follows says nothing");
            assert!(t.sides[1..].iter().all(|s| (2..=8).contains(&s.doors.0[0].orders)), "no order every frame");
            t.run(1000.0, |at, s| s[0].doors.0[0].open = 0.8 * (1.0 - at as f32 / 300.0).max(0.0));
            assert!(t.all_at(0.0), "{:?}", t.open());
            t.run(4000.0, |_, _| {});
            let (passed, orders) = (t.passed, t.door(1).orders);
            t.run(8000.0, |_, _| {});
            assert_eq!((passed, orders), (t.passed, t.door(1).orders));
        }
    }

    #[test]
    fn a_gate_opened_with_its_button_some_way_off_opens_for_everyone() {
        for wide in [true, false] {
            let mut t = Games::new(2, 0, 60.0);
            t.sides.iter_mut().for_each(|s| s.wide = wide);
            t.sides[1].slid = if wide { 6.0 } else { 0.0 };
            t.sides[0].me = off(6.0);
            t.sides[1].me = off(-25.0);
            t.run(3000.0, |at, s| s[0].doors.0[0].open = (at as f32 / 2500.0).min(1.0));
            assert_eq!(t.all_at(1.0), wide, "{:?}", t.open());
            assert!(t.sides[1].said == 0);
        }
    }

    #[test]
    fn a_slam_never_swings_it_out_on_the_other_side() {
        assert_eq!((goal(0.0, -2.7), goal(0.27, -2.7), goal(-0.2, 3.0)), (0.0, 0.0, 0.0));
        assert!(goal(0.5, 1.0) > 0.5 && goal(0.9, 4.0) == 1.0);
        let mut t = Games::new(3, 0, 60.0);
        t.run(1000.0, |at, s| push(&mut s[0], 0.9, at));
        t.run(1500.0, |at, s| s[0].doors.0[0].open = 0.9 * (1.0 - at as f32 / 150.0).max(0.0));
        assert!(t.all_at(0.0) && t.sides[1..].iter().all(|s| s.doors.0[0].lowest == 0.0));
    }

    #[test]
    fn two_open_it_at_once_over_a_bad_line_and_it_ends_the_same_in_both() {
        for (late, to) in [(20.0, [0.9, -0.7]), (150.0, [0.9, -0.7]), (240.0, [-1.0, 0.4])] {
            let mut t = Games::new(2, 30, late);
            t.sides[1].me = off(-1.0);
            t.run(400.0, |at, s| (0..2).for_each(|i| push(&mut s[i], to[i], at)));
            t.run(6000.0, |_, _| {});
            assert!(t.all_at(to[0]), "late {late}: {:?}, not as the lower number has it", t.open());
            assert!(t.sides.iter().all(|s| s.doors.0[0].orders < 20), "they pull it back and forth");
        }
    }

    #[test]
    fn six_at_one_door_over_bad_lines_end_the_same_with_one_of_them_telling() {
        for seed in 1..25 {
            let mut t = Games::new(6, 25, 40.0 + f64::from(seed) * 6.0);
            t.dice = seed;
            for i in 0..6 {
                t.sides[i].me = off(0.8 + i as f32 * 0.1);
            }
            t.run(400.0, |at, s| (0..6).for_each(|i| push(&mut s[i], 0.3 + i as f32 * 0.1, at)));
            t.run(8000.0, |_, _| {});
            let first = t.open()[0];
            assert!(t.all_at(first), "seed {seed}: {:?}", t.open());
            let by = t.sides[0].share.known[0].by;
            assert!(t.sides.iter().all(|s| s.share.known[0].by == by), "all agree on whose it is");
            assert!(t.sides.iter().all(|s| s.doors.0[0].orders < 24), "{:?}", t.sides.iter().map(|s| s.doors.0[0].orders).collect::<Vec<_>>());
            let said: Vec<u32> = t.sides.iter().map(|s| s.said).collect();
            t.run(5000.0, |_, _| {});
            assert!(t.sides.iter().zip(said).enumerate().all(|(i, (s, was))| s.said == was || Some(i as Id) == by), "seed {seed}");
        }
    }

    #[test]
    fn two_doors_at_once_and_ten_packets_a_second_from_each_at_most() {
        let mut t = Games::new(6, 20, 80.0);
        t.sides[3].me = off(21.0);
        let before = t.passed;
        t.run(10_000.0, |at, s| {
            s[0].doors.0[0].open = (at as f32 / 500.0).sin().abs() * 0.9;
            s[3].doors.0[1].open = -(at as f32 / 700.0).sin().abs() * 0.9;
        });
        assert!(t.sides.iter().all(|s| s.packets <= 101), "{:?}", t.sides.iter().map(|s| s.packets).collect::<Vec<_>>());
        assert!(t.passed - before <= 2 * 101 * 5);
        t.run(3000.0, |_, s| (s[0].doors.0[0].open, s[3].doors.0[1].open) = (0.5, -0.6));
        assert!(t.all_at(0.5) && t.sides.iter().all(|s| (s.doors.0[1].open + 0.6).abs() < 0.05));
    }

    #[test]
    fn one_leaving_in_the_middle_of_a_swing_leaves_it_the_same_for_the_rest() {
        let mut t = Games::new(6, 0, 60.0);
        t.run(240.0, |at, s| push(&mut s[0], 0.9, at));
        t.leave(0);
        t.run(4000.0, |_, _| {});
        let first = t.open()[0];
        assert!(first > 0.1 && t.all_at(first), "{:?}", t.open());
        assert!(t.sides[1..].iter().all(|s| s.share.known[0].by == Some(1) && s.share.known[0].following.is_none()));
        t.sides[4].me = off(1.0);
        t.run(2000.0, |_, s| s[4].doors.0[0].open = 0.0);
        assert!(t.all_at(0.0), "{:?}", t.open());
    }

    #[test]
    fn a_door_in_use_goes_over_to_the_next_one_who_slams_it() {
        let mut t = Games::new(3, 20, 100.0);
        t.sides[1].me = off(-1.2);
        t.run(400.0, |at, s| push(&mut s[0], 0.9, at));
        t.run(3000.0, |_, _| {});
        t.run(1200.0, |_, s| (s[1].doors.0[0].open, s[1].doors.0[0].hand) = (0.0, true));
        t.run(3000.0, |_, s| s[1].doors.0[0].hand = false);
        assert!(t.all_at(0.0), "{:?}", t.open());
        assert!(t.sides.iter().all(|s| s.doors.0[0].orders < 24));
    }

    #[test]
    fn a_third_of_the_packets_lost_it_still_ends_the_same() {
        for seed in 1..30 {
            let mut t = Games::new(3, 33, 80.0);
            t.dice = seed;
            t.run(1500.0, |at, s| push(&mut s[0], -0.6, at));
            t.run(4000.0, |_, _| {});
            assert!(t.all_at(-0.6), "seed {seed}: {:?}", t.open());
        }
    }

    fn locked_everywhere(n: usize) -> Games {
        let mut t = Games::new(n, 0, 50.0);
        t.sides.iter_mut().for_each(|s| (s.doors.0[0].lock, s.doors.0[0].weak) = (true, true));
        t.run(1000.0, |_, _| {});
        t
    }

    #[test]
    fn a_lock_one_takes_off_is_off_for_all_and_back_only_when_nobody_can_be_shut_in() {
        let mut t = locked_everywhere(3);
        t.door(0).lock = false;
        t.run(800.0, |_, _| {});
        assert!(!t.door(1).locked() && !t.door(2).locked() && t.all_at(0.0));
        t.run(1000.0, |at, s| push(&mut s[0], 0.7, at));
        assert!(t.all_at(0.7));
        let now = t.now;
        let s = &mut t.sides[1];
        s.share.stop();
        let mut one = |x: f32, at: f64, open: f32, inside: bool| {
            (s.doors.0[0].open, s.doors.0[0].inside) = (open, inside);
            s.share.run(now + at, &Players { id: 1, me: off(x), driving: false, others: &[], connected: false }, &[], &mut s.doors);
            s.doors.0[0].locked()
        };
        assert!(!one(25.0, 2000.0, 0.0, false) && !one(65.0, 4000.0, 0.0, false), "still about");
        assert!(!one(200.0, 6000.0, 0.7, false), "it stands open");
        assert!(!one(200.0, 8000.0, 0.0, true), "indoors: it may be the same building");
        assert!(one(200.0, 10_000.0, 0.0, false));
        assert!(t.sides[1].share.unlocked.is_empty());
    }

    #[test]
    fn a_lock_is_not_given_back_after_a_script_or_a_load() {
        let mut t = locked_everywhere(2);
        t.door(0).lock = false;
        t.run(800.0, |_, _| {});
        let p = Players { id: 1, me: off(300.0), driving: false, others: &[], connected: false };
        let now = t.now;
        let s = &mut t.sides[1];
        s.doors.0[0].touched = true;
        s.share.run(now + 2000.0, &p, &[], &mut s.doors);
        assert!(!s.doors.0[0].locked() && s.share.unlocked.is_empty());
        s.share.unlocked.push(Owed { id: ID, at: AT, mark: [1; 13], over: false, was: 0.0 });
        s.share.rest(now);
        assert!(s.share.unlocked.is_empty(), "another world");
    }

    #[test]
    fn a_door_merely_open_in_someones_story_stays_locked_in_the_others_until_it_is_used() {
        let mut t = locked_everywhere(2);
        (t.door(0).lock, t.door(0).weak, t.door(0).open) = (false, false, 0.9);
        t.sides[0].me = off(30.0);
        t.sides[0].share.rest(t.now);
        t.run(3000.0, |_, _| {});
        assert!(t.door(1).locked() && t.door(1).orders == 0);
        t.sides[0].me = off(1.0);
        t.run(1000.0, |at, s| s[0].doors.0[0].open = 0.9 * (1.0 - at as f32 / 300.0).max(0.0));
        t.run(3000.0, |at, s| push(&mut s[0], 0.9, at));
        assert!(t.all_at(0.9) && !t.door(1).locked() && t.door(1).lock && !t.door(1).lifted, "overruled, not unlocked: {:?}", t.open());
        for (weak, story) in [(false, false), (true, true)] {
            let mut t = locked_everywhere(2);
            (t.door(0).weak, t.door(0).story) = (weak, story);
            t.run(500.0, |_, _| {});
            t.door(0).lock = false;
            t.run(2000.0, |_, _| {});
            assert!(t.door(1).locked());
        }
    }

    #[test]
    fn a_try_at_unlocking_that_could_not_be_made_is_not_counted() {
        let mut t = locked_everywhere(2);
        t.door(1).later = 40;
        t.door(0).lock = false;
        t.run(8000.0, |_, _| {});
        assert!(!t.door(1).locked() && t.door(1).tries == 41);
        assert_eq!(t.sides[1].share.known[0].unlocks, 1);
        t.run(20_000.0, |_, s| s[1].doors.0[0].lifted &= !s[1].doors.0[0].lifted || s[1].share.known[0].following.is_some());
        assert!(t.sides[1].share.known[0].unlocks <= UNLOCKS);
    }

    #[test]
    fn a_door_a_script_holds_in_every_game_still_moves_for_all_and_is_the_scripts_again_later() {
        for wide in [false, true] {
            let mut t = Games::new(3, 10, 60.0);
            t.sides.iter_mut().for_each(|s| (s.wide, s.doors.0[0].held) = (wide, true));
            t.run(1000.0, |_, _| {});
            assert!(t.sides.iter().all(|s| s.said == 0));
            t.run(3000.0, |at, s| push(&mut s[0], 0.9, at));
            assert!(t.all_at(0.9) && t.sides[1..].iter().all(|s| s.said == 0 && s.doors.0[0].over), "{:?}", t.open());
            t.run(3000.0, |at, s| s[0].doors.0[0].open = 0.9 * (1.0 - at as f32 / 400.0).max(0.0));
            assert!(t.all_at(0.0), "{:?}", t.open());
            assert!(!t.door(0).over, "nobody overrules one's own");
            t.run(3000.0, |at, s| push(&mut s[0], 0.9, at));
            let now = t.now;
            let s = &mut t.sides[1];
            let mut one = |ms: f64, me: f32, other: f32| {
                let others = [Player { id: 0, at: off(other), driving: false }];
                for i in 0..200 {
                    s.doors.0[0].step(16.0);
                    s.share.run(now + ms + f64::from(i) * 16.0, &Players { id: 1, me: off(me), driving: false, others: &others, connected: true }, &[], &mut s.doors);
                }
                (s.doors.0[0].over, s.doors.0[0].open)
            };
            assert!(one(5000.0, 35.0, 500.0).0, "everyone knows it to be open");
            assert!(one(70_000.0, 35.0, 5.0).0 && one(75_000.0, 5.0, 500.0).0, "someone is near");
            let (over, open) = one(80_000.0, 35.0, 500.0);
            assert!(!over && open.abs() < 0.05, "{over} {open}");
            assert!(s.share.unlocked.is_empty());
        }
    }

    #[test]
    fn a_script_that_pulls_its_door_shut_again_is_not_told_as_this_players_doing() {
        let mut t = Games::new(2, 0, 60.0);
        t.sides.iter_mut().for_each(|s| s.doors.0[0].held = true);
        t.sides[1].me = off(1.5);
        t.run(1000.0, |_, _| {});
        t.run(600.0, |at, s| push(&mut s[0], 0.9, at));
        t.run(12_000.0, |_, s| s[1].doors.0[0].goal = Some(0.0));
        assert_eq!(t.sides[1].said, 0);
        assert!((t.door(0).open - 0.9).abs() < 0.01, "and it stays open where it was opened");
    }

    #[test]
    fn a_mission_has_its_doors_back_at_once() {
        let mut t = Games::new(2, 0, 60.0);
        t.sides.iter_mut().for_each(|s| s.doors.0[0].held = true);
        t.run(1000.0, |_, _| {});
        t.run(2000.0, |at, s| push(&mut s[0], 0.9, at));
        for wall in [false, true] {
            let mut s = Side { share: Share { known: Vec::new(), unlocked: t.sides[1].share.unlocked.clone(), ..Share::default() }, doors: Fake(t.sides[1].doors.0.clone()), ..new_side() };
            s.doors.0[0].wall = wall;
            assert!(s.doors.0[0].over && s.doors.0[0].open > 0.8);
            s.share.mission(true);
            for i in 0..120 {
                s.doors.0[0].step(16.0);
                s.share.hand_over(100_000.0 + f64::from(i) * 16.0, &mut s.doors);
            }
            assert!(!s.doors.0[0].over && s.share.unlocked.is_empty() && s.share.ends.is_none_or(|e| e > 0.0));
            assert_eq!(s.doors.0[0].open < 0.05, !wall, "shut first, unless something is in the way");
        }
        let s = &mut t.sides[1].share;
        s.rest(1e9);
        s.load();
        assert_eq!(s.unlocked.len(), 1);
    }

    #[test]
    fn who_comes_near_later_or_joins_finds_it_open_and_unlocked() {
        let mut t = locked_everywhere(4);
        t.sides[2].me = off(400.0);
        (t.door(2).gone, t.sides[3].out) = (true, true);
        t.lose = 25;
        t.door(0).lock = false;
        t.run(1000.0, |at, s| push(&mut s[0], 0.9, at));
        t.sides[0].me = off(300.0);
        t.door(0).gone = true;
        t.run(30_000.0, |_, _| {});
        assert_eq!((t.door(2).orders, t.door(3).orders), (0, 0), "far away nothing is done");
        t.sides[3].out = false;
        t.sides[2].me = off(30.0);
        t.door(2).gone = false;
        t.run(4000.0, |_, _| {});
        assert!(!t.door(2).locked() && (t.door(2).open - 0.9).abs() < 0.05);
        assert!(!t.door(3).locked() && (t.door(3).open - 0.9).abs() < 0.05, "{:?}", t.open());
        t.door(2).gone = true;
        t.run(3000.0, |_, _| {});
        (t.door(2).gone, t.door(2).open) = (false, 0.0);
        t.run(4000.0, |_, _| {});
        assert!((t.door(2).open - 0.9).abs() < 0.05);
    }

    #[test]
    fn long_after_it_was_last_seen_open_a_door_is_only_unlocked_not_swung() {
        for lock in [true, false] {
            let mut t = locked_everywhere(3);
            t.sides.iter_mut().for_each(|s| s.doors.0[0].lock = lock);
            t.run(2000.0, |_, _| {});
            t.sides[2].me = off(400.0);
            t.door(2).gone = true;
            t.door(0).lock = false;
            t.run(1000.0, |at, s| push(&mut s[0], 0.9, at));
            assert!(t.door(1).open > 0.8);
            for i in 0..2 {
                t.sides[i].me = off(300.0);
                (t.door(i).gone, t.door(i).open, t.door(i).goal) = (true, 0.0, None);
            }
            t.run(SEEN_MS + 5000.0, |_, _| {});
            let orders = t.door(1).orders;
            for i in 1..3 {
                t.sides[i].me = off(5.0);
                t.door(i).gone = false;
            }
            t.run(5000.0, |_, _| {});
            assert!(t.door(1).orders == orders && t.door(2).orders == 0 && t.door(1).open == 0.0 && t.door(2).open == 0.0);
            assert!(!t.door(1).locked() && !t.door(2).locked(), "its lock is off for all");
        }
    }

    #[test]
    fn as_long_as_its_player_sees_it_open_whoever_comes_gets_it_open() {
        let mut t = Games::new(2, 0, 50.0);
        t.sides[1].me = off(400.0);
        t.door(1).gone = true;
        t.run(1000.0, |at, s| push(&mut s[0], 0.9, at));
        t.run(300_000.0, |_, s| s[0].me = off(10.0));
        t.sides[1].me = off(5.0);
        t.door(1).gone = false;
        t.run(4000.0, |_, _| {});
        assert!(t.all_at(0.9), "{:?}", t.open());
    }

    #[test]
    fn that_only_the_lock_is_off_moves_no_door_that_stands_open_here() {
        let mut t = locked_everywhere(2);
        (t.door(1).lock, t.door(1).open) = (false, 0.5);
        t.run(1000.0, |_, _| {});
        let now = t.now;
        t.sides[1].share.hear(now, 0, Told { id: ID, at: AT, turn: 9, n: 1, open: 0.0, forced: true, rests: true, only: true });
        t.run(3000.0, |_, _| {});
        assert!(t.door(1).open == 0.5 && t.sides[1].share.known[0].forced() && t.sides[1].share.known[0].following.is_none());
    }

    #[test]
    fn a_load_forgets_every_door_but_not_what_is_heard_in_it() {
        let mut t = locked_everywhere(2);
        t.door(0).lock = false;
        t.run(1000.0, |at, s| push(&mut s[0], 0.9, at));
        let mut d = Doors { share: std::mem::take(&mut t.sides[1].share), ..Doors::default() };
        assert!(!d.share.unlocked.is_empty() && d.share.known[0].forced());
        d.loading();
        assert!(d.share.known.is_empty() && d.share.unlocked.is_empty());
        let told = Told { id: ID, at: AT, turn: 5, n: 1, open: 0.6, forced: true, rests: true, only: false };
        d.share.hear(t.now, 0, told);
        d.loading();
        assert_eq!(d.share.known.len(), 1);
    }

    #[test]
    fn switched_off_with_a_lock_owed_no_door_is_moved_or_unlocked() {
        let mut t = locked_everywhere(2);
        t.door(0).lock = false;
        t.run(1000.0, |at, s| push(&mut s[0], 0.9, at));
        let now = t.now;
        let s = &mut t.sides[1];
        assert_eq!(s.share.unlocked.len(), 1);
        (s.doors.0[0].open, s.doors.0[0].goal, s.doors.0[0].lifted) = (0.0, None, false);
        s.share.known[0].was = None;
        let (orders, tries) = (s.doors.0[0].orders, s.doors.0[0].tries);
        for i in 0..300 {
            let p = Players { id: 1, me: off(5.0), driving: false, others: &[], connected: false };
            assert!(s.share.run(now + f64::from(i) * 16.0, &p, &[], &mut s.doors).is_empty());
        }
        assert_eq!((orders, tries), (s.doors.0[0].orders, s.doors.0[0].tries));
        assert_eq!(s.share.unlocked.len(), 1, "still owed");
    }

    #[cfg(target_env = "msvc")]
    #[test]
    fn a_door_is_handed_what_the_game_takes_and_a_fault_in_there_is_caught() {
        extern "win64" fn swings(door: &mut [f32; 3], to: f32, at_once: u32, how: u32) {
            *door = [to, at_once as f32, how as f32];
        }
        extern "win64" fn sets(door: &mut [u32; 4], masks: &[u32; 3], layer: u32) {
            *door = [masks[0], masks[1], masks[2], layer];
        }
        extern "win64" fn breaks(_: usize, _: f32, _: u32, _: u32) {
            // SAFETY: raises an exception, which is what is tried here.
            unsafe { std::arch::asm!("ud2") };
        }
        let (mut swung, mut set) = ([0f32; 3], [0u32; 4]);
        // SAFETY: functions of this test, handed what they take.
        unsafe {
            assert!(does(swings as *const () as usize, swung.as_mut_ptr() as usize, &Act::Swing(-0.5)).is_some());
            assert!(does(sets as *const () as usize, set.as_mut_ptr() as usize, &Act::Flags([1, 2, 3])).is_some());
            assert!(does(breaks as *const () as usize, 0, &Act::Swing(1.0)).is_none());
            assert!(does(8, 0, &Act::Flags([0; 3])).is_none(), "no code there at all");
            assert!(does(swings as *const () as usize, swung.as_mut_ptr() as usize, &Act::Swing(1.0)).is_none());
        }
        assert_eq!((swung, set), ([-0.5, 0.0, 2.0], [1, 2, 3, 7]));
    }

    #[test]
    fn a_lock_is_given_back_only_to_the_same_shut_door() {
        let mut r = Record(vec![0; Record::SIZE], 0);
        let put = |r: &mut Record, at: usize, v: u32| r.0[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut r, 0x34, CAN_FORCE | LOCKED);
        assert!(r.may_unlock());
        (put(&mut r, 0x34, CAN_FORCE), put(&mut r, 0x78, LOCKED));
        let mark = r.mark();
        assert!(matches!(r.give_back(&mark), Some(Act::Flags([0, 0, LOCKED]))));
        put(&mut r, 0xE4, 0x3800);
        assert!(r.give_back(&mark).is_none(), "it stands open");
        put(&mut r, 0xE4, 0);
        put(&mut r, 0x80, 0x100);
        assert!(r.give_back(&mark).is_none() && !r.may_unlock(), "the story had a word since");
        put(&mut r, 0x34, CAN_FORCE | STUCK);
        (put(&mut r, 0x80, STUCK), put(&mut r, 0x84, STUCK));
        assert!(r.held() && r.story() && r.overruled() == 0 && r.hand_back(0.0, true).is_none());
        (put(&mut r, 0x34, CAN_FORCE), put(&mut r, 0x40 + OVER * 8, LOCKED | STUCK));
        assert!(!r.held() && r.look().is_some_and(|l| !l.locked) && r.overruled() == LOCKED | STUCK);
        put(&mut r, 0xE4, 0x3800);
        assert!(r.hand_back(0.0, false).is_none() && r.hand_back(0.5, false).is_some() && matches!(r.hand_back(0.0, true), Some(Act::Over([0, 0, 0x20_0001]))));
        assert!(with(ID, |_| panic!("no door here")).is_none());
    }

    #[test]
    fn the_doors_around_are_found_with_a_few_reads_every_sixteen_ms() {
        const N: usize = 300;
        let put = |b: &mut Vec<u8>, at: usize, v: usize| b[at..at + 8].copy_from_slice(&v.to_le_bytes());
        let four = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        let (mut doors, mut marks) = (vec![0u8; N * Room::EACH], vec![0u8; N * 4]);
        let (mut things, mut thing_marks, mut shapes) = (vec![0u8; N * 0x110], vec![0u8; N * 4], vec![0u8; N * 0xA0]);
        let base = 0x1000_0000;
        for i in 0..N {
            let at = i * Room::EACH;
            four(&mut marks, i * 4, if i % 5 == 0 { 0 } else { 0x1_FFFF });
            put(&mut doors, at, base + DOOR_IS);
            put(&mut doors, at + 0x10, i + 1);
            four(&mut doors, at + 0x20, 1);
            doors[at + 0x22] = 1;
            four(&mut doors, at + 0x2C, if i % 3 == 0 { i as u32 } else { 0x1_FFFF });
            four(&mut thing_marks, i * 4, 0x1_FFFF);
            put(&mut things, i * 0x110, base + THING_IS);
            let shape = shapes.as_ptr() as usize + i * 0xA0;
            put(&mut things, i * 0x110 + 0x38, shape);
            put(&mut shapes, i * 0xA0, base + SHAPE_IS);
            four(&mut shapes, i * 0xA0 + 0x90, (i as f32 * 2.0 / 3.0).to_bits());
        }
        let list = List { base, buckets: 1, table: 0, things: (things.as_ptr() as usize, thing_marks.as_ptr() as usize, N as u32) };
        let room = || Some(Room { items: doors.as_ptr() as usize, marks: marks.as_ptr() as usize, most: N, used: 0x1_FFFF });
        let (mut f, mut steps, mut worst) = (Finder::default(), 0, 0);
        for frame in 0..500 {
            let before = READS.get();
            f.run(1000.0 + f64::from(frame) * 4.0, &list, room, [0.0; 3]);
            let reads = READS.get() - before;
            (steps, worst) = (steps + u32::from(reads > 0), worst.max(reads));
        }
        assert!(steps <= 125 && worst <= 2 + 3 * Finder::LOOKS as u32, "{steps} steps, {worst} reads in one");
        let near: Vec<u64> = f.near.iter().map(|n| n.id - 1).collect();
        let want: Vec<u64> = (0..N as u64).filter(|i| i % 3 == 0 && i % 5 != 0 && *i as f32 * 2.0 / 3.0 <= WATCHED + 3.0).collect();
        assert_eq!(near, want);
        Finder::default().run(1.0, &list, || None, [0.0; 3]);
        // How long one look through all of them takes with frames of so many ms, and the most read in one.
        let sweep = |frame: f64| {
            let (mut f, mut worst) = (Finder::default(), 0);
            for i in 0..2000 {
                let (before, was) = (READS.get(), f.next);
                f.run(1000.0 + f64::from(i) * frame, &list, room, [0.0; 3]);
                worst = worst.max(READS.get() - before);
                if was > 0 && f.next == 0 {
                    assert_eq!(f.near.iter().map(|n| n.id - 1).collect::<Vec<_>>(), want, "{frame} ms");
                    return (f64::from(i) * frame, worst);
                }
            }
            panic!("never all looked at with frames of {frame} ms");
        };
        let ((quick, few), (slow, more), (slowest, most)) = (sweep(1000.0 / 30.0), sweep(50.0), sweep(200.0));
        // At 30 a second as before; at 20 as soon; after frames of 200 ms within three times as much at once.
        assert!(few <= 2 + 3 * Finder::LOOKS as u32 && slow <= quick * 1.1 && slowest < quick * 3.0, "{quick} {slow} {slowest}");
        assert!(more <= 2 + 3 * 6 && most <= 2 + 3 * 3 * Finder::LOOKS as u32, "{more} {most}");
    }

    #[test]
    fn a_door_already_open_at_the_first_look_is_told_by_who_is_at_it() {
        let mut t = Games::new(2, 0, 50.0);
        t.sides[0].share = Share::default();
        t.door(0).open = 0.8;
        t.run(2000.0, |_, _| {});
        assert!(t.all_at(0.8));
        let mut t = Games::new(2, 0, 50.0);
        t.sides[0].share = Share::default();
        t.sides[0].me = off(9.0);
        t.door(0).open = 0.8;
        t.run(2000.0, |_, _| {});
        assert_eq!(t.door(1).open, 0.0);
    }

    #[test]
    fn a_door_that_shuts_by_itself_is_shut_for_all_after_its_player_walked_on() {
        let mut t = Games::new(3, 0, 50.0);
        t.run(1000.0, |at, s| push(&mut s[0], 0.9, at));
        t.run(4000.0, |_, s| s[0].me = off(15.0));
        assert!(t.all_at(0.9));
        t.door(0).spring = true;
        t.run(3000.0, |_, _| {});
        assert!(t.all_at(0.0), "{:?}", t.open());
    }

    #[test]
    fn it_does_not_open_again_in_the_face_of_who_shuts_it() {
        for at_ms in [100.0, 300.0, 700.0, 1300.0] {
            let mut t = Games::new(2, 0, 50.0);
            t.sides[1].me = off(1.8);
            t.run(1000.0, |at, s| push(&mut s[0], 0.9, at));
            t.run(at_ms, |_, _| {});
            let orders = t.door(1).orders;
            t.door(1).open = 0.0;
            t.run(2500.0, |_, _| {});
            assert_eq!(t.door(1).orders, orders, "after {at_ms}");
            assert!(t.all_at(0.0));
        }
    }

    #[test]
    fn someone_in_the_way_is_not_shoved_every_frame_and_it_goes_on_once_they_leave() {
        let mut t = Games::new(2, 0, 50.0);
        t.door(1).wall = true;
        t.run(6000.0, |at, s| push(&mut s[0], 0.9, at));
        assert!(t.door(1).orders < 20);
        t.door(1).wall = false;
        t.run(2500.0, |_, _| {});
        assert!(t.all_at(0.9));
        let mut t = Games::new(2, 0, 50.0);
        t.door(1).hand = true;
        t.run(3000.0, |at, s| push(&mut s[0], 0.9, at));
        assert_eq!(t.door(1).orders, 0);
    }

    #[test]
    fn the_nearest_tells_unless_they_only_stand_there() {
        let mut t = Games::new(3, 0, 50.0);
        (t.sides[1].me, t.sides[2].me) = (off(-0.5), off(0.2));
        t.run(300.0, |at, s| push(&mut s[0], 0.8, at));
        assert_eq!(t.sides[0].said, 0);
        t.run(2000.0, |_, s| s[0].doors.0[0].open = 0.8);
        assert!(t.all_at(0.8) && t.sides[1].said + t.sides[2].said == 0);
        let mut t = Games::new(2, 0, 50.0);
        t.sides[0].me = off(8.0);
        t.run(2000.0, |at, s| push(&mut s[0], 0.8, at));
        assert_eq!(t.sides[0].said, 0);
        let k = Known::new(ID, AT);
        let all = [1.0, 0.5, 1.05, 9.0].iter().enumerate().map(|(i, x)| Player { id: i as Id, at: off(*x), driving: false }).collect::<Vec<_>>();
        let rank = |i: usize| {
            let others: Vec<Player> = all.iter().filter(|o| usize::from(o.id) != i).copied().collect();
            Players { id: i as Id, me: all[i].at, driving: false, others: &others, connected: true }.before(&k)
        };
        assert_eq!([0, 1, 2].map(rank), [1, 0, 2]);
    }

    #[test]
    fn a_wide_double_door_is_reached_in_its_middle() {
        assert_eq!(gap(off(3.0), AT, None), 3.0);
        assert_eq!(gap(off(3.0), AT, Some(off(6.0))), 0.0);
        assert_eq!(gap([AT[0] + 3.0, AT[1] + 1.0, AT[2]], AT, Some(off(6.0))), 1.0);
        assert_eq!((gap(off(8.0), AT, Some(off(6.0))), gap(off(1.0), AT, Some(AT))), (2.0, 1.0));
    }

    #[test]
    fn a_pause_ends_what_went_on_but_not_what_was_heard_in_it() {
        let mut t = Games::new(2, 0, 50.0);
        t.door(1).wall = true;
        t.run(500.0, |at, s| push(&mut s[0], 0.9, at));
        let now = t.now;
        let s = &mut t.sides[1].share;
        assert!(s.known[0].following.is_some());
        s.rest(now - 5000.0);
        assert!(s.known[0].following.is_some());
        s.rest(now);
        assert!(s.known[0].following.is_none() && s.known[0].turn == 1);
    }

    #[test]
    fn in_a_mission_nothing_is_told_or_done_and_what_was_heard_is_done_after_it() {
        let mut t = locked_everywhere(2);
        t.run(500.0, |at, s| push(&mut s[0], 0.2, at));
        t.sides[1].share.mission(true);
        assert!(t.sides[1].share.known.is_empty());
        let (orders, now) = (t.door(1).orders, t.now);
        let told = Told { id: ID, at: AT, turn: 5, n: 1, open: 0.6, forced: true, rests: true, only: false };
        t.sides[1].share.hear(now, 0, told);
        t.sides[1].share.mission(false);
        let k = &t.sides[1].share.known[0];
        assert!(k.following.is_none() && k.telling.is_none() && k.differs(now));
        assert!(t.door(1).orders == orders);
        t.sides[0].out = true;
        t.sides[1].me = off(-6.0);
        let all = [Player { id: 0, at: off(5.0), driving: false }];
        for i in 0..200 {
            let s = &mut t.sides[1];
            s.doors.0[0].step(16.0);
            s.share.run(now + 9000.0 + f64::from(i) * 16.0, &Players { id: 1, me: s.me, driving: false, others: &all, connected: true }, &[near(ID)], &mut s.doors);
        }
        assert!(!t.door(1).locked() && (t.door(1).open - 0.6).abs() < 0.05);
        assert!(crate::missions::why().is_some());
    }

    #[test]
    fn nonsense_makes_no_door() {
        let good = Told { id: ID, at: AT, turn: 3, n: 9, open: -0.25, forced: true, rests: true, only: false };
        let p = encode(&[good]);
        assert_eq!(decode(&p), [good]);
        assert_eq!(p.len(), 2 + ENTRY);
        for cut in 0..p.len() {
            assert!(decode(&p[..cut]).is_empty());
        }
        assert!(decode(&[&p[..], &[0]].concat()).is_empty());
        let with = |at: usize, b: &[u8]| {
            let mut p = p.clone();
            p[2 + at..2 + at + b.len()].copy_from_slice(b);
            decode(&p).len()
        };
        assert_eq!(with(0, &[0; 8]), 0, "no number");
        assert_eq!((with(26, &[7]), with(26, &[4]), with(26, &[6])), (1, 0, 0), "only the lock, and no lock off");
        for v in [f32::NAN, f32::INFINITY, 1e9] {
            assert_eq!(with(12, &v.to_le_bytes()), 0);
        }
        assert_eq!((with(24, &20_000i16.to_le_bytes()), with(24, &i16::MIN.to_le_bytes()), with(26, &[9])), (0, 0, 0));
        assert!(decode(&[&[TAG, DOORS][..], &vec![1; ENTRY * (IN_ONE + 1)]].concat()).is_empty(), "too many");
        let mut dice = 1u32;
        let (mut s, mut doors) = (Share::default(), Fake::default());
        for i in 0..3000u32 {
            let p: Vec<u8> = [TAG, DOORS].into_iter().chain((0..ENTRY * 2).map(|_| {
                dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (dice >> 16) as u8 & if i % 2 == 0 { 0x3F } else { 0xFF }
            })).collect();
            decode(&p).into_iter().for_each(|t| s.hear(f64::from(i), i as u8, t));
            s.run(f64::from(i), &Players { id: 0, me: AT, driving: false, others: &[], connected: true }, &[near(ID)], &mut doors);
            assert!(s.known.len() <= MOST);
        }
        assert_eq!(doors.0[0].orders, 0);
    }

    #[test]
    fn many_doors_fit_one_packet_after_another_and_a_far_one_is_another() {
        let one = |i: u64| Told { id: i + 1, at: AT, turn: 1, n: 1, open: 0.0, forced: false, rests: false, only: false };
        let all: Vec<Told> = (0..20).map(one).collect();
        let packet = encode(&all);
        assert!(packet.len() < 250 && decode(&packet) == all[..IN_ONE]);
        let mut s = Share { out: all, ..Share::default() };
        let p = Players { id: 0, me: AT, driving: false, others: &[], connected: true };
        let sent: Vec<usize> = (0..60).map(|i| s.run(1000.0 + f64::from(i) * 10.0, &p, &[], &mut Fake::default()).len()).filter(|n| *n > 0).collect();
        assert_eq!(sent, [8, 8, 4]);
        let mut s = Share::default();
        s.entry(0.0, ID, AT);
        s.hear(0.0, 1, Told { id: ID, at: off(30.0), open: 1.0, ..one(0) });
        assert!(s.known[0].following.is_none());
    }

    #[test]
    fn turns_go_round_and_a_forgotten_one_counts_again_after_a_while() {
        let mut k = Known::new(ID, AT);
        (k.turn, k.active, k.by) = (u16::MAX, 1000.0, Some(2));
        let t = |turn, n| Told { id: ID, at: AT, turn, n, open: 0.0, forced: false, rests: false, only: false };
        assert!(k.newer(1100.0, &t(0, 1), 4), "one after the last number is the first");
        assert!(!k.newer(1100.0, &t(u16::MAX, 1), 4) && k.newer(1100.0, &t(u16::MAX, 1), 1), "the lower number's counts");
        assert!(!k.newer(1100.0, &t(u16::MAX - 3, 1), 1) && k.newer(5000.0, &t(u16::MAX - 3, 1), 1));
        k.n = 5;
        assert!(!k.newer(1100.0, &t(u16::MAX, 5), 2) && k.newer(1100.0, &t(u16::MAX, 6), 2), "late ones don't");
    }

    #[test]
    fn those_who_left_are_let_go_and_another_game_starts_afresh() {
        let seat = |id, serial| Seat { id, serial };
        let mut d = Doors::default();
        d.lobby(0.0, 2, &[seat(0, 0), seat(1, 5), seat(2, 6)]);
        let p = encode(&[Told { id: ID, at: AT, turn: 1, n: 1, open: 0.5, forced: false, rests: true, only: false }]);
        assert!(d.hear(1.0, 4, &p, true) && d.share.known.is_empty(), "nobody by that number");
        assert!(d.hear(1.0, 1, &p, false) && d.share.known.is_empty(), "switched off");
        assert!(!d.hear(1.0, 1, &[1, 2, 3], true));
        d.hear(1.0, 1, &p, true);
        assert_eq!(d.share.known[0].by, Some(1));
        d.lobby(2.0, 2, &[seat(0, 0), seat(1, 9), seat(2, 6)]);
        assert_eq!(d.share.known[0].by, Some(0));
        d.lobby(3.0, 2, &[seat(2, 6)]);
        assert!(d.share.known.is_empty());
    }

    #[test]
    fn a_doors_record_is_read_as_the_game_does() {
        assert_eq!([0x3C00, 0xBC00, 0x0000, 0x3800, 0xB400].map(half), [1.0, -1.0, 0.0, 0.5, -0.25]);
        assert!(half(0x7E00).is_nan());
        let mut r = Record(vec![0; Record::SIZE], 0);
        let put = |r: &mut Record, at: usize, v: u32| r.0[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut r, 0x34, 0x0100_1FC3);
        put(&mut r, 0x20, 0x20_0001);
        put(&mut r, 0xE4, 0x7777_3800);
        assert!(r.hinged() && r.free(LOCKED) && r.kept());
        assert_eq!(r.look(), Some(Look { open: 0.5, locked: true, can_force: true, ..Look::default() }));
        put(&mut r, 0x34, BROKEN | LOCKED);
        assert!(r.look().is_some_and(|l| l.broken && !l.locked && !l.can_force), "off its hinges no lock counts");
        put(&mut r, 0x34, STUCK | LOCKED | IN_USE);
        assert!(r.look().is_some_and(|l| l.locked && l.busy && !l.held));
        put(&mut r, 0x34, STUCK);
        assert!(r.held(), "kept shut without a lock");
        put(&mut r, 0x34, LOCKED);
        put(&mut r, 0x78, LOCKED);
        assert!(!r.held() && !r.free(LOCKED) && !r.story());
        put(&mut r, 0x7C, LOCKED);
        assert!(r.held());
        let mark = r.mark();
        put(&mut r, 0x80, 0x100);
        assert!(r.story() && r.mark() != mark);
        for kind in [0, 3, 4, 5, 6, 9] {
            put(&mut r, 0x20, kind);
            assert!(!r.hinged() && !r.kept() && r.moves() == (kind != 0), "a sliding, rolling or rising one");
        }
        put(&mut r, 0xE4, 0x7E00);
        assert_eq!(r.look(), None);
        assert!(base().is_none() && List::open().is_none());
    }

    #[test]
    fn the_list_is_read_only_where_marks_and_numbers_agree() {
        let mut b = vec![0u8; BUCKET];
        b[..16].fill(0x80);
        let mut put = |i: usize, mark: u8, id: u64, at: u64| {
            b[i] = mark;
            b[16 + i * 16..][..8].copy_from_slice(&id.to_le_bytes());
            b[24 + i * 16..][..8].copy_from_slice(&at.to_le_bytes());
        };
        put(2, ID as u8 & 127, ID, 0x2000_0000);
        put(3, 5, ID, 0x2000_0000);
        put(4, 1, 1, 12);
        put(5, 0xFE, 0x7E, 0x2000_0000);
        assert_eq!(doors_in(&b).collect::<Vec<_>>(), [(ID, 0x2000_0000)]);
        assert_eq!(doors_in(&[]).count(), 0);
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let one = |i: u64| Told { id: i + 1, at: AT, turn: 1, n: 2, open: 0.5, forced: false, rests: true, only: false };
        let valid = [encode(&[one(0)]), encode(&(0..IN_ONE as u64).map(one).collect::<Vec<_>>())];
        let mut s = Share::default();
        crate::state::shaken(&valid, |b| {
            let all = decode(b);
            assert!(all.len() <= IN_ONE);
            all.into_iter().for_each(|t| s.hear(0.0, 1, t));
        });
        assert!(s.known.len() <= MOST);
    }
}
