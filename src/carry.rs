//! A body over the shoulder: whoever of the street people a player carries hangs on that player's character in the
//! other game too, and is let go there where it was put down.
//!
//! What the player does is their own game's. Here it is only told: whom, by the number both games know, and where the
//! body hangs. The other game hangs its own one on the friend's character: the host the real one, so that it ends up
//! where the friend put it, the friend a copy.
//!
//! After FasterMP (native_carry.rs and player_attach.rs, GPL-3.0-or-later): which functions say what is carried, and
//! that the game's own carry takes a body given to it (`TASK_CARRIABLE`), a dead one too, which doesn't stay where a
//! script hangs it. And after VI-MP (carry.h): that the real one may be hung as well as a copy.
//! Read in this build of the game: `DETACH_CARRIABLE_ENTITY` wants the body (0x1DFBE60 looks up what it hangs on),
//! not whoever carries it; angles are in radians (0x3C36A55).
use crate::game::{self, Entity, call, exists, f, xy};
use crate::motion::{distance, wrap};
use crate::people;

pub(crate) const KIND: u8 = 3;
const LONG: usize = 17;

const FIRST: &str = "_GET_FIRST_ENTITY_PED_IS_CARRYING";
const HANGS_ON: &str = "GET_ENTITY_ATTACHED_TO";
const CONFIG: &str = "_GET_OPTIMAL_CARRY_CONFIG";
const GIVE: &str = "TASK_CARRIABLE";
const TAKE: &str = "DETACH_CARRIABLE_ENTITY";
const HANG: &str = "ATTACH_ENTITY_TO_ENTITY";
const LET_GO: &str = "DETACH_ENTITY";

const LOOK_MS: f64 = 200.0;
const AGAIN_MS: f64 = 500.0;
const OVER_AGAIN_MS: f64 = 150.0;
const OVER_TIMES: u8 = 4;
const FRESH_MS: f64 = 2500.0;
const ARM: f32 = 3.0;
const REACH: f32 = 15.0;
const TAKES_MS: f64 = 1000.0;
const TRIES: u8 = 3;
const APART_MS: f64 = 500.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    off: [f32; 3],
    turn: [f32; 3],
}

const CM: f32 = 100.0;
const TURNS: f32 = 10_000.0;

fn pack(count: u8, what: Option<(u16, Place)>) -> Vec<u8> {
    let (id, p) = what.unwrap_or_default();
    let mut b = vec![people::TAG, KIND, count];
    b.extend(id.to_le_bytes());
    p.off.iter().for_each(|v| b.extend(((v * CM).round() as i16).to_le_bytes()));
    p.turn.iter().for_each(|v| b.extend(((wrap(*v) * TURNS).round() as i16).to_le_bytes()));
    b
}

fn unpack(b: &[u8]) -> Option<(u8, Option<(u16, Place)>)> {
    if b.len() != LONG || b[..2] != [people::TAG, KIND] {
        return None;
    }
    let word = |at: usize| [b[at], b[at + 1]];
    let three = |from: usize, by: f32| -> [f32; 3] { std::array::from_fn(|i| f32::from(i16::from_le_bytes(word(from + i * 2))) / by) };
    let (id, off, turn) = (u16::from_le_bytes(word(3)), three(5, CM), three(11, TURNS));
    if id == 0 {
        return Some((b[2], None));
    }
    (distance(off, [0.0; 3]) <= ARM).then_some((b[2], Some((id, Place { off, turn }))))
}

fn newer(n: u8, was: u8) -> bool {
    n.wrapping_sub(was) < 128
}

fn may(name: &'static str) -> bool {
    exists(name) && !game::is_broken(name)
}

fn works() -> bool {
    may(HANGS_ON) && may(LET_GO) && (may(GIVE) || may(HANG))
}

fn lies(e: Entity) -> bool {
    game::dead(e) || game::limp(e) || game::knocked_out(e)
}

fn place(e: Entity, on: Entity) -> Option<Place> {
    let (at, from) = (game::position(e), game::position(on));
    let d: [f32; 3] = std::array::from_fn(|i| at[i] - from[i]);
    let (sin, cos) = game::heading(on).sin_cos();
    let (r, o) = (game::rotation(e), game::rotation(on));
    let p = Place { off: [d[0] * cos + d[1] * sin, d[1] * cos - d[0] * sin, d[2]], turn: std::array::from_fn(|i| wrap(r[i] - o[i])) };
    (distance(p.off, [0.0; 3]) <= ARM && p.turn.iter().all(|v| v.is_finite())).then_some(p)
}

