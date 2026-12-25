use super::*;
use crate::damage::World as _;
use crate::game::pretend::{self, Thing};

struct Dice(u64);
impl Dice {
    fn of(&mut self, from: f32, to: f32) -> f32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        from + (to - from) * ((self.0 >> 40) as f32 / 16_777_216.0)
    }
    fn once(&mut self, in_thousand: f32) -> bool {
        self.of(0.0, 1000.0) < in_thousand
    }
}

fn state(e: Entity) -> Option<Thing> {
    pretend::with(|w| w.all.get(&e).cloned())
}
fn change(e: Entity, f: impl FnOnce(&mut Thing)) {
    pretend::with(|w| if let Some(t) = w.all.get_mut(&e) { f(t) });
}

fn step(ms: f64) {
    pretend::step(ms);
    game::FRAME.fetch_add(1, Relaxed);
}

fn at(from: [f32; 3], way: f32, along: f32, beside: f32) -> [f32; 3] {
    let (sin, cos) = way.sin_cos();
    [from[0] - sin * along + cos * beside, from[1] + cos * along + sin * beside, from[2]]
}

struct Drive {
    d: Dice,
    now: f64,
    me: Entity,
    car: Entity,
    way: f32,
    speed: f32,
    wants: f32,
    street: Vec<Car>,
    next: u16,
    fleet: Fleet,
    friend: FriendCar,
    /// Who rides along in every third car of the street, and their next word.
    riders: riders::Riders,
    along_at: f64,
    seen: u32,
    rides: Vec<u64>,
    ride_ms: f64,
    tow: Tow,
    towed: f64,
    trailer: (u32, u32),
    calm: f64,
    bin: Bin,
    apart: bool,
    quiet: bool,
    silent: f64,
    in_copy: Option<(Entity, f64)>,
    hits: u32,
    early: u32,
    lost: u32,
    told: u32,
    nowhere: HashMap<Entity, f64>,
    fitting: HashMap<Entity, f64>,
}

impl Drive {
    fn new(seed: u64) -> Drive {
        let me = pretend::with(|w| w.me);
        let car = pretend::add(Thing { car: true, model: 90, seats: std::array::from_fn(|i| if i == 0 { me } else { Entity::default() }), ..Thing::default() });
        let now = pretend::time().expect("a game").1;
        Drive { d: Dice(seed), now, me, car, way: 0.0, speed: 60.0, wants: 60.0, street: Vec::new(), next: 0, fleet: Fleet::default(), friend: FriendCar::default(), riders: Default::default(), along_at: 0.0, seen: 0, rides: vec![20, 21, 22], ride_ms: 7000.0, tow: Tow::default(), towed: 0.0, trailer: (0, 0), calm: now, bin: Bin::default(),
            apart: false, quiet: false, silent: 0.0, in_copy: None, hits: 0, early: 0, lost: 0, told: 0, nowhere: HashMap::new(), fitting: HashMap::new() }
    }

    fn here(&self) -> [f32; 3] {
        state(self.me).expect("the player").pos
    }

    fn another(&mut self, first: bool) {
        let along = if first { self.d.of(-300.0, 400.0) } else { self.d.of(30.0, 420.0) };
        let lane = self.d.of(0.0, 6.0) as usize;
        let (beside, speed) = [(0.0, 15.0), (0.5, 28.0), (-3.5, -20.0), (-7.0, -14.0), (6.0, 0.0), (8.6, 0.0)][lane];
        // No two that go along inside of one another for as long as they are there.
        let (spot, vel) = (at(self.here(), self.way, along, beside), at([0.0; 3], self.way, speed, 0.0));
        if self.street.iter().all(|c| distance(c.pos, spot) > 5.0 || distance(c.vel, vel) > 3.0) {
            self.another_at(along, beside, speed);
        }
    }

    fn another_at(&mut self, along: f32, beside: f32, speed: f32) {
        self.next = self.next % 60_000 + 1;
        // Each somebody else: of one kind only a few are made in ten seconds, and those are counted by the clock.
        let (pos, driver) = (at(self.here(), self.way, along, beside), u64::from(speed != 0.0) * (1000 + u64::from(self.next)));
        let vel = at([0.0; 3], self.way, speed, 0.0);
        self.street.push(Car { id: self.next, model: 1 + u64::from(self.next % 5), driver, pos, rot: [0.0, 0.0, crate::motion::wrap(if speed < 0.0 { self.way + 3.14 } else { self.way })], vel });
    }

