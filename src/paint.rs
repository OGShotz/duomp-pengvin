use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::game::{self, Entity};
use crate::link::Log;

pub const TAG: u8 = 20;
const LOOK: u8 = 1;
const HELD: u8 = 2;

pub const MINE: u16 = 0;
const MOST_ITEMS: usize = 200;
const MOST_LOOKS: usize = 160;
const READ: usize = 512;

const FIT: u64 = 0xF8D9_720A_B963_3C40;
const REMOVE: u64 = 0xBAF4_5734_DD93_7C4E;
const SLOT_OF: &str = "_0xAC7E989CA0303B7A";

const NOT_LOOKS: [u32; 3] = [0x8C57_0222, 0x02C7_19AD, 0xF225_A922];
const PAINTS: [u32; 4] = [0xFDB5_08CB, 0x9685_3611, 0x5A3D_8325, 0x32A8_7BF6];

const REST_MS: f64 = 1500.0;
const ROUND_MS: f64 = 1200.0;
const ROUNDS: u8 = 5;
/// Everything a car needs is given in one go, as the game's own presets do. In pieces, picture after picture, the next
/// ones came while the game was making the car's parts anew on other threads, and both the one and the other ended
/// the game (title+3D430D4, 26 December 2026).
const CALLS: usize = 400;
/// The next car gets its parts this much later.
const GAP_MS: f64 = 100.0;
/// A car is at rest when it was so this long ago as well: the game's threads are through with it by then.
const REST_FOR: Duration = Duration::from_millis(50);
/// New parts that are still loaded hold up no longer than this.
const LOADS_MOST: Duration = Duration::from_secs(5);
const READS: usize = 4;

/// Changing the parts of a car that moves or has someone in it crashed the game (FasterMP, pull request 353 and
/// copy_writable in vehicle_looks.rs, GPL-3.0-or-later): one that doesn't stand empty is looked at again this
/// often, and after so many times only now and then. One that never does keeps its look.
const WAIT_MS: f64 = 1000.0;
const SLOW_MS: f64 = 10_000.0;
const WAITS: u16 = 180;
const STANDS: f32 = 0.15;
const REACH: f32 = 10.0;

static FAILED: Mutex<Option<&str>> = Mutex::new(None);

const FIRST_MS: [f64; 2] = [REST_MS, 2000.0];
const FRIENDS_FIRST_MS: [f64; 2] = [300.0, 1000.0];
const LOOK_MS: f64 = 100.0;
/// Nobody is put into a car whose parts the game is at, but no longer than this after they should be there.
const LANDS_MOST_MS: f64 = 3000.0;
const SETTLE_MS: f64 = 200.0;
const STEADY_MS: f64 = 2000.0;

static HELD_BACK: Mutex<Vec<(Entity, [Option<Duration>; 2])>> = Mutex::new(Vec::new());
fn clock() -> Duration {
    static BEGAN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    #[cfg(test)]
    if let Some(ms) = game::pretend::time().map(|t| t.1) { return Duration::from_secs_f64(ms / 1000.0) }
    BEGAN.get_or_init(Instant::now).elapsed()
}
const FIRST: usize = 0;
pub(crate) const LANDING: usize = 1;

pub(crate) fn hold_back(car: Entity, why: usize, ms: f64) {
    let mut all = HELD_BACK.lock().unwrap_or_else(|e| e.into_inner());
    let now = clock();
    all.retain(|h| h.0 != car && (cfg!(test) || h.1.iter().flatten().any(|t| *t > now)));
    let mut until = [None; 2];
    until[why] = Some(now + Duration::from_millis(ms.max(0.0) as u64));
    all.push((car, until));
}
fn held_back(car: Entity, why: usize) -> bool {
    let all = HELD_BACK.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|h| h.0 == car).and_then(|h| h.1[why]).is_some_and(|t| t > clock())
}
fn let_go(car: Entity) {
    HELD_BACK.lock().unwrap_or_else(|e| e.into_inner()).retain(|h| h.0 != car);
}

/// Since when a car's parts were seen at rest, and since when they were not, and when it was looked at last.
type Rests = Vec<(Entity, Option<Duration>, Duration, Duration)>;
static RESTS: Mutex<Rests> = Mutex::new(Vec::new());
/// `state` is what [`paint_busy`] says of the car.
#[cfg_attr(not(any(target_env = "msvc", target_os = "linux")), allow(dead_code))]
fn at_rest(all: &mut Rests, car: Entity, state: i32, now: Duration) -> bool {
    all.retain(|r| now.saturating_sub(r.3) < LOADS_MOST * 2);
    let i = all.iter().position(|r| r.0 == car).unwrap_or_else(|| {
        all.push((car, None, now, now));
        all.len() - 1
    });
    let r = &mut all[i];
    r.3 = now;
    if state == 0 || state == 1 && now.saturating_sub(r.2) >= LOADS_MOST {
        return now.saturating_sub(*r.1.get_or_insert(now)) >= REST_FOR;
    }
    if r.1.take().is_some() {
        r.2 = now;
    }
    false
}

pub fn busy(car: Entity) -> bool {
    held_back(car, LANDING)
}
pub fn unfitted(car: Entity) -> bool {
    held_back(car, FIRST)
}

#[derive(Clone, Copy)]
pub struct Copied {
    pub key: u16,
    pub car: Entity,
    pub stands: bool,
    pub used: bool,
}

