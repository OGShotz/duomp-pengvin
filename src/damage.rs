use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::hash::{BuildHasher, RandomState};
use std::sync::Mutex;
use std::time::Instant;

use crate::game::{self, Entity, f, unf, yes};
use crate::motion::{distance, wrap};

pub const TAG: u8 = 13;
const OWN: u8 = 1;
const TRAFFIC: u8 = 2;
const HIT: u8 = 3;
const CLAIM: u8 = 4;
const NO: u8 = 5;

pub const DRIVEN: u16 = 0;

type Place = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parts {
    pub health: [f32; 3],
    pub doors: u8,
    pub tyres: u8,
    pub glass: u8,
    pub fire: bool,
}

impl Default for Parts {
    fn default() -> Parts {
        Parts { health: [1.0; 3], doors: 0, tyres: 0, glass: 0, fire: false }
    }
}

const PIECES: u8 = 6;
const ALL: u8 = (1 << PIECES) - 1;
const SLIGHT: f32 = 0.02;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Loss {
    health: [f32; 3],
    doors: u8,
    tyres: u8,
    glass: u8,
}

impl Loss {
    fn between(was: Parts, is: Parts) -> Loss {
        let glass = is.glass & !was.glass;
        let sure = glass.count_ones() < 3 || was.health[0] - is.health[0] > 0.05;
        Loss {
            health: std::array::from_fn(|i| Some(was.health[i] - is.health[i]).filter(|l| *l > SLIGHT / 2.0).unwrap_or(0.0)),
            doors: is.doors & !was.doors,
            tyres: is.tyres & !was.tyres,
            glass: if sure { glass } else { 0 },
        }
    }

    fn nothing(&self) -> bool {
        *self == Loss::default()
    }

