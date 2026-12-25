use super::*;
use crate::link::{HOST_ID, Id};

pub const PLAYERS: usize = 8;
fn bit(id: Id) -> u8 {
    1 << (id & 7)
}

const COUNT: u16 = 0x1FFF;
pub const RIDES_WITH: u16 = 0xFFF0;
/// Police cars are counted apart from the street's, so that a number never means two cars.
const POLICE: u16 = 0x1000;

pub fn of_police(number: u16) -> bool {
    owner_of(number).is_none() && number & POLICE != 0
}

pub fn is_from(number: u16, id: Id) -> bool {
    number >> 13 == u16::from(id.min(6))
}

pub fn next_number(me: Id, last: &mut u16, taken: impl Fn(u16) -> bool) -> u16 {
    for _ in 0..COUNT {
        *last = *last % COUNT + 1;
        let id = u16::from(me.min(6)) << 13 | *last;
        if !taken(id) {
            break;
        }
    }
    u16::from(me.min(6)) << 13 | *last
}

pub fn rides_with(owner: Id) -> u16 {
    RIDES_WITH + u16::from(owner & 7)
}
pub fn owner_of(number: u16) -> Option<Id> {
    number.checked_sub(RIDES_WITH).filter(|n| usize::from(*n) < PLAYERS).map(|n| n as Id)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    pub id: Id,
    pub at: [f32; 3],
    pub beside: bool,
}

#[derive(Default)]
pub struct Hearers {
    last: [Option<f64>; PLAYERS],
}

impl Hearers {
    pub fn news(&mut self, now: f64, all: &[Listener]) -> bool {
        all.iter().fold(false, |news, l| {
            let last = self.last[usize::from(l.id & 7)].replace(now);
            news | last.is_none_or(|t| now - t > 2000.0)
        })
    }
    pub fn mask(id: Id) -> u8 {
        bit(id)
    }
}

#[derive(Clone, Default)]
pub struct Sides {
    me: Id,
    at: [f32; 3],
    others: Vec<(Id, [f32; 3])>,
    beside: u8,
}

impl Sides {
    pub fn look(&mut self, me: Id, at: [f32; 3], others: impl IntoIterator<Item = (Id, [f32; 3])>, told: Option<bool>) {
        (self.me, self.at) = (me, at);
        self.others.clear();
        self.others.extend(others.into_iter().filter(|o| o.0 != me && usize::from(o.0) < PLAYERS));
        let host = if me == HOST_ID { Some(at) } else { self.others.iter().find(|o| o.0 == HOST_ID).map(|o| o.1) };
        let was = std::mem::take(&mut self.beside);
        for (id, p) in self.others.iter().copied().chain([(me, at)]).filter(|o| o.0 != HOST_ID) {
            let near = match told.filter(|_| id == me) {
                Some(yes) => yes,
                None if id == me => false,
                None => host.is_some_and(|h| together(was & bit(id) != 0, distance(h, p))),
            };
            self.beside |= if near { bit(id) } else { 0 };
        }
    }

    pub fn beside(&self, id: Id) -> bool {
        id == HOST_ID || self.beside & bit(id) != 0
    }

    pub fn makes(&self) -> bool {
        self.me == HOST_ID || !self.beside(self.me)
    }

    pub fn takes_cars(&self, from: Id) -> bool {
        from != self.me && (from == HOST_ID || !self.beside(from))
    }
    pub fn takes_people(&self, from: Id) -> bool {
        from == HOST_ID && self.me != HOST_ID && self.beside(self.me)
    }

    pub fn listeners(&self) -> Vec<Listener> {
        self.others.iter().map(|(id, at)| Listener { id: *id, at: *at, beside: !self.makes() || self.me == HOST_ID && self.beside(*id) }).collect()
    }
    pub fn for_people(&self) -> Vec<Listener> {
        self.listeners().into_iter().filter(|l| self.me == HOST_ID && l.beside).collect()
    }
    pub fn for_police(&self) -> Vec<Listener> {
        self.others.iter().filter(|o| distance(o.1, self.at) < SHARE_FAR).map(|(id, at)| Listener { id: *id, at: *at, beside: true }).collect()
    }

