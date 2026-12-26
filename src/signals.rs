//! What a car shows (engine, siren, horn, lights) and explosions, told to the other game.
//!
//! Headlights and indicators are read from the car itself and set on its copy. Which functions do that,
//! the channels' names and the short gaps at night are from FasterMP (vehicle_lights.rs,
//! GPL-3.0-or-later, in turn from GotTwoApples by TideOPL, GPL-3.0-or-later). The menu's own switches
//! ([`Chosen`]) still work on the player's car, and are all there is where those functions are missing.
use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::time::Instant;

use crate::game::{self, Entity, f, xy, yes};
use crate::motion::distance;

pub const TAG: u8 = 8;
const CAR: u8 = 1;
const BLASTS: u8 = 2;
const SIRENS: u8 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lights {
    #[default]
    Auto,
    Off,
    Low,
    High,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chosen {
    pub lights: Lights,
    pub left: bool,
    pub right: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lamps {
    pub engine: Option<bool>,
    pub siren: bool,
    pub wail: bool,
    pub horn: bool,
    pub chosen: Chosen,
}

pub const ENGINE_RUNNING: &str = "_0xD33613CFE552CF8A"; // GET_IS_VEHICLE_ENGINE_RUNNING
const SET_SIREN: &str = "_0x1B9107B9A2DDFF65"; // SET_VEHICLE_SIREN
const PLAY_HORN: &str = "_0x73018455AC002583";
const LIGHTS_MODE: &str = "_0x869C1F4818C690F1";
const SET_LIGHTS_MODE: &str = "_0x4F5D183C846CFE99";
const LIT: &str = "_0x67AB7A0838693A63";
const SET_LIT: &str = "_0x322DBCF7D628E999";
const LOW: u64 = 0xC6A2_C4F2;
const HIGH: u64 = 0xE3A0_BAC9;
const LEFT: u64 = 0xE91D_4563;
const RIGHT: u64 = 0xF9C8_D7FC;
const BOTH: u64 = 0x4549_7C0D;
const SET_FLASHING: &str = "_0x23E82748BCEE97B8";
pub(crate) const INPUT_VEH_HORN: u64 = 0x63A0_D258;
/// Whether this player holds the horn, on a controller or the keyboard.
pub fn horn_held() -> bool {
    game::exists("IS_CONTROL_PRESSED") && yes(game::call("IS_CONTROL_PRESSED", &[0, INPUT_VEH_HORN]))
}

fn ask(name: &'static str, e: Entity) -> Option<bool> {
    game::exists(name).then(|| yes(game::call(name, &[e.lo, e.hi])))
}

fn tell(name: &'static str, e: Entity, rest: &[u64]) {
    if game::exists(name) {
        game::call(name, &[&[e.lo, e.hi], rest].concat());
    }
}

fn lit(car: Entity) -> Option<Chosen> {
    if !game::exists(LIT) {
        return None;
    }
    let on = |lamp| yes(game::call(LIT, &[car.lo, car.hi, lamp]));
    Some(lamps_of(on(LOW), on(HIGH), on(LEFT), on(RIGHT), on(BOTH)))
}

fn lamps_of(low: bool, high: bool, left: bool, right: bool, both: bool) -> Chosen {
    let lights = if high { Lights::High } else if low { Lights::Low } else { Lights::Off };
    Chosen { lights, left: left || both, right: right || both }
}

#[derive(Clone, Copy, Default)]
struct Steady {
    car: Option<Entity>,
    was: Lights,
    off_since: Option<f64>,
}

impl Steady {
    const GAP_MS: f64 = 600.0;

    fn see(&mut self, now: f64, car: Entity, lights: Lights, auto: bool) -> Lights {
        if self.car != Some(car) {
            *self = Steady { car: Some(car), was: lights, off_since: None };
        }
        if lights == Lights::Off && auto && matches!(self.was, Lights::Low | Lights::High) {
            if now - *self.off_since.get_or_insert(now) < Self::GAP_MS {
                return self.was;
            }
        }
        (self.was, self.off_since) = (lights, None);
        lights
    }
}

/// An indicator reads as off between its flashes: told so, the copy's was switched off and on again and
/// never flashed. It counts as on until it has been dark for longer than any flash (FasterMP,
/// vehicle_lights.rs `fill_indicators`, GPL-3.0-or-later).
#[derive(Clone, Copy, Default)]
struct Blink {
    car: Option<Entity>,
    was: (bool, bool),
    dark_since: Option<f64>,
}

impl Blink {
    const DARK_MS: f64 = 900.0;

    fn see(&mut self, now: f64, car: Entity, lit: (bool, bool)) -> (bool, bool) {
        if self.car == Some(car) && self.was != (false, false) && lit == (false, false)
            && now - *self.dark_since.get_or_insert(now) < Self::DARK_MS
        {
            return self.was;
        }
        self.set(car, lit);
        lit
    }

    fn set(&mut self, car: Entity, to: (bool, bool)) {
        *self = Blink { car: Some(car), was: to, dark_since: None };
    }
}

fn read(car: Entity, chosen: Chosen) -> Lamps {
    let siren = ask("IS_VEHICLE_SIREN_ON", car) == Some(true);
    Lamps {
        engine: ask(ENGINE_RUNNING, car),
        siren,
        wail: siren && ask("IS_VEHICLE_SIREN_AUDIO_ON", car) != Some(false),
        horn: horn_held(),
        chosen,
    }
}

#[derive(Debug, PartialEq)]
enum Order {
    Engine(bool),
    Siren { on: bool, wail: bool },
    Lights(Lights),
    Indicators { left: bool, right: bool },
}

fn orders(was: Lamps, want: Lamps) -> Vec<Order> {
    let mut v = Vec::new();
    if let Some(on) = want.engine.filter(|_| want.engine != was.engine) {
        v.push(Order::Engine(on));
    }
    if (was.siren, was.wail) != (want.siren, want.wail) {
        v.push(Order::Siren { on: want.siren, wail: want.wail });
    }
    let (a, b) = (was.chosen, want.chosen);
    if a.lights != b.lights {
        v.push(Order::Lights(b.lights));
    }
    if (a.left, a.right) != (b.left, b.right) {
        v.push(Order::Indicators { left: b.left, right: b.right });
    }
    v
}

fn obey(car: Entity, orders: Vec<Order>) {
    for o in orders {
        match o {
            Order::Engine(on) => tell("SET_VEHICLE_ENGINE_ON", car, &[on.into(), 1, (!on).into()]),
            Order::Siren { on, wail } => {
                if on {
                    tell("SET_SIREN_WITH_NO_DRIVER", car, &[1]);
                    tell("SET_VEHICLE_HAS_MUTED_SIRENS", car, &[(!wail).into()]);
                }
                tell(SET_FLASHING, car, &[on.into(), 0, 0]);
                tell(SET_SIREN, car, &[on.into()]);
            }
            Order::Lights(l) => {
                let mode = match l {
                    Lights::Auto => 0,
                    Lights::Off => 1,
                    Lights::Low | Lights::High => 2,
                };
                tell(SET_LIGHTS_MODE, car, &[mode, 0, 0]);
                tell("SET_VEHICLE_LIGHTS", car, &[mode]);
                light(car, HIGH, l == Lights::High, || tell("SET_VEHICLE_FULLBEAM", car, &[(l == Lights::High).into()]));
            }
            Order::Indicators { left, right } => {
                let (both, single) = (left && right, |side| tell("SET_VEHICLE_INDICATOR_LIGHTS", car, &[u64::from(side), u64::from(if side { left } else { right })]));
                let mut all = [(BOTH, both), (LEFT, left && !both), (RIGHT, right && !both)];
                all.sort_by_key(|l| l.1);
                if game::exists(SET_LIT) {
                    all.into_iter().for_each(|(lamp, on)| light(car, lamp, on, || {}));
                } else {
                    single(true);
                    single(false);
                }
            }
        }
    }
}

fn light(car: Entity, lamp: u64, on: bool, or: impl FnOnce()) {
    if game::exists(SET_LIT) { tell(SET_LIT, car, &[lamp, on.into(), 0, 0]) } else { or() }
}

#[derive(Default)]
struct Horn {
    heard: Option<u8>,
    at: Option<f64>,
    /// When it was last asked, and the longest time between two asks of late: in a long frame a horn that is held is
    /// sounded again only so much later, so each time it sounds that much longer.
    asked: Option<f64>,
    longest: f64,
}

impl Horn {
    const AGAIN_MS: f64 = 350.0;
    /// How long it sounds each time: till it is sounded again, at 30 frames a second and quicker.
    const SOUNDS_MS: f64 = Self::AGAIN_MS + 50.0;
    /// A frame longer than at 30 a second makes it sound longer by so much more. What is longer than the last is no
    /// frame: then it wasn't asked for a while.
    const FRAME_MS: f64 = 34.0;
    const LONGEST_FRAME_MS: f64 = 300.0;

    /// How long it sounds now (ms), if it does.
    fn sounds(&mut self, now: f64, presses: u8, held: bool) -> Option<u64> {
        if let Some(was) = self.asked.replace(now) {
            let gap = now - was;
            if (0.0..=Self::LONGEST_FRAME_MS).contains(&gap) {
                // Forgotten bit by bit: some second after a long frame alone it is as before.
                self.longest = gap.max(self.longest - gap * 0.25);
            }
        }
        let new = self.heard.replace(presses).is_some_and(|n| n != presses);
        let go = (new || held) && self.at.is_none_or(|t| now - t >= Self::AGAIN_MS);
        if !go { return None }
        self.at = Some(now);
        let longer = if held { (self.longest - Self::FRAME_MS).max(0.0) } else { 0.0 };
        Some((Self::SOUNDS_MS + longer) as u64)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CarPacket {
    from: u32,
    number: u32,
    lamps: Option<Lamps>,
    presses: u8,
}

impl CarPacket {
    fn encode(&self) -> Vec<u8> {
        let l = self.lamps.unwrap_or_default();
        let bits = [self.lamps.is_some(), l.horn, l.engine.is_some(), l.engine == Some(true), l.siren, l.wail, l.chosen.left, l.chosen.right];
        let mut b = vec![TAG, CAR];
        b.extend(self.from.to_le_bytes());
        b.extend(self.number.to_le_bytes());
        b.push(bits.iter().enumerate().fold(0, |n, (i, on)| n | u8::from(*on) << i));
        b.extend([l.chosen.lights as u8, self.presses]);
        b
    }

    fn decode(b: &[u8]) -> Option<CarPacket> {
        let b: &[u8; 13] = b.try_into().ok()?;
        let on = |i: u8| b[10] >> i & 1 != 0;
        let lights = *[Lights::Auto, Lights::Off, Lights::Low, Lights::High].get(usize::from(b[11]))?;
        let lamps = Lamps {
            horn: on(1),
            engine: on(2).then(|| on(3)),
            siren: on(4),
            wail: on(5),
            chosen: Chosen { lights, left: on(6), right: on(7) },
        };
        (b[..2] == [TAG, CAR]).then(|| CarPacket { from: number(b, 2), number: number(b, 6), lamps: on(0).then_some(lamps), presses: b[12] })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct SirenPacket {
    from: u32,
    number: u32,
    police: bool,
    on: Vec<u16>,
}

const MOST_SIRENS: usize = 32;

impl SirenPacket {
    fn encode(&self) -> Vec<u8> {
        let mut b = vec![TAG, SIRENS];
        [self.from, self.number].iter().for_each(|v| b.extend(v.to_le_bytes()));
        b.push(self.police.into());
        self.on.iter().for_each(|id| b.extend(id.to_le_bytes()));
        b
    }

    fn decode(b: &[u8]) -> Option<SirenPacket> {
        let (head, rest) = b.split_at_checked(11)?;
        if head[..2] != [TAG, SIRENS] || head[10] > 1 || rest.len() % 2 != 0 || rest.len() > MOST_SIRENS * 2 {
            return None;
        }
        let on = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some(SirenPacket { from: number(head, 2), number: number(head, 6), police: head[10] == 1, on })
    }
}

#[derive(Default)]
struct Sirens {
    on: Vec<u16>,
    looked: Option<f64>,
    told: (u32, f64),
    theirs: Option<(Vec<u16>, u32, f64)>,
    lit: Vec<Entity>,
}

impl Sirens {
    fn due(&mut self, now: f64) -> bool {
        let due = self.looked.is_none_or(|t| now - t >= 300.0) && crate::turns::may(crate::turns::Job::Sirens);
        if due {
            self.looked = Some(now);
        }
        due
    }

    fn tells(&mut self, now: f64, mut on: Vec<u16>) -> bool {
        on.sort_unstable();
        on.truncate(MOST_SIRENS);
        if on != self.on {
            (self.on, self.told.0) = (on, 0);
        } else if self.told == (0, 0.0) {
            return false;
        }
        let tell = self.told.0 < 3 || !self.on.is_empty() && now - self.told.1 >= 1000.0;
        if tell {
            self.told = (self.told.0 + 1, now);
        }
        tell
    }

    fn switch(&mut self, now: f64, here: &[(u16, Entity)]) -> Vec<(Entity, bool)> {
        let on: &[u16] = self.theirs.as_ref().filter(|t| now - t.2 < 5000.0).map_or(&[], |t| &t.0);
        let want: Vec<Entity> = here.iter().filter(|(id, _)| on.contains(id)).map(|h| h.1).collect();
        let off: Vec<Entity> = self.lit.iter().copied().filter(|e| !want.contains(e)).collect();
        let new: Vec<Entity> = want.iter().copied().filter(|e| !self.lit.contains(e)).collect();
        self.lit = want;
        off.into_iter().map(|e| (e, false)).chain(new.into_iter().map(|e| (e, true))).collect()
    }
}

fn number(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

const TYPES: u8 = 68;
const ANY: i32 = -1;
const REACH: f32 = 250.0;
const LOOK_MS: f64 = 66.0;
const THERE_MS: f64 = 132.0;
const BESIDE: f32 = 40.0;
const MOST_BOXES: u32 = 1500;
const MOST_ASKS: u32 = 200;
const SAME: f32 = 3.0;
const ECHO: f32 = 5.0;
const CELL: f32 = 0.25;
const GONE: u32 = 5;
const COPY_GONE: u32 = 45;
const FRESH: u32 = 15;
const MOST: usize = 16;
const MOST_GOING: usize = 64;
const THEIRS_MS: f64 = 3000.0;
const OLD_MS: f64 = 2000.0;
const RESEND_MS: f64 = 150.0;
const A_SECOND: f64 = 8.0;

type Place = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Blast {
    kind: u8,
    pos: Place,
}

#[derive(Default)]
struct Halving {
    boxes: Vec<(Place, Place)>,
    found: Vec<Place>,
}

#[derive(Debug, PartialEq)]
enum Went {
    Done,
    Later,
    Lost,
}

impl Halving {
    fn new(at: Place) -> Halving {
        Halving { boxes: vec![(at.map(|v| v - REACH), at.map(|v| v + REACH))], found: Vec::new() }
    }

    fn go(&mut self, but: Option<Place>, asks: &mut u32, left: &mut u32, mut inside: impl FnMut(Place, Place) -> bool) -> Went {
        while let Some((lo, hi)) = self.boxes.pop() {
            let farthest = |p: &Place| distance(*p, std::array::from_fn(|i| if p[i] - lo[i] > hi[i] - p[i] { lo[i] } else { hi[i] }));
            if self.found.iter().any(|p| farthest(p) < SAME) || but.is_some_and(|p| farthest(&p) < REACH - ECHO) {
                continue;
            }
            if *left == 0 {
                return Went::Lost;
            }
            if *asks == 0 {
                self.boxes.push((lo, hi));
                return Went::Later;
            }
            (*left, *asks) = (*left - 1, *asks - 1);
            if !inside(lo, hi) {
                continue;
            }
            let axis = (0..3).max_by(|a, b| (hi[*a] - lo[*a]).total_cmp(&(hi[*b] - lo[*b]))).unwrap_or(0);
            let middle: Place = std::array::from_fn(|i| (lo[i] + hi[i]) / 2.0);
            if hi[axis] - lo[axis] <= CELL {
                self.found.push(middle);
                if self.found.len() > MOST {
                    return Went::Lost;
                }
                continue;
            }
            let (mut under, mut over) = (hi, lo);
            (under[axis], over[axis]) = (middle[axis], middle[axis]);
            self.boxes.extend([(lo, under), (over, hi)]);
        }
        Went::Done
    }
}

struct Search {
    look: Look,
    kinds: Vec<u8>,
    at_it: Option<Halving>,
    left: u32,
    blasts: Vec<Blast>,
    unsure: u128,
    next: u8,
}

impl Search {
    fn new(look: Look, from: u8, later: u128, asks: &mut u32, mut near: impl FnMut(i32) -> bool) -> Search {
        let mut ask = |kind| {
            *asks = asks.saturating_sub(1);
            near(kind)
        };
        let mut kinds: Vec<u8> = Vec::new();
        if ask(ANY) {
            kinds.extend((0..TYPES).map(|i| (from + i) % TYPES).filter(|k| ask((*k).into())));
            kinds.sort_by_key(|k| later >> k & 1);
            kinds.reverse();
        }
        Search { look, kinds, at_it: None, left: MOST_BOXES, blasts: Vec::new(), unsure: 0, next: 0 }
    }

    fn go(&mut self, asks: &mut u32, mut inside: impl FnMut(u8, Place, Place) -> bool) -> bool {
        while let Some(&kind) = self.kinds.last() {
            let h = self.at_it.get_or_insert_with(|| Halving::new(self.look.at));
            match h.go(self.look.but, asks, &mut self.left, |a, b| inside(kind, a, b)) {
                Went::Later => {
                    self.look.long = true;
                    return false;
                }
                Went::Done => self.blasts.extend(h.found.iter().map(|pos| Blast { kind, pos: *pos })),
                Went::Lost => {
                    if self.unsure == 0 {
                        self.next = (kind + 1) % TYPES;
                    }
                    self.unsure |= 1 << kind;
                }
            }
            self.at_it = None;
            self.kinds.pop();
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    at: Place,
    but: Option<Place>,
    long: bool,
}

impl Look {
    fn covers(&self, p: Place) -> bool {
        let sees = |at: Place| distance(p, at) < REACH - ECHO;
        sees(self.at) && !self.but.is_some_and(sees)
    }
}

struct Cap {
    left: f64,
    at: f64,
}

impl Default for Cap {
    fn default() -> Cap {
        Cap { left: A_SECOND, at: 0.0 }
    }
}

impl Cap {
    fn take(&mut self, now: f64) -> bool {
        self.left = (self.left + (now - self.at).max(0.0) / 1000.0 * A_SECOND).min(A_SECOND);
        self.at = now;
        let ok = self.left >= 1.0;
        if ok {
            self.left -= 1.0;
        }
        ok
    }
}

struct Going {
    blast: Blast,
    unseen: u32,
    looks: u32,
    at: f64,
    began: f64,
    whose: u32,
}

impl Going {
    fn new(blast: Blast, now: f64) -> Going {
        Going { blast, unseen: 0, looks: 0, at: now, began: now, whose: 0 }
    }
}

fn room(list: &mut Vec<Going>, now: f64) -> bool {
    if list.len() < MOST_GOING {
        return true;
    }
    let oldest = (0..list.len()).min_by(|a, b| list[*a].at.total_cmp(&list[*b].at)).filter(|i| now - list[*i].at > 1000.0);
    oldest.map(|i| list.swap_remove(i)).is_some()
}

struct Waiting {
    id: u32,
    blast: Blast,
    at: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct BlastPacket {
    from: u32,
    to: u32,
    got: u32,
    blasts: Vec<(u32, u16, Blast)>,
}

impl BlastPacket {
    fn encode(&self) -> Vec<u8> {
        let mut b = vec![TAG, BLASTS];
        [self.from, self.to, self.got].iter().for_each(|v| b.extend(v.to_le_bytes()));
        for (id, age, x) in &self.blasts {
            b.extend(id.to_le_bytes());
            b.extend(age.to_le_bytes());
            b.push(x.kind);
            x.pos.iter().for_each(|v| b.extend(v.to_le_bytes()));
        }
        b
    }

    fn decode(b: &[u8]) -> Option<BlastPacket> {
        let (head, rest) = b.split_at_checked(14)?;
        let each = rest.chunks_exact(19);
        if head[..2] != [TAG, BLASTS] || !each.remainder().is_empty() || each.len() > MOST {
            return None;
        }
        let (mut blasts, mut last) = (Vec::new(), 0);
        for c in each {
            let (id, age, kind) = (number(c, 0), u16::from_le_bytes([c[4], c[5]]), c[6]);
            let pos = [7, 11, 15].map(|i| f32::from_bits(number(c, i)));
            if id <= last || kind >= TYPES || !pos.iter().all(|v| v.abs() <= 50_000.0) {
                return None;
            }
            last = id;
            blasts.push((id, age, Blast { kind, pos }));
        }
        Some(BlastPacket { from: number(head, 2), to: number(head, 6), got: number(head, 10), blasts })
    }
}

struct Seen {
    looked_at: f64,
    there_at: f64,
    here_last: bool,
    whose: usize,
    search: Option<Search>,
    lost: [(u8, u128); 2],
    going: Vec<Going>,
    copies: Vec<Going>,
    far: VecDeque<(Blast, f64)>,
    embers: VecDeque<(Place, f64)>,
    news: Vec<Blast>,
}

impl Default for Seen {
    fn default() -> Seen {
        Seen { looked_at: f64::MIN, there_at: f64::MIN, here_last: false, whose: 0, search: None, lost: [(0, 0); 2], going: Vec::new(), copies: Vec::new(), far: VecDeque::new(), embers: VecDeque::new(), news: Vec::new() }
    }
}

pub struct Signals {
    me: u32,
    peer: u32,
    gone: VecDeque<u32>,

    mine: Option<Lamps>,
    presses: u8,
    number: u32,
    told: (u32, f64),
    theirs: Option<(CarPacket, f64)>,
    horn: Horn,
    copy: Option<(Entity, Lamps, f64)>,
    again: u32,
    theirs_at: f64,
    own: Option<(Entity, Chosen)>,
    steady: Steady,
    blink: Blink,
    copy_blink: Blink,
    glimpsed: f64,
    sirens: [Sirens; 2],
    held: crate::cars::pedals::Told,
    theirs_held: Option<(crate::cars::pedals::Pedals, u32, f64)>,

    seen: Seen,
    waiting: VecDeque<Waiting>,
    came: u32,
    sent_at: f64,
    out_cap: Cap,
    got: u32,
    owe: bool,
    to_show: VecDeque<(Blast, f64)>,
    in_cap: Cap,
    last: Option<(&'static str, u8)>,
}

impl Default for Signals {
    fn default() -> Signals {
        Signals {
            me: (RandomState::new().hash_one(Instant::now()) as u32).max(1),
            peer: 0, gone: VecDeque::new(), mine: None, presses: 0, number: 0, told: (u32::MAX, f64::MIN), theirs: None,
            horn: Horn::default(), copy: None, again: 0, theirs_at: f64::MIN, own: None, steady: Steady::default(), blink: Blink::default(), copy_blink: Blink::default(), glimpsed: f64::MIN, sirens: Default::default(), held: Default::default(), theirs_held: None, seen: Seen::default(),
            waiting: VecDeque::new(), came: 0, sent_at: f64::MIN, out_cap: Cap::default(), got: 0, owe: false,
            to_show: VecDeque::new(), in_cap: Cap::default(), last: None,
        }
    }
}

static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

impl Signals {
    pub fn speaks_for(&mut self, own: &Signals) {
        self.me = own.me;
    }
    pub fn say_again(&mut self) {
        self.told.0 = 0;
        self.sirens.iter_mut().filter(|s| !s.on.is_empty()).for_each(|s| s.told.0 = 0);
    }
    pub fn done(&self) -> bool {
        self.copy.is_none() && self.sirens.iter().all(|s| s.lit.is_empty())
    }

    pub fn dress(&mut self, car: Entity, chosen: Chosen) {
        let was = self.own.filter(|o| o.0 == car).map_or(Chosen::default(), |o| o.1);
        self.own = Some((car, chosen));
        obey(car, orders(Lamps { chosen: was, ..Lamps::default() }, Lamps { chosen, ..Lamps::default() }));
    }

    pub fn read(&mut self, now: f64, car: Entity, chosen: Chosen) -> Lamps {
        let mut l = read(car, chosen);
        if let Some(mut is) = lit(car) {
            let auto = game::exists(LIGHTS_MODE) && game::call(LIGHTS_MODE, &[car.lo, car.hi])[0] & 7 == 0;
            is.lights = self.steady.see(now, car, is.lights, auto);
            (is.left, is.right) = self.blink.see(now, car, (is.left, is.right));
            l.chosen = is;
        }
        l
    }

    pub fn sirens(&mut self, now: f64, police: bool, cars: impl Iterator<Item = (u16, Entity)>) -> Option<Vec<u8>> {
        let s = &mut self.sirens[usize::from(police)];
        if !s.due(now) {
            return None;
        }
        let on = cars.filter(|c| ask("IS_VEHICLE_SIREN_ON", c.1) == Some(true)).map(|c| c.0).collect();
        s.tells(now, on).then(|| {
            self.number += 1;
            SirenPacket { from: self.me, number: self.number, police, on: self.sirens[usize::from(police)].on.clone() }.encode()
        })
    }

    pub fn wail(&mut self, now: f64, police: bool, here: &[(u16, Entity)]) {
        for (e, on) in self.sirens[usize::from(police)].switch(now, here) {
            if game::alive(e) {
                obey(e, vec![Order::Siren { on, wail: on }]);
            }
        }
    }

    pub fn outgoing(&mut self, now: f64, mine: Option<Lamps>) -> Option<Vec<u8>> {
        self.drive(mine);
        self.blast_packet(now).map(|p| p.encode()).or_else(|| self.car_packet(now).map(|p| p.encode()))
    }

    /// What the player holds of the car they drive, when it is due.
    pub fn hold(&mut self, now: f64, car: Entity) -> Option<Vec<u8>> {
        let p = crate::cars::pedals::read(car)?;
        self.held.due(now, self.me, p)
    }
    /// What the friend holds goes to the copy of the car they drive.
    pub fn held(&self, now: f64, car: Entity) {
        if let Some((p, _, _)) = self.theirs_held.filter(|t| now - t.2 < 500.0) {
            crate::cars::pedals::give(car, p);
        }
    }

    fn drive(&mut self, mine: Option<Lamps>) {
        let honks = |l: Option<Lamps>| l.is_some_and(|l| l.horn);
        if honks(mine) && !honks(self.mine) {
            self.presses = self.presses.wrapping_add(1);
        }
        if mine != self.mine {
            (self.mine, self.told.0) = (mine, 0);
        }
    }

    fn car_packet(&mut self, now: f64) -> Option<CarPacket> {
        let gap = match self.told.0 {
            0 => 50.0,
            1..4 => 150.0,
            _ if self.mine.is_some() => 1000.0,
            _ => return None,
        };
        if now - self.told.1 < gap {
            return None;
        }
        self.told = (self.told.0 + 1, now);
        self.number += 1;
        Some(CarPacket { from: self.me, number: self.number, lamps: self.mine, presses: self.presses })
    }

    fn blast_packet(&mut self, now: f64) -> Option<BlastPacket> {
        self.waiting.retain(|w| now - w.at < OLD_MS);
        if !self.owe && (self.waiting.is_empty() || now - self.sent_at < RESEND_MS) {
            return None;
        }
        (self.owe, self.sent_at) = (false, now);
        let blasts = self.waiting.iter().map(|w| (w.id, (now - w.at).max(0.0) as u16, w.blast)).collect();
        Some(BlastPacket { from: self.me, to: self.peer, got: self.got, blasts })
    }

    pub fn hear(&mut self, now: f64, packet: &[u8]) -> bool {
        if packet.first() != Some(&TAG) {
            return false;
        }
        if let Some((from, number, p)) = crate::cars::pedals::decode(packet) {
            if self.know(from) && self.theirs_held.is_none_or(|t| number > t.1) {
                self.theirs_held = Some((p, number, now));
            }
        } else if let Some(p) = CarPacket::decode(packet) {
            if self.know(p.from) && self.theirs.is_none_or(|(t, _)| p.number > t.number) {
                self.theirs = Some((p, now));
            }
        } else if let Some(p) = SirenPacket::decode(packet) {
            if self.know(p.from) {
                let s = &mut self.sirens[usize::from(p.police)];
                if s.theirs.as_ref().is_none_or(|t| p.number > t.1) {
                    s.theirs = Some((p.on, p.number, now));
                }
            }
        } else if let Some(p) = BlastPacket::decode(packet).filter(|p| self.know(p.from)) {
            if p.to == self.me {
                self.waiting.retain(|w| w.id > p.got);
            }
            self.owe |= !p.blasts.is_empty();
            for (id, age, blast) in p.blasts {
                if id <= self.got {
                    continue;
                }
                self.got = id;
                if f64::from(age) < OLD_MS && self.to_show.len() < MOST && self.in_cap.take(now) {
                    self.to_show.push_back((blast, now - f64::from(age)));
                }
            }
        }
        true
    }

    pub fn parted(&mut self) {
        self.gone.clear();
    }

    fn know(&mut self, from: u32) -> bool {
        if from == self.peer {
            return from != 0;
        }
        if from == 0 || from == self.me || self.gone.contains(&from) {
            return false;
        }
        self.gone.push_back(std::mem::replace(&mut self.peer, from));
        if self.gone.len() > 8 {
            self.gone.pop_front();
        }
        (self.got, self.theirs, self.theirs_held, self.horn) = (0, None, None, Horn::default());
        self.sirens.iter_mut().for_each(|s| s.theirs = None);
        true
    }

    pub fn apply(&mut self, now: f64, car: Entity) {
        let Some((p, heard)) = self.theirs else { return };
        let Some(want) = p.lamps else { return };
        if let Some(ms) = self.horn.sounds(now, p.presses, want.horn && now - heard < 3000.0) {
            tell(PLAY_HORN, car, &[ms]);
        }
        self.theirs_at = now;
        if self.copy.is_some_and(|c| c.0 != car) {
            self.give_back();
        }
        let orders = self.copy_orders(now, car, want, || lit(car), || (ask(ENGINE_RUNNING, car), ask("IS_VEHICLE_SIREN_ON", car)));
        obey(car, orders);
    }

    fn copy_orders(&mut self, now: f64, car: Entity, want: Lamps, lamps: impl Fn() -> Option<Chosen>, rest: impl Fn() -> (Option<bool>, Option<bool>)) -> Vec<Order> {
        let (mut was, mut checked) = self.copy.map_or((Lamps::default(), f64::MIN), |c| (c.1, c.2));
        if was != want {
            self.again = 0;
        }
        let mut seen = |now| lamps().map(|mut is| {
            (is.left, is.right) = self.copy_blink.see(now, car, (is.left, is.right));
            is
        });
        if (want.chosen.left || want.chosen.right) && now - self.glimpsed >= 100.0 {
            self.glimpsed = now;
            seen(now);
        }
        if now - checked > 1000.0 {
            checked = now;
            let (engine, siren) = rest();
            was.engine = engine.or(was.engine);
            was.siren = siren.unwrap_or(was.siren);
            if let Some(is) = seen(now).filter(|is| *is != want.chosen && want.chosen.lights != Lights::Auto && self.again < 20) {
                (was.chosen, self.again) = (is, self.again + 1);
            }
        }
        let orders = orders(was, want);
        if orders.iter().any(|o| matches!(o, Order::Indicators { .. })) {
            self.copy_blink.set(car, (want.chosen.left, want.chosen.right));
        }
        self.copy = Some((car, want, checked));
        orders
    }

    pub fn undriven(&mut self, now: f64) {
        if self.copy.is_some() && now - self.theirs_at > 1000.0 {
            self.give_back();
        }
    }

    fn give_back(&mut self) {
        if let Some((car, was, _)) = self.copy.take().filter(|c| game::alive(c.0)) {
            let chosen = Chosen::default();
            obey(car, orders(was, Lamps { chosen, ..was }));
        }
        self.again = 0;
    }

    pub fn look(&mut self, now: f64, me: Entity, friend: Option<Place>) {
        self.look_around(now, me, friend.as_slice());
        self.tell_own(now);
    }
    pub fn look_around(&mut self, now: f64, me: Entity, friends: &[Place]) {
        let at = game::position(me);
        let mut far: Vec<Place> = Vec::new();
        for p in friends {
            if distance(*p, at) > BESIDE && far.iter().all(|f| distance(*p, *f) > BESIDE) {
                far.push(*p);
            }
        }
        let friend = (!far.is_empty()).then(|| far[self.seen.whose % far.len()]);
        let was = self.seen.there_at;
        self.look_once(now, me, friend);
        if self.seen.there_at != was {
            self.seen.whose = self.seen.whose.wrapping_add(1);
        }
    }
    pub fn new_blasts(&mut self) -> Vec<New> {
        self.seen.news.drain(..).map(New).collect()
    }
    pub fn tell(&mut self, now: f64, all: &[New]) {
        for New(b) in all {
            if self.waiting.len() < MOST && self.out_cap.take(now) {
                self.waiting.push_back(Waiting { id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), blast: *b, at: now });
                (self.came, self.sent_at, self.last) = (self.came + 1, f64::MIN, Some(("seen", b.kind)));
            }
        }
    }
    fn tell_own(&mut self, now: f64) {
        let new = self.new_blasts();
        self.tell(now, &new);
    }
    fn look_once(&mut self, now: f64, me: Entity, friend: Option<Place>) {
        if !game::exists("IS_EXPLOSION_IN_SPHERE") || !game::exists("IS_EXPLOSION_IN_AREA") {
            return;
        }
        self.look_round(now, game::position(me), friend,
            |kind, at| yes(game::call("IS_EXPLOSION_IN_SPHERE", &[u64::from(kind as u32), xy(at), f(at[2]), f(REACH)])),
            |kind, a, b| yes(game::call("IS_EXPLOSION_IN_AREA", &[kind.into(), xy(a), f(a[2]), xy(b), f(b[2])])));
    }

    #[cfg(test)]
    fn look_in(&mut self, now: f64, me: Place, friend: Option<Place>, near: impl Fn(i32, Place) -> bool, inside: impl FnMut(u8, Place, Place) -> bool) {
        self.look_round(now, me, friend, near, inside);
        self.tell_own(now);
    }
    fn look_round(&mut self, now: f64, me: Place, friend: Option<Place>, near: impl Fn(i32, Place) -> bool, inside: impl FnMut(u8, Place, Place) -> bool) {
        let mut asks = MOST_ASKS;
        let mut search = match self.seen.search.take() {
            Some(s) => s,
            None => {
                let Some(look) = self.turn(now, me, friend) else { return };
                let (from, unsure) = self.seen.lost[usize::from(look.but.is_some())];
                let later = self.seen.going.iter().chain(&self.seen.copies).fold(unsure, |all, g| all | 1 << g.blast.kind);
                Search::new(look, from, later, &mut asks, |kind| near(kind, look.at))
            }
        };
        if !search.go(&mut asks, inside) {
            self.seen.search = Some(search);
            return;
        }
        self.seen.lost[usize::from(search.look.but.is_some())] = (search.next, search.unsure);
        self.seen.saw(now, search.look, &search.blasts, search.unsure);
    }

    fn turn(&mut self, now: f64, me: Place, friend: Option<Place>) -> Option<Look> {
        let here = now - self.seen.looked_at >= LOOK_MS;
        let there = friend.filter(|p| p.iter().all(|v| v.abs() <= 50_000.0) && distance(*p, me) > BESIDE && now - self.seen.there_at >= THERE_MS);
        if let Some(at) = there.filter(|_| !here || self.seen.here_last) {
            (self.seen.there_at, self.seen.here_last) = (now, false);
            return Some(Look { at, but: Some(me), long: false });
        }
        here.then(|| {
            (self.seen.looked_at, self.seen.here_last) = (now, true);
            Look { at: me, but: None, long: false }
        })
    }
    #[cfg(test)]
    fn saw(&mut self, now: f64, look: Look, found: &[Blast], unsure: u128) {
        self.seen.saw(now, look, found, unsure);
        self.tell_own(now);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct New(Blast);

impl Seen {

    fn saw(&mut self, now: f64, look: Look, found: &[Blast], unsure: u128) {
        for g in self.copies.iter_mut().chain(&mut self.going) {
            g.unseen += u32::from(look.covers(g.blast.pos) && unsure >> g.blast.kind & 1 == 0);
            g.looks += u32::from(look.but.is_none());
        }
        self.far.retain(|t| now < t.1);
        let mut found: Vec<&Blast> = found.iter().filter(|b| look.but.is_none() || look.covers(b.pos)).collect();
        found.sort_by_key(|b| !self.going.iter().any(|g| g.blast.kind == b.kind && distance(g.blast.pos, b.pos) < SAME));
        for b in found {
            let near = |g: &Going, most: f32| distance(g.blast.pos, b.pos) < most;
            if let Some(c) = self.copies.iter_mut().find(|c| c.blast.kind == b.kind && near(c, ECHO)) {
                (c.unseen, c.at) = (0, now);
            } else if let Some(g) = self.going.iter_mut().find(|g| g.blast.kind == b.kind
                && (near(g, SAME) || look.long && g.at < now && near(g, ECHO)))
            {
                (g.blast.pos, g.unseen, g.at) = (b.pos, 0, now);
            } else if self.copies.iter().any(|c| c.looks <= FRESH && near(c, ECHO))
                || self.far.iter().any(|t| t.0.kind == b.kind && distance(t.0.pos, b.pos) < ECHO)
            {
                if room(&mut self.copies, now) {
                    self.copies.push(Going::new(*b, now));
                }
            } else if room(&mut self.going, now) {
                self.going.push(Going::new(*b, now));
                if self.news.len() < MOST {
                    self.news.push(*b);
                }
            }
        }
        self.copies.retain(|c| c.unseen < COPY_GONE);
        self.going.retain(|g| g.unseen < GONE);
    }
}

impl Signals {
    pub fn run(&mut self, now: f64, me: Entity, hurts: bool) {
        let mut seen = std::mem::take(&mut self.seen);
        self.show_in(now, me, hurts, &mut seen);
        self.seen = seen;
        self.put_out(now, me, hurts);
    }
    pub fn show(&mut self, now: f64, me: Entity, hurts: bool, own: &mut Signals) {
        self.show_in(now, me, hurts, &mut own.seen);
    }
    fn show_in(&mut self, now: f64, me: Entity, hurts: bool, seen: &mut Seen) {
        let at = game::position(me);
        while let Some(b) = self.due_in(now, at, seen) {
            if game::exists("ADD_EXPLOSION") {
                let args = [xy(b.pos), f(b.pos[2]), b.kind.into(), f(if hurts { 1.0 } else { 0.0 }), 1, 0, f(1.0)];
                game::call("ADD_EXPLOSION", &args);
            }
        }
    }
    pub fn put_out(&mut self, now: f64, me: Entity, hurts: bool) {
        self.seen.embers.retain(|e| now < e.1);
        if self.seen.embers.is_empty() {
            return;
        }
        let at = game::position(me);
        if !hurts && self.seen.embers.iter().any(|e| distance(e.0, at) < 10.0) {
            let around = [xy(at), f(at[2]), f(2.5)];
            if game::exists("GET_NUMBER_OF_FIRES_IN_RANGE") && game::call("GET_NUMBER_OF_FIRES_IN_RANGE", &around)[0] as i32 > 0
                && game::exists("STOP_FIRE_IN_RANGE")
            {
                game::call("STOP_FIRE_IN_RANGE", &around);
            }
            if ask("IS_ENTITY_ON_FIRE", me) == Some(true) {
                tell("STOP_ENTITY_FIRE", me, &[0, 1]);
            }
        }
    }

    #[cfg(test)]
    fn due(&mut self, now: f64, at: Place) -> Option<Blast> {
        let mut seen = std::mem::take(&mut self.seen);
        let b = self.due_in(now, at, &mut seen);
        self.seen = seen;
        b
    }
    fn due_in(&mut self, now: f64, at: Place, seen: &mut Seen) -> Option<Blast> {
        while let Some((b, when)) = self.to_show.pop_front() {
            let here = |g: &Going| g.blast.kind == b.kind && distance(g.blast.pos, b.pos) < ECHO;
            if distance(b.pos, at) > REACH {
                if seen.far.len() >= MOST {
                    seen.far.pop_front();
                }
                seen.far.push_back((b, now + THEIRS_MS));
                continue;
            }
            let twice = seen.copies.iter().any(|c| c.whose != self.peer && now - c.began < 1200.0 && here(c));
            if now - when > OLD_MS || twice || seen.going.iter().any(here) || !room(&mut seen.copies, now) {
                continue;
            }
            seen.copies.push(Going { whose: self.peer, ..Going::new(b, now) });
            seen.embers.push_back((b.pos, now + 30_000.0));
            if seen.embers.len() > MOST {
                seen.embers.pop_front();
            }
            self.last = Some(("shown", b.kind));
            return Some(b);
        }
        None
    }

    pub fn stop(&mut self) {
        let seen = std::mem::take(&mut self.seen);
        let (seen, own) = (Seen { copies: seen.copies, embers: seen.embers, ..Seen::default() }, self.own);
        let (copy, theirs_at) = (self.copy, self.theirs_at);
        let sirens = std::mem::take(&mut self.sirens).map(|s| Sirens { lit: s.lit, ..Sirens::default() });
        *self = Signals { seen, own, copy, theirs_at, sirens, ..Signals::default() };
    }

    pub fn status(&self) -> String {
        let last = self.last.map_or("none".into(), |(how, kind)| format!("{how} type {kind}"));
        let car = self.theirs.and_then(|t| t.0.lamps);
        format!("explosions: here {} of {}  copies {}  waiting {}  last {last}  friend's car {car:?}", self.seen.going.len(), self.came, self.seen.copies.len(), self.waiting.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Place = [100.0, -200.0, 10.0];

    fn blast(kind: u8, x: f32) -> Blast {
        Blast { kind, pos: [HERE[0] + x, HERE[1], HERE[2]] }
    }

    fn around(at: Place) -> Look {
        Look { at, but: None, long: false }
    }

    struct Game {
        s: Signals,
        at: Place,
        friend: Option<Place>,
        world: Vec<(Blast, f64)>,
        shown: Vec<Blast>,
        made: Vec<Blast>,
        told: usize,
    }

    impl Game {
        fn new(at: Place, friend: Option<Place>) -> Game {
            Game { s: Signals::default(), at, friend, world: vec![], shown: vec![], made: vec![], told: 0 }
        }

        fn boom(&mut self, now: f64, b: Blast) {
            self.world.push((b, now + 800.0));
            self.made.push(b);
        }

        fn tick(&mut self, now: f64) -> Option<Vec<u8>> {
            while let Some(b) = self.s.due(now, self.at) {
                assert!(distance(b.pos, self.at) <= REACH);
                self.world.push((b, now + 800.0));
                self.shown.push(b);
            }
            self.world.retain(|w| now < w.1);
            if let Some(look) = self.s.turn(now, self.at, self.friend) {
                let found: Vec<Blast> = self.world.iter().map(|w| w.0).filter(|b| distance(b.pos, look.at) < REACH).collect();
                let before = self.s.came;
                self.s.saw(now, look, &found, 0);
                self.told += (self.s.came - before) as usize;
            }
            self.s.blast_packet(now).map(|p| p.encode())
        }
    }

    #[test]
    fn of_several_each_hears_of_this_games_explosions_and_nobody_of_the_others() {
        let mut own = Signals::default();
        let mut each: Vec<Signals> = (0..3).map(|_| Signals::default()).collect();
        each.iter_mut().for_each(|s| s.speaks_for(&own));
        assert!(each.iter().all(|s| s.me == own.me));
        let mut world: Vec<Blast> = Vec::new();
        let frame = |now: f64, own: &mut Signals, each: &mut [Signals], world: &mut Vec<Blast>| {
            for s in each.iter_mut() {
                while let Some(b) = s.due_in(now, HERE, &mut own.seen) {
                    world.push(b);
                }
            }
            own.seen.saw(now, around(HERE), world, 0);
            let new = own.new_blasts();
            each.iter_mut().for_each(|s| s.tell(now, &new));
        };
        world.push(blast(5, 10.0));
        frame(100.0, &mut own, &mut each, &mut world);
        assert!(each.iter().all(|s| s.waiting.len() == 1));
        each.iter_mut().for_each(|s| s.waiting.clear());
        let told = BlastPacket { from: 77, to: 0, got: 0, blasts: vec![(1, 0, blast(9, 60.0))] };
        assert!(each[0].hear(200.0, &told.encode()));
        for i in 0..20 {
            frame(200.0 + f64::from(i) * 66.0, &mut own, &mut each, &mut world);
        }
        assert_eq!(world.iter().filter(|b| b.kind == 9).count(), 1);
        assert!(each.iter().all(|s| s.waiting.is_empty()), "an echo");
        for (s, from) in [(0, 77), (1, 88)] {
            let p = BlastPacket { from, to: 0, got: 0, blasts: vec![(2, 0, blast(12, 100.0 + s as f32))] };
            each[s].hear(3000.0, &p.encode());
        }
        frame(3000.0, &mut own, &mut each, &mut world);
        assert_eq!(world.iter().filter(|b| b.kind == 12).count(), 1);
        each[0].hear(3100.0, &BlastPacket { from: 77, to: 0, got: 0, blasts: vec![(3, 0, blast(12, 100.0))] }.encode());
        world.clear();
        for i in 0..60 {
            frame(3200.0 + f64::from(i) * 66.0, &mut own, &mut each, &mut world);
            world.clear();
        }
        each[0].hear(8000.0, &BlastPacket { from: 77, to: 0, got: 0, blasts: vec![(4, 0, blast(12, 100.0))] }.encode());
        frame(8000.0, &mut own, &mut each, &mut world);
        assert_eq!(world.len(), 1);
    }

    #[test]
    fn a_car_and_explosions_told_by_two_parts_are_one_run_of_the_mod() {
        let (mut own, mut part, mut theirs) = (Signals::default(), Signals::default(), Signals::default());
        part.speaks_for(&own);
        let mut t = 0.0;
        for i in 0..40 {
            t += 50.0;
            let lamps = Lamps { horn: i % 2 == 0, ..Lamps::default() };
            own.outgoing(t, Some(lamps)).into_iter().for_each(|p| assert!(theirs.hear(t, &p)));
            part.tell(t, &[New(blast(3, i as f32 * 20.0))]);
            part.outgoing(t, None).into_iter().for_each(|p| assert!(theirs.hear(t, &p)));
        }
        assert!(theirs.gone.iter().all(|g| *g == 0), "never taken for a new start: {:?}", theirs.gone);
        assert!(theirs.theirs.is_some() && !theirs.to_show.is_empty());
    }

    struct Luck(u32);
    impl Luck {
        fn below(&mut self, n: u32) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 16) % n
        }
    }

    #[test]
    fn explosions_appear_once_over_a_bad_line_and_never_echo() {
        for seed in 0..40 {
            let (mut a, mut b, mut luck) = (Game::new(HERE, None), Game::new(HERE, None), Luck(seed));
            let mut line: Vec<(f64, bool, Vec<u8>)> = Vec::new();
            for step in 0..400 {
                let now = f64::from(step) * 66.0;
                if step % 40 == 5 && step < 300 {
                    a.boom(now, blast((step / 40) as u8, step as f32 / 4.0));
                }
                if step % 70 == 20 && step < 300 {
                    b.boom(now, blast(40, -(step as f32) / 4.0));
                }
                for (to_b, sent) in [(true, a.tick(now)), (false, b.tick(now))] {
                    for _ in 0..1 + luck.below(2) {
                        if let Some(p) = sent.clone().filter(|_| luck.below(3) > 0) {
                            line.push((now + f64::from(luck.below(300)), to_b, p));
                        }
                    }
                }
                line.retain(|(at, to_b, p)| {
                    if *at <= now {
                        let to = if *to_b { &mut b } else { &mut a };
                        assert!(to.s.hear(now, p));
                    }
                    *at > now
                });
            }
            let sorted = |v: &[Blast]| {
                let mut v = v.to_vec();
                v.sort_by(|a, b| a.pos[0].total_cmp(&b.pos[0]));
                v
            };
            assert_eq!(sorted(&a.shown), sorted(&b.made), "seed {seed}");
            assert_eq!(sorted(&b.shown), sorted(&a.made), "seed {seed}");
            assert!(a.s.waiting.is_empty() && b.s.waiting.is_empty() && line.is_empty(), "seed {seed}");
        }
    }

    fn two(far: f32, frame: f64, mut each: impl FnMut(f64, &mut Game, &mut Game)) -> (Game, Game) {
        let there = [HERE[0] + far, HERE[1], HERE[2]];
        let (mut a, mut b) = (Game::new(HERE, Some(there)), Game::new(there, Some(HERE)));
        for step in 0..(10_000.0 / frame) as u32 {
            let now = f64::from(step) * frame;
            each(now, &mut a, &mut b);
            let (from_a, from_b) = (a.tick(now), b.tick(now));
            from_a.into_iter().for_each(|p| assert!(b.s.hear(now, &p)));
            from_b.into_iter().for_each(|p| assert!(a.s.hear(now, &p)));
        }
        (a, b)
    }

    fn hits(now: f64, frame: f64, at: f64) -> bool {
        (now..now + frame).contains(&at)
    }

    #[test]
    fn what_the_player_sets_off_beside_a_far_friend_is_told_once() {
        for far in [900.0, 300.0, 200.0, 60.0, 10.0] {
            for frame in [8.0, 16.0, 33.0, 70.0, 120.0] {
                let (a, b) = two(far, frame, |now, a, _| {
                    for (at, x) in [(1000.0, far - 6.0), (1300.0, far + 30.0), (5000.0, far / 2.0)] {
                        if hits(now, frame, at) {
                            a.boom(now, blast(2, x));
                        }
                    }
                });
                let most = if far > 2.0 * REACH { 2 } else { 3 };
                assert_eq!((a.told, b.shown.len()), (most, most), "{far} m, {frame} ms");
                assert_eq!((a.shown.len(), b.told), (0, 0), "{far} m, {frame} ms");
            }
        }
    }

    #[test]
    fn each_explosion_belongs_to_one_of_the_two_looks() {
        let friend = [HERE[0] + 300.0, HERE[1], HERE[2]];
        let looks = [around(HERE), Look { at: friend, but: Some(HERE), long: false }];
        for x in -300..600 {
            let p = blast(1, x as f32).pos;
            let n = looks.iter().filter(|l| l.covers(p)).count();
            assert_eq!(n, usize::from(x > -245 && x < 545), "{x}");
        }
        let mut s = Signals::default();
        s.saw(0.0, looks[0], &[blast(1, 100.0)], 0);
        for i in 1..GONE {
            looks.iter().for_each(|l| s.saw(f64::from(i) * 66.0, *l, &[], 0));
        }
        assert_eq!(s.seen.going.len(), 1);
    }

    #[test]
    fn explosions_never_go_back_and_forth() {
        for far in [900.0, 300.0, 100.0] {
            for frame in [16.0, 70.0] {
                let (a, b) = two(far, frame, |now, a, b| {
                    for i in 0..8 {
                        let (at, x) = (f64::from(i) * 1000.0, (i % 3) as f32 * 20.0);
                        if hits(now, frame, at) {
                            a.boom(now, blast(2, far + x + 8.0));
                            b.boom(now, blast(3, x));
                            b.boom(now, blast(4, far - x));
                        }
                        if hits(now, frame, at + 500.0) {
                            a.world.push((blast(4, far - x), now + 800.0));
                        }
                    }
                });
                assert_eq!((a.told, b.told), (8, 16), "{far} m, {frame} ms");
                assert_eq!(b.shown.len(), 8);
                assert!(b.shown.iter().all(|s| s.kind == 2) && a.shown.iter().all(|s| s.kind != 2));
            }
        }
        let mut s = Signals::default();
        s.to_show.push_back((blast(3, 0.0), 0.0));
        assert!(s.due(0.0, HERE).is_some());
        let me = [HERE[0] + 900.0, HERE[1], HERE[2]];
        for i in 1..500 {
            let now = f64::from(i) * 66.0;
            let look = s.turn(now, me, Some(HERE)).unwrap();
            s.saw(now, look, if look.but.is_some() { &[Blast { kind: 3, pos: HERE }] } else { &[] }, 0);
        }
        assert!(s.waiting.is_empty() && s.came == 0 && s.seen.copies.len() == 1);
    }

    #[test]
    fn more_fires_than_can_be_kept_in_mind_are_not_told_over_and_over() {
        let all: Vec<Blast> = (0..100).map(|i| blast(i % 68, f32::from(i) * 2.0)).collect();
        let mut s = Signals::default();
        for i in 0..5000 {
            s.saw(f64::from(i) * 66.0, around(HERE), &all, 0);
            assert!(s.seen.going.len() <= MOST_GOING && s.seen.copies.len() <= MOST_GOING);
        }
        assert_eq!(s.came, A_SECOND as u32);
        let mut s = Signals::default();
        for i in 0..5000u16 {
            let now = f64::from(i) * 66.0;
            s.to_show.push_back((blast((i % 68) as u8, f32::from(i % 100) * 2.0), now));
            let _ = s.due(now, HERE);
            let burning: Vec<Blast> = s.seen.copies.iter().map(|c| c.blast).collect();
            s.saw(now, around(HERE), &burning, 0);
        }
        assert!(s.came == 0 && s.seen.copies.len() == MOST_GOING);
    }

    fn answers<'a>(all: &'a [Blast], asked: &'a std::cell::Cell<u32>) -> (impl Fn(i32, Place) -> bool + 'a, impl Fn(u8, Place, Place) -> bool + 'a) {
        (move |kind, at| {
            asked.set(asked.get() + 1);
            all.iter().any(|b| (kind == ANY || kind == i32::from(b.kind)) && distance(b.pos, at) < REACH)
        }, move |kind, lo: Place, hi: Place| {
            asked.set(asked.get() + 1);
            all.iter().any(|b| b.kind == kind && (0..3).all(|i| (lo[i]..=hi[i]).contains(&b.pos[i])))
        })
    }

    #[test]
    fn a_quiet_street_costs_one_question_a_look() {
        let (mut s, asked) = (Signals::default(), std::cell::Cell::new(0));
        let (near, inside) = answers(&[], &asked);
        let looks = (0..600).filter(|i| {
            let was = s.seen.looked_at;
            s.look_in(f64::from(*i) * 16.0, HERE, None, &near, &inside);
            s.seen.looked_at != was
        }).count();
        assert!(looks > 100);
        assert_eq!(asked.get(), looks as u32);
    }

    #[test]
    fn a_short_explosion_is_found_in_the_frame_that_notices_it() {
        for x in 0..200 {
            let b = Blast { kind: (x % 68) as u8, pos: [HERE[0] + x as f32 * 1.1 - 100.0, HERE[1] + 7.3 - x as f32 * 0.7, HERE[2] + 0.4] };
            let (mut s, asked) = (Signals::default(), std::cell::Cell::new(0));
            let (near, inside) = answers(std::slice::from_ref(&b), &asked);
            s.look_in(0.0, HERE, None, &near, &inside);
            assert_eq!(s.waiting.len(), 1, "after {} questions", asked.get());
            assert!(asked.get() <= MOST_ASKS && s.waiting[0].blast.kind == b.kind && distance(s.waiting[0].blast.pos, b.pos) < 0.3);
        }
    }

    #[test]
    fn many_at_once_are_looked_for_over_several_frames_and_a_new_one_among_them_is_told_once() {
        for frame in [8.0, 16.0, 33.0] {
            let fires: Vec<Blast> = (0..30u8).map(|i| Blast { kind: i % 4, pos: [HERE[0] + f32::from(i) * 7.0 - 100.0, HERE[1] + f32::from(i % 7) * 9.0, HERE[2]] }).collect();
            let mut s = Signals::default();
            let (mut long, mut told) = (0, Vec::new());
            for i in 0..(20_000.0 / frame) as u32 {
                let now = f64::from(i) * frame;
                let mut all = fires.clone();
                if (12_000.0..12_330.0).contains(&now) {
                    all.push(blast(50, 60.0));
                }
                let (before, asked) = (s.came, std::cell::Cell::new(0));
                let (near, inside) = answers(&all, &asked);
                s.look_in(now, HERE, None, &near, &inside);
                assert!(asked.get() <= MOST_ASKS, "{}", asked.get());
                long += u32::from(s.seen.search.is_some());
                told.extend(s.waiting.iter().filter(|w| w.id >= before).map(|w| w.blast));
                s.waiting.clear();
            }
            assert!(long > 100, "{long}");
            assert_eq!(told.iter().filter(|b| b.kind == 50).count(), 1, "{frame} ms");
            for f in &fires {
                assert!(told.iter().filter(|t| t.kind == f.kind && distance(t.pos, f.pos) < SAME).count() <= 1, "{frame} ms");
            }
        }
    }

    #[test]
    fn with_more_going_on_than_one_look_can_place_every_type_still_gets_its_turn() {
        let fires: Vec<Blast> = (0..32u8).map(|i| Blast { kind: i % 4, pos: [HERE[0] + f32::from(i) * 7.0 - 110.0, HERE[1] + f32::from(i % 7) * 9.0, HERE[2] + f32::from(i % 5)] }).collect();
        for friend in [None, Some([HERE[0] + 60.0, HERE[1], HERE[2]])] {
            let (mut s, asked) = (Signals::default(), std::cell::Cell::new(0));
            let (near, inside) = answers(&fires, &asked);
            for i in 0..200 {
                s.look_in(f64::from(i) * 16.0, HERE, friend, &near, &inside);
            }
            assert!(fires.iter().all(|f| s.seen.going.iter().any(|g| g.blast.kind == f.kind && distance(g.blast.pos, f.pos) < 0.3)), "{}", s.seen.going.len());
        }
        let (mut s, asked) = (Signals::default(), std::cell::Cell::new(0));
        s.seen.here_last = true;
        let (near, inside) = answers(&fires, &asked);
        let at = [HERE[0] + 60.0, HERE[1], HERE[2]];
        let mut search = Search::new(s.turn(0.0, HERE, Some(at)).unwrap(), 0, 0, &mut u32::MAX.clone(), |k| near(k, at));
        assert!(search.go(&mut 2000, inside) && search.blasts.is_empty() && asked.get() < 300, "{}", asked.get());
    }

    #[test]
    fn one_on_a_moving_car_isnt_told_again_after_a_long_look_nor_a_second_one_beside_it_lost() {
        let long = Look { long: true, ..around(HERE) };
        let mut s = Signals::default();
        s.saw(0.0, long, &[blast(2, 0.0)], 0);
        s.saw(130.0, long, &[blast(2, 4.0)], 0);
        assert_eq!(s.came, 1);
        s.saw(260.0, long, &[blast(2, 8.0), blast(2, 4.0)], 0);
        assert_eq!(s.waiting.iter().map(|w| w.blast).collect::<Vec<_>>(), [blast(2, 0.0), blast(2, 8.0)]);
        s.saw(330.0, around(HERE), &[blast(2, 4.0), blast(2, 8.0)], 0);
        assert_eq!(s.came, 2);
    }

    #[test]
    fn a_look_asks_a_bounded_number_of_times_and_one_type_doesnt_starve_the_rest() {
        let there = |kind| match kind { 7 => Some(blast(7, 30.0).pos), 9 => Some(blast(9, -60.0).pos), _ => None };
        let (mut from, mut later, mut kinds) = (0, 0, std::collections::HashSet::new());
        for _ in 0..3 {
            let mut asked = 0;
            let mut asks = MOST_ASKS;
            let mut search = Search::new(around(HERE), from, later, &mut asks, |k| k == ANY || k == 5 || there(k).is_some());
            while !search.go(&mut asks, |k, lo, hi| {
                asked += 1;
                k == 5 || there(k.into()).is_some_and(|p| (0..3).all(|i| (lo[i]..=hi[i]).contains(&p[i])))
            }) {
                asks = MOST_ASKS;
            }
            assert!(asked <= MOST_BOXES, "{asked}");
            assert!(search.unsure >> 5 & 1 == 1);
            (from, later) = (search.next, search.unsure);
            kinds.extend(search.blasts.iter().map(|b| b.kind));
        }
        assert_eq!(kinds, [7, 9].into());
        let mut s = Signals::default();
        s.saw(0.0, around(HERE), &[blast(5, 0.0)], 0);
        (1..100).for_each(|i| s.saw(f64::from(i) * 66.0, around(HERE), &[], 1 << 5));
        s.saw(6600.0, around(HERE), &[blast(5, 0.0)], 0);
        assert_eq!(s.came, 1);
        for bad in [f32::NAN, f32::INFINITY, 1e9] {
            assert_eq!(s.turn(1e6, HERE, Some([bad, 0.0, 0.0])).map(|l| l.at), Some(HERE));
            s.seen.looked_at = f64::MIN;
        }
    }

    fn flashing(now: f64) -> bool {
        now % 800.0 < 400.0
    }

    #[test]
    fn a_flashing_indicator_is_told_as_on_until_it_is_really_off() {
        let car = Entity { lo: 1, hi: 1 };
        for frame in [8.0, 16.0, 70.0, 150.0] {
            let (mut s, mut told) = (Signals::default(), Vec::new());
            for i in 0..(20_000.0 / frame) as u32 {
                let now = f64::from(i) * frame;
                let lit = now < 12_000.0 && flashing(now);
                let (left, right) = s.blink.see(now, car, (lit, lit && now >= 6000.0));
                s.drive(Some(Lamps { chosen: Chosen { lights: Lights::Low, left, right }, ..Lamps::default() }));
                if let Some(p) = s.car_packet(now) {
                    let c = p.lamps.unwrap().chosen;
                    if told.last().is_none_or(|t: &(bool, bool, f64)| (t.0, t.1) != (c.left, c.right)) {
                        told.push((c.left, c.right, now));
                    }
                }
            }
            assert_eq!(told.iter().map(|t| (t.0, t.1)).collect::<Vec<_>>(), [(true, false), (true, true), (false, false)], "{frame} ms");
            assert!(told[2].2 < 12_000.0 + 1500.0);
        }
        let mut b = Blink::default();
        assert_eq!(b.see(0.0, car, (true, false)), (true, false));
        assert_eq!(b.see(10.0, car, (false, true)), (false, true));
        assert_eq!(b.see(909.0, car, (false, false)), (false, true));
        assert_eq!(b.see(1808.0, car, (false, false)), (false, true));
        assert_eq!(b.see(1809.0, car, (false, false)), (false, false));
        b.see(1900.0, car, (true, true));
        assert_eq!(b.see(1901.0, Entity { lo: 2, hi: 1 }, (false, false)), (false, false));
    }

    #[test]
    fn a_copys_indicators_are_set_once_and_again_only_when_they_went_out() {
        let car = Entity { lo: 1, hi: 1 };
        let want = |on| Lamps { chosen: Chosen { lights: Lights::Low, left: on, right: on }, ..Lamps::default() };
        for frame in [16.0, 70.0] {
            let mut s = Signals::default();
            let (mut since, mut set) = (None, Vec::new());
            for i in 0..(30_000.0 / frame) as u32 {
                let now = f64::from(i) * frame;
                if hits(now, frame, 10_000.0) {
                    since = None;
                }
                let lit = since.is_some_and(|t| !flashing(now - t));
                let is = Chosen { lights: Lights::Low, left: lit, right: lit };
                for o in s.copy_orders(now, car, want(now < 20_000.0), || Some(is), || (None, None)) {
                    if let Order::Indicators { left, .. } = o {
                        since = left.then_some(now);
                        set.push((left, now));
                    }
                }
            }
            assert_eq!(set.iter().map(|o| o.0).collect::<Vec<_>>(), [true, true, false], "{set:?}");
            assert!((10_000.0..13_000.0).contains(&set[1].1) && set[2].1 < 20_100.0, "{set:?}");
        }
    }

    #[test]
    fn a_copy_is_known_while_it_lasts_and_so_is_what_it_sets_off() {
        let mut s = Signals::default();
        s.to_show.push_back((blast(3, 0.0), 0.0));
        assert_eq!(s.due(0.0, HERE), Some(blast(3, 0.0)));
        for i in 1..1000 {
            let found = [blast(3, 1.5), blast(9, 2.0)];
            s.saw(f64::from(i) * 66.0, around(HERE), &found[..if i > 2 { 2 } else { 1 }], 0);
        }
        assert!(s.waiting.is_empty() && s.seen.going.is_empty());
        let away = [HERE[0] + 900.0, HERE[1], HERE[2]];
        (1000..2000).for_each(|i| s.saw(f64::from(i) * 66.0, around(away), &[], 0));
        s.saw(2000.0 * 66.0, around(HERE), &[blast(3, 0.0), blast(9, 2.0)], 0);
        assert!(s.waiting.is_empty());
        s.stop();
        s.saw(2001.0 * 66.0, around(HERE), &[blast(3, 0.0)], 0);
        assert!(s.waiting.is_empty());
        s.saw(2002.0 * 66.0, around(HERE), &[blast(3, 40.0)], 0);
        assert_eq!(s.waiting.len(), 1);
        (2003..2060).for_each(|i| s.saw(f64::from(i) * 66.0, around(HERE), &[], 0));
        s.saw(2060.0 * 66.0, around(HERE), &[blast(3, 0.0)], 0);
        assert_eq!(s.waiting.len(), 2);
    }

    #[test]
    fn one_that_both_games_had_is_not_doubled() {
        let mut s = Signals::default();
        s.saw(0.0, around(HERE), &[blast(7, 0.0)], 0);
        s.to_show.push_back((blast(7, 3.5), 0.0));
        assert_eq!(s.due(10.0, HERE), None);
    }

    fn packet(from: u32, to: u32, got: u32, ids: std::ops::Range<u32>) -> Vec<u8> {
        let blasts = ids.map(|i| (i, 0, blast(1, i as f32 * 10.0))).collect();
        BlastPacket { from, to, got, blasts }.encode()
    }

    #[test]
    fn either_side_may_start_again() {
        let mut s = Signals::default();
        s.hear(0.0, &packet(5, 0, 0, 1..3));
        s.hear(0.0, &packet(5, 0, 0, 1..4));
        assert_eq!((s.to_show.len(), s.got), (3, 3));
        s.hear(1.0, &packet(6, 0, 0, 1..2));
        s.hear(2.0, &packet(5, 0, 0, 1..4));
        s.hear(3.0, &packet(6, 0, 0, 1..2));
        assert_eq!((s.to_show.len(), s.got, s.peer), (4, 1, 6));
        s.saw(4.0, around(HERE), &[blast(2, 0.0)], 0);
        let id = s.waiting[0].id;
        s.hear(5.0, &packet(6, s.me ^ 1, id + 9, 0..0));
        assert_eq!(s.waiting.len(), 1);
        s.hear(5.0, &packet(6, s.me, id, 0..0));
        assert!(s.waiting.is_empty());
        let before = s.me;
        s.stop();
        assert!(s.me != before && s.to_show.is_empty() && s.peer == 0);
    }

    #[test]
    fn floods_and_old_news_are_dropped() {
        let mut s = Signals::default();
        for n in 0..1000u32 {
            s.hear(f64::from(n), &packet(n + 7, 0, 0, 1..17));
            while s.due(f64::from(n), HERE).is_some() {}
        }
        assert!(s.seen.copies.len() <= 2 * A_SECOND as usize, "{}", s.seen.copies.len());
        let mut s = Signals::default();
        let old = BlastPacket { from: 1, to: 0, got: 0, blasts: vec![(1, 2500, blast(1, 0.0)), (2, 1500, blast(1, 0.0))] };
        s.hear(0.0, &old.encode());
        assert_eq!(s.to_show.len(), 1);
        assert_eq!(s.due(600.0, HERE), None);
        s.hear(0.0, &packet(1, 0, 0, 60..61));
        assert_eq!(s.to_show.len(), 1);
        assert_eq!(s.due(0.0, HERE), None);
        for i in 0..100u8 {
            s.saw(f64::from(i), around(HERE), &[blast(i % 68, f32::from(i) * 2.0)], 0);
        }
        assert!(s.waiting.len() <= A_SECOND as usize);
        assert!(s.blast_packet(1000.0).unwrap().encode().len() < 400);
        assert!(s.blast_packet(9000.0).is_none());
    }

    #[test]
    fn malformed_packets_are_refused() {
        let good = packet(1, 2, 3, 1..3);
        let p = BlastPacket::decode(&good).unwrap();
        assert_eq!((p.from, p.to, p.got, p.blasts.len(), p.encode() == good), (1, 2, 3, 2, true));
        let chosen = Chosen { lights: Lights::High, left: true, right: false };
        let lamps = Lamps { engine: Some(false), siren: true, wail: true, horn: true, chosen };
        let car = CarPacket { from: 9, number: 4, presses: 200, lamps: Some(lamps) };
        assert_eq!(CarPacket::decode(&car.encode()), Some(car));
        let none = CarPacket { lamps: None, ..car };
        assert_eq!(CarPacket::decode(&none.encode()), Some(none));
        let mut s = Signals::default();
        for whole in [&good, &car.encode()] {
            for cut in 1..whole.len() {
                let b = &whole[..cut];
                assert!(CarPacket::decode(b).is_none() && BlastPacket::decode(b).is_none_or(|_| cut % 19 == 14), "{cut}");
                assert!(s.hear(0.0, b));
            }
        }
        for bad in [Blast { kind: TYPES, pos: HERE }, Blast { kind: 1, pos: [f32::NAN; 3] }, Blast { kind: 1, pos: [0.0, f32::INFINITY, 0.0] },
            Blast { kind: 1, pos: [0.0, 0.0, 1e9] }] {
            assert!(BlastPacket::decode(&BlastPacket { from: 1, to: 0, got: 0, blasts: vec![(1, 0, bad)] }.encode()).is_none());
        }
        let same = BlastPacket { from: 1, to: 0, got: 0, blasts: vec![(4, 0, blast(1, 0.0)); 2] };
        assert!(BlastPacket::decode(&same.encode()).is_none());
        assert!(BlastPacket::decode(&packet(1, 0, 0, 1..40)).is_none());
        let mut b = car.encode();
        b[11] = 4;
        assert!(CarPacket::decode(&b).is_none());
        let mut luck = Luck(1);
        for _ in 0..20_000 {
            let mut b = vec![TAG, 1 + luck.below(2) as u8];
            b.extend((0..luck.below(60)).map(|_| luck.below(256) as u8));
            s.hear(0.0, &b);
        }
        assert!(!s.hear(0.0, &[1, 2, 3]) && !s.hear(0.0, &[]));
    }

    #[test]
    fn explosions_are_found_where_they_are() {
        let spots = [[150.3, -330.0, 12.2], [101.0, -200.0, 10.0], [104.5, -200.0, 10.0], HERE, [-149.9, 49.9, 250.0]];
        let find = |each: u32, inside: &dyn Fn(Place, Place) -> bool| {
            let (mut h, mut left) = (Halving::new(HERE), MOST_BOXES);
            loop {
                match h.go(None, &mut each.clone(), &mut left, inside) {
                    Went::Later => {}
                    Went::Done => return (Some(h.found), left),
                    Went::Lost => return (None, left),
                }
            }
        };
        let there = |lo: Place, hi: Place| spots.iter().any(|p| (0..3).all(|i| (lo[i]..=hi[i]).contains(&p[i])));
        let (found, left) = find(u32::MAX, &there);
        assert_eq!(find(7, &there), (found.clone(), left));
        let found = found.unwrap();
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(spots.iter().all(|s| found.iter().any(|p| distance(*p, *s) < 1.3)));
        assert!(MOST_BOXES - left < 1000, "{left}");
        assert_eq!(find(u32::MAX, &|_, _| false).0, Some(vec![]));
        assert_eq!(find(u32::MAX, &|_, _| true).0, None);
        let wide = find(u32::MAX, &|lo, hi| distance(std::array::from_fn(|i| spots[0][i].clamp(lo[i], hi[i])), spots[0]) < 6.0).0;
        assert!(wide.is_none_or(|w| w.len() <= MOST));
    }

    #[test]
    fn lights_are_what_the_car_shows_without_the_short_gaps_at_night() {
        let c = |lights, left, right| Chosen { lights, left, right };
        assert_eq!(lamps_of(true, false, false, false, false), c(Lights::Low, false, false));
        assert_eq!(lamps_of(true, true, true, false, false), c(Lights::High, true, false));
        assert_eq!(lamps_of(false, false, false, false, true), c(Lights::Off, true, true));
        let (a, b) = (Entity { lo: 1, hi: 1 }, Entity { lo: 2, hi: 1 });
        let mut s = Steady::default();
        assert_eq!(s.see(0.0, a, Lights::Low, true), Lights::Low);
        assert_eq!(s.see(100.0, a, Lights::Off, true), Lights::Low, "a gap");
        assert_eq!(s.see(300.0, a, Lights::Low, true), Lights::Low);
        assert_eq!(s.see(900.0, a, Lights::Off, true), Lights::Low, "another gap, counted anew");
        assert_eq!(s.see(1600.0, a, Lights::Off, true), Lights::Off, "day has come");
        s.see(1700.0, a, Lights::High, false);
        assert_eq!(s.see(1716.0, a, Lights::Off, false), Lights::Off, "switched off: at once");
        s.see(1800.0, a, Lights::Low, true);
        assert_eq!(s.see(1816.0, b, Lights::Off, true), Lights::Off, "another car");
        assert_eq!(orders(Lamps::default(), Lamps { chosen: c(Lights::Low, true, true), ..Lamps::default() }),
            [Order::Lights(Lights::Low), Order::Indicators { left: true, right: true }]);
    }

    #[test]
    fn sirens_of_the_traffic_go_on_and_off() {
        let e = |n| Entity { lo: n, hi: 1 };
        let p = SirenPacket { from: 3, number: 4, police: true, on: vec![5, 9] };
        let b = p.encode();
        assert_eq!(SirenPacket::decode(&b), Some(p.clone()));
        assert!(SirenPacket::decode(&b[..b.len() - 1]).is_none() && SirenPacket::decode(&b[..10]).is_none());
        assert!(SirenPacket::decode(&SirenPacket { on: vec![1; 33], ..p.clone() }.encode()).is_none());
        let mut s = Sirens::default();
        assert!(!s.tells(0.0, vec![]));
        assert_eq!((1..12).filter(|i| s.tells(f64::from(*i) * 300.0, vec![9, 5])).count(), 5);
        assert_eq!((12..40).filter(|i| s.tells(f64::from(*i) * 300.0, vec![])).count(), 3);
        let mut s = Signals::default();
        assert!(s.hear(0.0, &b));
        let s = &mut s.sirens[1];
        assert_eq!(s.switch(10.0, &[(5, e(5)), (6, e(6))]), [(e(5), true)]);
        assert!(s.switch(20.0, &[(5, e(5)), (6, e(6))]).is_empty());
        assert_eq!(s.switch(6000.0, &[(5, e(5))]), [(e(5), false)]);
    }

    #[test]
    fn the_newest_state_of_the_car_wins() {
        let mut s = Signals::default();
        let on = |siren| Some(Lamps { siren, ..Lamps::default() });
        let p = |from, number, siren| CarPacket { from, number, lamps: on(siren), presses: 0 }.encode();
        let siren = |s: &Signals| s.theirs.unwrap().0.lamps.unwrap().siren;
        s.hear(0.0, &p(1, 5, true));
        s.hear(0.0, &p(1, 4, false));
        assert!(siren(&s));
        s.hear(0.0, &p(2, 1, false));
        s.hear(0.0, &p(1, 6, true));
        assert!(!siren(&s));
        s.parted();
        s.hear(0.0, &p(1, 7, true));
        assert!(siren(&s));

        let mut sent = |from: u32, to: u32, l| (from..to).filter(|t| s.outgoing(f64::from(*t) * 16.0, l).is_some()).count();
        assert_eq!(sent(0, 10, None), 0);
        assert_eq!(sent(10, 11, on(true)), 1);
        assert_eq!(sent(11, 73, on(true)), 3);
        assert_eq!(sent(73, 700, on(true)), 10);
        assert_eq!(sent(700, 5000, None), 4);
    }

    #[test]
    fn a_short_tap_of_the_horn_is_heard_once_and_a_long_one_goes_on() {
        let mut s = Signals::default();
        let l = |horn| Some(Lamps { horn, ..Lamps::default() });
        for horn in [false, true, false, false] {
            s.drive(l(horn));
        }
        assert_eq!((s.presses, s.mine), (1, l(false)));
        let mut h = Horn::default();
        assert!(h.sounds(0.0, 4, false).is_none());
        assert_eq!(h.sounds(16.0, 5, false), Some(400));
        assert!(h.sounds(500.0, 5, false).is_none());
        let long: Vec<u64> = (0..120).filter_map(|i| h.sounds(1000.0 + f64::from(i) * 16.0, 6, true)).collect();
        assert_eq!(long, [400; 6]);
    }

    #[test]
    fn a_held_horn_goes_on_without_a_break_however_long_the_frames() {
        // Frame after frame of `ms`, some a little longer: from when it first sounds, it sounds till each next time.
        let breaks = |ms: f64, jitter: f64| {
            let (mut h, mut until, mut now, mut longest) = (Horn::default(), None::<f64>, 0.0, 0u64);
            for i in 0..200 {
                now += ms + if i % 3 == 0 { jitter } else { 0.0 };
                // It is asked each frame, before the horn is held as well.
                if let Some(long) = h.sounds(now, 0, i >= 5) {
                    if until.is_some_and(|u| u < now) { return Err(now) }
                    until = Some(now + long as f64);
                    longest = longest.max(long);
                }
            }
            Ok(longest)
        };
        for ms in [8.0, 16.0, 1000.0 / 30.0] {
            assert_eq!(breaks(ms, 0.0), Ok(400), "{ms} ms");
        }
        for (ms, jitter) in [(50.0, 10.0), (100.0, 0.0), (210.0, 0.0), (180.0, 40.0), (240.0, 20.0)] {
            assert!(breaks(ms, jitter).is_ok_and(|l| l as f64 <= 400.0 + ms + jitter), "{ms} ms: {:?}", breaks(ms, jitter));
        }
        // A short tap sounds as long as ever, and after one long frame alone it is soon as before.
        let mut h = Horn::default();
        h.sounds(0.0, 0, false);
        assert_eq!(h.sounds(250.0, 1, false), Some(400));
        assert!(h.sounds(270.0, 1, true).is_none());
        let after: Vec<u64> = (1..100).filter_map(|i| h.sounds(270.0 + f64::from(i) * 16.0, 1, true)).collect();
        assert!(after[0] > 400 && after[2..].iter().all(|l| *l == 400), "{after:?}");
    }

    #[test]
    fn a_car_is_only_told_what_changed() {
        assert!(orders(Lamps::default(), Lamps::default()).is_empty());
        let chosen = Chosen { lights: Lights::High, left: true, right: false };
        let a = Lamps { engine: Some(true), siren: true, wail: false, horn: true, chosen };
        let all = [Order::Engine(true), Order::Siren { on: true, wail: false }, Order::Lights(Lights::High), Order::Indicators { left: true, right: false }];
        assert_eq!(orders(Lamps::default(), a), all);
        assert!(orders(a, a).is_empty());
        assert!(orders(a, Lamps { engine: None, horn: false, ..a }).is_empty());
        assert_eq!(orders(a, Lamps { engine: Some(false), ..a }), [Order::Engine(false)]);
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let lamps = Lamps { engine: Some(true), siren: true, wail: false, horn: true, chosen: Chosen { lights: Lights::Low, left: true, right: false } };
        let car = CarPacket { from: 5, number: 1, lamps: Some(lamps), presses: 2 };
        let sirens = SirenPacket { from: 5, number: 2, police: true, on: vec![1, 2, 3] };
        let pedals = crate::cars::pedals::Pedals { steer: 0.5, gas: 1.0, brake: 0.0, hand: false };
        let pedals = crate::cars::pedals::Told::default().due(0.0, 5, pedals).unwrap();
        let mut s = Signals::default();
        crate::state::shaken(&[car.encode(), sirens.encode(), packet(5, 0, 0, 1..4), pedals], |b| {
            s.hear(0.0, b);
        });
        assert!(s.to_show.len() <= MOST && s.sirens.iter().all(|x| x.theirs.as_ref().is_none_or(|t| t.0.len() <= MOST_SIRENS)));
    }
}
