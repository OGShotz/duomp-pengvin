use crate::people::{Crowd, Hits};
use crate::state::{Message, Traffic};

pub const TAG: u8 = 14;
const ON_FOOT: u8 = 0;
const CARS: u8 = 1;
const AIRCRAFT: u8 = 2;
pub(crate) const HITS: u8 = 3;
const USED: u8 = 4;

pub enum Police {
    OnFoot(Crowd),
    Cars(Traffic),
    Aircraft(Traffic),
    Hits(Hits),
    Used(Traffic),
}

impl Police {
    pub fn encode(&self) -> Vec<u8> {
        let (kind, inner) = match self {
            Police::OnFoot(c) => (ON_FOOT, c.encode()),
            Police::Cars(t) => (CARS, Message::Traffic(t.clone()).encode()),
            Police::Aircraft(t) => (AIRCRAFT, Message::Traffic(t.clone()).encode()),
            Police::Hits(h) => (HITS, h.encode()),
            Police::Used(t) => (USED, Message::Traffic(t.clone()).encode()),
        };
        [TAG, kind].into_iter().chain(inner).collect()
    }

    pub fn decode(b: &[u8]) -> Option<Police> {
        match b.get(..2)? {
            [TAG, ON_FOOT] => Crowd::decode(&b[2..]).map(Police::OnFoot),
            [TAG, HITS] => Hits::decode(&b[2..]).map(Police::Hits),
            [TAG, kind @ (CARS | AIRCRAFT | USED)] => match Message::decode(&b[2..])? {
                Message::Traffic(t) => Some(match kind {
                    &CARS => Police::Cars(t),
                    &AIRCRAFT => Police::Aircraft(t),
                    _ => Police::Used(t),
                }),
                Message::Player(_) => None,
            },
            _ => None,
        }
    }
}

const ACCOMPLICE_MS: f64 = 1500.0;
const TOGETHER_MS: f64 = 10_000.0;
pub const TOGETHER_M: f32 = 40.0;

#[derive(Default)]
pub struct Wanted {
    since: Option<f64>,
    pub made: u32,
    last: [u8; 2],
    rose: [Option<f64>; 2],
}

impl Wanted {
    pub fn died(&mut self) {
        (self.since, self.rose) = (None, [None; 2]);
    }

    pub fn accomplice(&mut self, now: f64, mine: u8, theirs: u8, same_car: bool) -> Option<u8> {
        if !same_car || theirs <= mine {
            self.since = None;
            return None;
        }
        let since = *self.since.get_or_insert(now);
        if now - since < ACCOMPLICE_MS {
            return None;
        }
        self.since = None;
        self.made += 1;
        Some(theirs)
    }

    pub fn together(&mut self, now: f64, mine: u8, theirs: u8, near: bool) -> Option<u8> {
        for (i, n) in [mine, theirs].into_iter().enumerate() {
            if n > self.last[i] && near {
                self.rose[i] = Some(now);
            }
            if n == 0 {
                self.rose[i] = None;
            }
            self.last[i] = n;
        }
        let [Some(a), Some(b)] = self.rose else { return None };
        if (a - b).abs() > TOGETHER_MS {
            return None;
        }
        self.rose = [None; 2];
        (theirs > mine).then(|| {
            self.made += 1;
            theirs
        })
    }
}

const GRACE_MS: f64 = 1500.0;
const AGAIN_MS: f64 = 1000.0;
const ECHO_MS: f64 = 3000.0;
const MOST: u8 = 6;
const OLD_MOST: u8 = 5;