fn carried(me: Entity, who: &impl Fn(Entity) -> Option<u16>) -> Option<(Entity, u16)> {
    if may(FIRST) {
        let r = call(FIRST, &[me.lo, me.hi]);
        if let Some(e) = (Entity { lo: r[0], hi: r[1] }).some().filter(|e| game::hangs_on(*e, me)) {
            if let Some(id) = who(e) {
                return Some((e, id));
            }
            crate::arms::told("carried, nobody both games know", &format!("model {:016X}", game::model(e)));
        }
    }
    let here = game::position(me);
    let known = game::peds().into_iter().filter(|e| *e != me).filter_map(|e| Some((e, who(e)?)));
    known.into_iter().find(|(e, _)| distance(game::position(*e), here) < ARM && game::hangs_on(*e, me))
}

#[derive(Default)]
struct Mine {
    pace: crate::cars::Every,
    seen: Option<(Entity, u16)>,
    told: Option<(Entity, u16)>,
    count: u8,
    next: f64,
    over: u8,
}

impl Mine {
    fn look(&mut self, now: f64, me: Entity, who: impl Fn(Entity) -> Option<u16>) -> Option<Vec<u8>> {
        if self.pace.may(now, LOOK_MS) {
            let is = if game::dead(me) || game::in_vehicle(me) { None } else { carried(me, &who) };
            if std::mem::replace(&mut self.seen, is) == is && is != self.told {
                self.told = is;
                self.count = self.count.wrapping_add(1);
                (self.next, self.over) = (now, if is.is_none() { OVER_TIMES } else { 0 });
                crate::arms::told(if is.is_some() { "carries someone" } else { "put them down" }, &format!("{:?}", is.map(|i| i.1)));
            }
        }
        if now < self.next {
            return None;
        }
        let Some((e, id)) = self.told else {
            self.over = self.over.checked_sub(1)?;
            self.next = now + OVER_AGAIN_MS;
            return Some(pack(self.count, None));
        };
        self.next = now + AGAIN_MS;
        if !game::alive(e) || !game::hangs_on(e, me) {
            return None;
        }
        Some(pack(self.count, Some((id, place(e, me)?))))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Own,
    ByHand,
}

struct Hung {
    who: Entity,
    on: Entity,
    way: Way,
    at: f64,
    held: bool,
}

#[derive(Default)]
pub struct Carry {
    mine: Mine,
    heard: Option<(u8, Option<(u16, Place)>, f64)>,
    hung: Option<Hung>,
    tries: u8,
    pace: crate::cars::Every,
}

impl Carry {
    pub fn look(&mut self, now: f64, me: Entity, who: impl Fn(Entity) -> Option<u16>) -> Option<Vec<u8>> {
        works().then(|| self.mine.look(now, me, who)).flatten()
    }

    pub fn hear(&mut self, p: &[u8], now: f64) {
        let Some((count, what)) = unpack(p) else { return };
        if self.heard.is_some_and(|h| now - h.2 < FRESH_MS && !newer(count, h.0)) {
            return;
        }
        if self.heard.as_ref().and_then(|h| h.1).map(|w| w.0) != what.map(|w| w.0) || self.heard.is_some_and(|h| h.0 != count) {
            self.tries = 0;
        }
        self.heard = Some((count, what, now));
    }

    pub fn held(&self) -> [Option<Entity>; 2] {
        [self.mine.seen.map(|s| s.0), self.hung.as_ref().map(|h| h.who)]
    }

    pub fn run(&mut self, now: f64, body: Option<Entity>, real: bool, find: impl Fn(u16) -> Option<Entity>) {
        let want = self.heard.filter(|h| now - h.2 < FRESH_MS).and_then(|h| h.1);
        if want.is_none() && self.hung.is_none() || !self.pace.may(now, 50.0) {
            return;
        }
        let pair = want.and_then(|(id, p)| {
            let on = body.filter(|b| game::alive(*b) && !game::dead(*b) && !game::in_vehicle(*b))?;
            Some((find(id).filter(|e| *e != on && game::alive(*e))?, on, p))
        });
        if let Some(h) = &mut self.hung {
            let stays = pair.is_some_and(|(e, on, _)| (e, on) == (h.who, h.on));
            if !game::alive(h.who) {
                self.hung = None;
            } else if game::hangs_on(h.who, h.on) {
                if !std::mem::replace(&mut h.held, true) {
                    crate::arms::told("their load hangs on them", &format!("{:?}, after {:.0} ms", h.way, now - h.at));
                }
                if !stays {
                    self.let_go(now);
                }
            } else if !stays || h.held || now - h.at > TAKES_MS {
                if stays {
                    crate::arms::told("their load fell off", &format!("{:?}, hung before {}, try {}", h.way, h.held, self.tries));
                }
                self.hung = None;
            }
            return;
        }
        let Some((e, on, p)) = pair.filter(|_| self.tries < TRIES && works()) else { return };
        let off = distance(game::position(e), game::position(on));
        if !(off < REACH) || !lies(e) || game::in_vehicle(e) || game::hangs(e) || real && game::in_story(e) || !game::still(e) || !game::still(on) {
            return;
        }
        self.tries += 1;
        if self.tries == TRIES {
            crate::arms::told("their load, last try", &format!("{off:.1} m away"));
        }
        let Some(way) = hang(e, on, p, self.tries) else {
            self.tries = TRIES;
            return;
        };
        self.hung = Some(Hung { who: e, on, way, at: now, held: false });
    }

