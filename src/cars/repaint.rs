use super::*;
use crate::paint::Likeness;

const UP_THERE: f32 = 50.0;
const COMES_MS: f64 = 15_000.0;
const FITTED_MS: f64 = 20_000.0;
const BETWEEN_MS: f64 = 10_000.0;
const TRIES: u8 = 3;
const NEAR: f32 = 120.0;
const BEHIND: f32 = 400.0;
const VEIL_MS: f64 = 2000.0;
const CROWDED_MS: f64 = 1500.0;
const CLEAR: f32 = 5.0;
const ASK_MS: f64 = 200.0;
const STOOD_MS: f64 = 600.0;
const RESTS_MS: f64 = 2500.0;
const TREMBLES: [f32; 2] = [0.1, 3.0];

struct Spare {
    wheels: Wheels,
    sum: u32,
    since: f64,
    away: bool,
}

#[derive(Default)]
pub(super) struct Repaint {
    spare: Option<Spare>,
    veil: Option<f64>,
    at: Option<([f32; 3], [f32; 3])>,
    pub(super) taken: Option<Entity>,
    known: Option<u64>,
    fitted: bool,
    next: f64,
    tries: (u32, u8),
    why: &'static str,
    asked: f64,
    stood: Option<(Entity, [f32; 3], f64)>,
    done: Vec<Entity>,
}

impl Repaint {
    pub(super) fn spare(&self) -> Option<Entity> {
        self.spare.as_ref().filter(|s| s.away)?.wheels.entity
    }
    pub(super) fn all(&self) -> impl Iterator<Item = Entity> + '_ {
        self.spare.iter().filter_map(|s| s.wheels.entity).chain(self.done.iter().copied())
    }
    pub(super) fn has(&self, e: Entity) -> bool {
        self.all().any(|o| o == e)
    }
    pub(super) fn veiled(&self) -> bool {
        self.veil.is_some()
    }
    pub(super) fn throw(&mut self, e: Option<Entity>) {
        self.done.extend(e);
    }

    pub(super) fn stop(&mut self) -> bool {
        self.drop_spare();
        self.fitted = false;
        self.veil.take().is_some()
    }

    fn drop_spare(&mut self) -> bool {
        let Some(s) = self.spare.take() else { return false };
        self.done.extend(s.wheels.give_up());
        true
    }

    pub(super) fn empty(&mut self, bin: &mut Bin) {
        self.done.drain(..).for_each(|e| bin.add(e, true));
    }

    fn say(&mut self, why: &'static str) {
        if std::mem::replace(&mut self.why, why) != why && !why.is_empty() {
            game::note(&format!("repaint: {why}"));
        }
    }

    fn failed(&mut self, now: f64, why: &'static str) {
        let sum = self.spare.as_ref().map_or(self.tries.0, |s| s.sum);
        self.drop_spare();
        self.tries = (sum, if self.tries.0 == sum { self.tries.1 + 1 } else { 1 });
        self.next = now + BETWEEN_MS * f64::from(self.tries.1);
        self.why = "";
        game::note(&format!("repaint: given up, time {} for this look: {why}", self.tries.1));
    }
}

impl FriendCar {
    pub(super) fn behind_the_veil(&mut self, now: f64, e: Entity, ride: &Ride, stands: bool) -> bool {
        let r = &mut self.repaint;
        r.at = Some((ride.pos, ride.rot));
        if r.veil.is_none() {
            if stands || !self.ours || self.borrowed.is_some() || self.wheels.fresh.is_none() || r.known != Some(self.wheels.model) || !ready(e) || !self.wheels.rested(now, e) {
                return false;
            }
            game::put_away(e, true);
            (r.veil, r.fitted) = (Some(now), false);
            return true;
        }
        !self.unveiled(now)
    }

