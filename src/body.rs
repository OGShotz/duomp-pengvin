use crate::cars::{STANDS, aboard::airborne};
use crate::exact::{Exact, Snap};
use crate::game::{self, Created, Creating, Entity, Need, Refused};
use crate::link::Id;
use crate::moves::{Control, Moves, Player};
use crate::motion::{CATCH_UP, LOST, Move, Route, decide_ahead, distance, stride, wrap};
use crate::state::{self, State};

const NEAR: f32 = 250.0;
const SEAT_NEAR: f32 = 120.0;
fn reach(exact: bool, hidden: bool) -> f32 {
    (if exact { NEAR } else { SEAT_NEAR }) - if hidden { 20.0 } else { 0.0 }
}
fn worth_making(range: f32, exact: bool, seat: bool) -> bool {
    range < if seat { NEAR } else { reach(exact, true) }
}
const UNSURE_MS: f64 = 3000.0;
const PLAIN_MS: f64 = 15_000.0;
/// A gap in what is told of their body this long is no reason to begin a scene.
const POSED_LATELY_MS: f64 = 5000.0;
const ANYONE_MS: f64 = 30_000.0;
const UNSEEN_MS: f64 = 8000.0;
const REST_MS: f64 = 300.0;
/// Turned less than this (radians) from where they face is as good as the same.
const EVEN: f32 = 0.01;

#[derive(Default)]
pub struct Body {
    pub who: Id,
    pub another: bool,
    missing: Option<f64>,
    refused: Option<Refused>,
    unknown_look: bool,
    unseen: Option<(f64, &'static str)>,
    pub feedback: crate::exact::Feedback,
    pub entity: Option<Entity>,
    pub doing: &'static str,
    /// The game draws them with the turns of their own bones (see [`crate::pose`]).
    pub posed: bool,
    posed_at: Option<f64>,
    pub tries: u32,
    pub jumps: u32,
    last_at: f64,
    creating: Option<Creating>,
    making_for: crate::cars::Wait,
    retry_at: f64,
    hidden: bool,
    walking: bool,
    settled: bool,
    route: Route,
    jumped_at: f64,
    sat: Option<(Entity, i32)>,
    out_until: f64,
    unsure: Option<f64>,
    dropping: f64,
    rest_until: f64,
    boarding: (Option<(Entity, i32)>, u32, f64),
    evict_at: f64,
    holding_on: bool,
    behind: Option<(f64, f32)>,
    pub lost: bool,
    over: bool,
    moved_at: f64,
    pub exact: Option<Exact>,
    snap: Snap,
    pub snaps: u32,
    pub nudges: u32,
    nudged: Option<[f32; 3]>,
    pub drift: (f32, u32),
    pub feet: crate::motion::Footwork,
    mirror: (f64, f32, f32),
    go: Option<(f64, [f32; 3], f32, u8)>,
    turning_since: f64,
    turn_asked: f64,
    far: bool,
    stuck: Stuck,
    pub missed: [u32; 3],
    pub moves: Player,
    pub look: Look,
    left: Left,
    stops: Stops,
    fall: crate::cars::air::Fall,
}

/// A car being brought to a stop before somebody is taken out of it: out of one that rolls, the game's physics
/// broke a moment later (FasterMP #857 and #945).
#[derive(Default)]
struct Stops {
    car: Option<(Entity, f64, f64, f64)>,
}

impl Stops {
    const MOST_MS: f64 = 1000.0;

    fn step(&mut self, now: f64, car: Entity, speed: f32, mine: bool) -> (bool, bool) {
        let (was, since, seen, told) = self.car.unwrap_or((car, now, now, f64::MIN));
        let (since, told) = if was == car && now - seen < 1000.0 { (since, told) } else { (now, f64::MIN) };
        if speed < STANDS || !mine && now - since >= Self::MOST_MS {
            self.car = None;
            return (true, false);
        }
        let tell = !mine && now - told >= 100.0;
        self.car = Some((car, since, now, if tell { now } else { told }));
        (false, tell)
    }

    fn may_get_out(&mut self, now: f64, car: Entity, me: Entity) -> bool {
        if airborne(car) {
            return true;
        }
        let (out, tell) = self.step(now, car, game::speed(car), game::in_seat(car, game::DRIVER) == Some(me));
        if tell && game::still(car) {
            game::push(car, [0.0; 3]);
        }
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    asked: u64,
    at: Option<f64>,
}

impl Look {
    const PACE_MS: f64 = 5000.0;

    fn again(&mut self, now: f64, has: u64, wants: u64) -> bool {
        if has == wants {
            self.asked = 0;
            return false;
        }
        if self.asked == wants || self.at.is_some_and(|t| now - t < Self::PACE_MS) {
            return false;
        }
        (self.asked, self.at) = (wants, Some(now));
        true
    }
}

/// Tells when a character knocked over in this game alone is to be made again where its player is: it can't be
/// moved while it lies, and one that stayed down kept its player out of sight for as long as it did (after
/// FasterMP's knockdown_step, puppets.rs, GPL-3.0-or-later). It goes over to the next body, as [`Look`] does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Left {
    since: Option<(f64, f64)>,
    at: Option<f64>,
}

impl Left {
    const PACE_MS: f64 = 12_000.0;
    const HEAR_MS: f64 = 500.0;

    fn due(&mut self, now: f64, down: bool, limp: bool, up: bool, off: f32) -> bool {
        if !down || !up {
            self.since = None;
            return false;
        }
        let (since, seen) = self.since.get_or_insert((now, now));
        if now - std::mem::replace(seen, now) > 1000.0 {
            *since = now;
        }
        let wait = if off > 2.5 { Self::HEAR_MS } else if limp { 2000.0 } else { 5000.0 };
        if now - *since < wait || self.at.is_some_and(|t| now - t < Self::PACE_MS) {
            return false;
        }
        (self.since, self.at) = (None, Some(now));
        true
    }
}

fn on_their_feet(f: &State, m: &Moves, heard: bool) -> bool {
    use crate::moves::Action as A;
    heard && f.flags & (state::DEAD | state::IN_VEHICLE | state::JUMPING) == 0
        && f.vel[2].abs() < 3.0
        && u64::from(m.time) + 1000 >= u64::from(f.time)
        && matches!(m.action, A::None | A::Crouch | A::Cover | A::Aim | A::Melee | A::HandsUp | A::Phone)
}

impl Body {
    pub fn of(who: Id) -> Body {
        Body { who, another: who > 1, exact: Exact::open(), ..Body::default() }
    }
    pub fn of_another() -> Body {
        Body { another: true, ..Body::default() }
    }

