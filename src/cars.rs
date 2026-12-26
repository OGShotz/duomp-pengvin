use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::game::{self, Created, Creating, DRIVER, Entity};
use crate::motion::{Beat, Change, Push, chase, distance, faces_otherwise, spin};
use crate::link::Id;
use crate::paint::Copied;
use crate::presets::Heard;
use crate::state::{Car, MOST_CARS, Ride, Traffic};
use crate::turns::{self, Job};

pub mod places;
pub use places::{lately, moved};
pub mod air;
mod theirs;
pub mod pedals;
mod repaint;
pub mod aboard;
pub mod sides;
mod shared;
pub mod riders;
#[allow(unused_imports)]
pub use shared::{Seated, one_car};
pub use sides::{Listener, Sides};
pub use theirs::{after, set_off};
mod ground;
pub use ground::{Aboard, Tow, has_windows};
use theirs::shield;

pub const TOGETHER: f32 = 250.0;
const PART: f32 = 290.0;
pub const SHARE_FAR: f32 = 600.0;
const MAKE_FAR: f32 = 450.0;
const SIDE_GIVE: f32 = 15.0;

pub fn together(was: bool, far: f32) -> bool {
    far < if was { PART } else { TOGETHER }
}

fn on_my_side(to_me: f32, to_friend: f32, shown: bool) -> bool {
    to_me < to_friend + if shown { SIDE_GIVE } else { 0.0 }
}
const AROUND: f32 = 160.0;
const AROUND_USED: f32 = 300.0;
const FORGET_MS: f64 = 2500.0;
/// For how long a car goes on by what was last told. Police cars are told every 150 ms: two lost words in a row don't stop one.
const GOES_ON_MS: f64 = 400.0;
const QUIET_MS: f64 = crate::plugin::MENU_MS;
const MOST_KNOWN: usize = 400;
pub const SAFE_CARS: u32 = 80;
static MADE: AtomicU32 = AtomicU32::new(0);

pub fn made() -> u32 {
    MADE.load(Relaxed)
}

static LATE: std::sync::Mutex<Vec<(Creating, std::time::Instant, bool)>> = std::sync::Mutex::new(Vec::new());
const MAKING_MS: f64 = 1500.0;
const LATE_S: u64 = 30;
const MOST_LATE: usize = 40;

fn room(unfinished: Option<u32>, late: usize) -> bool {
    unfinished.map_or(late, |n| n as usize) < MOST_LATE
}

const MOST_SCRIPT_CARS: u32 = 100;
/// Copies of traffic and police stop here: the rest is for the cars players sit in. Traffic alone filled all
/// hundred, and then the friend's car never came (FasterMP keeps the same twenty free: direct_car.rs,
/// GPL-3.0-or-later).
const FOR_TRAFFIC: u32 = 80;
const FOR_POLICE: u32 = 90;

static COMING: AtomicU32 = AtomicU32::new(0);
struct Coming;

impl Coming {
    fn new() -> Coming {
        COMING.fetch_add(1, Relaxed);
        Coming
    }
}
impl Drop for Coming {
    fn drop(&mut self) {
        COMING.fetch_sub(1, Relaxed);
    }
}

fn fits(there: u32, coming: u32, most: u32) -> bool {
    there.saturating_add(coming) < most
}

pub static AT_A_TIME: AtomicU32 = AtomicU32::new(4);
pub static DRIVERS: AtomicU32 = AtomicU32::new(1);
pub static PAUSE_MS: AtomicU32 = AtomicU32::new(30);

const PACE_CARS: usize = 12;
const PACE_LATER: usize = 20;
const JOINED_MS: f64 = 30_000.0;

#[derive(Default)]
pub struct Pace {
    begun: std::collections::VecDeque<f64>,
    first: Option<f64>,
    held: u32,
}

impl Pace {
    const WINDOW_MS: f64 = 5000.0;

    pub fn may(&mut self, now: f64) -> bool {
        while self.begun.front().is_some_and(|t| now - t >= Self::WINDOW_MS) {
            self.begun.pop_front();
        }
        self.begun.len() < self.most(now)
    }

    fn most(&self, now: f64) -> usize {
        if self.first.is_some_and(|t| now - t >= JOINED_MS) { PACE_LATER } else { PACE_CARS }
    }

    pub fn begin(&mut self, now: f64) {
        self.first.get_or_insert(now);
        self.begun.push_back(now);
    }
}
pub static UP: AtomicU32 = AtomicU32::new(0);
pub static STEER: AtomicU32 = AtomicU32::new(1);
pub static HIDE: AtomicU32 = AtomicU32::new(1);
pub static APART: AtomicU32 = AtomicU32::new(1);
#[cfg(feature = "dev")]
pub static KEEP: AtomicU32 = AtomicU32::new(0);
pub static CLEAR: AtomicU32 = AtomicU32::new(1);
pub static WHOLE: AtomicU32 = AtomicU32::new(1000);
static WENT: AtomicU32 = AtomicU32::new(0);
pub static LET_GO: AtomicU32 = AtomicU32::new(0);
pub static ADOPTED: AtomicU32 = AtomicU32::new(0);
const LET_GO_MS: f64 = 600.0;
static TAKEN: AtomicU32 = AtomicU32::new(0);
static REFUSED: AtomicU32 = AtomicU32::new(0);

pub fn too_late(who: Creating, model: u64) {
    crate::arms::told("character never came", &format!("{model:016X}, asked for {:.0} s ago", TOO_LONG_MS / 1000.0));
    late().push((who, std::time::Instant::now(), false));
}
pub fn no_longer_wanted(who: Creating) {
    late().push((who, std::time::Instant::now(), false));
}
pub const TOO_LONG_MS: f64 = 10_000.0;

#[derive(Default)]
pub struct Wait {
    ms: f64,
    at: f64,
}
impl Wait {
    pub fn over(&mut self, now: f64) -> bool {
        self.ms += (now - std::mem::replace(&mut self.at, now)).clamp(0.0, 100.0);
        self.ms > TOO_LONG_MS
    }
}

fn late() -> std::sync::MutexGuard<'static, Vec<(Creating, std::time::Instant, bool)>> {
    LATE.lock().unwrap_or_else(|e| e.into_inner())
}

mod bin;
pub use bin::Bin;

const REST_MS: f64 = 200.0;
static IN_USE: std::sync::Mutex<Option<(Entity, std::time::Instant)>> = std::sync::Mutex::new(None);
const OUT_MS: u128 = 4000;

fn watch(me: Entity) {
    // Asked once a frame: the traffic, the police and the towed cars each watch, and nothing between them
    // puts the player into a car or out of one. The time is still taken each time.
    if let Some((car, _)) = game::once("watched", me, || game::ride(me).or_else(|| game::entering(me))) {
        *IN_USE.lock().unwrap_or_else(|e| e.into_inner()) = Some((car, std::time::Instant::now()));
    }
}

fn uses(last: Option<(Entity, std::time::Instant)>, e: Entity) -> bool {
    last.is_some_and(|(car, at)| car == e && at.elapsed().as_millis() < OUT_MS)
}

pub fn in_use(e: Entity) -> bool {
    uses(*IN_USE.lock().unwrap_or_else(|e| e.into_inner()), e)
}

pub const STANDS: f32 = 0.5;

#[allow(unused_variables)]
fn tried(how: &str, model: u64, pos: [f32; 3], ms: f64) {
    #[cfg(feature = "dev")]
    if let Some(me) = game::player() {
        let all = game::vehicles();
        let near = all.iter().map(|e| (distance(game::position(*e), pos), game::model(*e) == model)).fold((999.0, false), |a, b| if b.0 < a.0 { b } else { a });
        game::note(&format!("try {how} {model:016X} {:.0} m away, {ms:.0} ms, vehicles {} nearest {:.1} same {}", distance(game::position(me), pos), all.len(), near.0, near.1));
    }
}

#[derive(Default)]
pub struct Wheels {
    steering: crate::motion::Steering,
    pub entity: Option<Entity>,
    pub model: u64,
    pub tries: u32,
    making: Option<(Creating, Coming)>,
    began: f64,
    called: f64,
    at: [f32; 3],
    before: Vec<Entity>,
    made_at: f64,
    loading: Option<f64>,
    stuck: u32,
    refused: u32,
    retry_at: f64,
    fresh: Option<f64>,
    pub preset: u32,
    with: Option<u32>,
    asked: u8,
    plain: bool,
}

impl Wheels {
    fn settled(&mut self, now: f64, e: Entity, pos: [f32; 3], rot: [f32; 3]) -> bool {
        match self.fresh {
            Some(_) => {
                if !self.rested(now, e) { return false }
                let from = game::position(e);
                if game::player().is_some_and(|p| !nearby(game::position(p), from, pos)) && may_put(e, from, pos, STANDING) {
                    game::place(e, pos);
                    orient(e, rot, true);
                }
            }
            None => {}
        }
        true
    }

    fn rested(&mut self, now: f64, e: Entity) -> bool {
        if self.fresh.is_some_and(|at| now < at || !ready(e)) {
            return false;
        }
        if self.fresh.take().is_some() && let Some(p) = self.with.take() {
            crate::presets::came(e, self.model, p);
        }
        true
    }

    pub fn busy(&self) -> bool {
        self.making.is_some()
    }

    fn newborn(&self) -> Option<Entity> {
        let new = game::vehicles().into_iter().filter(|e| !self.before.contains(e) && game::model(*e) == self.model);
        // Made in the air, it has dropped from there by the time it is looked for (seen by FasterMP).
        let reach = if air::model_flies(self.model) { 40.0 } else { 6.0 };
        new.map(|e| (e, distance(game::position(e), self.at))).filter(|n| n.1 < reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|n| n.0)
    }

    pub fn make(&mut self, now: f64, model: u64, pos: [f32; 3], heading: f32) {
        if self.entity.is_some() {
            return;
        }
        self.called = now;
        if let Some((c, coming)) = self.making.take() {
            let how = match c.poll() {
                Created::Failed => self.newborn().map_or(Created::Failed, |e| {
                    tried("found", model, pos, now - self.began);
                    Created::Done(e)
                }),
                Created::Waiting if now - self.began > MAKING_MS => self.newborn().map_or(Created::Waiting, |e| {
                    tried("found late", model, pos, now - self.began);
                    Created::Done(e)
                }),
                how => how,
            };
            if let (true, Some(p)) = (matches!(how, Created::Failed) || matches!(how, Created::Waiting) && now - self.began > MAKING_MS, self.with) {
                (self.with, self.plain) = (None, true);
                crate::presets::lost(model, p);
            }
            match how {
                Created::Waiting if now - self.began > MAKING_MS => {
                    tried("stuck", model, pos, now - self.began);
                    self.stuck += 1;
                    game::note(&format!("car {model:016X} stuck, time {}; {} unfinished", self.stuck, late().len() + 1));
                    late().push((c, std::time::Instant::now(), true));
                    self.retry_at = now + 500.0 * f64::from(self.stuck.min(10));
                }
                Created::Waiting => self.making = Some((c, coming)),
                Created::Failed => {
                    tried("refused", model, pos, now - self.began);
                    self.refused += 1;
                    REFUSED.fetch_add(1, Relaxed);
                    game::note(&format!("car {model:016X} refused, time {}, after {:.0} ms", self.refused, now - self.began));
                    self.retry_at = now + 3000.0 * f64::from(self.refused.min(10));
                }
                Created::Done(e) => {
                    tried("made", model, pos, now - self.began);
                    if now - self.began > 1500.0 {
                        game::note(&format!("car {model:016X} took {:.0} ms", now - self.began));
                    }
                    #[cfg(feature = "dev")]
                    crate::dev::EVER.lock().unwrap_or_else(|e| e.into_inner()).push(e);
                    game::engine_on(e);
                    if game::player().is_none_or(|p| distance(pos, game::position(p)) < WHOLE.load(Relaxed) as f32) {
                        game::whole(e);
                    }
                    BORN.may(e);
                    (self.entity, self.fresh, self.made_at) = (Some(e), Some(now + REST_MS), now);
                }
            }
        } else if now >= self.retry_at && fits(crate::world::script_cars().unwrap_or(0), COMING.load(Relaxed), MOST_SCRIPT_CARS) && crate::world::drawables_left().is_none_or(|n| n > 40) && room(crate::world::unfinished().map(|l| l[2].0), late().len()) {
            if !game::vehicle_model(model) || game::train_model(model) {
                game::note(&format!("car {model:016X} isn't in this game, or is a train: not made"));
                self.retry_at = f64::INFINITY;
                return;
            }
            let since = *self.loading.get_or_insert(now);
            if !game::model_ready(model) && now - since < 8000.0 {
                self.retry_at = now + 100.0;
                return;
            }
            let preset = Some(self.preset).filter(|p| !self.plain && crate::presets::may(model, *p));
            self.with = preset.and_then(|p| crate::presets::chosen(model, p));
            if preset.is_some() && self.with.is_none() && self.asked < 2 {
                self.asked += 1;
                self.retry_at = now + 100.0;
                return;
            }
            self.loading = None;
            self.began = now;
            (self.at, self.before) = (pos, game::vehicles());
            self.tries += 1;
            self.retry_at = now + if self.tries < 100 { 100.0 } else { 2000.0 };
            (self.model, self.making) = (model, game::create_vehicle(model, [pos[0], pos[1], pos[2] + UP.load(Relaxed) as f32], heading, self.with).map(|c| (c, Coming::new())));
            MADE.fetch_add(self.making.is_some().into(), Relaxed);
        }
    }
}

static BORN: game::Seldom = game::Seldom::new(REST_MS);

pub fn occupied(e: Entity) -> bool {
    BORN.did(e) || crate::paint::busy(e) || !ready(e) || game::player().and_then(game::entering).is_some_and(|c| c.0 == e)
}

const STANDING: f32 = 2.0;

fn may_put(e: Entity, from: [f32; 3], to: [f32; 3], reach: f32) -> bool {
    static ASKED: game::Seldom = game::Seldom::new(200.0);
    if !ASKED.may(e) || !ready(e) || game::collided(e) && !game::asleep(e) {
        return false;
    }
    places::look();
    !places::crowded(e, &[from, to], reach)
}

/// It stands from now on, unless it is in the middle of a crash: the game's physics have it then.
pub fn halt(e: Entity) {
    if game::still(e) && !game::collided(e) && !BORN.did(e) {
        game::push(e, [0.0; 3]);
    }
}

fn in_the_way(here: [f32; 3], ahead: [f32; 3], spot: [f32; 3]) -> bool {
    let soon: [f32; 3] = std::array::from_fn(|i| here[i] + (ahead[i] - here[i]) * (0.7 / 3.0));
    distance(here, ahead) > 3.0 * 5.0 && passes(spot, here, soon) < 7.0
}

/// Where one that belongs at `due` can be made. A new one stands still at first and would be driven into just ahead of
/// a player who goes fast, so one that moves on is made where it will be in a moment. None: it has to wait.
fn born_at(here: [f32; 3], ahead: [f32; 3], due: [f32; 3], vel: [f32; 3], look: impl FnOnce()) -> Option<[f32; 3]> {
    if !in_the_way(here, ahead, due) {
        return Some(due);
    }
    if distance(vel, [0.0; 3]) < 5.0 {
        return None;
    }
    look();
    [0.6, 1.0].into_iter().map(|s| std::array::from_fn(|i| due[i] + vel[i] * s))
        .find(|on| distance(*on, here) > distance(due, here) && !in_the_way(here, ahead, *on) && places::near(&[*on], CONTACT).is_empty())
}

pub static EXACT: AtomicU32 = AtomicU32::new(0);
pub static SMOOTHED: AtomicU32 = AtomicU32::new(0);
pub static PLACED: AtomicU32 = AtomicU32::new(0);
pub static WAITED: AtomicU32 = AtomicU32::new(0);
pub static NEAR: AtomicU32 = AtomicU32::new(0);
const PLACE_NEAR: f32 = 12.0;
struct Wanted {
    e: Entity,
    pos: [f32; 3],
    rot: [f32; 3],
    vel: [f32; 3],
    at: std::time::Instant,
}
static WANTED: std::sync::LazyLock<std::sync::Mutex<HashMap<(u64, u64), Wanted>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

fn nearby(player: [f32; 3], from: [f32; 3], to: [f32; 3]) -> bool {
    passes(player, from, to) < PLACE_NEAR
}

fn passes(spot: [f32; 3], from: [f32; 3], to: [f32; 3]) -> f32 {
    let delta: [f32; 3] = std::array::from_fn(|i| to[i] - from[i]);
    let square = delta.iter().map(|x| x * x).sum::<f32>();
    let along = (0..3).map(|i| (spot[i] - from[i]) * delta[i]).sum::<f32>();
    let t = (along / square.max(0.0001)).clamp(0.0, 1.0);
    distance(spot, std::array::from_fn(|i| from[i] + delta[i] * t))
}

fn ready(e: Entity) -> bool {
    game::still(e) && ready_with(e, game::in_seat(e, DRIVER))
}
fn ready_with(e: Entity, driver: Option<Entity>) -> bool {
    !driver.into_iter().chain((0..8).filter_map(|s| game::in_seat(e, s))).any(|p| !game::still(p))
}