    fn trouble(&mut self) {
        let copies: Vec<Entity> = self.fleet.copies().map(|c| c.1).collect();
        let some = |d: &mut Dice| (!copies.is_empty()).then(|| copies[d.of(0.0, copies.len() as f32 - 0.01) as usize]);
        if self.d.once(3.0) && let Some(e) = some(&mut self.d) && Some(e) != self.in_copy.map(|c| c.0) {
            pretend::remove(e);
        }
        if self.d.once(2.0) && let Some(e) = some(&mut self.d) && Some(e) != self.in_copy.map(|c| c.0) {
            change(e, |t| (t.pos, t.vel, t.rot) = ([f32::NAN; 3], [f32::NAN; 3], [f32::NAN; 3]));
        }
        if self.d.once(3.0) && let Some(e) = some(&mut self.d) {
            change(e, |t| t.rot[1] = 3.0);
        }
        if self.d.once(20.0) && !self.street.is_empty() {
            let i = self.d.of(0.0, self.street.len() as f32 - 0.01) as usize;
            self.next = self.next % 60_000 + 1;
            if self.d.once(500.0) { (self.street[i].id, self.street[i].model) = (self.next, 1 + u64::from(self.next % 5)) } else { drop(self.street.swap_remove(i)) }
        }
        let free = |c: &Car| c.driver != 0 && !self.fleet.making(c.id) && self.fleet.cars.get(&c.id).is_none_or(|s| s.wheels.entity.is_none())
            && pretend::with(|w| w.all.values().all(|t| !t.car || distance(t.pos, c.pos) > 4.0));
        if self.d.once(30.0) && let Some(c) = self.street.iter().find(|c| free(c)) {
            let (pos, model, vel) = (c.pos, c.model, c.vel);
            let who = pretend::add(Thing { pos, model: 1000, dead: self.d.once(300.0), ..Thing::default() });
            let hit = if self.d.once(300.0) { self.now + 400.0 } else { 0.0 };
            pretend::add(Thing { car: true, pos: [pos[0] + 1.0, pos[1], pos[2]], model, vel, hit, seats: std::array::from_fn(|i| if i == 0 { who } else { Entity::default() }), ..Thing::default() });
        }
        if self.d.once(1.0) {
            self.silent = self.now + f64::from(self.d.of(200.0, 6000.0));
        }
        if self.d.once(1.0) {
            self.apart = !self.apart;
        }
        if self.d.once(0.3) {
            self.fleet.stop();
        }
        // The player shoots at a driver, one falls off the seat, and word comes that some are dead over there.
        let drivers: Vec<(u16, Entity, Entity)> = self.fleet.cars.values().filter_map(|s| Some((s.car.id, s.driver?, s.wheels.entity?))).collect();
        if self.d.once(30.0) && !drivers.is_empty() {
            let (_, who, car) = drivers[self.d.of(0.0, drivers.len() as f32 - 0.01) as usize];
            let (by, falls) = (self.d.of(20.0, 160.0) as u16, self.d.once(300.0));
            change(who, |t| {
                (t.most, t.hp) = (200, if t.most == 0 { 200 } else { t.hp }.saturating_sub(by));
                t.dead |= t.hp == 0;
            });
            if falls && state(who).is_some_and(|t| t.dead) {
                change(car, |t| t.seats[0] = Entity::default());
            }
        }
        // And at who sits beside them.
        if self.d.once(10.0) && let Some(who) = self.riders.made().next() {
            let by = self.d.of(20.0, 160.0) as u16;
            change(who, |t| {
                (t.most, t.hp) = (200, if t.most == 0 { 200 } else { t.hp }.saturating_sub(by));
                t.dead |= t.hp == 0;
            });
        }
        if self.d.once(30.0) {
            let all: Vec<u16> = drivers.iter().map(|d| d.0).filter(|_| self.d.once(150.0)).collect();
            self.fleet.hear_dead(0, &all, self.now);
        }
        if self.d.once(5.0) {
            self.wants = self.d.of(0.0, 60.0);
        }
    }

