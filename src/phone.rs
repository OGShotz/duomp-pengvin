//! The phone in a friend's hand: out when theirs is, on its home screen, its camera or a call.
//!
//! The game has calls that give anybody a phone and say what they do with it. That those work on somebody else's
//! character, the numbers, the five phones there are, and that the game may take one away again as they walk, are from
//! FasterMP (phone_held.rs, phone_model.rs, puppets.rs; GPL-3.0-or-later).
use crate::game::{self, Entity, call, exists, f};

pub const TAG: u8 = 63;
const NO: i8 = -1;
/// Calling, on a call, putting it away, home, camera, away from the camera.
const STATES: [i8; 6] = [0, 4, 5, 9, 13, 14];
const CLOSING: [i8; 2] = [5, 14];
pub const MODELS: [u64; 5] = [0x27FF_07A6_69B1_98F4, 0x63DC_BE3A_4DD2_BE9C, 0xE9FF_829E_A802_6027, 0xA269_0C9F_7F09_2251, 0x3270_45F4_EAA2_AF0A];

const LOOK_MS: f64 = 100.0;
const AGAIN_MS: f64 = 1000.0;
const OVER_TIMES: u8 = 4;
const OVER_MS: f64 = 150.0;
const FRESH_MS: f64 = 3500.0;
const EACH_MS: f64 = 250.0;
const CHECK_MS: f64 = 1000.0;

const STATE: &str = "_0xA0567FFC02A30D36";
const CREATE: &str = "_0x2EFDEBB5CEDC5AA1";
const PUT: &str = "_0xC0E4642E65478112";
const DESTROY: &str = "_0x90BBF18029130F9D";

fn works() -> bool {
    [STATE, CREATE, PUT, DESTROY].iter().all(|n| exists(n) && !game::is_broken(n))
}

/// What it does, and which of the phones it is.
type Phone = (i8, u8);

fn encode((state, which): Phone) -> Vec<u8> {
    vec![TAG, state as u8, which]
}
fn decode(p: &[u8]) -> Option<Phone> {
    let [TAG, state, which] = *p else { return None };
    let state = state as i8;
    (state == NO || STATES.contains(&state)).then_some((state, which))
}

/// The player's own.
#[derive(Default)]
pub struct Own {
    looked: f64,
    is: Option<Phone>,
    next: f64,
    over: u8,
}

impl Own {
    /// Whether the player has theirs out now, as far as it was looked at lately.
    pub fn out(&self, now: f64) -> bool {
        self.is.is_some() && now - self.looked < 1000.0
    }

    /// `hung`: the models of what hangs on the player, where the phone they really have is among.
    pub fn look(&mut self, now: f64, me: Entity, hung: &dyn Fn() -> Vec<u64>) -> Option<Vec<u8>> {
        if now - self.looked < LOOK_MS && now >= self.looked || !works() {
            return None;
        }
        self.looked = now;
        let state = if game::dead(me) || game::in_vehicle(me) { NO } else { call(STATE, &[me.lo, me.hi])[0] as i32 as i8 };
        self.step(now, state, hung)
    }

    fn step(&mut self, now: f64, state: i8, hung: &dyn Fn() -> Vec<u64>) -> Option<Vec<u8>> {
        let is = STATES.contains(&state).then(|| {
            let which = self.is.map(|i| i.1).filter(|w| usize::from(*w) < MODELS.len());
            let which = which.or_else(|| hung().iter().find_map(|m| MODELS.iter().position(|p| p == m)).map(|i| i as u8));
            (state, which.unwrap_or(u8::MAX))
        });
        if is != self.is {
            self.over = if is.is_none() { OVER_TIMES } else { 0 };
            (self.is, self.next) = (is, now);
        }
        if now < self.next {
            return None;
        }
        match self.is {
            Some(p) => {
                self.next = now + AGAIN_MS;
                Some(encode(p))
            }
            None => {
                self.over = self.over.checked_sub(1)?;
                self.next = now + OVER_MS;
                Some(encode((NO, u8::MAX)))
            }
        }
    }
}

