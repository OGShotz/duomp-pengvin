use super::*;
use crate::game::pretend::{self, BOAT, BUS, HELI, Thing};

const FRAME: f64 = 16.0;

struct Lot {
    all: Vec<(Id, FriendCar, Entity)>,
    rides: Vec<Option<Ride>>,
    seated: Vec<Seated>,
    fleet: Fleet,
    bin: Bin,
    now: f64,
}

impl Lot {
    fn new(n: usize) -> Lot {
        EXACT.store(1, Relaxed);
        let one = |i| (i as Id + 1, FriendCar::default(), pretend::add(Thing { pos: [500.0, 0.0, 0.0], ..Thing::default() }));
        Lot { all: (0..n).map(one).collect(), rides: vec![None; n], seated: vec![Seated::Own; n], fleet: Fleet::default(), bin: Bin::default(), now: 0.0 }
    }

    fn frame(&mut self) {
        pretend::step(FRAME);
        game::new_frame();
        let me = pretend::with(|w| w.me);
        self.now = pretend::time().unwrap().1;
        for i in 0..self.all.len() {
            let (before, rest) = self.all.split_at_mut(i);
            let ((who, own, figure), after) = rest.split_first_mut().unwrap();
            let Some(r) = self.rides[i].clone() else {
                if let Some((c, _)) = game::ride(*figure) {
                    game::get_out(*figure, c);
                }
                own.alone();
                own.hand_back(self.now, &mut self.fleet);
                own.tidy(self.now, me, None, false, &mut self.bin);
                continue;
            };
            let others = before.iter_mut().chain(after).map(|o| (o.0, &mut o.1));
            self.seated[i] = one_car(self.now, *who, &r, own, others, None);
            let seat = match self.seated[i] {
                Seated::Own => {
                    let real = if r.id != 0 && sides::owner_of(r.id).is_none() { self.fleet.take(r.id, &mut self.bin).map(|e| (e, true)) } else { None };
                    own.run(self.now, me, None, &r, real, &self.bin)
                }
                Seated::With(e) => Some((e, i32::from(r.seat))),
                Seated::Wait => None,
            };
            own.tidy(self.now, me, None, false, &mut self.bin);
            if let Some((c, n)) = game::ride(*figure) && seat != Some((c, n)) {
                game::get_out(*figure, c);
            } else if let Some((c, n)) = seat.filter(|s| game::in_seat(s.0, s.1).is_none()) {
                game::sit(*figure, c, n);
            }
        }
        place_wanted();
        game::held_calls();
        self.bin.empty(self.now);
    }

    fn run(&mut self, ms: f64) {
        (0..(ms / FRAME) as u32).for_each(|_| self.frame());
    }

    fn cars(&self) -> Vec<Entity> {
        pretend::with(|w| w.all.iter().filter(|t| t.1.car).map(|t| *t.0).collect())
    }
    fn who_sits(&self, e: Entity) -> Vec<Id> {
        let mut all: Vec<Id> = self.all.iter().filter(|a| game::ride(a.2).is_some_and(|r| r.0 == e)).map(|a| a.0).collect();
        all.sort_unstable();
        all
    }
}

fn ride(model: u64, x: f32, seat: i8, id: u16) -> Option<Ride> {
    Some(Ride { model, pos: [x, 20.0, 0.0], rot: [0.0; 3], vel: [0.0; 3], seat, yours: false, id })
}
fn odd() -> Vec<String> {
    pretend::with(|w| w.odd.keys().cloned().collect())
}

#[test]
fn everyone_sits_in_one_car_and_it_is_made_once() {
    for (model, n) in [(5, 4), (BUS, 5), (BOAT, 4), (HELI, 4)] {
        for driver in [0, n - 1] {
            let _game = pretend::start();
            let mut l = Lot::new(n);
            let seat = |i: usize| if i == driver { -1 } else if i < driver { i as i8 } else { i as i8 - 1 };
            for i in 0..n {
                l.rides[i] = ride(model, 20.0, seat(i), if i == driver { 0 } else { sides::rides_with(driver as Id + 1) });
            }
            l.run(12_000.0);
            let cars = l.cars();
            assert_eq!(cars.len(), 1, "{model} driven by {driver}: {:?}", l.seated);
            assert_eq!(l.who_sits(cars[0]), (1..=n as Id).collect::<Vec<_>>(), "{model} driven by {driver}");
            assert!(l.all[driver].1.entity() == Some(cars[0]) && l.all.iter().filter(|a| a.1.entity().is_some()).count() == 1);
            assert!((0..n).all(|i| i == driver || l.all[driver].1.ridden_by_others(l.now, cars[0])));
            assert!(odd().is_empty(), "{model}: {:?}", odd());
        }
    }
}