    fn let_go(&mut self, now: f64) {
        let Some(h) = &mut self.hung else { return };
        if !game::still(h.who) || !game::still(h.on) || now - h.at < APART_MS {
            return;
        }
        h.at = now;
        if h.way == Way::Own && may(TAKE) {
            h.way = Way::ByHand;
            call(TAKE, &[h.who.lo, h.who.hi, 0, 1]);
        } else {
            call(LET_GO, &[h.who.lo, h.who.hi, 1, 1]);
        }
        crate::arms::told("their load let go", &format!("hangs still {}", game::hangs_on(h.who, h.on)));
    }

    pub fn done(&self) -> bool {
        self.hung.is_none()
    }

    pub fn stop(&mut self) {
        (self.mine, self.heard, self.tries) = (Mine::default(), None, 0);
    }
}

fn hang(e: Entity, on: Entity, p: Place, time: u8) -> Option<Way> {
    let own = may(GIVE) && may(CONFIG) && call(CONFIG, &[e.lo, e.hi, if game::dead(e) { 1 } else { 2 }])[0] as u32 != 0;
    if own && (time == 1 || !may(HANG)) {
        call(GIVE, &[e.lo, e.hi, 0, on.lo, on.hi, 0, 0]);
        return Some(Way::Own);
    }
    may(HANG).then(|| {
        call(HANG, &[e.lo, e.hi, on.lo, on.hi, 0, xy(p.off), f(p.off[2]), xy(p.turn), f(p.turn[2]), 0, 0, 0, 0, 2]);
        Way::ByHand
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::pretend::{self, Thing};

    const AT: Place = Place { off: [-0.12, -0.02, 0.67], turn: [0.1, -1.5, 3.0] };

    fn body(x: f32) -> Entity {
        pretend::add(Thing { pos: [x, 0.0, 0.0], hp: 100, most: 100, dead: true, ..Thing::default() })
    }
    fn change(e: Entity, f: impl FnOnce(&mut Thing)) {
        pretend::with(|w| f(w.all.get_mut(&e).unwrap()));
    }
    fn hangs(e: Entity) -> Entity {
        pretend::with(|w| w.all[&e].on)
    }
    fn goes_on(c: &mut Carry, ms: f64, e: Entity, on: Entity, body: Option<Entity>) {
        let end = pretend::time().unwrap().1 + ms;
        while pretend::time().unwrap().1 < end {
            let was = [HANG, LET_GO].map(pretend::often);
            pretend::step(16.0);
            c.run(pretend::time().unwrap().1, body, false, |id| (id == 7).then_some(e));
            let is = [HANG, LET_GO].map(pretend::often);
            if is[0] > was[0] {
                change(e, |t| t.on = on);
            }
            if is[1] > was[1] {
                change(e, |t| t.on = Entity::default());
            }
        }
    }

    #[test]
    fn it_survives_the_trip_and_old_versions_pass_over_it() {
        for what in [None, Some((1, AT)), Some((u16::MAX, Place::default()))] {
            let p = pack(9, what);
            let (n, got) = unpack(&p).unwrap();
            assert_eq!((n, got.map(|g| g.0), p.len()), (9, what.map(|w| w.0), LONG));
            if let (Some(a), Some(b)) = (got, what) {
                assert!(distance(a.1.off, b.1.off) < 0.02 && distance(a.1.turn, b.1.turn) < 0.001);
            }
            assert!((0..p.len()).all(|n| unpack(&p[..n]).is_none()) && unpack(&[&p[..], &[0]].concat()).is_none());
            assert!(people::Crowd::decode(&p).is_none() && people::Hits::decode(&p).is_none());
        }
        assert!(unpack(&pack(1, Some((4, Place { off: [9.0, 0.0, 0.0], ..AT })))).is_none(), "nobody's arm is that long");
        assert!(newer(3, 3) && newer(1, 255) && !newer(255, 1) && !newer(2, 3));
    }

    #[test]
    fn who_is_carried_is_told_again_and_again_and_then_that_it_is_over() {
        let _game = pretend::start();
        let me = pretend::with(|w| w.me);
        let (e, other) = (body(0.5), body(1.0));
        let mut c = Carry::default();
        let mut told = |ms: f64| {
            let end = pretend::time().unwrap().1 + ms;
            let mut all = Vec::new();
            while pretend::time().unwrap().1 < end {
                pretend::step(16.0);
                all.extend(c.look(pretend::time().unwrap().1, me, |x| (x == e).then_some(7)));
            }
            all.iter().map(|p| unpack(p).unwrap().1.map(|w| w.0)).collect::<Vec<_>>()
        };
        assert!(told(1000.0).is_empty());
        change(other, |t| t.on = me);
        assert!(told(1000.0).is_empty(), "nobody the friend knows");
        change(e, |t| t.on = me);
        let said = told(2000.0);
        assert!((3..=5).contains(&said.len()) && said.iter().all(|s| *s == Some(7)), "{said:?}");
        change(e, |t| t.on = Entity::default());
        assert_eq!(told(3000.0).iter().filter(|s| s.is_none()).count(), usize::from(OVER_TIMES));
    }

    #[test]
    fn it_hangs_on_the_friend_until_they_put_it_down() {
        let _game = pretend::start();
        let (e, friend) = (body(1.0), pretend::add(Thing::default()));
        let mut c = Carry::default();
        c.hear(&pack(1, Some((7, AT))), pretend::time().unwrap().1);
        goes_on(&mut c, 500.0, e, friend, Some(friend));
        assert_eq!((hangs(e), c.held()[1], pretend::often(HANG)), (friend, Some(e), 1));
        c.hear(&pack(2, None), pretend::time().unwrap().1);
        c.hear(&pack(1, Some((7, AT))), pretend::time().unwrap().1);
        goes_on(&mut c, 1500.0, e, friend, Some(friend));
        assert_eq!((hangs(e), c.held()[1], pretend::often(HANG)), (Entity::default(), None, 1));
    }

    #[test]
    fn whatever_becomes_of_the_friend_it_is_let_go() {
        type End = fn(&mut Carry, Entity) -> Option<Entity>;
        let ends: [(&str, End); 4] = [
            ("silent", |_, f| Some(f)), ("left", |c, _| { c.stop(); None }), ("no character", |_, _| None),
            ("dead", |_, f| { change(f, |t| t.dead = true); Some(f) }),
        ];
        for (what, end) in ends {
            let _game = pretend::start();
            let (e, friend) = (body(1.0), pretend::add(Thing::default()));
            let mut c = Carry::default();
            c.hear(&pack(1, Some((7, AT))), pretend::time().unwrap().1);
            goes_on(&mut c, 500.0, e, friend, Some(friend));
            assert_eq!(hangs(e), friend, "{what}");
            let there = end(&mut c, friend);
            goes_on(&mut c, FRESH_MS + 1500.0, e, friend, there);
            assert_eq!((hangs(e), c.held()[1]), (Entity::default(), None), "{what}");
        }
    }

    #[test]
    fn nobody_up_or_far_off_is_hung_and_it_is_not_tried_for_ever() {
        type Change = fn(&mut Thing);
        let cases: [(&str, u32, Change); 4] = [
            ("up", 0, |t| t.dead = false), ("far off", 0, |t| t.pos[0] = 40.0), ("hangs elsewhere", 0, |t| t.on = Entity { lo: 5, hi: 5 }), ("the game never takes it", TRIES.into(), |_| {}),
        ];
        for (what, times, how) in cases {
            let _game = pretend::start();
            let (e, friend) = (body(1.0), pretend::add(Thing::default()));
            change(e, how);
            let mut c = Carry::default();
            for _ in 0..500 {
                pretend::step(16.0);
                let now = pretend::time().unwrap().1;
                c.hear(&pack(1, Some((7, AT))), now);
                c.run(now, Some(friend), false, |_| Some(e));
            }
            assert_eq!(pretend::often(HANG), times, "{what}");
        }
    }
}
