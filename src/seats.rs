use crate::game::DRIVER;
use crate::state::Ride;

const SAME_PLACE: f32 = 2.5;
const SAME_CAR: f32 = 15.0;
const SURE_MS: f64 = 250.0;
const AGAIN_MS: f64 = 800.0;
const AFTER_MS: f64 = 1000.0;

const WISH_MS: f64 = 1500.0;
/// The button held for so long is no tap: then it means the friend's vehicle, whatever else is close by.
const HOLD_MS: f64 = 450.0;

pub struct Wish {
    down: bool,
    at: Option<f64>,
}

impl Default for Wish {
    fn default() -> Self {
        Wish { down: true, at: None }
    }
}

impl Wish {
    pub fn look(&mut self, now: f64, button: Option<[bool; 2]>, free: bool) {
        if let Some([just, down]) = button {
            if just || down && !self.down {
                self.at = Some(now);
            }
            self.down = down;
        }
        self.at = self.at.filter(|t| free && now - t < WISH_MS);
    }

    pub fn key(&mut self, now: f64) {
        self.at = Some(now);
    }

    pub fn held(&self, now: f64) -> bool {
        self.down && self.at.is_some_and(|t| now - t >= HOLD_MS)
    }

    pub fn down(&self) -> bool {
        self.down
    }

    pub fn since(&self) -> Option<f64> {
        self.at
    }

    pub fn done(&mut self) {
        self.at = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Leave,
    Redirect,
}

pub fn way<T: PartialEq>(going: Option<(T, i32)>, theirs: Option<(T, i32)>, boarding: bool) -> Way {
    match (going, theirs) {
        (Some(g), Some(t)) if g.0 == t.0 && (g.1 == t.1 || t.1 == DRIVER && !boarding) => Way::Redirect,
        _ => Way::Leave,
    }
}

pub fn pick(theirs: Option<i32>, free: impl Fn(i32) -> bool) -> Option<i32> {
    let wheel = theirs.filter(|t| *t != DRIVER).map(|_| DRIVER);
    wheel.into_iter().chain(0..8).find(|s| theirs != Some(*s) && free(*s))
}

const WAY_IN: [u8; 2] = [crate::damage::TAG, 9];

pub fn say_way_in(r: &Ride) -> Vec<u8> {
    let mut b = WAY_IN.to_vec();
    b.extend([r.seat as u8, r.yours.into()]);
    b.extend(r.id.to_le_bytes());
    b.extend(r.model.to_le_bytes());
    r.pos.iter().for_each(|v| b.extend(v.to_le_bytes()));
    b
}

pub fn hear_way_in(b: &[u8]) -> Option<Ride> {
    let b: &[u8; 24] = b.strip_prefix(&WAY_IN)?.try_into().ok()?;
    let seat = b[0] as i8;
    let pos = std::array::from_fn(|i| f32::from_le_bytes(b[12 + i * 4..16 + i * 4].try_into().expect("four")));
    let r = Ride { seat, yours: b[1] != 0, id: u16::from_le_bytes([b[2], b[3]]), model: u64::from_le_bytes(b[4..12].try_into().expect("eight")), pos, ..Ride::default() };
    ((-1..8).contains(&seat) && pos.iter().all(|v| v.abs() <= 50_000.0)).then_some(r)
}

pub fn goes_on(host: bool, since: f64, heard: f64) -> bool {
    host && since <= heard
}

pub struct Pair {
    pub same_model: bool,
    pub apart: f32,
    pub named: [bool; 2],
    pub ids: [u16; 2],
    pub elsewhere: bool,
    pub known: bool,
}

pub fn same(p: &Pair) -> bool {
    if !p.same_model || !p.apart.is_finite() {
        return false;
    }
    let numbered = p.ids[0] != 0 && p.ids[1] != 0;
    if p.known {
        return true;
    }
    if p.apart > SAME_CAR {
        return false;
    }
    if p.named[0] || p.named[1] {
        return true;
    }
    if numbered { p.ids[0] == p.ids[1] } else { !p.elsewhere && p.apart < SAME_PLACE }
}

pub fn keeps(host: bool, mine: bool, theirs: bool) -> bool {
    if mine == theirs { host } else { theirs }
}

pub struct Contest<T> {
    seat: Option<(T, i32)>,
    since: Option<f64>,
    last: f64,
    next: f64,
}

impl<T> Default for Contest<T> {
    fn default() -> Self {
        Contest { seat: None, since: None, last: 0.0, next: 0.0 }
    }
}

impl<T: Copy + PartialEq> Contest<T> {
    pub fn step(&mut self, now: f64, both: Option<(T, i32)>, keep: bool) -> bool {
        let Some(seat) = both else {
            self.since = None;
            if now - self.last > AFTER_MS {
                self.seat = None;
            }
            return false;
        };
        if self.seat != both {
            (self.seat, self.since, self.next) = (Some(seat), None, 0.0);
        }
        self.last = now;
        let since = *self.since.get_or_insert(now);
        if keep || now - since < SURE_MS || now < self.next {
            return false;
        }
        self.next = now + AGAIN_MS;
        true
    }

