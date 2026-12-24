use super::sides;
use super::*;

pub(super) const RIDES_MS: f64 = 1000.0;
const DRIVES_MS: f64 = 500.0;
const WAIT_MS: f64 = 4000.0;
const SAME: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seated {
    Own,
    With(Entity),
    Wait,
}

impl FriendCar {
    pub fn has_number(&self, id: u16) -> Option<Entity> {
        self.entity().filter(|_| id != 0 && id == self.id)
    }

    fn of_kind(&self, model: u64, at: [f32; 3], speed: f32) -> Option<Entity> {
        let off = |e: Entity, now: bool| distance(places::lately(e), at) - if now { SAME } else { 0.0 };
        let left = self.left.iter().chain(self.riders.iter().map(|r| &r.1)).map(|e| (*e, false));
        self.entity().map(|e| (e, true)).into_iter().chain(left).filter(|(e, _)| game::alive(*e) && game::model(*e) == model)
            .map(|(e, now)| (off(e, now), e, now)).filter(|c| c.0 < SAME + if c.2 { 2.0 * speed } else { 0.0 })
            .min_by(|a, b| a.0.total_cmp(&b.0)).map(|c| c.1)
    }

    pub fn ridden_by_others(&self, now: f64, e: Entity) -> bool {
        self.riders.iter().any(|r| r.1 == e && now - r.2 < RIDES_MS)
    }

    pub fn slept(&mut self, ms: f64) {
        self.riders.iter_mut().for_each(|r| r.2 += ms);
    }

    fn driven(&self, now: f64) -> bool {
        self.at_wheel && self.ridden.is_some_and(|r| now - r.0 < DRIVES_MS)
    }

    fn rides_along(&mut self, now: f64, who: Id, e: Entity) {
        match self.riders.iter_mut().find(|r| r.0 == who) {
            Some(r) => (r.1, r.2) = (e, now),
            None => self.riders.push((who, e, now)),
        }
    }

    fn take_from(&mut self, now: f64, who: Id, other: &mut FriendCar, e: Entity) {
        self.leave();
        let rest = |r: &(Id, Entity, f64)| r.0 != who && r.1 == e && now - r.2 < RIDES_MS;
        self.riders.retain(|r| r.1 != e);
        self.riders.extend(other.riders.iter().copied().filter(rest));
        other.riders.retain(|r| r.1 != e);
        if other.entity() == Some(e) {
            if other.repaint.stop() {
                game::put_away(e, false);
            }
            (self.ours, self.id) = (other.ours, other.id);
            self.wheels = std::mem::take(&mut other.wheels);
            (other.id, other.since, other.along, other.borrowed) = (0, None, Along::default(), None);
        } else {
            self.ours = other.left_here(e);
            self.wheels = Wheels { entity: Some(e), model: game::model(e), made_at: if self.ours { 1.0 } else { 0.0 }, ..Wheels::default() };
        }
        self.wheels.steering = Default::default();
        crate::arms::told("another player took the wheel", &format!("{:016X}, with {} beside them", game::model(e), self.riders.len()));
    }

    pub fn pass_on(&mut self, now: f64, who: Id, to: &mut FriendCar) {
        let Some(e) = self.riders.iter().find(|r| r.0 == who && now - r.2 < RIDES_MS).map(|r| r.1) else { return };
        if self.entity() == Some(e) {
            self.leave();
        }
        if self.left_here(e) {
            to.has_left(e);
            to.passed = Some(e);
            let rest = self.riders.iter().copied().filter(|r| r.0 != who && r.1 == e);
            to.riders.extend(rest);
        }
        self.riders.retain(|r| r.1 != e);
    }
}

