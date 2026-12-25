use std::collections::VecDeque;
use std::sync::atomic::Ordering::Relaxed;

use crate::game::{self, Entity, call, exists, f as float, unf, xy, yes};
use crate::motion::{Push, chase, distance, wrap};
use crate::state::{self, State};

mod known;
pub mod scenes;

pub const TAG: u8 = 6;
const SIZE: usize = 28;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Action {
    #[default]
    None,
    Crouch,
    Swim,
    Dive,
    Climb,
    Ladder,
    Cover,
    Aim,
    Melee,
    Fall,
    Ragdoll,
    SkyDive,
    Parachute,
    HandsUp,
    Phone,
    Scenario,
}

use Action as A;
const ALL: [Action; 16] = [A::None, A::Crouch, A::Swim, A::Dive, A::Climb, A::Ladder, A::Cover, A::Aim, A::Melee, A::Fall, A::Ragdoll,
    A::SkyDive, A::Parachute, A::HandsUp, A::Phone, A::Scenario];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moves {
    pub time: u32,
    pub action: Action,
    pub shots: u8,
    pub reloads: u8,
    pub weapon: u32,
    pub scenario: u32,
    pub aim: [f32; 3],
}

impl Moves {
    pub fn calm(&self) -> bool {
        matches!(self.action, Action::None | Action::Crouch | Action::Aim | Action::Swim | Action::Dive | Action::Phone)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(SIZE);
        b.push(TAG);
        b.extend(self.time.to_le_bytes());
        b.extend([self.action as u8, self.shots, self.reloads]);
        b.extend(weapon_sent(self.weapon).to_le_bytes());
        b.extend(self.scenario.to_le_bytes());
        self.aim.iter().for_each(|v| b.extend(v.to_le_bytes()));
        b
    }

    pub fn decode(b: &[u8]) -> Option<Moves> {
        let b: &[u8; SIZE] = b.try_into().ok()?;
        let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let aim = [16, 20, 24].map(|at| f32::from_bits(word(at)));
        if b[0] != TAG || !aim.iter().all(|v| v.abs() <= 60_000.0) {
            return None;
        }
        Some(Moves { time: word(1), action: *ALL.get(b[5] as usize)?, shots: b[6], reloads: b[7], weapon: weapon_or_none(word(8)), scenario: word(12), aim })
    }
}

#[derive(Default)]
pub struct Feed(VecDeque<Moves>);

impl Feed {
    pub fn add(&mut self, m: Moves) {
        if let Some(last) = self.0.back() {
            if u64::from(m.time) + 5000 < last.time.into() {
                self.0.clear();
            } else if m.time <= last.time {
                return;
            }
        }
        self.0.push_back(m);
        while self.0.len() > 40 {
            self.0.pop_front();
        }
    }

    pub fn at(&self, time: u32) -> Moves {
        let Some(m) = self.0.iter().rev().find(|m| m.time <= time).or(self.0.front()) else { return Moves::default() };
        if u64::from(m.time) + 1000 < time.into() { Moves { action: A::None, ..*m } } else { *m }
    }
}

