use super::*;
use crate::game::pretend::{self, Thing};

const RIFLE: u32 = 0x5DD5_E66D;

fn rider(car: u16, seat: u8) -> Rider {
    Rider { car, seat, dead: false, out: false, model: 1007, weapon: RIFLE, at: At::You, shots: 3 }
}

#[test]
fn who_rides_along_survives_the_trip_and_other_versions_pass_over_it() {
    let all = vec![rider(7, 0), Rider { dead: true, weapon: 0, at: At::Nobody, ..rider(65535, 2) }, Rider { out: true, at: At::Another(5), shots: 255, ..rider(1, 1) }];
    let sit = Told::Sit { time: 123_456, all };
    let harm = Told::Harm(2, Hits(vec![Hit { id: 9, lost: 300, dead: true }]));
    for t in [sit.clone(), harm.clone(), Told::Sit { time: 0, all: vec![] }] {
        let b = t.encode();
        assert_eq!(Told::decode(&b), Some(t));
        assert!(Hits::decode(&b).is_none() && crate::people::Crowd::decode(&b).is_none() && guns::Told::decode(&b).is_none() && crate::drivers::Told::decode(&b).is_none());
        assert_eq!(Told::decode(&[&b[..], &[1]].concat()), None);
    }
    assert!(Told::is_news(&sit.encode()) && !Told::is_news(&harm.encode()) && !Told::is_news(&[TAG, KIND]));
    let many = Told::Sit { time: 1, all: vec![rider(7, 0); 40] }.encode();
    assert!(matches!(Told::decode(&many), Some(Told::Sit { all, .. }) if all.len() == MOST) && many.len() < 150, "{}", many.len());
    let one = Told::Sit { time: 1, all: vec![rider(7, 0)] }.encode();
    // No car, a seat that isn't one, a mark nobody knows, no model, aimed at nobody there is.
    for (at, to) in [(HEAD, 0), (HEAD + 2, 3), (HEAD + 2, 0x40), (HEAD + 15, 200), (2, 9)] {
        let mut bad = one.clone();
        bad[at] = to;
        assert_eq!(Told::decode(&bad), None, "{at}");
    }
    assert_eq!(Told::decode(&Told::Sit { time: 1, all: vec![Rider { model: 0, ..rider(7, 0) }] }.encode()), None);
    assert_eq!(Told::decode(&Told::Harm(3, Hits(vec![Hit { id: 9, lost: 3, dead: false }])).encode()), None);
}

/// Whatever another game sends, it is passed over or read, and nothing else happens.
#[test]
fn nothing_that_is_sent_about_riders_can_stop_this_game() {
    let mut n = 0x9E37_79B9_u32;
    let mut dice = |most: usize| {
        n ^= n << 13;
        n ^= n >> 17;
        n ^= n << 5;
        n as usize % most
    };
    let whole = [Told::Sit { time: 5, all: vec![rider(7, 1); 5] }.encode(), Told::Harm(1, Hits(vec![Hit { id: 9, lost: 30, dead: true }; 4])).encode()];
    let mut read = 0;
    for i in 0..100_000 {
        let mut b = whole[i % 2].clone();
        for _ in 0..dice(5) {
            let at = dice(b.len());
            b[at] = dice(256) as u8;
        }
        b.truncate(dice(b.len() + 40));
        read += u32::from(Told::decode(&b).is_some());
    }
    assert!(read > 100, "{read}");
}

/// The host's street on one side of the pretend game, the friend's copies of it 500 m on.
struct Two {
    now: f64,
    time: u32,
    host: Entity,
    /// The host's car, and who sits where in it: at the wheel, beside, behind.
    car: Entity,
    who: [Entity; 4],
    teller: Teller,
    fleet: Fleet,
    cops: Fleet,
    riders: Riders,
    bin: Bin,
    /// The car is told of, and the line works.
    told: bool,
    line: bool,
    /// The switch on each side: the host's game tells of riders, the friend's reads what it is told.
    tells: bool,
    hears: bool,
    none: HashSet<Entity>,
    /// The model of the driver, and the next ones of who rides along. Others in each test: only so many of one are made in a while.
    model: u64,
    said: Vec<Told>,
    me: Entity,
}
const ASIDE: f32 = 500.0;

