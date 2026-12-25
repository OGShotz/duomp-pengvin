//! What the people in the street and in the story hold, at whom they aim and when they shoot. Whoever has the real ones
//! tells the others, who see their copies do the same: without it somebody who shoots at a player stood there with empty
//! hands. The shots of a copy do no harm, the real one's do. Only those near a friend are told of, and only while they
//! have something in their hands. A version of this mod that doesn't know this kind of message passes over it.
use crate::link::Id;
use crate::people::TAG;

pub(crate) const KIND: u8 = 5;
/// So near to a friend they are told of, and so many at once.
pub const NEAR: f32 = 80.0;
pub const MOST: usize = 24;
const HEAD: usize = 7;
const EACH: usize = 8;

/// At whom somebody aims, from where the message comes from and for whom it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum At {
    #[default]
    Nobody,
    /// The player who is told this.
    You,
    /// The player who tells it.
    Me,
    Another(Id),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Armed {
    pub id: u16,
    pub weapon: u32,
    pub at: At,
    /// Counts on with each shot, so one message that is lost loses none of them.
    pub shots: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub time: u32,
    pub police: bool,
    pub all: Vec<Armed>,
}

impl At {
    pub(crate) fn pack(self) -> u8 {
        match self {
            At::Nobody => 0,
            At::You => 1,
            At::Me => 2,
            At::Another(id) => 3 + id.min(100),
        }
    }
    pub(crate) fn unpack(n: u8) -> Option<At> {
        Some(match n {
            0 => At::Nobody,
            1 => At::You,
            2 => At::Me,
            3..=103 => At::Another(n - 3),
            _ => return None,
        })
    }
}

impl Told {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = vec![TAG, KIND];
        b.extend(self.time.to_le_bytes());
        b.push(self.police.into());
        for a in self.all.iter().take(MOST) {
            b.extend(a.id.to_le_bytes());
            b.extend(a.weapon.to_le_bytes());
            b.extend([a.at.pack(), a.shots]);
        }
        b
    }

    pub fn decode(b: &[u8]) -> Option<Told> {
        let rest = b.get(HEAD..)?;
        if b[..2] != [TAG, KIND] || b[6] > 1 || rest.len() % EACH != 0 || rest.len() / EACH > MOST {
            return None;
        }
        let mut all = Vec::with_capacity(rest.len() / EACH);
        for a in rest.chunks_exact(EACH) {
            let one = Armed { id: u16::from_le_bytes([a[0], a[1]]), weapon: u32::from_le_bytes([a[2], a[3], a[4], a[5]]), at: At::unpack(a[6])?, shots: a[7] };
            if one.id == 0 || one.weapon == 0 {
                return None;
            }
            all.push(one);
        }
        Some(Told { time: u32::from_le_bytes([b[2], b[3], b[4], b[5]]), police: b[6] == 1, all })
    }
}

/// What is known here of somebody real.
#[derive(Clone, Copy, Debug, Default)]
pub struct Real {
    pub weapon: u32,
    /// Whether it fires bullets, and whom they fight: the number of a player.
    pub gun: bool,
    pub fights: Option<Id>,
    pub shots: u8,
    pub looked_at: f64,
    fired: bool,
    fired_at: f64,
}

const FIGHTS_ON_MS: f64 = 1500.0;

impl Real {
    /// Nobody is near any more: looked at anew the next time, but the count goes on.
    pub fn gone(&self) -> Real {
        Real { shots: self.shots, ..Real::default() }
    }

    /// Whether they shot just now. The game says so for as long as one shot takes, and all through a burst.
    pub fn shot(&mut self, now: f64, fires: bool) -> bool {
        let new = fires && (!self.fired || now - self.fired_at > 120.0);
        self.fired = fires;
        if new {
            (self.shots, self.fired_at) = (self.shots.wrapping_add(1), now);
        }
        new
    }

    /// Aims while they stand or walk; who runs for cover only does while shots fall.
    pub fn aims(&self, now: f64, speed: f32) -> bool {
        self.gun && self.fights.is_some() && (speed < 3.5 || self.fired_at > 0.0 && now - self.fired_at < 800.0)
    }

    /// In a fight, or in one a moment ago: those are seen first.
    pub fn busy(&self, now: f64) -> bool {
        self.fights.is_some() || self.fired_at > 0.0 && now - self.fired_at < FIGHTS_ON_MS
    }
}

/// When it is told again: soon after a shot, else now and then, and twice that nobody has anything any more.
#[derive(Default)]
pub struct Pace {
    told_at: f64,
    empty: u8,
}
const AGAIN_MS: f64 = 150.0;
const SHOT_MS: f64 = 60.0;

impl Pace {
    pub fn due(&mut self, now: f64, any: bool, shot: bool) -> bool {
        if now - self.told_at < if shot { SHOT_MS } else { AGAIN_MS } || !any && self.empty == 0 {
            return false;
        }
        self.empty = if any { 2 } else { self.empty - 1 };
        self.told_at = now;
        true
    }
}

