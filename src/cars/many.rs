use super::*;
use crate::game::pretend::{self, Thing};
use crate::state::Message;

struct Dice(u32);
impl Dice {
    fn of(&mut self, from: f32, to: f32) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        from + (to - from) * ((self.0 >> 8) as f32 / 16_777_216.0)
    }
}
fn now() -> f64 {
    pretend::time().unwrap().1
}

fn streets(places: &[[f32; 3]], each: usize) {
    let d = &mut Dice(11);
    for p in places {
        for i in 0..each {
            let v = if i % 3 == 0 { [d.of(-12.0, 12.0), d.of(-12.0, 12.0), 0.0] } else { [0.0; 3] };
            pretend::add(Thing { car: true, model: 5, pos: [p[0] + d.of(-120.0, 120.0), p[1] + d.of(-120.0, 120.0), 0.0], vel: v, ..Thing::default() });
        }
    }
}

fn five() -> Vec<Listener> {
    [[200.0, 0.0], [-200.0, 0.0], [0.0, 200.0], [0.0, -200.0], [190.0, 20.0]].iter().enumerate().map(|(i, p)| Listener { id: i as Id + 1, at: [p[0], p[1], 0.0], beside: true }).collect()
}

fn told(s: &mut Sender, friends: &[Listener], looks: usize) -> Vec<HashSet<u16>> {
    let mut all = vec![HashSet::new(); friends.len()];
    for _ in 0..looks {
        pretend::step(100.0);
        for (i, (id, t)) in s.look(now(), [0.0; 3], friends, &[], &[]).into_iter().enumerate() {
            assert_eq!(id, friends[i].id);
            assert!(t.len() <= 2, "two packets each time");
            all[i].extend(t.iter().flat_map(|t| &t.cars).map(|c| c.id));
        }
    }
    all
}

#[test]
fn each_of_five_friends_has_as_full_a_street_as_one_alone() {
    let _game = pretend::start();
    let friends = five();
    streets(&friends.iter().map(|f| f.at).collect::<Vec<_>>(), 60);
    let alone: Vec<usize> = friends.iter().map(|f| told(&mut Sender::default(), &[*f], 8)[0].len()).collect();
    let mut s = Sender::default();
    let all = told(&mut s, &friends, 8);
    for (i, ids) in all.iter().enumerate() {
        assert!(ids.len() + 4 >= alone[i] && ids.len() > 60, "friend {}: {} of {}", i + 1, ids.len(), alone[i]);
    }
    let numbers: HashSet<u16> = s.ids.values().map(|k| k.id).collect();
    assert_eq!(numbers.len(), s.ids.len());
    assert!(all[0].intersection(&all[4]).count() > 40);
    let stands = |s: &Sender| -> HashSet<u16> { s.ids.values().filter(|k| k.sent & 1 << 4 != 0 && distance(k.vel, [0.0; 3]) < 0.1).map(|k| k.id).collect() };
    let before = stands(&s);
    let mut moved = friends.clone();
    for round in 0..20 {
        moved[0].at[0] = 200.0 + if round % 2 == 0 { 2.0 } else { -2.0 };
        told(&mut s, &moved, 1);
        assert!(stands(&s).symmetric_difference(&before).count() <= 6, "round {round}");
    }
}

#[test]
fn a_friend_apart_is_told_only_of_the_hosts_side_and_one_far_away_of_nothing() {
    let _game = pretend::start();
    streets(&[[0.0; 3], [200.0, 0.0, 0.0], [400.0, 0.0, 0.0]], 40);
    let friends = [Listener { id: 1, at: [200.0, 0.0, 0.0], beside: true }, Listener { id: 2, at: [400.0, 0.0, 0.0], beside: false }, Listener { id: 3, at: [2000.0, 0.0, 0.0], beside: false }];
    let mut s = Sender::default();
    for _ in 0..10 {
        pretend::step(100.0);
        let all = s.look(now(), [0.0; 3], &friends, &[], &[]);
        assert_eq!(all.iter().map(|t| t.0).collect::<Vec<_>>(), [1, 2], "nothing for the third, not even that there is nothing");
        for c in all.iter().flat_map(|t| &t.1).flat_map(|t| &t.cars) {
            assert!(c.pos[0] < 300.0 + SIDE_GIVE, "{:?}", c.pos);
        }
        assert!(all[1].1.iter().map(|t| t.cars.len()).sum::<usize>() > 20);
    }
}