impl Two {
    fn new() -> Two {
        static MODELS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1000);
        let first = MODELS.fetch_add(10, Relaxed);
        let me = pretend::with(|w| w.me);
        let at = |x: f32| Thing { pos: [x, 40.0, 0.0], hp: 200, most: 200, ..Thing::default() };
        pretend::with(|w| w.all.get_mut(&me).unwrap().pos = [ASIDE, 30.0, 0.0]);
        let host = pretend::add(at(10.0));
        let who = [first, first + 1, first + 1, first + 2].map(|model| pretend::add(Thing { model, ..at(0.0) }));
        let mut seats = [Entity::default(); 16];
        seats[..4].copy_from_slice(&who);
        let car = pretend::add(Thing { car: true, model: 5, seats, ..at(0.0) });
        // Beside the driver somebody armed who fights the host. Behind, one who has nothing to do with it.
        pretend::with(|w| {
            let t = w.all.get_mut(&who[1]).unwrap();
            (t.weapon, t.foe, t.has) = (RIFLE, host, vec![RIFLE]);
            // One of the story's, unarmed.
            w.all.get_mut(&who[3]).unwrap().story = true;
        });
        Two { now: 0.0, time: 0, host, car, who, teller: Teller::default(), fleet: Fleet::default(), cops: Fleet::of_police(), riders: Riders::default(), bin: Bin::default(), told: true, line: true, tells: true, hears: true,
            none: HashSet::new(), said: Vec::new(), model: first, me }
    }

    fn go(&mut self, ms: f64) {
        for _ in 0..(ms / 33.0).ceil() as u32 {
            pretend::step(33.0);
            game::new_frame();
            game::FRAME.fetch_add(1, Relaxed);
            self.now = pretend::time().unwrap().1;
            self.time += 33;
            let (now, car, host) = (self.now, self.car, self.host);
            let friends = [Listener { id: 2, at: [20.0, 40.0, 0.0], beside: true }];
            let not: Vec<Entity> = self.riders.made().collect();
            let seen = if self.tells { self.teller.look(now, 0, [(7u16, car)].into_iter().filter(|_| self.told), &friends, &[(0, host)], &not) } else { Vec::new() };
            if self.tells {
                self.teller.settle(now, host, |id| (id == 7).then_some(car), &not, |_| None);
            }
            if self.line && self.told && game::alive(car) {
                let pos = game::position(car);
                let driver = game::in_seat(car, DRIVER).map_or(0, |_| self.model);
                self.fleet.hear(Traffic { time: self.time, cars: vec![Car { id: 7, model: 5, driver, pos: [pos[0] + ASIDE, pos[1], pos[2]], ..Car::default() }] }, now);
            }
            for (id, t) in seen {
                assert_eq!(id, 2);
                self.said.push(t.clone());
                if self.line && self.hears && let Some(Told::Sit { time, all }) = Told::decode(&t.encode()) {
                    self.riders.hear(0, time, &all, now);
                }
            }
            self.fleet.run(now, self.me, [ASIDE, 30.0, 0.0], None, &[], false, u32::MAX, &self.none, &mut self.bin, None);
            self.riders.run(now, self.me, [&self.fleet, &self.cops], &|_| None, false, &mut self.bin);
            for (to, t) in self.riders.hits(now) {
                assert_eq!(to, 0);
                if self.line && self.tells && let Some(Told::Harm(seat, h)) = Told::decode(&t.encode()) {
                    self.teller.hit(2, seat, &h, now);
                }
            }
            (0..3).for_each(|_| self.bin.empty(now));
            pretend::with(|w| w.all.values_mut().filter(|t| !t.car && t.born.is_some() && t.most == 0).for_each(|t| (t.hp, t.most) = (200, 200)));
        }
    }

    fn copy(&self) -> Option<Entity> {
        self.fleet.cars.get(&7).and_then(|s| s.wheels.entity)
    }
    /// Who sits beside the driver of the copy, and behind them.
    fn there(&self) -> [Option<Entity>; 3] {
        self.copy().map_or([None; 3], |c| [0, 1, 2].map(|s| game::in_seat(c, s)))
    }
}

fn thing(e: Entity) -> Thing {
    pretend::with(|w| w.all[&e].clone())
}
fn change(e: Entity, f: impl FnOnce(&mut Thing)) {
    pretend::with(|w| f(w.all.get_mut(&e).unwrap()));
}
fn odd() -> Vec<String> {
    pretend::with(|w| w.odd.keys().cloned().collect())
}
/// Everybody and everything the mod made and has not given back.
fn made() -> usize {
    pretend::with(|w| w.all.values().filter(|t| t.born.is_some()).count())
}

