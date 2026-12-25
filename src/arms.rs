//! What a player's weapons are like besides which one is in the hand: whether its light is on, what is
//! fixed to it, what else they carry on their back, and what they throw.
//!
//! The light and the parts, which functions those are and what they take: LuzLink (plugin/shops.cpp and
//! docs/research/laeden.md, MIT). Giving and taking single weapons, and making objects: FasterMP (world.rs,
//! puppets.rs and held.rs, GPL-3.0-or-later). Finding what was thrown: VI:MP (client/polishsync.h, GPL-3.0).
use std::sync::Mutex;

use crate::game::{self, Entity, call, exists, f, xy, yes};
use crate::motion::distance;
use crate::moves;

pub const TAG: u8 = 23;
const HAND: u8 = 1;
const KIT: u8 = 2;
const THROWN: u8 = 3;

const LIGHT_ON: &str = "_0x0EDAF24C4F42011D"; // IS_FLASHLIGHT_ON_WEAPON_OBJECT
const SET_LIGHT: &str = "_0xF293FF178DF6CD4B"; // SET_FLASHLIGHT_ON_WEAPON_OBJECT
const PARTS: &str = "_0x27977681D72C2E0B"; // GET_CURRENT_WEAPON_OBJECT_COMPONENTS
const ADD_PARTS: &str = "_0x7EB4D8252084C7E1"; // ADD_WEAPON_OBJECT_COMPONENTS
const TAKE_PARTS: &str = "_0x6F96CA1470CDD36D"; // REMOVE_WEAPON_OBJECT_COMPONENTS
const LOAD_PART: &str = "_0x813BB26FB97959B2"; // PRELOAD_MOD_ITEM_ASSET
const GIVE: &str = "VI_GIVE_ITEM_TO_PED_ASYNC";
const LAUNCHED: &str = "_0x45C31B9F8782A497"; // GET_PROJECTILE_LAUNCHED_BY_PED

/// The places a weapon is carried at: 0 is the hand, a rifle on the back was seen at 9 (FasterMP).
const PLACES: u64 = 25;
const MOST: usize = 16;

const LOOK_MS: f64 = 250.0;
const AGAIN_MS: f64 = 2000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Hand {
    weapon: u32,
    light: bool,
}

impl Hand {
    fn encode(&self) -> Vec<u8> {
        let mut b = vec![TAG, HAND];
        b.extend(moves::weapon_sent(self.weapon).to_le_bytes());
        b.push(self.light.into());
        b
    }

