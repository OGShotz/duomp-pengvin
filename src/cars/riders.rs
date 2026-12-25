//! Whoever sits beside or behind the driver of a car of the street or of the police. The others saw only the driver, so
//! the shooters in a car that chased a player were nowhere until they got out. Only those are told of who are armed, who
//! fight a player or who belong to the story, near a friend and few at once: each is a character more for that game to
//! make. They sit down in the copy of the car by the same steps as its driver, and are hurt and killed as drivers are
//! (drivers.rs). A version of this mod that doesn't know this kind of message passes over it.
use super::sides::PLAYERS;
use super::*;
use crate::drivers::{Copy, Now, Real as Settles};
use crate::guns::{self, At};
use crate::moves::Gunner;
use crate::people::{Hit, Hits, Reports, TAG};

pub(crate) const KIND: u8 = 7;
const SIT: u8 = 0;
const HARM: u8 = 1;
/// So near to a friend they are told of, and so many at once.
pub const NEAR: f32 = 80.0;
pub const MOST: usize = 8;
/// The seats beside and behind the driver, as the game counts them: 0 is beside, 1 and 2 are behind.
pub const PLACES: usize = 3;
const HEAD: usize = 7;
const EACH: usize = 17;
const DEAD: u8 = 1;
const OUT: u8 = 2;

/// One of them: in which car, by its number, on which seat, and what they do there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rider {
    pub car: u16,
    pub seat: u8,
    pub dead: bool,
    /// They got out a moment ago, and are seen in the street from now on.
    pub out: bool,
    pub model: u64,
    pub weapon: u32,
    pub at: At,
    pub shots: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    Sit { time: u32, all: Vec<Rider> },
    /// What the sender did to whoever sits on that seat, by the number of the car.
    Harm(u8, Hits),
}

impl Told {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Told::Sit { time, all } => {
                let mut b = vec![TAG, KIND, SIT];
                b.extend(time.to_le_bytes());
                for r in all.iter().take(MOST) {
                    b.extend(r.car.to_le_bytes());
                    b.push(r.seat | (u8::from(r.dead) * DEAD | u8::from(r.out) * OUT) << 4);
                    b.extend(r.model.to_le_bytes());
                    b.extend(r.weapon.to_le_bytes());
                    b.extend([r.at.pack(), r.shots]);
                }
                b
            }
            Told::Harm(seat, h) => {
                let mut b = vec![TAG, KIND, HARM, *seat];
                b.extend(&h.encode()[2..]);
                b
            }
        }
    }

    pub fn decode(b: &[u8]) -> Option<Told> {
        match b.strip_prefix(&[TAG, KIND])? {
            [HARM, seat, rest @ ..] if usize::from(*seat) < PLACES => Hits::decode(&[&[TAG, crate::people::HITS], rest].concat()).map(|h| Told::Harm(*seat, h)),
            [SIT, ..] => {
                let rest = b.get(HEAD..).filter(|r| r.len() % EACH == 0 && r.len() / EACH <= MOST)?;
                let mut all = Vec::with_capacity(rest.len() / EACH);
                for r in rest.chunks_exact(EACH) {
                    let (seat, how) = (r[2] & 0xF, r[2] >> 4);
                    let one = Rider {
                        car: u16::from_le_bytes([r[0], r[1]]), seat, dead: how & DEAD != 0, out: how & OUT != 0,
                        model: u64::from_le_bytes(r[3..11].try_into().ok()?), weapon: u32::from_le_bytes(r[11..15].try_into().ok()?),
                        at: At::unpack(r[15])?, shots: r[16],
                    };
                    if one.car == 0 || one.model == 0 || usize::from(seat) >= PLACES || how > DEAD | OUT {
                        return None;
                    }
                    all.push(one);
                }
                Some(Told::Sit { time: u32::from_le_bytes(b[3..7].try_into().ok()?), all })
            }
            _ => None,
        }
    }

    /// What was done to somebody has to arrive. Who sits where is old news soon.
    pub fn is_news(b: &[u8]) -> bool {
        b.get(..3) == Some(&[TAG, KIND, SIT])
    }
}

const LOOK_MS: f64 = 200.0;
/// So long it is told that somebody got out.
const OUT_MS: f64 = 1200.0;

struct Known {
    one: Rider,
    pos: [f32; 3],
    gun: guns::Real,
    seen: f64,
}

/// The real ones: who they are is told, and what friends did to them is done here.
#[derive(Default)]
pub struct Teller {
    known: HashMap<Entity, Known>,
    looked: Every,
    pace: guns::Pace,
    harmed: [Settles; PLACES],
}