/// Only use the rate-limited hard turn for a large error far from the player.
/// In particular the exact path must never call SET_ENTITY_ROTATION every tick.
fn orient(e: Entity, rot: [f32; 3], hard: bool) {
    steer_rotation(e, rot, hard, None);
}

fn steer_rotation(e: Entity, rot: [f32; 3], hard: bool, yaw: Option<f32>) {
    let from = game::rotation(e);
    let error: [f32; 3] = std::array::from_fn(|i| crate::motion::wrap(rot[i] - from[i]));
    if yaw.is_none() && error.iter().all(|v| v.abs() < 0.035) { return }
    let angular = spin(from, rot);
    if hard && angular.is_none() && ready(e) {
        game::rotate(e, rot);
        return;
    }
    let mut limited = angular.unwrap_or_else(|| error.map(|v| (v * 4.0).clamp(-3.0, 3.0)));
    if let Some(rate) = yaw {
        limited[2] = crate::motion::Steering::yaw_command(rate, error[2], !hard);
    }
    if !game::spin(e, limited) && hard && error.iter().any(|v| v.abs() >= 0.035) && ready(e) {
        game::rotate(e, rot);
    }
}

const CONTACT: f32 = 6.0;
/// One that is nowhere, as the game's physics lost it, can't be pushed along beside others: it only has to fit in.
fn room_for(here: [f32; 3], usual: f32) -> f32 {
    if here.iter().all(|v| v.is_finite()) { usual } else { STANDING }
}
pub static CONTACT_PUSHED: AtomicU32 = AtomicU32::new(0);

fn left_alone(age: f32, e: Entity) -> bool {
    age > 0.1 || crate::paint::busy(e)
}

pub fn place_wanted() {
    let mut wanted = WANTED.lock().unwrap_or_else(|e| e.into_inner());
    if wanted.is_empty() { return }
    let Some(me) = game::player() else { wanted.clear(); return };
    let here = game::position(me);
    places::look();
    for (_, w) in wanted.drain() {
        let t = w.at.elapsed().as_secs_f32();
        if left_alone(t, w.e) || !game::alive(w.e) || crate::damage::loose(w.e) {
            continue;
        }
        let driver = game::in_seat(w.e, DRIVER);
        if driver == Some(me) {
            continue;
        }
        let p = std::array::from_fn(|i| w.pos[i] + w.vel[i] * t);
        let now_at = game::position(w.e);
        if nearby(here, now_at, p) || !game::still(w.e) || !ready_with(w.e, driver) {
            WAITED.fetch_add(1, Relaxed);
            continue;
        }
        if places::crowded(w.e, &[now_at, p], room_for(now_at, CONTACT)) || game::collided(w.e) {
            CONTACT_PUSHED.fetch_add(1, Relaxed);
            game::push(w.e, ground::keep_up(w.e, now_at, p, w.vel));
            continue;
        }
        // A small gap is closed by its speed, not by putting it there: the predicted place wobbles a few
        // centimetres with the timing of what comes in, and put there each frame the car shook back and
        // forth (0.2.45). FasterMP drives its cars by speed too. Put there only when well off.
        let gap: [f32; 3] = std::array::from_fn(|i| p[i] - now_at[i]);
        let off = distance(now_at, p);
        let speed = w.vel[0].hypot(w.vel[1]);
        if off < 1.5 + 0.05 * speed {
            let fix: [f32; 3] = std::array::from_fn(|i| (gap[i] * 3.0).clamp(-4.0, 4.0));
            orient(w.e, w.rot, false);
            game::push(w.e, std::array::from_fn(|i| w.vel[i] + fix[i]));
            SMOOTHED.fetch_add(1, Relaxed);
            continue;
        }
        static LATELY: game::Seldom = game::Seldom::new(400.0);
        if !LATELY.may(w.e) || ground::joined(w.e) {
            game::push(w.e, std::array::from_fn(|i| w.vel[i] + (gap[i] * 2.0).clamp(-6.0, 6.0)));
            continue;
        }
        game::call("SET_ENTITY_COORDS_NO_OFFSET", &[w.e.lo, w.e.hi, game::xy(p), game::f(p[2]), 1, 0, 0, game::f(-1.0)]);
        orient(w.e, w.rot, true);
        game::push(w.e, w.vel);
        PLACED.fetch_add(1, Relaxed);
    }
}

pub fn drive(e: Entity, pos: [f32; 3], rot: [f32; 3], vel: [f32; 3]) {
    let Some(me) = game::player() else { return };
    if game::in_seat(e, DRIVER) != Some(me) {
        drive_from(e, pos, rot, vel, game::position(me), None);
    }
}

/// Puts a vehicle that nobody of this game sits in any more somewhere else at once. False: not yet.
pub fn send(e: Entity, pos: [f32; 3], rot: [f32; 3]) -> bool {
    if !game::alive(e) {
        return true;
    }
    let here = places::position(e);
    if distance(here, pos) < 5.0 {
        return true;
    }
    if !may_put(e, here, pos, STANDING) {
        return false;
    }
    game::place(e, pos);
    orient(e, rot, true);
    game::push(e, [0.0; 3]);
    true
}

/// Puts an empty vehicle on a place of its own, turned as said, with others close beside it. False: not yet.
pub fn line_up(e: Entity, pos: [f32; 3], heading: f32) -> bool {
    let (here, rot) = (places::position(e), [0.0, 0.0, heading]);
    if (here[0] - pos[0]).hypot(here[1] - pos[1]) < 0.8 && crate::motion::wrap(game::rotation(e)[2] - heading).abs() < 0.06 {
        return true;
    }
    if empty(e) && !in_use(e) && may_put(e, here, pos, STANDING) {
        game::place(e, pos);
        orient(e, rot, true);
        game::push(e, [0.0; 3]);
    }
    false
}

/// How far the wheels are turned, from full left (1) to full right (-1), for a car turning at `rate`
/// radians a second and going `ahead` metres a second (negative in reverse): as far as that turn needs
/// with about 2.7 m between the axles, of the 0.758 radians FasterMP measured as the most.
fn steer(rate: f32, ahead: f32) -> f32 {
    if ahead.abs() > 1.0 { ((rate * 2.7 / ahead).atan() / 0.758).clamp(-1.0, 1.0) } else { 0.0 }
}

struct Turn {
    e: Entity,
    yaw: f32,
    bias: f32,
    at: std::time::Instant,
    road: bool,
    two: bool,
    told: std::time::Instant,
    ahead: f32,
    gas: f32,
    brakes: (f32, bool),
}
static TURN: std::sync::Mutex<Vec<Turn>> = std::sync::Mutex::new(Vec::new());

/// Whether it is a boat, from its model where that is known already, so it needn't be asked of the game.
fn floats(e: Entity, model: Option<u64>) -> bool {
    model.map_or_else(|| game::floats(e), game::boat_model)
}

fn wheels(e: Entity, model: Option<u64>, rot: [f32; 3], vel: [f32; 3]) {
    if !crate::world::steerable(e) || theirs::ours_drives(e) || floats(e, model) { return }
    let (yaw, now) = (rot[2], std::time::Instant::now());
    let ahead = vel[1] * yaw.cos() - vel[0] * yaw.sin();
    let mut turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let i = turn.iter().position(|t| t.e == e).unwrap_or_else(|| {
        turn.push(Turn { e, yaw, bias: 0.0, at: now, road: theirs::on_road(e), two: ground::two_wheels(e), told: now, ahead, gas: 0.0, brakes: (0.0, false) });
        turn.len() - 1
    });
    let t = &mut turn[i];
    let dt = t.at.elapsed().as_secs_f32().max(0.002);
    let held = pedals::of(e).filter(|_| t.road);
    let want = held.map_or_else(|| steer(crate::motion::wrap(yaw - t.yaw) / dt, ahead), |p| p.steer);
    t.bias += (want - t.bias) * (1.0 - (-dt * if held.is_some() { 25.0 } else { 10.0 }).exp());
    if !t.bias.is_finite() { t.bias = 0.0 }
    (t.yaw, t.at) = (yaw, now);
    if t.road && theirs::shielded(e) {
        let was = t.gas;
        t.gas = held.map_or_else(|| t.gas + (theirs::gas(ahead, (ahead - t.ahead) / dt) - t.gas) * (1.0 - (-dt * 6.0).exp()), |p| p.gas);
        if !t.gas.is_finite() || t.gas.abs() < 0.02 { t.gas = 0.0 }
        let brakes = held.map_or((0.0, false), |p| (p.brake, p.hand));
        if brakes != (0.0, false) || t.brakes != (0.0, false) {
            theirs::set_brakes(e, brakes.0, brakes.1);
            t.brakes = brakes;
        }
        if t.gas != 0.0 || was != 0.0 {
            theirs::set_gas(e, t.gas);
            crate::arms::told("gas given to the friend's car", &format!("{:.2} at {ahead:.1} m/s", t.gas));
        }
    }
    t.ahead = ahead;
    let straight = want == 0.0 && t.bias.abs() < 0.005;
    if t.road {
        if !straight || t.told.elapsed().as_millis() >= 250 {
            t.told = now;
            theirs::set_wheels(e, if straight { 0.0 } else { t.bias });
        }
    } else if ahead.abs() > 1.0 {
        game::call("SET_VEHICLE_STEER_BIAS", &[e.lo, e.hi, game::f(t.bias)]);
    }
    // The first reads a part of the car without looking whether it has one (4A9ED3F; larp-coop warns of it for boats).
    // Whether motorbikes have it isn't known.
    if t.road && !t.two {
        game::call("SET_VEHICLE_BURNOUT", &[e.lo, e.hi, 0]);
        if !t.brakes.1 {
            game::call("SET_VEHICLE_HANDBRAKE", &[e.lo, e.hi, 0]);
        }
    }
}

fn straighten() {
    TURN.lock().unwrap_or_else(|e| e.into_inner()).retain(|t| {
        let gone = t.at.elapsed().as_millis() >= 1000;
        if gone && t.road && t.bias.abs() > 0.02 && game::alive(t.e) && !theirs::ours_drives(t.e) && game::in_seat(t.e, DRIVER).is_none() {
            theirs::set_wheels(t.e, 0.0);
        }
        if gone && game::alive(t.e) && !theirs::ours_drives(t.e) {
            if t.gas != 0.0 {
                theirs::set_gas(t.e, 0.0);
            }
            if t.brakes != (0.0, false) {
                theirs::set_brakes(t.e, 0.0, false);
            }
        }
        !gone
    });
}

fn drive_from(e: Entity, pos: [f32; 3], rot: [f32; 3], vel: [f32; 3], player: [f32; 3], steering: Option<(&mut crate::motion::Steering, f64)>) -> bool {
    drive_as(e, None, pos, rot, vel, player, steering)
}

/// `model` is the car's own where it is known for sure (the one it was made or taken as), else it is asked.
fn drive_as(e: Entity, model: Option<u64>, pos: [f32; 3], rot: [f32; 3], vel: [f32; 3], player: [f32; 3], steering: Option<(&mut crate::motion::Steering, f64)>) -> bool {
    if air::flies(e) { return air::fly(e, pos, rot, vel, player) }
    if crate::damage::loose(e) { return false }
    wheels(e, model, rot, vel);
    let here = places::position(e);
    let near = nearby(player, here, pos);
    NEAR.fetch_add(u32::from(near), Relaxed);
    if (distance(vel, [0.0; 3]) > 0.5 || distance(here, pos) > 1.0) && floats(e, model) {
        game::weigh_anchor(e);
    }
    if EXACT.load(Relaxed) != 0 && distance(vel, [0.0; 3]) > 0.5 && !near {
        if let Some((history, _)) = steering { *history = Default::default(); }
        game::wake(e);
        WANTED.lock().unwrap_or_else(|e| e.into_inner()).insert((e.lo, e.hi),
            Wanted { e, pos, rot, vel, at: std::time::Instant::now() });
        return false;
    }
    let motion = chase(here, pos, vel);
    let steering = match motion {
        Push::Go(_) => steering,
        _ => {
            if let Some((history, _)) = steering { *history = Default::default(); }
            None
        }
    };
    if motion == Push::Rest {
        let is = game::rotation(e);
        let turned = !near && (faces_otherwise(is, rot) || ground::fell_over(e, is, rot));
        if turned && may_put(e, here, here, STANDING) {
            game::rotate(e, rot);
        }
        return !turned;
    }
    let jump = motion == Push::Jump || (!near && distance(here, pos) > 2.5 && game::asleep(e) && !game::road_there(e));
    if jump && !near {
        let moves = distance(vel, [0.0; 3]) > 0.5;
        if distance(here, pos) < 60.0 && ready(e) && ground::joined(e) {
            game::wake(e);
            orient(e, rot, false);
            game::push(e, std::array::from_fn(|i| vel[i] + ((pos[i] - here[i]) * 2.0).clamp(-6.0, 6.0)));
            return false;
        }
        if may_put(e, here, pos, if moves { room_for(here, CONTACT) } else { STANDING }) {
            game::place(e, pos);
            orient(e, rot, true);
            game::push(e, vel);
        } else if moves && ready(e) {
            game::push(e, ground::keep_up(e, here, pos, vel));
        }
        return false;
    }
    game::wake(e);
    let mut yaw = None;
    let speed = match motion {
        Push::Go(v) => steering.map_or(v, |(history, now)| {
            if vel[0].hypot(vel[1]) >= 0.5 {
                yaw = Some(history.yaw(rot[2], now));
            } else {
                *history = Default::default();
            }
            history.ease(now, vel, v)
        }),
        _ => std::array::from_fn(|i| vel[i] + ((pos[i] - here[i]) * 2.0).clamp(-6.0, 6.0)),
    };
    steer_rotation(e, rot, !near, yaw);
    game::push(e, speed);
    false
}

fn ahead_of(me: Entity, mine: Option<(Entity, i32)>) -> [f32; 3] {
    let at = game::position(me);
    let Some((car, _)) = mine else { return at };
    let (far, (sin, cos)) = (game::speed(car) * 3.0, game::rotation(car)[2].sin_cos());
    [at[0] - sin * far, at[1] + cos * far, at[2]]
}

#[derive(Default)]
pub struct FriendCar {
    pub used_here: Vec<Entity>,
    pub others_have: Vec<Entity>,
    passed: Option<Entity>,
    pub whole: bool,
    wreck: Option<f64>,
    again: (u8, Option<f64>),
    wheels: Wheels,
    ours: bool,
    id: u16,
    left: Vec<Entity>,
    pub presets: Heard,
    since: Option<f64>,
    ridden: Option<(f64, bool)>,
    blocked: Option<f64>,
    along: Along,
    repaint: repaint::Repaint,
    riders: Vec<(Id, Entity, f64)>,
    waits: Option<f64>,
    at_wheel: bool,
    borrowed: Option<Id>,
    got_out: bool,
}

#[derive(Default)]
struct Along {
    with: bool,
    tries: i32,
    next: f64,
    put: Option<f64>,
    held: Option<f64>,
    ground: f64,
    at: f64,
}

const LEFT_BEHIND: f32 = 30.0;
const ANOTHER: f32 = 40.0;
const WITH_THEM: f32 = 15.0;
const HELD_MS: [f64; 2] = [1000.0, 10_000.0];
const RESTS_MS: f64 = crate::pause::REST_MS + 2000.0;

impl FriendCar {
    pub fn entity(&self) -> Option<Entity> {
        self.wheels.entity
    }

    pub fn knows(&self, e: Entity) -> bool {
        self.entity() == Some(e) || self.left.contains(&e) || self.repaint.has(e)
    }

    pub fn copies(&self, now: f64) -> Vec<Copied> {
        let ridden = self.ridden.filter(|r| now - r.0 < 500.0 && !self.repaint.veiled());
        let copy = |car, stands, used| Copied { key: crate::paint::MINE, car, stands, used: used || self.ridden_by_others(now, car) };
        let shown = self.entity().filter(|e| self.borrowed.is_none() && self.repaint.taken != Some(*e)).filter(|e| self.ours || ridden.is_none() && game::alive(*e) && !game::in_story(*e));
        shown.map(|e| copy(e, ridden.is_none_or(|r| r.1), ridden.is_some())).into_iter()
            .chain(self.repaint.spare().map(|e| copy(e, true, false))).collect()
    }

    pub fn held(&self) -> u16 {
        if self.entity().is_some() || self.wheels.busy() { self.id } else { 0 }
    }

    pub fn made(&self, e: Entity) -> bool {
        self.ours && self.entity() == Some(e) || self.left.contains(&e) || self.repaint.has(e)
    }

    pub fn claim(&mut self, fleet: &mut Fleet, bin: &mut Bin) {
        if let Some(e) = self.entity()
            && let id @ 1.. = fleet.id_of(e)
            && fleet.take(id, bin).is_some()
        {
            self.ours = true;
            crate::arms::told("the friend's own vehicle", "they got back into the one shown here");
        }
    }