    fn change_cars(&mut self) {
        match self.in_copy {
            Some((e, until)) if self.now >= until || state(e).is_none() => {
                change(e, |t| t.seats[0] = Entity::default());
                let (me, here) = (self.me, self.here());
                change(self.car, |t| (t.seats[0], t.pos) = (me, here));
                self.in_copy = None;
            }
            None if self.d.once(2.0) => {
                let bin: Vec<Entity> = self.bin.vehicles().collect();
                let free = self.fleet.copies().map(|c| c.1).find(|e| !bin.contains(e) && state(*e).is_some_and(|t| t.seats[0] == Entity::default() && t.pos[0].is_finite()));
                if let Some(e) = free {
                    let me = self.me;
                    change(self.car, |t| (t.seats[0], t.vel) = (Entity::default(), [0.0; 3]));
                    change(e, |t| t.seats[0] = me);
                    self.in_copy = Some((e, self.now + f64::from(self.d.of(200.0, 5000.0))));
                }
            }
            _ => {}
        }
    }

    fn frame(&mut self) {
        let ms = if self.d.once(2.0) { self.d.of(100.0, 500.0) } else { self.d.of(8.0, 25.0) };
        step(ms.into());
        self.now = pretend::time().expect("a game").1;
        let s = ms / 1000.0;
        self.speed += (self.wants - self.speed).clamp(-15.0 * s, 12.0 * s);
        self.way = crate::motion::wrap(self.way + self.d.of(-0.2, 0.25) * s);
        if !self.quiet {
            self.trouble();
            self.change_cars();
        }
        let drives = self.in_copy.map_or(self.car, |c| c.0);
        let (way, vel) = (self.way, at([0.0; 3], self.way, self.speed, 0.0));
        change(drives, |t| (t.vel, t.rot) = (vel, [0.0, 0.0, way]));
        let here = state(drives).expect("just seen").pos;
        change(self.me, |t| t.pos = here);
        for c in &mut self.street {
            c.pos = std::array::from_fn(|i| c.pos[i] + c.vel[i] * s);
        }
        self.street.retain(|c| distance(c.pos, here) < 500.0);
        while !self.quiet && self.street.len() < 60 {
            self.another(false);
        }
        self.crashes(drives, here);
        if self.now >= self.silent && self.d.once(300.0) {
            packets(self.street.clone(), self.now).into_iter().for_each(|t| if !self.d.once(100.0) { self.fleet.hear(t, self.now) });
        }
        self.ride_along(here);
        self.mod_runs(drives, here, vel);
    }

    /// Who they are, their seat and what becomes of them follows from the number of the car and how long it was there.
    fn ride_along(&mut self, here: [f32; 3]) {
        if self.now < self.silent || self.now < self.along_at {
            return;
        }
        self.along_at = self.now + if self.d.once(50.0) { 1500.0 } else { 150.0 };
        let (turn, shots) = ((self.now / 4000.0) as u64, (self.now / 200.0) as u8);
        let all: Vec<riders::Rider> = self.street.iter().filter(|c| c.driver != 0 && c.id % 3 == 0 && distance(c.pos, here) < riders::NEAR).flat_map(|c| (0..1 + c.id as u8 % 2).map(move |seat| {
            let how = (u64::from(c.id) * 7 + u64::from(seat) + turn) % 16;
            riders::Rider { car: c.id, seat, dead: how == 15, out: how == 14, model: 100_000 + u64::from(c.id) * 4 + u64::from(seat), weapon: if how < 8 { 0x5DD5_E66D } else { 0 }, at: if how < 4 { crate::guns::At::You } else { crate::guns::At::Nobody }, shots }
        })).take(riders::MOST).collect();
        self.riders.hear(0, self.now as u32, &all, self.now);
    }

    fn crashes(&mut self, drives: Entity, here: [f32; 3]) {
        let now = self.now;
        // A train isn't thrown by a car.
        let near: Vec<(Entity, Thing)> = pretend::with(|w| w.all.iter().filter(|(e, t)| t.car && t.model != pretend::TRAIN && **e != drives && **e != self.car && distance(t.pos, here) < 3.0).map(|(e, t)| (*e, t.clone())).collect());
        for (e, t) in near {
            if self.speed > 10.0 && t.born.is_some_and(|b| now - b < REST_MS) {
                self.early += 1;
            }
            if t.hit <= now {
                self.hits += 1;
                let vel = [self.d.of(-40.0, 40.0), self.d.of(-40.0, 40.0), self.d.of(0.0, 10.0)];
                change(e, |t| (t.hit, t.vel, t.spin) = (now + 300.0, vel, [2.0, 3.0, 1.0]));
            }
        }
        let loose = pretend::with(|w| w.all.iter().filter(|(_, t)| t.car && t.hit > now - 150.0).map(|(e, _)| *e).collect());
        crate::damage::Game { fires: false }.loose(1, loose);
        pretend::with(|w| w.all.values_mut().filter(|t| t.hit > 0.0 && t.hit <= now).for_each(|t| (t.hit, t.pos[2], t.vel[2]) = (0.0, 0.0, 0.0)));
    }