    fn unveiled(&mut self, now: f64) -> bool {
        let Some(since) = self.repaint.veil else { return true };
        let Some(e) = self.entity().filter(|e| game::alive(*e)) else {
            self.repaint.veil = None;
            return true;
        };
        let r = &self.repaint;
        if !r.fitted && r.known.is_some() && now - since < VEIL_MS || crate::paint::busy(e) || !ready(e) {
            return false;
        }
        let hit = game::collided(e) && !game::asleep(e);
        if hit && now - since < VEIL_MS + 2.0 * CROWDED_MS {
            return false;
        }
        let from = game::position(e);
        let (to, rot) = r.at.unwrap_or((from, game::rotation(e)));
        places::look();
        let late = now - since >= VEIL_MS + CROWDED_MS;
        let reach = if late { STANDING } else { CLEAR };
        let clear = |at: [f32; 3]| !places::crowded(e, &[at], reach) && game::player().is_none_or(|p| distance(game::position(p), at) >= CLEAR);
        if !clear(to) && !late {
            return false;
        }
        if !clear(to) && self.ridden.is_none_or(|r| now - r.0 > 200.0) {
            self.leave();
            return true;
        }
        if !hit && (clear(to) || !clear(from)) {
            if distance(from, to) > 0.05 {
                game::place(e, to);
            }
            if spin_needed(game::rotation(e), rot) {
                game::rotate(e, rot);
            }
        }
        game::note(&format!("repaint: a new copy is seen after {:.0} ms, like theirs: {}", now - since, r.fitted));
        self.repaint.veil = None;
        game::put_away(e, false);
        self.wheels.fresh = Some(now);
        true
    }

    pub(super) fn look_behind_the_veil(&mut self, now: f64, mine: Option<(Entity, i32)>) {
        if self.repaint.veiled() && self.ridden.is_none_or(|r| now - r.0 > 200.0) {
            self.repaint.known = None;
            if self.unveiled(now) {
                self.wheels.fresh = None;
            }
        }
        if let Some(e) = self.entity().filter(|e| !self.ours && mine == Some((*e, DRIVER))) {
            self.repaint.taken = Some(e);
        }
    }

    pub fn as_it_is(&mut self) {
        (self.repaint.known, self.repaint.fitted) = (None, false);
        if self.repaint.drop_spare() {
            self.repaint.say("no longer wanted");
        }
        self.repaint.why = "";
    }

