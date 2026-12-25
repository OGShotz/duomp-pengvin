use crate::game;
use crate::link::Id;

pub const TAG: u8 = 9;
/// The table has no name for "set the waypoint", only the function itself. It takes x, y and z as three
/// numbers and then 0 (its code at 0x44C3730, and FasterMP's notes, GPL-3.0-or-later).
///
/// Setting or clearing it tells the game's scripts at once, inside the script run this is called from. In
/// FasterMP that was a run of its own making, with no room for them, and the game hung (#949). This mod's
/// rounds come inside runs of the game's own scripts: the hook puts none in place ("plugin thread context:
/// none" in its log) and has logged live scripts there (numbers 7, 13 and 14). So it should be as when one
/// of those scripts does it. Not proven for every round, so both are called seldom ([`APART_MS`]), and not
/// any more once the game didn't take [`GIVE_UP`] of them.
const SET_WAYPOINT: &str = "_0x43D5F41AED047FF0";
const SEND_MS: f64 = 400.0;
const SETTLE_MS: f64 = 700.0;
const LATER_MS: f64 = 5000.0;
const APART_MS: f64 = 2000.0;
const GIVE_UP: u8 = 2;

type Mark = Option<[f32; 3]>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Agreed {
    count: u32,
    mark: Mark,
}

fn apart(a: Mark, b: Mark) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a[0] - b[0]).hypot(a[1] - b[1]) > 5.0,
        (a, b) => a.is_some() != b.is_some(),
    }
}

impl Agreed {
    fn begin(mark: Mark) -> Self {
        Agreed { count: mark.is_some().into(), mark }
    }

    fn changed(&mut self, mark: Mark) {
        *self = Agreed { count: self.count + 1, mark };
    }

    fn hear(&mut self, other: Agreed, leads: bool) -> bool {
        let (newer, another) = (other.count > self.count, apart(other.mark, self.mark));
        if newer || other.count == self.count && !leads && another {
            *self = other;
            return another;
        }
        false
    }

    fn encode(&self) -> Vec<u8> {
        let mut b = vec![TAG];
        b.extend(self.count.to_le_bytes());
        self.mark.iter().flatten().for_each(|v| b.extend(v.to_le_bytes()));
        b
    }