    fn mod_runs(&mut self, drives: Entity, here: [f32; 3], vel: [f32; 3]) {
        let ahead = std::array::from_fn(|i| here[i] + vel[i] * 3.0);
        let mine = Some((drives, DRIVER));
        let model = self.rides[(self.now / self.ride_ms) as usize % self.rides.len()];
        let r = Ride { model, pos: at(here, self.way, if model == pretend::LORRY { 30.0 } else { 14.0 }, 3.5), rot: [0.0, 0.0, self.way], vel, seat: -1, yours: false, id: 0 };
        let seat = if self.now >= self.silent { self.friend.run(self.now, self.me, mine, &r, None, &self.bin) } else { None };
        self.friend.tidy(self.now, self.me, mine, false, &mut self.bin);
        self.friend.repaint.spare().into_iter().chain(self.friend.entity().filter(|_| self.friend.repaint.veiled())).for_each(|e| _ = self.fitting.entry(e).or_insert(self.now));
        let (look, now) = ((self.now / 9000.0) as u32, self.now);
        let known = (look % 3 != 0).then_some(model);
        let fitting = &self.fitting;
        self.friend.repaint(now, self.me, mine, Some(&r), None, known, &|e| {
            let there = fitting.get(&e).is_some_and(|t| now - t > 1000.0 && *t > f64::from(look) * 9000.0);
            known.map(|_| crate::paint::Likeness { sum: look, off: Some(if there { 0 } else { 5 }), done: there, steady: true })
        });
        self.fleet.gone.clear();
        self.pull(model, &r, seat.map(|s| s.0), ahead, drives);
        self.fleet.run(self.now, self.me, ahead, Some(drives), &[], false, u32::MAX, &HashSet::new(), &mut self.bin, self.apart.then(|| Sides::for_test(false, ahead)).as_ref());
        self.riders.run(self.now, self.me, [&self.fleet, &Fleet::default()], &|_| None, false, &mut self.bin);
        self.told += self.riders.hits(self.now).len() as u32;
        self.seen = self.seen.max(self.riders.made().count() as u32);
        (0..3).for_each(|_| self.bin.empty(self.now));
        place_wanted();
        self.told += self.fleet.harm.due(self.now).iter().map(|h| h.1.0.len() as u32).sum::<u32>();
        let now = self.now;
        if self.now < self.silent || self.in_copy.is_some() || model != pretend::LORRY || self.tow.copies().any(|e| state(e).is_none_or(|t| t.hit > 0.0)) || self.tow.copies().count() != 1 {
            self.calm = now;
        } else if now - self.calm > 5000.0 {
            let belongs = at(r.pos, self.way, -9.0, 0.0);
            let near = self.tow.copies().filter_map(state).all(|t| distance(t.pos, belongs) < 6.0);
            if near || !self.tow.copies().filter_map(state).any(|t| nearby(self.here(), t.pos, belongs)) {
                self.trailer.0 += u32::from(near);
                self.trailer.1 += 1;
            }
        }
        self.nowhere.retain(|e, _| state(*e).is_some_and(|t| !t.pos[0].is_finite()));
        for (_, e) in self.fleet.copies().filter(|c| state(c.1).is_some_and(|t| !t.pos[0].is_finite())) {
            // For as long as another car goes along right there, it can't be put there.
            let due = self.fleet.cars.values().find(|s| s.wheels.entity == Some(e)).map(|s| s.due(now));
            if due.is_some_and(|d| pretend::with(|w| w.all.iter().any(|(o, t)| *o != e && t.car && distance(t.pos, d) < 7.0))) {
                self.nowhere.insert(e, now);
            }
            let since = *self.nowhere.entry(e).or_insert(now);
            if now - since > 20_000.0 {
                self.lost += 1;
                if self.lost == 1 && std::env::var_os("ODD").is_some() {
                    let s = self.fleet.cars.values().find(|s| s.wheels.entity == Some(e)).expect("a copy");
                    let due = s.due(now);
                    pretend::with(|w| w.all.iter().filter(|(o, t)| **o != e && t.car && distance(t.pos, due) < 7.0).for_each(|(o, t)| println!("BESIDE {o:?} {:.1} m off, born {:?}, vel {:?}, driver {:?}", distance(t.pos, due), t.born, t.vel, t.seats[0])));
                    println!("CROWDED {} {} still {} collided {} joined {} exact {}", places::crowded(e, &[state(e).unwrap().pos, due], 2.0), places::crowded(e, &[due], 6.0), game::still(e), game::collided(e), ground::joined(e), EXACT.load(Relaxed));
                    println!("LOST {now:.0} id {} heard {:.0} ago, since {:.0}, pos {:?} vel {:?}, driver {:?} seen {} making {} busy {} in copy {} loose {} silent {} apart {} held {:?} settled {:?} paint {} rests {} dead {} thing {:?}",
                        s.car.id, now - s.heard, now - s.since, s.due(now), s.car.vel, s.driver, s.seen, s.making.is_some(), s.wheels.busy(), self.in_copy.map(|c| c.0) == Some(e), crate::damage::loose(e), now < self.silent, self.apart,
                        ready(e), now - s.wheels.made_at, crate::paint::busy(e), s.rests.is_some(), s.pilot.dead(), state(e).map(|t| (t.hit > now, t.seats[0], t.held, t.hollow, t.asleep, t.on)));
                }
            }
        }
    }
}