    pub fn unplaced(&self) {
        crate::exact::unwant_of(self.entity);
    }

    pub fn start_over(&mut self) -> Body {
        self.unplaced();
        let mut old = std::mem::take(self);
        old.drop_making();
        self.jumps = old.jumps + u32::from(old.lost);
        (self.exact, self.look, self.left, self.another, self.who) = (old.exact.take(), old.look, old.left, old.another, old.who);
        (self.missing, self.unseen) = (old.missing, old.unseen);
        old
    }

    pub fn drive(&mut self, now: f64, me: Entity, friend: Option<&State>, seat: Option<(Entity, i32)>, down: bool, m: &Moves, newest: Option<&State>) {
        if self.entity.is_some_and(|e| !game::alive(e)) {
            self.unplaced();
            *self = Body { doing: "lost it, making it again", jumps: self.jumps, snaps: self.snaps, exact: self.exact.take(), look: self.look, left: self.left, another: self.another, who: self.who, ..Body::default() };
        }
        self.watch_unseen(now, me, friend, seat);
        if let Some(c) = self.creating.take() {
            match c.poll() {
                Created::Waiting if self.making_for.over(now) => {
                    crate::cars::too_late(c, 0);
                    (self.doing, self.retry_at) = ("it never came, trying again", now + 5000.0);
                }
                Created::Waiting => self.creating = Some(c),
                Created::Failed => (self.doing, self.refused, self.retry_at) = ("the game said no", Some(Refused::Failed), now + 1000.0),
                Created::Done(e) => {
                    game::tame(e, me);
                    if self.missing.take().is_some_and(|t| now - t > UNSEEN_MS) {
                        game::note(&format!("body: player {} is here at last, after {} tries", self.who, self.tries));
                    }
                    (self.tries, self.refused) = (0, None);
                    (self.entity, self.hidden, self.settled, self.doing) = (Some(e), false, false, "created");
                    self.rest_until = now + REST_MS;
                }
            }
            return;
        }
        let dt = ((now - self.last_at) / 1000.0) as f32;
        self.last_at = now;
        if self.posed { self.posed_at = Some(now) }
        self.moves.whole = self.posed_at.is_some_and(|t| now - t < POSED_LATELY_MS);
        let ready = self.settled && !self.hidden && !down && seat.is_none() && !self.lost && now >= self.rest_until;
        if let Some(e) = self.entity
            && self.moves.scene(now, e, me, friend, m, ready)
        {
            self.unplaced();
            (self.walking, self.settled, self.go, self.behind, self.nudged) = (false, false, None, None, None);
            self.doing = self.moves.doing;
            self.lost |= self.moves.scene_stuck();
            return;
        }
        let Some(f) = friend else {
            if let Some(e) = self.entity.filter(|_| !self.hidden) {
                self.sat = None;
                self.let_go(e);
                self.moves.rest(e);
                if game::in_vehicle(e) {
                    if now >= self.moved_at + 1000.0 && game::vehicle_of(e).is_none_or(|car| self.stops.may_get_out(now, car, me)) {
                        self.moved_at = now;
                        game::get_out_now(e);
                    }
                    self.doing = "no friend, getting out";
                    return;
                }
                if !(game::in_air(e) || game::falling(e)) {
                    game::stand(e);
                }
                unseen(e, true);
                (self.hidden, self.walking, self.settled) = (true, false, false);
            }
            self.doing = "no friend";
            return;
        };
        if now < self.rest_until {
            return;
        }
        self.fall.step(now, f);
        let range = distance(f.pos, game::position(me));
        let near = range < NEAR;
        let left = near && !self.hidden && !down && !self.lost
            && self.entity.is_some_and(|e| self.left_lying(now, e, f, m, newest.is_some()));
        match self.entity {
            Some(e) if f.model != 0 && !self.hidden && !down && f.flags & state::IN_VEHICLE == 0 && !game::in_vehicle(e)
                && self.look.again(now, game::model(e), f.model) && game::person_model(f.model) =>
            {
                game::note(&format!("body: friend's look is now {:016X}, making it again", f.model));
                (self.lost, self.doing) = (true, "new look, making it again");
            }
            Some(_) if left => {
                self.unplaced();
                (self.lost, self.doing) = (true, "left lying, making it again");
            }
            Some(e) => {
                if down && !self.hidden && near {
                    (self.walking, self.settled, self.doing) = (false, false, "down");
                } else if !self.ride(now, e, me, f, seat, m) {
                    game::pass_through(e, me);
                    self.follow(now, dt, e, f, range, m, newest.unwrap_or(f));
                }
            }
            None if worth_making(range, self.exact.is_some(), seat.is_some()) && now >= self.retry_at => self.create(now, f),
            None => {}
        }
    }

    fn watch_unseen(&mut self, now: f64, me: Entity, friend: Option<&State>, seat: Option<(Entity, i32)>) {
        let why = friend.and_then(|f| {
            let riding = f.flags & state::IN_VEHICLE != 0;
            let range = distance(f.pos, game::position(me));
            match () {
                _ if range >= NEAR || riding && f.ride.is_none() => None,
                _ if self.entity.is_some() && (!self.hidden || riding && seat.is_some()) => None,
                _ if riding && seat.is_none() => Some("in a car this game doesn't show"),
                _ if range >= reach(self.exact.is_some(), true) => Some("too far away to be shown"),
                _ if self.entity.is_some() => Some("out of sight here"),
                _ => Some(""),
            }
        });
        match (why, &mut self.unseen) {
            (None, u) => *u = None,
            (Some(why), Some(u)) => u.1 = why,
            (Some(why), u) => *u = Some((now, why)),
        }
        if !(self.unseen.is_some_and(|u| u.1.is_empty()) || self.creating.is_some()) {
            self.missing = None;
        }
    }

    pub fn why_unseen(&self, now: f64) -> Option<String> {
        let (_, why) = self.unseen.filter(|u| now - u.0 >= UNSEEN_MS)?;
        if !why.is_empty() {
            return Some(why.into());
        }
        let tries = format!("tried {} time{}", self.tries, if self.tries == 1 { "" } else { "s" });
        Some(match self.refused {
            Some(Refused::Failed) if game::blind() => "the game doesn't answer what has to be known first. Starting it again helps".into(),
            Some(Refused::Failed) => format!("the game won't make them, {tries}"),
            Some(Refused::Full) => "the game has no room left for another person. Fewer cars and people from other mods helps".into(),
            Some(Refused::TooOften) => format!("made too often in a short time, waiting a moment, {tries}"),
            None if self.unknown_look => format!("their character isn't in this game, someone else is made instead, {tries}"),
            None => format!("still being made, {tries}"),
        })
    }