    pub fn theirs(&self, riding: bool) -> impl Iterator<Item = Entity> + '_ {
        self.entity().filter(|_| self.ours || riding).into_iter().chain(self.left.iter().copied()).chain(self.repaint.all())
    }

    pub fn hand_back(&mut self, now: f64, fleet: &mut Fleet) {
        if self.repaint.veiled() {
            return;
        }
        if self.entity().is_some_and(|e| self.ridden_by_others(now, e)) {
            return;
        }
        if let Some(e) = self.entity().filter(|_| self.id != 0 && self.ours)
            && fleet.give(self.id, e)
        {
            (self.wheels, self.id) = (Wheels::default(), 0);
        }
        if self.id == 0 && self.ours && !self.wheels.busy() && self.entity().is_some_and(|e| fleet.give_alike(e)) {
            self.wheels = Wheels::default();
        }
        let left = std::mem::take(&mut self.left);
        self.left = left.into_iter().filter(|e| self.ridden_by_others(now, *e) || !fleet.give_alike(*e)).collect();
    }

    pub fn adopt(&mut self, e: Entity, model: u64, ours: bool) {
        if self.entity() != Some(e) {
            self.leave();
            (self.wheels, self.ours) = (Wheels { entity: Some(e), model, ..Wheels::default() }, ours);
        }
    }

    pub fn was_really(&mut self, now: f64, real: Entity) {
        let mine = |e: Entity| game::player().and_then(game::ride).is_some_and(|m| m.0 == e);
        let same = |e: &Entity| *e != real && self.ours && self.ridden.is_some_and(|r| now - r.0 < 500.0) && !mine(*e) && !in_use(*e)
            && game::alive(*e) && game::alive(real) && game::model(*e) == game::model(real) && distance(game::position(*e), game::position(real)) < 10.0;
        if let Some(e) = self.entity().filter(same).filter(|e| !self.ridden_by_others(now, *e)) {
            self.leave();
            self.left_here(e);
            self.repaint.throw(Some(e));
            game::note("seats: they sat in another player's car all along, the copy goes");
        }
    }

    pub fn part(&mut self) {
        self.leave();
    }

    pub fn tries(&self) -> u32 {
        self.wheels.tries
    }

    pub fn run(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, r: &Ride, real: Option<(Entity, bool)>, bin: &Bin) -> Option<(Entity, i32)> {
        if game::train_model(r.model) {
            return None;
        }
        let going = |e: Entity| bin.vehicles().any(|b| b == e);
        if self.entity().is_some_and(|e| !game::alive(e) || going(e) && mine.is_none_or(|m| m.0 != e)) {
            self.wheels = Wheels::default();
        }
        if let Some((e, ours)) = real.filter(|r| self.entity() != Some(r.0)) {
            self.leave();
            (self.wheels, self.ours) = (Wheels { entity: Some(e), model: r.model, ..Wheels::default() }, ours);
        }
        // They got out, and drive one of the same kind far from where it stands: that is another car.
        if std::mem::take(&mut self.got_out) && real.is_none() && self.wheels.model == r.model
            && self.entity().is_some_and(|e| distance(places::position(e), r.pos) > ANOTHER)
        {
            self.leave();
        }
        if self.wheels.model != r.model {
            let whose = self.borrowed;
            self.leave();
            self.borrowed = whose;
            self.wheels.model = r.model;
        }
        if self.entity().is_none() {
            if distance(r.pos, game::position(me)) > if air::model_flies(r.model) { MAKE_FAR } else { TOGETHER } {
                return None;
            }
            if !self.wheels.busy()
                && let Some(e) = twin(standing(r.pos).into_iter().filter(|c| !going(c.0) && !game::dead(c.0)).collect(), r.model, r.pos)
            {
                let ours = self.left_here(e);
                (self.wheels, self.ours) = (Wheels { entity: Some(e), model: r.model, ..Wheels::default() }, ours);
            } else {
                if !self.wheels.busy() && !self.presets.friend_ready(r.model, *self.since.get_or_insert(now), now) {
                    return None;
                }
                let at = if self.wheels.busy() { Some(r.pos) } else { born_at(game::position(me), ahead_of(me, mine), r.pos, r.vel, places::look) };
                if at.is_none() && now - *self.blocked.get_or_insert(now) < 1500.0 {
                    return None;
                }
                self.blocked = None;
                self.wheels.preset = self.presets.of_friend(r.model);
                self.number(r.id);
                self.wheels.make(now, r.model, at.unwrap_or(r.pos), r.rot[2]);
                self.entity()?;
                self.ours = true;
            }
        }
        self.number(r.id);
        self.at_wheel = i32::from(r.seat) == DRIVER;
        let stands = distance(r.vel, [0.0; 3]) < 0.5;
        self.ridden = Some((now, stands));
        let e = self.entity()?;
        if self.at_wheel {
            self.repaint.taken = None;
        }
        if self.behind_the_veil(now, e, r, stands) {
            return None;
        }
        if crate::paint::busy(e) || !self.wheels.settled(now, e, r.pos, r.rot) || stands && crate::paint::unfitted(e) {
            return None;
        }
        if air::no_use(e) || self.wrecked_here(now, e) {
            self.leave();
            return None;
        }
        let driver = game::in_seat(e, DRIVER);
        // Somebody of this game drives it, with the player here in it too: what a passenger tells of it comes late and would hold it back.
        let goes_by_itself = !self.ours && i32::from(r.seat) != DRIVER && mine.is_some_and(|m| m.0 == e) && driver.is_some_and(|d| !game::dead(d));
        if mine != Some((e, DRIVER)) && driver != Some(me) && !goes_by_itself {
            if r.seat as i32 == DRIVER {
                shield(e);
                set_off(e, r.vel, me);
            }
            if !self.brings(now, me, mine, e, r) {
                drive_from(e, r.pos, r.rot, r.vel, game::position(me), Some((&mut self.wheels.steering, now)));
            }
        } else {
            self.wheels.steering = Default::default();
        }
        Some((e, i32::from(r.seat)))
    }

    fn brings(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, e: Entity, r: &Ride) -> bool {
        let dt = ((now - std::mem::replace(&mut self.along.at, now)) / 1000.0).clamp(0.0, 0.1) as f32;
        if i32::from(r.seat) != DRIVER || !mine.is_some_and(|m| m.0 == e && m.1 != DRIVER) {
            self.along = Along { at: now, ..Along::default() };
            return false;
        }
        let here = places::position(e);
        let off = distance(here, r.pos);
        let far = LEFT_BEHIND.max(distance(r.vel, [0.0; 3]));
        let a = &mut self.along;
        if off < WITH_THEM {
            (a.with, a.tries) = (true, 0);
        }
        if a.with && off > far && now >= a.next && may_put(e, here, r.pos, CONTACT) {
            a.next = now + f64::from(500 << a.tries.min(5));
            a.tries += 1;
            game::load_ground(r.pos);
            game::place(e, r.pos);
            orient(e, r.rot, true);
            game::push(e, air::held_up(r.pos, r.pos, r.vel, dt));
            (a.put, a.held, a.ground) = (Some(now), Some(now), now);
            self.wheels.steering = Default::default();
            game::note(&format!("seats: {off:.0} m behind the friend, put there with {:016X}, try {}: {:.0} m off, in seat {:?}",
                r.model, a.tries, distance(game::position(e), r.pos), game::ride(me).map(|m| m.1)));
            return true;
        }
        let Some(held) = a.held.map(|t| now - t) else { return false };
        if held > HELD_MS[1] || held > HELD_MS[0] && (air::flies(e) || game::floats(e) || off > far || game::road_there(e)) {
            game::note(&format!("seats: {off:.1} m off the friend {held:.0} ms later, ground {}", game::road_there(e)));
            a.held = None;
            return false;
        }
        if air::flies(e) || game::floats(e) || off > far {
            return false;
        }
        if now - a.ground > 200.0 {
            a.ground = now;
            game::load_ground(r.pos);
        }
        orient(e, r.rot, false);
        game::push(e, air::held_up(here, r.pos, r.vel, dt));
        true
    }

    pub fn goes_on(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, r: &Ride) {
        let ours = !r.yours && i32::from(r.seat) == DRIVER && self.along.with && self.along.put.is_some_and(|t| now - t < RESTS_MS);
        let sits = |e: &Entity| mine.is_some_and(|m| m.0 == *e && m.1 != DRIVER) && game::alive(*e) && game::model(*e) == r.model;
        if ours && let Some(e) = self.entity().filter(sits) && !self.brings(now, me, mine, e, r) {
            drive_from(e, r.pos, r.rot, r.vel, game::position(me), Some((&mut self.wheels.steering, now)));
        }
    }

    pub fn alone(&mut self) {
        self.got_out = true;
        self.along = Along::default();
        self.as_it_is();
    }

    pub fn along(&self, e: Entity) -> bool {
        self.along.with && self.entity() == Some(e)
    }

    fn wrecked_here(&mut self, now: f64, e: Entity) -> bool {
        if !self.whole || !air::flies(e) || !game::dead(e) || in_use(e) {
            self.wreck = None;
            return false;
        }
        if now - *self.wreck.get_or_insert(now) < 1500.0 || self.again.0 >= 3 || self.again.1.is_some_and(|t| now - t < 15_000.0) {
            return false;
        }
        (self.wreck, self.again) = (None, (self.again.0 + 1, Some(now)));
        crate::arms::told("aircraft", &format!("{:016X} is a wreck only here, making it again", game::model(e)));
        true
    }

    fn leave(&mut self) {
        (self.id, self.since, self.along, self.borrowed) = (0, None, Along::default(), None);
        let unseen = self.repaint.stop();
        let was = std::mem::take(&mut self.wheels).give_up();
        if unseen { self.repaint.throw(was) } else { self.left.extend(was.filter(|_| self.ours)) }
    }

    pub fn has_left(&mut self, e: Entity) {
        if !self.left.contains(&e) {
            self.left.push(e);
        }
    }

    pub fn left_here(&mut self, e: Entity) -> bool {
        let before = self.left.len();
        self.left.retain(|l| *l != e);
        self.left.len() < before
    }

    fn give_up(&mut self, now: f64, gone: bool) {
        if gone || self.wheels.busy() && now - self.wheels.called > 1000.0 {
            self.leave();
        }
    }

    fn number(&mut self, id: u16) {
        if sides::owner_of(id).is_none() {
            self.id = id;
        }
    }

    pub fn tidy(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, gone: bool, bin: &mut Bin) {
        self.give_up(now, gone);
        self.look_behind_the_veil(now, mine);
        self.repaint.empty(bin);
        let here = game::position(me);
        self.riders.retain(|r| now - r.2 < shared::RIDES_MS);
        let riders = &self.riders;
        let mut extra = self.left.len().saturating_sub(3);
        self.left.retain(|e| {
            let keep = mine.is_some_and(|m| m.0 == *e) || in_use(*e) || gone && self.others_have.contains(e) && game::alive(*e) || riders.iter().any(|r| r.1 == *e)
                || (!gone && extra == 0 || gone && self.used_here.contains(e)) && game::alive(*e) && distance(game::position(*e), here) < TOGETHER;
            if !keep {
                extra = extra.saturating_sub(1);
                bin.add(*e, true);
            }
            keep
        });
    }
}

#[derive(Default)]
pub struct Sender {
    ids: HashMap<Entity, Known>,
    next: u16,
    pub me: Id,
    turn: [usize; sides::PLAYERS],
    hearers: sides::Hearers,
    pub sent: usize,
    pub moving: usize,
    pub police_only: bool,
    pub skip_police: bool,
    pub used: Vec<Entity>,
    pub only_used: bool,
    faces: theirs::Faces,
    unread: bool,
}

struct Known {
    id: u16,
    pos: [f32; 3],
    vel: [f32; 3],
    at: f64,
    sent: u8,
    told: f64,
    empty: theirs::Empty,
    preset: crate::presets::Known,
}

impl Sender {
    pub fn police(mut self) -> Self {
        self.police_only = true;
        self
    }

    pub fn find(&self, id: u16) -> Option<Entity> {
        self.ids.iter().find(|(_, k)| k.id == id).map(|(e, _)| *e)
    }

    pub fn shown(&self) -> impl Iterator<Item = (u16, Entity)> + '_ {
        self.ids.iter().filter(|(_, k)| k.sent != 0).map(|(e, k)| (k.id, *e))
    }

    pub fn id_of(&self, e: Entity) -> u16 {
        self.ids.get(&e).map_or(0, |k| k.id)
    }

    /// The number the others know it by, of the street's or of the police's: that under which it was told last.
    pub fn number_of(&self, police: &Sender, e: Entity) -> u16 {
        let told = |s: &Sender| s.ids.get(&e).map_or(f64::MIN, |k| k.told);
        (if told(police) > told(self) { police } else { self }).id_of(e)
    }

    pub fn look(&mut self, now: f64, me: [f32; 3], friends: &[Listener], not: &[Entity], people: &[Entity]) -> Vec<(Id, Vec<Traffic>)> {
        let me_id = self.me;
        self.ids.retain(|_, k| sides::is_from(k.id, me_id));
        let group: Vec<[f32; 3]> = friends.iter().filter(|f| f.beside).map(|f| f.at).chain([me]).collect();
        let nearest = |all: &[[f32; 3]], p: [f32; 3]| all.iter().map(|q| distance(p, *q)).fold(f32::INFINITY, f32::min);
        let friends: Vec<Listener> = friends.iter().copied().filter(|f| usize::from(f.id) < sides::PLAYERS && (f.beside || nearest(&group, f.at) < SHARE_FAR)).collect();
        if friends.is_empty() {
            return Vec::new();
        }
        let apart: Vec<[f32; 3]> = friends.iter().filter(|f| !f.beside).map(|f| f.at).collect();
        if self.hearers.news(now, &friends) {
            self.ids.values_mut().for_each(|k| k.preset.say_again());
        }
        self.unread = true;
        let mut all: Vec<(Entity, u16, [f32; 3], f32, f32, bool, bool)> = Vec::new();
        for e in game::vehicles() {
            let pos = places::position(e);
            let used = self.used.contains(&e);
            if self.only_used && !used {
                continue;
            }
            let patrols = self.police_only && air::flown_by_police(e);
            if if used { game::train_model(game::model(e)) } else { stays_put(e) && !patrols } {
                continue;
            }
            let shown = self.ids.get(&e).is_some_and(|k| k.sent != 0);
            let far = nearest(&group, pos);
            let reach = if used || patrols { AROUND_USED } else { AROUND };
            let near = |f: f32| f <= if shown { reach + 30.0 } else { reach };
            if !near(if used { far.min(nearest(&apart, pos)) } else { far }) || game::hangs_on_a_vehicle(e)
                || !used && !patrols && !on_my_side(far, nearest(&apart, pos), shown)
            {
                continue;
            }
            if !self.ids.contains_key(&e) {
                let ids = &self.ids;
                let id = sides::next_number(self.me, &mut self.next, |n| sides::of_police(n) != self.police_only || ids.values().any(|k| k.id == n));
                self.ids.insert(e, Known { id, pos, vel: [0.0; 3], at: now, sent: 0, told: f64::MIN, empty: Default::default(), preset: Default::default() });
            }
            let k = self.ids.get_mut(&e).expect("just put there");
            let dt = ((now - k.at) / 1000.0) as f32;
            if dt > 0.01 {
                k.vel = std::array::from_fn(|i| (pos[i] - k.pos[i]) / dt);
            }
            (k.pos, k.at) = (pos, now);
            let cop = || patrols || police_car(now, e, pos);
            let wanted = || if self.police_only { cop() } else { !self.skip_police || !cop() };
            if !not.contains(&e) && wanted() {
                if used {
                    k.empty.not_ours();
                }
                all.push((e, k.id, pos, distance(pos, me), reach, used, patrols || distance(k.vel, [0.0; 3]) > 0.5));
            } else {
                k.empty.not_ours();
                k.sent = 0;
            }
        }
        self.ids.retain(|_, k| now - k.at < 5000.0);
        self.ids.values_mut().filter(|k| k.at != now).for_each(|k| k.sent = 0);
        let mut lists: Vec<(Id, Vec<Entity>)> = Vec::new();
        let mut sent: HashMap<Entity, u8> = HashMap::new();
        for f in &friends {
            let bit = sides::Hearers::mask(f.id);
            let (mut moving, mut standing) = (Vec::new(), Vec::new());
            for (e, id, pos, to_me, reach, used, goes) in &all {
                let (to_them, shown) = (distance(*pos, f.at), self.ids[e].sent & bit != 0);
                if f.beside && to_me.min(to_them) > if shown { reach + 30.0 } else { *reach } {
                    continue;
                }
                (if *goes { &mut moving } else { &mut standing }).push((if *used { 0.0 } else { rank(to_them, shown) }, *id, *e));
            }
            let near = share(&mut moving, &mut standing, &mut self.turn[usize::from(f.id)]);
            moving.iter().chain(&standing).for_each(|c| *sent.entry(c.2).or_default() |= bit);
            lists.push((f.id, near));
        }
        for (e, ..) in &all {
            let k = self.ids.get_mut(e).expect("just seen");
            k.sent = sent.get(e).copied().unwrap_or(0);
            if k.sent != 0 {
                k.told = now;
            }
        }
        (self.sent, self.moving) = (sent.len(), all.iter().filter(|c| c.6 && sent.contains_key(&c.0)).count());
        let mut cars: HashMap<Entity, Car> = HashMap::new();
        let mut car = |e: Entity| cars.entry(e).or_insert_with(|| {
            let k = self.ids.get_mut(&e).expect("just seen");
            let driver = theirs::driver(now, k.id, e, &mut k.empty, &mut self.faces, people, distance(k.pos, me), k.vel);
            Car { id: k.id, model: game::model(e), driver, pos: k.pos, rot: game::rotation(e), vel: k.vel }
        }).clone();
        lists.into_iter().map(|(id, near)| (id, packets(near.into_iter().map(&mut car).collect(), now))).collect()
    }

    #[cfg(test)]
    fn tell_one(&mut self, now: f64, me: [f32; 3], friend: [f32; 3], beside: bool, not: &[Entity], people: &[Entity]) -> Vec<Traffic> {
        self.look(now, me, &[Listener { id: 1, at: friend, beside }], not, people).pop().map(|t| t.1).unwrap_or_default()
    }

    pub fn presets_in_turn(&mut self, now: f64, whose: u8) -> Option<Vec<u8>> {
        if !self.unread || !turns::may(Job::Presets) {
            return None;
        }
        self.unread = false;
        self.presets(now, whose)
    }

    pub fn presets(&mut self, now: f64, whose: u8) -> Option<Vec<u8>> {
        crate::presets::read(now, self.ids.iter_mut().filter(|(_, k)| k.sent != 0).map(|(e, k)| (*e, &mut k.preset)));
        crate::presets::tell(now, whose, self.ids.values_mut().filter(|k| k.sent != 0).map(|k| (k.id, &mut k.preset)))
    }
}