pub fn one_car<'a>(now: f64, who: Id, r: &Ride, own: &mut FriendCar, others: impl Iterator<Item = (Id, &'a mut FriendCar)>, real: Option<Entity>) -> Seated {
    let drives = i32::from(r.seat) == DRIVER;
    own.at_wheel = drives;
    if game::train_model(r.model) {
        return Seated::Own;
    }
    let owner = sides::owner_of(r.id).filter(|o| *o != who);
    let here = |e: Entity, reach: f32| game::alive(e) && game::model(e) == r.model && distance(places::lately(e), r.pos) < reach + distance(r.vel, [0.0; 3]);
    if own.borrowed != owner && own.entity().is_some_and(|e| !here(e, 2.0 * SAME)) {
        own.leave();
    }
    let mut others: Vec<(Id, &'a mut FriendCar)> = others.collect();
    if let Some(e) = own.entity() {
        others.iter_mut().for_each(|o| _ = o.1.left_here(e));
    }
    if drives && own.entity().is_some_and(|e| here(e, SAME)) {
        (own.waits, own.borrowed) = (None, owner);
        return Seated::Own;
    }
    let mut comes = false;
    let mut best: Option<(u8, Entity, &mut FriendCar)> = None;
    for (id, c) in others {
        let named = owner == Some(id);
        let whose = if named { None } else if r.id == 0 { Some(who) } else { owner };
        comes |= (named || whose.is_some()) && c.wheels.busy() && c.wheels.model == r.model && c.borrowed == whose;
        let found = if named { c.of_kind(r.model, r.pos, distance(r.vel, [0.0; 3])).map(|e| (0, e)) } else { None }
            .or_else(|| real.filter(|e| c.entity() == Some(*e) || c.left.contains(e)).map(|e| (1, e)))
            .or_else(|| c.has_number(r.id).filter(|e| owner.is_none() && game::alive(*e)).map(|e| (1, e)))
            .or_else(|| c.riders.iter().find(|s| s.0 == who && now - s.2 < RIDES_MS && game::alive(s.1) && game::model(s.1) == r.model).map(|s| (1, s.1)))
            .or_else(|| c.entity().filter(|e| r.id == 0 && c.borrowed == Some(who) && here(*e, SAME)).map(|e| (1, e)))
            .or_else(|| if drives { None } else { c.entity().filter(|e| c.driven(now) && c.wheels.model == r.model && game::alive(*e) && distance(places::lately(*e), r.pos) < SAME).map(|e| (2, e)) })
            .or_else(|| c.entity().filter(|_| !(drives && c.driven(now))).into_iter().chain(c.left.iter().copied()).find(|e| {
                let sat_in = c.ridden_by_others(now, *e);
                here(*e, if sat_in || owner.is_some() { SAME } else { SAME_SPOT }) && (sat_in || distance(r.vel, [0.0; 3]) < STANDS)
            }).map(|e| (3, e)));
        if let Some((how, e)) = found.filter(|f| best.as_ref().is_none_or(|b| f.0 < b.0)) {
            best = Some((how, e, c));
        }
    }
    let Some((_, e, c)) = best else {
        if comes && own.entity().is_none() && !own.wheels.busy() {
            return Seated::Wait;
        }
        let sat_in = |own: &FriendCar, e: Entity| owner.is_some() || own.ridden_by_others(now, e) || own.passed == Some(e) || game::player().and_then(game::ride).is_some_and(|m| m.0 == e && m.1 != i32::from(r.seat));
        if own.entity().is_none() && let Some(e) = own.left.iter().copied().find(|e| here(*e, SAME) && sat_in(own, *e)) {
            own.left_here(e);
            own.passed = None;
            std::mem::take(&mut own.wheels).give_up();
            (own.wheels, own.ours, own.borrowed) = (Wheels { entity: Some(e), model: r.model, made_at: 1.0, ..Wheels::default() }, true, owner);
            return Seated::Own;
        }
        if owner.is_none() || own.entity().is_some() || own.wheels.busy() {
            own.waits = None;
            return Seated::Own;
        }
        if !drives && now - *own.waits.get_or_insert(now) < WAIT_MS {
            return Seated::Wait;
        }
        own.borrowed = owner;
        return Seated::Own;
    };
    own.waits = None;
    if own.entity() == Some(e) {
        if drives || c.entity() != Some(e) {
            return Seated::Own;
        }
        (own.wheels, own.ours, own.id, own.borrowed) = (Wheels::default(), false, 0, None);
    }
    if drives && !(c.entity() == Some(e) && c.driven(now)) {
        if c.entity() == Some(e) && c.repaint.veiled() {
            return Seated::Wait;
        }
        own.take_from(now, who, c, e);
        own.borrowed = owner;
        return Seated::Own;
    }
    if drives {
        return Seated::Wait;
    }
    own.was_really(now, e);
    if own.entity().is_some() || own.wheels.busy() {
        own.leave();
    }
    c.rides_along(now, who, e);
    if c.entity() == Some(e) && (c.repaint.veiled() || c.wheels.fresh.is_some()) || crate::paint::busy(e) || game::dead(e)
        || distance(r.vel, [0.0; 3]) < STANDS && crate::paint::unfitted(e)
    {
        return Seated::Wait;
    }
    Seated::With(e)
}

#[cfg(test)]
mod tests;