    fn left_lying(&mut self, now: f64, e: Entity, f: &State, m: &Moves, heard: bool) -> bool {
        let down = game::down(e);
        let (limp, off) = if down { (game::limp(e), distance(game::position(e), f.pos)) } else { (false, 0.0) };
        let up = down && !self.fall.on() && on_their_feet(f, m, heard) && !game::in_vehicle(e) && !game::carried(e);
        let due = self.left.due(now, down, limp, up, off);
        if due {
            game::note(&format!("body: lies here {off:.1} m from them while they are up, making it again"));
        }
        due
    }

    pub fn busy(&self) -> bool {
        self.creating.is_some()
    }

    pub fn drop_making(&mut self) {
        if let Some(c) = self.creating.take() {
            crate::cars::no_longer_wanted(c);
        }
    }

    pub fn swinging(&mut self) {
        self.unplaced();
        (self.walking, self.settled, self.doing, self.go) = (false, false, "swinging", None);
    }

    pub fn shown(&self) -> bool {
        self.entity.is_some() && !self.hidden
    }

    pub fn stray(&self, friend: Option<&State>) -> bool {
        let Some(f) = friend.filter(|f| f.flags & state::IN_VEHICLE == 0) else { return false };
        self.hidden && self.entity.is_some_and(|e| game::alive(e) && distance(game::position(e), f.pos) > SEAT_NEAR)
    }

    fn create(&mut self, now: f64, f: &State) {
        let waits = now - *self.missing.get_or_insert(now);
        self.unknown_look = !game::person_model(f.model);
        let model = if !self.unknown_look && waits < ANYONE_MS { f.model } else {
            crate::arms::told("friend's look isn't in this game", &format!("{:016X}, unknown {}, waited {waits:.0} ms", f.model, self.unknown_look));
            game::JASON
        };
        game::load_model(model);
        self.making_for = Default::default();
        self.tries += 1;
        self.retry_at = now + if self.tries < 100 { 100.0 } else { 2000.0 };
        let who = self.who;
        let look = || (waits < PLAIN_MS).then(|| crate::looks::friends(who, model)).flatten();
        match game::create_if(model, f.pos, f.heading, look, Need::Player) {
            Ok(c) => (self.creating, self.doing) = (Some(c), "creating"),
            Err(why) => {
                (self.refused, self.doing) = (Some(why), "the game may make nobody now");
                self.retry_at = now + 500.0;
            }
        }
    }

    pub fn give_up(&mut self) -> Option<Entity> {
        self.drop_making();
        let e = self.entity.take();
        if let Some(e) = e.filter(|e| game::alive(*e)) {
            self.let_go(e);
        }
        e
    }

    fn let_go(&mut self, e: Entity) {
        if std::mem::take(&mut self.holding_on) {
            game::holds_on(e, false);
            game::stays_in(e, false);
        }
    }