const PATROL_MS: f64 = 60_000.0;
const MOST_PATROL: usize = 64;
const OFFICER_NEAR: f32 = 12.0;

/// This game's police cars. With only those that have an officer at the wheel, each vanished from the other
/// game as soon as the officers got out of it (FasterMP #715 found the same).
#[derive(Default)]
struct Patrol {
    cars: HashMap<Entity, f64>,
    officers: Vec<[f32; 3]>,
    looked: Option<f64>,
}

impl Patrol {
    fn counts(&mut self, now: f64, e: Entity, driven: bool, siren: bool, near: impl FnOnce() -> bool) -> bool {
        let known = self.cars.get(&e).is_some_and(|t| now - t < PATROL_MS);
        if !(driven || if known { siren || near() } else { siren && near() }) {
            return known;
        }
        if self.cars.len() >= MOST_PATROL && !self.cars.contains_key(&e) {
            self.cars.retain(|_, t| now - *t < PATROL_MS);
            if self.cars.len() >= MOST_PATROL
                && let Some(old) = self.cars.iter().min_by(|a, b| a.1.total_cmp(b.1)).map(|c| *c.0)
            {
                self.cars.remove(&old);
            }
        }
        self.cars.insert(e, now);
        true
    }
}

fn police_car(now: f64, e: Entity, pos: [f32; 3]) -> bool {
    static PATROL: std::sync::LazyLock<std::sync::Mutex<Patrol>> = std::sync::LazyLock::new(Default::default);
    let mut p = PATROL.lock().unwrap_or_else(|e| e.into_inner());
    if p.looked.is_none_or(|at| now - at >= 1000.0) {
        p.looked = Some(now);
        p.officers = game::peds().into_iter().filter(|o| game::police(*o) && !game::in_vehicle(*o) && !game::dead(*o)).take(MOST_PATROL).map(game::position).collect();
    }
    let driven = game::in_seat(e, DRIVER).is_some_and(game::police);
    let near = p.officers.iter().any(|o| distance(*o, pos) < OFFICER_NEAR);
    p.counts(now, e, driven, !driven && game::siren(e), || near)
}

fn packets(cars: Vec<Car>, now: f64) -> Vec<Traffic> {
    if cars.is_empty() {
        return vec![Traffic { time: now as u32, cars }];
    }
    cars.chunks(MOST_CARS).zip(now as u32..).map(|(c, time)| Traffic { time, cars: c.to_vec() }).collect()
}

fn rank(far: f32, sent: bool) -> f32 {
    far * if sent { 0.6 } else { 1.0 }
}

const ROOM: usize = 2 * MOST_CARS;
const MOST_MOVING: usize = 48;
const MOST_STANDING: usize = 60;
const MOST_SHOWN: usize = 76;

fn share<E: Copy>(moving: &mut Vec<(f32, u16, E)>, standing: &mut Vec<(f32, u16, E)>, turn: &mut usize) -> Vec<E> {
    for list in [&mut *moving, &mut *standing] {
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    moving.truncate(MOST_MOVING);
    standing.truncate(MOST_STANDING.min(MOST_SHOWN - moving.len()));
    standing.sort_by_key(|s| s.1);
    let room = (ROOM - moving.len()).min(standing.len());
    let from = *turn;
    *turn = if standing.is_empty() { 0 } else { (from + room) % standing.len() };
    moving.iter().map(|m| m.2).chain((0..room).map(|i| standing[(from + i) % standing.len()].2)).collect()
}

struct Shown {
    car: Car,
    from: Id,
    stamp: u32,
    /// When it was told, by the even beat of its sender, and what had changed since the time before.
    came: f64,
    change: Change,
    correction: [f32; 3],
    heard: f64,
    since: f64,
    wheels: Wheels,
    driver: Option<Entity>,
    making: Option<Creating>,
    making_for: Wait,
    driver_retry: f64,
    seen: bool,
    sit_at: Option<f64>,
    sat: u32,
    twin: Option<(Entity, [f32; 3])>,
    beside: Option<Entity>,
    rests: Option<Rests>,
    /// The player here was at its wheel.
    drove: bool,
    pilot: crate::drivers::Copy,
    /// The driver `run` found still there in this frame, so `look_at_drivers` right after it needn't ask again:
    /// nothing in between deletes anybody (the bin does that later).
    driver_here: Option<Entity>,
}

#[derive(Clone, Copy)]
struct Rests {
    until: f64,
    pos: [f32; 3],
    rot: [f32; 3],
}
const REST_LOOK_MS: f64 = 100.0;
const REST_FAR: f32 = 30.0;

impl Rests {
    fn on(&self, now: f64, car: &Car, player: [f32; 3]) -> bool {
        now < self.until && distance(car.vel, [0.0; 3]) < 0.2 && distance(car.pos, self.pos) < 0.05
            && (0..3).all(|i| crate::motion::wrap(car.rot[i] - self.rot[i]).abs() < 0.02) && distance(player, car.pos) > REST_FAR
    }
}

#[derive(Default)]
pub struct Own {
    pub keep_police: bool,
    away: HashSet<Entity>,
    left: Vec<Entity>,
    round: usize,
    looked_at: f64,
    next_at: f64,
    since: Option<f64>,
    removed: u32,
    put: Every,
    back: Every,
    cleared: Every,
    asked: Every,
    held: Vec<(Entity, f64)>,
    pairs: Vec<(Entity, Entity)>,
    wheel: HashMap<Entity, AtWheel>,
}

#[derive(Default)]
struct AtWheel {
    sat: f64,
    stood: Option<f64>,
}

impl AtWheel {
    fn driven(&mut self, now: f64, speed: f32) {
        self.sat = now;
        self.stood = if speed < STANDS { self.stood.or(Some(now)) } else { None };
    }

    fn leaving(&self, now: f64, driven: bool) -> bool {
        now - if driven { self.stood.unwrap_or(f64::MIN) } else { self.sat } < OUT_MS as f64
    }
}

const ASK_MS: f64 = 50.0;
const KEPT_MS: f64 = 1000.0;
const CLEARED_MS: f64 = 10_000.0;
const HOLD_AROUND: f32 = 30.0;

#[derive(Clone, Copy, Default)]
struct Around {
    boarding: bool,
    leaving: bool,
    drifts: bool,
    hangs: bool,
}

/// What holds on to it, if anything. Hidden or removed then, the game looked for someone's seat in what was
/// left of it a frame or two later, and crashed (FasterMP #838 and #876, GPL-3.0-or-later).
fn held_by(a: Around) -> Option<&'static str> {
    match a {
        Around { boarding: true, .. } => Some("someone near is getting into a car"),
        Around { leaving: true, .. } => Some("its driver may be getting out"),
        Around { drifts: true, .. } => Some("it moves with nobody in it"),
        Around { hangs: true, .. } => Some("something hangs on it, or it on something"),
        _ => None,
    }
}

pub fn any_near(at: [f32; 3], reach: f32) -> bool {
    places::look();
    !places::near(&[at], reach).is_empty()
}

fn people_near(pos: [f32; 3]) -> Vec<Entity> {
    places::people_near(pos, HOLD_AROUND)
}

fn trailer(e: Entity) -> Result<Option<Entity>, ()> {
    let pos = game::position(e);
    let mut on = places::cars_near(pos, HOLD_AROUND).into_iter().filter(|v| *v != e && game::hangs_on(*v, e));
    match (on.next(), on.next()) {
        (one, None) => Ok(one),
        _ => Err(()),
    }
}

fn around(e: Entity, leaving: bool, with: Option<Entity>) -> Around {
    let pos = game::position(e);
    let people = people_near(pos);
    let seated: Vec<Entity> = game::everyone_in(e);
    Around {
        boarding: people.iter().any(|p| game::boarding(*p)),
        leaving,
        drifts: seated.is_empty() && game::speed(e) >= STANDS,
        hangs: game::hangs(e) && !with.is_some_and(|w| game::hangs_on(e, w)) || people.iter().any(|p| !seated.contains(p) && game::hangs_on(*p, e) && !game::in_vehicle(*p))
            || places::cars_near(pos, HOLD_AROUND).into_iter().any(|v| v != e && Some(v) != with && game::hangs_on(v, e)),
    }
}

const OWN_AROUND: f32 = 200.0;
const KNOWN_MS: f64 = 3000.0;

const AWAY_MS: f64 = 100.0;
const CLEAR_MS: f64 = 250.0;
const BACK_MS: f64 = 50.0;

#[derive(Default)]
pub struct Every(f64);

impl Every {
    pub fn may(&mut self, now: f64, ms: f64) -> bool {
        let yes = now >= self.0;
        if yes {
            self.0 = now + ms;
        }
        yes
    }

    fn due(&self, now: f64) -> bool {
        now >= self.0
    }
}