    pub fn wait(&mut self, until: f64) {
        self.next = until;
    }

    pub fn is(&self, seat: (T, i32)) -> bool {
        self.seat == Some(seat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const CAR: u8 = 1;

    #[test]
    fn nobody_goes_for_the_seat_the_friend_has() {
        let (wheel, front, back) = (Some((CAR, DRIVER)), Some((CAR, 0)), Some((CAR, 1)));
        for boarding in [false, true] {
            assert_eq!(way(wheel, wheel, boarding), Way::Redirect);
            assert_eq!(way(front, front, boarding), Way::Redirect);
            assert_eq!(way(wheel, front, boarding), Way::Leave, "nobody drives: go ahead");
            assert_eq!(way(Some((2, DRIVER)), wheel, boarding), Way::Leave, "another car");
            assert_eq!(way(None, wheel, boarding), Way::Leave);
            assert_eq!(way(wheel, None, boarding), Way::Leave);
        }
        assert_eq!(way(back, wheel, false), Way::Redirect);
        assert_eq!(way(front, wheel, true), Way::Leave, "our own order is not stopped");
    }

    #[test]
    fn the_way_in_survives_the_trip_and_bad_ones_are_refused() {
        let r = Ride { model: 7, pos: [1.0, -2.0, 3.5], seat: -1, yours: true, id: 300, ..Ride::default() };
        let b = say_way_in(&r);
        assert_eq!(hear_way_in(&b), Some(r.clone()));
        assert!((0..b.len()).all(|n| hear_way_in(&b[..n]).is_none()));
        assert!(hear_way_in(&say_way_in(&Ride { seat: 40, ..r.clone() })).is_none());
        assert!(hear_way_in(&say_way_in(&Ride { pos: [f32::NAN; 3], ..r })).is_none());
        assert!(crate::damage::Damage::default().hear(0.0, &b));
    }

    #[test]
    fn a_press_counts_once_and_for_a_moment() {
        let (up, just, held) = (Some([false; 2]), Some([true; 2]), Some([false, true]));
        let mut w = Wish::default();
        w.look(0.0, held, true);
        assert_eq!(w.since(), None, "down before anyone looked");
        w.look(16.0, up, true);
        w.look(32.0, just, true);
        assert_eq!(w.since(), Some(32.0));
        w.done();
        w.look(48.0, held, true);
        w.look(56.0, None, true);
        w.look(60.0, held, true);
        assert_eq!(w.since(), None, "held is no second press");
        w.look(64.0, up, true);
        w.look(120.0, held, true);
        assert_eq!(w.since(), Some(120.0), "the frame it went down in was missed");
        w.look(1000.0, up, true);
        assert_eq!(w.since(), Some(120.0));
        w.look(1700.0, up, true);
        assert_eq!(w.since(), None, "too long ago");
        w.look(1716.0, just, false);
        w.look(1732.0, held, true);
        assert_eq!(w.since(), None);
        w.key(1800.0);
        w.look(1816.0, held, true);
        assert_eq!(w.since(), Some(1800.0));
        w.look(1832.0, held, false);
        assert_eq!(w.since(), None);
    }

    #[test]
    fn of_two_at_one_door_one_goes_on() {
        assert!(goes_on(true, 100.0, 130.0) && !goes_on(false, 100.0, 130.0), "neither had heard");
        assert!(!goes_on(true, 200.0, 130.0), "the friend was first");
    }

    #[test]
    fn the_front_seat_comes_first_and_the_friends_never() {
        assert_eq!(pick(Some(DRIVER), |_| true), Some(0));
        assert_eq!(pick(Some(DRIVER), |s| s != 0), Some(1));
        assert_eq!(pick(Some(DRIVER), |s| s == DRIVER), None, "the wheel is theirs even while it looks free");
        assert_eq!(pick(Some(0), |_| true), Some(DRIVER));
        assert_eq!(pick(Some(0), |s| s != DRIVER), Some(1));
        assert_eq!(pick(None, |_| true), Some(0));
    }

    #[test]
    fn one_car_is_told_from_two() {
        let p = || Pair { same_model: true, apart: 1.0, named: [false; 2], ids: [0; 2], elsewhere: false, known: false };
        assert!(same(&p()));
        assert!(!same(&Pair { same_model: false, named: [true; 2], ..p() }));
        assert!(!same(&Pair { apart: 3.0, ..p() }), "parked side by side");
        assert!(!same(&Pair { elsewhere: true, ..p() }));
        assert!(!same(&Pair { ids: [4, 5], ..p() }));
        assert!(same(&Pair { ids: [4, 4], apart: 9.0, ..p() }));
        assert!(same(&Pair { named: [true, false], apart: 9.0, ..p() }));
        assert!(!same(&Pair { named: [true; 2], apart: 40.0, ..p() }), "each drives their own by now");
        assert!(same(&Pair { known: true, apart: 40.0, ..p() }));
        assert!(!same(&Pair { known: true, apart: f32::NAN, ..p() }));
    }

    #[test]
    fn exactly_one_keeps_the_seat() {
        for (a, b) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_ne!(keeps(true, a, b), keeps(false, b, a));
        }
        assert!(keeps(false, false, true), "the guest's own car");
    }

    #[test]
    fn changing_places_is_not_a_quarrel() {
        let mut c = Contest::default();
        let both = Some((CAR, DRIVER));
        assert!(!c.step(0.0, both, false) && !c.step(200.0, both, false) && !c.step(210.0, None, false));
        assert!(c.is((CAR, DRIVER)));
        assert!(!c.step(300.0, both, false), "counted from the start again");
        assert!(c.step(560.0, both, false) && !c.step(600.0, both, false) && c.step(1400.0, both, false));
        assert!(!c.step(2500.0, None, false) && !c.is((CAR, DRIVER)));
    }

    #[derive(Default)]
    struct Pc {
        host: bool,
        seat: Option<i32>,
        going: Option<(i32, f64)>,
        yours: bool,
        boarding: Option<f64>,
        contest: Contest<u8>,
        heard: VecDeque<(f64, Option<i32>, bool)>,
        theirs: (Option<i32>, bool),
        moved: u32,
    }

    impl Pc {
        fn frame(&mut self, now: f64) {
            while self.heard.front().is_some_and(|h| h.0 <= now) {
                let h = self.heard.pop_front().unwrap();
                self.theirs = (h.1, h.2);
            }
            let theirs = self.theirs.0.map(|s| (CAR, s));
            if way(self.going.map(|g| (CAR, g.0)), theirs, self.boarding.is_some()) == Way::Redirect {
                (self.going, self.boarding) = (None, Some(now + 150.0));
            }
            if self.boarding.is_some_and(|t| now >= t) {
                (self.boarding, self.seat) = (None, pick(self.theirs.0, |_| true));
            }
            if let Some((s, _)) = self.going.take_if(|g| now >= g.1) {
                self.seat = Some(s);
            }
            let both = self.seat.filter(|s| self.theirs.0 == Some(*s)).map(|s| (CAR, s));
            if self.contest.step(now, both, keeps(self.host, self.yours, self.theirs.1)) {
                (self.seat, self.moved, self.yours) = (pick(self.theirs.0, |_| true), self.moved + 1, true);
            }
            if self.seat.is_none() && self.theirs.0.is_some() && !self.theirs.1 {
                self.yours = true;
            }
        }
    }

    fn race(gap: f64, delay: f64) -> [Pc; 2] {
        let mut pcs = [Pc { host: true, ..Pc::default() }, Pc::default()];
        for ms in (-6000..9000).step_by(16) {
            let now = f64::from(ms);
            for (i, at) in [0.0, gap].into_iter().enumerate() {
                if now >= at && now < at + 16.0 && pcs[i].seat.is_none() && pcs[i].boarding.is_none() {
                    pcs[i].going = Some((DRIVER, now + 1500.0));
                }
            }
            for i in 0..2 {
                pcs[i].frame(now);
                let say = (now + delay, pcs[i].seat, pcs[i].yours);
                pcs[1 - i].heard.push_back(say);
            }
        }
        pcs
    }

    #[test]
    fn both_games_settle_on_one_driver_and_one_passenger() {
        for delay in [0.0, 30.0, 100.0, 250.0] {
            for gap in (-5000..5000).step_by(40) {
                let [a, b] = race(f64::from(gap), delay);
                let mut seats = [a.seat, b.seat];
                seats.sort();
                assert_eq!(seats, [Some(DRIVER), Some(0)], "gap {gap}, delay {delay}");
                assert_eq!((a.theirs.0, b.theirs.0), (b.seat, a.seat));
                assert!(a.moved + b.moved <= 1, "gap {gap}, delay {delay}");
                if f64::from(gap).abs() > delay + 50.0 {
                    assert_eq!((a.moved, b.moved), (0, 0), "gap {gap}, delay {delay}");
                    assert_eq!(if gap > 0 { a.seat } else { b.seat }, Some(DRIVER));
                }
            }
        }
    }
}