    fn ride(&mut self, now: f64, e: Entity, me: Entity, f: &State, seat: Option<(Entity, i32)>, m: &Moves) -> bool {
        let riding = f.flags & state::IN_VEHICLE != 0;
        if riding && seat.is_none() && self.sat.is_some_and(|(car, n)| game::alive(car) && !game::dead(car) && game::in_seat(car, n) == Some(e)
            && f.ride.as_ref().is_some_and(|r| r.model == game::model(car)))
        {
            if now - *self.unsure.get_or_insert(now) < UNSURE_MS {
                self.doing = "in a car, waiting for it";
                return true;
            }
        } else {
            self.unsure = None;
        }
        if let Some((car, n)) = seat.filter(|_| riding) {
            if self.sat != seat || game::in_seat(car, n) != Some(e) {
                if now < self.moved_at + 250.0 {
                    return self.sat == seat;
                }
                let far = distance(game::position(car), game::position(me));
                if far > SEAT_NEAR || !game::seats_people() || !game::seatable(car, n) {
                    return false;
                }
                if let Some(p) = game::in_seat(car, n).filter(|p| *p != e) {
                    if p != me && now >= self.evict_at && far < 40.0 && self.stops.may_get_out(now, car, me) {
                        game::get_out(p, car);
                        self.evict_at = now + 3000.0;
                    }
                    return false;
                }
                if self.boarding.0 != seat && !game::in_vehicle(e) && game::down(e) {
                    return true;
                }
                if self.boarding.0 != seat {
                    self.boarding = (seat, 0, now + REST_MS);
                    self.moves.rest(e);
                    if !game::in_vehicle(e) {
                        game::finish(e);
                    }
                }
                if now < self.boarding.2 || !game::steady(e) {
                    return true;
                }
                if self.hidden {
                    unseen(e, false);
                    self.hidden = false;
                }
                game::sit(e, car, n);
                self.boarding.1 += 1;
                self.boarding.2 = now + if self.boarding.1 < 5 { 500.0 } else { 5000.0 };
                (self.sat, self.moved_at) = (seat, now);
            }
            (self.walking, self.settled, self.doing) = (false, false, "in a car");
            if game::in_seat(car, n) == Some(e) {
                self.boarding.1 = 0;
                if !std::mem::replace(&mut self.holding_on, true) {
                    game::holds_on(e, true);
                    game::stays_in(e, true);
                }
                self.moves.ride(now, e, f, m);
            }
            return true;
        }
        self.boarding = (None, 0, 0.0);
        self.let_go(e);
        if let Some((car, _)) = self.sat.take().filter(|s| game::alive(s.0) && game::in_vehicle(e)) {
            self.dropping = if airborne(car) { now + 10_000.0 } else { 0.0 };
            let wanted = wants_in(me, car);
            crate::arms::told("the friend gets out here", if wanted { "at once, the player is beside it" } else { "climbing out" });
            if wanted || crate::cars::air::aloft(car) { game::get_out_now(e) } else { game::get_out(e, car) }
            (self.out_until, self.doing) = (now + if wanted { 500.0 } else { 2000.0 }, "getting out");
        }
        if !game::in_vehicle(e) {
            return false;
        }
        let hurry = self.out_until - now > 500.0 && game::entering(me).is_some_and(|(car, _)| game::vehicle_of(e) == Some(car));
        if now < self.out_until && !hurry {
            return true;
        }
        game::get_out_now(e);
        self.out_until = now + if hurry { 500.0 } else { 1000.0 };
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn follow(&mut self, now: f64, dt: f32, e: Entity, f: &State, range: f32, m: &Moves, newest: &State) {
        let near = range < reach(self.exact.is_some(), self.hidden);
        let hide = f.flags & state::IN_VEHICLE != 0 || !near;
        if hide != self.hidden {
            if hide && !game::in_vehicle(e) {
                self.moves.rest(e);
            }
            if !hide && distance(game::position(e), f.pos) > 1.5 {
                (self.lost, self.doing) = (true, "back, making it again");
                return;
            }
            unseen(e, hide);
            (self.hidden, self.walking, self.settled, self.behind) = (hide, false, false, None);
        }
        if hide {
            self.unplaced();
            self.doing = if near { "hidden: in a vehicle" } else { "hidden: far away" };
            return;
        }
        let here = game::position(e);
        // Given no orders and not made again: it falls too, and is kept beside them for as long as it isn't limp. The
        // game fails in an order to walk or stand to one who falls (FasterMP, world.rs, can_take_task). One just out of
        // an aircraft is on the way down before that can be seen of its owner.
        if self.fall.on() || now < self.dropping && (game::in_air(e) || game::falling(e)) {
            if game::down(e) { self.unplaced() } else if let Some(x) = self.exact.as_ref() { x.want(e, f.pos, f.vel, here, &mut self.feedback) }
            (self.walking, self.settled, self.doing, self.go, self.behind) = (false, false, "falling", None, None);
            return;
        }
        let off = distance(here, f.pos);
        // Never one that lies: moved then, the game takes the limp body's memory from under its own workers
        // (FasterMP, limp_guard.rs). It gets up by itself.
        if off > LOST && !game::down(e) {
            let (since, least) = self.behind.get_or_insert((now, off));
            if off < *least - 0.5 {
                (*since, *least) = (now, off);
            }
            let (wait, since) = if off > CATCH_UP { (250.0, *since) } else { (3000.0, *since) };
            if now - since > wait && !self.put(e, f.pos) {
                (self.lost, self.doing) = (true, "left behind, making it again");
                return;
            }
        } else {
            self.behind = None;
        }
        if range >= SEAT_NEAR && self.exact.is_some() {
            if !std::mem::replace(&mut self.far, true) {
                self.moves.rest(e);
            }
            if game::down(e) { self.unplaced() } else if let Some(x) = self.exact.as_ref() { x.want(e, f.pos, f.vel, here, &mut self.feedback) }
            (self.walking, self.settled, self.doing, self.go) = (false, false, "far away, only moved", None);
            return;
        }
        self.far = false;
        let control = self.moves.apply(now, dt, e, f, m);
        if crate::exact::Exact::broken() && self.exact.take().is_some() {
            game::note("exact friend position: the game refused a move, switched off");
        }
        if self.exact.is_some() {
            return self.mirrored(now, dt, e, here, f, control, range < SEAT_NEAR);
        } else {
            self.feet.stop();
        }
        match control {
            Control::Free => {}
            _ => {
                (self.walking, self.settled, self.doing) = (false, false, self.moves.doing);
                return;
            }
        }
        if let Some(was) = self.nudged.take() {
            self.drift = (self.drift.0 + distance(here, was), self.drift.1 + 1);
        }
        let calm = f.flags & state::JUMPING == 0 && now - self.jumped_at > 900.0 && f.vel[2].abs() < 1.5;
        let here = if calm && self.exact.is_some() && self.snap.due(now, off, f.vel[0].hypot(f.vel[1])) && self.put(e, f.pos) {
            self.snaps += 1;
            (self.walking, self.settled, self.behind) = (false, false, None);
            f.pos
        } else if let Some(to) = crate::motion::nudge(here, f.pos, f.vel, dt).filter(|_| calm && self.exact.is_some() && self.walking)
            && (game::still(e) || {
                self.missed[2] += u32::from(off > 1.0);
                false
            })
            && self.put(e, to)
        {
            self.nudges += 1;
            self.nudged = Some(to);
            to
        } else {
            if off > 1.0 && f.vel[0].hypot(f.vel[1]) > 1.0 {
                self.missed[usize::from(self.walking)] += u32::from(!self.walking || !calm);
            }
            here
        };
        if f.flags & state::JUMPING != 0 && now - self.jumped_at > 900.0 {
            game::jump(e);
            (self.jumped_at, self.walking, self.settled, self.doing) = (now, false, false, "jumping");
        }
        let what = decide_ahead(here, f, newest, if self.over { 0.3 } else { 0.5 });
        self.over = matches!(what, Move::Walk { .. }) && newest.vel[0].hypot(newest.vel[1]) <= 0.4;
        if now - self.jumped_at < 500.0 {
            return;
        }
        match what {
            Move::Jump => (self.walking, self.settled, self.doing) = (false, false, "far behind"),
            Move::Walk { .. } => {
                if !self.walking {
                    self.route.stop();
                }
                let step = self.route.follow(now, here, f, newest);
                if step.order && !game::walk(e, step.to, step.pace) {
                    self.route.stop();
                    return;
                }
                game::steer(e, step.heading, step.pace, stride(here, f, newest, step.pace));
                (self.walking, self.settled, self.doing) = (true, false, "walking");
            }
            Move::Stand { heading } => {
                if !self.settled {
                    game::steer(e, heading, 0.0, 1.0);
                    game::stand(e);
                }
                if wrap(game::heading(e) - heading).abs() > 0.35 {
                    game::face(e, heading);
                }
                (self.walking, self.settled, self.doing) = (false, true, "standing");
            }
        }
    }
}

impl Body {
    /// FasterMP's way (walk.rs, GPL-3.0-or-later; chosen 2026-12-21): the game runs the legs with a
    /// walk straight at a point 40 m ahead, never reached, so it never slows down or turns round as the
    /// old walk orders did; the gait is the one the other game says; the gap is closed a little each
    /// frame while the legs move, so the feet don't slide; put there at once only when far off.
    #[allow(clippy::too_many_arguments)]
    fn mirrored(&mut self, now: f64, dt: f32, e: Entity, here: [f32; 3], f: &State, control: Control, _close: bool) {
        let place = |b: &mut Body, to: [f32; 3], vel: [f32; 3]| {
            if let Some(x) = b.exact.as_ref() {
                x.want(e, to, vel, here, &mut b.feedback);
            }
        };
        if game::down(e) {
            self.unplaced();
            (self.walking, self.settled, self.doing, self.go) = (false, false, "knocked over here", None);
            return;
        }
        if control != Control::Free {
            if self.moves.hands_off { self.unplaced() } else { place(self, f.pos, f.vel) }
            (self.walking, self.settled, self.doing, self.go) = (false, false, self.moves.doing, None);
            return;
        }
        if f.flags & state::JUMPING != 0 && now - self.jumped_at > 900.0 {
            game::jump(e);
            (self.jumped_at, self.walking, self.settled, self.go) = (now, false, false, None);
        }
        if now - self.jumped_at < 500.0 {
            place(self, f.pos, f.vel);
            self.doing = "jumping";
            return;
        }
        let v = f.vel;
        let speed = v[0].hypot(v[1]);
        let said = state::gait_of(f.flags);
        let moving = said > 0 || speed > if self.walking { 0.3 } else { 0.5 };
        let off = distance(here, f.pos);
        let stuck = self.stuck.due(now, off);
        if stuck {
            self.snaps += 1;
            game::note(&format!("body: held up {off:.1} m away, put with them"));
        }
        let at_once = stuck || off > 6.0 + speed;
        if at_once {
            place(self, f.pos, f.vel);
            self.go = None;
        }
        if moving {
            let gait = if said > 0 { said } else { crate::motion::gait(speed, if self.walking { self.mirror.2 } else { 0.0 }).round().clamp(1.0, 3.0) as u8 };
            let travel = if speed > 0.2 { (-v[0]).atan2(v[1]) } else { f.heading };
            let dir = [-travel.sin(), travel.cos()];
            let lead = 0.12 + 0.025 * speed;
            let from = [f.pos[0] + v[0] * lead, f.pos[1] + v[1] * lead, f.pos[2]];
            let renew = match self.go {
                None => true,
                Some((at, start, was_dir, was_gait)) => {
                    let side = ((here[0] - start[0]) * was_dir.cos() + (here[1] - start[1]) * was_dir.sin()).abs();
                    let gone = distance(here, start);
                    now - at > 133.0 && (gait != was_gait || wrap(travel - was_dir).abs() > 0.175 || side > 1.5 || gone > 20.0)
                }
            };
            if renew {
                let to = [from[0] + dir[0] * 40.0, from[1] + dir[1] * 40.0, from[2]];
                if game::go_straight(e, to, f32::from(gait)) {
                    if self.go.is_none_or(|g| g.3 != gait) {
                        game::note(&format!("body: walking straight, gait {gait} at {speed:.1} m/s"));
                    }
                    self.go = Some((now, from, travel, gait));
                }
            }
            let blend = if speed < 1.5 { speed / 1.5 } else if speed < 5.0 { 1.0 + (speed - 1.5) / 3.5 } else { (2.0 + (speed - 5.0) / 2.0).min(3.0) };
            let behind = (f.pos[0] - here[0]) * dir[0] + (f.pos[1] - here[1]) * dir[1];
            let rate = if gait == 3 && behind > 0.8 { 1.15 } else { 1.0 };
            // Drawn with their own legs, they go sideways and backwards as they do over there.
            let heading = if self.posed || wrap(f.heading - travel).abs() < 1.05 { f.heading } else { travel };
            game::steer(e, heading, blend.max(1.0), rate);
            let turn = wrap(heading - game::heading(e));
            if self.posed {
                if turn.abs() > EVEN { game::face_at_once(e, heading) }
            } else if turn.abs() > 0.05 {
                let most = 12.57 * dt.clamp(0.0, 0.1).max(0.1);
                game::face(e, game::heading(e) + turn.clamp(-most, most));
            }
            if self.posed {
                // Their feet are where theirs are, so nothing slides when the body is right where theirs is.
                if !at_once { place(self, f.pos, f.vel) }
            } else if let Some(to) = crate::motion::trim(here, f.pos, dt).filter(|_| !at_once) {
                place(self, to, [0.0; 3]);
            } else if !at_once {
                self.unplaced();
            }
            self.mirror = (now, heading, f32::from(gait));
            (self.walking, self.settled, self.doing) = (true, false, "walking straight, mirrored");
        } else {
            if !self.settled {
                game::note("body mirrored: standing");
                game::steer(e, f.heading, 0.0, 1.0);
                game::stand(e);
                self.turning_since = now;
                self.go = None;
            }
            place(self, f.pos, [0.0; 3]);
            // Turning on the spot as FasterMP does: the wanted heading first, the game's own turn after a
            // moment, and set outright only if that hasn't done it.
            let off_by = wrap(f.heading - game::heading(e)).abs();
            if self.posed {
                if off_by > EVEN { game::face_at_once(e, f.heading) }
                self.turning_since = now;
            } else if off_by > 0.35 {
                let waited = now - self.turning_since;
                game::steer(e, f.heading, 0.0, 1.0);
                if waited > 400.0 {
                    game::face(e, f.heading);
                } else if waited > 170.0 && self.turn_asked < self.turning_since {
                    game::achieve_heading(e, f.heading);
                    self.turn_asked = now;
                }
            } else {
                self.turning_since = now;
            }
            (self.walking, self.settled, self.doing) = (false, true, "standing, mirrored");
        }
    }