pub fn within(theirs: u8, mine: u8, most: u8) -> u8 {
    theirs.min(most.max(mine))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stars {
    Raise(u8),
    Lower(u8),
}

/// One count of stars for both. The host's counts: the friend's follow it up and down. The friend's own
/// go up at the host too. The two games have separate police, so each still loses them by itself: when
/// the host does, both are rid of them. The idea, the grace and the order of things are menyoo's (coop.rs).
#[derive(Default)]
pub struct Shared {
    last: [u8; 2],
    rose: Option<f64>,
    order: Option<(f64, Stars)>,
    had: Vec<(f64, u8)>,
    owed: Option<(f64, u8)>,
    died: bool,
    old: Option<u8>,
}

impl Shared {
    pub fn died(&mut self) {
        (self.died, self.owed, self.rose, self.order) = (true, None, None, None);
    }

    pub fn step(&mut self, now: f64, hosting: bool, mine: u8, theirs: u8, most: u8) -> Option<Stars> {
        let (mine, theirs) = (mine.min(MOST), theirs.min(MOST));
        let was = std::mem::replace(&mut self.last, [mine, theirs]);
        if std::mem::take(&mut self.died) {
            self.old = Some(theirs);
            return None;
        }
        self.old = self.old.filter(|old| theirs > 0 && theirs <= *old).map(|_| theirs);
        let want = if hosting { self.host(now, mine, theirs, was[1], most) } else { self.friend(now, mine, within(theirs, mine, most), was[0]) }?;
        if self.order.is_some_and(|(at, o)| o == want && now - at < AGAIN_MS) {
            return None;
        }
        self.order = Some((now, want));
        Some(want)
    }

    fn host(&mut self, now: f64, mine: u8, theirs: u8, was: u8, most: u8) -> Option<Stars> {
        self.had.retain(|h| now - h.0 < ECHO_MS);
        if theirs > was && theirs > mine && self.had.iter().all(|h| h.1 < theirs) {
            self.owed = Some((now, theirs));
        }
        self.had.push((now, mine));
        self.owed = self.owed.filter(|o| mine < within(o.1, mine, most) && now - o.0 < ECHO_MS);
        self.owed.map(|o| Stars::Raise(within(o.1, mine, most)))
    }

    fn friend(&mut self, now: f64, mine: u8, theirs: u8, was: u8) -> Option<Stars> {
        let ordered = self.order.filter(|o| now - o.0 < 2.0 * AGAIN_MS).map_or(0, |o| match o.1 {
            Stars::Raise(n) | Stars::Lower(n) => n,
        });
        if mine > was && mine > ordered {
            self.rose = Some(now);
        }
        if self.old.is_some() {
            return None;
        }
        match mine.cmp(&theirs) {
            _ if (mine, theirs) == (MOST, OLD_MOST) => None,
            std::cmp::Ordering::Less => Some(Stars::Raise(theirs)),
            std::cmp::Ordering::Greater if self.rose.is_none_or(|at| now - at >= GRACE_MS) => Some(Stars::Lower(theirs)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Two {
        now: f64,
        delay: f64,
        stars: [u8; 2],
        sides: [Shared; 2],
        orders: [Vec<(f64, Stars)>; 2],
        line: [std::collections::VecDeque<(f64, u8, bool)>; 2],
        heard: [u8; 2],
        given: u32,
        dead: [f64; 2],
        heard_dead: [bool; 2],
        most: [u8; 2],
    }

    impl Two {
        fn new(delay: f64) -> Two {
            Two { now: 0.0, delay, stars: [0; 2], sides: Default::default(), orders: Default::default(), line: Default::default(), heard: [0; 2], given: 0, dead: [0.0; 2], heard_dead: [false; 2], most: [6; 2] }
        }

        fn run(&mut self, ms: f64) {
            let end = self.now + ms;
            while self.now < end {
                self.now += 50.0;
                for me in 0..2 {
                    let now = self.now;
                    for (_, o) in self.orders[me].extract_if(.., |o| o.0 <= now) {
                        self.stars[me] = match o {
                            Stars::Raise(n) => self.stars[me].max(n.min(self.most[me])),
                            Stars::Lower(n) => n,
                        };
                    }
                    let dead = now < self.dead[me];
                    self.line[me].push_back((now + self.delay, self.stars[me], dead));
                    while let Some((_, n, dead)) = self.line[1 - me].pop_front_if(|l| l.0 <= now) {
                        (self.heard[me], self.heard_dead[me]) = (n, dead);
                    }
                    if (now / 50.0) as u32 % 5 != me as u32 {
                        continue;
                    }
                    if dead {
                        self.sides[me].died();
                    }
                    if !dead
                        && !self.heard_dead[me]
                        && let Some(o) = self.sides[me].step(now, me == 0, self.stars[me], self.heard[me], self.most[me])
                    {
                        self.orders[me].push((now + 300.0, o));
                        self.given += 1;
                    }
                }
            }
        }
    }

    #[test]
    fn shared_stars_end_the_same_in_both_games_and_nothing_goes_round_for_ever() {
        for delay in [0.0, 60.0, 150.0, 300.0] {
            let mut t = Two::new(delay);
            t.stars[0] = 2;
            t.run(2000.0);
            assert_eq!(t.stars, [2, 2], "{delay}");
            t.stars[1] = 4;
            t.run(2000.0);
            assert_eq!(t.stars, [4, 4], "{delay}: the friend's rise is the host's too");
            t.stars[0] = 0;
            t.run(3000.0);
            assert_eq!(t.stars, [0, 0], "{delay}");
            t.stars = [3, 3];
            t.run(4000.0);
            t.stars[1] = 0;
            t.run(3000.0);
            assert_eq!(t.stars, [3, 3], "{delay}");
            t.stars[0] = 1;
            t.run(3000.0);
            assert_eq!(t.stars, [1, 1], "{delay}");
            t.stars = [2, 3];
            t.run(4000.0);
            assert_eq!(t.stars, [3, 3], "{delay}");
            let given = t.given;
            t.run(60_000.0);
            assert_eq!((t.stars, t.given), ([3, 3], given), "{delay}: quiet once equal");
        }
    }

    impl Two {
        fn die(&mut self, who: usize) {
            (self.dead[who], self.stars[who]) = (self.now + 5000.0, 0);
        }
    }

    #[test]
    fn after_dying_nobody_gets_the_old_stars_back() {
        for delay in [0.0, 60.0, 300.0] {
            let mut t = Two::new(delay);
            t.stars[0] = 3;
            t.run(3000.0);
            assert_eq!(t.stars, [3, 3], "{delay}");
            t.die(1);
            t.run(30_000.0);
            assert_eq!(t.stars, [3, 0], "{delay}");
            t.stars[0] = 4;
            t.run(3000.0);
            assert_eq!(t.stars, [4, 4], "{delay}");
            t.die(1);
            t.run(8000.0);
            t.stars[0] = 0;
            t.run(3000.0);
            t.stars[0] = 2;
            t.run(3000.0);
            assert_eq!(t.stars, [2, 2], "{delay}");
            t.die(1);
            t.run(8000.0);
            t.stars[1] = 3;
            t.run(4000.0);
            assert_eq!(t.stars, [3, 3], "{delay}");
            t.die(0);
            t.run(10_000.0);
            assert_eq!(t.stars, [0, 0], "{delay}");
            for apart in [0.0, 1000.0, 4900.0] {
                t.stars = [5, 5];
                t.run(4000.0);
                t.die(0);
                t.run(apart);
                t.die(1);
                t.run(15_000.0);
                assert_eq!(t.stars, [0, 0], "{delay} {apart}");
            }
        }
    }

    #[test]
    fn a_friend_who_got_more_while_the_host_was_dead_does_not_raise_the_host() {
        let mut s = Shared::default();
        assert_eq!(s.step(0.0, true, 2, 2, 6), None);
        s.died();
        assert_eq!(s.step(9000.0, true, 0, 4, 6), None);
        assert_eq!(s.step(9250.0, true, 0, 4, 6), None);
        assert_eq!(s.step(9500.0, true, 0, 5, 6), Some(Stars::Raise(5)));
    }

    #[test]
    fn a_game_that_gives_no_stars_for_a_while_after_a_death_does_not_make_the_old_ones_new() {
        for delay in [0.0, 60.0, 300.0] {
            let mut t = Two::new(delay);
            t.stars[0] = 3;
            t.run(3000.0);
            t.die(1);
            t.most[1] = 0;
            t.run(8000.0);
            t.most[1] = 6;
            t.run(10_000.0);
            assert_eq!(t.stars, [3, 0], "{delay}");
            t.stars[0] = 4;
            t.run(3000.0);
            assert_eq!(t.stars, [4, 4], "{delay}");
        }
        let mut s = Shared::default();
        assert_eq!(s.step(0.0, true, 4, 4, 6), None);
        s.died();
        assert!((0..20).all(|i| s.step(9000.0 + f64::from(i) * 250.0, true, 0, 4, if i < 8 { 0 } else { 6 }).is_none()));
    }

    #[test]
    fn six_stars_go_over_and_a_version_with_five_is_left_in_peace() {
        let mut t = Two::new(100.0);
        t.stars[1] = 6;
        t.run(4000.0);
        assert_eq!(t.stars, [6, 6]);
        let mut s = Shared::default();
        assert!((0..100).all(|i| s.step(f64::from(i) * 250.0, false, 6, 5, 6).is_none()));
        assert_eq!(s.step(30_000.0, false, 6, 4, 6), Some(Stars::Lower(4)));
    }

    #[test]
    fn a_story_that_holds_the_stars_low_is_not_asked_over_and_over() {
        for low in 0..2 {
            let mut t = Two::new(100.0);
            t.most[low] = 2;
            t.stars[1 - low] = 5;
            t.run(8000.0);
            let given = t.given;
            t.run(20_000.0);
            assert_eq!(t.given, given, "side {low}: {:?}", t.stars);
        }
        assert_eq!((within(5, 0, 2), within(5, 3, 2), within(1, 3, 2), within(6, 6, 0)), (2, 3, 1, 6));
    }

    #[test]
    fn whatever_happens_to_their_stars_both_end_equal() {
        let mut x = 7u32;
        let mut roll = |n: u32| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 16) % n
        };
        for round in 0..300 {
            let mut t = Two::new(f64::from(roll(300)));
            for _ in 0..12 {
                t.stars[roll(2) as usize] = roll(7) as u8;
                t.run(f64::from(roll(2500)) + 50.0);
            }
            t.run(8000.0);
            let (stars, given) = (t.stars, t.given);
            assert!(stars[0] == stars[1] || stars == [5, 6], "round {round}: {stars:?}");
            t.run(20_000.0);
            assert_eq!(given, t.given, "round {round}: still at it");
        }
    }

    #[test]
    fn sharing_a_car_with_a_wanted_friend_makes_an_accomplice() {
        let mut w = Wanted::default();
        assert_eq!(w.accomplice(0.0, 0, 3, false), None);
        assert_eq!(w.accomplice(100.0, 0, 3, true), None);
        assert_eq!(w.accomplice(1000.0, 0, 3, true), None);
        assert_eq!(w.accomplice(1700.0, 0, 3, true), Some(3));
        assert_eq!(w.accomplice(2000.0, 3, 3, true), None);
        assert_eq!(w.accomplice(3000.0, 0, 2, true), None);
        assert_eq!(w.accomplice(3500.0, 0, 2, false), None);
        assert_eq!(w.accomplice(5200.0, 0, 2, true), None);
        assert_eq!(w.made, 1);
        assert_eq!(w.accomplice(9000.0, 4, 1, true), None);
    }

    #[test]
    fn with_stars_apart_a_death_ends_the_crime_done_together() {
        let mut w = Wanted::default();
        assert_eq!(w.together(0.0, 0, 3, true), None);
        w.died();
        assert_eq!(w.together(3000.0, 1, 3, true), None);
        assert_eq!(w.accomplice(3000.0, 0, 3, true), None);
        w.died();
        assert_eq!(w.accomplice(5000.0, 0, 3, true), None);
    }

    #[test]
    fn wanted_together_side_by_side_is_one_crime() {
        let mut w = Wanted::default();
        assert_eq!(w.together(0.0, 0, 0, true), None);
        assert_eq!(w.together(1000.0, 0, 2, true), None);
        assert_eq!(w.together(4000.0, 1, 2, true), Some(2));
        assert_eq!(w.together(4500.0, 2, 2, true), None);
        let mut w = Wanted::default();
        assert_eq!(w.together(0.0, 0, 3, false), None);
        assert_eq!(w.together(2000.0, 1, 3, false), None);
        let mut w = Wanted::default();
        assert_eq!(w.together(0.0, 0, 3, true), None);
        assert_eq!(w.together(20_000.0, 1, 3, true), None);
        let mut w = Wanted::default();
        assert_eq!(w.together(0.0, 0, 1, true), None);
        assert_eq!(w.together(500.0, 4, 1, true), None);
    }

    #[test]
    fn police_messages_go_both_ways_and_refuse_others() {
        use crate::people::{Act, Someone};
        use crate::state::Car;
        let c = Crowd { time: 7, people: vec![Someone { id: 3, model: 0x5E3E_A502_45DD_7619, pos: [1.0, 2.0, 3.0], vel: [0.0; 2], heading: 0.0, act: Act::Up }] };
        let Some(Police::OnFoot(got)) = Police::decode(&Police::OnFoot(c.clone()).encode()) else { panic!() };
        assert_eq!((got.time, got.people[0].id, got.people[0].model), (7, 3, c.people[0].model));
        let t = Traffic { time: 9, cars: vec![Car { id: 4, model: 77, driver: 5, pos: [10.0, 20.0, 3.0], ..Car::default() }] };
        let Some(Police::Cars(got)) = Police::decode(&Police::Cars(t.clone()).encode()) else { panic!() };
        assert_eq!((got.time, got.cars[0].id, got.cars[0].driver), (9, 4, 5));
        assert!(Police::decode(&c.encode()).is_none() && Police::decode(&[TAG]).is_none() && Police::decode(&[TAG, 9, 1]).is_none());
        let kinds = [Police::Aircraft(t.clone()), Police::Used(t.clone())].map(|p| Police::decode(&p.encode()));
        assert!(matches!(&kinds, [Some(Police::Aircraft(a)), Some(Police::Used(u))] if a.cars.len() == 1 && u.cars[0].id == 4));
        let h = Hits(vec![crate::people::Hit { id: 5, lost: 30, dead: true }]);
        let Some(Police::Hits(got)) = Police::decode(&Police::Hits(h).encode()) else { panic!() };
        assert_eq!((got.0[0].id, got.0[0].lost, got.0[0].dead), (5, 30, true));
    }

    #[test]
    fn six_share_one_count_of_stars_whoever_gets_or_loses_them() {
        for delay in [1usize, 4] {
            let mut stars = [0u8; 6];
            let mut host: [Shared; 5] = Default::default();
            let mut friends: [Shared; 5] = Default::default();
            let mut line = std::collections::VecDeque::from(vec![[0u8; 6]; delay]);
            let (mut orders, mut given): (Vec<(u32, usize, Stars)>, u32) = (Vec::new(), 0);
            let mut run = |stars: &mut [u8; 6], ms: u32, now: &mut u32| for _ in 0..ms / 50 {
                *now += 50;
                for (_, who, o) in orders.extract_if(.., |o| o.0 <= *now) {
                    stars[who] = match o { Stars::Raise(n) => stars[who].max(n), Stars::Lower(n) => n };
                }
                line.push_back(*stars);
                let heard = line.pop_front().unwrap();
                if *now % 250 != 0 { continue }
                for i in 0..5 {
                    let o = host[i].step(f64::from(*now), true, stars[0], heard[i + 1], 6);
                    orders.extend(o.map(|o| (*now + 300, 0, o)));
                    let own = friends[i].step(f64::from(*now), false, stars[i + 1], heard[0], 6);
                    orders.extend(own.map(|o| (*now + 300, i + 1, o)));
                    given += u32::from(o.is_some()) + u32::from(own.is_some());
                }
            };
            let mut now = 0;
            for (who, n) in [(0, 2), (3, 4), (5, 5)] {
                stars[who] = n;
                run(&mut stars, 4000, &mut now);
                assert_eq!(stars, [n; 6], "player {who} got {n}, delay {delay}");
            }
            stars[2] = 0;
            run(&mut stars, 5000, &mut now);
            assert_eq!(stars, [5; 6]);
            stars[0] = 0;
            run(&mut stars, 6000, &mut now);
            assert_eq!(stars, [0; 6], "the host got away: all do");
            (stars[1], stars[4]) = (1, 3);
            run(&mut stars, 6000, &mut now);
            assert_eq!(stars, [3; 6]);
            run(&mut stars, 60_000, &mut now);
            assert!(stars == [3; 6]);
        }
    }
}