    fn mine(&self) -> impl Iterator<Item = [f32; 3]> + '_ {
        let mine = self.makes().then_some(self.at);
        mine.into_iter().chain(self.others.iter().filter(|o| self.me == HOST_ID && self.beside(o.0)).map(|o| o.1))
    }
    fn theirs(&self) -> impl Iterator<Item = (Id, [f32; 3])> + '_ {
        let here = (!self.makes()).then_some((HOST_ID, self.at));
        let others = self.others.iter().filter(|o| self.makes() && !(self.me == HOST_ID && self.beside(o.0)));
        here.into_iter().chain(others.map(|o| (if self.beside(o.0) { HOST_ID } else { o.0 }, o.1)))
    }
    pub(super) fn zones(&self, heard: impl Fn(Id) -> bool) -> Vec<(Id, [f32; 3])> {
        self.theirs().filter(|z| heard(z.0) && distance(z.1, self.at) < SHARE_FAR).collect()
    }
    pub fn is_mine(&self, p: [f32; 3], kept: bool) -> bool {
        let near = |all: &mut dyn Iterator<Item = [f32; 3]>| all.map(|q| distance(p, q)).fold(f32::INFINITY, f32::min);
        let mine = near(&mut self.mine());
        mine.is_finite() && on_my_side(mine, near(&mut self.theirs().map(|z| z.1)), kept)
    }
    #[cfg(test)]
    pub fn for_test(beside: bool, at: [f32; 3]) -> Sides {
        let mut s = Sides::default();
        s.look(if beside { 1 } else { 0 }, at, [(if beside { 0 } else { 1 }, if beside { at } else { [at[0] + 9000.0, at[1], at[2]] })], beside.then_some(true));
        s
    }

    pub fn apart(&self) -> bool {
        self.makes() && self.theirs().next().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: [f32; 3] = [0.0; 3];
    fn x(x: f32) -> [f32; 3] {
        [x, 0.0, 0.0]
    }

    fn all(places: &[[f32; 3]], sides: &mut Vec<Sides>) {
        sides.resize(places.len(), Sides::default());
        let list: Vec<(Id, [f32; 3])> = places.iter().enumerate().map(|(i, p)| (i as Id, *p)).collect();
        for i in 0..places.len() {
            let told = (i > 0).then(|| sides[0].beside(i as Id));
            sides[i].look(i as Id, places[i], list.iter().copied(), told);
        }
    }

    #[test]
    fn every_place_near_a_player_is_on_one_side_for_all_six() {
        let places = [HERE, x(120.0), x(-200.0), x(400.0), x(3000.0), x(3040.0)];
        let mut s = Vec::new();
        all(&places, &mut s);
        assert_eq!((1..6).map(|i| s[0].beside(i)).collect::<Vec<_>>(), [true, true, false, false, false]);
        assert_eq!(s.iter().map(Sides::makes).collect::<Vec<_>>(), [true, false, false, true, true, true]);
        for at in (-300..3200).step_by(7).map(|v| x(v as f32)) {
            let whose: Vec<usize> = (0..6).filter(|i| s[*i].is_mine(at, false)).collect();
            assert!(whose.len() <= 1, "{at:?} {whose:?}");
            let nearest = (0..6).min_by(|a, b| distance(places[*a], at).total_cmp(&distance(places[*b], at))).unwrap();
            assert!(whose.is_empty() || whose[0] == if nearest < 3 { 0 } else { nearest }, "{at:?} {whose:?}");
        }
        assert!(s[3].takes_cars(0) && !s[3].takes_cars(1) && s[3].takes_cars(4) && !s[3].takes_cars(3) && !s[3].takes_people(0));
        assert!(s[1].takes_cars(0) && s[1].takes_cars(3) && !s[1].takes_cars(2) && s[1].takes_people(0) && !s[1].takes_people(3));
        assert!(s[0].takes_cars(3) && !s[0].takes_cars(1) && !s[0].takes_people(1));
        assert_eq!(s[0].for_people().iter().map(|l| l.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(s[1].zones(|_| true), [(0, x(120.0))]);
        assert_eq!(s[3].zones(|_| true), [(0, HERE), (0, x(120.0)), (0, x(-200.0))].into_iter().filter(|z| distance(z.1, x(400.0)) < SHARE_FAR).collect::<Vec<_>>());
        assert_eq!(s[0].zones(|id| id != 3), []);
        assert!(s[0].apart() && s[3].apart() && !s[1].apart());
    }

    #[test]
    fn two_alone_are_as_they_always_were() {
        let mut s = Vec::new();
        for (far, beside) in [(100.0, true), (280.0, true), (295.0, false), (260.0, false), (240.0, true)] {
            all(&[HERE, x(far)], &mut s);
            assert_eq!((s[0].beside(1), s[1].makes(), s[0].apart()), (beside, !beside, !beside), "{far}");
        }
        let mut new = Sides::default();
        new.look(1, HERE, [(0, x(10.0))], None);
        assert!(new.makes() && !new.takes_people(0));
        let mut one = Sides::default();
        one.look(0, HERE, [], None);
        assert!(one.is_mine(x(500.0), false) && !one.apart() && one.zones(|_| true).is_empty());
    }

    #[test]
    fn numbers_never_mix_nor_reach_those_for_a_ride() {
        let mut seen = std::collections::HashSet::new();
        for me in 0..6 {
            let mut last = 0;
            for _ in 0..20_000 {
                let id = next_number(me, &mut last, |n| n & COUNT == 77);
                assert!(id != 0 && id < RIDES_WITH && id & COUNT != 77 && id >> 13 == u16::from(me));
                seen.insert(id);
            }
        }
        assert_eq!(seen.len(), 6 * (0x1FFF - 1));
        assert_eq!(seen.iter().filter(|n| of_police(**n)).count(), 6 * 0x1000);
        assert!((0..8).all(|i| !of_police(rides_with(i))));
        assert_eq!((0..8).map(|i| owner_of(rides_with(i))).collect::<Vec<_>>(), (0..8).map(Some).collect::<Vec<_>>());
        assert_eq!([0, 1, 0xDFFF, 0xFFEF, 0xFFFF].map(owner_of), [None; 5]);
    }
}
