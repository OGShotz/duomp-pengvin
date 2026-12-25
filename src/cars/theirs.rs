//! What a car needs while someone in another game drives it, and what it gets back afterwards; and who sits at
//! the wheel of a car that this game drives with nobody in it.
//!
//! From FasterMP (GPL-3.0-or-later), for the same build of the game: the wheels set through the game's own
//! store (carinput.rs, which has it from GotTwoApples by TideOPL, GPL-3.0-or-later), the switches given back
//! (world.rs), the push that wakes a parked copy (puppets.rs), and what counts as a car without a driver
//! (ghost_cars.rs, with SixMP's times, sixmp.online, CC BY 4.0).
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use super::{DRIVER, Entity, empty, game, in_use, nearby, ready};
use crate::damage::{Game, World};
use crate::safely::call;
use crate::world;

const STORE: usize = 0x163_1990;
const SWITCHES_OF: usize = 0x504_9640;
const BODY_OF: usize = 0x4E2_5990;

const CODE: [(usize, [u8; 16]); 3] = [
    (STORE, [0x56, 0x57, 0x48, 0x83, 0xEC, 0x58, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x40, 0xC4, 0xC1, 0x78, 0x28]),
    (SWITCHES_OF, [0xB8, 0x11, 0x05, 0, 0, 0x48, 0x8D, 0x15, 0x64, 0x5D, 0xB7, 0x05, 0xC4, 0xE2, 0x78, 0xF7]),
    (BODY_OF, [0xB8, 0x11, 0x05, 0, 0, 0x48, 0x8D, 0x15, 0x14, 0x9A, 0xD9, 0x05, 0xC4, 0xE2, 0x78, 0xF7]),
];

fn base() -> Option<usize> {
    static SAME: OnceLock<bool> = OnceLock::new();
    let base = world::base()?;
    SAME.get_or_init(|| {
        let other = CODE.iter().find(|(at, code)| world::code(base + at, code.len()).is_none_or(|b| b != code));
        if let Some((at, _)) = other {
            crate::arms::told("cars", &format!("the game's code at {at:X} is another: wheels are turned the old way, parked copies wait and empty cars stay empty"));
        }
        other.is_none() && crate::safely::scripts_lock().is_some()
    })
    .then_some(base)
}

fn locked<T>(f: impl FnOnce(usize) -> T) -> Option<T> {
    let base = base()?;
    crate::safely::locked(|| f(base))
}

fn word(at: usize) -> Option<u32> {
    world::read::<1>(at).map(|w| w[0])
}

fn number(e: Entity) -> Option<(usize, u32)> {
    let at = world::place_of(e)?;
    let id = word(at + 0x9C)?;
    (id & 0x3E_0000 == 0x4_0000).then_some((at, id))
}

/// By the kind of its model and its own class: cars, quads and motorbikes, all of which have a wheel and a
/// driver's seat. Not boats, aircraft, bicycles, trains and trailers. The class is the kind once more: the game
/// copies it from the model as it makes the vehicle (F3F5A1). So it is 7 for a motorbike, and with "6 at most" for
/// all of them, as FasterMP has it, no motorbike ever counted (up to 0.3.10).
fn runs_on_roads(kind: u8, class: u8) -> bool {
    matches!(kind, 0 | 2) && class <= 6 || kind == 7 && class == 7
}

pub fn readable() -> bool {
    base().is_some()
}

pub fn on_road(e: Entity) -> bool {
    kind(e).is_some_and(|(kind, class)| runs_on_roads(kind, class))
}

pub(super) fn kind(e: Entity) -> Option<(u8, u8)> {
    #[cfg(test)]
    if let Some(k) = game::pretend::kind(e) {
        return Some((k, k));
    }
    fn look(e: Entity) -> Option<(u8, u8)> {
        base()?;
        let (at, _) = number(e)?;
        let [lo, hi] = world::read::<2>(at + 0x20)?;
        let model = lo as usize | (hi as usize) << 32;
        let vehicle = word(at + 0x30)? as u8 == 2;
        vehicle.then_some((word(model.checked_add(0x1DC)?)? as u8, word(at + 0xFA)? as u8))
    }
    look(e)
}