fn share_of(all: usize, ms: f64) -> usize {
    ((all as f64 * ms / 80.0).ceil() as usize).clamp(1, 48)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fate {
    Stays,
    Goes,
    AsIs,
}

fn fate(far: f32, driven: bool, story: bool, host_has: bool, known: bool, cover: f32) -> Fate {
    if far > OWN_AROUND {
        Fate::AsIs
    } else if story {
        Fate::Stays
    } else if driven {
        Fate::Goes
    } else if host_has {
        Fate::Stays
    } else if known && far < cover {
        Fate::Goes
    } else {
        Fate::AsIs
    }
}

impl Own {
    pub fn run(&mut self, now: f64, sides: &Sides, fleet: &Fleet, ours: impl Fn(Entity) -> bool) {
        let zones = sides.zones(|id| fleet.active_from(id, now));
        if zones.is_empty() {
            self.left.clear();
            self.wheel.clear();
            self.since = None;
            let some: Vec<Entity> = self.away.iter().copied().take(6).collect();
            for e in some {
                self.bring_back_gently(now, e);
            }
            return;
        }
        let known = now - *self.since.get_or_insert(now) > KNOWN_MS;
        if self.left.is_empty() {
            if now < self.next_at {
                return;
            }
            self.next_at = now + 100.0;
            self.left = game::vehicles();
            self.round = self.left.len();
            let left: HashSet<&Entity> = self.left.iter().collect();
            self.away.retain(|e| left.contains(e));
            self.wheel.retain(|e, _| left.contains(e));
            self.pairs.retain(|(a, b)| left.contains(a) && left.contains(b));
        }
        let covers: Vec<f32> = zones.iter().map(|z| fleet.cover(z.0, z.1)).collect();
        for _ in 0..share_of(self.round, now - std::mem::replace(&mut self.looked_at, now)) {
            let Some(e) = self.left.pop() else { return };
            if ours(e) || in_use(e) {
                self.bring_back(e);
                continue;
            }
            let pos = places::position(e);
            let (far, cover) = zones.iter().zip(&covers).map(|(z, c)| (distance(pos, z.1), *c)).min_by(|a, b| a.0.total_cmp(&b.0)).expect("one at least");
            if far > OWN_AROUND {
                continue;
            }
            if stays_put(e) {
                self.bring_back_gently(now, e);
                continue;
            }
            if sides.is_mine(pos, true) {
                self.bring_back_gently(now, e);
                continue;
            }
            let driven = game::in_seat(e, DRIVER).is_some_and(|d| !ours(d));
            if self.keep_police && police_car(now, e, pos) {
                self.bring_back(e);
                continue;
            }
            if driven {
                let speed = if self.away.contains(&e) { f32::INFINITY } else { game::speed(e) };
                self.wheel.entry(e).or_default().driven(now, speed);
            }
            let may_too = |t: Entity| !ours(t) && !in_use(t) && !game::in_story(t) && !sides.is_mine(game::position(t), true);
            match fate(far, driven, game::in_story(e), !driven && fleet.stands_for(e, pos), known, cover) {
                Fate::Goes if HIDE.load(Relaxed) == 0 => {}
                Fate::Goes if !self.away.contains(&e) => {
                    if self.put.due(now) && self.may_ask(now, e) && ready(e) && let Some(with) = self.may_go(now, e, driven, may_too) && self.put.may(now, AWAY_MS) {
                        if let Some(t) = with {
                            self.pairs.push((e, t));
                        }
                        for e in with.into_iter().chain([e]) {
                            self.away.insert(e);
                            game::put_away(e, true);
                        }
                        crate::arms::told("own car put away", &format!("{far:.0} m, driven {driven}, {} away", self.away.len()));
                    }
                }
                Fate::Goes => {
                    game::unseen(e);
                    if CLEAR.load(Relaxed) != 0 && self.cleared.due(now) && self.may_ask(now, e) && ready(e) && self.may_go(now, e, driven, |_| false).is_some() && self.cleared.may(now, CLEAR_MS) {
                        self.held.push((e, now + CLEARED_MS));
                        game::clear(pos, 1.0);
                        self.removed += 1;
                    }
                }
                Fate::Stays => self.bring_back_gently(now, e),
                Fate::AsIs => {
                    if self.away.contains(&e) {
                        game::unseen(e);
                    }
                }
            }
        }
    }

    #[cfg(feature = "dev")]
    pub fn census(&self, here: [f32; 3], fleet: &Fleet, ours: impl Fn(Entity) -> bool) -> String {
        let (mut driven, mut extra, mut same, mut story, mut put) = (0, 0, 0, 0, 0);
        let (mut all, mut over) = (0, 0);
        let copies: Vec<[f32; 3]> = fleet.copies().map(|c| game::position(c.1)).collect();
        for e in game::vehicles() {
            all += 1;
            let pos = game::position(e);
            if ours(e) || distance(pos, here) > 150.0 {
                continue;
            }
            let put_away = self.away.contains(&e);
            match () {
                () if put_away => put += 1,
                () if game::in_story(e) => story += 1,
                () if game::in_seat(e, DRIVER).is_some() => driven += 1,
                () if fleet.stands_for(e, pos) => same += 1,
                () => extra += 1,
            }
            over += usize::from(!put_away && copies.iter().any(|c| distance(*c, pos) < 2.5));
        }
        format!("own near: driven {driven} extra {extra} same {same} story {story} hidden {put} overlapping {over}, removed {}, cover {:.0}, vehicles {all}, copies {}", self.removed, fleet.cover(crate::link::HOST_ID, here), copies.len())
    }

    pub fn hide(&mut self, now: f64, e: Entity) {
        if !in_use(e) && !self.away.contains(&e) && !game::train_model(game::model(e)) && self.put.due(now) && self.may_ask(now, e) && ready(e) && self.may_go(now, e, false, |_| false).is_some() && self.put.may(now, AWAY_MS) {
            self.away.insert(e);
            game::put_away(e, true);
        }
    }

    fn may_ask(&self, now: f64, e: Entity) -> bool {
        self.asked.due(now) && !self.held.iter().any(|h| h.0 == e && now < h.1) && turns::may(Job::Own)
    }

    fn may_go(&mut self, now: f64, e: Entity, driven: bool, too: impl Fn(Entity) -> bool) -> Option<Option<Entity>> {
        self.held.retain(|h| now < h.1);
        if self.held.iter().any(|h| h.0 == e) || !self.asked.may(now, ASK_MS) || !game::alive(e) {
            return None;
        }
        let leaving = self.wheel.get(&e).is_some_and(|w| w.leaving(now, driven));
        let with = trailer(e).ok().flatten().filter(|t| too(*t) && !self.away.contains(t) && ready(*t));
        let mut a = around(e, leaving, with);
        a.drifts &= !self.away.contains(&e);
        let why = held_by(a).or_else(|| with.and_then(|t| held_by(Around { drifts: false, ..around(t, false, Some(e)) })));
        let Some(why) = why else { return Some(with) };
        crate::arms::told("own car left alone for now", why);
        self.held.push((e, now + KEPT_MS));
        None
    }

    fn bring_back_gently(&mut self, now: f64, e: Entity) {
        let all_ready = |s: &Self| ready(e) && s.pairs.iter().filter(|p| p.0 == e || p.1 == e).all(|p| ready(p.0) && ready(p.1));
        if self.away.contains(&e) && (!game::alive(e) || all_ready(self) && self.back.may(now, BACK_MS)) {
            self.bring_back(e);
        }
    }

    fn bring_back(&mut self, e: Entity) {
        for e in paired(&mut self.pairs, e) {
            if self.away.remove(&e) && game::alive(e) {
                game::put_away(e, false);
            }
        }
    }

    pub fn away(&self) -> &HashSet<Entity> {
        &self.away
    }
}

fn paired(pairs: &mut Vec<(Entity, Entity)>, e: Entity) -> Vec<Entity> {
    match pairs.iter().position(|p| p.0 == e || p.1 == e).map(|i| pairs.swap_remove(i)) {
        Some((a, b)) => vec![a, b],
        None => vec![e],
    }
}

fn squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

type Nearby = (Entity, [f32; 3]);

fn scan(vehicles: impl Iterator<Item = Nearby>, spot: [f32; 3], moving: Option<[f32; 3]>) -> Vec<Nearby> {
    vehicles.filter(|&(_, p)| squared(p, spot) < SAME_SPOT * SAME_SPOT || moving.is_some_and(|at| squared(p, at) < 64.0)).collect()
}
const SCAN_REACH: f32 = 8.1;

// ReVIved-MP nearest_free, adapted to vehicle handles (GPL-3.0-or-later).
// Test expensive ownership and seat predicates only for a potential winner.
fn nearest_eligible(all: &[Nearby], at: [f32; 3], mut eligible: impl FnMut(Entity) -> bool) -> Option<(Entity, f32)> {
    let mut limit = 64.0;
    let mut best = None;
    for &(e, p) in all {
        let d = squared(p, at);
        if d < limit && eligible(e) {
            best = Some(e);
            limit = d;
        }
    }
    best.map(|e| (e, limit.sqrt()))
}

fn takeable(e: Entity, model: u64, me: Entity) -> bool {
    game::model(e) == model && !BORN.did(e) && !game::train_model(model) && !game::in_story(e)
        && !game::everyone_in(e).into_iter().any(|p| p == me || game::is_player(p))
        && !in_use(e) && !game::dead(e) && ready(e) && !game::collided(e) && !crate::damage::loose(e)
        && game::in_seat(e, DRIVER).is_none_or(game::steady)
        && held_by(Around { drifts: false, ..around(e, false, None) }).is_none()
}

fn choose(room: bool, wanting: &[&Shown], ahead: [f32; 3], takes: impl Fn(&Shown) -> bool) -> Option<u16> {
    let nearer = |a: &&Shown, b: &&Shown| distance(a.car.pos, ahead).total_cmp(&distance(b.car.pos, ahead));
    let all = || wanting.iter().copied();
    let next = if room { all().min_by(nearer) } else {
        all().filter(|s| s.wheels.entity.is_some()).min_by(nearer)
            .or_else(|| all().filter(|s| takes(s)).min_by(nearer))
            .or_else(|| all().min_by(|a, b| a.wheels.retry_at.total_cmp(&b.wheels.retry_at).then(nearer(a, b))))
    };
    next.map(|s| s.car.id)
}

fn empty(e: Entity) -> bool {
    game::everyone_in(e).is_empty()
}

/// A boat with nobody in it: each game keeps its own. Its place fills again as soon as it is empty (seen by
/// FasterMP), so they were taken away and made over and over. And whatever flies without a player, parked or not:
/// each needs a pilot who does nothing, held up in the air from one message to the next, and its fall when the line
/// breaks. One a player gets into is theirs, and is shown.
fn moored(e: Entity) -> bool {
    air::flies(e) || game::floats(e) && empty(e)
}

fn stays_put(e: Entity) -> bool {
    game::train_model(game::model(e)) || moored(e)
}

fn vacant(all: &[Nearby], at: [f32; 3], mut reserved: impl FnMut(Entity) -> bool) -> Vec<(Entity, u64, [f32; 3])> {
    all.iter().copied().filter(|&(e, p)| squared(p, at) < SAME_SPOT * SAME_SPOT
        && !reserved(e) && empty(e) && !game::in_story(e))
        .map(|(e, p)| (e, game::model(e), p)).collect()
}

fn standing(at: [f32; 3]) -> Vec<(Entity, u64, [f32; 3])> {
    places::look();
    let nearby = scan(places::near(&[at], SCAN_REACH).into_iter(), at, None);
    vacant(&nearby, at, |_| false)
}

const SAME_SPOT: f32 = 4.0;

fn twin(cars: Vec<(Entity, u64, [f32; 3])>, model: u64, at: [f32; 3]) -> Option<Entity> {
    let near = cars.into_iter().filter(|c| c.1 == model && distance(c.2, at) < SAME_SPOT);
    near.min_by(|a, b| distance(a.2, at).total_cmp(&distance(b.2, at))).map(|c| c.0)
}

#[derive(Clone, Copy, Default)]
struct Source {
    time: u32,
    received: u8,
    heard: f64,
    beat: Beat,
}

#[derive(Default)]
pub struct Fleet {
    cars: HashMap<u16, Shown>,
    sources: [Source; sides::PLAYERS],
    recovered: u32,
    ignored: u32,
    next_at: f64,
    apart_at: f64,
    pace: Pace,
    kept_free: u32,
    pub police: bool,
    pub leaves: u32,
    letting: Every,
    pub presets: Heard,
    pub gone: Vec<Entity>,
    pub not: HashSet<Entity>,
    pub pulled: Vec<Entity>,
    pub quiet: bool,
    pub silent: u8,
    /// What the player here did to drivers, for those who have the real ones, and to whom how much in all.
    pub harm: crate::people::Reports,
    dealt: HashMap<u16, (u16, f64)>,
    /// Whose driver is dead over there, and when that was last said.
    dead_there: HashMap<u16, f64>,
}

const DEALT_MS: f64 = 600_000.0;

impl Fleet {
    pub fn hear_dead(&mut self, from: Id, all: &[u16], now: f64) {
        let cars = &self.cars;
        self.dead_there.retain(|id, _| all.contains(id) || cars.get(id).is_some_and(|s| s.from != from));
        for id in all {
            if self.cars.get(id).is_some_and(|s| s.from == from) {
                self.dead_there.insert(*id, now);
            }
        }
    }

    fn look_at_drivers(&mut self, now: f64, bin: &mut Bin) {
        for s in self.cars.values_mut() {
            let here = s.driver_here.take();
            let Some(d) = s.driver.filter(|d| s.seen && (here == Some(*d) || game::alive(*d))) else { continue };
            match s.pilot.look(now, d, self.dead_there.get(&s.car.id).copied().unwrap_or(f64::MIN)) {
                crate::drivers::Now::Same => {}
                crate::drivers::Now::Harmed { lost, dead } => {
                    self.harm.add(s.from, crate::people::Hit { id: s.car.id, lost, dead });
                    self.dealt.retain(|_, t| now - t.1 < DEALT_MS);
                    self.dealt.insert(s.car.id, (lost, now));
                }
                // Nobody is taken out of a car that rolls (bin.rs): until it stands the dead one stays at the wheel,
                // and another one would have no seat.
                crate::drivers::Now::Replace if s.wheels.entity.is_some_and(|e| game::in_seat(e, DRIVER) == Some(d) && game::speed(e) > STANDS) => {}
                crate::drivers::Now::Replace => {
                    bin.add(d, false);
                    (s.driver, s.seen, s.sit_at, s.driver_retry) = (None, false, None, now + 500.0);
                    s.pilot.anew();
                }
            }
        }
    }

    pub fn slept(&mut self, ms: f64) {
        self.sources.iter_mut().for_each(|s| s.heard += ms);
        self.cars.values_mut().for_each(|s| (s.heard, s.came) = (s.heard + ms, s.came + ms));
    }

    pub fn also(&mut self, from: Id, t: Traffic, now: f64) {
        self.keep(from, t, now);
    }

    #[cfg(test)]
    pub fn hear(&mut self, t: Traffic, now: f64) {
        self.hear_from(crate::link::HOST_ID, t, now);
    }

    /// A new line to player `id`: what was dealt to their drivers counts from nothing again, as it does there.
    pub fn new_player(&mut self, id: Id, same: bool) {
        self.dealt.retain(|n, _| !sides::is_from(*n, id));
        self.cars.values_mut().filter(|s| s.from == id).for_each(|s| s.pilot.forgiven());
        self.harm.forget(id, same);
    }

    pub fn hear_from(&mut self, from: Id, t: Traffic, now: f64) {
        let Some(s) = self.sources.get_mut(usize::from(from)) else { return };
        let restart = s.received == 0 || s.time.saturating_sub(t.time) >= 5000;
        if restart {
            self.cars.values_mut().filter(|c| c.from == from).for_each(|c| c.heard = f64::MIN);
            s.received = 1;
        } else if t.time > s.time {
            s.received = if t.time - s.time == 1 { 3 } else { 1 };
        } else if s.time - t.time == 1 && s.received == 1 && now - s.heard <= 250.0 {
            s.received = 3;
            self.recovered = self.recovered.saturating_add(1);
        } else {
            self.ignored = self.ignored.saturating_add(1);
            return;
        }
        if restart || t.time > s.time {
            (s.time, s.heard) = (t.time, now);
        }
        self.keep(from, t, now);
    }

    fn keep(&mut self, from: Id, t: Traffic, now: f64) {
        let came = self.sources.get_mut(usize::from(from)).map_or(now, |s| s.beat.came(t.time, now));
        for car in t.cars {
            let room = self.cars.len() < MOST_KNOWN;
            match self.cars.get_mut(&car.id) {
                Some(s) if s.from == from && s.car.model == car.model && (s.heard == f64::MIN || t.time > s.stamp) => {
                    let prior = s.due(now);
                    let goes_on = now - s.heard <= 500.0 && distance(car.vel, [0.0; 3]) > 0.5 && distance(s.car.vel, [0.0; 3]) > 0.5
                        && (0..3).map(|i| s.car.vel[i] * car.vel[i]).sum::<f32>() > 0.0;
                    s.change.told((s.car.vel, s.car.rot[2]), (car.vel, car.rot[2]), t.time.saturating_sub(s.stamp) as f32 / 1000.0);
                    (s.car, s.heard, s.stamp, s.came, s.correction) = (car, now, t.time, came, [0.0; 3]);
                    // Told of again: it is theirs, for as long as the player here doesn't drive it.
                    s.drove = false;
                    let fresh = s.due(now);
                    if goes_on && (0.03..4.0).contains(&distance(prior, fresh)) {
                        s.correction = std::array::from_fn(|i| prior[i] - fresh[i]);
                    }
                }
                Some(_) => {}
                None if !room => {}
                None => {
                    let car_id = car.id;
                    let shown = Shown { car, from, correction: [0.0; 3], stamp: t.time, came, change: Change::default(), heard: now, since: now, wheels: Wheels::default(), driver: None, making: None, making_for: Wait::default(), driver_retry: 0.0, seen: false, sit_at: None, sat: 0, twin: None, beside: None, rests: None, drove: false, driver_here: None,
                        pilot: crate::drivers::Copy::after(self.dealt.get(&car_id).filter(|t| now - t.1 < DEALT_MS).map_or(0, |t| t.0)) };
                    self.cars.insert(shown.car.id, shown);
                }
            }
        }
    }

    pub fn stop(&mut self) {
        self.sources = [Source { heard: f64::MIN, ..Source::default() }; sides::PLAYERS];
        self.pace = Pace::default();
        self.cars.values_mut().for_each(|s| s.heard = f64::MIN);
    }

    pub fn stop_from(&mut self, from: Id) {
        if let Some(s) = self.sources.get_mut(usize::from(from)).filter(|s| s.received != 0) {
            *s = Source { heard: f64::MIN, ..Source::default() };
            self.cars.values_mut().filter(|c| c.from == from).for_each(|c| c.heard = f64::MIN);
        }
    }

    fn stands_for(&self, e: Entity, pos: [f32; 3]) -> bool {
        let model = game::model(e);
        let same = self.cars.values().find(|s| s.wheels.entity.is_none() && s.car.model == model && distance(s.car.pos, pos) < SAME_SPOT && distance(s.car.vel, [0.0; 3]) < 0.5);
        same.is_some_and(|s| !faces_otherwise(game::rotation(e), s.car.rot) && crate::presets::alike(e, model, self.presets.of(s.car.id, model)))
    }

    fn cover(&self, from: Id, here: [f32; 3]) -> f32 {
        let all = || self.cars.values().filter(|s| s.from == from);
        let standing = all().filter(|s| distance(s.car.vel, [0.0; 3]) < 0.5).map(|s| distance(s.car.pos, here));
        covered(standing.collect(), all().count())
    }

    #[cfg(test)]
    fn active(&self, now: f64) -> bool {
        (0..sides::PLAYERS as Id).any(|id| self.active_from(id, now))
    }
    pub fn active_from(&self, from: Id, now: f64) -> bool {
        self.sources.get(usize::from(from)).is_some_and(|s| s.received != 0 && now - s.heard < FORGET_MS)
    }

    pub fn id_of(&self, e: Entity) -> u16 {
        self.cars.iter().find(|(_, s)| s.wheels.entity == Some(e)).map_or(0, |(id, _)| *id)
    }

    pub fn busy(&self) -> bool {
        self.cars.values().filter(|s| s.making()).count() >= AT_A_TIME.load(Relaxed) as usize
    }

    pub fn has(&self, e: Entity) -> bool {
        self.cars.values().any(|s| s.wheels.entity == Some(e) || s.driver == Some(e))
    }

    pub fn copies(&self) -> impl Iterator<Item = (u16, Entity)> + '_ {
        self.cars.iter().filter_map(|(id, s)| Some((*id, s.wheels.entity?)))
    }

    pub fn copied(&self) -> impl Iterator<Item = Copied> + '_ {
        self.cars.iter().filter_map(|(key, s)| Some(Copied { key: *key, car: s.wheels.entity?, stands: distance(s.car.vel, [0.0; 3]) < 0.5, used: s.car.driver != 0 }))
    }

    pub fn here(&self) -> Vec<(u16, Entity)> {
        self.cars.iter().filter_map(|(id, s)| Some((*id, s.wheels.entity.or(s.twin.map(|t| t.0))?))).collect()
    }

    pub fn drivers(&self) -> Vec<Entity> {
        self.cars.values().filter_map(|s| s.driver).collect()
    }

    pub fn making(&self, id: u16) -> bool {
        self.cars.get(&id).is_some_and(|s| s.wheels.busy())
    }

    pub fn take(&mut self, id: u16, bin: &mut Bin) -> Option<Entity> {
        let e = self.cars.get(&id).filter(|s| s.making.is_none())?.wheels.entity?;
        self.cars.remove(&id)?.driver.into_iter().for_each(|d| bin.add(d, false));
        Some(e)
    }

    pub fn has_number(&self, id: u16) -> bool {
        self.cars.get(&id).is_some_and(|s| s.wheels.entity.is_some())
    }

    pub fn model_of(&self, id: u16) -> Option<u64> {
        self.cars.get(&id).map(|s| s.car.model)
    }

    pub fn trade(&mut self, now: f64, other: &mut Fleet) {
        const FRESH_MS: f64 = 200.0;
        const OVER_MS: f64 = 500.0;
        const REACH: f32 = 30.0;
        for s in self.cars.values_mut().filter(|s| s.wheels.entity.is_none() && !s.wheels.busy() && s.making.is_none() && s.driver.is_none() && now - s.heard < FRESH_MS) {
            let off = |o: &Shown| {
                let by = ((now - o.heard) / 1000.0) as f32;
                distance(std::array::from_fn(|i| o.car.pos[i] + o.car.vel[i] * by), s.car.pos)
            };
            let old = other.cars.iter().filter(|(_, o)| o.from == s.from && o.car.model == s.car.model && o.making.is_none() && o.wheels.entity.is_some_and(game::alive))
                .map(|(id, o)| (off(o), *id)).filter(|o| o.0 < REACH).min_by(|a, b| a.0.total_cmp(&b.0))
                .filter(|o| other.cars.get(&o.1).is_some_and(|c| now - c.heard > OVER_MS && !c.wheels.entity.is_some_and(in_use)));
            if let Some(o) = old.and_then(|o| other.cars.remove(&o.1)) {
                (s.wheels, s.driver, s.seen, s.sit_at, s.twin) = (o.wheels, o.driver, o.seen, o.sit_at, None);
            }
        }
    }

    fn give(&mut self, id: u16, e: Entity) -> bool {
        let Some(s) = self.cars.get_mut(&id).filter(|s| s.wheels.entity.is_none() && !s.wheels.busy()) else { return false };
        s.wheels = Wheels { entity: Some(e), model: game::model(e), made_at: 1.0, ..Wheels::default() };
        true
    }

    fn give_alike(&mut self, e: Entity) -> bool {
        if in_use(e) || self.cars.values().all(|s| s.wheels.entity.is_some()) || !game::alive(e) {
            return false;
        }
        let (model, pos) = (game::model(e), game::position(e));
        let id = self.cars.values().filter(|s| s.wheels.entity.is_none() && s.car.model == model && distance(s.car.pos, pos) < 8.0).map(|s| s.car.id).next();
        id.is_some_and(|id| self.give(id, e))
    }

    pub fn gaps(&self, now: f64) -> Vec<(bool, f32)> {
        let there = self.cars.values().filter_map(|s| s.wheels.entity.map(|e| (e, s)));
        there.map(|(e, s)| (distance(s.car.vel, [0.0; 3]) > 0.5, distance(places::lately(e), s.due(now)))).collect()
    }

    #[cfg(feature = "dev")]
    pub fn on_all(&self, name: &'static str, args: &[u64]) {
        for e in self.cars.values().filter(|s| distance(s.car.vel, [0.0; 3]) > 0.5).filter_map(|s| s.wheels.entity) {
            game::call(name, &[&[e.lo, e.hi], args].concat());
        }
    }

    #[cfg(feature = "dev")]
    pub fn each(&self, now: f64, me: [f32; 3]) {
        let all = self.cars.values().filter_map(|s| s.wheels.entity.filter(|e| game::alive(*e)).map(|e| (e, s)));
        let health = |e: Entity, n| f32::from_bits(game::call(n, &[e.lo, e.hi])[0] as u32);
        let hurt: Vec<String> = self.copies().map(|c| format!("{:.0}/{:.0}", health(c.1, "GET_VEHICLE_ENGINE_HEALTH"), health(c.1, "GET_VEHICLE_BODY_HEALTH"))).collect();
        game::note(&format!("hurt copies {}", hurt.join(" ")));
        for (e, s) in all.filter(|(_, s)| distance(s.car.vel, [0.0; 3]) > 0.5) {
            let (at, due) = (game::position(e), s.due(now));
            let has = f32::from_bits(game::call("GET_ENTITY_SPEED", &[e.lo, e.hi])[0] as u32);
            let speed = distance(s.car.vel, [0.0; 3]);
            let along: f32 = (0..3).map(|i| (due[i] - at[i]) * s.car.vel[i] / speed).sum();
            let sees = |n| game::exists(n) && game::call(n, &[e.lo, e.hi])[0] as u8 != 0;
            game::note(&format!("gap {:.0} m away off {:.2} behind {along:.2} up {:.2} speed {speed:.1} has {:.1} static {} ground {} driver {} model {:016X} {}", distance(at, me), distance(at, due), due[2] - at[2],
                has, sees("IS_ENTITY_STATIC"), sees("HAS_COLLISION_LOADED_AROUND_ENTITY"), s.driver.is_some(), s.car.model, crate::dev::insides(e)));
        }
    }

    pub fn line(&self) -> String {
        let n = |f: &dyn Fn(&Shown) -> bool| self.cars.values().filter(|s| f(s)).count();
        let goes = |s: &Shown| distance(s.car.vel, [0.0; 3]) > 0.5;
        format!("kept free {}  reordered {} duplicates/late {}  moving {} of {}  parked made {} same {} of {}  being made {}  stuck {}  refused {}  went {}  taken {}  handed over: let go {} taken over {}", self.kept_free, self.recovered, self.ignored, n(&|s| goes(s) && s.wheels.entity.is_some()), n(&goes),
            n(&|s| !goes(s) && s.wheels.entity.is_some()), n(&|s| !goes(s) && s.wheels.entity.is_none() && s.twin.is_some()), n(&|s| !goes(s)),
            n(&|s| s.making()), late().len(), REFUSED.load(Relaxed), WENT.load(Relaxed), TAKEN.load(Relaxed), LET_GO.load(Relaxed), ADOPTED.load(Relaxed))
    }

    pub fn count(&self) -> (usize, usize) {
        (self.cars.values().filter(|s| s.wheels.entity.is_some()).count(), self.cars.len())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run(&mut self, now: f64, me: Entity, ahead: [f32; 3], mine: Option<Entity>, held: &[u16], wait: bool, most: u32, away: &HashSet<Entity>, bin: &mut Bin, sides: Option<&Sides>) {
        // With no car shown nothing below looks at where the player is.
        let here = if self.cars.is_empty() { [0.0; 3] } else { game::position(me) };
        watch(me);
        let letting = &mut self.letting;
        self.cars.retain(|_, s| {
            let riding = mine.is_some() && s.wheels.entity == mine || s.wheels.entity.is_some_and(|e| self.pulled.contains(&e) && game::alive(e));
            if let Some(e) = s.wheels.entity.filter(|_| riding) {
                s.wheels.steering = Default::default();
                s.drove = s.drove || mine == Some(e) && game::in_seat(e, DRIVER) == Some(me);
                (s.correction, s.change, s.came) = ([0.0; 3], Change::default(), now);
                (s.heard, s.car.pos, s.car.rot, s.car.vel) = (now, game::position(e), game::rotation(e), [0.0; 3]);
            }
            let moving = distance(s.car.vel, [0.0; 3]) > 0.5;
            let quiet = self.quiet && s.from == crate::link::HOST_ID || self.silent & sides::Hearers::mask(s.from) != 0;
            let apart = sides.is_some_and(|z| z.is_mine(s.car.pos, true));
            let forget = if quiet && !moving { QUIET_MS } else if apart && moving { LET_GO_MS } else { FORGET_MS };
            if now - s.heard < forget || riding || s.wheels.entity.is_some_and(in_use) || s.wheels.busy() || s.making.is_some() {
                return true;
            }
            // The other game no longer has it, near enough to be seen: it drives on as this game's own,
            // not taken away and made again (as ReVIved-MP hands cars over, 2026-12-20). One that was this game's
            // before it was shown as theirs always does: it can't be deleted here, and stood in the road for minutes.
            let taken = s.wheels.entity.is_some() && s.wheels.made_at == 0.0;
            if let (Some(e), Some(d)) = (s.wheels.entity, s.driver)
                && (moving && apart || taken) && !s.pilot.dead()
                && game::alive(e)
                && game::in_seat(e, DRIVER) == Some(d)
                && distance(game::position(e), here) < 220.0
            {
                if !ready(e) || !letting.may(now, AWAY_MS) {
                    return true;
                }
                bin.let_go(e, d, distance(s.car.vel, [0.0; 3]));
                return false;
            }
            // The player here drove it to where the other game has no more of it: it stays there as this game's own.
            if let Some(e) = s.wheels.entity.filter(|e| s.drove && !moving && game::alive(*e) && !game::dead(*e)) {
                // Whoever was pulled out of it goes with the other game.
                s.driver.take().into_iter().for_each(|d| bin.add(d, false));
                bin.stays(e);
                return false;
            }
            s.driver.into_iter().for_each(|d| bin.add(d, false));
            s.wheels.entity.into_iter().for_each(|e| {
                WENT.fetch_add(1, Relaxed);
                if taken { bin.stays(e) } else { bin.add(e, true) }
            });
            false
        });
        let mut next = None;
        let paced = !self.pace.may(now);
        if paced && !wait && !self.busy() && now >= self.next_at {
            self.pace.held += 1;
            if self.pace.held.is_power_of_two() {
                game::note(&format!("traffic: held back by the pace {} times, {} in the last 5 s", self.pace.held, self.pace.most(now)));
            }
            self.next_at = now + 100.0;
        }
        if !paced && !wait && !self.busy() && now >= self.next_at {
            // Once for all that wait, not for each.
            let looked = std::cell::LazyCell::new(places::look);
            let wanting: Vec<&Shown> = self.cars.values().filter(|s| !held.contains(&s.car.id) && !s.making() && s.wants(now) && (s.wheels.entity.is_some() || made() < most)
                && now - s.heard < FORGET_MS && (s.wheels.entity.is_some() || distance(s.car.pos, ahead) < MAKE_FAR && born_at(here, ahead, s.due(now), s.velocity(now), || *std::cell::LazyCell::force(&looked)).is_some() && self.presets.ready(s.car.id, s.car.model, s.since, now))).collect();
            let used = std::cell::LazyCell::new(|| {
                std::cell::LazyCell::force(&looked);
                mine.into_iter().chain(self.not.iter().copied()).chain(self.cars.values().filter_map(|s| s.wheels.entity.or(s.twin.map(|t| t.0)))).collect::<HashSet<Entity>>()
            });
            let own = |at: [f32; 3]| -> Vec<Nearby> {
                if !crate::world::script_room() { return Vec::new() }
                let used = &*used;
                places::near(&[at], SCAN_REACH).into_iter().filter(|n| !used.contains(&n.0)).collect()
            };
            next = choose(self.room(bin), &wanting, ahead, |s| distance(s.car.vel, [0.0; 3]) > 0.5
                && nearest_eligible(&own(s.due(now)), s.due(now), |e| takeable(e, s.car.model, me) && crate::presets::alike(e, s.car.model, self.presets.of(s.car.id, s.car.model))).is_some());
            self.next_at = now + f64::from(PAUSE_MS.load(Relaxed));
        }
        let candidate = next.and_then(|id| self.cars.get(&id)).filter(|s| s.wheels.entity.is_none());
        let moving = candidate.filter(|s| distance(s.car.vel, [0.0; 3]) > 0.5).map(|s| s.due(now));
        let nearby = candidate.map(|s| {
            places::look();
            scan(places::near(&[s.car.pos, moving.unwrap_or(s.car.pos)], SCAN_REACH).into_iter(), s.car.pos, moving)
        }).unwrap_or_default();
        let used: HashSet<Entity> = if nearby.is_empty() { HashSet::new() } else {
            mine.into_iter().chain(self.not.iter().copied()).chain(self.cars.iter().filter(|(id, _)| Some(**id) != next)
                .filter_map(|(_, s)| s.wheels.entity.or(s.twin.map(|t| t.0)))).collect()
        };
        if let Some(at) = moving {
            let s = self.cars.get_mut(&next.expect("chosen")).expect("there");
            let want = self.presets.of(s.car.id, s.car.model);
            let found = nearest_eligible(&nearby, at, |e| {
                !used.contains(&e) && takeable(e, s.car.model, me) && crate::presets::alike(e, s.car.model, want)
            });
            if let Some((e, off)) = found.filter(|_| crate::world::script_room()) {
                let d = game::in_seat(e, DRIVER);
                game::hold(e, d);
                if away.contains(&e) {
                    game::put_away(e, false);
                }
                (s.wheels, s.drove) = (Wheels { entity: Some(e), model: s.car.model, ..Wheels::default() }, false);
                // The game took the car before this one away, and its driver waited for another.
                s.driver.take().into_iter().for_each(|old| bin.add(old, false));
                (s.driver, s.seen, s.sit_at) = (d, d.is_some(), None);
                s.pilot.anew();
                ADOPTED.fetch_add(1, Relaxed);
                game::note(&format!("traffic: took over this game's own {:016X} as car {}, {off:.1} m from where it is", s.car.model, s.car.id));
                next = None;
            }
        }
        if let Some(s) = next.and_then(|id| self.cars.get_mut(&id)).filter(|s| s.wheels.entity.is_none())
            && nearby.iter().any(|(e, p)| !away.contains(e) && squared(*p, s.car.pos) < 9.0)
        {
            s.wheels.retry_at = now + 500.0;
            let (cars, c) = (vacant(&nearby, s.car.pos, |e| used.contains(&e)), &s.car);
            s.twin = twin(cars.clone(), c.model, c.pos).filter(|e| !faces_otherwise(game::rotation(*e), c.rot) && crate::presets::alike(*e, c.model, self.presets.of(c.id, c.model))).map(|e| (e, c.pos));
            if s.twin.is_none() {
                self.gone.extend(cars.into_iter().filter(|c| distance(c.2, s.car.pos) < 3.0).map(|c| c.0));
            }
            next = None;
        }
        if let Some(s) = next.and_then(|id| self.cars.get_mut(&id))
            && let Some((e, spot)) = s.twin.take_if(|t| distance(t.1, s.car.pos) > SAME_SPOT)
            && game::alive(e)
            && distance(game::position(e), spot) < 1.0
        {
            if !used.contains(&e) && empty(e) && !game::in_story(e) {
                self.gone.push(e);
            }
        }
        if APART.load(Relaxed) != 0 && now >= self.apart_at && turns::may(Job::Apart) {
            self.apart_at = now + 250.0;
            self.keep_apart();
        }
        if next.and_then(|id| self.cars.get(&id)).is_some_and(|s| s.wheels.entity.is_none()) {
            if self.room(bin) {
                self.pace.begin(now);
            } else {
                self.kept_free += 1;
                if self.kept_free.is_power_of_two() {
                    game::note(&format!("traffic: a car not made, time {}, to keep room for players' cars", self.kept_free));
                }
                if let Some(s) = next.take().and_then(|id| self.cars.get_mut(&id)) {
                    s.wheels.retry_at = now + 1000.0;
                }
                self.next_at = now + 250.0;
            }
        }
        let player_pos = here;
        if let Some(s) = next.and_then(|id| self.cars.get_mut(&id)) {
            s.wheels.preset = self.presets.of(s.car.id, s.car.model);
        }
        for s in self.cars.values_mut() {
            if s.car.driver == 0 {
                s.driver.take().into_iter().for_each(|d| bin.add(d, false));
            }
            let mine = s.wheels.entity.filter(|e| self.pulled.contains(e)).or(mine);
            s.run(now, me, player_pos, ahead, mine, next == Some(s.car.id));
        }
        self.look_at_drivers(now, bin);
        for s in self.cars.values_mut() {
            if let Some(e) = s.wheels.entity.filter(|e| Some(*e) != mine && air::flies(*e) && air::no_use(*e)) {
                s.driver.take().into_iter().for_each(|d| bin.add(d, false));
                bin.add(e, true);
                s.wheels = Wheels { retry_at: now + 2000.0, ..Wheels::default() };
                s.sit_at = None;
            }
        }
    }
}