impl Drive {
    fn pull(&mut self, model: u64, r: &Ride, lorry: Option<Entity>, ahead: [f32; 3], drives: Entity) {
        if self.now >= self.silent && self.now - self.towed >= 100.0 && model == pretend::LORRY {
            self.towed = self.now;
            let trailer = Car { id: 1, model: pretend::TRAILER, driver: 0, pos: at(r.pos, self.way, -9.0, 0.0), rot: r.rot, vel: r.vel };
            let p: Vec<u8> = [ground::TAG].into_iter().chain(crate::state::Message::Traffic(Traffic { time: self.now as u32, cars: vec![trailer] }).encode()).collect();
            assert!(self.tow.hear(self.now, &p));
        }
        self.tow.run(self.now, self.me, ahead, Some(drives), lorry.as_slice(), false, u32::MAX, self.apart, &mut self.fleet, &mut [(0, &mut self.friend)], &HashSet::new(), &mut self.bin);
    }
}

#[test]
fn a_friend_drives_every_kind_there_is_for_a_minute_each_with_crashes_and_a_stalling_line() {
    use pretend::*;
    let _game = start();
    let was = EXACT.load(Relaxed);
    const KINDS: [u64; 9] = [BIKE, BICYCLE, QUAD, BOAT, JETSKI, ROWING, LORRY, TRAIN, 20];
    for exact in [0, 1] {
        EXACT.store(exact, Relaxed);
        let mut g = Drive::new(31 + u64::from(exact));
        (g.rides, g.ride_ms) = (KINDS.to_vec(), 30_000.0);
        let own = add(Thing { car: true, model: TRAIN, pos: [20.0, 40.0, 0.0], ..Thing::default() });
        let mut seen: HashMap<u64, u32> = HashMap::new();
        let end = g.now + 30_000.0 * KINDS.len() as f64;
        while g.now < end {
            if g.street.iter().all(|c| c.model != TRAIN) {
                g.another(false);
                g.street.last_mut().expect("just added").model = TRAIN;
            }
            g.frame();
            for t in g.friend.entity().into_iter().chain(g.tow.copies()).filter_map(state) {
                *seen.entry(t.model).or_default() += 1;
            }
        }
        for k in KINDS {
            assert_eq!(seen.get(&k).is_some_and(|n| *n > 700), k != TRAIN, "kind {k}: {seen:?}");
        }
        let odd = with(|w| w.odd.clone());
        assert!(odd.is_empty(), "exact {exact}: {odd:#?}");
        assert_eq!(state(own).map(|t| t.pos), Some([20.0, 40.0, 0.0]));
        println!("exact {exact}: {} hits, the trailer in its place in {:?} frames, seen {seen:?}", g.hits, g.trailer);
        assert!(g.hits > 10 && seen.get(&TRAILER).is_some_and(|n| *n > 200), "{} hits, seen {seen:?}", g.hits);
        assert!(g.trailer.1 < 100 || g.trailer.0 * 2 > g.trailer.1, "{:?}", g.trailer);
        with(|w| { let me = w.me; w.all.retain(|e, _| *e == me); w.order.retain(|e| *e == me); w.calls.clear() });
    }
    EXACT.store(was, Relaxed);
}