pub(super) const STEERING: u64 = 0x74D5_E091 << 32;
/// The gas pedal, 0 to 1 (carinput.rs of FasterMP, which has it from GotTwoApples; GPL-3.0-or-later).
pub(super) const THROTTLE: u64 = 0xEA01_51DC << 32;
pub(super) const BRAKE: u64 = 0x0E83_633C << 32;
pub(super) const HANDBRAKE: u64 = 0x281E_61A5 << 32;
const FORCED: u32 = 0x2_0000;

#[repr(C, align(16))]
struct Value([u32; 4]);

pub fn set_wheels(e: Entity, to: f32) -> bool {
    control(e, STEERING, to, -1.0)
}

pub fn set_gas(e: Entity, to: f32) -> bool {
    control(e, THROTTLE, to, -1.0)
}

pub fn set_brakes(e: Entity, brake: f32, hand: bool) -> bool {
    control(e, BRAKE, brake, 0.0) && control(e, HANDBRAKE, u8::from(hand).into(), 0.0)
}

pub fn gas(ahead: f32, gains: f32) -> f32 {
    if !(ahead > 1.0) || !(gains > -2.0) { 0.0 } else { (0.2 + ahead / 80.0 + gains * 0.1).clamp(0.0, 0.8) }
}

pub fn shielded(e: Entity) -> bool {
    SHIELDED.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|s| s.e == e && s.out.is_none())
}

fn control(e: Entity, which: u64, to: f32, least: f32) -> bool {
    let to = if to.is_finite() { to.clamp(least, 1.0) } else { 0.0 };
    locked(|base| {
        let Some((_, id)) = number(e) else { return false };
        let value = Value([to.to_bits(), 0, 0, 0]);
        // SAFETY: checked in `base`; the lock its callers hold is held, the value is aligned as it reads it,
        // and it looks up the controls by the number itself.
        unsafe { call("moving the wheels or the pedal of a car", base + STORE, [id.into(), which, &raw const value as u64, FORCED.into()]) }.is_some()
    })
    .unwrap_or(false)
}

pub fn ours_drives(e: Entity) -> bool {
    in_use(e) && (game::in_seat(e, DRIVER).is_some_and(game::is_player)
        || game::player().is_some_and(|me| game::in_seat(e, DRIVER) == Some(me) || game::entering(me) == Some((e, DRIVER))))
}

const SWITCHES: [(&str, u64, u64); 7] = [
    ("SET_DISABLE_VEHICLE_PETROL_TANK_FIRES", 1, 0),
    ("SET_DISABLE_VEHICLE_PETROL_TANK_DAMAGE", 1, 0),
    ("SET_ALLOW_VEHICLE_EXPLODES_ON_CONTACT", 0, 1),
    ("SET_VEHICLE_EXPLODES_ON_HIGH_EXPLOSION_DAMAGE", 0, 1),
    ("SET_VEHICLE_CAN_BE_VISIBLY_DAMAGED", 0, 1),
    (BREAKS, 0, 1),
    ("SET_ENTITY_CAN_BE_DAMAGED", 0, 1),
];

const LIST: &str = "the look-up of a car's switches";
const BODY: &str = "the look-up of a car's body";
const HURT: &str = "GET_ENTITY_CAN_BE_DAMAGED";

const BREAKS: &str = "SET_VEHICLE_CAN_BREAK";

fn stood(list: Option<u32>, body: Option<u8>, hurt: Option<bool>) -> [Option<u64>; 7] {
    let mut was = SWITCHES.map(|s| s.2);
    if let Some(l) = list {
        let bit = |n: u32| u64::from(l >> n & 1);
        (was[0], was[1], was[2], was[3], was[4]) = (bit(12), bit(11), 1 - bit(10), bit(13), bit(1));
    }
    if let Some(b) = body {
        was[5] = u64::from(b & 0x30 != 0x30);
    }
    if let Some(h) = hurt {
        was[6] = h.into();
    }
    std::array::from_fn(|i| (SWITCHES[i].0 != BREAKS || body.is_some()).then_some(was[i]))
}