#[test]
fn whoever_rides_along_armed_or_in_the_story_is_seen_in_their_seat() {
    let _game = pretend::start();
    let mut g = Two::new();
    g.go(6000.0);
    let [beside, behind, other] = g.there();
    let (a, b) = (beside.expect("the shooter"), other.expect("the one of the story"));
    assert_eq!((thing(a).model, thing(b).model, behind), (g.model + 1, g.model + 2, None), "whoever just rides along isn't worth a character");
    assert!(!thing(a).unseen && !thing(b).unseen && game::in_seat(g.copy().unwrap(), DRIVER).is_some());
    assert!(matches!(g.said.last(), Some(Told::Sit { all, .. }) if all.len() == 2 && all.iter().any(|r| r.at == At::Me && r.weapon == RIFLE)));
    assert_eq!((g.riders.made().count(), odd()), (2, vec![]));
    // It costs little while nothing happens: one look at three seats every fifth of a second, on this side.
    let before = pretend::often("GET_PED_IN_VEHICLE_SEAT");
    g.go(1000.0);
    println!("{} questions about seats in a second", pretend::often("GET_PED_IN_VEHICLE_SEAT") - before);
}

#[test]
fn a_rider_shot_by_the_friend_dies_for_both_and_one_who_dies_there_dies_here() {
    let _game = pretend::start();
    let mut g = Two::new();
    g.go(6000.0);
    let [a, _, b] = g.there().map(|e| e.unwrap_or_default());
    // Hurt here, then killed here.
    change(a, |t| t.hp = 150);
    g.go(2500.0);
    assert_eq!((thing(g.who[1]).hp, thing(g.who[1]).dead), (150, false));
    change(a, |t| (t.hp, t.dead) = (0, true));
    g.go(2500.0);
    assert!(thing(g.who[1]).dead && !thing(g.who[0]).dead && !thing(g.who[3]).dead);
    assert_eq!(g.there()[0], Some(a), "the body stays where it is, and nobody new sits down");
    // The other one dies over there.
    change(g.who[3], |t| (t.hp, t.dead) = (0, true));
    g.go(3000.0);
    assert!(thing(b).dead && odd().is_empty(), "{:?}", odd());
    assert_eq!(g.riders.made().count(), 2);
}

#[test]
fn a_kill_gets_through_a_gap_in_the_line() {
    let _game = pretend::start();
    let mut g = Two::new();
    g.go(6000.0);
    let a = g.there()[0].unwrap();
    change(a, |t| (t.hp, t.dead) = (0, true));
    g.go(100.0);
    g.line = false;
    g.go(1200.0);
    g.line = true;
    g.go(4000.0);
    assert!(thing(g.who[1]).dead);
}

#[test]
fn whoever_gets_out_is_no_longer_seen_in_the_car() {
    let _game = pretend::start();
    let mut g = Two::new();
    g.go(6000.0);
    let a = g.there()[0].unwrap();
    change(g.car, |t| t.seats[1] = Entity::default());
    g.go(1200.0);
    assert!(!game::alive(a) && g.there()[0].is_none() && g.there()[2].is_some());
    // And in again.
    let who = g.who[1];
    change(g.car, |t| t.seats[1] = who);
    g.go(4000.0);
    assert!(g.there()[0].is_some() && odd().is_empty(), "{:?}", odd());
}

#[test]
fn nobody_stays_behind_whatever_becomes_of_the_car_or_of_the_line() {
    let _game = pretend::start();
    for how in 0..5 {
        let mut g = Two::new();
        g.go(6000.0);
        assert_eq!(g.riders.made().count(), 2, "{how}");
        match how {
            0 => pretend::remove(g.car),
            1 => g.told = false,
            2 => g.line = false,
            3 => (g.told, _) = (false, (g.fleet.stop(), g.riders.stop(None))),
            // The game takes the copy away. It comes again, with everybody in it.
            _ => {
                pretend::remove(g.copy().unwrap());
                g.go(9000.0);
                assert!(g.there()[0].is_some() && g.there()[2].is_some(), "{:?}", g.there());
                g.told = false;
            }
        }
        g.go(12_000.0);
        assert_eq!((g.riders.made().count(), made()), (0, 0), "{how}");
        assert!(odd().is_empty(), "{how}: {:?}", odd());
        pretend::with(|w| { let me = w.me; w.all.retain(|e, _| *e == me); w.order.retain(|e| *e == me) });
    }
}

#[test]
fn a_car_let_go_into_the_street_takes_its_riders_along() {
    let _game = pretend::start();
    let mut g = Two::new();
    g.go(6000.0);
    let (car, a) = (g.copy().unwrap(), g.there()[0].unwrap());
    // It is this game's own from now on.
    g.fleet.cars.remove(&7);
    change(car, |t| t.born = None);
    g.told = false;
    g.go(3000.0);
    assert!(game::alive(a) && game::in_seat(car, 0) == Some(a) && !thing(a).unseen && thing(a).born.is_none() && g.riders.made().count() == 0);
    assert!(odd().is_empty(), "{:?}", odd());
}