fn drive(seed: u64, frames: u32) -> Drive {
    let mut g = Drive::new(seed);
    (0..60).for_each(|_| g.another(true));
    (0..frames).for_each(|_| g.frame());
    g
}

#[test]
fn two_people_drive_about_for_minutes_and_nothing_is_done_that_crashed_the_game() {
    let _game = pretend::start();
    let began = std::time::Instant::now();
    let was = EXACT.load(Relaxed);
    // DRIVES=300 DRIVES_FROM=1000 for many at once, each some of them.
    let said = |what: &str, usual: u64| std::env::var(what).ok().and_then(|n| n.parse().ok()).unwrap_or(usual);
    let from = said("DRIVES_FROM", 1);
    let mut told = 0;
    for seed in from..from + said("DRIVES", 2) {
        EXACT.store(seed as u32 % 2, Relaxed);
        let (placed, took) = (PLACED.load(Relaxed), ADOPTED.load(Relaxed));
        let mut g = drive(seed, 5000);
        let cars = pretend::with(|w| w.calls.get("SET_ENTITY_COORDS_NO_OFFSET").copied().unwrap_or(0));
        let made = pretend::with(|w| w.calls.get("made").copied().unwrap_or(0));
        println!("seed {seed}: {} hits, {} too early, {made} made, {cars} put somewhere, {} by the exact way, {} taken over, {} in the bin, {} told of drivers hurt, {} rode along at once", g.hits, g.early, PLACED.load(Relaxed) - placed, ADOPTED.load(Relaxed) - took, g.bin.len(), g.told, g.seen);
        let odd = pretend::with(|w| w.odd.clone());
        assert!(odd.is_empty(), "seed {seed}: {odd:#?}");
        assert!(g.hits > 4 && cars > 50 && made > 60, "nothing happened");
        told += g.told;
        assert_eq!(g.lost, 0, "a car that was nowhere is put right again");
        g.fleet.stop();
        g.riders.stop(None);
        for _ in 0..3000 {
            step(16.0);
            g.now += 16.0;
            // Nobody steers them any more, and they roll out as they would: who sits in one is only taken away once it stands.
            pretend::with(|w| w.all.values_mut().filter(|t| t.car).for_each(|t| t.vel = t.vel.map(|v| v * 0.99)));
            g.fleet.run(g.now, g.me, g.here(), None, &[], true, 0, &HashSet::new(), &mut g.bin, None);
            g.riders.run(g.now, g.me, [&g.fleet, &Fleet::default()], &|_| None, true, &mut g.bin);
            g.friend.tidy(g.now, g.me, None, true, &mut g.bin);
            g.bin.empty(g.now);
        }
        assert!(g.fleet.count().0 <= 1);
        let odd = pretend::with(|w| w.odd.clone());
        assert!(odd.is_empty(), "seed {seed}, after the end: {odd:#?}");
        let left = pretend::with(|w| w.all.values().filter(|t| t.born.is_some()).count());
        if left > 3 && std::env::var_os("ODD").is_some() {
            let there: Vec<(Entity, Thing)> = pretend::with(|w| w.all.iter().filter(|(_, t)| t.born.is_some()).map(|(e, t)| (*e, t.clone())).collect());
            for (e, t) in there {
                println!("LEFT {e:?} car {} dead {} pos {:?} vel {:?} seats {:?} (made here {:?}) limp {} hollow {} unseen {}: {}", t.car, t.dead, t.pos, t.vel, t.seats[0],
                    state(t.seats[0]).map(|s| s.born.is_some()), t.limp, t.hollow, t.unseen, g.bin.tells(e));
            }
        }
        assert!(left <= 3, "{left} left over");
        pretend::with(|w| { let me = w.me; w.all.retain(|e, _| *e == me); w.order.retain(|e| *e == me); w.calls.clear() });
    }
    EXACT.store(was, Relaxed);
    assert!(told > 5, "no driver was hurt");
    println!("took {:?}", began.elapsed());
}