impl Wheels {
    pub fn give_up(self) -> Option<Entity> {
        if let Some((c, _)) = self.making {
            late().push((c, std::time::Instant::now(), true));
        }
        self.entity
    }
}

impl Fleet {
    pub fn of_police() -> Fleet {
        Fleet { police: true, ..Fleet::default() }
    }

    fn room(&self, bin: &Bin) -> bool {
        let there = crate::world::script_cars().unwrap_or_else(|| (self.count().0 + bin.cars()) as u32);
        let overdue = late().iter().filter(|l| l.2).count() as u32;
        fits(there, COMING.load(Relaxed) + overdue, if self.police { FOR_POLICE } else { FOR_TRAFFIC - self.leaves.min(20) })
    }

    fn keep_apart(&mut self) {
        let mut all: Vec<_> = self.copies().map(|(id, e)| Neighbour {
            id, e, pos: places::lately(e), best: 400.0, other: None,
        }).collect();
        neighbours(&mut all);
        for car in all {
            let Some(s) = self.cars.get_mut(&car.id) else { continue };
            if let Some(o) = car.other.filter(|o| s.beside != Some(*o) && game::alive(car.e) && game::alive(*o)) {
                game::pass_through(car.e, o);
            }
            s.beside = car.other;
        }
    }
}

struct Neighbour {
    id: u16,
    e: Entity,
    pos: [f32; 3],
    best: f32,
    other: Option<Entity>,
}

fn neighbours(mut all: &mut [Neighbour]) {
    while let Some((a, tail)) = all.split_first_mut() {
        for b in tail.iter_mut() {
            if a.e == b.e { continue }
            let d = squared(a.pos, b.pos);
            if d < a.best { (a.best, a.other) = (d, Some(b.e)); }
            if d < b.best { (b.best, b.other) = (d, Some(a.e)); }
        }
        all = tail;
    }
}

fn covered(standing: Vec<f32>, all: usize) -> f32 {
    if standing.len() + 5 < MOST_STANDING && all + 5 < MOST_SHOWN { OWN_AROUND } else { standing.into_iter().fold(0.0, f32::max) - 3.0 }
}

impl Shown {
    fn due(&self, now: f64) -> [f32; 3] {
        // A guess that turned out wrong is made good over the next moments, not at once.
        let weight = (1.0 - ((now - self.heard) / 1000.0) as f32 * 6.0).clamp(0.0, 1.0);
        let moved = self.goes(now).0;
        std::array::from_fn(|i| self.car.pos[i] + moved[i] + self.correction[i] * weight)
    }

    /// How far it moved, how fast it goes and how far it turned since it was told.
    fn goes(&self, now: f64) -> ([f32; 3], [f32; 3], f32) {
        let on = ((now - self.came).clamp(-60.0, GOES_ON_MS) + crate::lag::of(self.from)).max(0.0) / 1000.0;
        self.change.after(self.car.vel, on as f32)
    }

    fn velocity(&self, now: f64) -> [f32; 3] {
        if now - self.heard >= GOES_ON_MS { [0.0; 3] } else { self.goes(now).1 }
    }

    fn faces(&self, now: f64) -> [f32; 3] {
        let [x, y, z] = self.car.rot;
        [x, y, if self.change == Change::default() { z } else { crate::motion::wrap(z + self.goes(now).2) }]
    }

    fn making(&self) -> bool {
        self.wheels.busy() || self.making.is_some()
    }

    fn wants(&self, now: f64) -> bool {
        match self.wheels.entity {
            None => now >= self.wheels.retry_at && !self.twin.is_some_and(|t| crate::damage::loose(t.0)),
            Some(e) => DRIVERS.load(Relaxed) != 0 && self.car.driver != 0 && !self.drove && self.driver.is_none() && now >= self.driver_retry
                && !(distance(self.car.vel, [0.0; 3]) < 0.5 && crate::paint::unfitted(e)),
        }
    }

