//! Whoever drives a car of the street or of the police can be hurt and killed from any of the games. Their copies used to
//! be beyond harm: one could empty a magazine into a car that drove at the friend, and it drove on. What this player does
//! to the driver of a copy is told to whoever has the real one, who does it there; and which drivers are dead there is
//! told to all. A version of this mod that doesn't know this kind of message passes over it.
use std::collections::HashMap;

use crate::cars::Every;
use crate::game::{self, DRIVER, Entity};
use crate::link::Id;
use crate::motion::distance;
use crate::people::{Hit, Hits, TAG};

pub(crate) const KIND: u8 = 6;
const HARM: u8 = 0;
const DEAD: u8 = 1;
const MOST_DEAD: usize = 40;

#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    /// What the sender did to drivers, by the number of the car.
    Harm(Hits),
    /// The cars whose driver is dead.
    Dead(Vec<u16>),
}

impl Told {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Told::Harm(h) => {
                let mut b = vec![TAG, KIND, HARM];
                b.extend(&h.encode()[2..]);
                b
            }
            Told::Dead(all) => {
                let mut b = vec![TAG, KIND, DEAD];
                all.iter().take(MOST_DEAD).for_each(|id| b.extend(id.to_le_bytes()));
                b
            }
        }
    }

    pub fn decode(b: &[u8]) -> Option<Told> {
        match b.strip_prefix(&[TAG, KIND])? {
            [HARM, rest @ ..] => Hits::decode(&[&[TAG, crate::people::HITS], rest].concat()).map(Told::Harm),
            [DEAD, rest @ ..] if rest.len() % 2 == 0 && rest.len() / 2 <= MOST_DEAD => {
                let all: Vec<u16> = rest.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect();
                all.iter().all(|id| *id != 0).then_some(Told::Dead(all))
            }
            _ => None,
        }
    }
}

const OWED_MS: f64 = 5000.0;
const DONE_MS: f64 = 90_000.0;
const MOST_OWED: usize = 40;
/// Further off than people in the street are hurt: a driver sits there whether they are alive or not, and one who isn't
/// hurt here at all lives on, so another one would soon take the wheel in front of whoever shot them.
const REACH: f32 = 400.0;
/// So near the friend must stand for the game to be told that it was them.
const BY_THEM: f32 = 150.0;
const LOOK_MS: f64 = 300.0;
const AGAIN_MS: f64 = 1500.0;

/// The real drivers: what friends did to them is done here, and who is dead is told.
#[derive(Default)]
pub struct Real {
    owed: Vec<(Hit, f64, Id)>,
    /// How much of what each friend did to the driver of each car was done, and when last.
    done: HashMap<(u16, Id), (u16, Entity, f64)>,
    pace: Every,
    look: Every,
    told: (Vec<u16>, f64),
}

impl Real {
    pub fn new_player(&mut self, id: Id) {
        // Whom they killed is dead, whoever plays there now.
        self.owed.retain(|o| o.2 != id || o.0.dead);
        self.owed.iter_mut().filter(|o| o.2 == id).for_each(|o| o.0.lost = 0);
        self.done.retain(|k, _| k.1 != id);
    }

    pub fn hit(&mut self, from: Id, hits: &Hits, now: f64) {
        for h in &hits.0 {
            let room = self.owed.len() < MOST_OWED;
            match self.owed.iter_mut().find(|o| o.0.id == h.id && o.2 == from) {
                Some((o, at, _)) => (o.lost, o.dead, *at) = (o.lost.max(h.lost), o.dead || h.dead, now),
                None if room => self.owed.push((*h, now, from)),
                None => {}
            }
        }
    }