impl Teller {
    /// Every round, as a shot is only seen in one. `cars`: those of this game that others see, `players`: all of them,
    /// `not`: the players' characters here and all that was made for others.
    pub fn look(&mut self, now: f64, me_id: Id, cars: impl Iterator<Item = (u16, Entity)>, friends: &[Listener], players: &[(Id, Entity)], not: &[Entity]) -> Vec<(Id, Told)> {
        if friends.is_empty() && self.known.is_empty() {
            return Vec::new();
        }
        if self.looked.may(now, LOOK_MS) {
            for (id, car) in cars {
                let at = places::lately(car);
                if id == 0 || !friends.iter().any(|f| distance(f.at, at) < NEAR) || !game::alive(car) {
                    continue;
                }
                for seat in 0..PLACES {
                    let Some(who) = game::in_seat(car, seat as i32).filter(|w| !not.contains(w) && !players.iter().any(|p| p.1 == *w) && !game::is_player(*w)) else { continue };
                    self.sees(now, who, (id, seat as u8), at, players);
                }
            }
            self.known.retain(|e, k| {
                let gone = now - k.seen;
                k.one.out = gone > 0.0 && game::alive(*e) && !game::in_vehicle(*e);
                gone <= 0.0 || k.one.out && gone < OUT_MS
            });
        }
        let mut shot = false;
        for (e, k) in self.known.iter_mut().filter(|(_, k)| k.gun.gun && !k.one.dead && !k.one.out) {
            shot |= game::alive(*e) && k.gun.shot(now, game::shooting(*e));
        }
        if !self.pace.due(now, !self.known.is_empty(), shot) {
            return Vec::new();
        }
        friends.iter().map(|f| {
            let mut all: Vec<(f32, &Known)> = self.known.values().map(|k| (distance(k.pos, f.at) * if k.gun.fights.is_some() { 0.5 } else { 1.0 }, k)).filter(|k| distance(k.1.pos, f.at) < NEAR * 1.2).collect();
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            let all = all.into_iter().take(MOST).map(|(_, k)| {
                let at = match k.gun.fights.filter(|_| k.gun.aims(now, 0.0)) {
                    None => At::Nobody,
                    Some(id) if id == f.id => At::You,
                    Some(id) if id == me_id => At::Me,
                    Some(id) => At::Another(id),
                };
                Rider { at, weapon: k.gun.weapon, shots: k.gun.shots, ..k.one }
            }).collect();
            (f.id, Told::Sit { time: now as u32, all })
        }).collect()
    }

    fn sees(&mut self, now: f64, who: Entity, (car, seat): (u16, u8), pos: [f32; 3], players: &[(Id, Entity)]) {
        if !game::alive(who) {
            return;
        }
        let dead = game::dead(who);
        let weapon = if dead { 0 } else { crate::moves::held(who) };
        let fights = if dead { None } else { players.iter().find(|p| game::fights(who, p.1)).map(|p| p.0) };
        let room = self.known.len() < MOST * PLAYERS;
        let k = match self.known.get_mut(&who) {
            Some(k) => k,
            // Whoever was told of alive stays when they die. A body nobody had seen before isn't worth a character.
            None if !dead && (weapon != 0 || fights.is_some() || game::in_story(who)) && room => self.known.entry(who).or_insert(Known {
                one: Rider { car, seat, dead, out: false, model: game::model(who), weapon: 0, at: At::Nobody, shots: 0 }, pos, gun: guns::Real::default(), seen: now,
            }),
            None => return,
        };
        if weapon != std::mem::replace(&mut k.gun.weapon, weapon) {
            k.gun.gun = weapon != 0 && crate::moves::fires(weapon);
        }
        (k.gun.fights, k.pos, k.seen) = (fights, pos, now);
        (k.one.car, k.one.seat, k.one.dead) = (car, seat, dead);
    }

    pub fn hit(&mut self, from: Id, seat: u8, hits: &Hits, now: f64) {
        if let Some(s) = self.harmed.get_mut(usize::from(seat)) {
            s.hit(from, hits, now);
        }
    }

    /// One a round, as with the drivers.
    pub fn settle(&mut self, now: f64, me: Entity, car: impl Fn(u16) -> Option<Entity>, not: &[Entity], friend: impl Fn(Id) -> Option<Entity>) {
        for (seat, s) in self.harmed.iter_mut().enumerate() {
            s.settle(now, me, seat as i32, &car, not, &friend);
        }
    }

    pub fn new_player(&mut self, id: Id) {
        self.harmed.iter_mut().for_each(|s| s.new_player(id));
    }
}

/// So long after the last word somebody still sits there, and so long at most while the line is gone.
const FORGET_MS: f64 = 1500.0;
/// Shots that were told of longer ago aren't shown any more.
const SHOWS_MS: f64 = 600.0;
const MAKE_MS: f64 = 250.0;