    fn put(&mut self, e: Entity, pos: [f32; 3]) -> bool {
        if !game::still(e) || game::down(e) {
            return false;
        }
        match self.exact.as_ref().map(|x| x.place(e, pos, true)) {
            Some(Ok(true)) => true,
            Some(Err(())) => {
                self.exact = None;
                game::note("exact friend position: the game refused a move, switched off");
                false
            }
            _ => false,
        }
    }
}

#[derive(Default)]
struct Stuck(Option<(f64, f32)>);

impl Stuck {
    const FAR: f32 = 1.5;
    const WAIT_MS: f64 = 700.0;

    fn due(&mut self, now: f64, off: f32) -> bool {
        if off <= Self::FAR {
            self.0 = None;
            return false;
        }
        let (since, least) = self.0.get_or_insert((now, off));
        if off < *least - 0.3 {
            (*since, *least) = (now, off);
        }
        let due = now - *since > Self::WAIT_MS;
        if due {
            self.0 = None;
        }
        due
    }
}

fn wants_in(me: Entity, car: Entity) -> bool {
    game::entering(me).is_some_and(|c| c.0 == car) || !game::in_vehicle(me) && distance(game::position(me), game::position(car)) < 8.0
}

fn unseen(e: Entity, on: bool) {
    game::show(e, !on);
    game::keep_there(e, on);
}

#[cfg(test)]
mod tests {
    use super::{Body, Entity, Refused, Left, STANDS, Stops, Look, Stuck, on_their_feet, reach, worth_making};
    use crate::game::pretend::{self, Thing};
    use crate::moves::{Action, Moves};
    use crate::state::{self, State};