    fn run(&mut self, now: f64, me: Entity, player_pos: [f32; 3], ahead: [f32; 3], mine: Option<Entity>, start: bool) {
        self.driver_here = None;
        let c = &self.car;
        let (pos, rot) = (self.due(now), self.faces(now));
        if let Some(m) = self.making.take() {
            match m.poll() {
                Created::Waiting if self.making_for.over(now) => {
                    too_late(m, c.driver);
                    self.driver_retry = now + 10_000.0;
                }
                Created::Waiting => self.making = Some(m),
                Created::Failed => self.driver_retry = now + 3000.0,
                Created::Done(d) => {
                    game::tame(d, me);
                    game::visible(d, false);
                    (self.driver, self.sit_at, self.seen) = (Some(d), Some(now + REST_MS), false);
                    self.pilot.anew();
                }
            }
        }
        if self.wheels.entity.is_some_and(|e| !game::alive(e)) {
            TAKEN.fetch_add(1, Relaxed);
            game::note(&format!("the game took car {:016X} away, {:.0} m from me", c.model, distance(pos, game::position(me))));
            (self.wheels, self.drove) = (Wheels { retry_at: now + 2000.0, ..Wheels::default() }, false);
            self.sit_at = self.driver.map(|_| now);
        }
        let Some(e) = self.wheels.entity else {
            if start || self.wheels.busy() {
                let at = if self.wheels.busy() { None } else { born_at(player_pos, ahead, pos, self.velocity(now), places::look) };
                self.wheels.make(now, c.model, at.unwrap_or(pos), c.rot[2]);
            }
            return;
        };
        if mine == Some(e) {
            return;
        }
        if !self.wheels.settled(now, e, pos, rot) || crate::paint::busy(e) {
            return;
        }
        if STEER.load(Relaxed) != 0 && (crate::damage::loose(e) || !self.rests.is_some_and(|r| r.on(now, c, player_pos))) {
            #[cfg(feature = "dev")]
            let before = (crate::dev::WATCH.load(Relaxed) != 0 && c.id % 5 == 0 && now - self.wheels.made_at < 5000.0).then(|| crate::dev::kind(e));
            // Its Wheels hold the model it was made or taken as (`give` reads it from the car itself).
            let rests = drive_as(e, Some(self.wheels.model), pos, rot, self.velocity(now), player_pos, Some((&mut self.wheels.steering, now)));
            self.rests = rests.then(|| Rests { until: now + REST_LOOK_MS - f64::from(c.id % 8) * 5.0, pos: c.pos, rot: c.rot });
            #[cfg(feature = "dev")]
            if let Some(k) = before {
                let act = match chase(game::position(e), pos, c.vel) { Push::Rest => "rest", Push::Jump => "jump", Push::Go(_) => "go" };
                game::note(&format!("trace {} {:.0} ms {k}>{} {act} off {:.1} speed {:.0}", c.id, now - self.wheels.made_at, crate::dev::kind(e), distance(game::position(e), pos), distance(c.vel, [0.0; 3])));
                crate::dev::changed(c.id, e, now - self.wheels.made_at);
            }
        }
        if self.driver.is_some_and(|d| !game::alive(d)) {
            (self.driver, self.driver_retry) = (None, now + 5000.0);
        }
        self.driver_here = self.driver;
        if let Some(d) = self.driver.filter(|d| self.sit_at.is_some_and(|at| now >= at) && !self.drove && !in_use(e) && game::steady(*d)) {
            self.sit_at = Some(now + 500.0);
            if game::in_seat(e, DRIVER) == Some(d) {
                (self.sit_at, self.sat) = (None, 0);
                if ground::two_wheels(e) {
                    game::holds_on(d, true);
                }
                game::visible(d, true);
                self.seen = true;
            } else if game::in_seat(e, DRIVER).is_none() {
                game::sit(d, e, DRIVER);
                self.sit_at = Some(now + 100.0 * f64::from(1u32 << self.sat.min(6)));
                self.sat += 1;
            }
        }
        // One who died there may slide off the seat, and lies where they fell.
        if let Some(d) = self.driver.filter(|_| self.seen && !self.pilot.dead())
            && game::in_seat(e, DRIVER) != Some(d)
        {
            game::visible(d, false);
            (self.seen, self.sit_at) = (false, Some(now));
        }
        if start && DRIVERS.load(Relaxed) != 0 && c.driver != 0 && self.driver.is_none() && self.making.is_none() {
            if !game::person_model(c.driver) {
                self.driver_retry = now + 60_000.0;
                return;
            }
            self.making_for = Wait::default();
            game::load_model(c.driver);
            self.driver_retry = now + 300.0;
            self.making = game::create_as(c.driver, [pos[0], pos[1], pos[2] + 2.5], 0.0, || None);
        }
    }
}