pub(crate) const fn name(s: &str) -> u32 {
    let (b, mut h, mut i) = (s.as_bytes(), 0u32, 0);
    while i < b.len() {
        h = h.wrapping_add(b[i] as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

pub(crate) const UNARMED: u32 = 0x5595_784F;
const UNARMED_BEFORE: u32 = name("weapon_unarmed");

pub fn weapon_sent(w: u32) -> u32 {
    if w == 0 { UNARMED } else { w }
}

pub fn weapon_or_none(w: u32) -> u32 {
    if w == UNARMED || w == UNARMED_BEFORE { 0 } else { w }
}
const OVERHEAD: f32 = 5.0;
const NO_SCENARIO: u32 = 0x6C85_55B7;
const LOW: f32 = 1.25;
const MELEE_TASK: u64 = 0x89;

#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    ragdoll: bool,
    parachute: bool,
    sky: bool,
    ladder: bool,
    climb: bool,
    under: bool,
    swim: bool,
    fall: bool,
    aim: bool,
    cover: bool,
    hands: bool,
    scenario: bool,
    phone: bool,
    melee: bool,
    low: bool,
}

fn choose(s: &Seen) -> Action {
    [(s.ragdoll, A::Ragdoll), (s.parachute, A::Parachute), (s.sky, A::SkyDive), (s.ladder, A::Ladder), (s.climb, A::Climb),
        (s.under, A::Dive), (s.swim, A::Swim), (s.fall, A::Fall), (s.melee, A::Melee), (s.aim, A::Aim), (s.cover, A::Cover),
        (s.hands, A::HandsUp), (s.scenario, A::Scenario), (s.phone, A::Phone), (s.low, A::Crouch)]
        .into_iter().find(|(on, _)| *on).map_or(A::None, |(_, a)| a)
}

#[derive(Default)]
struct Shots {
    count: u8,
    at: f64,
    held: (u32, i32),
    early: i32,
    firing: bool,
}

impl Shots {
    fn see(&mut self, now: f64, weapon: u32, ammo: i32, firing: bool) {
        let (was, had) = std::mem::replace(&mut self.held, (weapon, ammo));
        if weapon != was || now - self.at > 500.0 {
            self.early = 0;
        }
        let gone = if weapon == was && ammo >= 0 { had - ammo } else { 0 };
        let mut new = 0;
        if (1..=8).contains(&gone) {
            new = (gone - self.early).max(0);
            self.early = (self.early - gone).max(0);
        } else if firing && weapon != 0 && (!self.firing || now - self.at > 120.0) {
            new = 1;
            self.early += 1;
        }
        self.firing = firing;
        if new > 0 {
            self.count = self.count.wrapping_add(new as u8);
            self.at = now;
        }
    }

    fn lately(&self, now: f64) -> bool {
        self.at > 0.0 && now - self.at < 1000.0
    }
}

fn lasts(since: &mut Option<f64>, on: bool, now: f64, ms: f64) -> bool {
    if !on {
        *since = None;
        return false;
    }
    now - *since.get_or_insert(now) >= ms
}

#[derive(Default)]
pub struct Reader {
    shots: Shots,
    reloads: u8,
    reloading: bool,
    low: Option<f64>,
    fall: Option<f64>,
    tall: Option<f32>,
    tasks: Vec<u16>,
    looked_at: f64,
    down: Option<f64>,
    cover: Option<f64>,
    spot: scenes::Probe,
    told: Action,
}

impl Reader {
    pub fn read(&mut self, me: Entity, now: f64) -> Moves {
        let weapon = held(me);
        let reloading = is("IS_PED_RELOADING", me);
        if reloading && !self.reloading {
            self.reloads = self.reloads.wrapping_add(1);
        }
        self.reloading = reloading;
        let same = Moves { time: now as u32, weapon, reloads: self.reloads, ..Moves::default() };
        if game::dead(me) {
            return Moves { shots: self.shots.count, ..same };
        }
        self.shots.see(now, weapon, ammo(me, weapon), is("IS_PED_SHOOTING", me));
        let same = Moves { shots: self.shots.count, aim: looking().unwrap_or([0.0; 3]), ..same };
        if game::in_vehicle(me) {
            let aim = weapon != 0 && (aiming() || is("IS_PED_DOING_DRIVEBY", me) || self.shots.lately(now));
            return Moves { action: if aim { A::Aim } else { A::None }, ..same };
        }
        let jumping = game::jumping(me);
        let scenario = if SHARE_SCENES.load(Relaxed) && exists("IS_PED_USING_SCENARIO_HASH") {
            let uses = |k: u32| yes(call("IS_PED_USING_SCENARIO_HASH", &[me.lo, me.hi, k.into()]));
            self.spot.step(now, game::in_scene(me), scenario(me), uses)
        } else {
            scenario(me)
        };
        self.tall = tall(me);
        let seen = Seen {
            ragdoll: lasts(&mut self.down, is("IS_PED_RAGDOLL", me), now, 100.0),
            parachute: chute(me),
            sky: is("IS_PED_IN_PARACHUTE_FREE_FALL", me),
            ladder: is("_IS_PED_CLIMBING_LADDER", me),
            climb: is("IS_PED_CLIMBING", me) || is("IS_PED_VAULTING", me),
            under: is("IS_PED_SWIMMING_UNDER_WATER", me),
            swim: is("IS_PED_SWIMMING", me),
            fall: lasts(&mut self.fall, !jumping && is("IS_PED_FALLING", me), now, 250.0),
            aim: aiming() || weapon != 0 && self.shots.lately(now),
            cover: lasts(&mut self.cover, in_cover(me), now, 120.0),
            hands: is("_IS_PED_INTIMIDATED", me) || is("IS_PED_CUFFED", me),
            scenario: scenario != 0,
            phone: is_now("IS_PED_RUNNING_MOBILE_PHONE_TASK", me),
            melee: is("IS_PED_IN_MELEE_COMBAT", me) || task(me, MELEE_TASK),
            low: lasts(&mut self.low, !jumping && self.tall.is_some_and(|t| t < LOW), now, 120.0),
        };
        let action = choose(&seen);
        let low = self.tall.is_some_and(|t| t < LOW);
        if action != std::mem::replace(&mut self.told, action) && matches!(action, A::Cover | A::Ragdoll) {
            crate::arms::told(if action == A::Cover { "own cover" } else { "own fall" }, if low { "low" } else { "standing" });
        }
        Moves { action, scenario: if action == A::Cover { low.into() } else { scenario }, ..same }
    }

    pub fn tall(&self) -> f32 {
        self.tall.unwrap_or(0.0)
    }

    pub fn tasks(&mut self, me: Entity, now: f64) -> Option<String> {
        if now - self.looked_at < 500.0 {
            return None;
        }
        self.looked_at = now;
        let on: Vec<u16> = (0..420).filter(|t| task(me, (*t).into())).collect();
        let was = std::mem::replace(&mut self.tasks, on);
        let changed = |sign: char, a: &[u16], b: &[u16]| -> String {
            a.iter().filter(|t| !b.contains(t)).map(|t| format!(" {sign}{t}")).collect()
        };
        let text = changed('+', &self.tasks, &was) + &changed('-', &was, &self.tasks);
        (!text.is_empty()).then(|| format!("tasks:{text}"))
    }
}

fn is(what: &'static str, e: Entity) -> bool {
    exists(what) && yes(call(what, &[e.lo, e.hi]))
}

fn is_now(what: &'static str, e: Entity) -> bool {
    exists(what) && yes(call(what, &[e.lo, e.hi, 0]))
}

/// In cover, moving along it or firing from it. The two questions with cover in their name always answer no;
/// this one has no name in our list and is IS_PED_IN_COVER (larp-coop, native.rs; read in the game's code).
fn in_cover(e: Entity) -> bool {
    exists(IN_COVER) && yes(call(IN_COVER, &[e.lo, e.hi, 0, 0]))
}
const IN_COVER: &str = "_0x9F0E5AAAC37EC2B4";

fn limp(e: Entity) -> bool {
    game::down(e)
}

/// Lets the stand-in fall over: the game's own limp fall, as LuzLink asks for it (reconcile.h). For at least
/// 1.5 s and at most 3 s, then it gets up by itself. `other`: the kind FasterMP asks for (takeoff.rs). Whether the
/// game took it.
pub(crate) fn fall_over(e: Entity, other: bool) -> bool {
    const ASK: &str = "_0x54B629567F80CD9A";
    #[repr(C, align(16))]
    struct Fall([u64; 32]);
    let mut fall = Fall([0; 32]);
    (fall.0[0], fall.0[1]) = (u64::from(if other { 0x1D38_1118 } else { name("relax") }) | 1500 << 32, 3000);
    order_to("SET_PED_CAN_RAGDOLL", e, &[1]);
    let taken = exists(ASK) && yes(call(ASK, &[e.lo, e.hi, &raw mut fall.0 as u64]));
    crate::arms::told("fall", &format!("taken {taken}, other kind {other}"));
    taken
}

fn task(e: Entity, number: u64) -> bool {
    exists("GET_IS_TASK_ACTIVE") && yes(call("GET_IS_TASK_ACTIVE", &[e.lo, e.hi, number]))
}

fn chute(e: Entity) -> bool {
    exists("GET_PED_PARACHUTE_STATE") && (1..=2).contains(&(call("GET_PED_PARACHUTE_STATE", &[e.lo, e.hi])[0] as i32))
}

pub fn held(e: Entity) -> u32 {
    let mut w = [0u64; 2];
    let ok = exists("GET_CURRENT_PED_WEAPON") && yes(call("GET_CURRENT_PED_WEAPON", &[e.lo, e.hi, &raw mut w as u64, 0, 0]));
    let w = w[0] as u32;
    if ok { weapon_or_none(w) } else { 0 }
}

fn ammo(e: Entity, weapon: u32) -> i32 {
    if weapon == 0 || !exists("GET_PED_AMMO_TYPE_FROM_WEAPON") || !exists("GET_PED_AMMO_BY_TYPE") {
        return -1;
    }
    match call("GET_PED_AMMO_TYPE_FROM_WEAPON", &[e.lo, e.hi, weapon.into()])[0] & 0xFFFF_FFFF {
        0 => -1,
        kind => call("GET_PED_AMMO_BY_TYPE", &[e.lo, e.hi, kind])[0] as i32,
    }
}

fn scenario(e: Entity) -> u32 {
    if !is_now("IS_PED_ACTIVE_IN_SCENARIO", e) || !exists("_GET_SCENARIO_POINT_TYPE_PED_IS_USING") {
        return 0;
    }
    let s = call("_GET_SCENARIO_POINT_TYPE_PED_IS_USING", &[e.lo, e.hi])[0] as u32;
    if s == NO_SCENARIO { 0 } else { s }
}

fn aiming() -> bool {
    exists("IS_AIM_CAM_ACTIVE") && yes(call("IS_AIM_CAM_ACTIVE", &[]))
}

fn bone(e: Entity, bone: &str) -> Option<[f32; 3]> {
    if !exists("GET_ENTITY_BONE_INDEX_BY_NAME") || !exists("GET_WORLD_POSITION_OF_ENTITY_BONE") {
        return None;
    }
    let at = call("GET_ENTITY_BONE_INDEX_BY_NAME", &[e.lo, e.hi, name(bone).into()])[0] as i32;
    if at < 0 {
        return None;
    }
    let p = place(call("GET_WORLD_POSITION_OF_ENTITY_BONE", &[e.lo, e.hi, at as u64]));
    (distance(p, game::position(e)) < 2.5).then_some(p)
}

fn place(r: [u64; 2]) -> [f32; 3] {
    [unf(r[0]), unf(r[0] >> 32), unf(r[1])]
}

fn tall(e: Entity) -> Option<f32> {
    let (head, l, r) = (bone(e, "skel_head")?, bone(e, "skel_l_foot")?, bone(e, "skel_r_foot")?);
    Some(head[2] - l[2].min(r[2])).filter(|t| *t > 0.2)
}

pub fn looking() -> Option<[f32; 3]> {
    view().map(|v| v.1)
}

pub fn view() -> Option<([f32; 3], [f32; 3])> {
    if !exists("GET_FINAL_RENDERED_CAM_COORD") || !exists("GET_FINAL_RENDERED_CAM_ROT") {
        return None;
    }
    let at = place(call("GET_FINAL_RENDERED_CAM_COORD", &[]));
    let to = ahead(at, place(call("GET_FINAL_RENDERED_CAM_ROT", &[2])), 60.0);
    at.iter().chain(&to).all(|v| v.abs() < 60_000.0).then_some((at, to))
}

fn ahead(at: [f32; 3], rot: [f32; 3], far: f32) -> [f32; 3] {
    let ((sp, cp), (sy, cy)) = (rot[0].sin_cos(), rot[2].sin_cos());
    [at[0] - sy * cp * far, at[1] + cy * cp * far, at[2] + sp * far]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Free,
    Place,
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    None,
    Start(Action, u8),
    Stop(Action),
    Settle,
}

impl Action {
    fn ways(self) -> u8 {
        match self {
            A::Crouch => 3,
            A::Scenario | A::Parachute | A::Ragdoll => 2,
            _ => 1,
        }
    }
    fn tries(self) -> u8 {
        match self {
            A::Crouch => 6,
            A::Ragdoll => 3,
            A::Scenario | A::Parachute | A::Dive | A::Cover => 2,
            _ => 1,
        }
    }
    fn retry_ms(self) -> f64 {
        match self {
            A::Scenario | A::Phone => 2500.0,
            A::Cover => 1500.0,
            _ => 700.0,
        }
    }
    fn most_ms(self) -> f64 {
        match self {
            A::Climb => 5000.0,
            A::Melee | A::Ragdoll | A::Fall => 30_000.0,
            A::SkyDive | A::Parachute | A::Ladder => 180_000.0,
            _ => f64::INFINITY,
        }
    }
    fn leave_ms(self) -> f64 {
        match self {
            A::Scenario => 2500.0,
            A::Ragdoll => 6000.0,
            A::Phone => 1200.0,
            _ => 0.0,
        }
    }
    fn plain(self) -> Action {
        match self {
            A::Scenario | A::Phone => A::None,
            A::Ladder | A::SkyDive | A::Parachute => A::Fall,
            a => a,
        }
    }
    fn carried(self) -> bool {
        matches!(self, A::Swim | A::Dive | A::Climb | A::Ladder | A::Fall | A::SkyDive | A::Parachute)
    }
}

#[derive(Default)]
struct Show {
    act: Action,
    since: f64,
    again: f64,
    tries: u8,
    worked: bool,
    way: [u8; 16],
    leaving: Option<f64>,
    fell: bool,
    limp: bool,
}

impl Show {
    fn step(&mut self, now: f64, want: Action, ok: bool, off: f32) -> (Order, Control) {
        if want != self.act {
            let old = std::mem::replace(&mut self.act, want);
            self.restart(now);
            if want != A::Ragdoll && (old == A::Ragdoll || self.fell) {
                self.leaving = self.leaving.filter(|_| self.fell).or(Some(now + A::Ragdoll.leave_ms()));
                self.fell = true;
                return (Order::None, Control::Leave);
            }
            self.fell = false;
            self.leaving = (matches!(want, A::None | A::Crouch) && old.leave_ms() > 0.0).then(|| now + old.leave_ms());
            if old != A::None {
                return (Order::Stop(old), if self.leaving.is_some() { Control::Leave } else { Control::Place });
            }
        }
        if let Some(until) = self.leaving {
            if now < until && if self.fell { self.limp } else { off < 1.5 } {
                return (Order::None, Control::Leave);
            }
            self.leaving = None;
            if std::mem::take(&mut self.fell) {
                return (Order::None, Control::Place);
            }
            return (Order::Settle, Control::Place);
        }
        let act = self.act;
        if act == A::None {
            return (Order::None, Control::Free);
        }
        if now - self.since > act.most_ms() {
            let first = self.tries < u8::MAX;
            self.tries = u8::MAX;
            return (if first { Order::Stop(act) } else { Order::None }, Control::Free);
        }
        let mut order = Order::None;
        if ok && (self.tries > 0 || act == A::Ragdoll) {
            (self.worked, self.tries) = (true, 1);
            self.again = if act == A::Ragdoll { now } else { self.again.max(now + 300.0) };
        } else if now >= self.again && self.tries < act.tries() {
            let way = &mut self.way[act as usize];
            if self.tries > 0 && !self.worked {
                *way = (*way + 1) % act.ways();
            }
            order = Order::Start(act, *way);
            (self.tries, self.worked, self.again) = (self.tries + 1, false, now + act.retry_ms());
        }
        (order, self.control(now, ok))
    }

    fn control(&self, now: f64, ok: bool) -> Control {
        let failed = !ok && now >= self.again;
        match self.act {
            A::None | A::Melee => Control::Free,
            A::Aim => Control::Place,
            A::Crouch if failed || self.way[A::Crouch as usize] == 0 => Control::Free,
            A::Crouch => Control::Place,
            A::Climb if self.worked && !ok => Control::Free,
            A::Scenario | A::Phone | A::Ragdoll | A::Cover if failed => Control::Free,
            _ => Control::Leave,
        }
    }

    fn no_cover(&self, now: f64) -> bool {
        self.act == A::Cover && !self.worked && self.tries >= A::Cover.tries() && now >= self.again
    }

    fn restart(&mut self, now: f64) {
        (self.since, self.again, self.tries, self.worked) = (now, now, 0, false);
    }
}

fn fresh(last: &mut Option<u8>, count: u8) -> u8 {
    let new = last.map_or(0, |l| count.wrapping_sub(l));
    *last = Some(count);
    if new > 30 { 0 } else { new }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hand {
    Keep,
    PutAway,
    Give,
    GiveSet,
    Draw,
    DrawBest,
}

#[derive(Default)]
struct Gun {
    want: u32,
    again: f64,
    tries: u8,
}

impl Gun {
    fn step(&mut self, now: f64, want: u32, held: u32) -> Hand {
        if want != self.want {
            (self.want, self.again, self.tries) = (want, now, 0);
        }
        if now < self.again {
            return Hand::Keep;
        }
        self.again = now + 500.0;
        if held == want {
            self.tries = 0;
            return Hand::Keep;
        }
        self.tries = self.tries.saturating_add(1);
        match (want, self.tries) {
            (_, 14..) => Hand::Keep,
            (0, _) => Hand::PutAway,
            (_, 1) => Hand::Give,
            (_, 5) => Hand::GiveSet,
            (_, 2..=9) => Hand::Draw,
            _ => Hand::DrawBest,
        }
    }
}

fn set_with(weapon: u32, group: u32) -> Option<u32> {
    const PISTOL: u32 = name("group_pistol");
    const SMG: u32 = name("group_smg");
    const SHOTGUN: u32 = name("group_shotgun");
    const RIFLE: u32 = name("group_rifle");
    const MG: u32 = name("group_mg");
    const SNIPER: u32 = name("group_sniper");
    const MELEE: u32 = name("group_melee");
    Some(match (weapon, group) {
        (0x6390_0E61, _) => name("lo_air_final_kordell_magnum"),
        (0xF238_661C, _) => name("lo_ban_final_swat_shotgun"),
        (0x5DD5_E66D, _) => name("lo_air_final_lucia_rifle"),
        (0x29E4_8687, _) => name("lo_melee_bat_equipped"),
        (0x6B99_2EEE, _) => name("lo_ambient_knife"),
        (_, PISTOL) => name("lo_mission_default_pistol"),
        (_, SMG) => name("lo_mission_default_smg_micro"),
        (_, SHOTGUN) => name("lo_mission_default_shotgun_pump"),
        (_, RIFLE) => name("lo_mission_default_assault"),
        (_, MG) => name("lo_air_final_kordell_heavy"),
        (_, SNIPER) => name("lo_coa_ship_sniper"),
        (_, MELEE) => name("lo_ag_tss_machete"),
        _ => return None,
    })
}

fn bullets(group: u32) -> bool {
    group == REVOLVERS || ["group_pistol", "group_smg", "group_shotgun", "group_rifle", "group_mg", "group_sniper"].iter().any(|g| name(g) == group)
}
/// The revolvers' own group, whose name nobody knows (FasterMP's list of what fires bullets).
const REVOLVERS: u32 = 0xBE5B_8969;

type Aimed = (f64, f32, [f32; 3]);

/// Whether the aim order has to be given again. Each one restarts the aiming, so only for a reason: the
/// place aimed at moved, another pace, or the way walked is used up (FasterMP's timing, puppets.rs).
fn aim_again(last: Option<Aimed>, now: f64, from: [f32; 3], pace: f32, at: [f32; 3]) -> bool {
    let Some((then, was_pace, was_at)) = last else { return true };
    let way = |p: [f32; 3]| -> [f32; 3] {
        let far = distance(p, from).max(0.1);
        std::array::from_fn(|i| (p[i] - from[i]) / far)
    };
    let turned = distance(way(at), way(was_at));
    let age = now - then;
    age > if pace > 0.0 { 1000.0 } else { 3000.0 } || age > 250.0 && (turned > 0.03 || pace != was_pace) || age > 125.0 && turned > 0.5
}

#[derive(Clone, Copy, Debug, Default)]
struct Loading {
    since: f64,
    seen: bool,
    asked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Load {
    On,
    Ask,
    Over,
}

impl Loading {
    fn step(&mut self, now: f64, reloading: bool, shots: bool, speed: f32) -> Load {
        let age = now - self.since;
        self.seen |= reloading;
        if shots || age > 4000.0 || self.seen && !reloading || !self.seen && age > 1200.0 {
            return Load::Over;
        }
        if !self.seen && !self.asked && age >= 250.0 && speed < 0.4 {
            self.asked = true;
            return Load::Ask;
        }
        Load::On
    }
}

#[derive(Default)]
pub struct Player {
    pub real_gun: bool,
    pub barred: bool,
    /// Their whole body is shown as it is over there (see [`crate::pose`]): sitting and dancing too, so it needs no scene.
    pub whole: bool,
    pub doing: &'static str,
    entity: Option<Entity>,
    show: Show,
    scene: u32,
    gun: Gun,
    aimed: Option<Aimed>,
    catching: bool,
    leaning: Option<Aimed>,
    shots: Option<u8>,
    reloads: Option<u8>,
    loading: Option<Loading>,
    pending: u8,
    fired_at: f64,
    met_at: f64,
    limp_at: f64,
    no_cover: bool,
    pub hands_off: bool,
    scene_of: scenes::Scene,
    taken: bool,
    for_scene: bool,
    why_at: f64,
}

fn scene_wanted(on: bool, friend: Option<&State>, m: &Moves) -> Option<scenes::Want> {
    let f = friend.filter(|f| on && f.flags & (state::DEAD | state::IN_VEHICLE | state::JUMPING) == 0 && f.vel[0].hypot(f.vel[1]) < 0.5)?;
    let kind = match m.action {
        A::Scenario => m.scenario,
        A::Phone => name("stand_cellphone"),
        _ => return None,
    };
    scenes::known(kind).then_some(scenes::Want { kind, at: f.pos })
}

impl Player {
    pub fn scene(&mut self, now: f64, e: Entity, me: Entity, friend: Option<&State>, m: &Moves, settled: bool) -> bool {
        let want = scene_wanted(self.may_have_scenes(SHARE_SCENES.load(Relaxed)), friend, m);
        (self.for_scene, self.taken) = (want.is_some(), false);
        if want.is_none() && self.scene_of.idle() {
            if SHARE_SCENES.load(Relaxed) && m.action == A::Scenario && !scenes::known(m.scenario) && now - self.why_at > 3000.0 {
                self.why_at = now;
                crate::arms::told("scene not known here", &format!("{:08X}", m.scenario));
            }
            return false;
        }
        self.meet(now, e);
        self.for_scene = want.is_some();
        let here = game::position(e);
        let off = friend.map_or(0.0, |f| distance(here, f.pos));
        let (dead, down, active) = (game::dead(e), game::down(e), game::in_scene(e) || is_now("IS_PED_EXITING_SCENARIO", e));
        let free = !active && !down && !dead && game::steady(e) && !game::in_vehicle(e);
        let calm = self.show.act == A::None && self.show.leaving.is_none() && !self.show.fell && self.loading.is_none() && self.pending == 0;
        let on_the_ground = || !["IS_ENTITY_IN_AIR", "IS_PED_FALLING", "IS_PED_SWIMMING"].into_iter().any(|n| is(n, e));
        let seen = scenes::Seen {
            still: game::still(e),
            active,
            free,
            down,
            dead,
            fit: (settled || self.scene_of.ready()) && free && calm && on_the_ground() && held(e) == 0 && game::entering(e).is_none()
                && crate::world::movements_left().is_none_or(|n| n > 100),
            off,
            range: distance(here, game::position(me)),
            hurry: friend.is_some_and(|f| f.flags & (state::DEAD | state::IN_VEHICLE) != 0 || f.vel[0].hypot(f.vel[1]) > 1.0),
        };
        let (order, taken) = self.scene_of.step(now, want, &seen, &mut BAD_SCENES.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(said) = self.scene_of.said.take() {
            game::note(&format!("{said} (character {:X}, {off:.1} m from them, {:.0} m away)", e.lo, seen.range));
        }
        match order {
            scenes::Order::Begin { kind, spot } => {
                if let Some(f) = friend {
                    if wrap(f.heading - game::heading(e)).abs() > 0.1 {
                        game::face(e, f.heading);
                    }
                    game::nothing_more(e);
                    if spot { game::use_spot(e, kind, f.pos) } else { game::start_scene(e, kind) }
                }
            }
            scenes::Order::End => game::leave_scene(e),
            scenes::Order::Replace | scenes::Order::None => {}
        }
        if taken {
            crate::arms::keep(e);
            fresh(&mut self.shots, m.shots);
            fresh(&mut self.reloads, m.reloads);
            (self.aimed, self.leaning, self.catching, self.no_cover) = (None, None, false, false);
            self.doing = "in a scene";
        }
        if !taken && now - self.why_at > 3000.0 {
            self.why_at = now;
            crate::arms::told("scene waits", &format!("{want:08X?}, left standing {settled}, calm {calm}, on the ground {}, holds {:08X}, {off:.1} m from them, {seen:?}", on_the_ground(), held(e)));
        }
        (self.hands_off, self.taken) = (taken, taken);
        taken
    }

    fn may_have_scenes(&self, on: bool) -> bool {
        on && !self.barred && !self.whole
    }

    pub fn in_scene(&self) -> bool {
        !self.scene_of.idle()
    }

    pub fn untouchable(&self) -> bool {
        self.taken || self.in_scene()
    }

    pub fn before_scene(&self) -> bool {
        self.scene_of.ready()
    }

    pub fn scene_stuck(&self) -> bool {
        self.scene_of.stuck()
    }

    pub fn apply(&mut self, now: f64, dt: f32, e: Entity, friend: &State, m: &Moves) -> Control {
        self.meet(now, e);
        self.leaning = None;
        let shots = fresh(&mut self.shots, m.shots);
        let reload = fresh(&mut self.reloads, m.reloads) > 0;
        let speed = friend.vel[0].hypot(friend.vel[1]);
        let here = game::position(e);
        let off = distance(here, friend.pos);
        self.no_cover &= m.action == A::Cover;
        let want = match m.action {
            _ if friend.flags & (state::DEAD | state::IN_VEHICLE) != 0 => A::None,
            A::Phone if speed > 0.3 => A::None,
            A::Scenario if m.scenario == 0 => A::None,
            A::Ragdoll if now - self.met_at < 500.0 => A::None,
            A::Cover if self.no_cover => if m.scenario == 1 { A::Crouch } else { A::None },
            a if FORCE.load(std::sync::atomic::Ordering::Relaxed) => a,
            a => a.plain(),
        };
        if want == A::Scenario && std::mem::replace(&mut self.scene, m.scenario) != m.scenario {
            self.show.restart(now);
        }
        let ok = want == self.show.act && seen(want, e);
        if limp(e) {
            self.limp_at = now;
        }
        self.show.limp = self.limp_at > 0.0 && now - self.limp_at < 250.0;
        let was = (self.show.act, self.show.since, self.show.worked);
        let (order, control) = self.show.step(now, want, ok, off);
        if matches!(was.0, A::Ragdoll | A::Cover) && self.show.act != was.0 {
            crate::arms::told(if was.0 == A::Cover { "cover shown" } else { "fall shown" }, &format!("{} for {:.1} s, {off:.1} m off", was.2, (now - was.1) / 1000.0));
        }
        if self.show.no_cover(now) {
            crate::arms::told("no cover here", if m.scenario == 1 { "crouches" } else { "stands" });
            self.no_cover = true;
        }
        let lies = self.show.fell || self.show.act == A::Ragdoll && self.show.limp;
        self.hands_off = control == Control::Leave && (lies || self.show.act == A::Cover);
        match order {
            Order::None => {}
            Order::Start(A::Ragdoll | A::Cover, _) if !game::still(e) => {
                (self.show.tries, self.show.again) = (self.show.tries.saturating_sub(1), now);
            }
            Order::Start(a, way) => self.start(e, a, way, friend, m),
            Order::Stop(a) => self.stop(e, a),
            Order::Settle => {
                if is("IS_PED_RAGDOLL", e) || scenario(e) != 0 {
                    game::finish(e);
                }
            }
        }
        self.doing = LABELS[self.show.act as usize];
        if control == Control::Leave {
            self.keep_near(now, dt, e, friend, off, ok);
        }
        let aiming = self.show.act == A::Aim && control == Control::Place;
        self.catching = aiming && if self.catching { off > 0.8 } else { off > 2.5 };
        if self.catching {
            self.aimed = None;
        }
        if matches!(self.show.act, A::None | A::Crouch | A::Cover | A::Aim | A::Melee) && self.show.leaving.is_none() && (want == m.action || self.for_scene) {
            self.hold(now, e, if self.for_scene { 0 } else { m.weapon });
            if reload && self.armed(e, m.weapon) {
                self.loading = Some(Loading { since: now, ..Loading::default() });
                empty_and_load(e);
            }
        }
        if self.show.act == A::Ragdoll || self.show.fell {
            (self.loading, self.aimed) = (None, None);
        }
        if let Some(l) = &mut self.loading {
            match l.step(now, is("IS_PED_RELOADING", e), shots > 0, speed) {
                Load::On => {}
                Load::Ask => order_to("TASK_RELOAD_WEAPON", e, &[1]),
                Load::Over => {
                    crate::arms::told("reload shown", &format!("{} after {:.1} s, asked twice {}", l.seen, (now - l.since) / 1000.0, l.asked));
                    (self.loading, self.aimed) = (None, None);
                }
            }
        }
        match self.show.act {
            A::Aim if self.loading.is_some() => {}
            A::Aim if self.catching => {}
            A::Aim => self.aim(now, e, here, friend, m),
            A::Crouch if control == Control::Place && speed > 0.4 => {
                game::steer(e, (-friend.vel[0]).atan2(friend.vel[1]), if speed < 2.4 { 1.0 } else { 2.0 }, 1.0);
            }
            _ => {}
        }
        self.shoot(now, e, here, friend, m, shots);
        if self.catching { Control::Free } else { control }
    }

    pub fn ride(&mut self, now: f64, e: Entity, friend: &State, m: &Moves) {
        self.meet(now, e);
        self.hands_off = false;
        (self.show, self.aimed) = (Show { way: self.show.way, ..Show::default() }, None);
        let shots = fresh(&mut self.shots, m.shots);
        fresh(&mut self.reloads, m.reloads);
        self.loading = None;
        let here = game::position(e);
        self.doing = "in a car";
        if m.action == A::Aim && friend.flags & state::DEAD == 0 {
            self.doing = "aiming from a car";
            self.hold(now, e, m.weapon);
            let at = target(friend, m);
            if aim_again(self.leaning, now, here, 0.0, at) && self.armed(e, m.weapon) {
                self.leaning = Some((now, 0.0, at));
                order_to("TASK_VEHICLE_AIM_AT_COORD", e, &[xy(at), float(at[2])]);
            }
        } else if self.leaning.take().is_some() {
            game::finish(e);
        }
        self.shoot(now, e, here, friend, m, shots);
    }

    pub fn lies(&self) -> bool {
        self.show.fell || self.show.act == A::Ragdoll
    }

    fn meet(&mut self, now: f64, e: Entity) {
        if self.entity != Some(e) {
            *self = Player { real_gun: self.real_gun, entity: Some(e), met_at: now, ..Player::default() };
        }
    }

    pub fn rest(&mut self, e: Entity) {
        if (self.show.act != A::None || self.show.leaving.is_some()) && !limp(e) {
            game::finish(e);
        }
        self.show = Show { way: self.show.way, ..Show::default() };
        self.hands_off = false;
        (self.pending, self.shots, self.reloads, self.loading, self.aimed, self.leaning) = (0, None, None, None, None, None);
    }

    fn start(&mut self, e: Entity, a: Action, way: u8, friend: &State, m: &Moves) {
        let speed = distance(friend.vel, [0.0; 3]);
        let p = friend.pos;
        let here = || {
            game::face(e, friend.heading);
        };
        match (a, way) {
            (A::Crouch, 2) => order_to("TASK_DUCK", e, &[10_000]),
            (A::Crouch, _) => {
                let state = name(if speed < 0.4 {
                    "motionstate_crouch_idle"
                } else if speed < 2.4 {
                    "motionstate_crouch_walk"
                } else {
                    "motionstate_crouch_run"
                });
                if !FORCE.load(std::sync::atomic::Ordering::Relaxed) {
                    order_to("TASK_DUCK", e, &[10_000]);
                } else if way == 0 {
                    pose(e, state);
                } else {
                    order_to("TASK_FORCE_MOTION_STATE", e, &[state.into(), 0]);
                }
            }
            (A::Dive, _) => pose(e, name(if speed < 0.4 { "motionstate_diving_idle" } else { "motionstate_diving_swim" })),
            (A::Melee, _) => pose(e, name("motionstate_actionmode_idle")),
            (A::Climb, _) => {
                here();
                order_to("TASK_CLIMB", e, &[0]);
            }
            (A::Ladder, _) => {
                here();
                order_to("TASK_CLIMB_LADDER", e, &[float(1.0), 0, 0, 0, 0, xy(p), float(p[2])]);
            }
            (A::Cover, _) => {
                here();
                order_to("TASK_PUT_PED_DIRECTLY_INTO_COVER", e, &[xy(p), float(p[2]), -1i64 as u64, 0, 0, 0, 0, 0, 0, 0, 0]);
                crate::arms::told("cover", "ordered");
            }
            (A::Ragdoll, _) => { fall_over(e, way == 1); }
            (A::SkyDive, _) => order_to("TASK_SKY_DIVE", e, &[1]),
            (A::Parachute, 0) => order_to("TASK_PARACHUTE", e, &[1, 1]),
            (A::Parachute, _) => order_to("FORCE_PED_TO_OPEN_PARACHUTE", e, &[]),
            (A::HandsUp, _) => order_to("TASK_HANDS_UP", e, &[-1i64 as u64, 0, 0, -1i64 as u64, 0]),
            (A::Scenario, 1) => {
                order_to("TASK_USE_NEAREST_SCENARIO_TO_COORD_WARP", e, &[xy(p), float(p[2]), float(1.5), -1i64 as u64, 0, 0, 0, 0]);
            }
            (A::Scenario | A::Phone, _) => {
                here();
                let what = if a == A::Phone { name("stand_cellphone") } else { m.scenario };
                order_to("TASK_START_SCENARIO_IN_PLACE_HASH", e, &[what.into(), -1i64 as u64, 1, 0, float(-1.0), 0]);
            }
            (A::Aim, _) => self.aimed = None,
            (A::None | A::Swim | A::Fall, _) => {}
        }
    }

    fn stop(&mut self, e: Entity, a: Action) {
        match a {
            A::None | A::Swim | A::Fall | A::Ragdoll => return,
            A::Crouch | A::Dive | A::Melee => pose(e, name("motionstate_idle")),
            _ => {}
        }
        game::finish(e);
    }

    fn keep_near(&mut self, now: f64, dt: f32, e: Entity, friend: &State, off: f32, ok: bool) {
        let act = self.show.act;
        let climbing = matches!(act, A::Climb | A::Ladder);
        if act.carried() && !(climbing && ok && off < 1.0) || act == A::Ragdoll && self.show.limp && off > 0.7 {
            match chase(game::position(e), friend.pos, friend.vel) {
                Push::Rest => game::push(e, [0.0; 3]),
                Push::Jump => {}
                Push::Go(v) => game::push(e, v),
            }
            let turn = wrap(friend.heading - game::heading(e));
            if act != A::Ragdoll && turn.abs() > 0.05 {
                game::face(e, wrap(game::heading(e) + turn * (dt * 10.0).clamp(0.0, 1.0)));
            }
        } else if off > if act == A::Cover { 0.8 } else { 3.0 } && !self.show.fell && game::steady(e) {
            if now - self.show.since > 1000.0 && self.show.leaving.is_none() {
                self.show.restart(now);
            }
        }
    }

    fn aim(&mut self, now: f64, e: Entity, here: [f32; 3], friend: &State, m: &Moves) {
        let at = target(friend, m);
        let yaw = (here[0] - at[0]).atan2(at[1] - here[1]);
        let (go, pace) = aims_to(friend.pos, friend.vel);
        if !self.armed(e, m.weapon) {
            self.aimed = None;
        } else if aim_again(self.aimed, now, here, pace, at) {
            self.aimed = Some((now, pace, at));
            aim_at(e, go, at, pace);
        }
        if wrap(game::heading(e) - yaw).abs() > 0.02 {
            game::face(e, yaw);
        }
    }

    fn armed(&self, e: Entity, weapon: u32) -> bool {
        armed(&self.gun, e, weapon)
    }

    fn hold(&mut self, now: f64, e: Entity, weapon: u32) {
        hold(&mut self.gun, now, e, weapon);
    }

    fn shoot(&mut self, now: f64, e: Entity, here: [f32; 3], friend: &State, m: &Moves, new: u8) {
        self.pending = self.pending.saturating_add(new).min(6);
        if self.pending > 0 && now - self.fired_at >= 60.0 {
            (self.pending, self.fired_at) = (self.pending - 1, now);
            self.fire(e, here, friend, m);
        }
    }

    fn fire(&self, e: Entity, here: [f32; 3], friend: &State, m: &Moves) {
        if friend.flags & state::DEAD != 0 || !group(m.weapon).is_some_and(bullets) {
            return;
        }
        let at = target(friend, m);
        let far = distance(at, here).max(0.1);
        let out = if friend.flags & state::IN_VEHICLE != 0 { 1.3 } else { 0.5 };
        let chest = std::array::from_fn(|i| here[i] + (at[i] - here[i]) / far * out + if i == 2 { 0.45 } else { 0.0 });
        let from = muzzle(e).unwrap_or(chest);
        let own = self.real_gun && exists("_SHOOT_TRIGGER_AT_COORDS") && exists("SET_PED_CHANCE_OF_FIRING_BLANKS");
        if own {
            order_to("SET_PED_CHANCE_OF_FIRING_BLANKS", e, &[float(1.0), float(1.0)]);
            order_to("_REFILL_AMMO_IN_CURRENT_PED_WEAPON", e, &[]);
            order_to("_SHOOT_TRIGGER_AT_COORDS", e, &[xy(at), float(at[2]), 1, 0, 0, 0]);
        }
        bullet(from, at, m.weapon, !own);
    }
}

/// A shot that does no harm. `heard`: with its own sound and flash.
fn bullet(from: [f32; 3], at: [f32; 3], weapon: u32, heard: bool) {
    if exists("SHOOT_SINGLE_BULLET_BETWEEN_COORDS_IGNORE_ENTITY") {
        FIRED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        call("SHOOT_SINGLE_BULLET_BETWEEN_COORDS_IGNORE_ENTITY",
            &[xy(from), float(from[2]), xy(at), float(at[2]), 0, 1, weapon.into(), 0, 0, heard.into(), float(-1.0), 0, 0, 0, 0, 0]);
    }
}

fn armed(gun_of: &Gun, e: Entity, weapon: u32) -> bool {
    let held = held(e);
    (held == weapon || gun_of.want == weapon && gun_of.tries > 9) && group(held).is_some_and(bullets) && gun(e).is_some()
}

fn hold(gun: &mut Gun, now: f64, e: Entity, weapon: u32) {
    if !exists("GET_CURRENT_PED_WEAPON") || now < gun.again && weapon == gun.want {
        return;
    }
    let draw = |w: u32| order_to("SET_CURRENT_PED_WEAPON", e, &[w.into(), 1, 0, 0, 0, 4]);
    let put_away = || draw(UNARMED);
    match gun.step(now, weapon, held(e)) {
        Hand::Keep => {}
        Hand::PutAway => put_away(),
        Hand::Give if exists("HAS_PED_GOT_WEAPON") && yes(call("HAS_PED_GOT_WEAPON", &[e.lo, e.hi, weapon.into(), 0, 0])) => draw(weapon),
        Hand::Give if group(weapon).is_some() => crate::arms::give(e, weapon),
        Hand::Give => {}
        Hand::GiveSet => match group(weapon).and_then(|g| set_with(weapon, g)) {
            Some(set) => order_to("_GIVE_WEAPON_COLLECTION_TO_PED", e, &[set.into(), name("loadout").into()]),
            None => {
                put_away();
                gun.again = f64::INFINITY;
            }
        },
        Hand::Draw => draw(weapon),
        Hand::DrawBest if exists("GET_BEST_PED_WEAPON") => {
            let best = call("GET_BEST_PED_WEAPON", &[e.lo, e.hi, 0, 1])[0] as u32;
            if weapon_or_none(best) != 0 {
                draw(best);
            }
        }
        Hand::DrawBest => {}
    }
}

/// Goes to `go` with the gun on `at`; at a `pace` of 0 it stays there.
fn aim_at(e: Entity, go: [f32; 3], at: [f32; 3], pace: f32) {
    order_to("TASK_GO_TO_COORD_WHILE_AIMING_AT_COORD", e,
        &[xy(go), float(go[2]), xy(at), float(at[2]), float(pace.max(1.0)), float(if pace > 0.0 { 0.25 } else { 0.0 }), 1, 16, 0, 0, 0]);
}
/// Where somebody goes who aims and is on the way to `pos`, and how fast.
fn aims_to(pos: [f32; 3], vel: [f32; 3]) -> ([f32; 3], f32) {
    let speed = vel[0].hypot(vel[1]);
    if speed > 0.4 {
        let lead = (speed * 0.75).max(1.5);
        let on = |i: usize| pos[i] + vel[i] / speed * lead;
        ([on(0), on(1), pos[2]], if speed < 2.6 { 1.0 } else if speed < 5.5 { 2.0 } else { 3.0 })
    } else {
        ([pos[0], pos[1], pos[2] + OVERHEAD], 0.0)
    }
}

/// Whether it fires bullets.
pub fn fires(weapon: u32) -> bool {
    group(weapon).is_some_and(bullets)
}

/// What the copy of somebody in the street does with a weapon, by the same orders as a friend's character.
#[derive(Default)]
pub struct Gunner {
    gun: Gun,
    aimed: Option<Aimed>,
    shots: Option<u8>,
    pending: u8,
    fired_at: f64,
}

impl Gunner {
    pub fn hold(&mut self, now: f64, e: Entity, weapon: u32) {
        hold(&mut self.gun, now, e, weapon);
    }

    /// Nothing to aim at any more.
    pub fn lower(&mut self) {
        self.aimed = None;
    }

    /// Aims while going to `pos`. False without a gun in the hand yet.
    pub fn aim(&mut self, now: f64, e: Entity, here: [f32; 3], pos: [f32; 3], vel: [f32; 3], weapon: u32, at: [f32; 3]) -> bool {
        let (go, pace) = aims_to(pos, vel);
        if aim_again(self.aimed, now, here, pace, at) {
            if !armed(&self.gun, e, weapon) {
                self.aimed = None;
                return false;
            }
            self.aimed = Some((now, pace, at));
            aim_at(e, go, at, pace);
        }
        let yaw = (here[0] - at[0]).atan2(at[1] - here[1]);
        if wrap(game::heading(e) - yaw).abs() > 0.05 {
            game::face(e, yaw);
        }
        true
    }

    /// `shots`: how many there were in all, over there.
    pub fn shoot(&mut self, now: f64, e: Entity, here: [f32; 3], weapon: u32, shots: u8, at: Option<[f32; 3]>) {
        self.pending = self.pending.saturating_add(fresh(&mut self.shots, shots)).min(6);
        if self.pending == 0 || now - self.fired_at < 60.0 {
            return;
        }
        (self.pending, self.fired_at) = (self.pending - 1, now);
        let at = at.unwrap_or_else(|| ahead([here[0], here[1], here[2] + 0.5], [0.0, 0.0, game::heading(e)], 30.0));
        if !fires(weapon) {
            return;
        }
        let far = distance(at, here).max(0.1);
        // Out of a car it begins outside of it.
        let out = if game::in_vehicle(e) { 1.3 } else { 0.5 };
        let chest = std::array::from_fn(|i| here[i] + (at[i] - here[i]) / far * out + if i == 2 { 0.45 } else { 0.0 });
        bullet(muzzle(e).unwrap_or(chest), crate::guns::past(here, at, shots), weapon, true);
    }
}

const LABELS: [&str; 16] = ["on foot", "crouching", "swimming", "diving", "climbing", "on a ladder", "in cover", "aiming", "fighting", "falling",
    "knocked over", "skydiving", "parachuting", "hands up", "on the phone", "using a spot"];

fn order_to(what: &'static str, e: Entity, rest: &[u64]) {
    if exists(what) {
        game::ordered(e);
        call(what, &[&[e.lo, e.hi], rest].concat());
    }
}

pub static FIRED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub static FORCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub static SHARE_SCENES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static BAD_SCENES: std::sync::Mutex<scenes::Bad> = std::sync::Mutex::new(scenes::Bad::new());

fn pose(e: Entity, state: u32) {
    if !FORCE.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    order_to("FORCE_PED_MOTION_STATE", e, &[state.into(), 0, 0, 0]);
}

fn seen(a: Action, e: Entity) -> bool {
    match a {
        A::Crouch => tall(e).is_none_or(|t| t < LOW),
        A::Climb => is("IS_PED_CLIMBING", e) || is("IS_PED_VAULTING", e),
        A::Ladder => is("_IS_PED_CLIMBING_LADDER", e),
        A::Dive => is("IS_PED_SWIMMING_UNDER_WATER", e),
        A::Parachute => chute(e),
        A::Ragdoll => is("IS_PED_RAGDOLL", e),
        A::Cover => in_cover(e),
        A::Scenario | A::Phone => is_now("IS_PED_ACTIVE_IN_SCENARIO", e),
        _ => true,
    }
}

pub fn group(weapon: u32) -> Option<u32> {
    let known = weapon != 0 && exists("IS_WEAPON_VALID") && exists("GET_WEAPONTYPE_GROUP") && yes(call("IS_WEAPON_VALID", &[weapon.into()]));
    known.then(|| call("GET_WEAPONTYPE_GROUP", &[weapon.into()])[0] as u32)
}

fn target(friend: &State, m: &Moves) -> [f32; 3] {
    let chest = [friend.pos[0], friend.pos[1], friend.pos[2] + 0.5];
    if (1.0..100.0).contains(&distance(m.aim, chest)) { m.aim } else { ahead(chest, [0.0, 0.0, friend.heading], 30.0) }
}

pub fn gun(e: Entity) -> Option<Entity> {
    if !exists("GET_CURRENT_PED_WEAPON_ENTITY_INDEX") {
        return None;
    }
    let r = call("GET_CURRENT_PED_WEAPON_ENTITY_INDEX", &[e.lo, e.hi, 0]);
    Entity { lo: r[0], hi: r[1] }.some().filter(|g| *g != e && game::alive(*g))
}

fn muzzle(e: Entity) -> Option<[f32; 3]> {
    bone(gun(e)?, "gun_muzzle").filter(|p| distance(*p, game::position(e)) < 2.5)
}

/// Makes the stand-in reload the gun in its hand. The game only reloads one with room in it and rounds to put
/// there: it is emptied first, and patch.rs says it has rounds. The steps are larp-coop's (win/game.rs).
fn empty_and_load(e: Entity) {
    #[repr(C, align(16))]
    struct Id([u64; 8]);
    let mut id = Id([0; 8]);
    let at = &raw mut id.0 as u64;
    let known = exists("GET_PED_WEAPON_GUID_AT_ATTACH_POINT") && yes(call("GET_PED_WEAPON_GUID_AT_ATTACH_POINT", &[e.lo, e.hi, at, 0, 0]));
    order_to("SET_PED_INFINITE_AMMO_CLIP", e, &[0]);
    let emptied = known && exists("SET_AMMO_IN_CLIP") && yes(call("SET_AMMO_IN_CLIP", &[e.lo, e.hi, at, 0]));
    let made = exists("MAKE_PED_RELOAD") && yes(call("MAKE_PED_RELOAD", &[e.lo, e.hi]));
    crate::arms::told("reload", &format!("known {known} emptied {emptied} made {made}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: Moves = Moves { time: 7, action: A::Scenario, shots: 250, reloads: 3, weapon: 0x5875_B5DC, scenario: 9, aim: [1.0, -2.5, 30.0] };

    #[test]
    fn without_the_extras_only_what_is_known_to_work_is_shown() {
        for a in ALL {
            let p = a.plain();
            assert_eq!(p, p.plain());
            assert!(!matches!(p, A::Ladder | A::SkyDive | A::Parachute | A::Scenario | A::Phone), "{a:?}");
            assert!(!a.carried() || p.carried(), "{a:?}");
        }
    }

    #[test]
    fn only_someone_standing_there_in_a_known_scene_is_shown_in_one() {
        let f = State { pos: [1.0, 2.0, 3.0], ..State::default() };
        let seat = Moves { scenario: 0xA1D7_7BBF, ..M };
        let kind = |on, f: Option<&State>, m: &Moves| scene_wanted(on, f, m).map(|w| w.kind);
        assert_eq!(scene_wanted(true, Some(&f), &seat), Some(scenes::Want { kind: 0xA1D7_7BBF, at: f.pos }));
        assert_eq!(kind(true, Some(&f), &Moves { action: A::Phone, ..M }), Some(name("stand_cellphone")));
        assert_eq!((kind(false, Some(&f), &seat), kind(true, None, &seat), kind(true, Some(&f), &M)), (None, None, None));
        for flag in [state::DEAD, state::IN_VEHICLE, state::JUMPING] {
            assert_eq!(kind(true, Some(&State { flags: flag, ..f.clone() }), &seat), None);
        }
        let may = |barred, whole| Player { barred, whole, ..Player::default() }.may_have_scenes(true);
        assert_eq!((may(false, false), may(true, false), may(false, true)), (true, false, false), "a body shown as it is needs none");
        assert!(!Player::default().may_have_scenes(false));
        for speed in [1.0, f32::NAN] {
            assert_eq!(kind(true, Some(&State { vel: [speed, 0.0, 0.0], ..f.clone() }), &seat), None);
        }
        for action in ALL.into_iter().filter(|a| !matches!(a, A::Scenario | A::Phone)) {
            assert_eq!(kind(true, Some(&f), &Moves { action, ..seat }), None);
        }
    }

    #[test]
    fn a_reload_is_asked_for_twice_at_most_and_always_ends() {
        let run = |reloading: &dyn Fn(f64) -> bool, shot: f64, speed: f32| {
            let mut l = Loading { since: 1000.0, ..Loading::default() };
            let mut asked = 0;
            for i in 0..1000 {
                let age = f64::from(i) * 16.0;
                match l.step(1000.0 + age, reloading(age), age >= shot, speed) {
                    Load::On => {}
                    Load::Ask => asked += 1,
                    Load::Over => return (asked, (age / 100.0).round() as u32),
                }
            }
            panic!("never over")
        };
        assert_eq!(run(&|t| (50.0..2000.0).contains(&t), f64::MAX, 0.0), (0, 20));
        assert_eq!(run(&|t| (300.0..2000.0).contains(&t), f64::MAX, 0.0), (1, 20));
        assert_eq!(run(&|_| false, f64::MAX, 3.0), (0, 12));
        assert_eq!(run(&|_| false, f64::MAX, 0.0), (1, 12));
        assert_eq!(run(&|_| true, f64::MAX, 0.0), (0, 40));
        assert_eq!(run(&|_| true, 500.0, 0.0), (0, 5));
    }

    #[test]
    fn messages_survive_the_trip_and_bad_ones_are_refused() {
        for (i, action) in ALL.into_iter().enumerate() {
            let m = Moves { action, ..M };
            assert_eq!((action as usize, Moves::decode(&m.encode())), (i, Some(m)));
        }
        let good = M.encode();
        assert_eq!((good.len(), good[0]), (SIZE, 6));
        for cut in 0..SIZE {
            assert!(Moves::decode(&good[..cut]).is_none(), "{cut}");
        }
        assert!(Moves::decode(&[&good[..], &[0]].concat()).is_none());
        for (at, v) in [(0, 5), (5, ALL.len() as u8), (5, 255)] {
            let mut bad = good.clone();
            bad[at] = v;
            assert!(Moves::decode(&bad).is_none());
        }
        for v in [f32::NAN, f32::INFINITY, -f32::INFINITY, 1e9] {
            assert!(Moves::decode(&Moves { aim: [0.0, v, 0.0], ..M }.encode()).is_none());
        }
        let mut x = 1u32;
        for _ in 0..20_000 {
            let mut b: Vec<u8> = (0..SIZE)
                .map(|_| {
                    x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (x >> 24) as u8
                })
                .collect();
            b[0] = TAG;
            if let Some(m) = Moves::decode(&b) {
                assert!(m.aim.iter().all(|v| v.abs() <= 60_000.0));
            }
        }
    }

    #[test]
    fn names_match_the_games_known_ones() {
        assert_eq!(UNARMED_BEFORE, 0xA271_9263);
        assert_eq!([UNARMED, UNARMED_BEFORE, 0, 5].map(weapon_or_none), [0, 0, 0, 5]);
        assert_eq!([0, 5].map(weapon_sent), [UNARMED, 5]);
        assert_eq!(name("group_pistol"), 0x18D5_FA97);
        assert_eq!(name("motionstate_crouch_run"), 0x3593_CF09);
        assert_eq!(name("loadout"), 0x0665_32DD);
        assert_eq!(set_with(0x5875_B5DC, name("group_pistol")), Some(0x8DB3_5C42));
        assert_eq!(set_with(0x5DD5_E66D, name("group_rifle")), Some(0xB3D0_0361));
        assert_eq!(set_with(1, name("group_thrown")), None);
        assert!(bullets(name("group_smg")) && !bullets(name("group_thrown")) && !bullets(0));
        assert!(bullets(REVOLVERS));
        assert_eq!(set_with(0x362C_337E, name("group_pistol")), Some(name("lo_mission_default_pistol")));
    }

    #[test]
    fn late_and_lost_messages_dont_matter() {
        let mut f = Feed::default();
        assert_eq!(f.at(500), Moves::default());
        for time in [100, 200, 150, 300, 300] {
            f.add(Moves { time, shots: (time / 100) as u8, ..M });
        }
        assert_eq!(f.0.len(), 3);
        assert_eq!((f.at(250).time, f.at(50).time, f.at(1200).action), (200, 100, A::Scenario));
        assert_eq!(f.at(1400), Moves { time: 300, shots: 3, action: A::None, ..M });
        f.add(Moves { time: 90_000, ..M });
        f.add(Moves { time: 10, ..M });
        assert_eq!((f.0.len(), f.at(10).time), (1, 10));
        f.add(Moves { time: u32::MAX, ..M });
        f.add(Moves { time: 20, ..M });
        assert_eq!(f.at(20).time, 20);
    }

    #[test]
    fn counts_make_up_for_loss_wrap_and_start_over() {
        let mut last = None;
        assert_eq!([200, 203, 203, 2, 250, 251].map(|c| fresh(&mut last, c)), [0, 3, 0, 0, 0, 1]);
        assert_eq!(fresh(&mut Some(254), 3), 5);
    }

    #[test]
    fn each_shot_counts_once_however_it_shows() {
        let (mut s, mut now) = (Shots::default(), 1000.0);
        let mut see = |ammo, firing| {
            now += 16.0;
            s.see(now, 5, ammo, firing);
            s.count
        };
        assert_eq!([see(30, false), see(29, false), see(27, false)], [0, 1, 3]);
        assert_eq!([see(27, true), see(27, true), see(26, false), see(25, false)], [4, 4, 4, 5]);
        assert_eq!([see(60, false), see(0, false)], [5, 5]);
        s.see(5000.0, 6, 90, false);
        assert_eq!(s.count, 5);
        for i in 0..10 {
            s.see(6000.0 + f64::from(i) * 50.0, 7, -1, i > 0);
        }
        assert_eq!(s.count, 8);
    }

    #[test]
    fn one_thing_at_a_time_the_most_telling_first() {
        assert_eq!(choose(&Seen::default()), A::None);
        assert_eq!(choose(&Seen { swim: true, under: true, low: true, ..Seen::default() }), A::Dive);
        assert_eq!(choose(&Seen { ragdoll: true, fall: true, ..Seen::default() }), A::Ragdoll);
        assert_eq!(choose(&Seen { aim: true, low: true, cover: true, ..Seen::default() }), A::Aim);
        assert_eq!(choose(&Seen { scenario: true, low: true, phone: true, ..Seen::default() }), A::Scenario);
        let mut since = None;
        assert_eq!([0.0, 50.0, 100.0, 150.0].map(|t| lasts(&mut since, t != 50.0, t, 50.0)), [false, false, false, true]);
    }

    fn run(s: &mut Show, from: f64, ms: f64, want: Action, ok: impl Fn(f64) -> bool) -> (Vec<(f64, Order)>, Control) {
        let (mut all, mut last, mut t) = (vec![], Control::Free, 0.0);
        while t < ms {
            let (o, c) = s.step(from + t, want, ok(t), 0.0);
            if o != Order::None {
                all.push((t, o));
            }
            (last, t) = (c, t + 10.0);
        }
        (all, last)
    }

    #[test]
    fn an_action_starts_once_and_hands_back() {
        let mut s = Show::default();
        assert_eq!(run(&mut s, 0.0, 100.0, A::None, |_| true), (vec![], Control::Free));
        let (o, c) = run(&mut s, 1000.0, 60_000.0, A::Scenario, |t| t > 300.0);
        assert_eq!((o, c), (vec![(0.0, Order::Start(A::Scenario, 0))], Control::Leave));
        let (o, c) = run(&mut s, 70_000.0, 2000.0, A::None, |_| true);
        assert_eq!((o, c), (vec![(0.0, Order::Stop(A::Scenario))], Control::Leave));
        let (o, c) = run(&mut s, 72_000.0, 1000.0, A::None, |_| true);
        assert_eq!((o, c), (vec![(500.0, Order::Settle)], Control::Free));
        run(&mut s, 80_000.0, 1000.0, A::Scenario, |_| true);
        s.step(82_000.0, A::None, true, 0.0);
        assert_eq!(s.step(82_100.0, A::None, true, 2.0).0, Order::Settle);
        run(&mut s, 90_000.0, 1000.0, A::Scenario, |_| true);
        assert_eq!(s.step(91_000.0, A::Aim, false, 0.0), (Order::Stop(A::Scenario), Control::Place));
        assert_eq!(s.step(91_010.0, A::Aim, true, 0.0), (Order::Start(A::Aim, 0), Control::Place));
    }

    #[test]
    fn who_falls_gets_up_before_anything_else() {
        let mut s = Show { limp: true, ..Show::default() };
        let (o, c) = run(&mut s, 0.0, 5000.0, A::Ragdoll, |t| (100.0..3000.0).contains(&t) || t > 3100.0);
        assert_eq!((o.len(), o[0], c), (2, (0.0, Order::Start(A::Ragdoll, 0)), Control::Leave));
        assert_eq!(o[1], (3000.0, Order::Start(A::Ragdoll, 0)));
        let quiet = (vec![], Control::Leave);
        assert_eq!(run(&mut s, 5000.0, 500.0, A::Aim, |_| true), quiet);
        assert_eq!(run(&mut s, 5500.0, 500.0, A::None, |_| true), quiet);
        assert_eq!(s.step(6000.0, A::Aim, true, 9.0), (Order::None, Control::Leave));
        s.limp = false;
        assert_eq!(s.step(6010.0, A::Aim, true, 0.0), (Order::None, Control::Place));
        assert_eq!(s.step(6020.0, A::Aim, true, 0.0).0, Order::Start(A::Aim, 0));
        let mut s = Show { limp: true, ..Show::default() };
        run(&mut s, 0.0, 1000.0, A::Ragdoll, |_| true);
        assert_eq!(run(&mut s, 1000.0, 3000.0, A::None, |_| true).1, Control::Leave);
        assert_eq!(run(&mut s, 4000.0, 4000.0, A::Crouch, |_| true).0, [(3010.0, Order::Start(A::Crouch, 0))]);
        let mut s = Show { limp: true, ..Show::default() };
        assert_eq!(run(&mut s, 0.0, 1000.0, A::Ragdoll, |_| true).0, []);
        let mut s = Show::default();
        let (o, c) = run(&mut s, 0.0, 10_000.0, A::Ragdoll, |_| false);
        assert_eq!((o.iter().map(|o| o.1).collect::<Vec<_>>(), c), ([0, 1, 0].map(|w| Order::Start(A::Ragdoll, w)).to_vec(), Control::Free));
        assert_eq!(run(&mut s, 10_000.0, 100.0, A::None, |_| true).1, Control::Free);
    }

    #[test]
    fn cover_that_isnt_there_is_tried_twice_and_known() {
        let mut s = Show::default();
        let (o, c) = run(&mut s, 0.0, 2900.0, A::Cover, |_| false);
        assert_eq!((o.len(), c, s.no_cover(2900.0)), (2, Control::Leave, false));
        assert_eq!(run(&mut s, 2900.0, 1000.0, A::Cover, |_| false), (vec![], Control::Free));
        assert!(s.no_cover(3900.0));
        let mut s = Show::default();
        let (o, c) = run(&mut s, 0.0, 60_000.0, A::Cover, |t| t > 600.0);
        assert_eq!((o.len(), c, s.no_cover(60_000.0)), (1, Control::Leave, false));
        assert_eq!(s.step(60_010.0, A::Aim, true, 0.0).0, Order::Stop(A::Cover));
    }

    #[test]
    fn what_doesnt_work_is_tried_another_way_then_given_up() {
        let mut s = Show::default();
        let (o, c) = run(&mut s, 0.0, 60_000.0, A::Scenario, |_| false);
        assert_eq!(o, [(0.0, Order::Start(A::Scenario, 0)), (2500.0, Order::Start(A::Scenario, 1))]);
        assert_eq!(c, Control::Free);
        let mut s = Show::default();
        let (o, c) = run(&mut s, 0.0, 5000.0, A::Crouch, |t| t > 800.0);
        assert_eq!(o, [(0.0, Order::Start(A::Crouch, 0)), (700.0, Order::Start(A::Crouch, 1))]);
        assert_eq!(c, Control::Place);
        let (o, _) = run(&mut s, 5000.0, 1000.0, A::Crouch, |t| t > 500.0);
        assert!(matches!(o[..], [(_, Order::Start(A::Crouch, 1))]), "{o:?}");
        run(&mut s, 6000.0, 500.0, A::None, |_| true);
        assert_eq!(run(&mut s, 7000.0, 500.0, A::Crouch, |_| true).0, [(0.0, Order::Start(A::Crouch, 1))]);
        let mut s = Show::default();
        let (o, c) = run(&mut s, 0.0, 60_000.0, A::Crouch, |_| false);
        assert_eq!((o.len(), c), (6, Control::Free));
    }

    #[test]
    fn a_climb_is_never_repeated_and_always_ends() {
        let mut s = Show::default();
        let (o, c) = run(&mut s, 0.0, 3000.0, A::Climb, |t| t < 1000.0);
        assert_eq!((o.len(), c), (1, Control::Free));
        let (o, c) = run(&mut s, 3000.0, 60_000.0, A::Climb, |_| true);
        assert_eq!((o.len(), o[0].1, c), (1, Order::Stop(A::Climb), Control::Free));
        assert_eq!(run(&mut s, 70_000.0, 1000.0, A::None, |_| true).1, Control::Free);
        let mut s = Show::default();
        assert_eq!(run(&mut s, 0.0, 3000.0, A::Climb, |_| false).1, Control::Leave);
    }

    #[test]
    fn another_scenario_is_started_over_the_first() {
        let mut s = Show::default();
        run(&mut s, 0.0, 5000.0, A::Scenario, |_| true);
        s.restart(5000.0);
        let (o, c) = run(&mut s, 5000.0, 5000.0, A::Scenario, |_| true);
        assert_eq!((o, c), (vec![(0.0, Order::Start(A::Scenario, 0))], Control::Leave));
    }

    #[test]
    fn every_action_gives_the_stand_in_back() {
        for a in ALL {
            for works in [true, false] {
                let mut s = Show::default();
                run(&mut s, 0.0, 4000.0, a, |_| works);
                assert_eq!(run(&mut s, 4000.0, 4000.0, A::None, |_| true).1, Control::Free, "{a:?}");
            }
        }
    }

    #[test]
    fn the_weapon_is_given_once_and_then_drawn() {
        let mut g = Gun::default();
        let mut run = |want, held: &dyn Fn(u32) -> u32| -> Vec<Hand> {
            let t0 = g.again + 1000.0;
            (0..1000).map(|i| g.step(t0 + f64::from(i) * 10.0, want, held(i))).filter(|h| *h != Hand::Keep).collect()
        };
        assert_eq!(run(0, &|_| 0), []);
        assert_eq!(run(5, &|i| if i < 120 { 0 } else { 5 }), [Hand::Give, Hand::Draw, Hand::Draw]);
        let all = run(6, &|_| 5);
        assert_eq!((all.len(), all[0], all[4], all[12]), (13, Hand::Give, Hand::GiveSet, Hand::DrawBest));
        assert_eq!(run(0, &|i| if i < 60 { 5 } else { 0 }), [Hand::PutAway, Hand::PutAway]);
    }

    #[test]
    fn the_gun_stays_up_while_aiming() {
        let from = [0.0; 3];
        let at = |yaw: f32| ahead(from, [0.0, 0.0, yaw], 60.0);
        let last = Some((1000.0, 0.0, at(0.0)));
        assert!(aim_again(None, 0.0, from, 0.0, at(0.0)));
        assert!(!aim_again(last, 3900.0, from, 0.0, at(0.01)));
        assert!(aim_again(last, 4100.0, from, 0.0, at(0.0)));
        assert!(!aim_again(last, 1200.0, from, 0.0, at(0.2)) && aim_again(last, 1300.0, from, 0.0, at(0.2)));
        assert!(aim_again(last, 1150.0, from, 0.0, at(1.5)));
        assert!(aim_again(last, 1300.0, from, 1.0, at(0.0)));
        let last = Some((1000.0, 1.0, at(0.0)));
        assert!(!aim_again(last, 1900.0, from, 1.0, at(0.0)) && aim_again(last, 2100.0, from, 1.0, at(0.0)));
        assert!(distance(ahead(from, [0.0, 0.0, std::f32::consts::FRAC_PI_2], 1.0), [-1.0, 0.0, 0.0]) < 0.001);
        assert!(ahead(from, [0.5, 0.0, 0.0], 1.0)[2] > 0.4);
    }

    #[test]
    fn from_a_moving_car_the_aim_keeps_up_without_being_given_every_frame() {
        let (mut last, mut given) = (None, 0);
        for frame in 0..600 {
            let now = f64::from(frame) * 1000.0 / 60.0;
            let here = [frame as f32 * 0.5, 0.0, 0.0];
            let at = [here[0], 60.0, 0.0];
            if aim_again(last, now, here, 0.0, at) {
                (last, given) = (Some((now, 0.0, at)), given + 1);
            }
        }
        assert!((30..=40).contains(&given), "{given}");
        let mut s = Shots::default();
        assert!(!s.lately(500.0));
        s.see(2000.0, 5, 30, false);
        s.see(2016.0, 5, 29, false);
        assert!(s.lately(2900.0) && !s.lately(3100.0));
    }

    #[test]
    fn a_senseless_aim_is_replaced_by_straight_ahead() {
        let friend = State { pos: [100.0, 100.0, 5.0], ..State::default() };
        assert_eq!(target(&friend, &Moves { aim: [130.0, 100.0, 5.0], ..M }), [130.0, 100.0, 5.0]);
        for aim in [[0.0; 3], [100.0, 100.0, 5.5], [50_000.0, 0.0, 0.0]] {
            assert_eq!(target(&friend, &Moves { aim, ..M }), [100.0, 130.0, 5.5]);
        }
    }
}