    /// One a round. `seat`: where they sit, `car`: this game's car with a number, `not`: the players' own characters here.
    pub fn settle(&mut self, now: f64, me: Entity, seat: i32, car: impl Fn(u16) -> Option<Entity>, not: &[Entity], friend: impl Fn(Id) -> Option<Entity>) {
        self.owed.retain(|o| now - o.1 < OWED_MS);
        if self.owed.is_empty() || !self.pace.may(now, 30.0) {
            return;
        }
        // For as long as that driver lives: the other game goes on counting from what it did to them before.
        self.done.retain(|_, d| now - d.2 < DONE_MS || game::alive(d.1) && !game::dead(d.1));
        let here = game::position(me);
        for i in 0..self.owed.len() {
            let (h, _, by) = self.owed[i];
            let who = car(h.id).filter(|c| game::alive(*c)).and_then(|c| game::in_seat(c, seat));
            let Some(d) = who.filter(|d| *d != me && !not.contains(d) && !game::is_player(*d) && !game::dead(*d) && (!game::in_story(*d) || game::no_friend(*d, me))) else {
                self.owed.swap_remove(i);
                return;
            };
            let done = self.done.get(&(h.id, by)).filter(|k| k.1 == d).map_or(0, |k| k.0);
            let more = h.lost.saturating_sub(done);
            if more == 0 && !h.dead {
                self.owed.swap_remove(i);
                return;
            }
            let at = game::position(d);
            if distance(at, here) > REACH || !game::hurtable(d) || !game::still(d) {
                continue;
            }
            // As a shot would: nobody who sits in a car is ended by their health alone.
            let before = game::health(d);
            let by_how_much = if h.dead { before.max(1000) } else { more };
            match friend(by).filter(|f| game::alive(*f) && !game::in_vehicle(*f) && distance(game::position(*f), at) < BY_THEM) {
                Some(f) => game::hurt_by(d, by_how_much, f),
                None => game::hurt(d, by_how_much),
            }
            crate::arms::told("somebody in a car hurt by the friend", &format!("car {}, seat {seat}, hp {before} -> {}", h.id, game::health(d)));
            self.done.insert((h.id, by), (h.lost, d, now));
            self.owed.swap_remove(i);
            return;
        }
    }

    /// The cars whose driver is dead, when that changed and now and then while there are any. `cars`: those the others see.
    pub fn dead(&mut self, now: f64, cars: impl Iterator<Item = (u16, Entity)>, not: &[Entity]) -> Option<Told> {
        if !self.look.may(now, LOOK_MS) {
            return None;
        }
        let mut all: Vec<u16> = cars.filter(|(id, c)| *id != 0 && game::alive(*c) && game::in_seat(*c, DRIVER).is_some_and(|d| !not.contains(&d) && game::dead(d))).map(|c| c.0).collect();
        all.sort_unstable();
        all.dedup();
        all.truncate(MOST_DEAD);
        if all == self.told.0 && (all.is_empty() || now - self.told.1 < AGAIN_MS) {
            return None;
        }
        self.told = (all.clone(), now);
        Some(Told::Dead(all))
    }
}

/// How long after the last word a driver still counts as dead there, and how long one who died only here stays so.
const HEARD_MS: f64 = 4.0 * AGAIN_MS;
const ONLY_HERE_MS: f64 = 8000.0;

/// The driver of a copy.
#[derive(Default)]
pub struct Copy {
    health: crate::people::Health,
    looked_at: f64,
    /// Since when they are dead here, and when that was last asked for.
    since: Option<f64>,
    asked_at: f64,
    mortal: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Now {
    Same,
    /// The player here did something to them.
    Harmed { lost: u16, dead: bool },
    /// They live on in the other game: another one takes the wheel.
    Replace,
}

impl Copy {
    /// Goes on from what was dealt to the driver of that car before: whoever has the real one counts all of it.
    pub fn after(lost: u16) -> Copy {
        let mut c = Copy::default();
        c.health.lost = lost;
        c
    }

    #[cfg(test)]
    pub fn lost(&self) -> u16 {
        self.health.lost
    }

    /// The other game counts from nothing again.
    pub fn forgiven(&mut self) {
        self.health.lost = 0;
    }

    /// Somebody new sits there.
    pub fn anew(&mut self) {
        *self = Copy::after(self.health.lost);
    }

    pub fn dead(&self) -> bool {
        self.since.is_some()
    }