#[cfg(test)]
mod costs;
#[cfg(test)]
mod drive;
#[cfg(test)]
mod flights;
#[cfg(test)]
mod many;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_car_whose_parts_are_on_their_way_is_not_moved() {
        let e = Entity { lo: 920_001, hi: 1 };
        assert!(!left_alone(0.05, e) && left_alone(0.2, e));
        crate::paint::hold_back(e, crate::paint::LANDING, 60_000.0);
        assert!(left_alone(0.05, e));
        crate::paint::hold_back(e, crate::paint::LANDING, 0.0);
        assert!(!left_alone(0.05, e));
    }

    #[test]
    fn an_empty_car_is_sent_after_a_friend_once_there_is_room() {
        use crate::game::pretend::{self, Thing};
        let _game = pretend::start();
        let car = |x: f32| Thing { pos: [x, 0.0, 0.0], car: true, model: 5, ..Thing::default() };
        let (e, there) = (pretend::add(car(3.0)), pretend::add(car(900.5)));
        let goes = |ms: usize| (0..ms / 16).any(|_| {
            pretend::step(16.0);
            send(e, [900.0, 0.0, 0.0], [0.0; 3])
        });
        assert!(!goes(2000), "another one stands there");
        pretend::remove(there);
        assert!(goes(2000));
        assert!(distance(pretend::with(|w| w.all[&e].pos), [900.0, 0.0, 0.0]) < 1.0);
    }

    #[test]
    fn a_street_is_put_away_one_car_at_a_time() {
        let mut e = Every::default();
        let went: Vec<f64> = (0..300).map(|i| f64::from(i) * 16.0).flat_map(|t| [t; 50]).filter(|t| e.may(*t, AWAY_MS)).collect();
        assert!((40..=48).contains(&went.len()), "{}", went.len());
        assert!(went.windows(2).all(|w| w[1] - w[0] >= AWAY_MS));
    }

    #[test]
    fn a_car_still_being_made_is_given_up_with_the_connection_and_the_next_begins_anew() {
        const MODEL: u64 = 0xF872_5D4D_916C_3935;
        let ours = || late().iter().filter(|l| l.0.model() == MODEL && l.2).count();
        let being_made = || FriendCar {
            wheels: Wheels { model: MODEL, making: Some((Creating::waiting(MODEL), Coming::new())), called: 1000.0, ..Wheels::default() },
            id: 7,
            ..FriendCar::default()
        };
        let mut car = being_made();
        assert_eq!(car.held(), 7);
        car.give_up(1500.0, false);
        assert!(car.wheels.busy() && ours() == 0);
        car.give_up(1500.0, true);
        assert!(!car.wheels.busy() && car.held() == 0 && car.wheels.model == 0 && car.left.is_empty());
        car.give_up(1500.0, true);
        assert_eq!(ours(), 1);
        let mut car = being_made();
        car.give_up(3000.0, false);
        assert!(!car.wheels.busy() && ours() == 2);
        let mut car = being_made();
        car.leave();
        assert!(!car.wheels.busy() && ours() == 3);
        late().retain(|l| l.0.model() != MODEL);
    }

    #[test]
    fn a_car_they_left_and_get_into_again_is_theirs_once() {
        let car = |n| Entity { lo: n, hi: 0 };
        let mut f = FriendCar { left: vec![car(1), car(2)], ..FriendCar::default() };
        assert!(f.left_here(car(1)) && f.left == [car(2)]);
        assert!(!f.left_here(car(1)) && !f.left_here(car(3)) && f.left == [car(2)]);
    }

    #[test]
    fn waiting_counts_the_frames_that_ran() {
        let mut w = Wait::default();
        assert!(!w.over(500_000.0) && !w.over(560_000.0));
        let mut t = 560_000.0;
        while !w.over(t) {
            t += 16.0;
        }
        assert!((569_000.0..571_000.0).contains(&t), "{t}");
    }

    #[test]
    fn a_whole_street_comes_over_half_a_minute_and_driving_about_isnt_held_up() {
        let (mut p, mut made, mut t) = (Pace::default(), vec![], 0.0);
        while made.len() < 70 {
            if p.may(t) {
                p.begin(t);
                made.push(t);
            }
            t += 16.0;
        }
        assert!((25_000.0..31_000.0).contains(&t), "{t}");
        assert!(made.windows(PACE_CARS + 1).all(|w| w[PACE_CARS] - w[0] >= Pace::WINDOW_MS));
        let mut p = Pace::default();
        assert!((0..120).all(|i| {
            let t = f64::from(i) * 500.0;
            let ok = p.may(t);
            p.begin(t);
            ok
        }));
    }

    #[test]
    fn once_the_first_street_is_there_more_come_and_no_more_are_sent_than_can_be_made() {
        let (mut p, mut made) = (Pace::default(), Vec::new());
        for i in 0..5000 {
            let t = f64::from(i) * 16.0;
            if p.may(t) {
                p.begin(t);
                made.push(t);
            }
        }
        let within = |from: f64| made.iter().filter(|t| (from..from + Pace::WINDOW_MS).contains(*t)).count();
        assert_eq!((within(0.0), within(60_000.0)), (PACE_CARS, PACE_LATER));
        let many = |n: u16| (0..n).map(|i| (f32::from(i), i, i)).collect::<Vec<_>>();
        for (m, s) in [(0, 200), (20, 200), (48, 200), (200, 200), (10, 10)] {
            let (mut moving, mut standing, mut turn) = (many(m), many(s), 0);
            share(&mut moving, &mut standing, &mut turn);
            assert!(moving.len() + standing.len() <= MOST_SHOWN && moving.len() == usize::from(m).min(MOST_MOVING));
            assert!(standing.len() == usize::from(s).min(MOST_STANDING).min(MOST_SHOWN - moving.len()));
        }
    }

    #[test]
    fn a_car_is_in_use_while_getting_in_and_a_while_after() {
        let (a, b, now) = (Entity { lo: 1, hi: 1 }, Entity { lo: 2, hi: 1 }, std::time::Instant::now());
        assert!(uses(Some((a, now)), a) && !uses(Some((a, now)), b) && !uses(None, a));
        assert!(now.checked_sub(std::time::Duration::from_secs(5)).is_none_or(|then| !uses(Some((a, then)), a)));
    }

    #[test]
    fn traffic_leaves_room_for_the_cars_players_sit_in() {
        let (mut there, mut coming, mut most) = (6, Vec::new(), 0);
        for step in 0..2000 {
            coming.retain(|(at, comes)| {
                there += u32::from(step - at == 10 && *comes);
                step - at < 10
            });
            if fits(there, coming.len() as u32, FOR_TRAFFIC) {
                coming.push((step, step % 20 != 0));
            }
            most = most.max(there + coming.len() as u32);
            assert!((0..20).all(|n| fits(there + n, coming.len() as u32, MOST_SCRIPT_CARS)));
        }
        assert_eq!((there, most), (FOR_TRAFFIC, FOR_TRAFFIC));
        assert!(!fits(80, 0, FOR_TRAFFIC) && fits(79, 0, FOR_TRAFFIC) && !fits(100, 0, MOST_SCRIPT_CARS));
        assert!(!fits(u32::MAX, 5, MOST_SCRIPT_CARS));
    }

    #[test]
    fn without_room_drivers_and_cars_to_take_over_come_before_nearer_ones_that_cant_be_made() {
        let mut f = Fleet::default();
        let car = |id: u16| Car { id, model: 1, driver: 5, pos: [if id > 10 { 200.0 } else { f32::from(id) * 10.0 }, 0.0, 0.0], ..Car::default() };
        f.hear(Traffic { time: 1, cars: (1..=12).map(car).collect() }, 0.0);
        f.cars.get_mut(&11).unwrap().wheels.entity = Some(Entity { lo: 9, hi: 1 });
        let pick = |f: &Fleet, room, now: f64| {
            let wanting: Vec<&Shown> = f.cars.values().filter(|s| s.wants(now)).collect();
            choose(room, &wanting, [0.0; 3], |s| s.car.id == 12)
        };
        assert_eq!(pick(&f, true, 1.0), Some(1), "with room the nearest");
        assert_eq!(pick(&f, false, 1.0), Some(11));
        f.cars.get_mut(&11).unwrap().driver = Some(Entity { lo: 8, hi: 1 });
        assert_eq!(pick(&f, false, 1.0), Some(12));
        f.cars.get_mut(&12).unwrap().wheels.entity = Some(Entity { lo: 7, hi: 1 });
        f.cars.get_mut(&12).unwrap().driver = Some(Entity { lo: 6, hi: 1 });
        let mut asked = HashSet::new();
        for i in 0..20 {
            let now = 1.0 + f64::from(i) * 250.0;
            if let Some(id) = pick(&f, false, now) {
                asked.insert(id);
                f.cars.get_mut(&id).unwrap().wheels.retry_at = now + 1000.0;
            }
        }
        assert_eq!(asked, (1..=10).collect());
    }

    #[test]
    fn cars_never_heard_of_again_dont_stop_the_traffic() {
        assert!(room(Some(0), 200));
        assert!(!room(Some(60), 0));
        assert!(room(None, 5) && !room(None, 40));
    }

    #[test]
    fn own_cars_go_unless_the_host_has_them_too() {
        let f = |far, driven, story, host, known| fate(far, driven, story, host, known, 120.0);
        assert_eq!(f(50.0, true, false, false, false), Fate::Goes, "driven ones at once");
        assert_eq!(f(50.0, false, false, false, true), Fate::Goes, "parked in this save only");
        assert_eq!(f(50.0, false, false, true, true), Fate::Stays, "parked in both");
        assert_eq!(f(50.0, false, false, false, false), Fate::AsIs, "not known yet");
        assert_eq!(f(150.0, false, false, false, true), Fate::AsIs, "further than the host tells");
        assert_eq!(f(50.0, true, true, false, true), Fate::Stays, "the story's");
        assert_eq!(f(250.0, true, false, false, true), Fate::AsIs);
        assert_eq!(covered(vec![10.0, 90.0], 2), OWN_AROUND);
        assert_eq!(covered(vec![90.0; MOST_STANDING], MOST_STANDING), 87.0);
        assert_eq!(covered(vec![90.0; 30], MOST_SHOWN), 87.0, "moving ones took the room");
    }

    #[test]
    fn an_empty_street_is_still_said() {
        let one = packets(Vec::new(), 7.0);
        assert_eq!(one, [Traffic { time: 7, cars: Vec::new() }]);
        let back = crate::state::Message::decode(&crate::state::Message::Traffic(one[0].clone()).encode());
        assert_eq!(back, Some(crate::state::Message::Traffic(one[0].clone())));
        let many = packets(vec![Car::default(); MOST_CARS + 1], 7.0);
        assert_eq!((many.len(), many[1].time), (2, 8));
    }

    #[test]
    fn together_and_apart_dont_swap_back_and_forth() {
        assert!(together(false, 200.0) && !together(false, 260.0));
        assert!(together(true, 260.0) && !together(true, 300.0));
    }

    #[test]
    fn apart_each_shares_the_cars_on_its_side() {
        assert!(on_my_side(100.0, 150.0, false) && !on_my_side(150.0, 100.0, false));
        assert!(on_my_side(110.0, 100.0, true) && !on_my_side(120.0, 100.0, true));
    }

    #[test]
    fn a_copy_goes_through_the_one_nearest_to_it() {
        let e = |lo| Entity { lo, hi: 0 };
        let mut all = [0.0, 9.0, 4.0, 50.0, 70.0].into_iter().enumerate().map(|(i, x)| Neighbour {
            id: i as u16, e: e(i as u64), pos: [x, 0.0, 0.0], best: 400.0, other: None,
        }).collect::<Vec<_>>();
        neighbours(&mut all);
        assert!(all[0].other == Some(e(2)) && all[1].other == Some(e(2)));
        assert!(all[2].other == Some(e(0)));
        assert!(all[3].other.is_none() && all[4].other.is_none());
    }

    #[test]
    fn moving_cars_are_in_every_message_and_standing_ones_before_they_are_forgotten() {
        let list = |n: u16, from: u16| (from..from + n).map(|i| (f32::from(i), i, i)).collect::<Vec<_>>();
        for (goes, stands) in [(40, 60), (3, 60), (0, 10), (5, 0), (0, 0)] {
            let (mut turn, mut seen) = (3, HashMap::new());
            for message in 0..60 {
                let (mut m, mut s) = (list(goes, 0), list(stands, 100));
                let sent = share(&mut m, &mut s, &mut turn);
                assert!(sent.len() <= ROOM);
                assert!(m.iter().all(|c| sent.contains(&c.2)));
                assert_eq!(sent.iter().collect::<HashSet<_>>().len(), sent.len(), "none twice");
                sent.iter().for_each(|c| _ = seen.insert(*c, message));
                assert!(message < 10 || s.iter().all(|c| (message - seen[&c.2]) as f64 * 100.0 < FORGET_MS * 0.6));
            }
        }
        assert!(rank(50.0, true) < rank(48.0, false), "a shown one is not dropped for a tie");
    }

    #[test]
    fn a_car_taken_in_the_other_game_is_the_same_one_here_and_not_a_second() {
        let e = |n| Entity { lo: n, hi: 1 };
        let cars = || vec![(e(1), 7, [10.0, 0.0, 0.0]), (e(2), 7, [2.0, 0.0, 0.0]), (e(3), 7, [0.5, 0.0, 0.0]), (e(4), 8, [0.0; 3])];
        assert_eq!(twin(cars(), 7, [0.0; 3]), Some(e(3)));
        assert_eq!(twin(cars(), 8, [0.0; 3]), Some(e(4)));
        assert_eq!(twin(cars(), 9, [0.0; 3]), None, "another kind is another car");
        assert_eq!(twin(cars(), 7, [30.0, 0.0, 0.0]), None);
    }

    #[test]
    fn an_own_car_is_left_alone_while_anything_holds_on_to_it() {
        let free = Around::default();
        assert_eq!(held_by(free), None);
        for a in [Around { boarding: true, ..free }, Around { leaving: true, ..free }, Around { drifts: true, ..free }, Around { hangs: true, ..free }] {
            assert!(held_by(a).is_some());
        }
    }

    #[test]
    fn a_truck_and_its_trailer_come_back_together() {
        let e = |n| Entity { lo: n, hi: 1 };
        for first in [e(1), e(2)] {
            let mut pairs = vec![(e(1), e(2)), (e(3), e(4))];
            assert_eq!(paired(&mut pairs, first), [e(1), e(2)]);
            assert_eq!(paired(&mut pairs, first), [first], "only once");
            assert_eq!((paired(&mut pairs, e(9)), pairs.len()), (vec![e(9)], 1));
        }
    }

    #[test]
    fn whoever_stops_or_has_just_left_the_wheel_may_be_climbing_out() {
        let out = OUT_MS as f64;
        let mut w = AtWheel::default();
        w.driven(100_000.0, 12.0);
        assert!(!w.leaving(100_000.0, true));
        (0..60).for_each(|i| w.driven(101_000.0 + f64::from(i) * 100.0, 0.1));
        assert!(w.leaving(101_000.0 + out - 1.0, true) && !w.leaving(101_000.0 + out, true));
        w.driven(110_000.0, 5.0);
        assert!(!w.leaving(110_000.0, true));
        w.driven(111_000.0, 0.0);
        assert!(w.leaving(111_100.0, true));
        assert!(w.leaving(111_100.0, false) && !w.leaving(111_000.0 + out, false));
        w.driven(120_000.0, f32::NAN);
        assert!(!w.leaving(120_000.0, true));
    }

    #[test]
    fn asking_what_holds_on_to_cars_is_paced_and_asking_whether_one_is_due_takes_no_turn() {
        let mut e = Every::default();
        assert!(e.due(5.0) && e.due(5.0) && e.may(5.0, ASK_MS) && !e.due(5.0 + ASK_MS - 1.0) && e.due(5.0 + ASK_MS));
        assert!(KEPT_MS / ASK_MS >= 20.0);
    }

    #[test]
    fn a_police_car_stays_one_after_the_officers_get_out() {
        let (mut p, e, no) = (Patrol::default(), |n| Entity { lo: n, hi: 1 }, || false);
        assert!(!p.counts(0.0, e(1), false, false, || true), "a car officers happen to stand by");
        assert!(!p.counts(0.0, e(2), false, true, no), "an ambulance");
        assert!(p.counts(0.0, e(3), false, true, || true), "arrived before anyone looked");
        assert!(p.counts(1000.0, e(1), true, false, no));
        assert!(p.counts(1000.0 + PATROL_MS - 1.0, e(1), false, false, no));
        assert!(!p.counts(1000.0 + PATROL_MS, e(1), false, false, no), "left behind");
        for (siren, near) in [(true, false), (false, true)] {
            assert!(p.counts(200_000.0, e(1), true, false, no));
            assert!((1..100).all(|i| p.counts(200_000.0 + f64::from(i) * 5000.0, e(1), false, siren, || near)));
            assert!(p.counts(695_000.0 + PATROL_MS - 1.0, e(1), false, false, no));
            assert!(!p.counts(695_000.0 + PATROL_MS, e(1), false, false, no));
            p = Patrol::default();
        }
    }

    #[test]
    fn only_so_many_police_cars_are_kept_in_mind_and_the_oldest_goes_first() {
        let (mut p, e) = (Patrol::default(), |n| Entity { lo: n, hi: 1 });
        for n in 1..=MOST_PATROL as u64 + 10 {
            assert!(p.counts(n as f64, e(n), true, false, || false));
        }
        assert_eq!(p.cars.len(), MOST_PATROL);
        assert!(!p.cars.contains_key(&e(10)) && p.cars.contains_key(&e(11)));
    }

    #[test]
    fn hard_corrections_never_cross_the_local_player() {
        let me = [0.0; 3];
        let car = [40.0, 0.0, 0.0];
        assert!(nearby(me, car, [1.0, 0.0, 0.0]));
        assert!(nearby(me, car, [-40.0, 0.0, 0.0]));
        assert!(nearby(me, me, car));
        assert!(!nearby(me, car, car));
        assert!(!nearby(me, car, [40.0, 60.0, 0.0]));
    }

    #[test]
    fn nothing_is_made_where_the_player_drives_in_the_next_moment() {
        let here = [0.0; 3];
        let at = |speed: f32| [0.0, speed * 3.0, 0.0];
        assert!(in_the_way(here, at(60.0), [2.0, 40.0, 0.0]));
        assert!(in_the_way(here, at(20.0), [0.0, 15.0, 0.0]));
        assert!(!in_the_way(here, at(60.0), [0.0, 60.0, 0.0]));
        assert!(!in_the_way(here, at(60.0), [8.0, 20.0, 0.0]));
        assert!(!in_the_way(here, at(60.0), [0.0, -10.0, 0.0]));
        assert!(!in_the_way(here, at(3.0), [0.0, 2.0, 0.0]) && !in_the_way(here, here, here));
        assert!(!in_the_way(here, [f32::NAN; 3], here));
    }

    #[test]
    fn a_car_isnt_put_into_another_nor_in_the_middle_of_a_crash() {
        use game::pretend::{self, Thing};
        let _game = pretend::start();
        let add = |x: f32, hit| pretend::add(Thing { car: true, pos: [x, 0.0, 0.0], hit, ..Default::default() });
        let (a, crashing, _stands) = (add(0.0, 0.0), add(50.0, f64::MAX), add(100.0, 0.0));
        let next = || { pretend::step(300.0); game::FRAME.fetch_add(1, Relaxed); };
        assert!(may_put(a, [0.0; 3], [20.0, 0.0, 0.0], CONTACT));
        assert!(!may_put(a, [0.0; 3], [20.0, 0.0, 0.0], CONTACT), "asked again at once");
        next();
        assert!(!may_put(a, [0.0; 3], [97.0, 0.0, 0.0], CONTACT), "driving, into one that stands");
        next();
        assert!(may_put(a, [0.0; 3], [97.0, 0.0, 0.0], STANDING), "parked beside it");
        next();
        assert!(!may_put(a, [0.0; 3], [99.0, 0.0, 0.0], STANDING));
        assert!(!may_put(crashing, [50.0, 0.0, 0.0], [60.0, 0.0, 0.0], CONTACT));
    }

    #[test]
    fn two_cars_that_are_gone_arent_told_to_pass_through_each_other() {
        use game::pretend::{self, Thing};
        let _game = pretend::start();
        let mut f = Fleet::default();
        for id in [1u16, 2] {
            let e = pretend::add(Thing { car: true, pos: [f32::from(id), 0.0, 0.0], ..Default::default() });
            f.hear(Traffic { time: 1, cars: vec![Car { id, model: 5, ..Car::default() }] }, 0.0);
            f.sources[0].received = 0;
            f.cars.get_mut(&id).unwrap().wheels = Wheels { entity: Some(e), model: 5, ..Wheels::default() };
        }
        f.keep_apart();
        assert!(pretend::with(|w| w.calls.remove("SET_ENTITY_NO_COLLISION_ENTITY")).is_some());
        f.cars.values_mut().for_each(|s| s.beside = None);
        f.copies().map(|c| c.1).collect::<Vec<_>>().into_iter().for_each(pretend::remove);
        f.keep_apart();
        pretend::with(|w| assert!(!w.calls.contains_key("SET_ENTITY_NO_COLLISION_ENTITY") && w.odd.is_empty(), "{:?}", w.odd));
    }

    #[test]
    fn reversed_traffic_packets_keep_both_halves_and_reject_replays() {
        let mut f = Fleet::default();
        let cars = (1..=48).map(|id| Car { id, model: 1, vel: [20.0, 0.0, 0.0], ..Car::default() }).collect();
        let split = packets(cars, 100.0);
        for p in split.iter().rev() { f.hear(p.clone(), 1.0); }
        assert_eq!(f.cars.len(), 48);
        assert_eq!(f.recovered, 1);
        f.cars.remove(&1);
        f.hear(split[0].clone(), 5.0);
        assert!(!f.cars.contains_key(&1));
        let s = &f.cars[&2];
        assert_eq!(s.due(901.0), [8.0, 0.0, 0.0]);
        assert_eq!((s.velocity(901.0), s.velocity(390.0)), ([0.0; 3], [20.0, 0.0, 0.0]));
        assert_eq!(s.velocity(100.0), [20.0, 0.0, 0.0]);
        f.stop();
        assert!(!f.active(10.0));
        f.hear(split[0].clone(), 11.0);
        assert_eq!(f.cars[&2].heard, 11.0);
    }

    #[test]
    fn one_scan_keeps_both_centres_and_checks_only_possible_winners() {
        let mut reads = 0;
        let mut checks = 0;
        let spot = [100.0, 0.0, 0.0];
        let at = [2.0, 0.0, 0.0];
        let all = scan((1..=512).map(|lo| {
            reads += 1;
            (Entity { lo, hi: 1 }, [lo as f32, 0.0, 0.0])
        }), spot, Some(at));
        assert_eq!(reads, 512);
        assert_eq!(all.len(), 16);
        assert!(all.iter().any(|(_, p)| *p == spot));
        let best = nearest_eligible(&all, at, |e| {
            checks += 1;
            e.lo != 2 // nearest vehicle is reserved
        }).unwrap();
        assert_eq!((best.0.lo, best.1, checks), (1, 1.0, 2));
        assert!(nearest_eligible(&all, at, |_| false).is_none());
    }

    #[test]
    fn traffic_recovers_without_a_jump_and_stops_immediately() {
        let mut f = Fleet::default();
        let packet = |time, x, speed| Traffic { time, cars: vec![Car {
            id: 1, model: 1, pos: [x, 0.0, 0.0], vel: [speed, 0.0, 0.0], ..Car::default()
        }] };
        f.hear(packet(1, 0.0, 10.0), 0.0);
        f.hear(packet(301, 3.0, 10.0), 300.0);
        assert_eq!(f.cars[&1].due(300.0)[0], 3.0, "two police messages missed, and it is where it should be");
        f.hear(packet(801, 8.0, 10.0), 800.0);
        assert_eq!(f.cars[&1].due(800.0)[0], 7.0);
        assert!((f.cars[&1].due(850.0)[0] - 7.8).abs() < 0.001);
        assert!((f.cars[&1].due(900.0)[0] - 8.6).abs() < 0.001);
        assert!((f.cars[&1].due(970.0)[0] - 9.7).abs() < 0.001);
        f.hear(packet(901, 40.0, 10.0), 900.0);
        assert_eq!(f.cars[&1].due(900.0)[0], 40.0);
        f.hear(packet(951, 41.0, 0.0), 950.0);
        assert_eq!(f.cars[&1].due(950.0)[0], 41.0);
    }

    #[test]
    fn overtaken_sibling_cannot_rewind_the_same_car() {
        let mut f = Fleet::default();
        for time in [201, 200, 201, 199] {
            let car = Car { id: 9, model: 1, pos: [time as f32, 0.0, 0.0], ..Car::default() };
            f.hear(Traffic { time, cars: vec![car] }, 1.0);
        }
        assert_eq!(f.cars[&9].car.pos[0], 201.0);
    }

    #[test]
    fn late_messages_are_dropped_and_a_restarted_host_is_heard() {
        let t = |time, x| Traffic { time, cars: vec![Car { id: 3, model: 1, pos: [x, 0.0, 0.0], ..Car::default() }] };
        let mut f = Fleet::default();
        f.hear(t(20_000, 1.0), 0.0);
        f.hear(t(19_900, 9.0), 10.0);
        assert_eq!(f.cars[&3].car.pos[0], 1.0);
        f.hear(t(100, 2.0), 20.0);
        assert_eq!(f.cars[&3].car.pos[0], 2.0);
        assert!(f.active(1000.0) && !f.active(3000.0));
        assert_eq!(f.count(), (0, 1));
    }

    #[test]
    fn a_copys_wheels_turn_with_its_corner() {
        let left = steer(1.0, 8.0);
        assert!((0.4..0.5).contains(&left) && steer(-1.0, 8.0) == -left);
        assert_eq!(steer(1.0, -8.0), -left);
        assert_eq!((steer(0.0, 30.0), steer(2.0, 0.2), steer(9.0, 2.0)), (0.0, 0.0, 1.0));
    }

    #[test]
    fn a_frame_asks_where_the_player_is_and_what_they_ride_only_where_it_is_needed() {
        use crate::game::pretend::{self, Thing};
        let _game = pretend::start();
        let me = game::player().expect("a player");
        let none = HashSet::new();
        let run = |f: &mut Fleet, now: f64| f.run(now, me, [0.0; 3], None, &[], true, u32::MAX, &none, &mut Bin::default(), None);
        // With no car shown nothing looks at where the player is.
        let mut empty = Fleet::default();
        pretend::asked();
        run(&mut empty, 16.0);
        assert_eq!(pretend::often("GET_ENTITY_COORDS"), 0);
        // The car the player sits in is watched once a frame for the traffic, the police and the towed cars together,
        // and asked anew the next frame. Another test may begin a frame meanwhile, so it is tried a few times.
        let car = pretend::add(Thing { car: true, model: 5, ..Thing::default() });
        pretend::with(|w| w.all.get_mut(&car).unwrap().seats[0] = me);
        game::ONCE_ON.set(true);
        let once = (0..50).any(|_| {
            game::once_more(me);
            pretend::asked();
            (0..3).for_each(|_| run(&mut empty, 32.0));
            let first = pretend::often("GET_VEHICLE_PED_IS_USING");
            game::once_more(me);
            run(&mut empty, 48.0);
            (first, pretend::often("GET_VEHICLE_PED_IS_USING")) == (1, 2)
        });
        game::ONCE_ON.set(false);
        assert!(once);
    }

    #[test]
    fn a_driven_car_isnt_asked_its_model_nor_its_driver_twice_a_frame() {
        use crate::game::pretend::{self, Thing};
        let _game = pretend::start();
        let me = game::player().expect("a player");
        let none = HashSet::new();
        for model in [5, pretend::BOAT] {
            let (pos, vel) = ([60.0, 0.0, 0.0], [8.0, 0.0, 0.0]);
            let mut f = Fleet::default();
            f.hear(Traffic { time: 1, cars: vec![Car { id: 1, model, driver: 7, pos, vel, ..Car::default() }] }, 0.0);
            let e = pretend::add(Thing { pos, vel, car: true, model, ..Thing::default() });
            let d = pretend::add(Thing { pos, ..Thing::default() });
            pretend::with(|w| w.all.get_mut(&e).unwrap().seats[0] = d);
            let s = f.cars.get_mut(&1).unwrap();
            (s.wheels, s.driver, s.seen) = (Wheels { entity: Some(e), model, ..Wheels::default() }, Some(d), true);
            let mut asked = Vec::new();
            for _ in 0..20 {
                pretend::step(16.0);
                let now = pretend::time().unwrap().1;
                let s = f.cars.get_mut(&1).unwrap();
                (s.heard, s.car.pos) = (now, pretend::with(|w| w.all[&e].pos));
                f.sources[0].heard = now;
                pretend::asked();
                f.run(now, me, [0.0; 3], None, &[], true, u32::MAX, &none, &mut Bin::default(), None);
                asked.push((pretend::often("GET_ENTITY_MODEL"), pretend::often("DOES_ENTITY_EXIST")));
            }
            let s = &f.cars[&1];
            assert!(s.wheels.entity == Some(e) && s.driver == Some(d), "model {model}: still driven");
            // Once for the car and once for its driver, each frame; the model is the one it was shown as.
            assert!(asked[5..].iter().all(|a| *a == (0, 2)), "model {model}: {asked:?}");
        }
    }
}