pub(super) fn body(e: Entity) -> Option<u8> {
    locked(|base| {
        let (_, id) = number(e)?;
        // SAFETY: the game's own look-up by a vehicle's number, checked in `base`. It only reads, and gives 0
        // for one without.
        let body = unsafe { call(BODY, base + BODY_OF, [id.into()]) }? as usize;
        let [lo, hi] = world::read::<2>(Some(body).filter(|b| *b != 0)? + 0x18)?;
        let inside = Some(lo as usize | (hi as usize) << 32).filter(|p| *p != 0)?;
        word(inside.checked_add(0x1B8)?).map(|b| b as u8)
    })?
}

fn switches(e: Entity) -> [Option<u64>; 7] {
    let list = locked(|base| {
        let (_, id) = number(e)?;
        // SAFETY: as in [`body`].
        let list = unsafe { call(LIST, base + SWITCHES_OF, [id.into()]) }? as usize;
        word(Some(list).filter(|l| *l != 0)? + 0x10)
    })
    .flatten();
    let hurt = game::exists(HURT).then(|| game::yes(game::call(HURT, &[e.lo, e.hi])));
    let was = stood(list, body(e), hurt);
    if [LIST, BODY, HURT].into_iter().any(game::is_broken) { [None; 7] } else { was }
}

fn engine_burns(e: Entity, may: bool) {
    const NAME: &str = "SET_DISABLE_VEHICLE_ENGINE_FIRES";
    if game::exists(NAME) {
        game::call(NAME, &[e.lo, e.hi, (!may).into()]);
    }
}

struct Shielded {
    e: Entity,
    was: [Option<u64>; 7],
    out: Option<f64>,
    look: super::Every,
}
static SHIELDED: Mutex<Vec<Shielded>> = Mutex::new(Vec::new());

fn switch(e: Entity, to: [Option<u64>; 7]) {
    for ((name, ..), to) in SWITCHES.iter().zip(to) {
        let Some(to) = to else { continue };
        if game::exists(name) && (*name != BREAKS || body(e).is_some()) {
            game::call(name, &[e.lo, e.hi, to]);
        }
    }
}

pub fn shield(e: Entity) {
    let mut all = SHIELDED.lock().unwrap_or_else(|e| e.into_inner());
    if all.iter().any(|s| s.e == e) {
        return;
    }
    let was = switches(e);
    all.push(Shielded { e, was, out: None, look: Default::default() });
    switch(e, on(was));
    engine_burns(e, false);
    game::note(&format!("car {:016X}: the other player's, so it only takes the damage their game tells", game::model(e)));
}

fn on(was: [Option<u64>; 7]) -> [Option<u64>; 7] {
    std::array::from_fn(|i| was[i].map(|_| SWITCHES[i].1))
}

fn about_to_blow(burns: bool, left: [f32; 3]) -> bool {
    burns || left[1] < 0.4 || left[2] < 0.4
}

fn still_theirs(their_seat: Option<i32>, i_drive: bool) -> bool {
    their_seat.is_some_and(|s| s == DRIVER || !i_drive)
}

const OUT_MS: f64 = 2000.0;

fn is_out(out: &mut Option<f64>, theirs: bool, now: f64) -> bool {
    if theirs {
        *out = None;
        return false;
    }
    now - *out.get_or_insert(now) >= OUT_MS
}

pub fn after(now: f64, seats: &[(Entity, i32)], mine: Option<(Entity, i32)>) {
    let mut all = SHIELDED.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|s| game::alive(s.e));
    let mut one = None;
    for (i, s) in all.iter_mut().enumerate() {
        let i_drive = mine == Some((s.e, DRIVER));
        let theirs = seats.iter().any(|f| f.0 == s.e && still_theirs(Some(f.1), i_drive));
        if is_out(&mut s.out, theirs, now) && one.is_none() && s.look.may(now, 500.0) && game::still(s.e)
            && !super::air::aloft(s.e)
            && !about_to_blow(game::exists("IS_ENTITY_ON_FIRE") && game::yes(game::call("IS_ENTITY_ON_FIRE", &[s.e.lo, s.e.hi])), Game { fires: false }.health(s.e))
        {
            one = Some(i);
        }
    }
    if let Some(s) = one.map(|i| all.swap_remove(i)) {
        switch(s.e, s.was);
        engine_burns(s.e, true);
        game::note(&format!("car {:016X}: the other player is out, so it can be damaged here again", game::model(s.e)));
    }
    drop(all);
    super::straighten();
    super::air::after();
}