    pub fn repaint(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, ride: Option<&Ride>, figure: Option<Entity>, known: Option<u64>, like: &dyn Fn(Entity) -> Option<Likeness>) {
        let Some(r) = ride.filter(|r| !r.yours && i32::from(r.seat) == DRIVER && self.borrowed.is_none()) else { return self.as_it_is() };
        self.repaint.known = known;
        let old = self.entity().filter(|e| self.ours && game::alive(*e) && self.wheels.model == r.model);
        let is = old.and_then(like);
        self.repaint.fitted = is.is_some_and(|l| l.done);
        let (Some(old), false) = (old, self.repaint.veiled()) else {
            self.repaint.drop_spare();
            return;
        };
        let Some(is) = is else { return };
        if is.done {
            if self.repaint.drop_spare() {
                self.repaint.say("theirs is right by now");
            }
            return;
        }
        let Some(off) = is.off.filter(|n| *n > 0) else { return };
        let far = distance(game::position(me), r.pos);
        let p = &mut self.repaint;
        let Some(s) = &mut p.spare else {
            if is.steady && now >= p.next && far < NEAR && !(p.tries.0 == is.sum && p.tries.1 >= TRIES) {
                p.spare = Some(Spare { wheels: Wheels { preset: self.wheels.preset, ..Wheels::default() }, sum: is.sum, since: now, away: false });
                p.say("");
                game::note(&format!("repaint: {off} parts of the friend's car {:016X} are other ones, making it anew", r.model));
            }
            return;
        };
        if s.sum != is.sum {
            (s.sum, s.since) = (is.sum, now);
        }
        let Some(new) = s.wheels.entity else {
            if now - s.since > COMES_MS {
                return p.failed(now, "it never came");
            }
            s.wheels.make(now, r.model, [r.pos[0], r.pos[1], r.pos[2] + UP_THERE], r.rot[2]);
            return;
        };
        if !game::alive(new) {
            return p.failed(now, "the game took it away");
        }
        if !s.away {
            if s.wheels.rested(now, new) {
                game::put_away(new, true);
                game::note(&format!("repaint: the new one is there after {:.0} ms", now - s.since));
                (s.away, s.since) = (true, now);
            }
            return;
        }
        if distance(game::position(new), r.pos) > BEHIND {
            p.drop_spare();
            p.next = now + BETWEEN_MS / 2.0;
            return p.say("left behind");
        }
        let Some(fit) = like(new).filter(|l| l.done) else {
            if now - s.since > FITTED_MS {
                return p.failed(now, "its parts never came");
            }
            if now >= p.asked {
                p.asked = now + 1000.0;
                crate::arms::told("repaint: being fitted", &format!("{:.0} ms, {:?}, stands {}, still {}, in use {}, speed {:.2}", now - s.since, like(new), ready(new), game::still(new), in_use(new), game::speed(new)));
            }
            return;
        };
        if fit.off.is_none_or(|n| n >= off) {
            p.failed(now, "it comes no nearer than the one there");
            p.tries.1 = TRIES;
            return;
        }
        if !is.steady {
            return p.say("waits: they go on changing it");
        }
        if now - p.asked < ASK_MS {
            return;
        }
        p.asked = now;
        let at = game::position(old);
        if p.stood.is_none_or(|(e, was, _)| e != old || distance(was, at) > TREMBLES[0]) {
            p.stood = Some((old, at, now));
        }
        let rests = p.stood.is_some_and(|s| now - s.2 >= RESTS_MS);
        if let Some(why) = held(old, new, mine, figure, r, far, rests) {
            return p.say(why);
        }
        if p.stood.is_some_and(|s| now - s.2 < STOOD_MS) || game::speed(old) > TREMBLES[1] {
            crate::arms::told("repaint: not standing yet", &format!("speed {:.2}, theirs {:.2}", game::speed(old), distance(r.vel, [0.0; 3])));
            return;
        }
        self.change_places(now, old, new, figure, off, fit.off.unwrap_or(0));
    }

    fn change_places(&mut self, now: f64, old: Entity, new: Entity, figure: Option<Entity>, was: usize, off: usize) {
        let (pos, rot) = (game::position(old), game::rotation(old));
        game::put_away(old, true);
        for f in figure.into_iter().filter(|f| game::everyone_in(old).contains(f)) {
            game::visible(f, true);
            game::pass_through(new, f);
        }
        game::place(new, pos);
        if distance(game::position(new), pos) > 0.5 {
            game::put_away(old, false);
            return self.repaint.failed(now, "it couldn't be put there");
        }
        if spin_needed(game::rotation(new), rot) {
            game::rotate(new, rot);
        }
        game::put_away(new, false);
        game::wake(new);
        let Some(s) = self.repaint.spare.take() else { return };
        self.repaint.throw(Some(old));
        (self.wheels, self.along) = (s.wheels, Along::default());
        (self.repaint.next, self.repaint.why) = (now + BETWEEN_MS, "");
        game::note(&format!("repaint: the friend's car {:016X} changed places with the new one, {was} parts were other ones and {off} are", self.wheels.model));
    }
}

fn spin_needed(is: [f32; 3], to: [f32; 3]) -> bool {
    (0..3).any(|i| crate::motion::wrap(to[i] - is[i]).abs() >= 0.035)
}