struct Sits {
    one: Rider,
    from: Id,
    heard: f64,
    entity: Option<Entity>,
    making: Option<Creating>,
    making_for: Wait,
    retry_at: f64,
    /// In which car they were last put, and when that is tried again.
    car: Option<Entity>,
    sit_at: f64,
    sat: u32,
    seen: bool,
    copy: Copy,
    gunner: Gunner,
}

/// Those of the others' games, in the copies of their cars.
#[derive(Default)]
pub struct Riders {
    all: HashMap<(u16, u8), Sits>,
    last: [Option<(u32, f64)>; PLAYERS],
    harm: [Reports; PLACES],
    make: Every,
    /// They sit in no car of the others any more.
    gone: Vec<(Entity, Option<Entity>)>,
}

impl Riders {
    pub fn made(&self) -> impl Iterator<Item = Entity> + '_ {
        self.all.values().filter_map(|s| s.entity)
    }

    pub fn hear(&mut self, from: Id, time: u32, all: &[Rider], now: f64) {
        let Some(last) = self.last.get_mut(usize::from(from)) else { return };
        // Overtaken on the way. A clock that starts anew is another game.
        if last.is_some_and(|(t, at)| time <= t && t - time < 5000 && now - at < 5000.0) {
            return;
        }
        *last = Some((time, now));
        for r in all {
            let key = (r.car, r.seat);
            let room = self.all.len() < MOST * 2;
            match self.all.get_mut(&key) {
                Some(s) if s.from == from && s.one.model == r.model => {
                    (s.one, s.heard) = (*r, if r.out { f64::MIN } else { now });
                }
                Some(s) if s.from == from => s.heard = f64::MIN,
                None if room && !r.out && !r.dead => {
                    self.all.insert(key, Sits {
                        one: *r, from, heard: now, entity: None, making: None, making_for: Wait::default(), retry_at: now, car: None, sit_at: 0.0, sat: 0, seen: false,
                        copy: Copy::default(), gunner: Gunner::default(),
                    });
                }
                _ => {}
            }
        }
    }

    /// Everybody goes: nothing more is told by `from`, or by anybody.
    pub fn stop(&mut self, from: Option<Id>) {
        self.all.values_mut().filter(|s| from.is_none_or(|f| s.from == f)).for_each(|s| s.heard = f64::MIN);
        self.last.iter_mut().enumerate().filter(|(i, _)| from.is_none_or(|f| usize::from(f) == *i)).for_each(|(_, l)| *l = None);
    }

    pub fn new_player(&mut self, id: Id, same: bool) {
        self.stop(Some(id));
        self.harm.iter_mut().for_each(|h| h.forget(id, same));
    }

    pub fn slept(&mut self, ms: f64) {
        self.all.values_mut().for_each(|s| s.heard += ms);
        self.last.iter_mut().flatten().for_each(|l| l.1 += ms);
    }

    pub fn hits(&mut self, now: f64) -> Vec<(Id, Told)> {
        self.harm.iter_mut().enumerate().flat_map(|(seat, h)| h.due(now).into_iter().map(move |(id, h)| (id, Told::Harm(seat as u8, h)))).collect()
    }

    /// After the cars themselves. `figures`: another player's character here, `wait`: nobody new right now.
    pub fn run(&mut self, now: f64, me: Entity, fleets: [&Fleet; 2], figures: &dyn Fn(Id) -> Option<Entity>, wait: bool, bin: &mut Bin) {
        let here = game::position(me);
        let car_of = |s: &Sits| fleets.iter().find_map(|f| f.cars.get(&s.one.car)).filter(|c| c.from == s.from);
        let gone = &mut self.gone;
        self.all.retain(|_, s| {
            if now - s.heard < FORGET_MS && car_of(s).is_some() {
                return true;
            }
            if let Some(m) = s.making.take() {
                too_late(m, s.one.model);
            }
            gone.extend(s.entity.map(|e| (e, s.car)));
            false
        });
        for (e, car) in self.gone.drain(..) {
            // The car goes on as this game's own: so does whoever sits in it, or they would be taken out as it drives.
            let stays = car.is_some_and(|c| game::alive(c) && game::vehicle_of(e) == Some(c) && !bin.takes(c) && !fleets.iter().any(|f| f.has(c)));
            if stays { game::let_rider_go(e) } else { bin.add(e, false) }
        }
        let mut may_make = !wait;
        for s in self.all.values_mut() {
            let Some(shown) = fleets.iter().find_map(|f| f.cars.get(&s.one.car)) else { continue };
            let car = shown.wheels.entity.filter(|e| shown.wheels.fresh.is_none() && game::alive(*e) && !crate::paint::busy(*e));
            s.made(now, me);
            if s.entity.is_some_and(|e| !game::alive(e)) {
                (s.entity, s.seen, s.retry_at) = (None, false, now + 5000.0);
            }
            let Some(car) = car else { continue };
            match s.entity {
                Some(e) => {
                    s.sits(now, e, car, bin);
                    if s.seen {
                        s.lives(now, e, me, here, figures, &mut self.harm, bin);
                    }
                }
                None if s.making.is_some() || now < s.retry_at || s.one.dead || now - s.heard > SHOWS_MS => {}
                None if may_make && distance(places::lately(car), here) < NEAR * 1.2 && game::in_seat(car, s.one.seat.into()).is_none() && self.make.may(now, MAKE_MS) => {
                    may_make = false;
                    s.make(now, places::lately(car));
                }
                None => {}
            }
        }
    }
}