const MOVES_OFF: f32 = 0.3;
const PUSH_MS: u128 = 500;
const YOUNG_MS: u128 = 1000;
const FASTEST_PUSH: f32 = 10.0;

fn sends_off(yaw: f32, vel: [f32; 3], was: f32, has: f32) -> Option<f32> {
    let speed = vel[0].hypot(vel[1]);
    let along = vel[1] * yaw.cos() - vel[0] * yaw.sin();
    let stands = has.abs() < if speed > 1.0 { 0.3 } else { 0.05 };
    (stands && speed >= MOVES_OFF && speed + 0.05 >= was && along.abs() >= 0.7 * speed).then_some(along.clamp(-FASTEST_PUSH, FASTEST_PUSH))
}

fn in_lane(from: [f32; 3], way: [f32; 2], it: [f32; 3], reach: f32, side: f32) -> bool {
    let d = [it[0] - from[0], it[1] - from[1]];
    let (along, across) = (d[0] * way[0] + d[1] * way[1], d[0] * way[1] - d[1] * way[0]);
    (0.5..reach).contains(&along) && across.abs() < side && (it[2] - from[2]).abs() < 3.0
}

struct Parked {
    e: Entity,
    since: Instant,
    seen: Instant,
    tried: Option<Instant>,
    was: f32,
}

/// A copy that stands some 20 m or more off sleeps: a speed given to it and ACTIVATE_PHYSICS do nothing, so its
/// owner drove off and it stood there until it was put metres further on. SET_VEHICLE_FORWARD_SPEED moves it.
/// For cars a player drives only: with the street's cars pushed too, FasterMP's game crashed. Bicycles too: the
/// function looks itself whether each part it needs is there (213B820).
pub fn set_off(e: Entity, vel: [f32; 3], player: Entity) {
    static PARKED: Mutex<Vec<Parked>> = Mutex::new(Vec::new());
    let now = Instant::now();
    let speed = vel[0].hypot(vel[1]);
    let mut all = PARKED.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|p| p.seen.elapsed().as_secs() < 2);
    let Some(p) = all.iter_mut().find(|p| p.e == e) else {
        all.push(Parked { e, since: now, seen: now, tried: None, was: speed });
        return;
    };
    p.seen = now;
    let was = std::mem::replace(&mut p.was, speed);
    // Waking one just made crashed FasterMP's game.
    if speed.is_nan() || speed < MOVES_OFF || p.since.elapsed().as_millis() < YOUNG_MS || p.tried.is_some_and(|t| t.elapsed().as_millis() < PUSH_MS) {
        return;
    }
    if !game::exists("SET_VEHICLE_FORWARD_SPEED") || !game::exists("GET_ENTITY_SPEED") {
        return;
    }
    let (yaw, has) = (game::rotation(e)[2], game::unf(game::call("GET_ENTITY_SPEED", &[e.lo, e.hi])[0]));
    let Some(push) = sends_off(yaw, vel, was, has) else { return };
    p.tried = Some(now);
    let from = game::position(e);
    let way = [-yaw.sin() * push.signum(), yaw.cos() * push.signum()];
    let reach = 3.5 + (push.abs() * 1.5).max(3.0);
    let to = [from[0] + way[0] * reach, from[1] + way[1] * reach, from[2]];
    if !(on_road(e) || super::ground::two_wheels(e)) || in_use(e) || crate::damage::loose(e) || !ready(e) || game::collided(e) || nearby(game::position(player), from, to) {
        return;
    }
    let seated: Vec<Entity> = game::everyone_in(e);
    if game::vehicles().into_iter().any(|o| o != e && in_lane(from, way, game::position(o), reach + 2.5, 2.5))
        || game::peds().into_iter().any(|o| !seated.contains(&o) && in_lane(from, way, game::position(o), reach, 2.0))
    {
        return;
    }
    game::call("SET_VEHICLE_FORWARD_SPEED", &[e.lo, e.hi, game::f(push), 0]);
    crate::arms::told("parked car sent off", &format!("with its driver, at {push:.1} m/s"));
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AtWheel {
    NotOurs,
    Driver(u64),
    Nobody,
}