    fn decode(p: &[u8]) -> Option<Agreed> {
        let (count, rest) = p.strip_prefix(&[TAG])?.split_first_chunk::<4>()?;
        let count = u32::from_le_bytes(*count);
        let mark = match rest.len() {
            0 => None,
            12 => {
                let v: [f32; 3] = std::array::from_fn(|i| f32::from_le_bytes(std::array::from_fn(|j| rest[i * 4 + j])));
                if !v.iter().all(|v| v.abs() <= 50_000.0) {
                    return None;
                }
                Some(v)
            }
            _ => return None,
        };
        (count < 1_000_000).then_some(Agreed { count, mark })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Going {
    Wanted,
    Set(Mark, u8, f64),
    Again(Mark, f64),
}

#[derive(Default)]
struct Own {
    shown: Mark,
    going: Option<Going>,
    set_at: Option<f64>,
    seen: bool,
    failed: u8,
}

impl Own {
    fn begin(&mut self, here: Mark) {
        (self.shown, self.going) = (here, None);
    }

    fn news(&mut self) {
        self.going = match self.going {
            Some(Going::Set(..)) => self.going,
            _ => Some(Going::Wanted),
        };
    }

    fn look(&mut self, now: f64, here: Mark, a: &mut Agreed) -> Option<Mark> {
        if let Some(Going::Set(want, times, at)) = self.going {
            let took = !apart(here, want);
            self.seen |= took;
            if now < at {
                return None;
            }
            let was = std::mem::replace(&mut self.shown, here);
            if self.seen && !took {
                self.going = None;
                if apart(here, a.mark) {
                    a.changed(here);
                }
                return None;
            }
            self.going = if apart(a.mark, want) {
                Some(Going::Wanted)
            } else if took {
                None
            } else if times < 2 && !apart(here, was) {
                Some(Going::Again(want, now + LATER_MS))
            } else {
                self.failed += 1;
                None
            };
            return None;
        }
        if apart(here, self.shown) {
            self.shown = here;
            self.going = None;
            if apart(here, a.mark) {
                a.changed(here);
            }
            return None;
        }
        let (want, times) = match self.going? {
            Going::Again(want, at) if now >= at => (want, 2),
            Going::Wanted => (a.mark, 1),
            _ => return None,
        };
        if !apart(here, want) || self.failed >= GIVE_UP {
            self.going = None;
            return None;
        }
        if self.set_at.is_some_and(|t| now - t < APART_MS) {
            return None;
        }
        (self.set_at, self.seen) = (Some(now), false);
        self.going = Some(Going::Set(want, times, now + SETTLE_MS));
        Some(want)
    }
}

#[derive(Default)]
pub struct Map {
    agreed: Option<Agreed>,
    heard: Option<(Id, Agreed)>,
    sent_at: f64,
    own: Own,
    /// The four functions are there: once they are, they stay, so they aren't asked for each frame.
    able: bool,
}

impl Map {
    pub fn hear(&mut self, from: Id, p: &[u8], rides: bool) -> bool {
        if p.first() != Some(&TAG) {
            return false;
        }
        if rides {
            let better = |a: &Agreed| self.heard.is_none_or(|(id, h)| id == from || a.count > h.count || a.count == h.count && from < id);
            self.heard = Agreed::decode(p).filter(better).map(|a| (from, a)).or(self.heard);
        }
        true
    }

    pub fn waypoint(&mut self, now: f64, together: bool, me: Id) -> (Option<Vec<u8>>, bool) {
        self.able = self.able || together && ["IS_WAYPOINT_ACTIVE", "_GET_WAYPOINT_COORDS", "SET_WAYPOINT_OFF", SET_WAYPOINT].iter().all(|n| game::exists(n));
        if !together || !self.able {
            (self.agreed, self.heard) = (None, None);
            return (None, false);
        }
        let here = read();
        if self.agreed.is_none() {
            self.own.begin(here);
        }
        let a = self.agreed.get_or_insert_with(|| Agreed::begin(here));
        let failed = self.own.failed;
        if let Some(mark) = self.own.look(now, here, a) {
            set(mark);
        }
        if self.own.failed > failed {
            game::note(&format!("waypoint: the game has {here:.0?}, not the friend's {:.0?}: left alone{}", a.mark, if self.own.failed >= GIVE_UP { ", and none set any more" } else { "" }));
        }
        let news = self.heard.take().is_some_and(|(from, h)| a.hear(h, me < from));
        if news {
            self.own.news();
        }
        let send = now - self.sent_at >= SEND_MS;
        if send {
            self.sent_at = now;
        }
        (send.then(|| a.encode()), news)
    }

    pub fn status(&self) -> String {
        let way = match self.agreed {
            None => "not shared".into(),
            Some(a) => format!("{} change {}", a.mark.map_or("none".into(), |m| format!("{:.0} {:.0}", m[0], m[1])), a.count),
        };
        format!("waypoint {way}{}", if self.own.failed > 0 { format!(" not taken {}", self.own.failed) } else { String::new() })
    }
}

pub fn read() -> Mark {
    if !game::yes(game::call("IS_WAYPOINT_ACTIVE", &[])) {
        return None;
    }
    let r = game::call("_GET_WAYPOINT_COORDS", &[]);
    Some([game::unf(r[0]), game::unf(r[0] >> 32), game::unf(r[1])])
}

fn set(mark: Mark) {
    match mark {
        Some(p) => game::call(SET_WAYPOINT, &cells(p)),
        None => game::call("SET_WAYPOINT_OFF", &[]),
    };
}

fn cells(p: [f32; 3]) -> [u64; 4] {
    [game::f(p[0]), game::f(p[1]), game::f(p[2]), 0]
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Mark = Some([100.0, 200.0, 5.0]);
    const B: Mark = Some([-900.0, 40.0, 0.0]);

    fn talk(host: &mut Agreed, guest: &mut Agreed) {
        for _ in 0..3 {
            guest.hear(Agreed::decode(&host.encode()).unwrap(), false);
            host.hear(Agreed::decode(&guest.encode()).unwrap(), true);
        }
    }

    #[test]
    fn either_can_set_move_and_clear_it_and_both_agree() {
        let (mut host, mut guest) = (Agreed::begin(None), Agreed::begin(A));
        talk(&mut host, &mut guest);
        assert_eq!((host.mark, guest.mark), (A, A));
        host.changed(B);
        talk(&mut host, &mut guest);
        assert_eq!((host.mark, guest.mark), (B, B));
        guest.changed(None);
        talk(&mut host, &mut guest);
        assert_eq!((host.mark, guest.mark), (None, None));
    }

    #[test]
    fn two_at_once_end_up_with_the_hosts_and_reading_back_is_not_a_change() {
        let (mut host, mut guest) = (Agreed::begin(A), Agreed::begin(B));
        talk(&mut host, &mut guest);
        assert_eq!((host.mark, guest.mark), (A, A));
        let was = guest;
        let mut own = Own { shown: A, ..Own::default() };
        assert_eq!(own.look(0.0, Some([101.0, 199.0, 60.0]), &mut guest), None);
        assert_eq!(guest, was);
    }

    fn frames(own: &mut Own, a: &mut Agreed, game: &mut Mark, from: f64, ms: f64, takes: impl Fn(Mark, Mark) -> Mark) -> Vec<(f64, Mark)> {
        let mut set = Vec::new();
        for now in (0..(ms / 50.0) as u32).map(|i| from + f64::from(i) * 50.0) {
            if let Some(m) = own.look(now, *game, a) {
                set.push((now, m));
                *game = takes(*game, m);
            }
        }
        set
    }

    #[test]
    fn the_friends_waypoint_is_set_once_and_is_no_change_of_the_players() {
        let (mut own, mut a, mut game) = (Own::default(), Agreed { count: 4, mark: A }, None);
        own.news();
        assert_eq!(frames(&mut own, &mut a, &mut game, 0.0, 20_000.0, |_, m| m), [(0.0, A)]);
        assert_eq!(a.count, 4);
        game = B;
        assert_eq!(frames(&mut own, &mut a, &mut game, 20_000.0, 5000.0, |_, m| m), []);
        assert_eq!(a, Agreed { count: 5, mark: B });
        a.hear(Agreed { count: 6, mark: None }, false);
        own.news();
        assert_eq!(frames(&mut own, &mut a, &mut game, 30_000.0, 5000.0, |_, m| m), [(30_000.0, None)]);
        own.news();
        assert_eq!(frames(&mut own, &mut a, &mut game, 40_000.0, 5000.0, |_, m| m), []);
    }

    #[test]
    fn one_the_game_puts_elsewhere_is_left_there_and_never_told_as_the_players() {
        let wrong = Some([7.0, 7.0, 0.0]);
        let (mut own, mut a, mut game) = (Own::default(), Agreed { count: 4, mark: A }, None);
        own.news();
        let set = frames(&mut own, &mut a, &mut game, 0.0, 60_000.0, |_, _| wrong);
        assert_eq!(set, [(0.0, A)]);
        assert_eq!((a, own.failed), (Agreed { count: 4, mark: A }, 1));
        a = Agreed { count: 5, mark: B };
        own.news();
        assert_eq!(frames(&mut own, &mut a, &mut game, 60_000.0, 60_000.0, |was, _| was), [(60_000.0, B), (60_000.0 + SETTLE_MS + LATER_MS, B)]);
        a = Agreed { count: 6, mark: A };
        own.news();
        assert_eq!(frames(&mut own, &mut a, &mut game, 120_000.0, 60_000.0, |_, m| m), []);
        game = None;
        assert_eq!(own.look(200_000.0, game, &mut a), None);
        assert_eq!(a, Agreed { count: 7, mark: None });
    }

    #[test]
    fn a_player_who_sets_their_own_before_the_second_try_keeps_it() {
        let (mut own, mut a, mut game) = (Own::default(), Agreed { count: 4, mark: A }, None);
        own.news();
        assert_eq!(frames(&mut own, &mut a, &mut game, 0.0, 2000.0, |was, _| was).len(), 1);
        game = B;
        assert_eq!(frames(&mut own, &mut a, &mut game, 2000.0, 20_000.0, |_, m| m), []);
        assert_eq!(a, Agreed { count: 5, mark: B });
    }

    #[test]
    fn a_player_who_sets_their_own_right_after_the_friends_keeps_it_and_the_friend_gets_it() {
        for theirs in [A, None] {
            let (mut own, mut a, mut game) = (Own { shown: Some([5.0; 3]), ..Own::default() }, Agreed { count: 4, mark: theirs }, Some([5.0; 3]));
            own.news();
            assert_eq!(frames(&mut own, &mut a, &mut game, 0.0, 300.0, |_, m| m), [(0.0, theirs)]);
            game = B;
            assert_eq!(frames(&mut own, &mut a, &mut game, 300.0, 30_000.0, |_, m| m), []);
            assert_eq!((game, a, own.failed), (B, Agreed { count: 5, mark: B }, 0));
        }
    }

    #[test]
    fn a_friend_who_changes_it_all_the_time_has_it_set_every_two_seconds_at_most() {
        let (mut own, mut a, mut game) = (Own::default(), Agreed { count: 0, mark: None }, None);
        let mut set = Vec::new();
        for i in 0..1200u32 {
            let now = f64::from(i) * 50.0;
            if let Some(m) = own.look(now, game, &mut a) {
                set.push(now);
                game = m;
            }
            a.hear(Agreed { count: i + 1, mark: Some([i as f32 * 10.0, 0.0, 0.0]) }, false);
            own.news();
        }
        assert!(set.len() <= 31 && set.windows(2).all(|w| w[1] - w[0] >= APART_MS), "{set:?}");
        frames(&mut own, &mut a, &mut game, 60_000.0, 10_000.0, |_, m| m);
        assert_eq!((game, a), (Some([11_990.0, 0.0, 0.0]), Agreed { count: 1200, mark: Some([11_990.0, 0.0, 0.0]) }));
    }

    #[test]
    fn the_place_goes_over_as_three_numbers_and_a_zero() {
        assert_eq!(cells([1.0, -2.0, 3.5]), [0x3F80_0000, 0xC000_0000, 0x4060_0000, 0]);
    }

    #[test]
    fn bad_packets_are_refused() {
        let good = Agreed { count: 3, mark: A }.encode();
        assert_eq!(Agreed::decode(&good), Some(Agreed { count: 3, mark: A }));
        assert!((0..good.len()).filter(|n| *n != 5).all(|n| Agreed::decode(&good[..n]).is_none()));
        assert!(Agreed::decode(&Agreed { count: 1, mark: Some([f32::NAN, 0.0, 0.0]) }.encode()).is_none());
        assert!(Agreed::decode(&Agreed { count: u32::MAX, mark: None }.encode()).is_none());
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let mut m = Map::default();
        crate::state::shaken(&[Agreed { count: 3, mark: A }.encode(), Agreed { count: 4, mark: None }.encode()], |b| {
            m.hear(1, b, true);
            assert!(Agreed::decode(b).is_none_or(|a| a.count < 1_000_000 && a.mark.is_none_or(|v| v.iter().all(|x| x.abs() <= 50_000.0))));
        });
    }
}