#[test]
fn whoever_takes_the_wheel_has_the_car_and_nobody_falls_out() {
    let _game = pretend::start();
    let mut l = Lot::new(3);
    let with = |id| sides::rides_with(id);
    l.rides = vec![ride(5, 20.0, -1, 0), ride(5, 20.0, 0, with(1)), ride(5, 20.0, 1, with(1))];
    l.run(10_000.0);
    let car = l.cars()[0];
    l.rides[0] = None;
    l.run(20_000.0);
    assert_eq!((l.cars(), l.who_sits(car)), (vec![car], vec![2, 3]));
    l.rides[1] = ride(5, 20.0, -1, with(1));
    l.run(3000.0);
    assert!(l.all[1].1.entity() == Some(car) && l.all[0].1.entity().is_none());
    for i in 0..600 {
        let r = l.rides[1].as_mut().unwrap();
        (r.vel, r.pos[1]) = ([0.0, 10.0, 0.0], 20.0 + i as f32 * 0.16);
        let (at, v) = (r.pos, r.vel);
        let p = l.rides[2].as_mut().unwrap();
        (p.pos, p.vel) = ([at[0] + 1.0, at[1] - 1.5, at[2]], v);
        l.frame();
    }
    let at = game::position(car);
    assert!(distance(at, l.rides[1].as_ref().unwrap().pos) < 2.0, "{at:?}");
    assert_eq!((l.cars(), l.who_sits(car)), (vec![car], vec![2, 3]));
    l.rides[0] = Some(Ride { seat: 2, id: 0, ..l.rides[1].clone().unwrap() });
    l.rides[1].as_mut().unwrap().vel = [0.0; 3];
    l.rides[2].as_mut().unwrap().vel = [0.0; 3];
    l.run(3000.0);
    assert_eq!((l.cars(), l.who_sits(car)), (vec![car], vec![1, 2, 3]));
    assert!(odd().is_empty(), "{:?}", odd());
}

#[test]
fn getting_in_and_out_at_random_never_doubles_a_car() {
    let seeds: Vec<u32> = std::env::var("DUOMP_SEEDS").ok().and_then(|n| n.parse().ok()).map_or(vec![7, 8, 9], |n: u32| (0..n).collect());
    seeds.into_iter().for_each(in_and_out);
}

fn in_and_out(seed: u32) {
    let _game = pretend::start();
    let mut l = Lot::new(5);
    let mut dice = seed;
    let mut next = |n: u32| { dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (dice >> 16) % n };
    let mut sits: Vec<Option<(usize, i8)>> = vec![None; 5];
    for round in 0..60 {
        let who = next(5) as usize;
        sits[who] = if sits[who].is_some() { None } else {
            let car = next(3) as usize;
            (-1..3).find(|s| !sits.contains(&Some((car, *s)))).map(|s| (car, s))
        };
        for i in 0..5 {
            l.rides[i] = sits[i].and_then(|(car, seat)| ride(5, 20.0 + car as f32 * 25.0, seat, if car == i { 0 } else { sides::rides_with(car as Id + 1) }));
        }
        l.run(6500.0);
        for car in 0..3 {
            let should: Vec<Id> = (0..5).filter(|i| sits[*i].is_some_and(|s| s.0 == car)).map(|i| i as Id + 1).collect();
            let near: Vec<Entity> = l.cars().into_iter().filter(|e| (game::position(*e)[0] - (20.0 + car as f32 * 25.0)).abs() < 5.0).collect();
            assert!(near.len() <= 1, "seed {seed} round {round}: {near:?} for car {car}, {sits:?}");
            assert!(should.is_empty() || near.first().is_some_and(|e| l.who_sits(*e) == should), "seed {seed} round {round}, car {car}: {should:?} {:?} {:?} {sits:?}", near.first().map(|e| l.who_sits(*e)), l.seated);
        }
    }
    assert!(odd().is_empty(), "{:?}", odd());
    l.rides.iter_mut().for_each(|r| *r = None);
    l.run(500.0);
    let me = pretend::with(|w| w.me);
    for _ in 0..800 {
        l.frame();
        l.all.iter_mut().for_each(|a| a.1.tidy(l.now, me, None, true, &mut l.bin));
    }
    assert!(l.cars().is_empty(), "seed {seed}: {:?} stay for good", l.cars());
}

#[test]
fn a_street_car_two_got_into_is_one_and_the_streets_again_afterwards() {
    let _game = pretend::start();
    let mut l = Lot::new(2);
    let car = |t: u32| Traffic { time: t, cars: vec![Car { id: 7, model: 5, pos: [20.0, 20.0, 0.0], ..Car::default() }] };
    let none = HashSet::new();
    let me = pretend::with(|w| w.me);
    let street = |l: &mut Lot, told: bool, ms: f64| for _ in 0..(ms / FRAME) as u32 {
        if told {
            l.fleet.hear(car(l.now as u32 + 1), l.now);
        }
        l.frame();
        l.fleet.run(l.now, me, [0.0; 3], None, &[l.all[0].1.held(), l.all[1].1.held()], false, u32::MAX, &none, &mut l.bin, None);
    };
    street(&mut l, true, 6000.0);
    assert_eq!(l.cars().len(), 1);
    let e = l.cars()[0];
    l.rides = vec![ride(5, 20.0, -1, 7), ride(5, 20.0, 0, 7)];
    street(&mut l, false, 6000.0);
    assert_eq!((l.cars(), l.who_sits(e)), (vec![e], vec![1, 2]));
    l.rides[0] = None;
    street(&mut l, false, 6000.0);
    assert_eq!((l.cars(), l.who_sits(e)), (vec![e], vec![2]));
    l.rides[1] = None;
    street(&mut l, true, 6000.0);
    assert_eq!((l.cars(), l.fleet.id_of(e)), (vec![e], 7));
    assert!(odd().is_empty(), "{:?}", odd());
}