    /// `heard`: when it was last said that they are dead there.
    pub fn look(&mut self, now: f64, d: Entity, heard: f64) -> Now {
        if now - self.looked_at < 200.0 {
            return Now::Same;
        }
        self.looked_at = now;
        if !std::mem::replace(&mut self.mortal, true) {
            game::unhurt(d, false);
            game::only_mine_to_hurt(d, true);
            return Now::Same;
        }
        let (dead, there) = (game::dead(d), now - heard < HEARD_MS);
        if dead {
            let since = *self.since.get_or_insert(now);
            if !there && now - since > ONLY_HERE_MS {
                return Now::Replace;
            }
        } else if there {
            if now - self.asked_at > 1000.0 && game::still(d) {
                self.asked_at = now;
                game::only_mine_to_hurt(d, false);
                game::hurt(d, 1000);
            }
            self.health.start_over();
            return Now::Same;
        }
        if there {
            // The other game said so: it isn't told that back once this is no longer said.
            self.health.dead |= dead;
            return Now::Same;
        }
        if self.health.see(game::health(d), game::max_health(d), dead) { Now::Harmed { lost: self.health.lost, dead } } else { Now::Same }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::pretend::{self, Thing};

    #[test]
    fn a_death_one_was_told_of_isnt_told_back() {
        let _game = pretend::start();
        let d = pretend::add(Thing { hp: 200, most: 200, ..Thing::default() });
        let mut c = Copy::default();
        assert_eq!((c.look(300.0, d, f64::MIN), c.look(600.0, d, f64::MIN)), (Now::Same, Now::Same));
        // The other game says so, and it is done here.
        assert_eq!(c.look(900.0, d, 900.0), Now::Same);
        pretend::with(|w| { let t = w.all.get_mut(&d).unwrap(); (t.hp, t.dead) = (0, true) });
        assert_eq!(c.look(1200.0, d, 1200.0), Now::Same);
        // It no longer does, as the body was taken away there.
        assert!((1..6).all(|i| c.look(1200.0 + HEARD_MS + f64::from(i) * 300.0, d, 1200.0) == Now::Same));
        // One who dies by the player's hand is told, once.
        let d = pretend::add(Thing { hp: 200, most: 200, ..Thing::default() });
        let mut c = Copy::default();
        assert_eq!((c.look(300.0, d, f64::MIN), c.look(600.0, d, f64::MIN)), (Now::Same, Now::Same));
        pretend::with(|w| { let t = w.all.get_mut(&d).unwrap(); (t.hp, t.dead) = (0, true) });
        assert!(matches!(c.look(900.0, d, f64::MIN), Now::Harmed { dead: true, .. }));
        assert_eq!(c.look(1200.0, d, f64::MIN), Now::Same);
    }

    #[test]
    fn cars_that_are_gone_arent_asked_for_their_driver() {
        let _game = pretend::start();
        let (car, d) = (pretend::add(Thing { car: true, ..Thing::default() }), pretend::add(Thing { dead: true, ..Thing::default() }));
        pretend::with(|w| w.all.get_mut(&car).unwrap().seats[0] = d);
        let mut r = Real::default();
        assert!(r.dead(1000.0, [(5, car)].into_iter(), &[]) == Some(Told::Dead(vec![5])));
        pretend::with(|w| w.all.remove(&car));
        let before = pretend::often("GET_PED_IN_VEHICLE_SEAT");
        assert!(r.dead(2000.0, [(5, car)].into_iter(), &[]) == Some(Told::Dead(vec![])));
        assert_eq!(pretend::often("GET_PED_IN_VEHICLE_SEAT"), before);
    }

    #[test]
    fn what_was_done_to_drivers_survives_the_trip_and_other_versions_pass_over_it() {
        let harm = Told::Harm(Hits(vec![Hit { id: 9, lost: 300, dead: true }, Hit { id: 0xE001, lost: 0, dead: false }]));
        let dead = Told::Dead(vec![1, 65535]);
        for t in [harm, dead, Told::Dead(vec![])] {
            let b = t.encode();
            assert_eq!(Told::decode(&b), Some(t));
            assert!(Hits::decode(&b).is_none() && crate::people::Crowd::decode(&b).is_none() && crate::guns::Told::decode(&b).is_none());
            assert_eq!(Told::decode(&[&b[..], &[1]].concat()), None);
        }
        assert_eq!(Told::decode(&Told::Dead(vec![0]).encode()), None);
        assert_eq!(Told::decode(&[TAG, KIND, 7]), None);
        assert_eq!(Told::decode(&Told::Dead(vec![5; 99]).encode()), Some(Told::Dead(vec![5; MOST_DEAD])));
    }

    /// A car with somebody at the wheel.
    fn car(at: [f32; 3], who: Thing) -> (Entity, Entity) {
        let d = pretend::add(Thing { pos: at, model: 7, hp: 200, most: 200, ..who });
        let mut seats = [Entity::default(); 16];
        seats[0] = d;
        (pretend::add(Thing { pos: at, model: 5, car: true, seats, ..Thing::default() }), d)
    }
    fn hp(e: Entity) -> (u16, bool) {
        pretend::with(|w| (w.all[&e].hp, w.all[&e].dead))
    }

    #[test]
    fn a_friend_hurts_and_kills_the_real_driver_once_for_each_word() {
        let _game = pretend::start();
        let me = pretend::with(|w| w.me);
        let near = [10.0, 0.0, 0.0];
        let (c, d) = car(near, Thing::default());
        let (far, there) = car([450.0, 0.0, 0.0], Thing::default());
        let (way_off, seen) = car([250.0, 0.0, 0.0], Thing::default());
        let (story, ally) = car(near, Thing { story: true, stands: 1, ..Thing::default() });
        let (friends, body) = car(near, Thing::default());
        let cars = [(1, c), (2, far), (3, story), (4, friends), (6, way_off)];
        let mut r = Real::default();
        let mut now = pretend::time().unwrap().1;
        let mut goes_on = |r: &mut Real, ms: f64| {
            let until = now + ms;
            while now < until {
                pretend::step(16.0);
                now += 16.0;
                r.settle(now, me, DRIVER, |id| cars.iter().find(|c| c.0 == id).map(|c| c.1), &[body], |_| None);
            }
            now
        };
        let all = |lost, dead| Hits((1..=6).map(|id| Hit { id, lost, dead }).collect());
        let at = goes_on(&mut r, 16.0);
        // The same is said four times.
        for _ in 0..4 {
            r.hit(1, &all(50, false), at);
            goes_on(&mut r, 600.0);
        }
        assert_eq!([d, seen, there, ally, body].map(|e| hp(e).0), [150, 150, 200, 200, 200]);
        let at = goes_on(&mut r, 16.0);
        r.hit(1, &all(80, false), at);
        r.hit(2, &all(20, false), at);
        goes_on(&mut r, 600.0);
        assert_eq!(hp(d), (100, false));
        let at = goes_on(&mut r, 16.0);
        r.hit(1, &all(80, true), at);
        goes_on(&mut r, 6000.0);
        assert_eq!([d, seen, there, ally, body].map(|e| hp(e).1), [true, true, false, false, false]);
        pretend::remove(seen);
        assert!(r.owed.is_empty() && pretend::often("SET_ENTITY_HEALTH") == 0);
        // And that one is told to be dead, at once and then now and then.
        let mut said = Vec::new();
        for i in 0..400 {
            said.extend(r.dead(1e6 + f64::from(i) * 16.0, cars.into_iter(), &[body]));
        }
        assert!((4..=6).contains(&said.len()) && said.iter().all(|t| *t == Told::Dead(vec![1])), "{said:?}");
        pretend::remove(d);
        assert_eq!(r.dead(2e6, cars.into_iter(), &[body]), Some(Told::Dead(vec![])), "nobody sits there");
        assert_eq!(r.dead(3e6, cars.into_iter(), &[body]), None);
    }

    /// Piece 11, both games in one: the friend shoots the driver of the copy of a street car. What the friend did goes
    /// to the host through its bytes, said again as reports are; the real driver dies there once, and that the driver
    /// is dead comes back: the copy's driver stays dead and isn't replaced.
    #[test]
    fn piece11_the_driver_of_a_street_car_the_friend_shoots_dies_once_at_the_host_and_stays_dead_at_the_friend() {
        let _game = pretend::start();
        let me = pretend::with(|w| w.me);
        let (real_car, real) = car([20.0, 0.0, 0.0], Thing::default());
        let (copy_car, copy) = car([20.0, 3.0, 0.0], Thing::default());
        let cars = [(1u16, real_car)];
        let (mut host, mut friend) = (Real::default(), Copy::after(0));
        let (mut now, mut heard, mut told) = (pretend::time().unwrap().1, f64::MIN, Vec::new());
        let mut news = Vec::new();
        let before = pretend::often("APPLY_DAMAGE_TO_PED");
        for i in 0..1500 {
            pretend::step(16.0);
            now += 16.0;
            if i == 100 {
                pretend::with(|w| { let t = w.all.get_mut(&copy).unwrap(); (t.hp, t.dead) = (0, true) });
            }
            match friend.look(now, copy, heard) {
                Now::Same => {}
                Now::Harmed { lost, dead } => told.push((now, Told::Harm(Hits(vec![Hit { id: 1, lost, dead }])).encode())),
                n => news.push(n),
            }
            // Each report is said again a few times.
            for (at, b) in &told {
                if [0.0, 300.0, 600.0, 900.0].iter().any(|d| now - at >= *d && now - at < d + 16.0) {
                    let Some(Told::Harm(h)) = Told::decode(b) else { panic!("harm") };
                    host.hit(1, &h, now);
                }
            }
            host.settle(now, me, DRIVER, |id| cars.iter().find(|c| c.0 == id).map(|c| c.1), &[], |_| None);
            if let Some(t) = host.dead(now, cars.into_iter(), &[]) {
                if let Some(Told::Dead(all)) = Told::decode(&t.encode()) && all.contains(&1) {
                    heard = now;
                }
            }
        }
        let hurt = pretend::often("APPLY_DAMAGE_TO_PED") - before;
        println!("piece11: reported {} times, the real driver {:?}, hurt {hurt} times; the copy's driver {:?}, dead here {}, news {news:?}", told.len(), hp(real), hp(copy), friend.dead());
        assert_eq!(hp(real).1, true, "dies in the host's game");
        assert_eq!(hurt, 1, "once");
        assert!(hp(copy).1 && friend.dead() && news.is_empty(), "stays dead in the friend's game, nobody new takes the wheel");
        let _ = copy_car;
    }

    #[test]
    fn the_driver_of_a_copy_is_hurt_here_dies_when_told_and_is_replaced_when_they_live_on_there() {
        let _game = pretend::start();
        let mut now = pretend::time().unwrap().1;
        let mut goes_on = |c: &mut Copy, d: Entity, ms: f64, dead: bool| {
            let (mut news, until) = (Vec::new(), now + ms);
            while now < until {
                pretend::step(16.0);
                now += 16.0;
                let n = c.look(now, d, if dead { now - 500.0 } else { f64::MIN });
                if n != Now::Same { news.push(n) }
                if n == Now::Replace { break }
            }
            news
        };
        let person = || pretend::add(Thing { model: 7, hp: 200, most: 200, ..Thing::default() });
        let shot = |d: Entity, by: u16| pretend::with(|w| { let t = w.all.get_mut(&d).unwrap(); (t.hp, t.dead) = (t.hp - by, t.hp == by) });
        let (d, mut c) = (person(), Copy::after(30));
        assert!(goes_on(&mut c, d, 1000.0, false).is_empty());
        shot(d, 60);
        assert_eq!(goes_on(&mut c, d, 1000.0, false), [Now::Harmed { lost: 90, dead: false }]);
        shot(d, 140);
        assert_eq!(goes_on(&mut c, d, 1000.0, false), [Now::Harmed { lost: 90, dead: true }]);
        assert!(c.dead());
        // Word comes that they are dead there as well: they stay.
        assert!(goes_on(&mut c, d, 20_000.0, true).is_empty());
        // Another one, dead there first: dead here soon, and not told back.
        let d = person();
        c.anew();
        assert!(goes_on(&mut c, d, 1000.0, false).is_empty() && !c.dead());
        assert!(goes_on(&mut c, d, 1500.0, true).is_empty() && hp(d).1);
        // Dead only here: another one takes the wheel in the end.
        let d = person();
        c.anew();
        goes_on(&mut c, d, 1000.0, false);
        shot(d, 200);
        let news = goes_on(&mut c, d, 20_000.0, false);
        assert_eq!((news.len(), news.last()), (2, Some(&Now::Replace)));
    }
}