fn held(old: Entity, new: Entity, mine: Option<(Entity, i32)>, figure: Option<Entity>, r: &Ride, far: f32, rests: bool) -> Option<&'static str> {
    if distance(r.vel, [0.0; 3]) >= STANDS {
        return Some("waits: it drives");
    }
    if distance(game::position(old), r.pos) > 1.5 {
        return Some("waits: it isn't where theirs is yet");
    }
    if mine.is_some_and(|m| m.0 == old) || in_use(old) {
        return Some("waits: the player is in it");
    }
    if far > NEAR || !game::seats_people() {
        return Some("waits: they couldn't be seated in it");
    }
    if game::everyone_in(old).into_iter().any(|p| Some(p) != figure) {
        return Some("waits: someone else is in it");
    }
    if game::dead(old) || crate::damage::loose(old) || !rests && game::collided(old) && !game::asleep(old) {
        return Some("waits: it was hit");
    }
    if air::aloft(old) {
        return Some("waits: it is in the air");
    }
    if ground::joined(old) {
        return Some("waits: it pulls something");
    }
    if !ready(old) || !ready(new) || crate::paint::busy(old) || crate::paint::busy(new) {
        return Some("waits: the game is at it");
    }
    people_near(game::position(old)).into_iter().filter(|p| Some(*p) != figure).any(game::boarding).then_some("waits: someone gets into a car there")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::Body;
    use crate::game::pretend::{self, Thing};
    use crate::moves::Moves;
    use crate::paint::{Doubt, MINE, Paint, Shop};
    use crate::state::{self, State};
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    const KIND: u64 = 50;
    const SLOTS: u32 = 40;

    #[derive(Default)]
    struct Works {
        cars: RefCell<HashMap<Entity, BTreeMap<u32, u32>>>,
        changed: Cell<u32>,
        lost: bool,
    }
    fn look(kind: u32) -> Vec<u32> {
        (1..=SLOTS).map(|s| s * 1000 + kind).collect()
    }
    fn thing(e: Entity) -> Thing {
        pretend::with(|w| w.all[&e].clone())
    }
    impl Shop for Works {
        fn fitted(&self, car: Entity) -> Result<Option<Vec<(u32, u32)>>, Doubt> {
            let mut all = self.cars.borrow_mut();
            let c = all.entry(car).or_insert_with(|| look(9).into_iter().map(|i| (i / 1000, i)).collect());
            Ok(Some(c.iter().map(|(s, i)| (*s, *i)).collect()))
        }
        fn slot(&self, item: u32) -> u32 {
            item / 1000
        }
        fn change(&self, car: Entity, item: u32, _: bool) -> Result<bool, Doubt> {
            assert!(self.calm(car), "never while it moves or has someone in it");
            self.changed.set(self.changed.get() + 1);
            if !self.lost {
                self.cars.borrow_mut().get_mut(&car).expect("read first").insert(item / 1000, item);
            }
            Ok(true)
        }
        fn calm(&self, car: Entity) -> bool {
            game::everyone_in(car).is_empty() && game::speed(car) < 0.15
        }
        fn alone(&self, _: Entity) -> bool {
            true
        }
        fn model(&self, car: Entity) -> Option<u64> {
            game::alive(car).then(|| game::model(car))
        }
    }

    struct Scene {
        car: FriendCar,
        paint: Paint,
        body: Body,
        bin: Bin,
        works: Works,
        ride: Option<Ride>,
        kind: Option<u32>,
        mine: Option<(Entity, i32)>,
        on: bool,
        most: usize,
        aloft: u32,
        frames: u32,
    }

    impl Scene {
        fn new(works: Works) -> Scene {
            pretend::with(|w| w.humans = true);
            let mut body = Body::default();
            body.entity = Some(pretend::add(Thing { model: 2000, pos: [6.0, 3.0, 0.0], ..Thing::default() }));
            let ride = Ride { model: KIND, pos: [10.0, 5.0, 0.0], seat: -1, ..Ride::default() };
            Scene { car: FriendCar::default(), paint: Paint::default(), body, bin: Bin::default(), works, ride: Some(ride), kind: None, mine: None, on: true, most: 0, aloft: 0, frames: 0 }
        }

        fn cars(&self) -> Vec<Entity> {
            pretend::with(|w| w.order.iter().copied().filter(|e| w.all[e].car).collect())
        }

        fn run(&mut self, ms: f64) {
            for _ in 0..(ms / 16.0) as u32 {
                self.frame();
            }
        }

        fn frame(&mut self) {
            pretend::step(16.0);
            crate::game::new_frame();
            let (now, me) = (pretend::time().expect("a game").1, pretend::with(|w| w.me));
            self.frames += 1;
            if let Some(k) = self.kind && self.frames % 20 == 0 {
                self.paint.hear(now, &crate::paint::held_one(MINE, KIND, look(k))[0]);
            }
            if let Some(r) = &mut self.ride {
                r.pos = std::array::from_fn(|i| r.pos[i] + r.vel[i] * 0.016);
            }
            let ride = self.ride.clone();
            let flags = if ride.is_some() { state::IN_VEHICLE } else { 0 };
            let f = State { model: 2000, pos: ride.as_ref().map_or([10.0, 8.0, 0.0], |r| r.pos), flags, ride: ride.clone(), ..State::default() };
            let seat = ride.as_ref().and_then(|r| self.car.run(now, me, self.mine, r, None, &self.bin));
            watch(me);
            self.car.tidy(now, me, self.mine, false, &mut self.bin);
            if ride.is_none() {
                self.car.alone();
            }
            if self.on {
                self.paint.step(now, &self.works, &[], &self.car.copies(now), &(std::sync::Arc::new(|_: &str| {}) as crate::link::Log)).expect("no doubt");
                let paint = &self.paint;
                self.car.repaint(now, me, self.mine, ride.as_ref(), self.body.entity, paint.told_of(), &|e| paint.likeness(now, e));
            } else {
                self.car.as_it_is();
            }
            self.body.drive(now, me, Some(&f), seat, false, &Moves::default(), Some(&f));
            crate::game::held_calls();
            (0..3).for_each(|_| self.bin.empty(now));
            place_wanted();
            let all = self.cars();
            self.most = self.most.max(all.len());
            self.aloft += all.iter().filter(|e| thing(**e).pos[2] > 5.0 && !thing(**e).unseen).count() as u32;
        }

        fn looks_like(&self, kind: u32) -> bool {
            let e = self.car.entity().expect("a car");
            self.works.cars.borrow().get(&e).is_some_and(|c| c.values().copied().eq(look(kind)))
        }
        fn sits_in_it(&self) -> bool {
            let (e, f) = (self.car.entity().expect("a car"), self.body.entity.expect("a figure"));
            game::in_seat(e, DRIVER) == Some(f) && !thing(e).unseen && !thing(e).hollow && !thing(e).held && !thing(f).unseen
        }
        fn at(&self) -> String {
            let now = pretend::time().expect("a game").1;
            let is = self.cars().into_iter().map(|c| (c.hi, thing(c).pos, thing(c).unseen, game::everyone_in(c).len(), self.paint.likeness(now, c))).collect::<Vec<_>>();
            format!("{:?} why {:?} tries {:?} in {is:?}, {}", self.car.entity().map(|e| e.hi), self.car.repaint.why, self.car.repaint.tries, self.body.doing)
        }
        fn nothing_odd(&self) {
            let odd = pretend::with(|w| w.odd.clone());
            assert!(odd.is_empty(), "{odd:?}");
        }
    }

    #[test]
    fn a_friend_who_stays_in_it_gets_the_paint_they_have() {
        let _game = pretend::start();
        let mut s = Scene::new(Works::default());
        s.run(5000.0);
        assert!(s.sits_in_it() && !s.looks_like(3));
        let old = s.car.entity().unwrap();
        s.kind = Some(3);
        s.run(8000.0);
        assert!(s.looks_like(3) && s.sits_in_it() && s.car.entity() != Some(old), "{}", s.at());
        assert!(distance(thing(s.car.entity().unwrap()).pos, s.ride.as_ref().unwrap().pos) < 0.5);
        s.run(10_000.0);
        s.kind = Some(4);
        s.run(12_000.0);
        assert!(s.looks_like(4) && s.sits_in_it());
        assert_eq!((s.cars().len(), s.most), (1, 2), "one at a time, and the old one is gone");
        assert!(s.aloft < 2 * 20, "{}", s.aloft);
        s.nothing_odd();
        let made = pretend::often("made");
        s.run(60_000.0);
        assert_eq!(pretend::often("made"), made);
    }

    #[test]
    fn nobody_is_moved_while_it_drives_or_the_player_or_someone_else_is_in_it() {
        let _game = pretend::start();
        let mut s = Scene::new(Works::default());
        s.run(4000.0);
        let old = s.car.entity().unwrap();
        s.ride.as_mut().unwrap().vel = [0.0, 8.0, 0.0];
        s.kind = Some(3);
        s.run(9000.0);
        assert!(s.car.entity() == Some(old) && s.car.repaint.spare().is_some(), "{}", s.car.repaint.why);
        assert_eq!(s.car.repaint.why, "waits: it drives");
        let me = pretend::with(|w| w.me);
        pretend::with(|w| w.all.get_mut(&old).unwrap().seats[1] = me);
        s.mine = Some((old, 0));
        s.ride.as_mut().unwrap().vel = [0.0; 3];
        s.run(8000.0);
        assert!(s.car.entity() == Some(old) && s.car.repaint.why == "waits: the player is in it", "{}", s.car.repaint.why);
        let other = pretend::add(Thing { model: 1000, ..Thing::default() });
        pretend::with(|w| w.all.get_mut(&old).unwrap().seats[1] = other);
        s.mine = None;
        std::thread::sleep(std::time::Duration::from_millis(OUT_MS as u64 + 100));
        s.run(3000.0);
        assert!(s.car.entity() == Some(old) && s.car.repaint.why == "waits: someone else is in it", "{}", s.car.repaint.why);
        pretend::with(|w| w.all.get_mut(&old).unwrap().seats[1] = Entity::default());
        s.run(3000.0);
        assert!(s.looks_like(3) && s.sits_in_it() && s.cars().len() == 1);
        s.nothing_odd();
    }

    #[test]
    fn while_they_try_one_colour_after_another_one_spare_follows_and_only_the_last_is_shown() {
        let _game = pretend::start();
        let mut s = Scene::new(Works::default());
        s.kind = Some(1);
        s.run(6000.0);
        assert!(s.looks_like(1));
        let (old, made) = (s.car.entity(), pretend::often("made"));
        s.kind = Some(2);
        s.run(2500.0);
        for k in 1..20 {
            s.kind = Some(2 + k % 5);
            s.run(1200.0);
            assert!(s.cars().len() <= 2);
            assert_eq!(s.car.entity(), old);
        }
        s.run(8000.0);
        assert!(s.looks_like(6) && s.sits_in_it() && s.cars().len() == 1, "{}", s.at());
        assert_eq!(pretend::often("made"), made + 1);
        s.nothing_odd();
    }

    #[test]
    fn nothing_is_left_behind_whenever_it_ends() {
        let _game = pretend::start();
        for how in 0..5 {
            for after in [100.0, 2200.0, 2500.0, 3000.0, 4000.0] {
                let mut s = Scene::new(Works { lost: how == 4, ..Works::default() });
                s.run(4000.0);
                s.kind = Some(3);
                s.run(after);
                match how {
                    0 => s.on = false,
                    1 => s.ride = None,
                    2 => s.ride.as_mut().unwrap().yours = true,
                    3 => s.ride.as_mut().unwrap().model = KIND + 1,
                    _ => {}
                }
                if how == 2 {
                    s.car.as_it_is();
                    s.ride = None;
                }
                s.run(if how == 4 { 150_000.0 } else { 6000.0 });
                let here = s.car.entity().into_iter().chain(s.car.left.iter().copied()).collect::<Vec<_>>();
                assert!(s.cars().iter().all(|c| here.contains(c)) && s.car.repaint.all().count() == 0, "{how} after {after}: {}", s.at());
                assert!(here.iter().all(|c| !thing(*c).unseen && !thing(*c).held && !thing(*c).hollow), "{how} after {after}");
                if how == 4 {
                    let made = pretend::often("made");
                    s.run(60_000.0);
                    assert_eq!(pretend::often("made"), made, "not for ever");
                }
                s.nothing_odd();
                s.cars().into_iter().chain(s.body.entity).for_each(pretend::remove);
            }
        }
    }

    #[test]
    fn one_who_drives_up_is_first_seen_in_their_own_colours_and_soon() {
        let _game = pretend::start();
        for lost in [false, true] {
            let mut s = Scene::new(Works { lost, ..Works::default() });
            s.kind = Some(3);
            s.ride.as_mut().unwrap().pos = [500.0, 0.0, 0.0];
            s.run(2000.0);
            assert!(s.car.entity().is_none(), "too far off");
            let r = s.ride.as_mut().unwrap();
            (r.pos, r.vel) = ([60.0, -40.0, 0.0], [0.0, 12.0, 0.0]);
            let mut waited = 0;
            while !s.car.entity().is_some_and(|e| game::in_seat(e, DRIVER).is_some()) {
                s.frame();
                waited += 16;
                assert!(waited < 5000, "{}", s.at());
            }
            assert_eq!((s.looks_like(3), waited < 2600), (!lost, !lost), "{waited}");
            assert!(s.sits_in_it());
            s.run(1000.0);
            let e = s.car.entity().unwrap();
            assert!(distance(thing(e).pos, s.ride.as_ref().unwrap().pos) < 4.0);
            s.nothing_odd();
            s.cars().into_iter().chain(s.body.entity).for_each(pretend::remove);
        }
    }

    #[test]
    fn a_new_one_is_never_solid_in_the_way_of_a_player_who_follows() {
        let _game = pretend::start();
        for (gap, off_at) in [(20.0, None), (30.0, None), (45.0, None), (30.0, Some(700.0)), (30.0, Some(1000.0))] {
            let mut s = Scene::new(Works::default());
            s.kind = Some(3);
            let r = s.ride.as_mut().unwrap();
            (r.pos, r.vel) = ([0.0, 0.0, 0.0], [0.0, 25.0, 0.0]);
            s.car.wheels.model = KIND + 1;
            let me = pretend::with(|w| w.me);
            let mut seen = 0;
            for i in 0..250 {
                let y = s.ride.as_ref().unwrap().pos[1] - gap;
                pretend::with(|w| w.all.get_mut(&me).unwrap().pos = [0.0, y, 0.0]);
                s.on = off_at.is_none_or(|t| f64::from(i) * 16.0 < t);
                s.frame();
                let there = s.cars().into_iter().filter(|e| !thing(*e).hollow && thing(*e).pos[2] < 5.0).collect::<Vec<_>>();
                for e in there {
                    let ahead = thing(e).pos[1] - thing(me).pos[1];
                    assert!(ahead > 6.0, "{gap} m behind, off {off_at:?}, frame {i}: {ahead:.1} m, {}", s.at());
                    seen += 1;
                }
            }
            assert!(seen > 60 && !s.car.repaint.veiled(), "{seen}");
            s.nothing_odd();
            s.cars().into_iter().chain(s.body.entity).for_each(pretend::remove);
        }
    }

    #[test]
    fn one_they_leave_at_once_is_seen_where_they_parked_it() {
        let _game = pretend::start();
        for (after, beside) in [(300.0, false), (700.0, false), (1000.0, false), (700.0, true)] {
            let mut s = Scene::new(Works::default());
            s.kind = Some(3);
            let r = s.ride.as_mut().unwrap();
            (r.id, r.pos, r.vel) = (7, [60.0, 0.0, 0.0], [0.0, 12.0, 0.0]);
            while !s.car.repaint.veiled() {
                s.frame();
                assert!(s.frames < 300, "{}", s.at());
            }
            s.run(after);
            s.ride.as_mut().unwrap().vel = [0.0; 3];
            s.run(50.0);
            let at = s.ride.take().unwrap().pos;
            let other = beside.then(|| pretend::add(Thing { car: true, model: KIND + 5, pos: [at[0] + 3.0, at[1], 0.0], ..Thing::default() }));
            let mut fleet = Fleet::default();
            for _ in 0..400 {
                let now = pretend::time().expect("a game").1;
                fleet.hear_from(0, crate::state::Traffic { time: now as u32, cars: vec![crate::state::Car { id: 7, model: KIND, pos: at, ..Default::default() }] }, now);
                s.frame();
                s.car.hand_back(now, &mut fleet);
            }
            let cars = s.cars().into_iter().filter(|c| Some(*c) != other).collect::<Vec<_>>();
            let [car] = cars[..] else { panic!("{cars:?}") };
            let t = thing(car);
            assert!(!t.unseen && !t.hollow && !t.held && distance(t.pos, at) < 2.5, "after {after}: {:?} and theirs {at:?}, {}", t.pos, s.at());
            assert!(fleet.has(car) && s.car.wheels.fresh.is_none() && !s.car.repaint.veiled());
            s.nothing_odd();
            s.cars().into_iter().chain(s.body.entity).for_each(pretend::remove);
        }
        let mut s = Scene::new(Works::default());
        s.kind = Some(3);
        let r = s.ride.as_mut().unwrap();
        (r.pos, r.vel) = ([60.0, 0.0, 0.0], [0.0, 12.0, 0.0]);
        while !s.car.repaint.veiled() {
            s.frame();
        }
        let at = s.ride.take().unwrap().pos;
        pretend::with(|w| w.all.get_mut(&w.me).unwrap().pos = [at[0] + 2.0, at[1], 0.0]);
        s.run(5000.0);
        assert!(s.cars().is_empty() && !s.car.repaint.veiled(), "{}", s.at());
        s.nothing_odd();
    }

    #[test]
    fn a_third_ones_car_keeps_its_paint_whoever_drives_it() {
        let _game = pretend::start();
        let mut s = Scene::new(Works::default());
        s.kind = Some(3);
        s.run(8000.0);
        assert!(s.looks_like(3));
        s.car.borrowed = Some(2);
        s.kind = Some(4);
        s.run(8000.0);
        s.ride = None;
        s.run(8000.0);
        assert!(s.looks_like(3) && s.cars().len() == 1);
        s.nothing_odd();
    }

    #[test]
    fn one_of_this_games_own_is_painted_once_they_are_out_of_it() {
        let _game = pretend::start();
        let mut s = Scene::new(Works::default());
        let own = pretend::add(Thing { car: true, model: KIND, pos: s.ride.as_ref().unwrap().pos, ..Thing::default() });
        s.kind = Some(3);
        s.run(8000.0);
        assert!(s.car.entity() == Some(own) && s.sits_in_it() && !s.looks_like(3) && s.works.changed.get() == 0);
        s.ride = None;
        s.run(8000.0);
        assert!(s.looks_like(3) && s.cars() == [own]);
        s.mine = Some((own, DRIVER));
        s.run(200.0);
        s.works.cars.borrow_mut().insert(own, look(5).into_iter().map(|i| (i / 1000, i)).collect());
        s.mine = None;
        s.run(12_000.0);
        assert!(s.looks_like(5));
        s.nothing_odd();
    }
}