#[derive(Default)]
pub struct Empty {
    since: Option<f64>,
    moved: f64,
    looked: f64,
    had: u64,
    left: bool,
    pub face: u64,
}

const EMPTY_MS: f64 = 4000.0;
const LIGHTS_MS: f64 = 60_000.0;
const SEEN: f32 = 100.0;

/// The models this game makes its police cars of (FasterMP, vehicle_looks.rs, from Kerosene, MIT): Montagne,
/// Stanier G2, Buffalo, Lowline. The plain ones of these look the same from here: when nobody was seen in
/// one, it stays empty, as a stranger in a police car would be worse.
const POLICE_MODELS: [u64; 4] = [0xAB8A_9425_D879_B1C4, 0xBF0A_70C5_2349_C98F, 0x006F_B871_5D52_8CAE, 0xE72C_8698_3FEF_4C16];

fn may_be_police(model: u64, siren: bool) -> bool {
    siren || POLICE_MODELS.contains(&model)
}

impl Empty {
    pub fn not_ours(&mut self) {
        *self = Empty { left: true, ..Empty::default() };
    }

    fn step(&mut self, now: f64, who: AtWheel, to_me: f32, speed: f32, hit: impl FnOnce() -> bool) -> bool {
        let gap = now - std::mem::replace(&mut self.looked, now);
        match who {
            AtWheel::NotOurs => self.not_ours(),
            AtWheel::Driver(model) => *self = Empty { had: model, looked: now, moved: now, ..Empty::default() },
            AtWheel::Nobody => {
                if self.had != 0 && to_me < SEEN {
                    self.left = true;
                }
                let goes = speed.is_finite() && speed > 2.0;
                if goes {
                    self.moved = now;
                }
                if now - self.moved > LIGHTS_MS {
                    self.had = 0;
                }
                if self.had != 0 && !self.left && goes {
                    self.face = std::mem::take(&mut self.had);
                }
                let on = self.face != 0;
                if self.left || if on { now - self.moved > LIGHTS_MS } else { gap > 2000.0 || !goes || hit() } {
                    (self.since, self.face, self.had) = (None, 0, if self.left { 0 } else { self.had });
                    return false;
                }
                return on || now - *self.since.get_or_insert(now) >= EMPTY_MS;
            }
        }
        false
    }
}

#[derive(Default)]
pub struct Faces {
    seen: std::collections::VecDeque<u64>,
    look: super::Every,
}

impl Faces {
    const MOST: usize = 8;

    fn add(&mut self, model: u64) {
        if self.seen.len() == Self::MOST {
            self.seen.pop_front();
        }
        self.seen.push_back(model);
    }

    fn pick(&self, id: u16) -> u64 {
        if self.seen.is_empty() { 0 } else { self.seen[usize::from(id) % self.seen.len()] }
    }

    fn meet(&mut self, now: f64, e: Entity, driver: Entity, model: u64) {
        if !self.seen.contains(&model) && self.look.may(now, 500.0)
            && model != game::LUCIA && model != game::JASON && game::person_model(model)
            && game::human(driver) && !game::dead(driver) && !game::police(driver) && !game::in_story(driver) && !game::in_story(e)
        {
            self.add(model);
        }
    }
}