#[test]
fn a_seat_somebody_else_took_isnt_fought_over() {
    let _game = pretend::start();
    let mut g = Two::new();
    g.go(6000.0);
    let (car, me) = (g.copy().unwrap(), g.me);
    // The player pulls the one beside the driver out and sits there.
    change(car, |t| t.seats[1] = me);
    g.go(9000.0);
    assert_eq!(game::in_seat(car, 0), Some(me));
    assert!(g.riders.made().count() == 1 && odd().is_empty(), "{:?}", odd());
}

#[test]
fn nobody_sits_down_beside_a_player_who_is_getting_in() {
    let _game = pretend::start();
    let mut g = Two::new();
    while g.copy().is_none() {
        g.go(33.0);
    }
    let car = g.copy().unwrap();
    for _ in 0..200 {
        *IN_USE.lock().unwrap() = Some((car, std::time::Instant::now()));
        g.go(33.0);
        assert!(g.there().iter().all(Option::is_none));
    }
    *IN_USE.lock().unwrap() = None;
    g.go(12_000.0);
    assert!(g.there()[0].is_some() && g.there()[2].is_some() && odd().is_empty(), "{:?}", odd());
}

/// Everything of a test that went before, out of the pretend game.
fn clear() {
    pretend::with(|w| { let me = w.me; w.all.retain(|e, _| *e == me); w.order.retain(|e| *e == me) });
}
/// Who of the host's car sits on which of its seats beside and behind the driver.
fn seat(g: &Two, seat: usize, who: Entity) {
    change(g.car, |t| t.seats.iter_mut().filter(|s| **s == who).for_each(|s| *s = Entity::default()));
    change(g.car, |t| t.seats[seat + 1] = who);
}

#[test]
fn a_rider_who_moves_to_another_seat_is_seen_there_and_nowhere_else() {
    let _game = pretend::start();
    let mut g = Two::new();
    g.go(6000.0);
    let before = made();
    // The armed one moves behind; the one nobody is told of takes the seat beside the driver.
    let (armed, other) = (g.who[1], g.who[2]);
    seat(&g, 1, armed);
    seat(&g, 0, other);
    let mut most = 0;
    for _ in 0..200 {
        g.go(33.0);
        most = most.max(g.riders.made().count());
    }
    let [beside, behind, last] = g.there();
    assert_eq!((beside, behind.map(|e| thing(e).model), last.map(|e| thing(e).model)), (None, Some(g.model + 1), Some(g.model + 2)));
    assert!(most <= 3 && g.riders.made().count() == 2 && made() == before, "{most} {before} {}", made());
    assert!(odd().is_empty(), "{:?}", odd());
}

#[test]
fn two_riders_who_trade_seats_are_seen_in_the_new_ones() {
    let _game = pretend::start();
    let mut g = Two::new();
    g.go(6000.0);
    let before = made();
    let (armed, story) = (g.who[1], g.who[3]);
    seat(&g, 2, armed);
    seat(&g, 0, story);
    g.go(8000.0);
    let [beside, _, last] = g.there();
    assert_eq!((beside.map(|e| thing(e).model), last.map(|e| thing(e).model)), (Some(g.model + 2), Some(g.model + 1)));
    assert!(g.riders.made().count() == 2 && made() == before && odd().is_empty(), "{before} {} {:?}", made(), odd());
}

/// The friend kills whom they see beside the driver just as, in the host's game, that one moves behind and somebody
/// else sits down there. What was done is done to whoever sits on the seat by then.
#[test]
#[ignore = "shows a bug: the harm goes by seat, so whoever took the seat dies in place of the one who was shot"]
fn whoever_sits_down_where_a_shot_rider_sat_isnt_harmed_for_it() {
    let _game = pretend::start();
    let mut g = Two::new();
    g.go(6000.0);
    let a = g.there()[0].unwrap();
    change(a, |t| (t.hp, t.dead) = (0, true));
    let (armed, other) = (g.who[1], g.who[2]);
    seat(&g, 1, armed);
    seat(&g, 0, other);
    g.go(3000.0);
    assert!(!thing(other).dead, "somebody who was never shot at died");
}