/// A little beside whoever is aimed at: the shot is to be seen and heard, not to hit.
pub fn past(from: [f32; 3], at: [f32; 3], shot: u8) -> [f32; 3] {
    let (x, y) = (at[0] - from[0], at[1] - from[1]);
    let far = x.hypot(y).max(0.1);
    let side = [0.7, -0.8, 1.0, -0.6][usize::from(shot) % 4];
    [at[0] - y / far * side, at[1] + x / far * side, at[2] + [0.5, 0.2, 0.7, 0.4][usize::from(shot / 4) % 4]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_armed_survives_the_trip_and_other_versions_pass_over_it() {
        let one = Armed { id: 77, weapon: 0x5DD5_E66D, at: At::You, shots: 255 };
        let all = [At::Nobody, At::You, At::Me, At::Another(0), At::Another(7)].map(|at| Armed { at, ..one });
        let t = Told { time: 123_456, police: true, all: all.to_vec() };
        assert_eq!(Told::decode(&t.encode()), Some(t.clone()));
        assert_eq!(Told::decode(&Told::default().encode()), Some(Told::default()));
        assert!(crate::people::Crowd::decode(&t.encode()).is_none() && crate::people::Hits::decode(&t.encode()).is_none());
        let many = Told { all: vec![one; 40], ..t.clone() };
        assert_eq!(Told::decode(&many.encode()).unwrap().all.len(), MOST);
        assert!(many.encode().len() < 220);
        let good = t.encode();
        for (at, to) in [(0, 9), (1, 0), (6, 2), (HEAD + 6, 200)] {
            let mut bad = good.clone();
            bad[at] = to;
            assert_eq!(Told::decode(&bad), None, "{at}");
        }
        assert_eq!(Told::decode(&good[..good.len() - 1]), None);
        assert_eq!(Told::decode(&Told { all: vec![Armed { weapon: 0, ..one }], ..t }.encode()), None);
    }

    #[test]
    fn each_shot_counts_once_and_a_burst_as_several() {
        let mut r = Real { gun: true, fights: Some(1), ..Real::default() };
        // Seen for three frames in a row, then again a little later.
        let said: Vec<bool> = [true, true, true, false, false, true].iter().enumerate().map(|(i, f)| r.shot(1000.0 + i as f64 * 33.0, *f)).collect();
        assert_eq!((said, r.shots), (vec![true, false, false, false, false, true], 2));
        let burst = (0..30).filter(|i| r.shot(2000.0 + f64::from(*i) * 33.0, true)).count();
        assert!((7..=8).contains(&burst), "{burst}");
        assert!(r.aims(3000.0, 5.0) && !r.aims(9000.0, 5.0) && r.aims(9000.0, 1.0));
        r.fights = None;
        assert!(r.busy(3000.0) && !r.busy(9000.0) && !r.aims(3000.0, 0.0));
    }

    #[test]
    fn it_is_told_soon_after_a_shot_and_ends_after_two_empty_ones() {
        let mut p = Pace::default();
        let mut run = |from: u32, any: bool, shot: bool| (from..from + 60).filter(|i| p.due(1000.0 + f64::from(*i) * 16.0, any, shot)).count();
        assert_eq!(run(0, false, false), 0);
        assert_eq!((run(60, true, false), run(120, true, true)), (6, 15));
        assert_eq!((run(180, false, false), run(240, false, false)), (2, 0));
    }

    #[test]
    fn a_copys_shot_goes_past_whoever_it_is_aimed_at() {
        for (from, at) in [([0.0; 3], [20.0, 0.0, 0.0]), ([5.0, 5.0, 1.0], [5.0, -30.0, 4.0])] {
            for shot in 0..=255u8 {
                let p = past(from, at, shot);
                let off = crate::motion::distance(p, at);
                assert!((0.6..1.5).contains(&off), "{off}");
            }
        }
        assert!(past([0.0; 3], [0.0; 3], 3).iter().all(|v| v.is_finite()));
    }

    /// Cut, changed and made up: whatever another game sends, it is passed over or read, and nothing else happens.
    #[test]
    fn nothing_that_is_sent_about_people_can_stop_this_game() {
        use crate::people::{Crowd, Hits};
        let mut n = 0x9E37_79B9_u32;
        let mut dice = |most: usize| {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            n as usize % most
        };
        let told = Told { time: 9, police: true, all: vec![Armed { id: 1, weapon: 5, at: At::Another(3), shots: 7 }; 9] };
        let whole = [told.encode(), crate::drivers::Told::Dead(vec![7; 30]).encode(), (0..200).collect(), vec![0xFF; 400]];
        let mut read = [0; 5];
        for i in 0..200_000 {
            let mut b = whole[i % whole.len()].clone();
            for _ in 0..dice(6) {
                let at = dice(b.len());
                b[at] = dice(256) as u8;
            }
            b.truncate(dice(b.len() + 60));
            if i % 3 != 0 && b.len() > 2 {
                (b[0], b[1]) = (TAG, dice(8) as u8);
            }
            let some = [Told::decode(&b).is_some(), crate::drivers::Told::decode(&b).is_some(), Crowd::decode(&b).is_some(), Hits::decode(&b).is_some(), crate::moves::Moves::decode(&b).is_some()];
            read.iter_mut().zip(some).for_each(|(r, s)| *r += u32::from(s));
        }
        assert!(read[..2].iter().all(|r| *r > 50), "{read:?}");
        println!("{read:?} of 200000 were read");
    }
}