trait Hand {
    fn state(&mut self, who: Entity) -> i8;
    fn may(&mut self) -> bool;
    fn give(&mut self, who: Entity, state: i8, model: u64);
    fn put(&mut self, who: Entity, state: i8);
    fn take(&mut self, who: Entity);
}

struct Game;
impl Hand for Game {
    fn state(&mut self, who: Entity) -> i8 {
        call(STATE, &[who.lo, who.hi])[0] as i32 as i8
    }
    fn may(&mut self) -> bool {
        game::owns_things()
    }
    fn give(&mut self, who: Entity, state: i8, model: u64) {
        call(CREATE, &[who.lo, who.hi, 0, i64::from(state) as u64, f(0.0), 0, model, 0]);
    }
    fn put(&mut self, who: Entity, state: i8) {
        call(PUT, &[who.lo, who.hi, i64::from(state) as u64]);
    }
    fn take(&mut self, who: Entity) {
        call(DESTROY, &[who.lo, who.hi, 0, 0]);
    }
}

/// A friend's, on their character here.
#[derive(Default)]
pub struct Theirs {
    heard: Option<(Phone, f64)>,
    on: Option<Entity>,
    shown: Option<i8>,
    at: f64,
    checked: f64,
    /// Given again in a row, because the game had taken it away: then it is looked after less often.
    again: u8,
}

impl Theirs {
    pub fn hear(&mut self, now: f64, p: &[u8]) -> bool {
        if p.first() != Some(&TAG) {
            return false;
        }
        self.heard = decode(p).map(|p| (p, now)).or(self.heard);
        true
    }

    /// `body`: their character, while it is on foot and may have one.
    pub fn run(&mut self, now: f64, body: Option<Entity>, there: Option<Entity>) {
        if (self.heard.is_some() || self.shown.is_some()) && works() {
            self.step(now, body, there, &mut Game);
        }
    }

    fn step(&mut self, now: f64, body: Option<Entity>, there: Option<Entity>, game: &mut impl Hand) {
        // A new character has none, and one that is gone took it along.
        if self.on != there {
            (self.on, self.shown, self.again) = (there, None, 0);
        }
        let Some(who) = there.filter(|_| now - self.at >= EACH_MS) else { return };
        let wait = CHECK_MS * f64::from(1u32 << self.again.min(4));
        if self.shown.is_some() && now - self.at >= wait && now - self.checked >= wait {
            self.checked = now;
            if game.state(who) == NO {
                (self.shown, self.again) = (None, self.again.saturating_add(1));
            } else {
                self.again = 0;
            }
        }
        let want = self.heard.filter(|h| body.is_some() && now - h.1 < FRESH_MS && h.0.0 != NO).map(|h| h.0);
        match (self.shown, want) {
            // Nobody gets one only to put it away.
            (None, Some((s, which))) if !CLOSING.contains(&s) && game.may() => {
                game.give(who, s, MODELS.get(usize::from(which)).copied().unwrap_or(MODELS[0]));
                self.shown = Some(s);
            }
            (Some(is), Some((s, _))) if is != s => {
                game.put(who, s);
                self.shown = Some(s);
            }
            (Some(_), None) if game.may() => {
                game.take(who);
                self.shown = None;
            }
            _ => return,
        }
        self.at = now;
    }