    const LUCIA: u64 = 1;
    const JASON: u64 = 2;

    #[test]
    fn five_players_figures_are_made_and_one_made_again_leaves_the_others_alone() {
        let _game = pretend::start();
        let me = pretend::with(|w| w.me);
        let mut all: Vec<(Body, State)> = (1..=5u8).map(|who| {
            (Body { who, ..Body::of_another() }, State { model: 2000 + u64::from(who % 2), pos: [f32::from(who) * 3.0, 0.0, 0.0], health: 100, ..State::default() })
        }).collect();
        let go = |all: &mut Vec<(Body, State)>, ms: f64| {
            for _ in 0..(ms / 16.0) as u32 {
                pretend::step(16.0);
                crate::game::new_frame();
                let now = pretend::time().unwrap().1;
                all.iter_mut().for_each(|(b, f)| b.drive(now, me, Some(f), None, false, &Moves::default(), Some(f)));
                crate::game::held_calls();
            }
        };
        go(&mut all, 3000.0);
        let made: Vec<Entity> = all.iter().map(|b| b.0.entity.expect("made")).collect();
        assert!(all.iter().all(|b| b.0.shown() && b.0.why_unseen(1e9).is_none()));
        assert!(made.iter().enumerate().all(|(i, e)| !made[..i].contains(e)));
        let old = all[2].0.start_over();
        assert_eq!((old.entity, all[2].0.who, all[2].0.entity), (Some(made[2]), 3, None));
        go(&mut all, 3000.0);
        for (i, b) in all.iter().enumerate() {
            assert_eq!(b.0.entity == Some(made[i]), i != 2);
        }
        assert_eq!(pretend::with(|w| w.odd.clone()), Default::default());
    }

    #[test]
    fn one_whose_whole_body_is_shown_begins_no_scene_nor_in_a_short_gap() {
        let _game = pretend::start();
        let f = State { model: 2000, pos: [5.0, 0.0, 0.0], health: 100, ..State::default() };
        let mut b = Body { who: 3, ..Body::default() };
        frames(&mut b, &f, None, 1000.0);
        assert!(!b.moves.whole, "nothing was told of their body");
        b.posed = true;
        frames(&mut b, &f, None, 100.0);
        assert!(b.moves.whole);
        b.posed = false;
        frames(&mut b, &f, None, 4000.0);
        assert!(b.moves.whole, "a gap on the line");
        frames(&mut b, &f, None, 2000.0);
        assert!(!b.moves.whole, "it stopped: scenes are all there is");
    }

    #[test]
    fn why_a_player_near_by_is_not_seen_is_said_in_words_after_some_seconds() {
        let _game = pretend::start();
        let on_foot = State { model: 2000, pos: [5.0, 0.0, 0.0], health: 100, ..State::default() };
        let why = |b: &Body| b.why_unseen(pretend::time().unwrap().1);
        let mut b = Body { who: 3, ..Body::default() };
        let on_rails = State { flags: state::IN_VEHICLE, ..on_foot.clone() };
        frames(&mut b, &on_rails, None, 20_000.0);
        assert_eq!(why(&b), None, "nobody is shown in a train");
        let rides = State { ride: Some(crate::state::Ride { model: 77, ..Default::default() }), ..on_rails };
        frames(&mut b, &rides, None, 5000.0);
        assert_eq!(why(&b), None, "not at once");
        frames(&mut b, &rides, None, 5000.0);
        assert!(why(&b).is_some_and(|w| w.contains("in a car")), "{:?}", why(&b));
        frames(&mut b, &on_foot, None, 6000.0);
        assert!(why(&b).is_none() && b.shown(), "{}", b.doing);
        let mut b = Body { who: 3, ..Body::default() };
        frames(&mut b, &State { pos: [180.0, 0.0, 0.0], ..on_foot.clone() }, None, 9000.0);
        assert!(why(&b).is_some_and(|w| w.contains("too far")), "{:?}", why(&b));
        frames(&mut b, &State { pos: [900.0, 0.0, 0.0], ..on_foot.clone() }, None, 9000.0);
        assert_eq!(why(&b), None);
        let mut b = Body { who: 3, unseen: Some((0.0, "")), tries: 4, ..Body::default() };
        for (refused, says) in [(Refused::Full, "no room"), (Refused::TooOften, "too often"), (Refused::Failed, "won't make")] {
            b.refused = Some(refused);
            assert!(b.why_unseen(9000.0).is_some_and(|w| w.contains(says)));
        }
        (b.refused, b.unknown_look) = (None, true);
        assert!(b.why_unseen(9000.0).is_some_and(|w| w.contains("isn't in this game") && w.contains("tried 4 times")));
    }

    #[test]
    fn one_who_never_comes_is_made_plainly_and_at_last_as_someone_every_game_has() {
        let _game = pretend::start();
        let f = State { model: 2000, pos: [5.0, 0.0, 0.0], health: 100, ..State::default() };
        for (waited, model) in [(0.0, 2000), (super::PLAIN_MS + 1000.0, 2000), (super::ANYONE_MS + 1000.0, crate::game::JASON)] {
            let now = pretend::time().unwrap().1;
            let mut b = Body { who: 2, missing: Some(now - waited), unseen: Some((now - waited, "")), ..Body::default() };
            frames(&mut b, &f, None, 1000.0);
            assert_eq!(crate::game::model(b.entity.expect("made")), model, "after {waited}");
            assert!(b.missing.is_none() && b.tries == 0);
        }
    }