#[test]
fn the_streets_of_two_games_stand_side_by_side() {
    let _game = pretend::start();
    let (me, none) = (pretend::with(|w| w.me), HashSet::new());
    let (mut f, mut bin) = (Fleet::default(), Bin::default());
    let far = |from: Id| u16::from(from) << 13;
    let one = |id: u16, x: f32| Car { id, model: 5, pos: [x, 40.0, 0.0], ..Car::default() };
    let mut sides = Sides::default();
    let mut go = |f: &mut Fleet, bin: &mut Bin, ms: f64, from: &[Id]| for _ in 0..(ms / 50.0) as u32 {
        pretend::step(50.0);
        let t = now();
        sides.look(1, [0.0; 3], [(0, [-50.0, 0.0, 0.0]), (2, [300.0, 0.0, 0.0])], Some(true));
        if from.contains(&0) { f.hear_from(0, Traffic { time: 5_000_000 + t as u32, cars: vec![one(9, -30.0), one(10, -45.0)] }, t); }
        if from.contains(&2) { f.hear_from(2, Traffic { time: t as u32, cars: vec![one(far(2) | 9, 100.0)] }, t); }
        if from.contains(&2) { f.hear_from(2, Traffic { time: t as u32 + 1, cars: vec![one(9, 60.0)] }, t); }
        f.run(t, me, [0.0; 3], None, &[], false, u32::MAX, &none, bin, sides.apart().then_some(&sides));
        bin.empty(t);
    };
    go(&mut f, &mut bin, 8000.0, &[0, 2]);
    let at = |f: &Fleet, id: u16| f.cars.get(&id).and_then(|s| s.wheels.entity).map(|e| game::position(e)[0]);
    assert_eq!([9, 10, far(2) | 9].map(|id| at(&f, id).map(|x| x.round())), [Some(-30.0), Some(-45.0), Some(100.0)]);
    go(&mut f, &mut bin, 5000.0, &[0]);
    assert!(f.active_from(0, now()) && !f.active_from(2, now()) && f.cars.len() == 2, "only those of the silent one are gone");
    go(&mut f, &mut bin, 5000.0, &[0, 2]);
    f.stop_from(0);
    assert!(f.active(now()) && !f.active_from(0, now()));
}

#[test]
fn a_games_own_cars_make_room_on_the_other_side_alone() {
    let _game = pretend::start();
    let driven = |x: f32| {
        let who = pretend::add(Thing { pos: [x, 0.0, 0.0], ..Thing::default() });
        let mut t = Thing { car: true, model: 5, pos: [x, 0.0, 0.0], vel: [0.0, 8.0, 0.0], ..Thing::default() };
        t.seats[0] = who;
        pretend::add(t)
    };
    let cars = [30.0, 200.0, 460.0, -460.0].map(driven);
    let (mut own, mut f, mut sides) = (Own::default(), Fleet::default(), Sides::default());
    for i in 0..1500u32 {
        pretend::step(16.0);
        game::new_frame();
        sides.look(0, [0.0; 3], [(1, [180.0, 0.0, 0.0]), (2, [480.0, 0.0, 0.0]), (3, [-480.0, 0.0, 0.0])], None);
        f.hear_from(2, Traffic { time: i * 16 + 1, cars: Vec::new() }, now());
        own.run(now(), &sides, &f, |_| false);
        for (e, x) in cars.iter().zip([30.0, 200.0, 460.0, -460.0]) {
            pretend::with(|w| if let Some(t) = w.all.get_mut(e) { t.pos = [x, 0.0, 0.0] });
        }
        game::held_calls();
    }
    assert_eq!(cars.map(|e| own.away().contains(&e) || !game::alive(e)), [false, false, true, false]);
}