    fn bump(self) -> Loss {
        Loss { health: [0.0; 3], ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    Health(usize, f32),
    Door(u8),
    Tyre(u8),
    Window(u8),
    Fire(bool),
    Fix,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Tries([[u8; PIECES as usize]; 3], bool);

fn orders(have: Parts, want: Parts, tries: &mut Tries) -> Vec<Order> {
    let mut v: Vec<Order> = (0..3).filter(|i| want.health[*i] < have.health[*i] - SLIGHT).map(|i| Order::Health(i, want.health[i])).collect();
    let kinds: [(u8, fn(u8) -> Order); 3] = [(want.doors & !have.doors, Order::Door), (want.tyres & !have.tyres, Order::Tyre), (want.glass & !have.glass, Order::Window)];
    for ((bits, order), tried) in kinds.into_iter().zip(&mut tries.0) {
        for i in (0..PIECES).filter(|i| bits >> i & 1 != 0) {
            if tried[usize::from(i)] < 2 {
                tried[usize::from(i)] += 1;
                v.push(order(i));
            }
        }
    }
    if want.fire != tries.1 && (tries.1 || !have.fire) {
        tries.1 = want.fire;
        v.push(Order::Fire(want.fire));
    }
    v
}

const ONE_CRASH_MS: f64 = 1000.0;

struct Owned {
    entity: Entity,
    is: Parts,
    raw: Option<[u8; 3]>,
    without: u8,
    repairs: u8,
    lately: VecDeque<(f64, [f32; 3])>,
    credit: (f64, [f32; 3]),
    told: (u32, f64),
    seen: f64,
    bumped: bool,
}

impl Owned {
    fn new(entity: Entity) -> Owned {
        Owned { entity, is: Parts::default(), raw: None, without: 0, repairs: 0, lately: VecDeque::new(), credit: (f64::MIN, [0.0; 3]), told: (u32::MAX, f64::MIN), seen: 0.0, bumped: false }
    }

    fn changed(&mut self) {
        self.told.0 = 0;
    }

    fn fresh(&mut self, now: f64) -> bool {
        self.lately.retain(|l| now - l.0 < ONE_CRASH_MS);
        self.lately.iter().any(|l| l.1.iter().any(|h| *h > SLIGHT))
    }

    fn health(&mut self, now: f64, h: [f32; 3], raised: bool) -> Vec<Order> {
        let was = self.is.health;
        let first = self.raw.is_none();
        if !first && !raised && (h[0] - was[0] > 0.05 || h[1] - was[1] > 0.2) {
            self.repair();
            self.is.health = h;
            return Vec::new();
        }
        let mut lost: [f32; 3] = std::array::from_fn(|i| (was[i] - h[i]).max(0.0));
        let mut back = Vec::new();
        self.is.health = h;
        if now - self.credit.0 < ONE_CRASH_MS && !first {
            for i in 0..3 {
                let again = lost[i].min(self.credit.1[i]);
                if again > SLIGHT / 2.0 {
                    self.credit.1[i] -= again;
                    lost[i] -= again;
                    self.is.health[i] += again;
                    back.push(Order::Health(i, self.is.health[i]));
                }
            }
        }
        if !first && lost.iter().any(|l| *l > 0.0) {
            self.lately.push_back((now, lost));
            self.lately.retain(|l| now - l.0 < ONE_CRASH_MS);
        }
        if (0..3).any(|i| (self.is.health[i] - was[i]).abs() > SLIGHT / 4.0) {
            self.changed();
        }
        back
    }

    fn pieces(&mut self, now: f64, p: Parts) {
        let dented = self.is.health[0] < 0.5 || self.fresh(now);
        let raw = [p.doors, p.tyres, p.glass].map(|b| b & ALL);
        let is = [self.is.doors, self.is.tyres, self.is.glass];
        let next: [u8; 3] = std::array::from_fn(|i| match self.raw {
            None => if raw[i] == ALL && !dented { 0 } else { raw[i] },
            Some(old) => {
                let new = raw[i] & !old[i];
                is[i] & raw[i] | if new.count_ones() < 3 || dented { new } else { 0 }
            }
        });
        match self.raw {
            None if self.is.health[0] > 0.95 => self.without = raw[2],
            Some(_) if is[0] | is[1] != 0 && next[0] | next[1] == 0 => self.repair(),
            _ => {}
        }
        self.raw = Some(raw);
        if next != is || p.fire != self.is.fire {
            [self.is.doors, self.is.tyres, self.is.glass] = next;
            self.is.fire = p.fire;
            self.changed();
        }
    }

    fn repair(&mut self) {
        self.repairs = self.repairs.wrapping_add(1);
        self.is = Parts::default();
        self.lately.clear();
        self.credit = (f64::MIN, [0.0; 3]);
        self.changed();
    }

    fn report(&mut self, now: f64, l: Loss) -> Vec<Order> {
        self.lately.retain(|l| now - l.0 < ONE_CRASH_MS);
        if now - self.credit.0 >= ONE_CRASH_MS {
            self.credit.1 = [0.0; 3];
        }
        let mut v = Vec::new();
        for i in 0..3 {
            let here: f32 = self.lately.iter().map(|l| l.1[i]).sum();
            let more = (l.health[i] - here).clamp(0.0, 1.0).min(self.is.health[i].max(0.0));
            if more > SLIGHT / 2.0 {
                self.is.health[i] -= more;
                self.credit.1[i] += more;
                self.credit.0 = now;
                v.push(Order::Health(i, self.is.health[i]));
            }
        }
        v.extend((0..PIECES).filter(|i| (l.doors & !self.is.doors) >> i & 1 != 0).map(Order::Door));
        v.extend((0..PIECES).filter(|i| (l.tyres & !self.is.tyres) >> i & 1 != 0).map(Order::Tyre));
        v.extend((0..PIECES).filter(|i| (l.glass & !self.is.glass) >> i & 1 != 0).map(Order::Window));
        if !v.is_empty() {
            self.changed();
        }
        v
    }

    fn worth(&self) -> bool {
        let p = self.is;
        self.bumped || self.repairs != 0 || p.fire || p.doors | p.tyres | p.glass & !self.without != 0 || p.health.iter().any(|h| *h < 1.0 - SLIGHT)
    }

    fn due(&self, now: f64) -> bool {
        self.raw.is_some() && self.worth() && now - self.told.1 >= match self.told.0 {
            0 => 50.0,
            1..3 => 150.0,
            _ => 2000.0,
        }
    }

    fn state(&self) -> Told {
        Told { repairs: self.repairs, parts: self.is }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Told {
    repairs: u8,
    parts: Parts,
}

struct Heard {
    number: u32,
    at: f64,
    told: Told,
    which: Option<(u8, u64, Place)>,
    copy: Option<Copy_>,
}

struct Copy_ {
    entity: Entity,
    repairs: u8,
    done: Option<Told>,
    at: f64,
    tries: Tries,
    sure: bool,
}

impl Heard {
    fn meet(&mut self, e: Entity) -> &mut Copy_ {
        if self.copy.as_ref().is_none_or(|c| c.entity != e) {
            self.copy = Some(Copy_ { entity: e, repairs: self.told.repairs, done: None, at: f64::MIN, tries: Tries::default(), sure: self.which.is_none() });
        }
        self.copy.as_mut().expect("just put there")
    }

    fn due(&mut self, now: f64, e: Entity) -> bool {
        let told = self.told;
        let c = self.meet(e);
        now - c.at >= if c.done == Some(told) { 2000.0 } else { 200.0 }
    }

    fn step(&mut self, now: f64, e: Entity, have: Parts, calm: bool) -> Vec<Order> {
        let told = self.told;
        let c = self.meet(e);
        c.at = now;
        if c.repairs != told.repairs {
            (c.repairs, c.tries, c.done) = (told.repairs, Tries::default(), None);
            return vec![Order::Fix];
        }
        let steady = c.done.replace(told) == Some(told);
        let mut v = orders(have, told.parts, &mut c.tries);
        if steady && calm {
            let want = told.parts.health;
            v.extend((0..3).filter(|i| want[*i] > have.health[*i] + SLIGHT).map(|i| Order::Health(i, want[i])));
            if have.fire && !told.parts.fire && !v.contains(&Order::Fire(false)) {
                v.push(Order::Fire(false));
            }
        }
        v
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    id: u32,
    key: u16,
    model: u64,
    kick: Place,
    spin: Place,
    loss: Loss,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Flight {
    key: u16,
    done: bool,
    pos: Place,
    rot: Place,
    vel: Place,
}

#[derive(Clone, Debug, PartialEq)]
enum Say {
    Own { car: u8, model: u64, pos: Place, told: Told },
    Traffic(Vec<(u16, Told)>),
    Hit(Hit, u16),
    Claim(Flight),
    No(u16),
}

const MOST_STATES: usize = 60;

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 250.0).round() as u8
}

fn small(b: &mut Vec<u8>, v: Place, scale: f32) {
    v.iter().for_each(|f| b.extend(((f * scale).round() as i16).to_le_bytes()));
}

impl Told {
    fn write(&self, b: &mut Vec<u8>) {
        let p = self.parts;
        b.extend([self.repairs, p.fire.into(), p.doors, p.tyres, p.glass]);
        b.extend(p.health.map(byte));
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take::<1>().map(|b| b[0])
    }
    fn short(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }
    fn number(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }
    fn floats(&mut self, most: f32) -> Option<Place> {
        let mut out = [0.0; 3];
        for v in &mut out {
            *v = f32::from_le_bytes(self.take()?);
            if !(v.abs() <= most) {
                return None;
            }
        }
        Some(out)
    }
    fn small(&mut self, scale: f32) -> Option<Place> {
        let mut out = [0.0; 3];
        for v in &mut out {
            *v = f32::from(i16::from_le_bytes(self.take()?)) / scale;
        }
        Some(out)
    }
    fn share(&mut self) -> Option<f32> {
        self.byte().filter(|b| *b <= 250).map(|b| f32::from(b) / 250.0)
    }
    fn shares(&mut self) -> Option<[f32; 3]> {
        Some([self.share()?, self.share()?, self.share()?])
    }
    fn pieces(&mut self) -> Option<[u8; 3]> {
        self.take::<3>().filter(|b| b.iter().all(|b| *b <= ALL))
    }
    fn told(&mut self) -> Option<Told> {
        let (repairs, fire, [doors, tyres, glass]) = (self.byte()?, self.byte()?, self.pieces()?);
        (fire < 2).then_some(())?;
        Some(Told { repairs, parts: Parts { health: self.shares()?, doors, tyres, glass, fire: fire == 1 } })
    }
}

const FASTEST: f32 = 150.0;

impl Say {
    fn encode(&self, from: u32, number: u32) -> Vec<u8> {
        let kind = match self {
            Say::Own { .. } => OWN,
            Say::Traffic(_) => TRAFFIC,
            Say::Hit(..) => HIT,
            Say::Claim(_) => CLAIM,
            Say::No(_) => NO,
        };
        let mut b = vec![TAG, kind];
        b.extend(from.to_le_bytes());
        b.extend(number.to_le_bytes());
        let floats = |b: &mut Vec<u8>, v: Place| v.iter().for_each(|f| b.extend(f.to_le_bytes()));
        match self {
            Say::Own { car, model, pos, told } => {
                b.push(*car);
                b.extend(model.to_le_bytes());
                floats(&mut b, *pos);
                told.write(&mut b);
            }
            Say::Traffic(all) => {
                for (id, told) in all.iter().take(MOST_STATES) {
                    b.extend(id.to_le_bytes());
                    told.write(&mut b);
                }
            }
            Say::Hit(h, age) => {
                b.extend(h.id.to_le_bytes());
                b.extend(age.to_le_bytes());
                b.extend(h.key.to_le_bytes());
                b.extend(h.model.to_le_bytes());
                small(&mut b, h.kick, 100.0);
                small(&mut b, h.spin, 1000.0);
                b.extend([h.loss.doors, h.loss.tyres, h.loss.glass]);
                b.extend(h.loss.health.map(byte));
            }
            Say::Claim(c) => {
                b.extend(c.key.to_le_bytes());
                b.push(c.done.into());
                floats(&mut b, c.pos);
                floats(&mut b, c.rot);
                small(&mut b, c.vel, 100.0);
            }
            Say::No(key) => b.extend(key.to_le_bytes()),
        }
        b
    }

    fn decode(b: &[u8]) -> Option<(u32, u32, Say)> {
        let mut r = Reader(b);
        let [TAG, kind] = r.take()? else { return None };
        let (from, number) = (r.number()?, r.number()?);
        let fast = |v: Place| distance(v, [0.0; 3]) <= FASTEST;
        let say = match kind {
            OWN => Say::Own { car: r.byte()?, model: r.take().map(u64::from_le_bytes)?, pos: r.floats(50_000.0)?, told: r.told()? },
            TRAFFIC => {
                let mut all = Vec::new();
                while !r.0.is_empty() {
                    let id = r.short().filter(|id| *id != DRIVEN)?;
                    all.push((id, r.told()?));
                }
                (all.len() <= MOST_STATES).then_some(Say::Traffic(all))?
            }
            HIT => {
                let (id, age, key, model) = (r.number()?, r.short()?, r.short()?, r.take().map(u64::from_le_bytes)?);
                let (kick, spin) = (r.small(100.0).filter(|v| fast(*v))?, r.small(1000.0)?);
                let ([doors, tyres, glass], health) = (r.pieces()?, r.shares()?);
                Say::Hit(Hit { id, key, model, kick, spin, loss: Loss { health, doors, tyres, glass } }, age)
            }
            CLAIM => {
                let (key, done) = (r.short()?, r.byte().filter(|d| *d < 2)? == 1);
                Say::Claim(Flight { key, done, pos: r.floats(50_000.0)?, rot: r.floats(400.0)?, vel: r.small(100.0).filter(|v| fast(*v))? })
            }
            NO => Say::No(r.short()?),
            _ => return None,
        };
        r.0.is_empty().then_some((from, number, say))
    }
}

#[derive(Default)]
struct Path(VecDeque<(f64, Place, Place)>);

impl Path {
    fn add(&mut self, now: f64, pos: Place, rot: Place) {
        self.0.retain(|p| now - p.0 < 250.0);
        self.0.push_back((now, pos, rot));
    }

    fn speed(&self, span: f64) -> Option<(Place, Place)> {
        let now = self.0.back()?;
        let then = self.0.iter().rev().find(|p| now.0 - p.0 >= span).or(self.0.front())?;
        let dt = ((now.0 - then.0) / 1000.0) as f32;
        if dt < 0.012 {
            return None;
        }
        let v: Place = std::array::from_fn(|i| (now.1[i] - then.1[i]) / dt);
        let [pitch, roll, yaw]: Place = std::array::from_fn(|i| (wrap(now.2[i] - then.2[i]) / dt).clamp(-10.0, 10.0));
        let (sin, cos) = then.2[2].sin_cos();
        (distance(v, [0.0; 3]) < 120.0).then_some((v, [cos * pitch - sin * roll, sin * pitch + cos * roll, yaw]))
    }

    fn now(&self) -> Option<(Place, Place)> {
        self.0.back().map(|p| (p.1, p.2))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Claim {
    began: f64,
    touched: f64,
    still: Option<f64>,
    done: Option<f64>,
    sent: (u8, f64),
}

const COMES_ROUND_MS: f64 = 500.0;

impl Claim {
    fn new(now: f64) -> Claim {
        Claim { began: now, touched: now, still: None, done: None, sent: (0, f64::MIN) }
    }

    fn step(&mut self, now: f64, touching: bool, moves: bool, driver: bool) -> bool {
        if let Some(at) = self.done {
            return now - at < COMES_ROUND_MS;
        }
        if touching {
            self.touched = now;
        }
        self.still = if moves { None } else { Some(self.still.unwrap_or(now)) };
        let alone = now - self.touched;
        if self.still.is_some_and(|at| now - at > 400.0) || alone > if driver { 1500.0 } else { 4000.0 } || now - self.began > 20_000.0 {
            (self.done, self.sent) = (Some(now), (0, f64::MIN));
        }
        true
    }

    fn tells(&mut self, now: f64) -> bool {
        let yes = match self.done {
            None => now - self.sent.1 >= 33.0,
            Some(_) => self.sent.0 < 5 && now - self.sent.1 >= 40.0,
        };
        if yes {
            self.sent = (self.sent.0.saturating_add(1), now);
        }
        yes
    }
}

struct Given {
    number: u32,
    at: f64,
    began: f64,
    from: Option<Place>,
    flight: Flight,
    refused: f64,
    answered: f64,
}

const SILENT_MS: f64 = 700.0;

impl Given {
    fn active(&self, now: f64) -> bool {
        now - self.at < if self.flight.done { 200.0 } else { SILENT_MS }
    }

    fn due(&self, now: f64) -> Place {
        let age = ((now - self.at) / 1000.0).clamp(0.0, 0.15) as f32;
        std::array::from_fn(|i| self.flight.pos[i] + self.flight.vel[i] * age)
    }

    fn fine(&mut self, now: f64, here: Place) -> bool {
        let new = self.from.is_none();
        let from = *self.from.get_or_insert(here);
        let off = distance(here, self.flight.pos);
        off < if new { 15.0 } else { 30.0 } && distance(from, self.flight.pos) < 250.0 && now - self.began < 25_000.0
    }
}

struct Near {
    key: u16,
    entity: Entity,
    driven: bool,
    far: f32,
    path: Path,
    was: Option<Parts>,
    looked: f64,
    touched: f64,
    blow: Option<f64>,
    blown: f64,
    since: Option<f64>,
    street: Option<(f64, f64)>,
    claim: Option<Claim>,
    rest: f64,
}

pub trait World {
    fn alive(&mut self, e: Entity) -> bool;
    fn occupied(&mut self, _: Entity) -> bool {
        false
    }
    fn place(&mut self, e: Entity) -> (Place, Place);
    fn about(&mut self, e: Entity) -> Option<Place> {
        self.alive(e).then(|| self.place(e).0)
    }
    fn model(&mut self, e: Entity) -> u64;
    fn health(&mut self, e: Entity) -> [f32; 3];
    fn parts(&mut self, e: Entity) -> Parts;
    fn touching(&mut self, a: Entity, b: Entity) -> bool;
    fn collided(&mut self, e: Entity) -> bool;
    fn hurt_by(&mut self, e: Entity, who: &[Entity]) -> bool;
    fn has_driver(&mut self, e: Entity) -> bool;
    fn in_story(&mut self, e: Entity) -> bool;
    fn obey(&mut self, e: Entity, order: Order);
    fn drive(&mut self, e: Entity, pos: Place, rot: Place, vel: Place);
    fn kick(&mut self, e: Entity, vel: Place, spin: Place);
    fn loose(&mut self, whose: u32, all: Vec<Entity>);
    fn frame(&mut self) -> Option<u32> {
        None
    }
    fn raised(&mut self, _: Entity) -> bool {
        false
    }
    fn note(&mut self, text: &str);
}

#[derive(Default)]
pub struct View {
    pub now: f64,
    pub me: Entity,
    pub hosting: bool,
    pub mine: Option<Entity>,
    pub driving: bool,
    pub friend: Option<Friend>,
    pub traffic: Vec<(u16, Entity)>,
}

#[derive(Clone, Copy)]
pub struct Friend {
    pub car: Entity,
    pub drives: bool,
    pub vel: Place,
}

struct Pending {
    hit: Hit,
    at: f64,
    sent: (u8, f64),
}

pub struct Damage {
    me: u32,
    peer: u32,
    gone: VecDeque<u32>,
    number: u32,

    owned: HashMap<u16, Owned>,
    car: (u8, Option<Entity>),
    my_path: Path,
    turn: usize,
    frame: u32,
    states_at: f64,

    heard: HashMap<u16, Heard>,
    hits_in: Vec<(Hit, f64)>,
    known_hits: VecDeque<u32>,
    given: HashMap<u16, Given>,
    refused: Vec<u16>,

    near: Vec<Near>,
    near_at: f64,
    out: VecDeque<Pending>,
    next_hit: u32,
    bumped: f64,
    counts: [u32; 4],
}

impl Default for Damage {
    fn default() -> Damage {
        Damage {
            me: (RandomState::new().hash_one(Instant::now()) as u32).max(1), peer: 0, gone: VecDeque::new(), number: 0,
            owned: HashMap::new(), car: (0, None), my_path: Path::default(), turn: 0, frame: 0, states_at: f64::MIN,
            heard: HashMap::new(), hits_in: Vec::new(), known_hits: VecDeque::new(), given: HashMap::new(), refused: Vec::new(),
            near: Vec::new(), near_at: f64::MIN, out: VecDeque::new(), next_hit: 1, bumped: f64::MIN, counts: [0; 4],
        }
    }
}

const NEAR: f32 = 60.0;
const MOST_NEAR: usize = 14;
const TOUCH: f32 = 16.0;
const LOOSE_MS: f64 = 450.0;
const MOST_LOOSE_MS: f64 = 1200.0;
const MEASURE_MS: f64 = 100.0;
const GIVES_MS: f64 = 300.0;

impl Damage {
    pub fn stop(&mut self) {
        self.forget();
        self.let_go();
        self.near.clear();
        self.out.clear();
    }

    pub fn let_go(&mut self) {
        LOOSE.lock().unwrap_or_else(|e| e.into_inner()).retain(|l| l.0 != self.me);
    }

    fn forget(&mut self) {
        (self.heard, self.given) = (HashMap::new(), HashMap::new());
        self.hits_in.clear();
        self.refused.clear();
    }

    pub fn hear(&mut self, now: f64, packet: &[u8]) -> bool {
        if packet.first() != Some(&TAG) {
            return false;
        }
        let Some((_, number, say)) = Say::decode(packet).filter(|p| self.know(p.0)) else { return true };
        match say {
            Say::Own { car, model, pos, told } => self.take(now, number, DRIVEN, told, Some((car, model, pos))),
            Say::Traffic(all) => all.into_iter().for_each(|(id, told)| self.take(now, number, id, told, None)),
            Say::Hit(hit, age) => {
                if age < 2000 && self.hits_in.len() < 16 && !self.known_hits.contains(&hit.id) {
                    self.known_hits.push_back(hit.id);
                    if self.known_hits.len() > 64 {
                        self.known_hits.pop_front();
                    }
                    self.hits_in.push((hit, now));
                }
            }
            Say::Claim(flight) => {
                if self.given.len() > 64 && !self.given.contains_key(&flight.key) {
                    return true;
                }
                let g = self.given.entry(flight.key).or_insert(Given { number: 0, at: f64::MIN, began: now, from: None, flight, refused: f64::MIN, answered: f64::MIN });
                if number <= g.number {
                    return true;
                }
                if !g.active(now) || g.flight.done && !flight.done {
                    (g.began, g.from) = (now, None);
                }
                (g.number, g.at, g.flight) = (number, now, flight);
            }
            Say::No(key) if self.refused.len() < 64 => self.refused.push(key),
            Say::No(_) => {}
        }
        true
    }

    fn take(&mut self, now: f64, number: u32, key: u16, told: Told, which: Option<(u8, u64, Place)>) {
        let room = self.heard.len() < 400;
        match self.heard.get_mut(&key) {
            Some(h) if number <= h.number => {}
            Some(h) => {
                if h.which.map(|w| w.0) != which.map(|w| w.0) {
                    h.copy = None;
                }
                (h.number, h.at, h.told, h.which) = (number, now, told, which);
            }
            None if room => {
                self.heard.insert(key, Heard { number, at: now, told, which, copy: None });
            }
            None => {}
        }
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
        self.forget();
        self.known_hits.clear();
        self.owned.values_mut().for_each(Owned::changed);
        true
    }

    pub fn run(&mut self, w: &mut impl World, v: &View) -> Vec<Vec<u8>> {
        self.frame = w.frame().unwrap_or_else(|| self.frame.wrapping_add(1));
        let mut say = Vec::new();
        self.look_after_own(w, v);
        self.take_hits(w, v);
        self.follow_claims(w, v, &mut say);
        self.look_about(w, v, &mut say);
        self.mend_and_break(w, v);
        self.tell(w, v, &mut say);
        say.into_iter().map(|s| {
            self.number += 1;
            s.encode(self.me, self.number)
        }).collect()
    }

    fn real(v: &View, key: u16) -> Option<Entity> {
        match key {
            DRIVEN => v.mine,
            _ => v.traffic.iter().filter(|_| v.hosting).find(|t| t.0 == key).map(|t| t.1),
        }
    }

    fn inspect(&mut self, w: &mut impl World, now: f64, key: u16, e: Entity, whole: bool) {
        let o = self.owned.entry(key).or_insert_with(|| Owned::new(e));
        if o.entity != e {
            *o = Owned::new(e);
        }
        o.seen = now;
        let whole = whole || o.raw.is_none();
        let (h, parts) = if whole {
            let p = w.parts(e);
            (p.health, Some(p))
        } else {
            (w.health(e), None)
        };
        for order in o.health(now, h, w.raised(e)) {
            w.obey(e, order);
        }
        if let Some(p) = parts {
            o.pieces(now, p);
        }
    }

    fn look_after_own(&mut self, w: &mut impl World, v: &View) {
        let now = v.now;
        if self.car.1 != v.mine {
            self.owned.remove(&DRIVEN);
            self.my_path = Path::default();
            self.bumped = f64::MIN;
            self.car.1 = v.mine;
            if v.mine.is_some() {
                self.car.0 = self.car.0.wrapping_add(1);
            }
        }
        if let Some(e) = v.mine.filter(|e| w.alive(*e)) {
            let (pos, rot) = w.place(e);
            self.my_path.add(now, pos, rot);
            if v.driving && w.collided(e) {
                self.bumped = now;
            }
            if self.frame.is_multiple_of(8) || !self.owned.contains_key(&DRIVEN) {
                self.inspect(w, now, DRIVEN, e, true);
            }
        }
        if v.hosting && !v.traffic.is_empty() {
            let n = v.traffic.len();
            let frame = self.frame as usize;
            for i in 0..2.min(n) {
                let whole = i == 0 && frame.is_multiple_of(2);
                self.turn = if whole { frame / 2 } else { frame.wrapping_mul(2) + i } % n;
                let (id, e) = v.traffic[self.turn];
                if w.alive(e) {
                    self.inspect(w, now, id, e, whole);
                }
            }
        }
        self.owned.retain(|key, o| *key == DRIVEN || now - o.seen < 30_000.0);
    }

    fn take_hits(&mut self, w: &mut impl World, v: &View) {
        for (hit, at) in std::mem::take(&mut self.hits_in) {
            let Some(e) = Self::real(v, hit.key).filter(|e| v.now - at < 1000.0 && w.alive(*e)) else { continue };
            if hit.key == DRIVEN && w.model(e) != hit.model {
                continue;
            }
            self.counts[1] += 1;
            self.inspect(w, v.now, hit.key, e, true);
            let Some(o) = self.owned.get_mut(&hit.key) else { continue };
            let here = o.fresh(v.now);
            let bumped = hit.key == DRIVEN && distance(hit.kick, [0.0; 3]) > 0.0;
            if bumped {
                o.bumped = true;
                o.changed();
            }
            let orders = o.report(v.now, if bumped { hit.loss.bump() } else { hit.loss });
            w.note(&format!("hit heard: car {} kick {:.1?} loss {:.2?} doors {:x} tyres {:x} glass {:x}, hit here too {here}, {} orders", hit.key, hit.kick, hit.loss.health, hit.loss.doors, hit.loss.tyres, hit.loss.glass, orders.len()));
            orders.into_iter().for_each(|order| w.obey(e, order));
            let met = here || self.near.iter().any(|n| n.key == DRIVEN && v.now - n.touched < ONE_CRASH_MS);
            if hit.key == DRIVEN && !met && distance(hit.kick, [0.0; 3]) > 0.5 {
                let vel = self.my_path.speed(50.0).map_or([0.0; 3], |s| s.0);
                w.kick(e, std::array::from_fn(|i| vel[i] + hit.kick[i]), hit.spin.map(|s| s.clamp(-6.0, 6.0)));
            }
        }
    }

    fn follow_claims(&mut self, w: &mut impl World, v: &View, say: &mut Vec<Say>) {
        let now = v.now;
        self.given.retain(|_, g| now - g.at < 30_000.0);
        for (key, g) in self.given.iter_mut().filter(|(_, g)| g.active(now)) {
            let e = Self::real(v, *key).filter(|e| w.alive(*e));
            let new = g.from.is_none();
            let ok = now >= g.refused && e.is_some_and(|e| {
                let used = v.driving && v.mine == Some(e) || v.friend.is_some_and(|f| f.drives && f.car == e);
                let mine = v.driving && v.mine.is_some_and(|m| w.touching(m, e));
                !used && !mine && !w.in_story(e) && g.fine(now, w.place(e).0)
            });
            match e {
                Some(e) if ok => {
                    if new {
                        self.counts[2] += 1;
                        w.note(&format!("the friend moves car {key}"));
                    }
                    w.drive(e, g.due(now), g.flight.rot, g.flight.vel);
                }
                _ => {
                    if now >= g.refused {
                        g.refused = now + 500.0;
                        w.note(&format!("the friend may not move car {key}"));
                    }
                    if !g.flight.done && now - g.answered >= 100.0 {
                        g.answered = now;
                        say.push(Say::No(*key));
                    }
                }
            }
        }
    }

    fn look_about(&mut self, w: &mut impl World, v: &View, say: &mut Vec<Say>) {
        let now = v.now;
        let mut all: Vec<(u16, Entity, bool)> = Vec::new();
        if let Some(f) = v.friend.filter(|f| v.mine != Some(f.car)) {
            all.push((DRIVEN, f.car, f.drives));
        }
        if !v.hosting {
            all.extend(v.traffic.iter().filter(|t| v.mine != Some(t.1) && v.friend.is_none_or(|f| f.car != t.1)).map(|t| (t.0, t.1, false)));
        }
        self.near.retain(|n| all.iter().any(|a| (a.0, a.1, a.2) == (n.key, n.entity, n.driven)));
        if now - self.near_at >= 200.0 && crate::turns::may(crate::turns::Job::Near) {
            self.near_at = now;
            let here = w.place(v.me).0;
            let mut close: Vec<(f32, (u16, Entity, bool))> = all.iter().filter_map(|a| w.about(a.1).map(|p| (distance(p, here), *a))).filter(|c| c.0 < NEAR).collect();
            close.sort_by(|a, b| a.0.total_cmp(&b.0));
            close.truncate(MOST_NEAR);
            let keys: HashMap<u16, f32> = close.iter().map(|c| (c.1.0, c.0)).collect();
            self.near.retain_mut(|n| {
                n.far = keys.get(&n.key).copied().unwrap_or(NEAR);
                n.claim.is_some() || keys.contains_key(&n.key)
            });
            for (far, (key, entity, driven)) in close {
                if self.near.iter().all(|n| n.key != key) {
                    self.near.push(Near { key, entity, driven, far, path: Path::default(), was: None, looked: f64::MIN, touched: f64::MIN, blow: None, blown: f64::MIN, since: None, street: None, claim: None, rest: f64::MIN });
                }
            }
        }
        for key in std::mem::take(&mut self.refused) {
            if let Some(n) = self.near.iter_mut().find(|n| n.key == key && n.claim.is_some()) {
                w.note(&format!("car {key} stays with the friend's game"));
                (n.claim, n.rest) = (None, now + 700.0);
            }
        }
        let my = v.mine.filter(|_| v.driving).and_then(|e| Some((e, self.my_path.now()?.0, self.my_path.speed(50.0).map_or([0.0; 3], |s| s.0))));
        let mut loose = Vec::new();
        let mut hits = Vec::new();
        for n in self.near.iter_mut().filter(|n| n.far < 30.0 || n.claim.is_some() || n.driven && v.hosting) {
            if !w.alive(n.entity) {
                n.claim = None;
                continue;
            }
            let (pos, rot) = w.place(n.entity);
            n.path.add(now, pos, rot);
            let vel = n.path.speed(50.0).map_or([0.0; 3], |s| s.0);
            let touching = my.is_some_and(|(car, at, _)| distance(at, pos) < TOUCH && w.touching(car, n.entity));
            let rush = my.map_or(0.0, |m| distance(m.2, vel));
            if touching {
                n.touched = now;
            }
            if n.driven {
                if touching && now >= n.rest && now - n.blown >= 400.0 && rush > 1.0 {
                    (n.blow, n.blown) = (Some(now), now);
                    n.since.get_or_insert(now);
                }
                if n.blow.is_some_and(|at| now - at >= MEASURE_MS) {
                    n.blow = None;
                    let (after, spin) = n.path.speed(MEASURE_MS * 0.8).unwrap_or_default();
                    let kick = std::array::from_fn(|i| after[i] - v.friend.map_or(after, |f| f.vel)[i]);
                    let is = w.parts(n.entity);
                    let loss = n.was.map_or(Loss::default(), |was| Loss::between(was, is)).bump();
                    (n.was, n.looked) = (Some(is), now);
                    let hard = distance(kick, [0.0; 3]) > 1.0;
                    if hard || !loss.nothing() {
                        hits.push((n.key, n.entity, if hard { kick } else { [0.0; 3] }, if hard { spin } else { [0.0; 3] }, loss));
                    }
                }
                if v.hosting && w.collided(n.entity)
                    && v.traffic.iter().any(|t| w.about(t.1).is_some_and(|p| distance(p, pos) < TOUCH) && w.touching(n.entity, t.1))
                {
                    if n.street.is_none() {
                        w.note("the friend's car ran into the traffic here: it gives way for a moment");
                    }
                    n.street = Some((n.street.map_or(now, |s| s.0), now));
                }
                match n.street {
                    Some((at, _)) if now - at < GIVES_MS => loose.push(n.entity),
                    Some((_, last)) if now - last > 500.0 => n.street = None,
                    _ => {}
                }
                match n.since {
                    Some(at) if now - at > MOST_LOOSE_MS => (n.since, n.rest) = (None, now + 800.0),
                    Some(_) if now - n.touched < LOOSE_MS => loose.push(n.entity),
                    _ => n.since = None,
                }
                continue;
            }
            if n.claim.is_none() && touching && rush > 1.0 && now >= n.rest {
                n.claim = Some(Claim::new(now));
                self.counts[3] += 1;
                w.note(&format!("hit car {}: it is moved from here for now", n.key));
            }
            if let Some(c) = &mut n.claim {
                let moves = distance(vel, [0.0; 3]) > 0.3;
                let driver = w.has_driver(n.entity);
                if !c.step(now, touching, moves, driver) {
                    (n.claim, n.rest) = (None, now + 300.0);
                    continue;
                }
                loose.push(n.entity);
                if c.tells(now) {
                    say.push(Say::Claim(Flight { key: n.key, done: c.done.is_some(), pos, rot, vel }));
                }
            }
        }
        w.loose(self.me, loose);
        if self.frame % 2 == 1 {
            let next = self.near.iter_mut().filter(|n| n.blow.is_none()).min_by(|a, b| {
                let rank = |n: &Near| n.looked + if now - n.touched < 700.0 { 0.0 } else { 400.0 };
                rank(a).total_cmp(&rank(b))
            });
            // Looked at even when it isn't there now: left the oldest, it was the next one every time, and no other
            // car near was looked at again until it came back.
            if let Some(n) = next.filter(|n| now - n.looked >= 60.0) {
                n.looked = now;
                if w.alive(n.entity) {
                    let is = w.parts(n.entity);
                    let loss = n.was.map_or(Loss::default(), |was| Loss::between(was, is));
                    n.was = Some(is);
                    if !loss.nothing() {
                        let who: Vec<Entity> = v.mine.filter(|_| v.driving).into_iter().chain([v.me]).collect();
                        let close = n.path.now().zip(my).is_some_and(|(p, m)| distance(p.0, m.1) < 6.5);
                        let by_me = now - n.touched < ONE_CRASH_MS || close && now - self.bumped < 600.0;
                        let ran_into = by_me;
                        let by_me = w.hurt_by(n.entity, &who) || by_me;
                        let loss = if n.key == DRIVEN && ran_into { loss.bump() } else { loss };
                        if by_me && !loss.nothing() {
                            hits.push((n.key, n.entity, [0.0; 3], [0.0; 3], loss));
                        }
                    }
                }
            }
        }
        for (key, e, kick, spin, loss) in hits {
            w.note(&format!("hit told: car {key} kick {kick:.1?} loss {:.2?} doors {:x} tyres {:x} glass {:x}", loss.health, loss.doors, loss.tyres, loss.glass));
            self.counts[0] += 1;
            let hit = Hit { id: self.next_hit, key, model: w.model(e), kick: shorten(kick, 60.0), spin, loss };
            self.next_hit += 1;
            self.out.push_back(Pending { hit, at: now, sent: (0, f64::MIN) });
            if self.out.len() > 12 {
                self.out.pop_front();
            }
        }
    }

    fn mend_and_break(&mut self, w: &mut impl World, v: &View) {
        let now = v.now;
        self.heard.retain(|_, h| now - h.at < 15_000.0);
        let copies: HashMap<u16, Entity> = if v.hosting { HashMap::new() } else { v.traffic.iter().copied().collect() };
        let mine = v.mine.filter(|_| v.driving);
        let mut next: Option<(f64, u16, Entity)> = None;
        for (key, h) in &mut self.heard {
            let e = if *key == DRIVEN { v.friend.map(|f| f.car) } else { copies.get(key).copied() };
            let Some(e) = e.filter(|e| mine != Some(*e)) else { continue };
            if h.due(now, e) && next.is_none_or(|n| h.meet(e).at < n.0) {
                next = Some((h.meet(e).at, *key, e));
            }
        }
        let Some((_, key, e)) = next else { return };
        let Some(h) = self.heard.get_mut(&key) else { return };
        // One that isn't there now waits its turn like the rest: left the oldest, it was picked every frame, and no
        // other copy was made as the friend has it until it came back.
        if !w.alive(e) {
            h.meet(e).at = now;
            return;
        }
        if let Some((_, model, pos)) = h.which
            && !h.meet(e).sure
        {
            let reach = 15.0 + v.friend.map_or(0.0, |f| distance(f.vel, [0.0; 3])) * 0.6;
            let sure = now - h.at < 300.0 && w.model(e) == model && distance(w.place(e).0, pos) < reach;
            let c = h.meet(e);
            (c.sure, c.at) = (sure, if sure { c.at } else { now });
            if !sure {
                return;
            }
        }
        if w.occupied(e) {
            h.meet(e).at = now;
            return;
        }
        let have = w.parts(e);
        let calm = self.near.iter().all(|n| n.entity != e || now - n.touched.max(n.blown) > 1500.0);
        let orders = h.step(now, e, have, calm);
        if orders.is_empty() {
            return;
        }
        if orders.iter().any(|o| !matches!(o, Order::Health(..))) {
            w.note(&format!("car {key} is made as the friend has it: {orders:?}"));
        }
        orders.into_iter().for_each(|o| w.obey(e, o));
        if let Some(n) = self.near.iter_mut().find(|n| n.entity == e) {
            n.was = None;
        }
    }

    fn tell(&mut self, w: &mut impl World, v: &View, say: &mut Vec<Say>) {
        let now = v.now;
        self.out.retain(|p| p.sent.0 < 5 && now - p.at < 1500.0);
        if let Some(p) = self.out.iter_mut().find(|p| now - p.sent.1 >= 60.0) {
            p.sent = (p.sent.0 + 1, now);
            say.push(Say::Hit(p.hit, (now - p.at).max(0.0) as u16));
        }
        if now - self.states_at < 50.0 {
            return;
        }
        self.states_at = now;
        let told = |o: &mut Owned| {
            o.told = (o.told.0.saturating_add(1), now);
            o.state()
        };
        if let Some(e) = v.mine
            && let Some(o) = self.owned.get_mut(&DRIVEN).filter(|o| o.entity == e && o.due(now))
            && let Some((pos, _)) = self.my_path.now()
        {
            say.push(Say::Own { car: self.car.0, model: w.model(e), pos, told: told(o) });
        }
        let shown: HashSet<u16> = v.traffic.iter().filter(|_| v.hosting).map(|t| t.0).collect();
        let due = self.owned.iter_mut().filter(|(k, o)| shown.contains(k) && o.due(now)).take(MOST_STATES);
        let all: Vec<(u16, Told)> = due.map(|(k, o)| (*k, told(o))).collect();
        if !all.is_empty() {
            say.push(Say::Traffic(all));
        }
    }

    pub fn status(&self, now: f64) -> String {
        let broken = self.owned.values().filter(|o| o.worth()).count();
        let claims = self.near.iter().filter(|n| n.claim.is_some()).count();
        let given = self.given.values().filter(|g| g.active(now)).count();
        let [out, heard, for_friend, for_me] = self.counts;
        let own = self.owned.get(&DRIVEN).map_or("-".into(), |o| format!("{:.2?} {:x}/{:x}/{:x} repairs {}", o.is.health, o.is.doors, o.is.tyres, o.is.glass, o.repairs));
        format!("damage: my car {own}  broken here {broken} of {}  heard of {}  hits told {out} heard {heard}  moved here {claims} ({for_me})  for the friend {given} ({for_friend})", self.owned.len(), self.heard.len())
    }
}

fn shorten(v: Place, most: f32) -> Place {
    let l = distance(v, [0.0; 3]);
    if l > most { v.map(|x| x * most / l) } else { v }
}

static LOOSE: Mutex<Vec<(u32, Entity)>> = Mutex::new(Vec::new());
static RAISED: Mutex<Vec<(Entity, Instant)>> = Mutex::new(Vec::new());

pub fn loose(e: Entity) -> bool {
    LOOSE.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|l| l.1 == e)
}

pub struct Game {
    pub fires: bool,
}

const HEALTH: [(&str, &str); 3] = [
    ("GET_VEHICLE_BODY_HEALTH", "SET_VEHICLE_BODY_HEALTH"),
    ("GET_VEHICLE_ENGINE_HEALTH", "SET_VEHICLE_ENGINE_HEALTH"),
    ("GET_VEHICLE_PETROL_TANK_HEALTH", "SET_VEHICLE_PETROL_TANK_HEALTH"),
];

static FULL: Mutex<BTreeMap<(u64, u64), [f32; 3]>> = Mutex::new(BTreeMap::new());
const TANK: usize = 2;

fn full(known: Option<f32>, v: f32) -> f32 {
    if !v.is_finite() {
        return known.unwrap_or(1.0);
    }
    known.map_or(if v >= 0.9 { v } else { 1.0 }, |k| k.max(v))
}

fn left(v: f32, full: f32) -> f32 {
    if v.is_finite() { (v / full).clamp(0.0, 1.0) } else { 1.0 }
}

/// The body reads back as 0.2 and 0.8 of what it was set to (measured by FasterMP, GPL-3.0-or-later).
fn to_set(part: usize, want: f32) -> f32 {
    if part == 0 { ((want - 0.2) / 0.8).clamp(0.0, 1.0) } else { want }
}

/// How often each car's health was set to the same thing. Each time, the game keeps some 6 KB for good: a
/// car that doesn't take it must not be asked for ever (FasterMP's game ran out of memory by that).
#[derive(Default)]
struct Sets(BTreeMap<(u64, u64, usize), (f32, u8, Instant)>);
static SETS: Mutex<Sets> = Mutex::new(Sets(BTreeMap::new()));

impl Sets {
    const MOST: u8 = 3;
    const AGAIN: std::time::Duration = std::time::Duration::from_secs(60);

    fn may(&mut self, which: (u64, u64, usize), want: f32, now: Instant) -> bool {
        if self.0.len() > 1000 {
            self.0.retain(|_, s| now.saturating_duration_since(s.2) < Self::AGAIN);
        }
        let s = self.0.entry(which).or_insert((want, 0, now));
        if (s.0 - want).abs() > SLIGHT / 2.0 || now.saturating_duration_since(s.2) >= Self::AGAIN {
            *s = (want, 0, now);
        }
        s.1 = s.1.saturating_add(1);
        s.1 <= Self::MOST
    }
}

fn ask(name: &'static str, e: Entity, rest: &[u64]) -> Option<bool> {
    game::exists(name).then(|| yes(game::call(name, &[&[e.lo, e.hi], rest].concat())))
}

fn order(name: &'static str, e: Entity, rest: &[u64]) {
    if game::exists(name) {
        game::call(name, &[&[e.lo, e.hi], rest].concat());
    }
}

fn health_now(e: Entity) -> [f32; 3] {
    let mut all = FULL.lock().unwrap_or_else(|e| e.into_inner());
    if all.len() > 1000 {
        all.retain(|k, _| game::alive(Entity { lo: k.0, hi: k.1 }));
    }
    let was = all.get(&(e.lo, e.hi)).copied();
    let read: [f32; 3] = std::array::from_fn(|i| {
        let (get, set) = HEALTH[i];
        if game::exists(get) && game::exists(set) { unf(game::call(get, &[e.lo, e.hi])[0]) } else { f32::NAN }
    });
    let mut whole: [f32; 3] = std::array::from_fn(|i| full(was.map(|w| w[i]), read[i]));
    if was.is_none() && read[TANK] < 0.01 || was.is_some_and(|w| w[TANK] == 0.0) {
        whole[TANK] = 0.0;
    }
    all.insert((e.lo, e.hi), whole);
    std::array::from_fn(|i| if whole[i] == 0.0 { 1.0 } else { left(read[i], whole[i]) })
}
fn parts_now(e: Entity) -> Parts {
    let bits = |name, rest: &[u64], broken: bool| {
        (0..PIECES).filter(|i| ask(name, e, &[&[u64::from(*i)], rest].concat()) == Some(broken)).fold(0, |b, i| b | 1 << i)
    };
    Parts {
        health: game::once("a car's health", e, || health_now(e)),
        doors: bits("_IS_VEHICLE_DOOR_BROKEN", &[], true),
        tyres: bits("IS_VEHICLE_TYRE_BURST", &[0], true),
        glass: if game::alive(e) && crate::cars::has_windows(e) && ask("IS_ENTITY_A_VEHICLE", e, &[]) == Some(true) { bits("IS_VEHICLE_WINDOW_INTACT", &[], false) } else { 0 },
        fire: ask("IS_ENTITY_ON_FIRE", e, &[]) == Some(true),
    }
}

impl World for Game {
    fn alive(&mut self, e: Entity) -> bool {
        game::alive(e)
    }
    fn occupied(&mut self, e: Entity) -> bool {
        crate::cars::occupied(e)
    }
    fn place(&mut self, e: Entity) -> (Place, Place) {
        (game::position(e), game::rotation(e))
    }
    fn about(&mut self, e: Entity) -> Option<Place> {
        Some(crate::cars::lately(e))
    }
    fn model(&mut self, e: Entity) -> u64 {
        game::model(e)
    }
    fn health(&mut self, e: Entity) -> [f32; 3] {
        game::once("a car's health", e, || health_now(e))
    }
    fn parts(&mut self, e: Entity) -> Parts {
        game::once("a car's parts", e, || parts_now(e))
    }
    fn touching(&mut self, a: Entity, b: Entity) -> bool {
        ask("IS_ENTITY_TOUCHING_ENTITY", a, &[b.lo, b.hi]) == Some(true)
    }
    fn collided(&mut self, e: Entity) -> bool {
        ask("HAS_ENTITY_COLLIDED_WITH_ANYTHING", e, &[]) == Some(true)
    }
    fn hurt_by(&mut self, e: Entity, who: &[Entity]) -> bool {
        let by = who.iter().any(|w| ask("HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY", e, &[w.lo, w.hi, 1, 1]) == Some(true));
        if by {
            order("CLEAR_ENTITY_LAST_DAMAGE_ENTITY", e, &[]);
        }
        by
    }
    fn has_driver(&mut self, e: Entity) -> bool {
        game::in_seat(e, game::DRIVER).is_some()
    }
    fn in_story(&mut self, e: Entity) -> bool {
        game::in_story(e)
    }
    fn obey(&mut self, e: Entity, o: Order) {
        let before = matches!(o, Order::Health(..)).then(|| self.health(e));
        game::once_more(e);
        if let (Order::Health(i, v), Some(b)) = (&o, before)
            && *v > b[*i] + 0.01
        {
            RAISED.lock().unwrap_or_else(|e| e.into_inner()).push((e, Instant::now()));
        }
        match o {
            Order::Door(_) | Order::Tyre(_) | Order::Window(_) if crate::cars::air::flies(e) => {}
            Order::Health(i, v) => {
                let whole = FULL.lock().unwrap_or_else(|e| e.into_inner()).get(&(e.lo, e.hi)).map_or(0.0, |w| w[i]);
                let want = v.clamp(0.0, 1.0) * whole;
                if whole > 0.0 && SETS.lock().unwrap_or_else(|e| e.into_inner()).may((e.lo, e.hi, i), want, Instant::now()) {
                    order(HEALTH[i].1, e, &[f(to_set(i, want))]);
                }
            }
            Order::Door(i) => order("SET_VEHICLE_DOOR_BROKEN", e, &[i.into(), 1]),
            Order::Tyre(i) => order("SET_VEHICLE_TYRE_BURST", e, &[i.into(), 0, f(1000.0)]),
            Order::Window(i) => order("REMOVE_VEHICLE_WINDOW", e, &[i.into()]),
            Order::Fire(true) if self.fires => order("START_ENTITY_FIRE", e, &[f(1.0), 0, 0]),
            Order::Fire(false) if self.fires => order("STOP_ENTITY_FIRE", e, &[1, 1]),
            Order::Fire(_) => {}
            Order::Fix => {
                SETS.lock().unwrap_or_else(|e| e.into_inner()).0.retain(|k, _| (k.0, k.1) != (e.lo, e.hi));
                order("SET_VEHICLE_FIXED", e, &[]);
            }
        }
    }
    fn drive(&mut self, e: Entity, pos: Place, rot: Place, vel: Place) {
        game::whole(e);
        crate::cars::drive(e, pos, rot, vel);
    }
    fn kick(&mut self, e: Entity, vel: Place, spin: Place) {
        game::whole(e);
        game::wake(e);
        game::push(e, vel);
        game::spin(e, spin);
    }
    fn loose(&mut self, whose: u32, all: Vec<Entity>) {
        let mut loose = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
        loose.retain(|l| l.0 != whose);
        loose.extend(all.into_iter().map(|e| (whose, e)));
    }
    fn frame(&mut self) -> Option<u32> {
        Some(game::FRAME.load(std::sync::atomic::Ordering::Relaxed))
    }
    fn raised(&mut self, e: Entity) -> bool {
        let mut all = RAISED.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|r| r.1.elapsed().as_millis() < 500);
        all.iter().any(|r| r.0 == e)
    }
    fn note(&mut self, text: &str) {
        game::note(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_was_the_friend_before_can_be_it_again() {
        let mut d = Damage::default();
        assert!([1, 2].into_iter().all(|from| d.know(from)) && !d.know(1), "a late packet of an old game");
        (d.stop(), d.parted());
        assert!(d.know(1));
    }

    #[test]
    fn each_players_part_says_only_of_its_own_cars_that_they_are_loose() {
        let (mut g, e) = (Game { fires: false }, |n: u64| Entity { lo: 0xDA0_0000 + n, hi: 9 });
        g.loose(0xF001, vec![e(1), e(2)]);
        g.loose(0xF002, vec![e(3)]);
        assert!([1, 2, 3].iter().all(|n| loose(e(*n))));
        g.loose(0xF002, Vec::new());
        assert!(loose(e(1)) && !loose(e(3)));
        let mut d = Damage { me: 0xF001, ..Damage::default() };
        d.let_go();
        assert!(!loose(e(1)));
    }

    #[test]
    fn what_one_players_part_puts_back_is_no_repair_to_the_others() {
        let mut o = Owned::new(car(1));
        o.health(0.0, [1.0; 3], false);
        o.pieces(0.0, Parts::default());
        o.health(100.0, [0.5, 1.0, 1.0], false);
        o.health(200.0, [0.75, 1.0, 1.0], true);
        assert_eq!((o.repairs, o.is.health[0]), (0, 0.75));
        o.health(5000.0, [1.0; 3], false);
        assert_eq!(o.repairs, 1, "but a workshop's is");
    }

    const FRAME: f64 = 16.0;

    fn car(n: u64) -> Entity {
        Entity { lo: n, hi: 1 }
    }

    #[derive(Clone, Copy)]
    struct Body {
        pos: Place,
        vel: Place,
        parts: Parts,
        driver: bool,
    }

    #[derive(Default)]
    struct Sim {
        cars: HashMap<Entity, Body>,
        touch: HashSet<(Entity, Entity)>,
        shot: HashSet<Entity>,
        loose: Vec<Entity>,
        story: HashSet<Entity>,
        fixed: u32,
        kicks: u32,
        driven: u32,
        sets: u32,
        occupied: HashSet<Entity>,
        /// One the game no longer has, but whose last place is still known, as `cars::lately` keeps it.
        ghost: Option<(Entity, Place)>,
    }

    impl Sim {
        fn put(&mut self, n: u64, pos: Place) -> Entity {
            self.cars.insert(car(n), Body { pos, vel: [0.0; 3], parts: Parts::default(), driver: false });
            car(n)
        }
        fn at(&mut self, n: u64) -> &mut Body {
            self.cars.get_mut(&car(n)).unwrap()
        }
        fn meet(&mut self, a: u64, b: u64, on: bool) {
            for p in [(car(a), car(b)), (car(b), car(a))] {
                if on { self.touch.insert(p); } else { self.touch.remove(&p); }
            }
        }
        fn fly(&mut self) {
            for b in self.cars.values_mut() {
                (0..3).for_each(|i| b.pos[i] += b.vel[i] * FRAME as f32 / 1000.0);
            }
        }
    }

    impl World for Sim {
        fn alive(&mut self, e: Entity) -> bool { self.cars.contains_key(&e) }
        fn about(&mut self, e: Entity) -> Option<Place> {
            self.cars.get(&e).map(|b| b.pos).or(self.ghost.filter(|g| g.0 == e).map(|g| g.1))
        }
        fn occupied(&mut self, e: Entity) -> bool { self.occupied.contains(&e) }
        fn place(&mut self, e: Entity) -> (Place, Place) { (self.cars[&e].pos, [0.0; 3]) }
        fn model(&mut self, _: Entity) -> u64 { 7 }
        fn health(&mut self, e: Entity) -> [f32; 3] { self.cars[&e].parts.health }
        fn parts(&mut self, e: Entity) -> Parts { self.cars[&e].parts }
        fn touching(&mut self, a: Entity, b: Entity) -> bool { self.touch.contains(&(a, b)) }
        fn collided(&mut self, e: Entity) -> bool { self.touch.iter().any(|t| t.0 == e) }
        fn hurt_by(&mut self, e: Entity, _: &[Entity]) -> bool { self.shot.remove(&e) }
        fn has_driver(&mut self, e: Entity) -> bool { self.cars[&e].driver }
        fn in_story(&mut self, e: Entity) -> bool { self.story.contains(&e) }
        fn obey(&mut self, e: Entity, o: Order) {
            self.sets += 1;
            let p = &mut self.cars.get_mut(&e).unwrap().parts;
            match o {
                Order::Health(i, v) => p.health[i] = v,
                Order::Door(i) => p.doors |= 1 << i,
                Order::Tyre(i) => p.tyres |= 1 << i,
                Order::Window(i) => p.glass |= 1 << i,
                Order::Fire(on) => p.fire = on,
                Order::Fix => {
                    *p = Parts::default();
                    self.fixed += 1;
                }
            }
        }
        fn drive(&mut self, e: Entity, pos: Place, _: Place, vel: Place) {
            let b = self.cars.get_mut(&e).unwrap();
            (b.pos, b.vel) = (pos, vel);
            self.driven += 1;
        }
        fn kick(&mut self, e: Entity, vel: Place, _: Place) {
            self.cars.get_mut(&e).unwrap().vel = vel;
            self.kicks += 1;
        }
        fn loose(&mut self, _: u32, all: Vec<Entity>) { self.loose = all; }
        fn note(&mut self, text: &str) { println!("{text}"); }
    }

    struct Two {
        now: f64,
        sim: [Sim; 2],
        side: [Damage; 2],
        line: [Vec<(f64, Vec<u8>)>; 2],
        bad_line: bool,
        dice: u32,
    }

    impl Two {
        fn new(bad_line: bool) -> Two {
            Two { now: 10_000.0, sim: Default::default(), side: Default::default(), line: Default::default(), bad_line, dice: 12345 }
        }
        fn roll(&mut self) -> u32 {
            self.dice ^= self.dice << 13;
            self.dice ^= self.dice >> 17;
            self.dice ^= self.dice << 5;
            self.dice % 100
        }
        fn frame(&mut self, view: impl Fn(usize) -> View) {
            self.now += FRAME;
            for i in 0..2 {
                let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.line[i]).into_iter().partition(|p| p.0 <= self.now);
                self.line[i] = later;
                due.into_iter().for_each(|p| assert!(self.side[i].hear(self.now, &p.1)));
                self.sim[i].fly();
                let v = View { now: self.now, hosting: i == 0, ..view(i) };
                for p in self.side[i].run(&mut self.sim[i], &v) {
                    assert!(p.len() < 1000);
                    let (lost, twice, extra) = (self.roll(), self.roll(), self.roll());
                    if self.bad_line && lost < 25 {
                        continue;
                    }
                    let late = if self.bad_line { f64::from(extra) * 1.5 } else { 0.0 };
                    if self.bad_line && twice < 25 {
                        self.line[1 - i].push((self.now + 300.0, p.clone()));
                    }
                    self.line[1 - i].push((self.now + 40.0 + late, p));
                }
            }
        }
        fn frames(&mut self, n: u32, view: impl Fn(usize) -> View) {
            (0..n).for_each(|_| self.frame(&view));
        }
    }

    fn both_drive(_: usize) -> View {
        View { me: car(1), mine: Some(car(1)), driving: true, friend: Some(Friend { car: car(2), drives: true, vel: [0.0; 3] }), ..View::default() }
    }

    fn drivers(bad_line: bool) -> Two {
        let mut t = Two::new(bad_line);
        for s in &mut t.sim {
            s.put(1, [0.0; 3]);
            s.put(2, [4.0, 0.0, 0.0]);
        }
        t
    }

    fn street(i: usize) -> View {
        View { me: car(1), mine: Some(car(1)), driving: true, traffic: vec![(9, car(5))], friend: None, hosting: i == 0, ..View::default() }
    }

    fn traffic(bad_line: bool) -> Two {
        let mut t = Two::new(bad_line);
        for (i, s) in t.sim.iter_mut().enumerate() {
            s.put(1, [if i == 0 { 50.0 } else { 4.0 }, 0.0, 0.0]);
            s.put(5, [0.0; 3]);
        }
        t
    }

    #[test]
    fn packets_survive_the_trip_and_bad_ones_are_refused() {
        let told = Told { repairs: 3, parts: Parts { health: [0.5, 1.0, 0.2], doors: 5, tyres: 32, glass: 63, fire: true } };
        let loss = Loss { health: [0.2, 0.0, 1.0], doors: 1, tyres: 2, glass: 3 };
        let flight = Flight { key: 4, done: true, pos: [1.0, 2.0, 3.0], rot: [0.0, 0.1, 3.0], vel: [10.0, -5.5, 0.25] };
        let all = [
            Say::Own { car: 2, model: 99, pos: [1.0, -2.0, 3.0], told },
            Say::Traffic(vec![(1, told), (500, Told { repairs: 0, parts: Parts::default() })]),
            Say::Hit(Hit { id: 8, key: 0, model: 5, kick: [10.0, 0.0, -1.5], spin: [0.0, 0.5, -2.0], loss }, 120),
            Say::Claim(flight),
            Say::No(7),
        ];
        for s in &all {
            let b = s.encode(11, 22);
            assert_eq!(Say::decode(&b), Some((11, 22, s.clone())));
            let cuts = (0..b.len()).filter(|c| Say::decode(&b[..*c]).is_some()).count();
            assert!(cuts == 0 || matches!(s, Say::Traffic(_)) && cuts == 2, "{s:?}");
            assert!(Say::decode(&[&b[..], &[0]].concat()).is_none());
        }
        for bad in [
            Say::Claim(Flight { pos: [f32::NAN, 0.0, 0.0], ..flight }),
            Say::Claim(Flight { pos: [f32::INFINITY, 0.0, 0.0], ..flight }),
            Say::Claim(Flight { rot: [1e9, 0.0, 0.0], ..flight }),
            Say::Claim(Flight { vel: [300.0, 0.0, 0.0], ..flight }),
            Say::Traffic(vec![(DRIVEN, told)]),
            Say::Traffic(vec![(1, Told { parts: Parts { doors: 64, ..told.parts }, ..told })]),
        ] {
            assert!(Say::decode(&bad.encode(1, 1)).is_none(), "{bad:?}");
        }
        let mut d = Damage::default();
        let mut x = 1u32;
        for n in 0..3000 {
            let junk: Vec<u8> = (0..n % 90).map(|i| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                match i { 0 => TAG, 1 => (x >> 16) as u8 % 7, _ => (x >> 16) as u8 }
            }).collect();
            d.hear(1.0, &junk);
        }
        assert!(!d.hear(1.0, &[8, 1]) && !d.hear(1.0, &[]));
    }

    #[test]
    fn a_full_list_of_cars_fits_one_packet() {
        let told = Told { repairs: 0, parts: Parts::default() };
        assert!(Say::Traffic(vec![(1, told); 200]).encode(1, 1).len() < 1000);
    }

    #[test]
    fn health_is_a_share_of_the_cars_own_first_reading() {
        let see = |all: &[f32]| {
            let mut k = None;
            all.iter().map(|v| {
                k = Some(full(k, *v));
                left(*v, k.unwrap())
            }).collect::<Vec<_>>()
        };
        assert_eq!(see(&[1.0, 0.5, 0.0, -3.0]), [1.0, 0.5, 0.0, 0.0]);
        assert_eq!(see(&[2.0, 1.0, 2.0]), [1.0, 0.5, 1.0], "an engine that reads 2");
        assert_eq!(see(&[2.1, 1.05]), [1.0, 0.5]);
        assert_eq!(see(&[0.97, 0.97]), [1.0, 1.0], "about 1 is whole");
        assert_eq!(see(&[1000.0, 250.0]), [1.0, 0.25], "whatever the tank counts in");
        assert_eq!(see(&[0.4, 1.0]), [0.4, 1.0], "met broken, then repaired");
        assert_eq!(see(&[f32::NAN, 1.0]), [1.0, 1.0], "never break a car for a bad answer");
    }

    #[test]
    fn a_copy_only_gets_worse_and_nothing_is_asked_for_ever() {
        let want = Parts { health: [0.5, 1.0, 0.99], doors: 1, tyres: 0, glass: 0b11, fire: true };
        let have = Parts { health: [0.9, 0.4, 1.0], doors: 0b10, tyres: 1, glass: 0b01, fire: false };
        let mut t = Tries::default();
        assert_eq!(orders(have, want, &mut t), [Order::Health(0, 0.5), Order::Door(0), Order::Window(1), Order::Fire(true)]);
        let have = Parts { health: [0.5, 0.4, 0.99], glass: 0b11, fire: true, ..have };
        assert_eq!(orders(have, want, &mut t), [Order::Door(0)]);
        assert_eq!(orders(have, want, &mut t), []);
        assert_eq!(orders(have, Parts { fire: false, ..want }, &mut t), [Order::Fire(false)]);
        assert_eq!(orders(have, Parts { fire: false, ..want }, &mut Tries::default()), [Order::Door(0)], "a fire of its own burns on");
    }

    #[test]
    fn health_is_set_a_few_times_and_not_for_ever() {
        let (mut s, now) = (Sets::default(), Instant::now());
        assert_eq!([0; 5].map(|_| s.may((1, 1, 0), 0.5, now)), [true, true, true, false, false]);
        assert!(s.may((1, 1, 1), 0.5, now) && s.may((2, 1, 0), 0.5, now) && s.may((1, 1, 0), 0.3, now));
        assert!(s.may((1, 1, 0), 0.3, now + Sets::AGAIN));
        for want in [0.2f32, 0.5, 1.0] {
            assert!((0.2 + 0.8 * to_set(0, want) - want).abs() < 0.001);
        }
        assert_eq!((to_set(0, 0.0), to_set(1, 0.5)), (0.0, 0.5));
    }

    #[test]
    fn gunfire_from_the_friends_game_still_hurts_mine() {
        let mut t = drivers(false);
        t.frames(60, both_drive);
        t.sim[1].at(2).parts.health = [0.8, 0.9, 1.0];
        t.sim[1].shot.insert(car(2));
        t.frames(100, both_drive);
        let mine = t.sim[0].at(1).parts.health;
        assert!((mine[0] - 0.8).abs() < 0.02 && (mine[1] - 0.9).abs() < 0.02, "{mine:?}");
    }

    #[test]
    fn windows_the_game_cannot_see_are_not_broken() {
        let mut o = Owned::new(car(1));
        let p = |glass| Parts { glass, ..Parts::default() };
        o.health(0.0, [1.0; 3], false);
        o.pieces(0.0, p(ALL));
        assert!(!o.worth(), "a motorbike");
        let mut o = Owned::new(car(1));
        o.health(0.0, [1.0; 3], false);
        o.pieces(0.0, p(0b11_0000));
        assert!(!o.worth(), "it never had these two");
        o.pieces(1.0, p(ALL));
        assert!(!o.worth(), "all at once from a whole car");
        o.pieces(2.0, p(0b11_0000));
        o.pieces(3.0, p(0b11_0001));
        assert!(o.worth() && o.is.glass == 0b11_0001, "one shot out");
        assert_eq!(Loss::between(p(0), p(ALL)).glass, 0);
        assert_eq!(Loss::between(p(0), p(1)).glass, 1);
    }

    #[test]
    fn one_crash_seen_by_both_games_counts_once_in_either_order() {
        let loss = Loss { health: [0.3, 0.0, 0.0], ..Loss::default() };
        let mut o = Owned::new(car(1));
        o.health(0.0, [1.0; 3], false);
        o.pieces(0.0, Parts::default());
        assert!(o.health(100.0, [0.8, 1.0, 1.0], false).is_empty());
        assert!(matches!(o.report(400.0, loss)[..], [Order::Health(0, h)] if (h - 0.7).abs() < 0.001));
        let mut o = Owned::new(car(1));
        o.health(0.0, [1.0; 3], false);
        o.pieces(0.0, Parts::default());
        assert!(matches!(o.report(100.0, loss)[..], [Order::Health(0, h)] if (h - 0.7).abs() < 0.001));
        assert!(matches!(o.health(300.0, [0.45, 1.0, 1.0], false)[..], [Order::Health(0, h)] if (h - 0.7).abs() < 0.001));
        assert!(o.health(350.0, [0.7, 1.0, 1.0], false).is_empty());
        assert_eq!(o.repairs, 0, "putting back is no repair");
        assert!(o.health(5000.0, [0.5, 1.0, 1.0], false).is_empty());
        assert!(matches!(o.report(9000.0, loss)[..], [Order::Health(0, h)] if (h - 0.2).abs() < 0.001));
        assert!(matches!(o.report(20_000.0, Loss { health: [1.0, 0.0, 0.0], ..loss })[..], [Order::Health(0, h)] if h == 0.0));
    }

    #[test]
    fn the_owner_tells_of_damage_and_a_repair_and_old_news_changes_nothing() {
        for bad_line in [false, true] {
            let mut t = drivers(bad_line);
            t.frames(30, both_drive);
            t.sim[0].at(1).parts = Parts { health: [0.4, 0.8, 1.0], doors: 1, tyres: 2, glass: 4, fire: false };
            t.frames(200, both_drive);
            let got = t.sim[1].at(2).parts;
            assert!((got.health[0] - 0.4).abs() < 0.01 && got.doors == 1 && got.tyres == 2 && got.glass == 4, "{got:?}");
            let old: Vec<u8> = Say::Own { car: t.side[0].car.0, model: 7, pos: [0.0; 3], told: t.side[0].owned[&DRIVEN].state() }.encode(t.side[0].me, t.side[0].number);
            t.sim[0].at(1).parts = Parts::default();
            t.frames(200, both_drive);
            assert_eq!((t.sim[1].at(2).parts, t.sim[1].fixed), (Parts::default(), 1));
            t.side[1].hear(t.now, &old);
            t.frames(200, both_drive);
            assert_eq!((t.sim[1].at(2).parts, t.sim[1].fixed), (Parts::default(), 1));
            assert_eq!(t.sim[0].at(1).parts, Parts::default());
        }
    }

    #[test]
    fn nothing_is_broken_off_a_car_still_being_made_and_all_of_it_later() {
        let mut t = drivers(false);
        t.sim[1].occupied.insert(car(2));
        t.frames(30, both_drive);
        t.sim[0].at(1).parts = Parts { health: [0.4, 0.8, 1.0], doors: 1, tyres: 2, glass: 4, fire: false };
        t.frames(200, both_drive);
        assert_eq!((t.sim[1].at(2).parts, t.sim[1].sets), (Parts::default(), 0));
        t.sim[1].occupied.clear();
        t.frames(200, both_drive);
        let got = t.sim[1].at(2).parts;
        assert!((got.health[0] - 0.4).abs() < 0.01 && got.doors == 1 && got.tyres == 2 && got.glass == 4, "{got:?}");
    }

    #[test]
    fn someone_who_joins_late_or_again_gets_the_present_state() {
        let mut t = traffic(false);
        t.sim[0].at(5).parts = Parts { health: [0.3, 0.5, 1.0], tyres: 1, ..Parts::default() };
        let alone = |i| if i == 0 { street(0) } else { View { me: car(1), ..View::default() } };
        t.frames(400, alone);
        t.frames(300, street);
        assert!((t.sim[1].at(5).parts.health[0] - 0.3).abs() < 0.01 && t.sim[1].at(5).parts.tyres == 1);
        (t.side[1], t.sim[1].at(5).parts) = (Damage::default(), Parts::default());
        t.frames(300, street);
        assert!((t.sim[1].at(5).parts.health[0] - 0.3).abs() < 0.01);
        assert_eq!((t.sim[1].fixed, t.sim[0].fixed), (0, 0));
    }

    #[test]
    fn a_copy_that_is_gone_here_for_now_keeps_no_other_copy_from_its_turn() {
        let mut t = traffic(false);
        t.sim[0].put(6, [30.0, 0.0, 0.0]);
        t.sim[0].at(6).parts.health = [0.6, 1.0, 1.0];
        let view = |i| View { traffic: if i == 0 { vec![(8, car(6)), (9, car(5))] } else { vec![(8, car(7)), (9, car(5))] }, ..street(i) };
        t.frames(100, view);
        for want in [0.5, 0.3] {
            t.sim[0].at(5).parts.health = [want, 1.0, 1.0];
            t.frames(200, view);
            let got = t.sim[1].at(5).parts.health[0];
            assert!((got - want).abs() < 0.01, "{got} for {want}");
        }
    }

    #[test]
    fn a_car_near_that_is_gone_here_for_now_keeps_no_other_from_being_looked_at() {
        let mut t = traffic(false);
        t.sim[1].ghost = Some((car(7), [2.0, 0.0, 0.0]));
        let view = |i| if i == 0 { street(0) } else { View { traffic: vec![(8, car(7)), (9, car(5))], ..street(1) } };
        t.frames(30, view);
        t.sim[1].at(5).parts.health = [0.7, 1.0, 1.0];
        t.sim[1].shot.insert(car(5));
        t.frames(100, view);
        let got = t.sim[0].at(5).parts.health[0];
        assert!((got - 0.7).abs() < 0.02, "{got}");
    }

    #[test]
    fn rammed_on_the_friends_screen_only_mine_is_pushed_and_loses_a_door_but_no_health() {
        for bad_line in [false, true] {
            let mut t = drivers(bad_line);
            let view = |i| View { friend: Some(Friend { car: car(2), drives: true, vel: [0.0; 3] }), ..both_drive(i) };
            t.sim[1].at(1).vel = [8.0, 0.0, 0.0];
            t.sim[1].at(1).pos = [-4.0, 0.0, 0.0];
            t.frames(40, view);
            t.sim[1].meet(1, 2, true);
            t.sim[1].at(1).vel = [1.0, 0.0, 0.0];
            t.sim[1].at(2).vel = [7.0, 0.0, 0.0];
            t.sim[1].at(2).parts.health = [0.7, 0.9, 1.0];
            t.sim[1].at(2).parts.doors = 1;
            t.frames(4, view);
            assert_eq!(t.sim[1].loose, [car(2)], "not steered back at once");
            t.sim[1].meet(1, 2, false);
            t.frames(100, view);
            assert!(t.sim[1].loose.is_empty());
            let mine = *t.sim[0].at(1);
            assert!(mine.parts.health == [1.0; 3] && mine.parts.doors == 1, "{:?}", mine.parts);
            assert_eq!(t.sim[0].kicks, 1);
            assert!((mine.vel[0] - 7.0).abs() < 1.5, "{:?}", mine.vel);
            t.frames(400, view);
            assert!(t.sim[1].at(2).parts.health[0] > 0.98);
            assert_eq!(t.sim[1].at(1).parts, Parts::default());
        }
    }

    #[test]
    fn a_crash_in_both_games_hurts_each_car_as_its_own_game_says_and_pushes_nobody_again() {
        let mut t = drivers(false);
        t.sim[0].at(1).vel = [6.0, 0.0, 0.0];
        t.sim[0].at(1).pos = [-1.0, 0.0, 0.0];
        t.frames(30, both_drive);
        for (i, hurt) in [(0usize, 0.3f32), (1, 0.2)] {
            t.sim[i].meet(1, 2, true);
            t.sim[i].at(1).parts.health[0] -= hurt;
            t.sim[i].at(2).parts.health[0] -= hurt;
            t.sim[i].at(2).vel = [5.0, 0.0, 0.0];
            t.frames(5, both_drive);
            t.sim[i].meet(1, 2, false);
            t.sim[i].at(2).vel = [0.0; 3];
            t.frames(10, both_drive);
        }
        t.frames(300, both_drive);
        for i in 0..2 {
            let (real, copy) = (t.sim[i].at(1).parts.health[0], t.sim[1 - i].at(2).parts.health[0]);
            assert!((real - [0.7, 0.8][i]).abs() < 0.03, "car of {i}: {real}");
            assert!((real - copy).abs() < 0.03, "car of {i}: {real} here, {copy} there");
        }
        assert_eq!(t.sim[0].kicks, 0);
    }

    #[test]
    fn a_car_of_the_traffic_hit_by_the_guest_goes_there_for_the_host_too() {
        for bad_line in [false, true] {
            let mut t = traffic(bad_line);
            t.sim[1].at(1).vel = [-5.0, 0.0, 0.0];
            t.frames(20, street);
            t.sim[1].meet(1, 5, true);
            t.sim[1].at(1).vel = [0.0; 3];
            t.sim[1].at(5).vel = [-6.0, 2.0, 0.0];
            t.sim[1].at(5).parts.health[0] = 0.6;
            t.frames(5, street);
            t.sim[1].meet(1, 5, false);
            t.frames(45, street);
            assert_eq!(t.sim[1].loose, [car(5)]);
            t.sim[1].at(5).vel = [0.0; 3];
            t.frames(100, street);
            let (real, copy) = (*t.sim[0].at(5), *t.sim[1].at(5));
            assert!(copy.pos[0] < -4.0 && distance(real.pos, copy.pos) < 0.2, "{:?} {:?}", real.pos, copy.pos);
            assert!((real.parts.health[0] - 0.6).abs() < 0.02);
            assert!(t.sim[1].loose.is_empty(), "given back");
            let n = t.sim[0].driven;
            t.frames(60, street);
            assert_eq!(t.sim[0].driven, n, "and the host's is left alone");
            assert_eq!(t.sim[0].at(5).vel, [0.0; 3]);
        }
    }

    #[test]
    fn the_friends_car_gives_way_to_a_real_one_for_a_moment() {
        let view = |i: usize| View {
            me: car(1), hosting: i == 0, traffic: if i == 0 { vec![(9, car(5))] } else { Vec::new() },
            friend: (i == 0).then_some(Friend { car: car(2), drives: true, vel: [15.0, 0.0, 0.0] }), ..View::default()
        };
        let mut t = drivers(false);
        t.sim[0].put(5, [8.0, 0.0, 0.0]);
        t.frames(20, view);
        assert!(t.sim[0].loose.is_empty());
        t.sim[0].meet(2, 5, true);
        t.frames(3, view);
        assert_eq!(t.sim[0].loose, [car(2)]);
        t.frames(60, view);
        assert!(t.sim[0].loose.is_empty(), "their game counts, and they are still touching");
        t.sim[0].meet(2, 5, false);
        t.frames(40, view);
        t.sim[0].meet(2, 5, true);
        t.frames(3, view);
        assert_eq!(t.sim[0].loose, [car(2)], "the next one");
        assert_eq!(t.sim[0].driven, 0, "nothing is claimed by that");
    }

    #[test]
    fn when_both_hit_it_the_host_counts_and_the_guest_lets_go() {
        let mut t = traffic(false);
        t.sim[0].at(1).pos = [-4.0, 0.0, 0.0];
        t.sim[1].at(1).vel = [-5.0, 0.0, 0.0];
        t.frames(20, street);
        t.sim[0].meet(1, 5, true);
        t.sim[1].meet(1, 5, true);
        t.sim[1].at(5).vel = [-6.0, 0.0, 0.0];
        t.frames(12, street);
        assert!(t.sim[1].loose.is_empty());
        assert_eq!(t.sim[0].driven, 0);
    }

    #[test]
    fn a_car_that_goes_or_belongs_to_the_story_is_not_moved() {
        let mut t = traffic(false);
        t.sim[1].at(1).vel = [-5.0, 0.0, 0.0];
        t.frames(20, street);
        t.sim[1].meet(1, 5, true);
        t.sim[1].at(5).vel = [-6.0, 0.0, 0.0];
        t.frames(10, street);
        t.sim[0].cars.remove(&car(5));
        t.frames(12, street);
        assert!(t.sim[1].loose.is_empty());
        t.sim[1].cars.remove(&car(5));
        t.frames(10, |_| View { traffic: Vec::new(), ..street(1) });

        let mut t = traffic(false);
        t.sim[0].story.insert(car(5));
        t.sim[1].at(1).vel = [-5.0, 0.0, 0.0];
        t.frames(20, street);
        t.sim[1].meet(1, 5, true);
        t.frames(20, street);
        assert_eq!(t.sim[0].driven, 0);
    }

    #[test]
    fn a_claim_that_lies_or_falls_silent_moves_nothing() {
        let mut d = Damage::default();
        let mut s = Sim::default();
        s.put(5, [0.0; 3]);
        s.put(1, [50.0, 0.0, 0.0]);
        let far = Flight { key: 9, done: false, pos: [400.0, 0.0, 0.0], rot: [0.0; 3], vel: [0.0; 3] };
        d.hear(1000.0, &Say::Claim(far).encode(5, 1));
        let out = d.run(&mut s, &View { now: 1001.0, ..street(0) });
        assert!(out.iter().any(|p| matches!(Say::decode(p), Some((_, _, Say::No(9))))));
        d.hear(1001.0, &Say::Claim(Flight { key: 77, ..far }).encode(5, 2));
        d.run(&mut s, &View { now: 1002.0, ..street(0) });
        assert_eq!(s.driven, 0);
        let near = Flight { pos: [1.0, 0.0, 0.0], ..far };
        d.hear(3000.0, &Say::Claim(near).encode(5, 10));
        d.hear(3001.0, &Say::Claim(Flight { pos: [9.0, 0.0, 0.0], ..far }).encode(5, 9));
        d.run(&mut s, &View { now: 3002.0, ..street(0) });
        assert_eq!((s.driven, s.at(5).pos[0]), (1, 1.0));
        d.run(&mut s, &View { now: 3000.0 + SILENT_MS, ..street(0) });
        assert_eq!(s.driven, 1);
    }

    #[test]
    fn a_claim_ends_when_it_stands_when_driven_on_or_in_the_end() {
        let ends = |touch: f64, stands: f64, driver: bool| {
            let mut c = Claim::new(0.0);
            (0..4000).map(|i| f64::from(i) * 10.0).find(|t| {
                c.step(*t, *t < touch, *t < stands, driver);
                c.done.is_some()
            }).unwrap()
        };
        assert!((400.0..450.0).contains(&ends(1e9, 0.0, false)), "leaning on it doesn't hold it");
        assert!((1400.0..1450.0).contains(&ends(100.0, 1000.0, false)));
        assert!((1500.0..1700.0).contains(&ends(100.0, 1e9, true)));
        assert!((4000.0..4200.0).contains(&ends(100.0, 1e9, false)));
        assert!((20_000.0..20_100.0).contains(&ends(1e9, 1e9, false)));
        let mut c = Claim { done: Some(0.0), ..Claim::new(0.0) };
        assert_eq!((0..100).filter(|i| c.tells(f64::from(*i) * 10.0)).count(), 5);
        assert!(c.step(400.0, false, false, false) && !c.step(501.0, false, false, false));
    }

    #[test]
    fn shots_count_and_damage_from_elsewhere_does_not() {
        let mut t = traffic(false);
        let on_foot = |i| View { mine: None, driving: false, ..street(i) };
        t.frames(60, on_foot);
        t.sim[1].at(5).parts.tyres = 1;
        t.sim[1].shot.insert(car(5));
        t.frames(60, on_foot);
        assert_eq!(t.sim[0].at(5).parts.tyres, 1);
        t.sim[1].at(5).parts.health[0] = 0.5;
        t.frames(60, on_foot);
        assert_eq!(t.sim[0].at(5).parts.health[0], 1.0);
        assert_eq!(t.sim[0].driven + t.sim[0].kicks, 0);
    }

    #[test]
    fn another_car_of_the_friends_is_not_repaired_or_broken_for_the_last_one() {
        let mut t = drivers(false);
        t.sim[0].put(3, [30.0, 0.0, 0.0]);
        t.sim[1].put(4, [30.0, 0.0, 0.0]);
        t.sim[0].at(1).parts.health[0] = 0.5;
        t.frames(100, both_drive);
        assert!((t.sim[1].at(2).parts.health[0] - 0.5).abs() < 0.01);
        let next = |i: usize| View {
            mine: Some(car(if i == 0 { 3 } else { 1 })),
            friend: Some(Friend { car: car(if i == 0 { 2 } else { 4 }), drives: true, vel: [0.0; 3] }),
            ..both_drive(i)
        };
        t.sim[0].at(3).parts.health[1] = 0.6;
        t.frames(200, next);
        assert_eq!(t.sim[1].fixed, 0);
        let new = t.sim[1].at(4).parts.health;
        assert!(new[0] == 1.0 && (new[1] - 0.6).abs() < 0.01, "{new:?}");
        assert!((t.sim[1].at(2).parts.health[0] - 0.5).abs() < 0.01);
    }
}