pub fn kit_and_preset(car: Entity) -> Option<(u32, u32)> {
    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    {
        static BASE: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
        let base = (*BASE.get_or_init(|| {
            // SAFETY: as in [`Real::open`].
            crate::world::base().filter(|b| unsafe { paint_check(*b) } == 1)
        }))?;
        let mut out = [0u32; 2];
        // SAFETY: the C side writes these two words, reads with faults caught, and keeps no pointer.
        let r = game::watched("a car's parts", || unsafe { paint_kit(base, &car, out.as_mut_ptr()) }, |r| *r >= 0);
        (r == Some(1)).then_some((out[0], out[1]))
    }
    #[cfg(not(any(target_env = "msvc", target_os = "linux")))]
    {
        let _ = car;
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Look {
    model: u64,
    items: Vec<u32>,
}

impl Look {
    fn sum(&self) -> u32 {
        let all = [self.model as u32, (self.model >> 32) as u32].into_iter().chain(self.items.iter().copied());
        all.flat_map(u32::to_le_bytes).fold(0x811C_9DC5, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
    }

    fn encode(&self, key: u16) -> Vec<u8> {
        let mut b = vec![TAG, LOOK];
        b.extend(key.to_le_bytes());
        b.extend(self.model.to_le_bytes());
        self.items.iter().for_each(|i| b.extend(i.to_le_bytes()));
        b
    }

    fn decode(b: &[u8]) -> Option<(u16, Look)> {
        let (key, b) = b.split_first_chunk()?;
        let (model, b) = b.split_first_chunk()?;
        let (items, odd) = b.as_chunks::<4>();
        if !odd.is_empty() || !(1..=MOST_ITEMS).contains(&items.len()) {
            return None;
        }
        let look = Look { model: u64::from_le_bytes(*model), items: items.iter().map(|i| u32::from_le_bytes(*i)).collect() };
        let fine = look.model != 0 && look.items[0] != 0 && look.items.is_sorted_by(|a, b| a < b);
        fine.then_some((u16::from_le_bytes(*key), look))
    }
}

fn held(looks: &BTreeMap<u16, Theirs>) -> Vec<u8> {
    let mut b = vec![TAG, HELD];
    for (key, t) in looks.iter().take(MOST_LOOKS) {
        b.extend(key.to_le_bytes());
        b.extend(t.look.sum().to_le_bytes());
    }
    b
}

fn read_held(b: &[u8]) -> Option<HashMap<u16, u32>> {
    let (all, odd) = b.as_chunks::<6>();
    (odd.is_empty() && all.len() <= MOST_LOOKS)
        .then(|| all.iter().map(|p| (u16::from_le_bytes([p[0], p[1]]), u32::from_le_bytes([p[2], p[3], p[4], p[5]]))).collect())
}

pub(crate) type Doubt = &'static str;

#[cfg(test)]
pub(crate) fn held_one(key: u16, model: u64, items: Vec<u32>) -> [Vec<u8>; 2] {
    let look = Look { model, items };
    [look.encode(key), held(&BTreeMap::from([(key, Theirs { look, used: 0.0, since: 0.0 })]))]
}

pub(crate) trait Shop {
    fn fitted(&self, car: Entity) -> Result<Option<Vec<(u32, u32)>>, Doubt>;
    fn slot(&self, item: u32) -> u32;
    fn change(&self, car: Entity, item: u32, remove: bool) -> Result<bool, Doubt>;
    fn calm(&self, car: Entity) -> bool;
    fn alone(&self, car: Entity) -> bool;
    /// Whether the game is still at the car's parts: nothing is to be changed then.
    fn at_work(&self, _: Entity) -> Result<bool, Doubt> {
        Ok(false)
    }
    /// The game's threads wait with this car's parts until [`Shop::let_go`]. False when they are at them already.
    fn hold(&self, _: Entity) -> Result<bool, Doubt> {
        Ok(true)
    }
    fn let_go(&self) {}
    fn model(&self, car: Entity) -> Option<u64>;
    fn line(&self, _: Entity) -> String {
        String::new()
    }
    /// The parts the game lists for one place of this car.
    fn options(&self, _: Entity, _place: u32) -> Vec<u32> {
        Vec::new()
    }
}

#[cfg(target_os = "linux")]
use crate::linux::c::{paint_busy, paint_change, paint_check, paint_kit, paint_options, paint_parts, paint_read};
#[cfg(target_env = "msvc")]
unsafe extern "C" {
    fn paint_check(base: usize) -> i32;
    fn paint_read(base: usize, who: &Entity, pairs: *mut u32, capacity: u32) -> i32;
    fn paint_options(base: usize, who: &Entity, place: u32, items: *mut u32, capacity: u32) -> i32;
    fn paint_busy(base: usize, who: &Entity) -> i32;
    fn paint_parts(base: usize, who: &Entity) -> usize;
    fn paint_kit(base: usize, who: &Entity, kit_and_preset: *mut u32) -> i32;
    fn paint_change(base: usize, who: &Entity, commands: &game::ClothingCommands, item: u32, remove: i32) -> i32;
}

#[cfg_attr(not(any(target_env = "msvc", target_os = "linux")), allow(dead_code))]
struct Real {
    base: usize,
    commands: game::ClothingCommands,
}

impl Real {
    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    fn open() -> Result<Real, Doubt> {
        let Some((base, 0x0B06_D000)) = crate::boot::game() else { return Err("this is not the game version it was made for") };
        // SAFETY: boot checked the build and that it is mapped; this compares the bytes of what is used.
        if unsafe { paint_check(base as usize) } != 1 {
            return Err("the game's code for car parts was changed, by another mod or this VODKA version");
        }
        if !game::exists(SLOT_OF) {
            return Err("the script hook doesn't know the function that names a part's place");
        }
        let commands = game::commands(FIT, REMOVE).ok_or("the script hook doesn't hand over the functions that fit parts")?;
        Ok(Real { base: base as usize, commands })
    }
    #[cfg(not(any(target_env = "msvc", target_os = "linux")))]
    fn open() -> Result<Real, Doubt> {
        Err("not built for this")
    }
}

pub fn why_off() -> Option<&'static str> {
    static ASKED: std::sync::OnceLock<Option<Doubt>> = std::sync::OnceLock::new();
    FAILED.lock().unwrap_or_else(|e| e.into_inner()).or_else(|| *ASKED.get_or_init(|| Real::open().err()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Likeness {
    pub sum: u32,
    pub off: Option<usize>,
    pub done: bool,
    pub steady: bool,
}

impl Shop for Real {
    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    fn fitted(&self, car: Entity) -> Result<Option<Vec<(u32, u32)>>, Doubt> {
        let mut pairs = [[0u32; 2]; READ];
        // SAFETY: the C side keeps to this many pairs and keeps no pointer.
        let n = game::watched("a car's parts", || unsafe { paint_read(self.base, &car, pairs.as_mut_ptr().cast(), READ as u32) }, |r| *r >= 0);
        match n.unwrap_or(-1) {
            0 => Ok(None),
            n @ 1.. => Ok(Some(pairs[..n as usize].iter().map(|p| (p[0], p[1])).collect())),
            _ => Err("a car's parts could not be read"),
        }
    }
    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    fn at_work(&self, car: Entity) -> Result<bool, Doubt> {
        // SAFETY: the C side only reads, with faults caught, and keeps no pointer.
        let state = game::watched("a car's parts", || unsafe { paint_busy(self.base, &car) }, |r| *r >= 0).unwrap_or(-1);
        if state < 0 {
            return Err("a car's parts could not be read");
        }
        Ok(!at_rest(&mut RESTS.lock().unwrap_or_else(|e| e.into_inner()), car, state, clock()))
    }
    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    fn hold(&self, car: Entity) -> Result<bool, Doubt> {
        // SAFETY: as in `at_work`.
        let Some(parts @ 1..) = game::watched("a car's parts", || unsafe { paint_parts(self.base, &car) }, |_| true) else { return Ok(false) };
        crate::patch::parts::hold(parts);
        // SAFETY: as in `at_work`.
        let state = game::watched("a car's parts", || unsafe { paint_busy(self.base, &car) }, |r| *r >= 0).unwrap_or(-1);
        if matches!(state, 0 | 1) {
            return Ok(true);
        }
        self.let_go();
        if state < 0 { Err("a car's parts could not be read") } else { Ok(false) }
    }
    fn let_go(&self) {
        crate::patch::parts::hold(0);
    }
    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    fn change(&self, car: Entity, item: u32, remove: bool) -> Result<bool, Doubt> {
        // The hook hides a failed command: it says 1 all the same.
        // SAFETY: on the script thread, for a car this mod made that still exists.
        let r = game::watched("car part", || unsafe { paint_change(self.base, &car, &self.commands, item, remove.into()) }, |_| false);
        r.filter(|r| *r >= 0).map(|r| r > 0).ok_or("fitting a part to a car failed")
    }
    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    fn options(&self, car: Entity, place: u32) -> Vec<u32> {
        static OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        use std::sync::atomic::Ordering::Relaxed;
        if OFF.load(Relaxed) {
            return Vec::new();
        }
        let mut all = [0u32; READ];
        // SAFETY: the C side keeps to this many and keeps no pointer.
        let n = game::watched("the parts a car takes", || unsafe { paint_options(self.base, &car, place, all.as_mut_ptr(), READ as u32) }, |r| *r >= 0).unwrap_or(-1);
        if n < 0 {
            OFF.store(true, Relaxed);
            game::note("race: the game's list of parts can't be read here: race cars stay as they come");
        }
        all[..n.max(0) as usize].to_vec()
    }
    #[cfg(not(any(target_env = "msvc", target_os = "linux")))]
    fn fitted(&self, _: Entity) -> Result<Option<Vec<(u32, u32)>>, Doubt> {
        Ok(None)
    }
    #[cfg(not(any(target_env = "msvc", target_os = "linux")))]
    fn change(&self, _: Entity, _: u32, _: bool) -> Result<bool, Doubt> {
        Err("not built for this")
    }
    fn slot(&self, item: u32) -> u32 {
        let slot = game::call(SLOT_OF, &[item.into()])[0] as u32;
        if slot == u32::MAX || slot == item { 0 } else { slot }
    }
    fn model(&self, car: Entity) -> Option<u64> {
        game::alive(car).then(|| game::model(car))
    }
    fn calm(&self, car: Entity) -> bool {
        const NEEDED: [&str; 2] = ["GET_ENTITY_SPEED", "GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS"];
        if !NEEDED.into_iter().all(game::exists) || !game::alive(car) || crate::cars::in_use(car) || game::hangs_on_a_vehicle(car) || !game::still(car) {
            return false;
        }
        let seats = game::call("GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS", &[car.lo, car.hi])[0] as i32;
        stands(game::unf(game::call("GET_ENTITY_SPEED", &[car.lo, car.hi])[0])) && (-1..=32).contains(&seats)
            && (game::DRIVER..seats.max(1)).all(|s| game::in_seat(car, s).is_none())
    }
    fn line(&self, car: Entity) -> String {
        let seats = game::call("GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS", &[car.lo, car.hi])[0] as i32;
        format!("in use {}, hangs {}, still {}, speed {:.2}, seats {seats}, inside {}", crate::cars::in_use(car), game::hangs_on_a_vehicle(car), game::still(car),
            game::speed(car), game::everyone_in(car).len())
    }
    fn alone(&self, car: Entity) -> bool {
        if !["GET_VEHICLE_PED_IS_ENTERING", "GET_SEAT_PED_IS_TRYING_TO_ENTER"].into_iter().all(game::exists) {
            return false;
        }
        let at = game::position(car);
        !game::peds().into_iter().any(|p| crate::motion::distance(game::position(p), at) < REACH && game::entering(p).is_some_and(|c| c.0 == car))
    }
}

fn stands(speed: f32) -> bool {
    (0.0..STANDS).contains(&speed)
}

struct Ours {
    car: Entity,
    seen: Option<(Look, f64)>,
    look: Option<Look>,
    read_at: f64,
}

struct Theirs {
    look: Look,
    used: f64,
    since: f64,
}

struct Fit {
    sum: u32,
    due: f64,
    rounds: u8,
    orders: VecDeque<(u32, bool)>,
    matched: bool,
    gave_up: bool,
    waits: u16,
    given: Vec<(u32, bool)>,
    landing: Option<f64>,
    had: Option<Vec<(u32, u32)>>,
    off: Option<usize>,
}

impl Fit {
    fn new(sum: u32, due: f64) -> Fit {
        Fit { sum, due, rounds: 0, orders: VecDeque::new(), matched: false, gave_up: false, waits: 0, given: Vec::new(), landing: None, had: None, off: None }
    }

    fn stop(&mut self, now: f64, first: bool) {
        if !self.orders.is_empty() {
            self.orders.clear();
            self.rounds = self.rounds.saturating_sub(1);
        }
        if !self.given.is_empty() {
            (self.landing, self.due) = (Some(now + ROUND_MS), now + LOOK_MS);
            return;
        }
        self.waits = self.waits.saturating_add(1);
        self.due = now + if first { LOOK_MS } else if self.waits < WAITS { WAIT_MS } else { SLOW_MS };
    }
}

#[derive(Default)]
pub struct Paint {
    shop: Option<Real>,
    ours: BTreeMap<u16, Ours>,
    sent: HashMap<u16, (u32, f64)>,
    held: Option<(HashMap<u16, u32>, f64)>,
    theirs: BTreeMap<u16, Theirs>,
    fits: HashMap<Entity, Fit>,
    born: HashMap<Entity, f64>,
    slots: HashMap<u32, u32>,
    read_at: f64,
    send_at: f64,
    say_at: f64,
    next_at: f64,
}

fn orders(want: &[u32], have: &[(u32, u32)], slot: &mut impl FnMut(u32) -> u32) -> VecDeque<(u32, bool)> {
    let looks = |s: u32| s != 0 && !NOT_LOOKS.contains(&s);
    let wanted: Vec<(u32, u32)> = want.iter().map(|i| (slot(*i), *i)).collect();
    let (there, full): (HashSet<u32>, HashSet<u32>) = (have.iter().map(|h| h.1).collect(), wanted.iter().map(|w| w.0).collect());
    let mut list: Vec<(u32, u32)> = wanted.into_iter().filter(|w| looks(w.0) && !there.contains(&w.1)).collect();
    list.sort_by_key(|w| !PAINTS.contains(&w.0));
    let mut all: VecDeque<_> = list.into_iter().map(|w| (w.1, false)).collect();
    if !full.contains(&0) {
        all.extend(have.iter().filter(|h| looks(h.0) && !full.contains(&h.0)).map(|h| (h.1, true)));
    }
    all
}

/// The places of a car that make it faster, stop it better or hold it on the road. As Kerosene's Full Upgrade has it
/// (src/vehshop.cpp, MIT): not the nitrous, the weight, the drive and the whole builds.
const UPGRADES: [u32; 14] = [
    0x1324_C9DA, 0x3A25_339A, 0x03BC_4FB4, 0xE6DE_018F, 0xFB1F_80FF, 0xC496_B855, 0xDA2A_A669, 0xBA5D_EDEE,
    0x8A4A_3454, 0x235E_97C9, 0x3BE3_6A74, 0x2163_7767, 0x895F_E9CB, 0x3850_B474,
];
/// The stage of the engine and gearbox parts, from their names in the game.
const STAGES: [(u32, u8); 39] = [
    (0x04BF_7D0E, 3), (0x05F7_B77F, 4), (0x1046_941C, 2), (0x11ED_CF6B, 3), (0x194A_586E, 3), (0x1D07_C02C, 1), (0x1E89_30A1, 1),
    (0x202B_6BE6, 2), (0x20D4_DD0A, 3), (0x2711_E7F7, 3), (0x2894_C4FC, 4), (0x2D58_8206, 4), (0x31CA_7EF5, 2), (0x5523_1E1C, 3),
    (0x71F2_D7BB, 1), (0x77B1_96AF, 1), (0x7887_1B1F, 3), (0x83FD_8E1A, 4), (0x84E1_FD99, 2), (0x86E8_37E1, 4), (0x86EB_3522, 2),
    (0x93CC_2DB7, 3), (0xA063_46E5, 2), (0xA413_6F72, 3), (0xA644_5F6C, 1), (0xA807_62F2, 2), (0xAD4B_8624, 1), (0xAF00_83DC, 4),
    (0xB278_0ACF, 2), (0xB46A_82A2, 4), (0xC0B2_2743, 1), (0xC2FB_98DA, 3), (0xD11F_CC53, 1), (0xD4AA_3C37, 4), (0xDF3A_6888, 2),
    (0xE138_DC3E, 1), (0xEE81_5092, 4), (0xEFEB_79A3, 2), (0xFB58_1211, 1),
];
/// The best of the parts for one place: the highest stage, or else the last the game lists.
fn best(parts: &[u32]) -> Option<u32> {
    let stage = |p: u32| STAGES.iter().find(|s| s.0 == p).map(|s| s.1);
    parts.iter().copied().filter(|p| stage(*p).is_some()).max_by_key(|p| stage(*p)).or(parts.last().copied())
}

/// What a race car is to be like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wanted {
    AsItComes,
    Upgraded,
}

const DRESS_MOST_MS: f64 = 6000.0;
const DRESS_ROUNDS: u8 = 3;

/// Fits a car this mod has just made, before anybody sits in it: the parts of a car that moves or has someone in it
/// can't be changed without the game failing.
#[derive(Debug)]
pub struct Dress {
    want: Wanted,
    began: Option<f64>,
    due: f64,
    rounds: u8,
    orders: VecDeque<(u32, bool)>,
    done: bool,
}
impl Dress {
    pub fn new(want: Wanted) -> Dress {
        Dress { done: want == Wanted::AsItComes, want, began: None, due: 0.0, rounds: 0, orders: VecDeque::new() }
    }

    /// Whether the car is ready to be sat in.
    pub fn step(&mut self, now: f64, car: Entity) -> bool {
        if self.done {
            return true;
        }
        match Real::open() {
            Ok(shop) => self.with(now, car, &shop),
            Err(why) => {
                game::note(&format!("race: the car stays as it comes: {why}"));
                self.done = true;
                true
            }
        }
    }

    fn with(&mut self, now: f64, car: Entity, shop: &impl Shop) -> bool {
        let began = *self.began.get_or_insert(now);
        if now - began > DRESS_MOST_MS {
            game::note("race: the car's parts took too long, it is driven as it is");
            self.done = true;
            return true;
        }
        if now < self.due || !shop.calm(car) {
            return false;
        }
        match shop.at_work(car) {
            Ok(false) => {}
            Ok(true) => return false,
            Err(why) => {
                game::note(&format!("race: {why}"));
                self.done = true;
                return true;
            }
        }
        if self.orders.is_empty() {
            let Ok(Some(have)) = shop.fitted(car) else {
                self.due = now + LOOK_MS;
                return false;
            };
            let missing: VecDeque<(u32, bool)> = match self.want {
                Wanted::AsItComes => VecDeque::new(),
                Wanted::Upgraded => UPGRADES.iter().filter_map(|p| best(&shop.options(car, *p))).filter(|i| !have.iter().any(|h| h.1 == *i)).map(|i| (i, false)).collect(),
            };
            if missing.is_empty() || self.rounds == DRESS_ROUNDS {
                game::note(&format!("race: the car has its parts, {} missing, after {:.0} ms", missing.len(), now - began));
                self.done = true;
                return true;
            }
            self.rounds += 1;
            self.orders = missing;
        }
        if !shop.alone(car) {
            return false;
        }
        if !shop.hold(car).unwrap_or(false) {
            return false;
        }
        hold_back(car, LANDING, ROUND_MS);
        for _ in 0..CALLS {
            let Some((item, remove)) = self.orders.pop_front() else { break };
            match shop.change(car, item, remove) {
                Ok(true) => {}
                Ok(false) => self.orders.clear(),
                Err(why) => {
                    shop.let_go();
                    game::note(&format!("race: {why}"));
                    self.done = true;
                    return true;
                }
            }
        }
        shop.let_go();
        // They show some pictures later. Then it is looked at what is still missing.
        self.due = now + if self.orders.is_empty() { 700.0 } else { 0.0 };
        false
    }
}

impl Paint {
    pub fn hear(&mut self, now: f64, p: &[u8]) {
        match p {
            [TAG, LOOK, rest @ ..] => {
                let Some((key, look)) = Look::decode(rest) else { return };
                let since = self.theirs.get(&key).filter(|t| t.look == look).map_or(now, |t| t.since);
                self.theirs.insert(key, Theirs { look, used: now, since });
                if self.theirs.len() > MOST_LOOKS
                    && let Some(old) = self.theirs.iter().min_by(|a, b| a.1.used.total_cmp(&b.1.used)).map(|t| *t.0)
                {
                    self.theirs.remove(&old);
                }
            }
            [TAG, HELD, rest @ ..] => {
                if let Some(h) = read_held(rest) {
                    self.held = Some((h, now));
                }
            }
            _ => {}
        }
    }

    pub fn run(&mut self, now: f64, cars: &[(u16, Entity)], copies: &[Copied], log: &Log) -> Vec<Vec<u8>> {
        self.with_shop(log, |p, s| p.step(now, s, cars, copies, log))
    }
    pub fn look_at_ours(&mut self, now: f64, cars: &[(u16, Entity)], log: &Log) {
        self.with_shop(log, |p, s| p.read(now, s, cars).map(|()| Vec::new()));
    }
    pub fn fit_theirs(&mut self, now: f64, copies: &[Copied], own: &Paint, mine: bool, log: &Log) -> Vec<Vec<u8>> {
        self.with_shop(log, |p, s| {
            p.fit(now, s, copies, log)?;
            Ok(p.outgoing_of(now, &own.ours, mine))
        })
    }

    fn with_shop(&mut self, log: &Log, work: impl FnOnce(&mut Paint, &dyn Shop) -> Result<Vec<Vec<u8>>, Doubt>) -> Vec<Vec<u8>> {
        if FAILED.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            return Vec::new();
        }
        let shop = match self.shop.take() {
            Some(s) => Ok(s),
            None => Real::open(),
        };
        match shop.and_then(|s| work(self, &s).map(|p| (s, p))) {
            Ok((s, packets)) => {
                self.shop = Some(s);
                packets
            }
            Err(why) => {
                log(&format!("car colours: off until the game is started again: {why}"));
                *FAILED.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
                Vec::new()
            }
        }
    }

    pub(crate) fn step(&mut self, now: f64, shop: &(impl Shop + ?Sized), cars: &[(u16, Entity)], copies: &[Copied], log: &Log) -> Result<Vec<Vec<u8>>, Doubt> {
        self.read(now, shop, cars)?;
        self.fit(now, shop, copies, log)?;
        Ok(self.outgoing(now))
    }

    fn read(&mut self, now: f64, shop: &(impl Shop + ?Sized), cars: &[(u16, Entity)]) -> Result<(), Doubt> {
        if now < self.read_at || !crate::turns::may(crate::turns::Job::Paint) {
            return Ok(());
        }
        self.read_at = now + 25.0;
        let keys: HashSet<u16> = cars.iter().map(|c| c.0).collect();
        self.ours.retain(|k, _| *k == MINE || keys.contains(k));
        for (key, car) in cars {
            let o = self.ours.entry(*key).or_insert(Ours { car: *car, seen: None, look: None, read_at: 0.0 });
            if o.car != *car {
                (o.car, o.seen, o.look, o.read_at) = (*car, None, None, 0.0);
            }
        }
        let mut due: Vec<(u16, f64)> = cars.iter().map(|c| (c.0, self.ours[&c.0].read_at)).filter(|c| now >= c.1).collect();
        due.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (key, _) in due.into_iter().take(READS) {
            let Some(o) = self.ours.get_mut(&key) else { continue };
            let (gap, sure) = if key == MINE { (150.0, 120.0) } else { (500.0, 400.0) };
            o.read_at = now + if o.look.is_some() { 1000.0 } else { gap };
            let Some(model) = shop.model(o.car) else { continue };
            let Some(fitted) = shop.fitted(o.car)? else { continue };
            let mut items: Vec<u32> = fitted.iter().filter(|f| f.1 != 0 && !NOT_LOOKS.contains(&f.0)).map(|f| f.1).collect();
            items.sort_unstable();
            items.dedup();
            if items.is_empty() || items.len() > MOST_ITEMS || model == 0 {
                continue;
            }
            let look = Look { model, items };
            match &o.seen {
                Some((was, since)) if *was == look => {
                    if now - since >= sure && o.look.as_ref() != Some(&look) {
                        o.look = Some(look);
                    }
                }
                _ => o.seen = Some((look, now)),
            }
        }
        Ok(())
    }

    fn outgoing(&mut self, now: f64) -> Vec<Vec<u8>> {
        let ours = std::mem::take(&mut self.ours);
        let out = self.outgoing_of(now, &ours, true);
        self.ours = ours;
        out
    }
    fn outgoing_of(&mut self, now: f64, ours: &BTreeMap<u16, Ours>, mine: bool) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        if now >= self.say_at {
            self.say_at = now + 1000.0;
            out.push(held(&self.theirs));
        }
        let Some((has, _)) = self.held.as_ref().filter(|h| now - h.1 < 5000.0) else { return out };
        if now >= self.send_at {
            self.sent.retain(|k, _| ours.contains_key(k));
            let next = ours.iter().filter(|o| mine || *o.0 != MINE).filter_map(|(k, o)| {
                let l = o.look.as_ref()?;
                let sum = l.sum();
                let at = self.sent.get(k).filter(|s| s.0 == sum).map_or(f64::MIN, |s| s.1);
                (now - at > 2000.0 && has.get(k) != Some(&sum)).then_some((at, *k, sum, l))
            }).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, key, sum, l)) = next {
                self.send_at = now + 30.0;
                self.sent.insert(key, (sum, now));
                out.push(l.encode(key));
            }
        }
        out
    }

    fn fit(&mut self, now: f64, shop: &(impl Shop + ?Sized), copies: &[Copied], log: &Log) -> Result<(), Doubt> {
        let here: HashSet<Entity> = copies.iter().map(|c| c.car).collect();
        self.born.retain(|e, _| here.contains(e));
        self.fits.retain(|e, _| here.contains(e));
        let friend_sends = self.held.as_ref().is_some_and(|h| now - h.1 < 5000.0);
        let (mut calls, mut looks, mut asked) = (CALLS, READS, false);
        for c in copies {
            let (key, car) = (&c.key, &c.car);
            let [rest, begin_by] = if *key == MINE { FRIENDS_FIRST_MS } else { FIRST_MS };
            let new = !self.born.contains_key(car);
            let born = *self.born.entry(*car).or_insert(now);
            if new && c.stands && if *key == MINE { friend_sends } else { self.theirs.contains_key(key) } {
                hold_back(*car, FIRST, begin_by);
            }
            let Some(t) = self.theirs.get_mut(key) else { continue };
            t.used = now;
            let sum = t.look.sum();
            let f = self.fits.entry(*car).or_insert_with(|| Fit::new(sum, born + rest));
            if f.sum != sum {
                let landed = f.given.is_empty();
                *f = Fit::new(sum, if landed { born + rest } else { now + ROUND_MS });
            }
            if f.gave_up || now < f.due || looks == 0 || shop.model(*car) != Some(t.look.model) {
                continue;
            }
            let slots = &mut self.slots;
            if slots.len() > 4096 {
                slots.clear();
            }
            let mut missing = |have: &[(u32, u32)]| {
                slots.extend(have.iter().map(|h| (h.1, h.0)));
                orders(&t.look.items, have, &mut |i| *slots.entry(i).or_insert_with(|| shop.slot(i)))
            };
            if let Some(until) = f.landing {
                looks -= 1;
                let have = shop.fitted(*car)?.unwrap_or_default();
                let there: HashSet<u32> = have.iter().map(|h| h.1).collect();
                let landed = f.given.iter().all(|(i, off)| there.contains(i) != *off);
                let at_work = shop.at_work(*car)?;
                if landed || at_work {
                    hold_back(*car, LANDING, SETTLE_MS);
                }
                if (landed || now >= until) && (!at_work || now >= until + LANDS_MOST_MS) {
                    f.off = (!have.is_empty()).then(|| missing(&have).len());
                    f.matched = f.off == Some(0);
                    if f.matched && *key == MINE {
                        log(&format!("car colours: the friend's car is like theirs, {} parts", t.look.items.len()));
                    }
                    f.due = if f.matched { now + 5000.0 } else { until.max(now + SETTLE_MS) };
                    f.given.clear();
                    f.landing = None;
                } else {
                    f.due = now + LOOK_MS;
                }
                continue;
            }
            if calls < CALLS || now < self.next_at {
                continue;
            }
            looks -= 1;
            let first = now < born + begin_by;
            let late = c.used && !first && f.given.is_empty();
            if !c.stands || late || !shop.calm(*car) {
                if *key == MINE && !c.used {
                    crate::arms::told("car colours: the friend's isn't to be changed now", &shop.line(*car));
                }
                if *key == MINE && !first && f.given.is_empty() && let Some(have) = shop.fitted(*car)?.filter(|h| !h.is_empty()) {
                    f.off = Some(missing(&have).len());
                    f.matched = f.off == Some(0);
                }
                f.stop(now, first);
                continue;
            }
            if shop.at_work(*car)? {
                f.due = now + 25.0;
                continue;
            }
            f.waits = 0;
            if f.orders.is_empty() {
                let Some(have) = shop.fitted(*car)? else {
                    f.due = now + if first { LOOK_MS } else { 1000.0 };
                    continue;
                };
                if *key == MINE && first && f.had.as_ref() != Some(&have) {
                    (f.had, f.due) = (Some(have), now + LOOK_MS);
                    continue;
                }
                f.orders = missing(&have);
                f.off = Some(f.orders.len());
                if f.orders.is_empty() {
                    if !f.matched && *key == MINE {
                        log(&format!("car colours: the friend's car is like theirs, {} parts", t.look.items.len()));
                    }
                    (f.matched, f.due) = (true, now + 5000.0);
                    let_go(*car);
                    continue;
                }
                f.matched = false;
                if f.rounds >= ROUNDS {
                    f.gave_up = true;
                    let some: Vec<String> = f.orders.iter().take(6)
                        .map(|(i, off)| format!("{}{i:08X} in {:08X}", if *off { "-" } else { "+" }, slots.get(i).copied().unwrap_or(0))).collect();
                    log(&format!("car colours: car {key} model {:016X} still differs in {} of {} parts: {}", t.look.model, f.orders.len(),
                        t.look.items.len(), some.join(", ")));
                    f.orders.clear();
                    let_go(*car);
                    continue;
                }
                f.rounds += 1;
            }
            if std::mem::replace(&mut asked, true) {
                continue;
            }
            if !shop.alone(*car) {
                if *key == MINE {
                    crate::arms::told("car colours: someone is on the way into the friend's", &shop.line(*car));
                }
                f.stop(now, first);
                continue;
            }
            if !shop.hold(*car)? {
                f.due = now + 25.0;
                continue;
            }
            hold_back(*car, LANDING, ROUND_MS);
            self.next_at = now + GAP_MS;
            while calls > 0 && let Some((item, remove)) = f.orders.pop_front() {
                calls -= 1;
                match shop.change(*car, item, remove) {
                    Ok(true) => f.given.push((item, remove)),
                    Ok(false) => f.orders.clear(),
                    Err(why) => {
                        shop.let_go();
                        return Err(why);
                    }
                }
            }
            shop.let_go();
            if f.orders.is_empty() {
                if *key == MINE {
                    let some: Vec<String> = f.given.iter().take(12).map(|(i, off)| format!("{}{i:08X} in {:08X}", if *off { "-" } else { "+" }, slots.get(i).copied().unwrap_or(0))).collect();
                    crate::arms::told("car colours: a round for the friend's", &format!("{} of 5, {} given: {}", f.rounds, f.given.len(), some.join(", ")));
                }
                (f.landing, f.due) = (Some(now + ROUND_MS), now + LOOK_MS);
            }
        }
        Ok(())
    }

    pub fn told_of(&self) -> Option<u64> {
        self.theirs.get(&MINE).map(|t| t.look.model)
    }

    pub fn likeness(&self, now: f64, car: Entity) -> Option<Likeness> {
        let (t, f) = (self.theirs.get(&MINE)?, self.fits.get(&car)?);
        let sum = t.look.sum();
        (f.sum == sum).then_some(Likeness { sum, off: f.off, done: f.matched || f.gave_up, steady: now - t.since >= STEADY_MS })
    }

    pub fn line(&self) -> String {
        let on = match why_off() {
            Some(why) => return format!("car colours: off, {why}"),
            None if self.shop.is_some() => "on",
            None => "not running",
        };
        let count = |what: fn(&Fit) -> bool| self.fits.values().filter(|f| what(f)).count();
        format!("car colours: {on}  read {} of {}  friend holds {}  heard {}  copies alike {} of {}  given up {}",
            self.ours.values().filter(|o| o.look.is_some()).count(), self.ours.len(), self.held.as_ref().map_or(0, |h| h.0.len()),
            self.theirs.len(), count(|f| f.matched), self.fits.len(), count(|f| f.gave_up))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::sync::Arc;

    fn e(n: u64) -> Entity {
        Entity { lo: n, hi: 1 }
    }
    fn quiet() -> Log {
        Arc::new(|_| {})
    }

    fn parked(key: u16, n: u64) -> Copied {
        Copied { key, car: e(n), stands: true, used: false }
    }

    const SLOTS: u32 = 150;

    #[derive(Default)]
    struct Garage {
        cars: RefCell<HashMap<Entity, BTreeMap<u32, u32>>>,
        refuses: Vec<u32>,
        calls: Cell<usize>,
        breaks: bool,
        taken: RefCell<HashSet<Entity>>,
        near: RefCell<HashSet<Entity>>,
        scans: Cell<usize>,
        lost: bool,
    }
    impl Garage {
        fn car(&self, n: u64, kind: u32) {
            self.cars.borrow_mut().insert(e(n), (1..=SLOTS).map(|s| (s, s * 1000 + kind)).collect());
        }
        fn set(&self, n: u64, slot: u32, item: u32) {
            self.cars.borrow_mut().get_mut(&e(n)).unwrap().insert(slot, item);
        }
        fn same(&self, a: u64, b: u64) -> bool {
            self.cars.borrow()[&e(a)] == self.cars.borrow()[&e(b)]
        }
    }
    impl Shop for Garage {
        fn fitted(&self, car: Entity) -> Result<Option<Vec<(u32, u32)>>, Doubt> {
            if self.breaks {
                return Err("broken");
            }
            Ok(self.cars.borrow().get(&car).map(|c| c.iter().map(|(s, i)| (*s, *i)).collect()))
        }
        fn slot(&self, item: u32) -> u32 {
            item / 1000
        }
        fn change(&self, car: Entity, item: u32, remove: bool) -> Result<bool, Doubt> {
            assert!(self.calm(car), "never changed while it moves or has someone in it");
            assert!(!self.near.borrow().contains(&car), "nor while someone gets in");
            self.calls.set(self.calls.get() + 1);
            if self.lost {
                return Ok(true);
            }
            let mut cars = self.cars.borrow_mut();
            let c = cars.get_mut(&car).unwrap();
            if remove {
                assert_eq!(c.remove(&self.slot(item)), Some(item), "only what is fitted comes off");
            } else if !self.refuses.contains(&item) {
                c.insert(self.slot(item), item);
            }
            Ok(true)
        }
        fn calm(&self, car: Entity) -> bool {
            !self.taken.borrow().contains(&car)
        }
        fn alone(&self, car: Entity) -> bool {
            self.scans.set(self.scans.get() + 1);
            !self.near.borrow().contains(&car)
        }
        fn model(&self, car: Entity) -> Option<u64> {
            self.cars.borrow().contains_key(&car).then_some(7)
        }
    }

    #[test]
    fn a_race_car_gets_the_best_part_of_each_place_before_it_is_ready() {
        struct Shopped(Garage);
        impl Shop for Shopped {
            fn fitted(&self, car: Entity) -> Result<Option<Vec<(u32, u32)>>, Doubt> { self.0.fitted(car) }
            fn slot(&self, item: u32) -> u32 { self.0.slot(item) }
            fn change(&self, car: Entity, item: u32, _: bool) -> Result<bool, Doubt> {
                let place = if STAGES.iter().any(|s| s.0 == item) { UPGRADES[0] } else { UPGRADES[1] };
                assert!(self.0.calm(car));
                self.0.calls.set(self.0.calls.get() + 1);
                if !self.0.refuses.contains(&item) { self.0.cars.borrow_mut().get_mut(&car).unwrap().insert(place, item); }
                Ok(true)
            }
            fn calm(&self, car: Entity) -> bool { self.0.calm(car) }
            fn alone(&self, car: Entity) -> bool { self.0.alone(car) }
            fn model(&self, car: Entity) -> Option<u64> { self.0.model(car) }
            fn options(&self, _: Entity, place: u32) -> Vec<u32> {
                // Three stages of the engine in no order, and brakes without a stage.
                if place == UPGRADES[0] { vec![0x1046_941C, 0x05F7_B77F, 0x04BF_7D0E] } else if place == UPGRADES[1] { vec![11, 12, 13] } else { Vec::new() }
            }
        }
        for (refuses, taken) in [(vec![], false), (vec![13], false), (vec![], true)] {
            let bad = !refuses.is_empty();
            let s = Shopped(Garage { refuses, ..Garage::default() });
            s.0.car(1, 1);
            if taken { s.0.taken.borrow_mut().insert(e(1)); }
            let mut d = Dress::new(Wanted::Upgraded);
            let ready = (0..1000).map(|i| f64::from(i) * 16.0).find(|t| d.with(*t, e(1), &s)).expect("it never waits for ever");
            let has = |p: usize| s.0.cars.borrow()[&e(1)].get(&UPGRADES[p]).copied();
            assert_eq!((has(0), has(1)), if taken { (None, None) } else { (Some(0x05F7_B77F), (!bad).then_some(13)) });
            assert!(if taken { ready > DRESS_MOST_MS } else { ready < 3000.0 }, "{ready}");
            assert!(s.0.calls.get() <= 4);
        }
        assert!(Dress::new(Wanted::AsItComes).with(0.0, e(9), &Garage::default()) || Dress::new(Wanted::AsItComes).step(0.0, e(9)));
    }

    fn play(a: &mut Paint, b: &mut Paint, g: &Garage, ms: std::ops::Range<u32>, cars: &[(u16, Entity)], copies: &[Copied], mut keep: impl FnMut() -> bool) {
        for t in ms.step_by(16) {
            let (now, before, scans) = (f64::from(t), g.calls.get(), g.scans.get());
            for p in a.step(now, g, cars, &[], &quiet()).unwrap() {
                assert!(p.len() < 1000);
                if keep() {
                    b.hear(now, &p);
                }
            }
            for p in b.step(now, g, &[], copies, &quiet()).unwrap() {
                assert!(p.len() < 1000);
                if keep() {
                    a.hear(now, &p);
                }
            }
            assert!(g.calls.get() - before <= CALLS);
            assert!(g.scans.get() - scans <= 1, "everybody is asked once a frame at most");
            assert!(g.scans.get() == scans || g.calls.get() > before || !g.near.borrow().is_empty(), "and only for a part that is changed");
        }
    }

    #[test]
    fn each_of_several_friends_gets_the_looks_they_lack_and_the_cars_are_read_once() {
        let g = Garage::default();
        let mut cars = Vec::new();
        for n in 0..20u64 {
            g.car(n, n as u32 % 9);
            cars.push((n as u16, e(n)));
        }
        for f in 1..=3u64 {
            (0..20).for_each(|n| g.car(f * 1000 + n, 20));
        }
        let (mut own, mut here) = (Paint::default(), [0; 3].map(|_| Paint::default()));
        let mut there = [0; 3].map(|_| Paint::default());
        let mut sent = [0; 3];
        for t in (0..40_000).step_by(16) {
            let now = f64::from(t);
            own.read(now, &g, &cars).unwrap();
            for f in 0..3 {
                if f == 2 && t < 20_000 {
                    continue;
                }
                let copies: Vec<Copied> = (0..20).map(|n| parked(n as u16, (f as u64 + 1) * 1000 + n)).collect();
                here[f].fit(now, &g, &[], &quiet()).unwrap();
                for p in here[f].outgoing_of(now, &own.ours, f != 1) {
                    sent[f] += 1;
                    there[f].hear(now, &p);
                }
                for p in there[f].step(now, &g, &[], &copies, &quiet()).unwrap() {
                    here[f].hear(now, &p);
                }
            }
        }
        for f in 1..=3u64 {
            let wrong: Vec<u64> = (0..20).filter(|n| !g.same(*n, f * 1000 + n)).collect();
            assert_eq!(wrong, if f == 2 { vec![u64::from(MINE)] } else { vec![] }, "friend {f}");
        }
        assert!(sent.iter().all(|n| *n < 100), "{sent:?}");
    }

    #[test]
    fn a_street_of_cars_ends_up_the_same_though_packets_are_lost() {
        let g = Garage::default();
        let (mut cars, mut copies) = (Vec::new(), Vec::new());
        for n in 0..60u64 {
            g.car(n, n as u32 % 9);
            g.car(1000 + n, 20);
            g.set(1000 + n, 151, 151_001);
            cars.push((n as u16, e(n)));
            copies.push(parked(n as u16, 1000 + n));
        }
        let mut x = 1u32;
        let (mut a, mut b) = (Paint::default(), Paint::default());
        play(&mut a, &mut b, &g, 0..30_000, &cars, &copies, || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 16) % 5 < 3
        });
        assert!((0..60).all(|n| g.same(n, 1000 + n)));
        let calls = g.calls.get();
        g.set(5, 3, 3008);
        play(&mut a, &mut b, &g, 30_000..45_000, &cars, &copies, || true);
        assert!(g.same(5, 1005));
        assert_eq!(g.calls.get(), calls + 1);
        g.set(1005, 3, 3001);
        play(&mut a, &mut b, &g, 45_000..55_000, &cars, &copies, || true);
        assert!(g.same(5, 1005));
    }

    #[test]
    fn refused_parts_leave_the_cars_own_and_it_stops_trying() {
        let g = Garage { refuses: vec![1001], ..Garage::default() };
        g.car(1, 1);
        g.car(2, 2);
        let (mut a, mut b) = (Paint::default(), Paint::default());
        play(&mut a, &mut b, &g, 0..20_000, &[(MINE, e(1))], &[parked(MINE, 2)], || true);
        let calls = g.calls.get();
        assert_eq!(calls, SLOTS as usize + usize::from(ROUNDS) - 1);
        assert_eq!(g.cars.borrow()[&e(2)][&1], 1002, "its own body stays");
        play(&mut a, &mut b, &g, 20_000..30_000, &[(MINE, e(1))], &[parked(MINE, 2)], || true);
        assert_eq!(g.calls.get(), calls);
        g.set(2, 1, 1001);
        assert!(g.same(1, 2), "all else is right");
    }

    #[test]
    fn a_car_that_moves_or_has_someone_in_it_waits_and_is_fitted_once_it_stands_empty() {
        let g = Garage::default();
        g.car(1, 1);
        g.car(2, 2);
        g.taken.borrow_mut().insert(e(2));
        let (mut a, mut b) = (Paint::default(), Paint::default());
        play(&mut a, &mut b, &g, 0..200_000, &[(MINE, e(1))], &[parked(MINE, 2)], || true);
        assert_eq!(g.calls.get(), 0, "it keeps its look");
        assert!(b.fits[&e(2)].waits >= WAITS && b.fits[&e(2)].due > 200_000.0);
        assert_eq!((b.fits.len(), b.born.len()), (1, 1));
        g.taken.borrow_mut().clear();
        play(&mut a, &mut b, &g, 200_000..216_000, &[(MINE, e(1))], &[parked(MINE, 2)], || true);
        assert!(g.same(1, 2) && b.fits[&e(2)].waits == 0);
    }

    #[test]
    fn someone_getting_in_halfway_stops_it_at_once_and_costs_no_round() {
        let g = Garage::default();
        g.car(1, 1);
        g.car(2, 2);
        let (mut a, mut b) = (Paint::default(), Paint::default());
        let mut t = 0;
        while g.calls.get() == 0 {
            play(&mut a, &mut b, &g, t..t + 16, &[(MINE, e(1))], &[parked(MINE, 2)], || true);
            t += 16;
        }
        assert_eq!(g.calls.get(), SLOTS as usize, "all in one go");
        for n in 0..20 {
            g.taken.borrow_mut().insert(e(2));
            g.set(1, 5, 5003 + n);
            let calls = g.calls.get();
            play(&mut a, &mut b, &g, t..t + 1600, &[(MINE, e(1))], &[parked(MINE, 2)], || true);
            assert_eq!(g.calls.get(), calls);
            g.taken.borrow_mut().clear();
            t += 1600;
            if !g.same(1, 2) {
                play(&mut a, &mut b, &g, t..t + 1100, &[(MINE, e(1))], &[parked(MINE, 2)], || true);
                t += 1104;
            }
        }
        assert!(g.same(1, 2) && !b.fits[&e(2)].gave_up);
    }

    /// A game that takes its time over a car's parts, on threads of its own, and ends when it is disturbed.
    struct Slow {
        g: Garage,
        frame: Cell<u32>,
        given: Cell<Option<u32>>,
        takes: u32,
        held: Cell<bool>,
    }
    impl Slow {
        fn at_it(&self) -> bool {
            self.given.get().is_some_and(|f| f != self.frame.get() && self.frame.get() < f + self.takes)
        }
    }
    impl Shop for Slow {
        fn fitted(&self, car: Entity) -> Result<Option<Vec<(u32, u32)>>, Doubt> { if self.at_it() { Ok(None) } else { self.g.fitted(car) } }
        fn slot(&self, item: u32) -> u32 { self.g.slot(item) }
        fn change(&self, car: Entity, item: u32, remove: bool) -> Result<bool, Doubt> {
            assert!(!self.at_it() && self.held.get(), "the game is at the car's parts");
            self.given.set(Some(self.frame.get()));
            self.g.change(car, item, remove)
        }
        fn calm(&self, car: Entity) -> bool { self.g.calm(car) }
        fn alone(&self, car: Entity) -> bool { self.g.alone(car) }
        fn at_work(&self, _: Entity) -> Result<bool, Doubt> { Ok(self.at_it()) }
        fn hold(&self, _: Entity) -> Result<bool, Doubt> {
            assert!(!self.held.replace(true));
            Ok(true)
        }
        fn let_go(&self) { self.held.set(false) }
        fn model(&self, car: Entity) -> Option<u64> { self.g.model(car) }
        fn options(&self, _: Entity, place: u32) -> Vec<u32> { vec![place % 100 * 1000 + 9] }
    }

    #[test]
    fn a_car_is_left_alone_while_the_game_makes_its_parts() {
        for takes in [2, 30, 90, 400] {
            let s = Slow { g: Garage::default(), frame: Cell::new(0), given: Cell::new(None), takes, held: Cell::new(false) };
            s.g.car(2, 2);
            let mut p = Paint::default();
            for f in 0..4500u32 {
                s.frame.set(f);
                let now = f64::from(f * 16);
                // The friend changes something every now and then, in the middle of it as well.
                let kind = 1 + (f / 700).min(4);
                p.hear(now, &Look { model: 7, items: (1..=SLOTS).map(|n| n * 1000 + if n < 9 { 2 + kind } else { 1 }).collect() }.encode(MINE));
                p.step(now, &s, &[], &[parked(MINE, 2)], &quiet()).unwrap();
            }
            assert!(!s.held.get(), "nothing is held for good");
            assert!(p.fits[&e(2)].matched && !p.fits[&e(2)].gave_up, "{takes}");
            assert_eq!(s.g.cars.borrow()[&e(2)][&1], 1000 + 2 + 5, "{takes}");
        }
    }

    #[test]
    fn a_race_car_waits_for_the_game_as_well() {
        let s = Slow { g: Garage::default(), frame: Cell::new(0), given: Cell::new(Some(0)), takes: 40, held: Cell::new(false) };
        s.g.car(3, 2);
        let mut d = Dress::new(Wanted::Upgraded);
        let ready = (1..1000u32).find(|f| {
            s.frame.set(*f);
            d.with(f64::from(f * 16), e(3), &s)
        });
        assert!(s.g.calls.get() > 0 && ready.is_some_and(|f| f < 400), "{ready:?}");
    }

    #[test]
    fn a_car_is_at_rest_once_it_was_so_for_a_moment() {
        let (mut all, ms) = (Vec::new(), Duration::from_millis);
        let mut look = |car, state, at| at_rest(&mut all, e(car), state, ms(at));
        assert!(!look(1, 0, 1000) && !look(1, 0, 1049) && look(1, 0, 1050) && look(1, 0, 1100));
        assert!(!look(2, 0, 1100), "each by itself");
        assert!(!look(1, 2, 1200) && !look(1, 0, 1210) && look(1, 0, 1260));
        // What is still loaded holds it up, but not for good. What waits in a list does.
        assert!(!look(1, 1, 1300) && !look(1, 1, 6299) && !look(1, 1, 6300) && look(1, 1, 6350));
        assert!(!look(1, 2, 7000) && !look(1, 2, 15_000) && !look(1, 2, 24_000));
        assert!(!look(1, 0, 60_000), "one not looked at for long begins anew");
    }

    #[test]
    fn one_car_is_changed_in_a_frame() {
        let g = Garage::default();
        let (mut a, mut b) = (Paint::default(), Paint::default());
        for n in 1..=5u64 {
            g.car(n, 1);
            g.car(100 + n, 2);
            g.set(n, 9, 9001);
            let same = g.cars.borrow()[&e(n)].clone();
            g.cars.borrow_mut().insert(e(100 + n), same);
            g.set(100 + n, 9, 9002);
        }
        let cars: Vec<_> = (1..=5u64).map(|n| (n as u16, e(n))).collect();
        let copies: Vec<_> = (1..=5u64).map(|n| parked(n as u16, 100 + n)).collect();
        for t in 0..400 {
            let calls = g.calls.get();
            play(&mut a, &mut b, &g, t * 16..t * 16 + 1, &cars, &copies, || true);
            assert!(g.calls.get() - calls <= 1);
        }
        assert!((1..=5).all(|n| g.same(n, 100 + n)));
    }

    #[test]
    fn only_a_speed_that_is_one_and_next_to_nothing_counts_as_standing() {
        assert!(stands(0.0) && stands(0.149));
        for v in [0.15, 20.0, -0.1, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(!stands(v), "{v}");
        }
    }

    #[test]
    fn nobody_is_put_into_a_copy_while_its_parts_are_on_their_way() {
        let (new, fitted) = (e(900_001), e(900_002));
        assert!(!busy(new) && !unfitted(new));
        hold_back(new, FIRST, 60_000.0);
        hold_back(fitted, LANDING, 60_000.0);
        assert!(!busy(new) && unfitted(new) && busy(fitted) && !unfitted(fitted));
        hold_back(new, LANDING, 60_000.0);
        assert!(busy(new) && !unfitted(new));
        let_go(new);
        assert!(!busy(new) && !unfitted(new) && busy(fitted));
        hold_back(fitted, LANDING, 0.0);
        assert!(!busy(fitted));
    }

    #[test]
    fn the_friends_new_car_is_fitted_while_they_wait_beside_it_and_that_is_soon_over() {
        let g = Garage::default();
        g.car(910_001, 1);
        g.car(910_002, 2);
        let copy = Copied { used: true, ..parked(MINE, 910_002) };
        let (mut a, mut b) = (Paint::default(), Paint::default());
        play(&mut a, &mut b, &g, 0..16, &[(MINE, e(910_001))], &[copy], || true);
        assert!(unfitted(copy.car), "waited for before it is known what it looks like");
        play(&mut a, &mut b, &g, 16..900, &[(MINE, e(910_001))], &[copy], || true);
        assert!(g.same(910_001, 910_002) && b.fits[&copy.car].matched && !unfitted(copy.car));
        g.set(910_001, 3, 3008);
        play(&mut a, &mut b, &g, 912..30_000, &[(MINE, e(910_001))], &[copy], || true);
        assert!(!g.same(910_001, 910_002));
        play(&mut a, &mut b, &g, 30_000..45_000, &[(MINE, e(910_001))], &[parked(MINE, 910_002)], || true);
        assert!(g.same(910_001, 910_002));
    }

    #[test]
    fn what_the_friends_car_looks_like_comes_too_late_and_they_no_longer_wait() {
        let g = Garage::default();
        g.car(1, 1);
        g.car(2, 2);
        let copy = Copied { used: true, ..parked(MINE, 2) };
        let mut p = Paint::default();
        for t in 0..1000u32 {
            if t == 70 {
                p.hear(1120.0, &Look { model: 7, items: vec![1001] }.encode(MINE));
            }
            p.step(f64::from(t) * 16.0, &g, &[], &[copy], &quiet()).unwrap();
        }
        assert_eq!(g.calls.get(), 0);
    }

    #[test]
    fn a_copy_someone_waits_for_gets_one_round_and_is_free_again_in_time() {
        let g = Garage { lost: true, ..Garage::default() };
        g.car(2, 2);
        for (key, all) in [(MINE, 2500), (9, 3500)] {
            let mut p = Paint::default();
            let before = g.calls.get();
            let copy = Copied { used: true, ..parked(key, 2) };
            let mut last = 0;
            for t in (0..60_000u32).step_by(16) {
                if t % 1600 == 0 {
                    p.hear(f64::from(t), &Look { model: 7, items: (1..=100).map(|s| s * 1000).collect() }.encode(key));
                }
                p.step(f64::from(t), &g, &[], &[copy], &quiet()).unwrap();
                if p.fits[&copy.car].landing.is_some() || !p.fits[&copy.car].given.is_empty() {
                    last = t;
                }
            }
            assert_eq!(g.calls.get() - before, SLOTS as usize);
            assert!(last > 0 && f64::from(last) + SETTLE_MS < f64::from(all), "{last}");
        }
    }

    #[test]
    fn nothing_more_is_given_once_the_other_games_car_drives_off() {
        let g = Garage::default();
        g.car(2, 2);
        let mut p = Paint::default();
        let (stands, drives) = (parked(9, 2), Copied { stands: false, used: true, ..parked(9, 2) });
        let mut t = 0;
        let mut run = |p: &mut Paint, copy: Copied, frames: u32| {
            for _ in 0..frames {
                p.hear(f64::from(t), &Look { model: 7, items: (1..=SLOTS).map(|s| s * 1000 + 1).collect() }.encode(9));
                p.step(f64::from(t), &g, &[], &[copy], &quiet()).unwrap();
                t += 16;
                if copy.stands && g.calls.get() > 0 {
                    break;
                }
            }
            g.calls.get()
        };
        assert_eq!(run(&mut p, stands, 500), SLOTS as usize);
        g.set(2, 5, 5002);
        assert_eq!(run(&mut p, drives, 2000), SLOTS as usize, "not one more");
        assert!(p.fits[&e(2)].landing.is_none() && p.fits[&e(2)].given.is_empty());
        let mut p = Paint::default();
        assert_eq!(run(&mut p, drives, 2000), SLOTS as usize);
    }

    #[test]
    fn someone_on_the_way_in_stops_it_and_the_cars_that_need_nothing_ask_nobody() {
        let g = Garage::default();
        g.car(1, 1);
        g.car(2, 2);
        g.near.borrow_mut().insert(e(2));
        let (mut a, mut b) = (Paint::default(), Paint::default());
        play(&mut a, &mut b, &g, 0..20_000, &[(MINE, e(1))], &[parked(MINE, 2)], || true);
        assert_eq!(g.calls.get(), 0);
        assert!(g.scans.get() > 0 && !b.fits[&e(2)].gave_up);
        g.near.borrow_mut().clear();
        play(&mut a, &mut b, &g, 20_000..30_000, &[(MINE, e(1))], &[parked(MINE, 2)], || true);
        assert!(g.same(1, 2));
        let scans = g.scans.get();
        play(&mut a, &mut b, &g, 30_000..60_000, &[(MINE, e(1))], &[parked(MINE, 2)], || true);
        assert_eq!(g.scans.get(), scans);
    }

    #[test]
    fn colours_first_and_what_is_not_looks_is_left_alone() {
        let mut slot = |i: u32| match i {
            1 => 5,
            2 => PAINTS[0],
            3 => NOT_LOOKS[0],
            9 => 0,
            i => i,
        };
        let have = [(5, 50), (PAINTS[0], 51), (NOT_LOOKS[1], 52), (77, 53)];
        assert_eq!(orders(&[1, 2, 3], &have, &mut slot), [(2, false), (1, false), (53, true)]);
        assert_eq!(orders(&[1, 2, 9], &have, &mut slot), [(2, false), (1, false)], "nothing comes off on a guess");
    }

    #[test]
    fn a_friend_who_has_it_off_gets_no_lists_and_one_who_starts_again_gets_them_again() {
        let g = Garage::default();
        g.car(1, 1);
        let mut a = Paint::default();
        for t in 0..1000 {
            let sent = a.step(f64::from(t) * 16.0, &g, &[(MINE, e(1))], &[], &quiet()).unwrap();
            assert!(sent.iter().all(|p| p[1] == HELD));
        }
        for round in 1..3 {
            let mut b = Paint::default();
            g.car(2, 2);
            play(&mut a, &mut b, &g, round * 20_000..round * 20_000 + 10_000, &[(MINE, e(1))], &[parked(MINE, 2)], || true);
            assert!(g.same(1, 2));
        }
    }

    #[test]
    fn another_kind_of_car_is_left_alone_and_a_doubt_ends_it() {
        let g = Garage::default();
        g.car(2, 2);
        let mut p = Paint::default();
        p.hear(0.0, &Look { model: 8, items: vec![1001] }.encode(MINE));
        for t in 0..1000 {
            p.step(f64::from(t) * 16.0, &g, &[], &[parked(MINE, 2)], &quiet()).unwrap();
        }
        assert_eq!(g.calls.get(), 0);
        assert!(p.step(20_000.0, &Garage { breaks: true, ..g }, &[(1, e(2))], &[], &quiet()).is_err());
    }

    #[test]
    fn only_whole_and_bounded_messages_are_taken() {
        let look = |n: u32| Look { model: 7, items: (1..=n).collect() };
        let full = look(MOST_ITEMS as u32).encode(9);
        assert!(full.len() < 1000);
        assert_eq!(Look::decode(&full[2..]), Some((9, look(200))));
        for cut in 2..full.len() {
            assert!(Look::decode(&full[2..cut]).is_none_or(|l| l.1.items.len() < 200));
        }
        let with = |items: &[u32]| Look { model: 7, items: items.to_vec() };
        for bad in [look(0), look(201), Look { model: 0, ..look(1) }, with(&[2, 2]), with(&[0, 1]), with(&[3, 1])] {
            assert_eq!(Look::decode(&bad.encode(1)[2..]), None);
        }
        let mut p = Paint::default();
        for key in 0..2000 {
            p.hear(f64::from(key), &look(1).encode(key));
        }
        assert!(p.theirs.len() == MOST_LOOKS && p.theirs.contains_key(&1999) && !p.theirs.contains_key(&0));
        let said = held(&p.theirs);
        assert!(said.len() < 1000 && read_held(&said[2..]).unwrap().len() == MOST_LOOKS);
        assert!(read_held(&vec![0; 6 * (MOST_LOOKS + 1)]).is_none() && read_held(&[0; 5]).is_none());
        for junk in [&[][..], &[TAG], &[TAG, LOOK], &[TAG, 9, 1], &[TAG, HELD, 1]] {
            p.hear(0.0, junk);
        }
        assert!(crate::state::Message::decode(&full).is_none() && crate::moves::Moves::decode(&full).is_none());
    }

    #[cfg(target_env = "msvc")]
    #[test]
    fn another_game_file_is_refused_before_anything_is_called() {
        let other = vec![0u8; 0x4E6_8150 + 64];
        // SAFETY: the buffer is as long as the furthest place looked at.
        assert_eq!(unsafe { paint_check(other.as_ptr() as usize) }, 0);
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let mut valid = held_one(9, 7, vec![1, 2, 3]).to_vec();
        valid.push(Look { model: 7, items: (1..=MOST_ITEMS as u32).collect() }.encode(4));
        let mut p = Paint::default();
        crate::state::shaken(&valid, |b| p.hear(0.0, b));
        assert!(p.theirs.len() <= MOST_LOOKS && p.held.as_ref().is_none_or(|h| h.0.len() <= MOST_LOOKS));
    }
}