#[test]
fn five_friends_cost_the_host_little_more_than_one() {
    let mut cost = Vec::new();
    for n in [1, 5] {
        let _game = pretend::start();
        let friends = &five()[..n];
        streets(&five().iter().map(|f| f.at).collect::<Vec<_>>(), 60);
        let mut s = Sender::default();
        told(&mut s, friends, 5);
        let (mut asked, mut bytes, mut took) = (0, 0, 0.0);
        for _ in 0..50 {
            pretend::step(100.0);
            pretend::asked();
            let began = std::time::Instant::now();
            let all = s.look(now(), [0.0; 3], friends, &[], &[]);
            took += began.elapsed().as_secs_f64() * 1000.0;
            asked += pretend::asked();
            bytes += all.into_iter().flat_map(|t| t.1).map(|t| Message::Traffic(t).encode().len()).sum::<usize>();
        }
        println!("{n} friends: {} questions a look, {:.2} ms in this slow build, {:.1} KB/s in all", asked / 50, took / 50.0, bytes as f64 / 5000.0);
        cost.push((asked / 50, bytes));
    }
    assert!(cost[1].0 < cost[0].0 * 5 / 2, "{cost:?}");
    assert!(cost[1].1 < cost[0].1 * 6, "{cost:?}");
}

#[test]
fn a_number_never_means_a_car_of_the_street_and_one_of_the_police() {
    let _game = pretend::start();
    streets(&[[0.0; 3]], 40);
    let friend = [Listener { id: 1, at: [5.0, 0.0, 0.0], beside: true }];
    let (mut street, mut police) = (Sender::default(), Sender::default().police());
    for _ in 0..5 {
        pretend::step(100.0);
        game::new_frame();
        for s in [&mut street, &mut police] { s.look(now(), [0.0; 3], &friend, &[], &[]); }
    }
    let of = |s: &Sender| s.ids.values().map(|k| k.id).collect::<HashSet<u16>>();
    assert!(of(&street).len() > 20 && of(&police).len() > 20 && of(&street).is_disjoint(&of(&police)));
    assert!(of(&street).iter().all(|n| !sides::of_police(*n)) && of(&police).iter().all(|n| sides::of_police(*n)));
    // Known by the number it was told under last, also while a friend sits in it and it isn't told.
    let (e, _) = street.shown().map(|(n, e)| (e, n)).next().unwrap();
    assert_eq!(street.number_of(&police, e), street.id_of(e));
    police.ids.get_mut(&e).unwrap().told = now() + 1.0;
    assert_eq!(street.number_of(&police, e), police.id_of(e));
}

#[test]
fn a_car_driven_far_from_its_game_stays_where_it_is_left() {
    [false, true].into_iter().for_each(driven_far);
}
/// `had`: somebody drove it there, and was pulled out of it.
fn driven_far(had: bool) {
    let _game = pretend::start();
    let (me, none) = (pretend::with(|w| w.me), HashSet::new());
    let (mut f, mut bin) = (Fleet::default(), Bin::default());
    let mut time = 0;
    let mut go = |f: &mut Fleet, bin: &mut Bin, ms: f64, told: bool, mine: Option<Entity>| for _ in 0..(ms / 50.0) as u32 {
        pretend::step(50.0);
        game::new_frame();
        game::FRAME.fetch_add(1, Relaxed);
        let t = now();
        time += 50;
        if told {
            let one = |id: u16, x: f32| Car { id, model: 5, driver: if had { 1000 } else { 0 }, pos: [x, 40.0, 0.0], ..Car::default() };
            f.hear(Traffic { time, cars: vec![one(7, 0.0), one(8, 30.0)] }, t);
        }
        f.run(t, me, [0.0; 3], mine, &[], false, u32::MAX, &none, bin, None);
        bin.empty(t);
    };
    go(&mut f, &mut bin, 6000.0, true, None);
    let [car, other] = [7, 8].map(|id| f.cars[&id].wheels.entity.unwrap());
    let old = f.cars[&7].driver;
    assert_eq!((old.is_some(), old.is_some_and(|d| game::in_seat(car, DRIVER) == Some(d))), (had, had));
    pretend::with(|w| w.all.get_mut(&car).unwrap().seats[0] = me);
    go(&mut f, &mut bin, 1000.0, true, Some(car));
    pretend::with(|w| w.all.get_mut(&car).unwrap().pos = [600.0, 40.0, 0.0]);
    go(&mut f, &mut bin, 10_000.0, false, Some(car));
    assert!(f.has(car) && !f.has(other) && !game::alive(other), "the one nobody drove goes with its game");
    game::get_out(me, car);
    go(&mut f, &mut bin, 3000.0, false, None);
    assert!(f.has(car), "not while they may still be climbing out");
    // That goes by the real clock.
    *IN_USE.lock().unwrap() = None;
    go(&mut f, &mut bin, 3000.0, false, None);
    assert!(!f.has(car) && game::alive(car) && bin.is_empty(), "driver {had}");
    assert_eq!((game::position(car)[0], game::in_seat(car, DRIVER)), (600.0, None));
    assert!(old.is_none_or(|d| !game::alive(d)), "whoever was pulled out of it goes");
    assert_eq!(pretend::with(|w| w.all.values().filter(|t| t.born.is_some()).count()), 0, "the car is the game's again, and nobody else is left");
}