    fn pilot() -> (Body, Entity, Entity, State) {
        let car = pretend::add(Thing { car: true, model: 50, pos: [20.0, 0.0, 100.0], air: true, ..Thing::default() });
        let e = pretend::add(Thing { model: 2000, pos: [20.0, 0.0, 100.0], ..Thing::default() });
        pretend::with(|w| w.all.get_mut(&car).unwrap().seats[0] = e);
        let ride = state::Ride { model: 50, pos: [20.0, 0.0, 100.0], seat: -1, ..state::Ride::default() };
        let f = State { model: 2000, pos: ride.pos, flags: state::IN_VEHICLE, ride: Some(ride), ..State::default() };
        let mut b = Body { entity: Some(e), ..Body::default() };
        frames(&mut b, &f, Some((car, -1)), 500.0);
        assert_eq!(b.sat, Some((car, -1)));
        (b, e, car, f)
    }

    fn frames(b: &mut Body, f: &State, seat: Option<(Entity, i32)>, ms: f64) {
        let me = pretend::with(|w| w.me);
        for _ in 0..(ms / 16.0) as u32 {
            pretend::step(16.0);
            crate::game::new_frame();
            let now = pretend::time().unwrap().1;
            b.drive(now, me, Some(f), seat, false, &Moves::default(), Some(f));
            crate::game::held_calls();
        }
    }

    #[test]
    fn a_pilot_stays_in_the_seat_while_their_helicopter_is_out_of_reach_for_a_moment() {
        let _game = pretend::start();
        let (mut b, e, car, f) = pilot();
        frames(&mut b, &f, None, 1000.0);
        assert!(pretend::with(|w| w.left.is_empty() && w.all[&car].seats[0] == e));
        frames(&mut b, &f, Some((car, -1)), 1000.0);
        assert!(pretend::with(|w| w.left.is_empty() && w.odd.is_empty()));
        let other = State { ride: Some(state::Ride { model: 51, ..f.ride.clone().unwrap() }), ..f };
        frames(&mut b, &other, None, 500.0);
        assert_eq!(pretend::with(|w| w.left.len()), 1);
    }

    #[test]
    fn who_jumps_from_a_helicopter_is_out_at_once_and_told_nothing_on_the_way_down() {
        let _game = pretend::start();
        let (mut b, e, _, f) = pilot();
        let falls = State { flags: 0, ride: None, vel: [0.0, 0.0, -1.0], ..f };
        frames(&mut b, &falls, None, 2000.0);
        assert_eq!(pretend::with(|w| w.left.clone()), [(e, 16)], "no climbing out up there");
        assert_eq!(pretend::with(|w| w.odd.clone()), Default::default());
        assert_eq!(b.doing, "falling");
        pretend::with(|w| w.all.get_mut(&e).unwrap().air = false);
        frames(&mut b, &State { vel: [0.0; 3], ..falls }, None, 1000.0);
        assert_eq!(b.doing, "standing");
    }

    #[test]
    fn nobody_is_put_into_a_wreck_or_a_seat_that_is_not_there() {
        let _game = pretend::start();
        for (what, dead, model, seat) in [("a wreck", true, 50, -1), ("a trailer", false, pretend::TRAILER, -1), ("a car", false, 50, 5), ("a bus", false, pretend::BUS, 5)] {
            let car = pretend::add(Thing { car: true, dead, model, ..Thing::default() });
            let e = pretend::add(Thing { model: 2000, ..Thing::default() });
            let ride = state::Ride { model, seat: seat as i8, ..state::Ride::default() };
            let f = State { model: 2000, flags: state::IN_VEHICLE, ride: Some(ride), ..State::default() };
            let mut b = Body { entity: Some(e), ..Body::default() };
            frames(&mut b, &f, Some((car, seat)), 1500.0);
            assert_eq!((crate::game::in_seat(car, seat) == Some(e), b.hidden), (what == "a bus", what != "a bus"), "{what}");
        }
    }

    #[test]
    fn everyone_in_a_bus_is_seen() {
        let _game = pretend::start();
        let bus = pretend::add(Thing { car: true, model: pretend::BUS, ..Thing::default() });
        let e = pretend::add(Thing::default());
        crate::game::sit(e, bus, 12);
        assert_eq!(crate::game::everyone_in(bus), [e]);
        assert_eq!(crate::game::ride(e), Some((bus, 12)));
    }

    #[test]
    fn a_new_look_is_seen_on_every_player_and_again_when_picked_again() {
        let (mut two, mut three) = (Look::default(), Look::default());
        assert!(!two.again(0.0, JASON, JASON) && !three.again(0.0, JASON, JASON));
        assert!(two.again(10.0, JASON, LUCIA));
        assert!(three.again(20.0, JASON, LUCIA), "the same look on another player");
        assert!(!two.again(500.0, LUCIA, LUCIA));
        assert!(two.again(9000.0, LUCIA, JASON));
        assert!(!two.again(9500.0, JASON, JASON));
        assert!(two.again(20_000.0, JASON, LUCIA));
    }

    #[test]
    fn a_look_this_game_cannot_make_is_tried_once_and_changes_are_paced() {
        let mut b = Body::default();
        let mut tries = 0;
        for frame in 0..36_000 {
            if b.look.again(f64::from(frame) * 16.7, JASON, 99) {
                tries += 1;
                b.lost = true;
                let old = b.start_over();
                assert!(old.lost && !b.lost);
            }
        }
        assert_eq!((tries, b.jumps), (1, 1));
        let (mut l, mut has, mut tries) = (Look::default(), JASON, 0);
        for frame in 0..3600 {
            let wants = if frame < 3000 { 1 + frame / 7 % 5 } else { 9 };
            if l.again(frame as f64 * 16.7, has, wants) {
                (has, tries) = (wants, tries + 1);
            }
        }
        assert!((9..=13).contains(&tries), "{tries}");
        assert_eq!(has, 9);
    }

    fn due_at(left: &mut Left, from: f64, for_ms: f64, how: &dyn Fn(f64) -> (bool, bool, bool, f32)) -> Option<f64> {
        (0..(for_ms / 16.0) as u32).map(|i| f64::from(i) * 16.0).find(|t| {
            let (down, limp, up, off) = how(*t);
            left.due(from + t, down, limp, up, off)
        })
    }