pub fn driver(now: f64, id: u16, e: Entity, empties: &mut Empty, faces: &mut Faces, people: &[Entity], to_me: f32, vel: [f32; 3]) -> u64 {
    let at = game::in_seat(e, DRIVER);
    let who = match at {
        Some(p) if people.contains(&p) || game::is_player(p) || game::police(p) => AtWheel::NotOurs,
        Some(p) => AtWheel::Driver(game::model(p)),
        None if in_use(e) => AtWheel::NotOurs,
        None => AtWheel::Nobody,
    };
    let speed = if vel[2].abs() < 6.0 { vel[0].hypot(vel[1]) } else { 0.0 };
    let due = empties.step(now, who, to_me, speed, || game::collided(e) || crate::damage::loose(e));
    if let Some(p) = at {
        let model = if people.contains(&p) { 0 } else { game::model(p) };
        if matches!(who, AtWheel::Driver(_)) {
            faces.meet(now, e, p, model);
        }
        return model;
    }
    if due && empties.face == 0 {
        if !on_road(e) || !world::steerable(e) || may_be_police(game::model(e), game::exists("IS_VEHICLE_SIREN_ON") && game::yes(game::call("IS_VEHICLE_SIREN_ON", &[e.lo, e.hi]))) || !empty(e) || !game::seat_free(e, DRIVER) || game::in_story(e) {
            empties.not_ours();
            return 0;
        }
        empties.face = faces.pick(id);
        if empties.face != 0 {
            crate::arms::told("empty car given a driver", &format!("{to_me:.0} m from here, for the friend's game"));
        }
    }
    empties.face
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_car_is_given_back_as_it_was_and_else_as_the_game_has_it() {
        assert_eq!(stood(None, Some(0), None), [0, 0, 1, 1, 1, 1, 1].map(Some));
        assert_eq!(stood(Some(1 << 1 | 1 << 13), Some(0), Some(true)), SWITCHES.map(|s| Some(s.2)));
        assert_eq!(stood(Some(1 << 10 | 1 << 11 | 1 << 12), Some(0x30), Some(false)), SWITCHES.map(|s| Some(s.1)));
        assert_eq!(stood(None, Some(0x20), None)[5], Some(1), "said to break");
        assert!(SWITCHES.iter().all(|s| s.1 != s.2));
    }

    #[test]
    fn a_car_without_a_body_is_never_told_whether_it_breaks() {
        let was = stood(Some(0), None, Some(true));
        for all in [was, on(was)] {
            assert!(SWITCHES.iter().zip(all).all(|(s, to)| to.is_none() == (s.0 == BREAKS)));
        }
        assert_eq!(on(stood(None, Some(0), None)), SWITCHES.map(|s| Some(s.1)));
    }

    #[test]
    fn a_car_about_to_blow_up_stays_shielded() {
        assert!(!about_to_blow(false, [1.0; 3]) && !about_to_blow(false, [0.2, 0.6, 0.6]), "only dented");
        assert!(about_to_blow(true, [1.0; 3]) && about_to_blow(false, [1.0, 0.1, 1.0]) && about_to_blow(false, [1.0, 1.0, 0.0]));
    }

    #[test]
    fn a_car_can_be_damaged_again_once_the_friend_is_out_or_the_player_drives() {
        assert!(still_theirs(Some(DRIVER), false) && still_theirs(Some(DRIVER), true));
        assert!(still_theirs(Some(0), false), "they slid over");
        assert!(!still_theirs(Some(0), true), "the player drives them");
        assert!(!still_theirs(None, false) && !still_theirs(None, true));
        let mut out = None;
        assert!(!is_out(&mut out, false, 1000.0) && !is_out(&mut out, false, 2500.0) && !is_out(&mut out, true, 2600.0));
        assert!(!is_out(&mut out, false, 2700.0) && !is_out(&mut out, false, 4600.0) && is_out(&mut out, false, 4700.0));
    }

    #[test]
    fn only_what_has_a_wheel_counts_as_a_road_car() {
        assert!(runs_on_roads(0, 0) && runs_on_roads(2, 2) && runs_on_roads(7, 7));
        assert!([1, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 255].into_iter().all(|k| !runs_on_roads(k, 0)));
        assert!(!runs_on_roads(0, 7) && !runs_on_roads(7, 8));
    }

    #[test]
    fn the_pedal_goes_with_the_speed_and_never_while_standing_braking_or_backing() {
        assert!([0.0, 0.9, -8.0, f32::NAN].into_iter().all(|v| gas(v, 0.0) == 0.0) && gas(20.0, -5.0) == 0.0 && gas(20.0, f32::NAN) == 0.0);
        assert!(gas(5.0, 0.0) > 0.2 && gas(30.0, 0.0) > gas(5.0, 0.0) && gas(5.0, 4.0) > gas(5.0, 0.0) && gas(200.0, 50.0) == 0.8);
    }

    #[test]
    fn outside_the_game_nothing_is_touched() {
        assert!(base().is_none() && locked(|_| ()).is_none());
        assert_eq!(std::mem::align_of::<Value>(), 16);
    }

    #[test]
    fn a_standing_copy_sets_off_along_its_nose_when_its_owner_does() {
        assert_eq!(sends_off(0.0, [0.0, 2.0, 0.0], 1.8, 0.0), Some(2.0));
        assert!(sends_off(std::f32::consts::FRAC_PI_2, [-2.0, 0.0, 0.0], 1.8, 0.1).is_some_and(|p| (p - 2.0).abs() < 0.001));
        assert_eq!(sends_off(0.0, [0.0, -1.5, 0.0], 1.4, 0.0), Some(-1.5), "backing out");
        assert_eq!(sends_off(0.0, [0.0, 0.2, 0.0], 0.1, 0.0), None, "still parked");
        assert_eq!(sends_off(0.0, [0.0, 5.0, 0.0], 4.9, 0.4), None, "it goes already");
        assert_eq!(sends_off(0.0, [0.0, 0.6, 0.0], 0.5, 0.2), None, "it is just rolling off");
        assert_eq!(sends_off(0.0, [0.0, 0.6, 0.0], 0.9, 0.0), None, "they are stopping");
        assert_eq!(sends_off(0.0, [3.0, 1.0, 0.0], 3.0, 0.0), None, "dragged sideways");
        assert_eq!(sends_off(0.0, [0.0, 30.0, 0.0], 29.0, 0.0), Some(FASTEST_PUSH));
        assert_eq!(sends_off(0.0, [f32::NAN, 1.0, 0.0], 0.0, 0.0), None);
        assert_eq!(sends_off(0.0, [0.0, 2.0, 0.0], 1.0, f32::NAN), None);
    }

    #[test]
    fn nothing_is_pushed_into_what_is_ahead() {
        let (from, north) = ([10.0, 10.0, 5.0], [0.0, 1.0]);
        let at = |x: f32, y: f32, z: f32| in_lane(from, north, [10.0 + x, 10.0 + y, 5.0 + z], 8.0, 2.0);
        assert!(at(0.0, 5.0, 0.0) && at(1.5, 7.0, 0.5) && at(-1.5, 3.0, 0.0));
        assert!(!at(0.0, -5.0, 0.0), "behind it");
        assert!(!at(2.7, 4.0, 0.0), "in the next space");
        assert!(!at(0.0, 9.0, 0.0) && !at(0.0, 5.0, 6.0), "further on, and on the bridge");
        assert!(in_lane(from, [0.0, -1.0], [10.0, 5.0, 5.0], 8.0, 2.0));
    }

    fn drive(c: &mut Empty, from: f64, s: f64, who: AtWheel, to_me: f32, speed: f32) -> bool {
        let mut due = false;
        for i in 0..=(s * 10.0) as u32 {
            due = c.step(from + f64::from(i) * 100.0, who, to_me, speed, || false);
            if due && c.face == 0 {
                c.face = 7;
            }
        }
        due
    }

    #[test]
    fn a_car_that_drives_empty_gets_a_driver_and_keeps_them_at_a_red_light() {
        use AtWheel::*;
        let mut c = Empty::default();
        assert!(!drive(&mut c, 1000.0, 3.8, Nobody, 150.0, 9.0), "not at once");
        assert!(drive(&mut c, 4900.0, 1.0, Nobody, 150.0, 9.0));
        assert!(drive(&mut c, 6000.0, 30.0, Nobody, 150.0, 0.0));
        assert!(!drive(&mut c, 36_100.0, 40.0, Nobody, 150.0, 0.0) && c.face == 0, "parked by now");
        assert!(!drive(&mut c, 80_000.0, 5.0, Driver(5), 80.0, 9.0) && c.face == 0);
        assert!(drive(&mut c, 85_100.0, 0.0, Nobody, 130.0, 9.0) && c.face == 5);
    }

    #[test]
    fn a_driver_the_game_takes_away_far_off_stays_in_the_other_game() {
        use AtWheel::*;
        let mut c = Empty::default();
        for i in 0..200 {
            let far = i % 10 >= 5;
            let due = c.step(1000.0 + f64::from(i) * 100.0, if far { Nobody } else { Driver(5) }, if far { 105.0 } else { 95.0 }, 9.0, || true);
            assert_eq!((due, c.face), (far, if far { 5 } else { 0 }), "{i}");
        }
        let mut c = Empty::default();
        drive(&mut c, 1000.0, 1.0, Driver(5), 95.0, 9.0);
        assert!(!drive(&mut c, 2100.0, 5.0, Nobody, 120.0, 0.0));
        assert!(drive(&mut c, 7200.0, 0.0, Nobody, 120.0, 4.0) && c.face == 5);
        let mut c = Empty::default();
        drive(&mut c, 1000.0, 1.0, Driver(5), 105.0, 9.0);
        assert!(!drive(&mut c, 2100.0, 61.0, Nobody, 120.0, 0.0) && !drive(&mut c, 63_200.0, 3.0, Nobody, 120.0, 4.0));
    }

    #[test]
    fn on_a_full_street_a_waiting_car_keeps_its_driver() {
        let mut c = Empty::default();
        assert!(drive(&mut c, 1000.0, 5.0, AtWheel::Nobody, 150.0, 9.0));
        assert!((1..10).all(|i| c.step(6000.0 + f64::from(i) * 4000.0, AtWheel::Nobody, 150.0, 0.0, || false) && c.face == 7));
    }

    #[test]
    fn an_empty_police_car_gets_no_driver() {
        let mut c = Empty::default();
        drive(&mut c, 1000.0, 2.0, AtWheel::NotOurs, 150.0, 15.0);
        assert!(!drive(&mut c, 3100.0, 60.0, AtWheel::Nobody, 150.0, 9.0) && c.face == 0);
        assert!(may_be_police(POLICE_MODELS[1], false) && may_be_police(7, true) && !may_be_police(7, false));
    }

    #[test]
    fn a_car_that_only_rolls_gets_no_driver() {
        use AtWheel::*;
        let mut parked = Empty::default();
        assert!(!drive(&mut parked, 1000.0, 60.0, Nobody, 150.0, 0.0) && !drive(&mut parked, 61_100.0, 3.0, Nobody, 150.0, 3.0));
        assert!(!drive(&mut Empty::default(), 1000.0, 60.0, Nobody, 150.0, f32::NAN));
        for who in [NotOurs, Driver(5)] {
            let mut c = Empty::default();
            drive(&mut c, 1000.0, 2.0, who, 20.0, 15.0);
            assert!(!drive(&mut c, 3100.0, 60.0, Nobody, 20.0, 9.0), "{who:?}");
            assert!(!drive(&mut c, 63_200.0, 60.0, Nobody, 200.0, 9.0), "{who:?}, further off by now");
        }
        let mut c = Empty::default();
        assert!((0..100).all(|i| !c.step(1000.0 + f64::from(i) * 100.0, Nobody, 150.0, 9.0, || true)));
        assert!((0..20).all(|i| !c.step(20_000.0 + f64::from(i) * 3000.0, Nobody, 150.0, 9.0, || false)));
    }

    #[test]
    fn drivers_are_ones_seen_in_the_traffic_and_only_the_last_few() {
        let mut f = Faces::default();
        assert_eq!(f.pick(3), 0, "nobody seen yet: nobody is made up");
        (1..=20).for_each(|m| f.add(m));
        assert_eq!(f.seen.len(), Faces::MOST);
        assert!((0..500).all(|id| (13..=20).contains(&f.pick(id))) && f.pick(5) == f.pick(5));
    }
}