#[test]
// Passed three times running on Linux, but failed once in the parallel pass on GitHub: after the switch was flipped every 0.7 s,
// the rider beside the driver wasn't shown again within 9 s. Probably the pretend game's limit on models made per second of wall
// clock under load; worth running in a loop under load before it counts.
#[ignore = "failed once on a busy machine: the rider beside the driver not back within 9 s after the switch flipped"]
fn the_switch_turned_off_and_on_again_on_either_side_leaves_nobody_behind() {
    let _game = pretend::start();
    for how in 0..4 {
        let mut g = Two::new();
        g.go(6000.0);
        let before = made();
        assert_eq!(g.riders.made().count(), 2, "{how}");
        match how {
            // Off in the friend's game, then in the host's, then in both.
            0 => g.hears = false,
            1 => g.tells = false,
            2 => (g.hears, g.tells) = (false, false),
            // Off and on again and again, on one side and the other.
            _ => {
                for i in 0..14 {
                    if i % 2 == 0 { g.hears = !g.hears } else { g.tells = !g.tells }
                    g.go(700.0);
                    assert!(g.riders.made().count() <= 2 && odd().is_empty(), "{how} {i}: {:?}", odd());
                }
            }
        }
        g.go(3000.0);
        if how < 3 {
            assert_eq!(g.riders.made().count(), 0, "{how}: nobody stays while nothing is told or read");
        }
        (g.hears, g.tells) = (true, true);
        g.go(9000.0);
        assert!(g.there()[0].is_some() && g.there()[2].is_some() && g.riders.made().count() == 2, "{how}: {:?}", g.there());
        assert!(made() == before && odd().is_empty(), "{how}: {before} {} {:?}", made(), odd());
        assert!(!thing(g.who[1]).dead && !thing(g.who[3]).dead, "{how}");
        clear();
    }
}

#[test]
fn a_host_who_leaves_at_any_moment_leaves_nobody_behind() {
    let _game = pretend::start();
    for step in 0..40 {
        let mut g = Two::new();
        g.go(f64::from(step) * 133.0);
        g.told = false;
        g.fleet.stop();
        g.riders.stop(None);
        g.teller = Teller::default();
        g.go(12_000.0);
        assert_eq!((g.riders.made().count(), made()), (0, 0), "{step}");
        assert!(odd().is_empty(), "{step}: {:?}", odd());
        clear();
    }
}

/// A friend's line breaks and comes back as the game it was: each kind of `new_player`, at any moment.
#[test]
fn a_new_line_at_any_moment_leaves_nobody_behind() {
    let _game = pretend::start();
    for step in 0..24 {
        let mut g = Two::new();
        g.go(4000.0 + f64::from(step) * 97.0);
        g.riders.new_player(0, step % 2 == 0);
        g.teller.new_player(2);
        g.go(8000.0);
        assert!(g.riders.made().count() == 2 && odd().is_empty(), "{step}: {:?}", odd());
        g.told = false;
        g.go(12_000.0);
        assert_eq!((g.riders.made().count(), made()), (0, 0), "{step}");
        clear();
    }
}

/// The host gets into the car, so the friend's game hands the copy of it over to what carries the host's character
/// there (FriendCar::claim, through Fleet::take). The host's game goes on telling of who sits in it, as a car the host
/// uses is still shared. The fleet hears of the car again, but makes no copy while the ride has it.
#[test]
#[ignore = "shows a bug: while a player's ride has the copy its riders are left as they are, and one who gets out in the host's game is let go here as this game's own and stays in the car"]
fn a_car_the_host_gets_into_keeps_no_rider_that_isnt_there() {
    let _game = pretend::start();
    let mut g = Two::new();
    g.go(6000.0);
    let a = g.there()[0].unwrap();
    let car = g.fleet.take(7, &mut g.bin).expect("the copy");
    g.go(2000.0);
    assert!(g.riders.made().any(|e| e == a) && g.fleet.cars.get(&7).is_some_and(|s| s.wheels.entity.is_none()));
    // In the host's game the armed one gets out.
    seat(&g, 5, g.who[1]);
    change(g.car, |t| t.seats[6] = Entity::default());
    g.go(4000.0);
    assert!(game::in_seat(car, 0) != Some(a), "the one who got out still sits beside the host here, now nobody's: {:?}", thing(a).born);
}

/// The friend kills one while the switch is off in the host's game for a few seconds: the kill is told again until the
/// switch is on once more.
#[test]
fn a_kill_while_the_host_has_the_switch_off_counts_once_it_is_on() {
    let _game = pretend::start();
    let mut g = Two::new();
    g.go(6000.0);
    let a = g.there()[0].unwrap();
    g.tells = false;
    change(a, |t| (t.hp, t.dead) = (0, true));
    g.go(3000.0);
    assert!(!thing(g.who[1]).dead);
    g.tells = true;
    g.go(8000.0);
    assert!(thing(g.who[1]).dead && !thing(g.who[0]).dead && !thing(g.who[2]).dead && odd().is_empty(), "{:?}", odd());
}