    pub fn line(&self) -> String {
        format!("phone: heard {:?} shown {:?} given again {}", self.heard.map(|h| h.0), self.shown, self.again)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Pretend {
        has: Option<(i8, u64)>,
        did: Vec<String>,
        closed: bool,
    }
    impl Hand for Pretend {
        fn state(&mut self, _: Entity) -> i8 { self.has.map_or(NO, |h| h.0) }
        fn may(&mut self) -> bool { !self.closed }
        fn give(&mut self, _: Entity, state: i8, model: u64) { self.did.push(format!("give {state}")); self.has = Some((state, model)) }
        fn put(&mut self, _: Entity, state: i8) { self.did.push(format!("put {state}")); self.has = self.has.map(|h| (state, h.1)) }
        fn take(&mut self, _: Entity) { self.did.push("take".into()); self.has = None }
    }

    #[test]
    fn it_is_told_as_it_changes_and_now_and_then_and_a_few_times_when_it_is_away() {
        let (mut o, none) = (Own::default(), || Vec::new());
        let has = || vec![7, MODELS[2]];
        let mut told = Vec::new();
        for n in 0..100 {
            let state = match n { 10..40 => 9, 40..60 => 13, _ => -1 };
            let hung: &dyn Fn() -> Vec<u64> = if n < 12 { &none } else { &has };
            told.extend(o.step(f64::from(n) * 100.0, state, hung).map(|p| (n, decode(&p).unwrap())));
        }
        assert_eq!(told[0], (10, (9, u8::MAX)));
        // Which one it is, is seen a moment later.
        assert_eq!(told[1], (12, (9, 2)));
        assert!(told.contains(&(40, (13, 2))) && told.iter().filter(|t| t.0 < 60).count() < 10, "{told:?}");
        assert_eq!(told.iter().filter(|t| t.0 >= 60).map(|t| t.1).collect::<Vec<_>>(), [(NO, u8::MAX); 4]);
        for bad in [&[TAG][..], &[TAG, 7, 0], &[TAG, 9], &[TAG, 9, 0, 0], &[1, 9, 0]] { assert!(decode(bad).is_none(), "{bad:?}") }
    }

    #[test]
    fn the_friend_has_one_while_theirs_is_out() {
        let who = Entity { lo: 5, hi: 6 };
        let (mut t, mut g, mut now) = (Theirs::default(), Pretend::default(), 1000.0);
        let mut go = |t: &mut Theirs, g: &mut Pretend, ms: f64, phone: Option<Phone>, foot: bool| {
            for _ in 0..(ms / 50.0) as u32 {
                now += 50.0;
                if let Some(p) = phone { assert!(t.hear(now, &encode(p))) }
                t.step(now, Some(who).filter(|_| foot), Some(who), g);
            }
        };
        go(&mut t, &mut g, 2000.0, Some((9, 1)), true);
        go(&mut t, &mut g, 1000.0, Some((13, 1)), true);
        assert_eq!((g.did.join(", ").as_str(), g.has), ("give 9, put 13", Some((13, MODELS[1]))));
        // The game takes it away as they walk: they get it back.
        g.has = None;
        go(&mut t, &mut g, 3000.0, Some((13, 1)), true);
        assert_eq!(g.did.join(", "), "give 9, put 13, give 13");
        go(&mut t, &mut g, 500.0, Some((5, 1)), true);
        go(&mut t, &mut g, 500.0, Some((NO, 255)), true);
        assert_eq!((g.did.join(", ").as_str(), g.has), ("give 9, put 13, give 13, put 5, take", None));
        g.did.clear();
        // Not to put it away, not in a car, and it goes when nothing is heard any more.
        go(&mut t, &mut g, 500.0, Some((14, 1)), true);
        go(&mut t, &mut g, 500.0, Some((9, 1)), false);
        assert!(g.did.is_empty());
        go(&mut t, &mut g, 500.0, Some((9, 200)), true);
        assert_eq!(g.has, Some((9, MODELS[0])));
        go(&mut t, &mut g, 6000.0, None, true);
        assert_eq!(g.did.join(", "), "give 9, take");
        assert!(!t.hear(1.0, &[1, 2]));
    }

    #[test]
    fn one_the_game_keeps_taking_is_given_less_and_less_often() {
        let who = Entity { lo: 5, hi: 6 };
        let (mut t, mut g) = (Theirs::default(), Pretend::default());
        for n in 0..1200 {
            let now = 1000.0 + f64::from(n) * 50.0;
            t.hear(now, &encode((9, 0)));
            t.step(now, Some(who), Some(who), &mut g);
            g.has = None;
        }
        assert!((4..=9).contains(&g.did.len()), "{}", g.did.len());
        // Another character begins without one.
        t.step(100_000.0, None, Some(Entity { lo: 7, hi: 8 }), &mut g);
        assert_eq!((t.shown, t.again), (None, 0));
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let mut t = Theirs::default();
        crate::state::shaken(&[encode((4, 1)), encode((NO, u8::MAX))], |b| {
            t.hear(0.0, b);
        });
        assert!(t.heard.is_none_or(|h| h.0.0 == NO || STATES.contains(&h.0.0)));
    }
}