    fn decode(b: &[u8]) -> Option<Hand> {
        let [TAG, HAND, w @ .., light @ (0 | 1)] = b else { return None };
        Some(Hand { weapon: moves::weapon_or_none(u32::from_le_bytes(w.try_into().ok()?)), light: *light == 1 })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Kit {
    weapon: u32,
    parts: Vec<u32>,
    carried: Vec<u32>,
}

impl Kit {
    fn encode(&self) -> Vec<u8> {
        let mut b = vec![TAG, KIT];
        b.extend(self.weapon.to_le_bytes());
        for list in [&self.parts, &self.carried] {
            let n = list.len().min(MOST);
            b.push(n as u8);
            list[..n].iter().for_each(|w| b.extend(w.to_le_bytes()));
        }
        b
    }

    fn decode(b: &[u8]) -> Option<Kit> {
        let rest = b.strip_prefix(&[TAG, KIT])?;
        let (w, mut rest) = rest.split_first_chunk::<4>()?;
        let mut list = || {
            let (n, after) = rest.split_first()?;
            let n = usize::from(*n);
            let (all, after) = after.split_at_checked(n * 4).filter(|_| n <= MOST)?;
            rest = after;
            let all: Vec<u32> = all.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            all.iter().all(|w| *w != 0).then_some(all)
        };
        let (parts, mut carried) = (list()?, list()?);
        carried.retain(|w| moves::weapon_or_none(*w) != 0);
        rest.is_empty().then_some(Kit { weapon: moves::weapon_or_none(u32::from_le_bytes(*w)), parts, carried })
    }
}

pub fn pretend(weapon: u32, light: bool, carried: &[u32]) -> [Vec<u8>; 2] {
    [Hand { weapon, light }.encode(), Kit { weapon, parts: Vec::new(), carried: carried.to_vec() }.encode()]
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Flying {
    id: u8,
    model: u64,
    pos: [f32; 3],
}
const MOST_FLYING: usize = 4;

fn encode_flying(all: &[Flying]) -> Vec<u8> {
    let all = &all[..all.len().min(MOST_FLYING)];
    let mut b = vec![TAG, THROWN, all.len() as u8];
    for t in all {
        b.push(t.id);
        b.extend(t.model.to_le_bytes());
        t.pos.iter().for_each(|v| b.extend(v.to_le_bytes()));
    }
    b
}

fn decode_flying(b: &[u8]) -> Option<Vec<Flying>> {
    let (n, rest) = b.strip_prefix(&[TAG, THROWN])?.split_first()?;
    let n = usize::from(*n);
    if n > MOST_FLYING || rest.len() != n * 21 {
        return None;
    }
    let one = |c: &[u8]| {
        let pos = [9, 13, 17].map(|at| f32::from_le_bytes([c[at], c[at + 1], c[at + 2], c[at + 3]]));
        let model = u64::from_le_bytes(c[1..9].try_into().ok()?);
        (model != 0 && pos.iter().all(|v| v.abs() <= 50_000.0)).then_some(Flying { id: c[0], model, pos })
    };
    rest.chunks_exact(21).map(one).collect()
}

#[derive(Default)]
struct Teller<T> {
    now: T,
    left: u8,
    at: f64,
}

impl<T: PartialEq> Teller<T> {
    fn due(&mut self, now: f64, new: T) -> bool {
        if new != self.now {
            (self.now, self.left) = (new, 3);
        }
        let due = self.left > 0 || now - self.at >= AGAIN_MS;
        if due {
            (self.left, self.at) = (self.left.saturating_sub(1), now);
        }
        due
    }
}

#[derive(Default)]
struct Light {
    gun: Option<Entity>,
    tries: u8,
}

impl Light {
    fn step(&mut self, gun: Entity, is: bool, want: bool) -> bool {
        if self.gun != Some(gun) || is == want {
            (self.gun, self.tries) = (Some(gun), 0);
        }
        let switch = is != want && self.tries < 10;
        self.tries += u8::from(switch);
        switch
    }
}

#[derive(Default)]
struct Wear {
    want: Vec<u32>,
    tries: u8,
    at: f64,
}

/// Tries at it before it is left as it is: some weapons are never given (FasterMP: 119 of 168 arrive).
const WEAR_TRIES: u8 = 5;

fn missing(want: &[u32], have: &[u32], hand: [u32; 2]) -> (Vec<u32>, Vec<u32>) {
    let less = |a: &[u32], b: &[u32]| a.iter().filter(|w| !hand.contains(w) && !b.contains(w)).copied().collect();
    (less(want, have), less(have, want))
}

impl Wear {
    fn step(&mut self, now: f64, want: &[u32], have: &[u32], hand: [u32; 2]) -> Option<(u32, bool)> {
        if self.want != want {
            (self.want, self.tries) = (want.to_vec(), 0);
        }
        let (give, take) = missing(want, have, hand);
        let all: Vec<(u32, bool)> = give.into_iter().map(|w| (w, true)).chain(take.into_iter().map(|w| (w, false))).collect();
        if all.is_empty() {
            self.tries = 0;
            return None;
        }
        if now - self.at < 1000.0 || self.tries >= WEAR_TRIES * all.len().min(6) as u8 {
            return None;
        }
        (self.at, self.tries) = (now, self.tries + 1);
        Some(all[usize::from(self.tries - 1) % all.len()])
    }
}

#[derive(Default)]
struct Fit {
    gun: Option<Entity>,
    want: Vec<u32>,
    tries: u8,
}

impl Fit {
    fn step(&mut self, gun: Entity, want: &[u32], have: &[u32]) -> Option<(Vec<u32>, Vec<u32>)> {
        if self.gun != Some(gun) || self.want != want {
            *self = Fit { gun: Some(gun), want: want.to_vec(), tries: 0 };
        }
        let (on, off) = missing(want, have, [0; 2]);
        if want.is_empty() || off.is_empty() && on.is_empty() || self.tries >= 8 {
            return None;
        }
        self.tries += 1;
        Some((off, on))
    }
}

struct Mine {
    id: u8,
    model: u64,
    e: Entity,
    since: f64,
}

struct Theirs {
    is: Flying,
    heard: f64,
    since: f64,
    asked: Option<(Order, f64)>,
    e: Option<Entity>,
    at: [f32; 3],
    vel: [f32; 3],
    moved: f64,
    /// Since when it isn't told of any more. Messages may overtake each other, so it goes a little later.
    missing: Option<f64>,
    over: bool,
}

const LIES_MS: f64 = 60_000.0;
/// Not told of for this long, it is gone, and what still comes of it within the other was sent before that.
const GONE_MS: f64 = 120.0;
const LATE_MS: f64 = 3000.0;

#[derive(Default)]
pub struct Arms {
    pub who: crate::link::Id,
    looked_at: f64,
    hand: Teller<Hand>,
    kit: Teller<Kit>,
    kit_at: f64,
    theirs: Hand,
    their_kit: Option<Kit>,
    light: Light,
    wear: Wear,
    body: Option<Entity>,
    worn: (u32, Vec<u32>),
    draw_at: Option<f64>,
    on_foot: bool,
    fit: Fit,
    shown_at: f64,
    given: f64,
    launched: Option<Entity>,
    next: u8,
    mine: Vec<Mine>,
    ending: u8,
    thrown_at: f64,
    thrown: Vec<Theirs>,
    /// What is gone since a moment, by its number.
    landed: Vec<(u8, f64)>,
    switched: u32,
}

impl Arms {
    pub fn outgoing(&mut self, now: f64, me: Entity, extras: bool) -> Vec<Vec<u8>> {
        let mut out: Vec<Vec<u8>> = if extras { self.watch_throws(now, me).into_iter().collect() } else { Vec::new() };
        if now - self.looked_at < LOOK_MS {
            return out;
        }
        self.looked_at = now;
        let (weapon, gun) = (moves::held(me), moves::gun(me));
        let hand = Hand { weapon, light: gun.is_some_and(lit) };
        if self.hand.due(now, hand) {
            out.push(hand.encode());
        }
        if now - self.kit_at >= 1000.0 || weapon != self.kit.now.weapon {
            self.kit_at = now;
            let kit = Kit { weapon, parts: gun.and_then(parts).unwrap_or_default(), carried: carried(me) };
            if self.kit.due(now, kit) {
                out.push(self.kit.now.encode());
            }
        }
        out
    }

    pub fn hear(&mut self, now: f64, p: &[u8]) -> bool {
        if p.first() != Some(&TAG) {
            return false;
        }
        if let Some(h) = Hand::decode(p) {
            self.theirs = h;
        } else if let Some(k) = Kit::decode(p) {
            self.their_kit = Some(k);
        } else if let Some(all) = decode_flying(p) {
            self.hear_throws(now, all);
        }
        true
    }

    fn hear_throws(&mut self, now: f64, all: Vec<Flying>) {
        let same = |a: &Flying, b: &Flying| a.id == b.id && a.model == b.model;
        for t in self.thrown.iter_mut().filter(|t| !all.iter().any(|f| same(f, &t.is))) {
            t.missing.get_or_insert(now);
        }
        self.landed.retain(|l| now - l.1 < LATE_MS);
        let landed = |f: &Flying| self.landed.iter().any(|l| l.0 == f.id);
        let all: Vec<Flying> = all.into_iter().filter(|f| !landed(f)).collect();
        let room = self.thrown.len();
        for (n, is) in all.into_iter().enumerate() {
            match self.thrown.iter_mut().find(|t| !t.over && same(&t.is, &is)) {
                Some(t) => {
                    t.vel = flight(t.vel, t.is.pos, is.pos, now - t.heard);
                    (t.is, t.heard, t.missing) = (is, now, None);
                }
                None if room + n < 2 * MOST_FLYING => {
                    self.thrown.push(Theirs { is, heard: now, since: now, asked: None, e: None, at: is.pos, vel: [0.0; 3], moved: now, missing: None, over: false });
                }
                None => {}
            }
        }
    }

    pub fn run(&mut self, now: f64, e: Option<Entity>, extras: bool) {
        give_waiting();
        self.show_throws(now, extras);
        let on_foot = e.filter(|e| !game::in_vehicle(*e));
        let gun = on_foot.and_then(moves::gun).and_then(crate::world::gun_of);
        let on = crate::patch::friend(self.who, on_foot.and_then(crate::world::place_of), gun);
        if on_foot.is_some() != std::mem::replace(&mut self.on_foot, on_foot.is_some()) {
            self.draw_at = Some(now + 500.0);
        }
        if let Some(e) = on_foot.filter(|_| on && self.draw_at.is_some_and(|at| now >= at)) {
            self.draw_at = None;
            draw(e);
        }
        let Some(e) = e.filter(|_| now - self.shown_at >= 300.0) else { return };
        self.shown_at = now;
        self.dress(now, e);
        let Some(gun) = moves::gun(e) else { return };
        self.fit_parts(e, gun);
        if !exists(LIGHT_ON) || !exists(SET_LIGHT) {
            return;
        }
        let (is, want) = (lit(gun), self.theirs.light);
        if self.light.step(gun, is, want) {
            call(SET_LIGHT, &[gun.lo, gun.hi, want.into()]);
            self.switched += 1;
            told("weapon light", &format!("on {is}, wanted {want}, now {}", lit(gun)));
        }
    }

    fn meet(&mut self, e: Entity) {
        if self.body != Some(e) {
            (self.body, self.wear, self.given, self.worn) = (Some(e), Wear::default(), 0.0, (0, Vec::new()));
        }
    }

    fn dress(&mut self, now: f64, e: Entity) {
        self.meet(e);
        let Some(k) = &self.their_kit else { return };
        if game::in_vehicle(e) || !game::steady(e) {
            return;
        }
        let (hand, right) = (moves::held(e), self.theirs.weapon);
        let have = carried(e);
        if self.worn != (hand, have.clone()) {
            told("weapons on the body", &format!("hand {hand:08X}, all {have:08X?}, meant {right:08X}"));
            self.worn = (hand, have.clone());
            self.draw_at = Some(now + 500.0);
        }
        if now < self.given && hand != right && (right == 0 || has(e, right)) {
            let w = if right == 0 { moves::UNARMED } else { right };
            call("SET_CURRENT_PED_WEAPON", &[e.lo, e.hi, w.into(), 1, 0, 0, 0, 4]);
        }
        let want: Vec<u32> = k.carried.iter().copied().filter(|w| moves::group(*w).is_some()).collect();
        match self.wear.step(now, &want, &have, [hand, right]) {
            Some((w, true)) => {
                give(e, w);
                self.given = now + 3000.0;
            }
            Some((w, false)) => take(e, w),
            None => {}
        }
    }

    fn fit_parts(&mut self, e: Entity, gun: Entity) {
        let Some(k) = self.their_kit.as_ref().filter(|k| k.weapon != 0 && k.weapon == moves::held(e)) else { return };
        if ![ADD_PARTS, TAKE_PARTS, LOAD_PART].iter().all(|n| exists(n)) {
            return;
        }
        let Some(have) = parts(gun) else { return };
        let Some((off, on)) = self.fit.step(gun, &k.parts, &have) else { return };
        let hand_over = |what: &'static str, all: &[u32]| {
            if !all.is_empty() {
                let list = List::new(all);
                call(what, &[gun.lo, gun.hi, &raw const list as u64]);
            }
        };
        hand_over(TAKE_PARTS, &off);
        on.iter().for_each(|p| {
            call(LOAD_PART, &[u64::from(*p)]);
        });
        hand_over(ADD_PARTS, &on);
        self.light = Light::default();
        told("weapon parts", &format!("{:08X}: off {off:08X?} on {on:08X?}, try {}, now {}", k.weapon, self.fit.tries, parts(gun).map_or(0, |p| p.len())));
    }

    fn watch_throws(&mut self, now: f64, me: Entity) -> Option<Vec<u8>> {
        if !exists(LAUNCHED) {
            return None;
        }
        let r = call(LAUNCHED, &[me.lo, me.hi]);
        if let Some(e) = (Entity { lo: r[0], hi: r[1] }).some().filter(|e| Some(*e) != self.launched && *e != me && game::alive(*e)) {
            self.launched = Some(e);
            let model = game::model(e);
            told("thrown by me", &format!("{:08X}, model {model:016X}", moves::held(me)));
            if model != 0 {
                // A new one is more to be seen than one that lies there since long.
                if self.mine.len() >= MOST_FLYING { self.mine.remove(0); }
                self.next = self.next.wrapping_add(1);
                self.mine.push(Mine { id: self.next, model, e, since: now });
                (self.ending, self.thrown_at) = (3, f64::MIN);
            }
        }
        if now - self.thrown_at < 50.0 || self.mine.is_empty() && self.ending == 0 {
            return None;
        }
        self.thrown_at = now;
        self.mine.retain(|m| now - m.since < LIES_MS && game::alive(m.e));
        if self.mine.is_empty() {
            self.ending = self.ending.saturating_sub(1);
        }
        let all: Vec<Flying> = self.mine.iter().map(|m| Flying { id: m.id, model: m.model, pos: game::position(m.e) }).collect();
        Some(encode_flying(&all))
    }

    fn show_throws(&mut self, now: f64, extras: bool) {
        if self.thrown.is_empty() {
            return;
        }
        let (owns, me, who) = (game::owns_things(), game::player(), self.who);
        let landed = &mut self.landed;
        self.thrown.retain_mut(|t| {
            let was = t.over;
            t.over |= !extras || now - t.heard > 1000.0 || now - t.since > LIES_MS || t.missing.is_some_and(|m| now - m > GONE_MS);
            if t.over && !was { landed.push((t.is.id, now)) }
            t.round(now, owns, me, who)
        });
    }

    pub fn stop(&mut self) {
        let mut thrown = std::mem::take(&mut self.thrown);
        thrown.iter_mut().for_each(|t| t.over = true);
        crate::patch::friend(self.who, None, None);
        *self = Arms { thrown, who: self.who, ..Arms::default() };
    }
    pub fn say_again(&mut self) {
        (self.hand.left, self.kit.left) = (3, 3);
    }
    pub fn done(&self) -> bool {
        self.thrown.is_empty()
    }

    pub fn line(&self) -> String {
        let k = self.their_kit.as_ref();
        format!("weapons: mine {:08X} light {} parts {} carried {}  theirs {:08X} light {} parts {} carried {}  switched {}  tries wear {} parts {}  thrown {}/{}",
            self.hand.now.weapon, self.hand.now.light, self.kit.now.parts.len(), self.kit.now.carried.len(),
            self.theirs.weapon, self.theirs.light, k.map_or(0, |k| k.parts.len()), k.map_or(0, |k| k.carried.len()),
            self.switched, self.wear.tries, self.fit.tries, self.mine.len(), self.thrown.len())
    }
}

/// How fast it flies, from two places told of `ms` apart. It bounces and lands, so the newest counts most.
fn flight(was: [f32; 3], from: [f32; 3], to: [f32; 3], ms: f64) -> [f32; 3] {
    if !(10.0..=500.0).contains(&ms) {
        return if ms < 10.0 { was } else { [0.0; 3] };
    }
    let is: [f32; 3] = std::array::from_fn(|i| (to[i] - from[i]) / (ms / 1000.0) as f32);
    if distance(is, [0.0; 3]) > 250.0 { [0.0; 3] } else { std::array::from_fn(|i| was[i] * 0.3 + is[i] * 0.7) }
}

/// Where it is shown `gone` ms after it was last at `at`, when it was at `told` `age` ms ago.
fn flown(at: [f32; 3], told: [f32; 3], vel: [f32; 3], age: f64, gone: f64) -> [f32; 3] {
    let (on, dt) = ((age.clamp(0.0, 200.0) / 1000.0) as f32, (gone.clamp(0.0, 100.0) / 1000.0) as f32);
    let to: [f32; 3] = std::array::from_fn(|i| told[i] + vel[i] * on);
    if distance(at, to) > 12.0 {
        return to;
    }
    let share = 1.0 - (-dt * 18.0).exp();
    std::array::from_fn(|i| {
        let next = at[i] + vel[i] * dt;
        next + (to[i] - next) * share
    })
}

impl Theirs {
    fn round(&mut self, now: f64, owns: bool, me: Option<Entity>, who: crate::link::Id) -> bool {
        if let Some(e) = self.e {
            return game::alive(e) && if self.over { self.end(now, e, owns) } else { self.follow(now, e, who) };
        }
        let Some((order, since)) = &mut self.asked else {
            let near = me.is_some_and(|me| distance(game::position(me), self.is.pos) < 150.0);
            if !self.over && near && owns && exists("DELETE_OBJECT") && game::object_model(self.is.model) && game::model_ready(self.is.model) {
                self.asked = Order::new(self.is.model, self.is.pos).map(|o| (o, now));
            }
            return !self.over;
        };
        if owns && let Some(e) = order.made() {
            call("SET_ENTITY_COLLISION", &[e.lo, e.hi, 0, 0, 0]);
            call("SET_ENTITY_INVINCIBLE", &[e.lo, e.hi, 1]);
            if exists("FREEZE_ENTITY_POSITION") {
                call("FREEZE_ENTITY_POSITION", &[e.lo, e.hi, 1]);
            }
            (self.e, self.at, self.asked) = (Some(e), self.is.pos, None);
            told("thrown by them", &format!("model {:016X} shown after {:.0} ms", self.is.model, now - self.since));
            return true;
        }
        if now - *since > 10_000.0 {
            told("thrown by them", &format!("model {:016X} never came", self.is.model));
            return false;
        }
        true
    }

    fn end(&self, now: f64, e: Entity, owns: bool) -> bool {
        game::visible(e, false);
        if owns && game::belongs_here(e) {
            delete(e);
            return game::alive(e);
        }
        now - self.heard < 120_000.0
    }

    fn follow(&mut self, now: f64, e: Entity, who: crate::link::Id) -> bool {
        let gone = now - std::mem::replace(&mut self.moved, now);
        self.at = flown(self.at, self.is.pos, self.vel, now - self.heard + crate::lag::of(who), gone);
        call("SET_ENTITY_COORDS_NO_OFFSET", &[e.lo, e.hi, xy(self.at), f(self.at[2]), 0, 0, 0, f(-1.0)]);
        true
    }
}

#[repr(C, align(16))]
struct List {
    head: u64,
    count: u32,
    room: u32,
    apart: u32,
    pad: [u32; 5],
    all: [u32; MOST],
    end: u64,
}
const _: () = assert!(std::mem::offset_of!(List, count) == 8 && std::mem::offset_of!(List, apart) == 0x10 && std::mem::offset_of!(List, all) == 0x28 && size_of::<List>() == 0x70);

impl List {
    fn new(of: &[u32]) -> List {
        let n = of.len().min(MOST);
        let mut all = [0; MOST];
        all[..n].copy_from_slice(&of[..n]);
        List { head: 0, count: n as u32, room: MOST as u32, apart: 4, pad: [0; 5], all, end: 0 }
    }
}

fn read_list(read: impl Fn(usize, usize) -> Option<Vec<u8>>) -> Option<Vec<u32>> {
    let word = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let head = read(8, 12)?;
    let (n, apart) = (word(&head, 0) as usize, word(&head, 8) as usize);
    if n == 0 {
        return Some(Vec::new());
    }
    if n > 256 || !(4..=64).contains(&apart) {
        return None;
    }
    let n = n.min(MOST);
    let all = read(0x28, n * apart)?;
    Some((0..n).map(|i| word(&all, i * apart)).filter(|w| *w != 0).collect())
}

fn parts(gun: Entity) -> Option<Vec<u32>> {
    #[repr(C, align(16))]
    struct Out([u64; 2]);
    if !exists(PARTS) {
        return None;
    }
    let mut out = Out([0; 2]);
    let at = &raw mut out.0 as u64;
    if !yes(call(PARTS, &[gun.lo, gun.hi, at])) {
        return None;
    }
    // SAFETY: ours, written by the call just now.
    let list = unsafe { (at as *const u64).read_volatile() } as usize;
    let mut all = read_list(|off, n| crate::world::bytes(list.checked_add(off).filter(|_| list > 0xFFFF)?, n))?;
    all.sort_unstable();
    all.dedup();
    Some(all)
}

fn at_place(e: Entity, place: u64) -> Option<u32> {
    let mut w = [0u64; 2];
    let at = &raw mut w as u64;
    let ok = yes(call("GET_CURRENT_PED_WEAPON", &[e.lo, e.hi, at, place, 0]));
    // SAFETY: ours, written by the call just now.
    let w = unsafe { (at as *const u32).read_volatile() };
    (ok && moves::weapon_or_none(w) != 0).then_some(w)
}

fn carried(e: Entity) -> Vec<u32> {
    if !exists("GET_CURRENT_PED_WEAPON") {
        return Vec::new();
    }
    let mut all: Vec<u32> = (0..PLACES).filter_map(|p| at_place(e, p)).collect();
    all.sort_unstable();
    all.dedup();
    all.truncate(MOST);
    all
}

fn draw(e: Entity) {
    const SWITCH: &str = "_SET_PED_WEAPON_ATTACH_POINT_VISIBILITY";
    if !exists(SWITCH) || !exists("GET_CURRENT_PED_WEAPON_ENTITY_INDEX") {
        return;
    }
    let mut how = Vec::new();
    for place in 2..14 {
        let r = call("GET_CURRENT_PED_WEAPON_ENTITY_INDEX", &[e.lo, e.hi, place]);
        let Some(g) = (Entity { lo: r[0], hi: r[1] }).some().filter(|g| *g != e && game::alive(*g)) else { continue };
        let seen = || exists("IS_ENTITY_VISIBLE") && yes(call("IS_ENTITY_VISIBLE", &[g.lo, g.hi]));
        let before = seen();
        for on in [0, 1] {
            call(SWITCH, &[e.lo, e.hi, place, on]);
        }
        how.push(format!("place {place} drawn {before} then {}", seen()));
    }
    if !how.is_empty() {
        told("guns on the body", &how.join(", "));
    }
}

fn has(e: Entity, w: u32) -> bool {
    exists("HAS_PED_GOT_WEAPON") && yes(call("HAS_PED_GOT_WEAPON", &[e.lo, e.hi, w.into(), 0, 0]))
}

static CLAIMED: Mutex<Vec<(Option<Entity>, Entity)>> = Mutex::new(Vec::new());
pub fn claim(e: Entity) -> bool {
    let mut all = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    let one = (game::player(), e);
    if all.len() > 40 {
        all.retain(|c| c.0 == one.0 && game::alive(c.1));
    }
    let free = !all.contains(&one);
    if free {
        all.push(one);
    }
    free
}

#[cfg(test)]
pub fn forget_claims() {
    CLAIMED.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// An object that was asked for. When nobody waits for it any more, because the friend left just then or it took too
/// long, it still comes: [`put_away`] takes it away then, or it would stay in the street, in the air, for good.
pub struct Order {
    what: Option<game::Creating>,
}

/// Objects nobody waits for any more: each is taken away once it comes, however long that takes.
static UNWANTED: Mutex<Vec<game::Creating>> = Mutex::new(Vec::new());
const MOST_UNWANTED: usize = 64;

impl Order {
    pub fn new(model: u64, at: [f32; 3]) -> Option<Order> {
        game::create_object(model, at).map(|o| Order { what: Some(o) })
    }

    /// The object, once it is there and this script may change it. It is given once.
    pub fn made(&mut self) -> Option<Entity> {
        let e = came(self.what.as_ref()?)?;
        self.what = None;
        Some(e)
    }
}

impl Drop for Order {
    fn drop(&mut self) {
        if let Some(o) = self.what.take() {
            let mut all = UNWANTED.lock().unwrap_or_else(|e| e.into_inner());
            if all.len() >= MOST_UNWANTED {
                all.remove(0);
            }
            all.push(o);
        }
    }
}

fn came(order: &game::Creating) -> Option<Entity> {
    match order.poll() {
        game::Created::Done(e) if game::belongs_here(e) && claim(e) => Some(e),
        _ => None,
    }
}

/// Once a round: objects that came after all.
pub fn put_away() {
    let mut all = UNWANTED.lock().unwrap_or_else(|e| e.into_inner());
    if all.is_empty() || !game::owns_things() {
        return;
    }
    all.retain(|order| {
        if let Some(e) = came(order) {
            told("came too late", &format!("model {:016X} is taken away", order.model()));
            game::visible(e, false);
            delete(e);
            return false;
        }
        !(order.over() && matches!(order.poll(), game::Created::Failed))
    });
}

fn delete(e: Entity) {
    if exists("DELETE_OBJECT") {
        let mut handed = game::Aligned([e.lo, e.hi]);
        call("DELETE_OBJECT", &[&raw mut handed.0 as u64]);
    }
}

static WAITING: Mutex<Vec<(Entity, u32)>> = Mutex::new(Vec::new());
/// The orders for weapons, held on to until each is done: the game writes the outcome into them.
static GIVEN: Mutex<Vec<(game::Creating, std::time::Instant)>> = Mutex::new(Vec::new());
static GAVE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);

pub fn give(e: Entity, weapon: u32) {
    let mut all = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    if all.len() < 40 && !all.contains(&(e, weapon)) {
        all.push((e, weapon));
    }
}

pub fn keep(e: Entity) {
    WAITING.lock().unwrap_or_else(|e| e.into_inner()).retain(|g| g.0 != e);
}

/// One a round, and only in rounds of a script that may own things (larp-coop's finding).
fn give_waiting() {
    let mut given = GIVEN.lock().unwrap_or_else(|e| e.into_inner());
    given.retain(|g| !g.0.over() && g.1.elapsed().as_secs() < 60);
    let mut all = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|g| game::alive(g.0) && !game::scene_has(g.0));
    if all.is_empty() || given.len() >= 40 || !exists(GIVE) || !game::owns_things() {
        return;
    }
    use std::sync::atomic::Ordering::Relaxed;
    let frame = game::FRAME.load(Relaxed);
    if !cfg!(test) && GAVE.swap(frame, Relaxed) == frame {
        return;
    }
    let (e, w) = all.remove(0);
    if !has(e, w) {
        given.extend(game::give_weapon(e, w).map(|o| (o, std::time::Instant::now())));
        told("weapon given", &format!("{w:08X}"));
    }
}

fn take(e: Entity, weapon: u32) {
    #[repr(C, align(16))]
    struct Id([u64; 8]);
    if !exists("GET_PED_WEAPON_GUID_AT_ATTACH_POINT") || !exists("_REMOVE_WEAPON_FROM_PED_BY_GUID") {
        return;
    }
    let Some(place) = (1..PLACES).find(|p| at_place(e, *p) == Some(weapon)) else { return };
    let mut id = Id([0; 8]);
    let at = &raw mut id.0 as u64;
    if yes(call("GET_PED_WEAPON_GUID_AT_ATTACH_POINT", &[e.lo, e.hi, at, place, 0])) {
        call("_REMOVE_WEAPON_FROM_PED_BY_GUID", &[e.lo, e.hi, at, 0]);
        told("weapon taken", &format!("{weapon:08X} from place {place}"));
    }
}

fn lit(gun: Entity) -> bool {
    exists(LIGHT_ON) && yes(call(LIGHT_ON, &[gun.lo, gun.hi]))
}

pub fn told(what: &'static str, how: &str) {
    static TIMES: Mutex<Vec<(&str, u32)>> = Mutex::new(Vec::new());
    let mut all = TIMES.lock().unwrap_or_else(|e| e.into_inner());
    let at = all.iter().position(|t| t.0 == what).unwrap_or_else(|| {
        all.push((what, 0));
        all.len() - 1
    });
    all[at].1 += 1;
    let n = all[at].1;
    if n <= 4 || n.is_power_of_two() {
        game::note(&format!("{what} ({n}): {how}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_that_comes_after_nobody_wants_it_is_taken_away() {
        let _game = game::pretend::start();
        let mine = |list: &[game::Creating]| list.iter().filter(|o| o.model() == 4242).count();
        let goes_on = |order: &mut Option<Order>| {
            let mut got = Vec::new();
            for _ in 0..60 {
                game::pretend::step(16.0);
                put_away();
                got.extend(order.as_mut().and_then(Order::made));
            }
            got
        };
        let before = game::pretend::often("DELETE_OBJECT");
        let mut kept = Order::new(4242, [1.0, 2.0, 3.0]);
        assert_eq!(goes_on(&mut kept).len(), 1, "it is given once");
        drop(kept);
        assert_eq!((mine(&UNWANTED.lock().unwrap()), game::pretend::often("DELETE_OBJECT")), (0, before));
        drop(Order::new(4242, [1.0, 2.0, 3.0]).expect("asked for"));
        assert_eq!(mine(&UNWANTED.lock().unwrap()), 1);
        goes_on(&mut None);
        assert_eq!((mine(&UNWANTED.lock().unwrap()), game::pretend::often("DELETE_OBJECT")), (0, before + 1));
    }

    #[test]
    fn something_thrown_flies_evenly_between_the_places_told() {
        let real = |ms: f64| {
            let t = (ms / 1000.0) as f32;
            [18.0 * t, 0.0, (9.0 * t - 4.9 * t * t).max(0.0)]
        };
        let (mut at, mut told, mut vel, mut heard) = (real(0.0), real(0.0), [0.0; 3], 0.0f64);
        let (mut old, mut worst, mut hops) = (at, 0.0f32, (0.0f32, 0.0f32));
        for frame in 1..110u32 {
            let now = f64::from(frame) * 16.667;
            if now - heard >= 50.0 {
                vel = flight(vel, told, real(now), now - heard);
                (told, heard) = (real(now), now);
            }
            let was = (at, old);
            at = flown(at, told, vel, now - heard, 16.667);
            old = std::array::from_fn(|i| (old[i] + told[i]) * 0.5);
            if frame > 15 {
                worst = worst.max(distance(at, real(now)));
                let uneven = |a: [f32; 3], b: [f32; 3]| (distance(a, b) / 0.016_667 - 18.0).abs();
                hops = (hops.0.max(uneven(at, was.0).min(99.0)), hops.1.max(uneven(old, was.1).min(99.0)));
            }
        }
        assert!(worst < 0.5 && hops.0 < hops.1 * 0.7, "{worst} m off, uneven by {} instead of {} m/s", hops.0, hops.1);
        assert_eq!(flight([1.0; 3], [0.0; 3], [900.0, 0.0, 0.0], 50.0), [0.0; 3]);
        assert_eq!(flown([0.0; 3], [50.0, 0.0, 0.0], [0.0; 3], 0.0, 16.0), [50.0, 0.0, 0.0]);
    }

    #[test]
    fn a_thing_made_for_one_player_is_never_taken_for_anothers() {
        let _game = game::pretend::start();
        let [a, b] = [0, 1].map(|_| game::pretend::add(game::pretend::Thing::default()));
        assert!(claim(a) && !claim(a) && claim(b) && !claim(b));
    }

    #[test]
    fn the_hand_survives_the_trip_and_bad_ones_are_refused() {
        for h in [Hand { weapon: 0x5875_B5DC, light: true }, Hand::default()] {
            let b = h.encode();
            assert_eq!(Hand::decode(&b), Some(h));
            assert!((0..b.len()).all(|n| Hand::decode(&b[..n]).is_none()));
            assert!(Hand::decode(&[&b[..], &[0]].concat()).is_none());
        }
        assert!(Hand::decode(&[TAG, HAND, 0, 0, 0, 0, 2]).is_none() && Hand::decode(&[TAG, 9, 0, 0, 0, 0, 1]).is_none());
        let mut a = Arms::default();
        assert!(a.hear(0.0, &[TAG, 9, 9]) && a.hear(0.0, &[TAG]) && !a.hear(0.0, &[6]) && !a.hear(0.0, &[]));
    }

    #[test]
    fn kits_and_throws_survive_the_trip_and_bad_ones_are_refused() {
        let k = Kit { weapon: 5, parts: vec![1, 2, 3], carried: vec![5, 9] };
        let b = k.encode();
        assert_eq!((Kit::decode(&b), Kit::decode(&Kit::default().encode())), (Some(k.clone()), Some(Kit::default())));
        assert!((0..b.len()).all(|n| Kit::decode(&b[..n]).is_none()));
        assert!(Kit::decode(&[&b[..], &[0]].concat()).is_none());
        assert!(Kit::decode(&Kit { parts: vec![0], ..k.clone() }.encode()).is_none());
        assert_eq!(Kit::decode(&Kit { carried: (1..99).collect(), ..k }.encode()).unwrap().carried.len(), MOST);
        let all = vec![Flying { id: 3, model: 7, pos: [1.0, 2.0, 3.0] }, Flying { id: 4, model: 8, pos: [0.0; 3] }];
        let b = encode_flying(&all);
        assert_eq!((decode_flying(&b), decode_flying(&encode_flying(&[]))), (Some(all.clone()), Some(vec![])));
        assert!((0..b.len()).all(|n| decode_flying(&b[..n]).is_none()));
        assert!(decode_flying(&encode_flying(&[Flying { pos: [f32::NAN, 0.0, 0.0], ..all[0] }])).is_none());
        assert!(decode_flying(&encode_flying(&[Flying { model: 0, ..all[0] }])).is_none());
        let mut x = 1u32;
        for n in 0..20_000 {
            let mut b: Vec<u8> = (0..n % 60)
                .map(|_| {
                    x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (x >> 24) as u8
                })
                .collect();
            if b.len() > 2 {
                (b[0], b[1]) = (TAG, 1 + (x % 3) as u8);
            }
            Arms::default().hear(0.0, &b);
        }
    }

    #[test]
    fn older_versions_make_nothing_of_these() {
        let b = Hand { weapon: 1, light: true }.encode();
        assert!(crate::state::Message::decode(&b).is_none() && moves::Moves::decode(&b).is_none());
    }

    #[test]
    fn a_change_is_told_three_times_and_then_seldom() {
        let mut t = Teller::<u8>::default();
        let n = (0..40).filter(|i| t.due(10_000.0 + f64::from(*i) * 250.0, 5)).count();
        assert_eq!(n, 3 + 4);
        assert!(t.due(20_000.0, 6));
    }

    #[test]
    fn a_light_is_switched_until_it_listens_or_not_at_all() {
        let (a, b) = (Entity { lo: 1, hi: 1 }, Entity { lo: 2, hi: 1 });
        let mut l = Light::default();
        assert!(!l.step(a, false, false) && l.step(a, true, false) && !l.step(a, false, false));
        assert_eq!((0..50).filter(|_| l.step(a, true, false)).count(), 10);
        assert!(l.step(b, true, false));
    }

    #[test]
    fn a_new_body_is_given_everything_again() {
        let [old, new] = [1, 2].map(|n| Entity { lo: n, hi: 0 });
        let mut a = Arms::default();
        a.meet(old);
        while a.wear.step(a.wear.at + 1000.0, &[7], &[], [0; 2]).is_some() {}
        a.meet(old);
        assert_eq!(a.wear.step(1e9, &[7], &[], [0; 2]), None, "given up on this one");
        a.meet(new);
        assert_eq!(a.wear.step(1e9, &[7], &[], [0; 2]), Some((7, true)));
    }

    #[test]
    fn nothing_waits_for_someone_a_scene_has() {
        let [sits, stands] = [901, 902].map(|n| Entity { lo: n, hi: 9 });
        [(sits, 1), (stands, 1), (sits, 2), (sits, 2)].into_iter().for_each(|(e, w)| give(e, w));
        let waits = |e: Entity| WAITING.lock().unwrap().iter().filter(|g| g.0 == e).count();
        assert_eq!((waits(sits), waits(stands)), (2, 1));
        keep(sits);
        assert_eq!((waits(sits), waits(stands)), (0, 1));
        keep(stands);
    }

    #[test]
    fn the_back_is_filled_one_at_a_time_and_the_hand_left_alone() {
        assert_eq!(missing(&[1, 2, 3], &[3, 4, 5], [5, 1]), (vec![2], vec![4]));
        let mut w = Wear::default();
        let run = |w: &mut Wear, from: f64, have: &dyn Fn(f64) -> Vec<u32>| -> Vec<(u32, bool)> {
            (0..6000).map(|i| f64::from(i) * 10.0).filter_map(|t| w.step(from + t, &[1, 2, 3], &have(t), [1, 1])).collect()
        };
        let comes = |t: f64| if t < 500.0 { vec![1] } else if t < 1500.0 { vec![1, 2] } else { vec![1, 2, 3] };
        assert_eq!(run(&mut w, 1000.0, &comes), [(2, true), (3, true)]);
        assert_eq!(run(&mut w, 100_000.0, &|_| vec![1, 2]).len(), usize::from(WEAR_TRIES));
        assert!(run(&mut w, 200_000.0, &|_| vec![1, 2]).is_empty());
    }

    #[test]
    fn parts_are_put_on_until_they_are_there_or_not_at_all() {
        let gun = Entity { lo: 1, hi: 1 };
        let mut t = Fit::default();
        assert_eq!(t.step(gun, &[1, 2], &[2, 3]), Some((vec![3], vec![1])));
        assert_eq!(t.step(gun, &[1, 2], &[1, 2]), None);
        assert_eq!((0..50).filter(|_| t.step(gun, &[1, 2], &[2]).is_some()).count(), 7);
        assert_eq!(t.step(gun, &[], &[2]), None);
    }

    #[test]
    fn a_list_of_the_games_is_read_and_nonsense_is_not() {
        let read = |l: &List| {
            // SAFETY: plain data without gaps.
            let b = unsafe { std::slice::from_raw_parts((&raw const *l).cast::<u8>(), size_of::<List>()) }.to_vec();
            read_list(|off, n| b.get(off..off + n).map(<[u8]>::to_vec))
        };
        assert_eq!(read(&List::new(&[7, 8, 9])), Some(vec![7, 8, 9]));
        assert_eq!(read(&List::new(&[])), Some(vec![]));
        assert_eq!(read(&List { count: 5000, ..List::new(&[1]) }), None);
        assert_eq!(read(&List { apart: 0, ..List::new(&[1]) }), None);
        assert_eq!(read_list(|_, _| None), None);
    }

    #[test]
    fn their_throws_come_and_go_with_what_is_said() {
        let mut a = Arms::default();
        let one = |id, x| Flying { id, model: 7, pos: [x, 0.0, 0.0] };
        a.hear(0.0, &encode_flying(&[one(1, 0.0)]));
        a.hear(50.0, &encode_flying(&[one(1, 5.0), one(2, 0.0)]));
        assert_eq!((a.thrown.len(), a.thrown[0].is.pos[0], a.thrown[0].heard), (2, 5.0, 50.0));
        // One was sent before the second was thrown and comes after: nothing goes for that.
        a.hear(60.0, &encode_flying(&[one(1, 4.0)]));
        a.hear(100.0, &encode_flying(&[one(1, 6.0), one(2, 1.0)]));
        assert!(a.thrown.iter().all(|t| t.missing.is_none()));
        a.hear(150.0, &encode_flying(&[one(2, 2.0)]));
        assert_eq!((a.thrown[0].missing, a.thrown[1].missing), (Some(150.0), None));
        let _game = game::pretend::start();
        a.show_throws(200.0, true);
        assert!(a.thrown.iter().all(|t| !t.over));
        a.show_throws(300.0, true);
        assert!(!a.thrown.iter().any(|t| t.is.id == 1 && !t.over));
        // And a late word of it doesn't bring it back.
        a.hear(310.0, &encode_flying(&[one(1, 9.0), one(2, 3.0)]));
        assert_eq!(a.thrown.iter().filter(|t| !t.over).map(|t| t.is.id).collect::<Vec<_>>(), [2]);
        a.hear(320.0, &encode_flying(&[one(2, 3.0), one(3, 0.0)]));
        assert_eq!(a.thrown.iter().filter(|t| !t.over).count(), 2);
        a.stop();
        assert!(a.thrown.len() >= 2 && a.thrown.iter().all(|t| t.over));
    }
}