/// A car of this game's own street is shown as theirs, as it goes where theirs does. Then theirs is gone.
#[test]
fn a_car_taken_over_from_the_street_goes_back_to_it_at_once() {
    let _game = pretend::start();
    let (me, none) = (pretend::with(|w| w.me), HashSet::new());
    for (driver, stops) in [(true, false), (true, true), (false, false)] {
        let (mut f, mut bin) = (Fleet::default(), Bin::default());
        let who = pretend::add(Thing { model: 1000, hp: 200, most: 200, ..Thing::default() });
        let seat = if driver { who } else { Entity::default() };
        let car = pretend::add(Thing { car: true, model: 5, pos: [30.0, 41.0, 0.0], vel: [8.0, 0.0, 0.0], seats: std::array::from_fn(|i| if i == 0 { seat } else { Entity::default() }), ..Thing::default() });
        let mut time = 0;
        let mut go = |f: &mut Fleet, bin: &mut Bin, ms: f64, told: Option<f32>| for _ in 0..(ms / 50.0) as u32 {
            pretend::step(50.0);
            game::new_frame();
            game::FRAME.fetch_add(1, Relaxed);
            let t = now();
            time += 50;
            if let Some(speed) = told {
                f.hear(Traffic { time, cars: vec![Car { id: 7, model: 5, driver: 1000, pos: [30.0 + time as f32 * speed / 1000.0, 40.0, 0.0], vel: [speed, 0.0, 0.0], ..Car::default() }] }, t);
            }
            f.run(t, me, [0.0; 3], None, &[], false, u32::MAX, &none, bin, None);
            bin.empty(t);
        };
        go(&mut f, &mut bin, 2000.0, Some(8.0));
        assert_eq!(f.cars[&7].wheels.entity, Some(car), "taken over, not made beside it");
        if stops { go(&mut f, &mut bin, 1000.0, Some(0.0)) }
        let wander = pretend::often("TASK_VEHICLE_DRIVE_WANDER");
        go(&mut f, &mut bin, FORGET_MS + 1500.0, None);
        assert!(!f.has(car) && game::alive(car) && bin.is_empty(), "driver {driver}, stops {stops}: {} in the bin", bin.len());
        if driver {
            assert!(game::alive(who) && game::in_seat(car, DRIVER) == Some(who) && pretend::often("TASK_VEHICLE_DRIVE_WANDER") == wander + 1, "drives on");
        }
        pretend::with(|w| { w.all.retain(|e, _| *e == me); w.order.retain(|e| *e == me) });
    }
}

#[test]
fn what_was_dealt_counts_from_nothing_after_a_new_line_and_only_with_that_player() {
    let _game = pretend::start();
    let mut f = Fleet::default();
    let of = |id: Id, n: u16| u16::from(id) << 13 | n;
    f.hear_from(0, Traffic { time: 10, cars: vec![Car { id: of(0, 5), model: 5, ..Car::default() }] }, 1000.0);
    f.hear_from(1, Traffic { time: 10, cars: vec![Car { id: of(1, 5), model: 5, ..Car::default() }] }, 1000.0);
    for (from, id) in [(0, of(0, 5)), (1, of(1, 5))] {
        f.dealt.insert(id, (120, 1000.0));
        f.dealt.insert(id + 1, (80, 1000.0));
        f.cars.get_mut(&id).unwrap().pilot = crate::drivers::Copy::after(120);
        f.harm.add(from, crate::people::Hit { id, lost: 120, dead: false });
    }
    f.new_player(1, false);
    assert_eq!((f.dealt.contains_key(&of(0, 6)), f.dealt.contains_key(&of(1, 6)), f.dealt.len()), (true, false, 2));
    assert_eq!([of(0, 5), of(1, 5)].map(|id| f.cars[&id].pilot.lost()), [120, 0]);
    let told: Vec<_> = f.harm.due(2000.0).into_iter().map(|h| h.0).collect();
    assert_eq!(told, [0]);
}