#[test]
fn a_car_goes_to_who_still_sits_in_it_when_its_player_leaves_the_game() {
    let _game = pretend::start();
    let mut l = Lot::new(2);
    l.rides = vec![ride(5, 20.0, -1, 0), ride(5, 20.0, 0, sides::rides_with(1))];
    l.run(10_000.0);
    let car = l.cars()[0];
    let (_, mut gone, _) = l.all.remove(0);
    (l.rides.remove(0), l.seated.remove(0));
    gone.pass_on(l.now, 2, &mut l.all[0].1);
    gone.tidy(l.now, pretend::with(|w| w.me), None, true, &mut l.bin);
    assert!(l.all[0].1.knows(car));
    l.run(3000.0);
    l.rides[0].as_mut().unwrap().id = 0;
    l.run(10_000.0);
    assert_eq!((l.cars(), l.who_sits(car)), (vec![car], vec![2]));
}

#[test]
fn a_passenger_whose_drivers_car_never_comes_gets_one_after_a_while() {
    let _game = pretend::start();
    let mut l = Lot::new(1);
    l.rides[0] = ride(5, 20.0, 0, sides::rides_with(4));
    l.run(2000.0);
    assert!(l.seated[0] == Seated::Wait && l.cars().is_empty());
    l.run(12_000.0);
    assert_eq!((l.seated[0], l.cars().len()), (Seated::Own, 1));
}

#[test]
fn another_car_of_the_same_kind_is_another_car() {
    let _game = pretend::start();
    let mut l = Lot::new(1);
    l.rides[0] = ride(5, 20.0, -1, 0);
    l.run(6000.0);
    let first = l.cars()[0];
    let stood = game::position(first);
    l.rides[0] = None;
    l.run(3000.0);
    l.rides[0] = ride(5, 20.0, -1, 0);
    l.run(3000.0);
    assert_eq!((l.cars(), l.who_sits(first)), (vec![first], vec![1]), "the same one again");
    l.rides[0] = None;
    l.run(3000.0);
    l.rides[0] = ride(5, 90.0, -1, 0);
    l.run(6000.0);
    assert_eq!((l.cars().len(), l.who_sits(first)), (2, vec![]));
    assert!(distance(game::position(first), stood) < 1.0, "the first was dragged along");
    let second = l.all[0].1.entity().unwrap();
    assert!(second != first && distance(game::position(second), l.rides[0].as_ref().unwrap().pos) < 1.0);
    // Driving away in it isn't getting into another one.
    for i in 0..400 {
        let r = l.rides[0].as_mut().unwrap();
        (r.vel, r.pos[1]) = ([0.0, 20.0, 0.0], 20.0 + i as f32 * 0.32);
        l.frame();
    }
    assert_eq!((l.cars().len(), l.who_sits(second)), (2, vec![1]));
    assert!(odd().is_empty(), "{:?}", odd());
}

#[test]
fn a_passengers_word_holds_no_car_that_is_driven_here() {
    let _game = pretend::start();
    let me = pretend::with(|w| w.me);
    let car = pretend::add(Thing { car: true, model: 5, pos: [20.0, 20.0, 0.0], vel: [0.0, 10.0, 0.0], ..Thing::default() });
    let driver = pretend::add(Thing { pos: [20.0, 20.0, 0.0], ..Thing::default() });
    game::sit(driver, car, DRIVER);
    game::sit(me, car, 0);
    let (mut friends, bin) = (FriendCar::default(), Bin::default());
    let mut told = |who_drives: bool| {
        pretend::with(|w| w.calls.clear());
        for _ in 0..60 {
            pretend::step(FRAME);
            game::new_frame();
            let r = Ride { pos: [20.0, 12.0, 0.0], ..ride(5, 20.0, 1, 7).unwrap() };
            assert!(friends.run(pretend::time().unwrap().1, me, Some((car, 0)), &r, Some((car, false)), &bin) == Some((car, 1)), "{who_drives}");
            place_wanted();
        }
        pretend::often("SET_ENTITY_VELOCITY") + pretend::often("SET_ENTITY_COORDS_NO_OFFSET")
    };
    assert_eq!(told(true), 0, "it goes by itself");
    game::get_out(driver, car);
    assert!(told(false) > 0, "with nobody at the wheel it is where they say");
}