    #[test]
    fn a_friend_knocked_over_here_alone_is_made_again_where_they_are() {
        let run = |how: &dyn Fn(f64) -> (bool, bool, bool, f32)| due_at(&mut Left::default(), 0.0, 20_000.0, how);
        assert!(run(&|t| (true, true, true, t as f32 * 0.006)).is_some_and(|t| (500.0..600.0).contains(&t)));
        assert!(run(&|_| (true, true, true, 0.5)).is_some_and(|t| (2000.0..2050.0).contains(&t)));
        assert_eq!(run(&|t| (t < 3500.0, t < 1800.0, true, 0.5)), None, "it got up by itself");
        assert!(run(&|t| (true, t < 1000.0, true, 0.5)).is_some_and(|t| (5000.0..5050.0).contains(&t)), "stuck getting up");
        assert_eq!(run(&|_| (true, true, false, 9.0)), None);
        assert_eq!(run(&|_| (false, false, true, 9.0)), None);
        assert_eq!(run(&|t| (true, true, t < 300.0, 4.0)), None);
    }

    #[test]
    fn it_is_made_again_at_most_every_twelve_seconds_for_each_player() {
        let (mut b, mut other, mut times) = (Body::default(), Body::default(), Vec::new());
        for frame in 0..3750 {
            let now = f64::from(frame) * 16.0;
            if b.left.due(now, true, true, true, 6.0) {
                times.push(now);
                b.lost = true;
                b.start_over();
            }
        }
        assert_eq!(times.len(), 5, "{times:?}");
        assert!(times.windows(2).all(|w| w[1] - w[0] >= Left::PACE_MS));
        assert!(due_at(&mut other.left, 60_000.0, 1000.0, &|_| (true, true, true, 6.0)).is_some());
    }

    #[test]
    fn a_car_stands_before_anybody_is_taken_out_of_it_or_a_second_goes_by() {
        let car = |n| Entity { lo: n, hi: 1 };
        let run = |speed: &dyn Fn(f64) -> f32, mine| {
            let (mut s, mut told) = (Stops::default(), 0);
            let out = (0..600).map(|i| f64::from(i) * 16.0).find(|t| {
                let (out, tell) = s.step(*t, car(1), speed(*t), mine);
                told += i32::from(tell);
                out
            });
            (out, told)
        };
        assert_eq!(run(&|_| 0.0, false), (Some(0.0), 0));
        let (out, told) = run(&|t| if t < 300.0 { 9.0 } else { 0.1 }, false);
        assert!(out.is_some_and(|t| (300.0..320.0).contains(&t)) && (2..5).contains(&told), "{out:?} {told}");
        for speed in [9.0, f32::NAN] {
            assert!(run(&|_| speed, false).0.is_some_and(|t| (1000.0..1020.0).contains(&t)));
        }
        assert_eq!(run(&|_| 9.0, true), (None, 0));
        assert!(run(&|t| if t < 5000.0 { STANDS } else { 0.0 }, true).0.is_some_and(|t| t >= 5000.0));
        let mut s = Stops::default();
        assert_eq!(s.step(0.0, car(1), 9.0, false), (false, true));
        assert_eq!(s.step(990.0, car(1), 9.0, false), (false, true));
        assert_eq!(s.step(1001.0, car(2), 9.0, false), (false, true));
        assert_eq!(s.step(9000.0, car(2), 9.0, false), (false, true));
    }

    #[test]
    fn someone_far_off_is_not_made_over_and_over_unseen() {
        let run = |off: &dyn Fn(f32) -> f32, exact: bool| {
            let (mut body, mut made, mut shown) = (None::<(f32, bool)>, 0, 0);
            for i in 0..3750 {
                let at = off(i as f32 * 0.016);
                body = match body {
                    None if worth_making(at, exact, false) => {
                        made += 1;
                        Some((at, false))
                    }
                    Some((was, true)) if (at - was).abs() > 40.0 => None, // out of a hidden one's reach
                    Some((was, hidden)) => {
                        let hide = at >= reach(exact, hidden);
                        Some((if hide { was } else { at }, hide))
                    }
                    None => None,
                };
                shown += u32::from(body.is_some_and(|b| !b.1));
            }
            (made, shown)
        };
        let about = |t: f32| 197.0 + 48.0 * (t * 0.35).cos();
        assert_eq!(run(&about, false), (0, 0));
        assert!(matches!(run(&about, true), (1, 3500..)));
        assert_eq!(run(&|t| 105.0 + 10.0 * t.sin(), false).0, 1);
        assert!(run(&|t| 300.0 - 5.0 * t, false).1 > 1000);
        assert!(worth_making(200.0, false, true) && !worth_making(260.0, true, true));
    }

    #[test]
    fn time_nobody_looked_doesnt_count_as_lying() {
        let mut l = Left::default();
        assert!(!l.due(0.0, true, true, true, 0.5));
        assert!(!l.due(9000.0, true, true, true, 0.5), "a scene, or a pause");
        assert!(due_at(&mut l, 9016.0, 3000.0, &|_| (true, true, true, 0.5)).is_some_and(|t| t > 1900.0));
    }

    #[test]
    fn only_someone_known_to_be_on_their_feet_counts_as_up() {
        let f = |flags| State { time: 5000, flags, ..State::default() };
        let m = |action| Moves { time: 4950, action, ..Moves::default() };
        assert!(on_their_feet(&f(0), &m(Action::None), true) && on_their_feet(&f(0), &m(Action::Melee), true));
        for flag in [state::DEAD, state::IN_VEHICLE, state::JUMPING] {
            assert!(!on_their_feet(&f(flag), &m(Action::None), true));
        }
        for a in [Action::Ragdoll, Action::Fall, Action::Climb, Action::Ladder, Action::Swim, Action::Dive, Action::SkyDive, Action::Parachute, Action::Scenario] {
            assert!(!on_their_feet(&f(0), &m(a), true), "{a:?}");
        }
        assert!(!on_their_feet(&f(0), &Moves::default(), true) && !on_their_feet(&f(0), &m(Action::None), false));
        assert!(!on_their_feet(&State { vel: [0.0, 0.0, f32::NAN], ..f(0) }, &m(Action::None), true));
    }

    #[test]
    fn only_a_body_that_gets_no_closer_is_put_there() {
        let run = |off: &dyn Fn(f64) -> f32| {
            let mut s = Stuck::default();
            (0..200).map(|i| f64::from(i) * 16.0).find(|t| s.due(*t, off(*t)))
        };
        assert!(run(&|_| 3.0).is_some_and(|t| t < 800.0), "against a wall");
        assert!(run(&|t| 2.0 + t as f32 * 0.004).is_some(), "left behind");
        assert!(run(&|t| (6.0 - t as f32 * 0.002).max(0.2)).is_none(), "catching up");
        assert!(run(&|_| 1.4).is_none(), "near enough");
    }
}