/// How many of a hundred moving cars within 60 m have somebody at the wheel, and how many of those heard of within
/// 100 m are there, for somebody who drives at `speed` along a street with `cars` around.
fn driven_and_there(speed: f32, cars: usize, long: bool) -> [f32; 2] {
    let _game = pretend::start();
    let (mut driven, mut there) = ([0u32; 2], [0u32; 2]);
    for seed in 1..=if long { 4 } else { 1 } {
        let mut g = Drive::new(seed);
        (g.quiet, g.speed, g.wants) = (true, speed, speed);
        (0..cars).for_each(|_| g.another(true));
        for n in 0..if long { 4000 } else { 1500 } {
            while g.street.len() < cars { g.another(false); }
            g.frame();
            if n < 500 || n % 10 != 0 { continue }
            let here = g.here();
            for s in g.fleet.cars.values() {
                let far = distance(s.car.pos, here);
                there[1] += u32::from(far < 100.0);
                there[0] += u32::from(far < 100.0 && s.wheels.entity.is_some());
                if far < 60.0 && s.car.driver != 0 && s.wheels.entity.is_some() {
                    driven[1] += 1;
                    driven[0] += u32::from(s.driver.is_some() && s.seen);
                }
            }
        }
        g.fleet.stop();
        pretend::with(|w| { let me = w.me; w.all.retain(|e, _| *e == me); w.order.retain(|e| *e == me) });
    }
    [driven, there].map(|[n, all]| n as f32 * 100.0 / all.max(1) as f32)
}

#[test]
fn cars_near_the_player_have_somebody_at_the_wheel() {
    // DRIVES=1 for longer, and more of them.
    let long = std::env::var_os("DRIVES").is_some();
    for (speed, cars) in [(12.0, 30), (40.0, 30), (25.0, 60), (25.0, 30), (40.0, 60)].into_iter().take(if long { 5 } else { 2 }) {
        let [driven, there] = driven_and_there(speed, cars, long);
        println!("{speed:.0} m/s, {cars} cars: {driven:.0}% driven, {there:.0}% there");
        assert!(driven > 60.0 && there > 80.0, "{speed:.0} m/s, {cars} cars: {driven:.0}% driven, {there:.0}% there");
    }
}

/// A friend's lorry with its trailer comes into being close ahead of somebody who drives along behind it.
#[test]
fn a_trailer_close_ahead_of_a_fast_player_is_there_soon_and_isnt_driven_into() {
    let _game = pretend::start();
    for speed in [8.0, 15.0, 25.0, 42.0, 60.0] {
        let mut g = Drive::new(7);
        (g.quiet, g.speed, g.wants) = (true, speed, speed);
        (g.rides, g.ride_ms) = (vec![pretend::LORRY], 1e9);
        let began = g.now;
        while g.now - began < 6000.0 && g.tow.copies().count() == 0 { g.frame() }
        let took = g.now - began;
        (0..200).for_each(|_| g.frame());
        let belongs = at(g.here(), g.way, 21.0, 3.5);
        let off = g.tow.copies().filter_map(state).map(|t| distance(t.pos, belongs)).fold(f32::NAN, f32::max);
        println!("{speed:.0} m/s: there after {took:.0} ms, then {off:.1} m off, {} hit, {} of them new", g.hits, g.early);
        assert!(took < 2500.0, "{speed} m/s: {took:.0} ms");
        assert!(off < 6.0, "{speed} m/s: {off} m off");
        assert_eq!((g.hits, g.early), (0, 0), "{speed} m/s");
        (g.fleet.stop(), g.tow.stop());
        pretend::with(|w| { let me = w.me; w.all.retain(|e, _| *e == me); w.order.retain(|e| *e == me) });
    }
}

#[test]
fn a_street_heard_of_late_isnt_made_under_the_players_wheels() {
    let _game = pretend::start();
    let (mut early, mut made) = (0, 0);
    for seed in 1..=6 {
        let mut g = Drive::new(seed);
        g.quiet = true;
        for n in 0..1500 {
            if n % 100 == 0 {
                g.fleet.stop();
                g.street.clear();
                (0..5).for_each(|i| g.another_at(12.0 + 9.0 * i as f32, [0.0, 0.5, 8.6][i % 3], 0.0));
            }
            g.frame();
        }
        early += g.early;
        made = pretend::with(|w| w.calls.get("made").copied().unwrap_or(0));
        g.fleet.stop();
        pretend::with(|w| { let me = w.me; w.all.retain(|e, _| *e == me); w.order.retain(|e| *e == me) });
    }
    println!("{made} made, {early} driven into too early");
    assert!(made > 50, "{made}");
    assert!(early <= 2, "{early} of {made}");
}