impl Sits {
    fn make(&mut self, now: f64, at: [f32; 3]) {
        if !game::person_model(self.one.model) {
            self.retry_at = now + 60_000.0;
            return;
        }
        self.making_for = Wait::default();
        game::load_model(self.one.model);
        self.retry_at = now + 300.0;
        self.making = game::create_as(self.one.model, [at[0], at[1], at[2] + 2.5], 0.0, || None);
    }

    fn made(&mut self, now: f64, me: Entity) {
        let Some(m) = self.making.take() else { return };
        match m.poll() {
            Created::Waiting if self.making_for.over(now) => {
                too_late(m, self.one.model);
                self.retry_at = now + 10_000.0;
            }
            Created::Waiting => self.making = Some(m),
            Created::Failed => self.retry_at = now + 3000.0,
            Created::Done(e) => {
                game::tame(e, me);
                game::visible(e, false);
                (self.entity, self.sit_at, self.sat, self.seen, self.car) = (Some(e), now + REST_MS, 0, false, None);
                self.copy.anew();
                self.gunner = Gunner::default();
            }
        }
    }

    /// As the driver of a copy sits down: out of sight until they do.
    fn sits(&mut self, now: f64, e: Entity, car: Entity, bin: &mut Bin) {
        let seat = i32::from(self.one.seat);
        let there = game::in_seat(car, seat);
        if self.seen && self.car == Some(car) {
            if there == Some(e) || self.copy.dead() || game::dead(e) {
                return;
            }
            // Pulled out, or somebody else sits there: that place isn't fought over.
            bin.add(e, false);
            (self.entity, self.seen, self.car, self.retry_at) = (None, false, None, now + 5000.0);
            return;
        }
        // As with drivers, not in one the player sits in or is getting into: that seat may be the one they want.
        if now < self.sit_at || in_use(car) && there != Some(e) || !game::steady(e) {
            return;
        }
        if self.car != Some(car) {
            (self.car, self.sat) = (Some(car), 0);
            if std::mem::take(&mut self.seen) {
                game::visible(e, false);
            }
        }
        if there == Some(e) {
            if ground::two_wheels(car) {
                game::holds_on(e, true);
            }
            game::visible(e, true);
            self.seen = true;
        } else if there.is_none() && self.sat < 12 {
            game::sit(e, car, seat);
            self.sit_at = now + 100.0 * f64::from(1u32 << self.sat.min(5));
            self.sat += 1;
        } else {
            bin.add(e, false);
            (self.entity, self.car, self.retry_at) = (None, None, now + 10_000.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn lives(&mut self, now: f64, e: Entity, me: Entity, here: [f32; 3], figures: &dyn Fn(Id) -> Option<Entity>, harm: &mut [Reports; PLACES], bin: &mut Bin) {
        match self.copy.look(now, e, if self.one.dead { self.heard } else { f64::MIN }) {
            Now::Same => {}
            Now::Harmed { lost, dead } => harm[usize::from(self.one.seat)].add(self.from, Hit { id: self.one.car, lost, dead }),
            // Nobody is taken out of a car that rolls: the dead one stays there until it stands.
            Now::Replace if game::vehicle_of(e).is_some_and(|c| game::speed(c) > STANDS) => {}
            Now::Replace => {
                bin.add(e, false);
                (self.entity, self.seen, self.car, self.retry_at) = (None, false, None, now + 500.0);
                self.copy.anew();
                return;
            }
        }
        if self.copy.dead() || game::dead(e) || !game::still(e) {
            return;
        }
        let new = now - self.heard < SHOWS_MS;
        self.gunner.hold(now, e, if new { self.one.weapon } else { 0 });
        if !new || self.one.weapon == 0 {
            return;
        }
        let at = match self.one.at {
            At::Nobody => None,
            At::You => Some(me),
            At::Me => figures(self.from),
            At::Another(id) => figures(id),
        };
        let from = game::position(e);
        if distance(from, here) < NEAR * 2.0 {
            self.gunner.shoot(now, e, from, self.one.weapon, self.one.shots, at.filter(|w| game::alive(*w)).map(game::position));
        }
    }
}

#[cfg(test)]
mod tests;
