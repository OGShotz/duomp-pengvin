use std::collections::BTreeMap;

use super::*;
use crate::cars::sides;

macro_rules! kept {
    ($($name:ident: $kind:ty = $new:expr),* $(,)?) => {
        pub(super) struct Mate {
            serial: u16,
            greeted: bool,
            $($name: $kind,)*
        }
        impl Mate {
            fn new(serial: u16) -> Mate {
                Mate { serial, greeted: false, $($name: $new,)* }
            }
            fn swap(&mut self, a: &mut App) {
                $(std::mem::swap(&mut self.$name, &mut a.$name);)*
            }
        }
    };
}

kept! {
    track: Track = Track::default(),
    feed: Feed = Feed::default(),
    heard_at: f64 = f64::MIN,
    summoned: Option<u8> = None,
    here_since: Option<f64> = None,
    stage: u8 = 0,
    unseen_at: f64 = f64::MIN,
    linked: bool = true,
    waited: bool = false,
    together: bool = false,
    joined: Option<String> = None,
    dead: [bool; 2] = [false; 2],
    their_stars: u8 = 0,
    wanted: crate::police::Wanted = Default::default(),
    shared: crate::police::Shared = Default::default(),
    chased: bool = false,
    story: Story = Story::default(),
    cant_told: [bool; 3] = [true; 3],
    marks: crate::mark::Marks = Default::default(),
    body: Body = Body::default(),
    friend_car: FriendCar = FriendCar::default(),
    their_seat: Option<(Entity, i32)> = None,
    has_mine: Option<Entity> = None,
    climbs: Option<((Entity, i32), f64, f64)> = None,
    they_climb: Option<(Ride, f64, f64)> = None,
    kept_out: Option<((Entity, i32), f64)> = None,
    contest: Contest<Entity> = Contest::default(),
    leap: Leap = Leap::default(),
    theirs_only: Option<(Entity, Entity)> = None,
    arms: crate::arms::Arms = Default::default(),
    outfits: crate::outfits::Sync = Default::default(),
    signals: Signals = Signals::default(),
    vitals: Vitals = Vitals::default(),
    damage: Damage = Damage::default(),
    swings: Swings = Swings::default(),
    things: crate::things::Things = Default::default(),
    phone: crate::phone::Theirs = Default::default(),
    load: crate::carry::Carry = Default::default(),
    ambience: Ambience = Ambience::default(),
    paint: Paint = Paint::default(),
}

#[derive(Default)]
pub(super) struct Cars {
    pub of: BTreeMap<Id, Entity>,
    numbers: BTreeMap<u16, Entity>,
    all: Vec<(Id, Entity)>,
    pub figures: BTreeMap<Id, Entity>,
    pub riders: Vec<Id>,
    pub along: Vec<Id>,
}

#[derive(Default)]
pub(super) struct My {
    pub arms: crate::arms::Arms,
    pub things: crate::things::Things,
    pub phone: crate::phone::Own,
    pub load: crate::carry::Carry,
    pub swings: Swings,
    pub signals: Signals,
    pub outfits: crate::outfits::Sync,
    pub ambience: Ambience,
    pub paint: Paint,
    pub look: looks::Mine,
    pub car: presets::Mine,
}

pub(super) struct Line<'a> {
    link: &'a Link,
    to: Option<Id>,
}
impl Line<'_> {
    pub fn send(&self, p: Vec<u8>) {
        match self.to {
            Some(id) => self.link.send_to(id, p),
            None => self.link.send(p),
        }
    }
}
pub(super) fn line(link: &Option<Link>, to: Option<Id>, connected: bool) -> Option<Line<'_>> {
    link.as_ref().filter(|_| connected).map(|link| Line { link, to })
}

pub(super) struct Shown {
    pub friend: Option<State>,
    pub seat: Option<(Entity, i32)>,
}

impl Mate {
    pub(super) fn friend_car_mut(&mut self) -> &mut FriendCar {
        &mut self.friend_car
    }
    pub(super) fn settle(&mut self) {
        self.ambience.settle();
    }
    pub(super) fn trip(&mut self, ms: f64) {
        self.track.trip = ms;
    }
}

impl App {
    pub(super) fn mate_ids(&self) -> Vec<Id> {
        self.mates.keys().copied().collect()
    }

    pub(super) fn with<R: Default>(&mut self, id: Id, f: impl FnOnce(&mut App) -> R) -> R {
        let Some(mut m) = self.mates.remove(&id) else { return R::default() };
        m.swap(self);
        self.whose = Some(id);
        crate::turns::whose(id);
        self.aside = Some(m);
        let r = f(self);
        self.come_back();
        r
    }

    pub(super) fn come_back(&mut self) {
        crate::turns::whose(0);
        if let (Some(mut m), Some(id)) = (self.aside.take(), self.whose.take()) {
            m.swap(self);
            self.mates.insert(id, m);
        }
    }

    pub(super) fn tell(&self, id: Id, p: Vec<u8>) {
        let Some(link) = &self.link else { return };
        if Some(id) == self.partner { link.send(p) } else { link.send_to(id, p) }
    }
    pub(super) fn tell_all(&self, p: Vec<u8>) {
        let Some(link) = &self.link else { return };
        self.mates.keys().for_each(|id| link.send_to(*id, p.clone()));
        link.send(p);
    }

    pub(super) fn others_cars(&mut self) -> Vec<(Id, &mut FriendCar)> {
        let friend = self.partner.zip(self.aside.as_mut().map(|m| &mut m.friend_car));
        friend.into_iter().chain(self.mates.iter_mut().map(|(id, m)| (*id, &mut m.friend_car))).collect()
    }
    pub(super) fn take_cars(&mut self) -> Vec<(Id, FriendCar)> {
        let friend = (self.partner.unwrap_or(HOST_ID), std::mem::take(&mut self.friend_car));
        std::iter::once(friend).chain(self.mates.iter_mut().map(|(id, m)| (*id, std::mem::take(&mut m.friend_car)))).collect()
    }
    pub(super) fn put_cars(&mut self, all: Vec<(Id, FriendCar)>) {
        let mut all = all.into_iter();
        if let Some((_, c)) = all.next() {
            self.friend_car = c;
        }
        for (id, c) in all {
            if let Some(m) = self.mates.get_mut(&id) {
                m.friend_car = c;
            }
        }
    }
    pub(super) fn all_seats(&self, friend: Option<(Entity, i32)>) -> Vec<Entity> {
        let mut all: Vec<Entity> = friend.into_iter().chain(self.mates_seats()).map(|s| s.0).collect();
        all.sort_unstable_by_key(|e| (e.lo, e.hi));
        all.dedup();
        all
    }
    pub(super) fn all_numbers(&self) -> Vec<u16> {
        self.players_cars().into_iter().map(FriendCar::held).filter(|n| *n != 0).collect()
    }
    pub(super) fn figures_by_id(&self) -> Vec<(Id, Entity)> {
        self.partner.zip(self.body.entity).into_iter().chain(self.mates.iter().filter_map(|(id, m)| Some((*id, m.body.entity?)))).collect()
    }

    pub(super) fn look_at_sides(&mut self, now: f64, pos: [f32; 3]) {
        let told = if self.hosting { None } else { self.track.latest().map(|_| self.together) };
        let others: Vec<(Id, [f32; 3])> = self.partner.zip(self.track.at(now).filter(|_| self.friend_here())).into_iter()
            .chain(self.mates.iter().filter_map(|(id, m)| Some((*id, m.track.at(now).filter(|_| now - m.heard_at < 4000.0)?)))).map(|(id, f)| (id, f.pos)).collect();
        self.sides.look(self.me_id, pos, others.into_iter(), told);
    }

    pub(super) fn who_waits(&self) -> u8 {
        let friend = self.partner.filter(|_| self.friend_waits() && self.heard_at > 0.0);
        let now = self.now();
        let mates = self.mates.iter().filter(|(_, m)| m.heard_at > 0.0 && now - m.heard_at >= 4000.0 && now - m.heard_at < MENU_MS).map(|(id, _)| *id);
        friend.into_iter().chain(mates).fold(0, |all, id| all | 1 << (id & 7))
    }

    pub(super) fn leads(&self) -> bool {
        self.whose.map_or(self.hosting, |id| self.me_id < id)
    }

    pub(super) fn shares_streets(&self) -> bool {
        self.whose.is_none() || self.hosting
    }

    pub(super) fn sync_mates(&mut self, now: f64, status: &Status, partner: Option<Id>) {
        let wanted: Vec<Seat> = if status.connected {
            status.players.iter().copied().filter(|s| s.id != status.me && Some(s.id) != partner)
                .filter(|s| status.pairs(s.id) || self.mates.get(&s.id).is_some_and(|m| m.serial == s.serial)).collect()
        } else {
            Vec::new()
        };
        let stale: Vec<Id> = self.mates.iter().filter(|(id, m)| !wanted.iter().any(|s| s.id == **id && s.serial == m.serial)).map(|m| *m.0).collect();
        for id in stale {
            self.drop_mate(now, id);
        }
        for s in wanted {
            if self.mates.contains_key(&s.id) {
                continue;
            }
            (self.log)(&format!("mates: player {} (serial {}): everything is shared with them", s.id, s.serial));
            let mut m = Mate::new(s.serial);
            if let Some(o) = self.others.hand_over(s) {
                (m.body, m.track, m.feed, m.joined, m.heard_at) = o;
                m.greeted = m.joined.is_some();
                if now - m.heard_at < 4000.0 {
                    (m.here_since, m.stage) = (Some(now - STAGES[0].0), 1);
                }
            }
            m.body.exact = crate::exact::Exact::open();
            self.mates.insert(s.id, m);
            self.with(s.id, |a| a.settle_in());
        }
    }

    pub(super) fn settle_in(&mut self) {
        let Some(id) = self.whose.or(self.partner) else { return };
        (self.body.who, self.arms.who) = (id, id);
        self.signals.speaks_for(&self.my.signals);
        self.my.arms.say_again();
        self.my.things.say_again();
        self.my.signals.say_again();
    }

    pub(super) fn leave_behind(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>) {
        if self.leaving.is_empty() {
            return;
        }
        let theirs: Vec<Entity> = self.players_cars().into_iter().filter_map(FriendCar::entity).chain(self.all_seats(self.their_seat)).collect();
        for mut m in std::mem::take(&mut self.leaving) {
            m.swap(self);
            self.arms.who = Id::MAX;
            self.arms.run(now, None, self.set.extras);
            self.things.run(now, None);
            let (crowd, walkers, hosting) = (&self.crowd, &self.walkers, self.hosting);
            self.load.run(now, None, hosting, |id| if hosting { crowd.with_id(id) } else { walkers.with_id(id) });
            self.signals.undriven(now);
            [false, true].into_iter().for_each(|police| self.signals.wail(now, police, &[]));
            self.ambience.settle();
            self.friend_car.used_here.clone_from(&self.used);
            self.friend_car.others_have.clone_from(&theirs);
            self.friend_car.tidy(now, me, mine, true, &mut self.bin);
            let empty = self.friend_car.theirs(true).next().is_none();
            let done = empty && self.arms.done() && self.things.done() && self.load.done() && self.signals.done() && self.ambience.done();
            m.swap(self);
            if !done {
                self.leaving.push(m);
            }
        }
    }

    pub(super) fn all_held(&self) -> Vec<Entity> {
        self.load.held().into_iter().chain(self.mates.values().chain(&self.leaving).flat_map(|m| m.load.held())).chain(self.my.load.held()).flatten().collect()
    }

    pub(super) fn mates_age(&mut self, now: f64, slept: Option<f64>) {
        for m in self.mates.values_mut() {
            if let Some(ms) = slept {
                m.heard_at += ms;
                m.friend_car.slept(ms);
            }
        }
        for id in self.mate_ids() {
            self.with(id, |a| {
                a.here_since = if a.friend_here() { Some(a.here_since.unwrap_or(now)) } else { None };
                a.stage = a.here_since.map_or(0, |t| stage(now - t));
            });
        }
    }

    fn drop_mate(&mut self, now: f64, id: Id) {
        (self.log)(&format!("mates: player {id} is gone"));
        self.pass_cars_on(now, Some(id));
        self.with(id, |a| {
            a.forget_friend();
            a.keep_seat(None, None);
            let e = std::mem::take(&mut a.body).give_up();
            e.into_iter().for_each(|e| a.bin.add(e, false));
            if let Some(me) = game::player() {
                a.friend_car.tidy(now, me, game::ride(me), true, &mut a.bin);
            }
        });
        self.leaving.extend(self.mates.remove(&id));
    }

    pub(super) fn pass_cars_on(&mut self, now: f64, gone: Option<Id>) {
        let slot = match gone {
            Some(id) => self.mates.get_mut(&id).map(|m| &mut m.friend_car),
            None => Some(&mut self.friend_car),
        };
        let Some(mut theirs) = slot.map(std::mem::take) else { return };
        if gone.is_some() && let Some(friend) = self.partner {
            theirs.pass_on(now, friend, &mut self.friend_car);
        }
        for (other, m) in self.mates.iter_mut().filter(|m| Some(*m.0) != gone) {
            theirs.pass_on(now, *other, &mut m.friend_car);
        }
        match gone {
            Some(id) => self.mates.get_mut(&id).into_iter().for_each(|m| m.friend_car = std::mem::take(&mut theirs)),
            None => self.friend_car = theirs,
        }
    }

    fn rides_in(&self) -> Option<Entity> {
        let r = self.track.latest().filter(|_| self.stage >= CARS && self.friend_here())?.ride.as_ref()?;
        match self.meant(r) {
            Meant::Mine => self.my_car_of(r),
            Meant::Another(e) => Some(e),
            Meant::Theirs => self.friend_car.entity(),
        }
    }

    pub(super) fn drop_mates(&mut self) {
        let now = self.now();
        for id in self.mate_ids() {
            self.drop_mate(now, id);
        }
    }

    pub(super) fn demote(&mut self, seat: Seat) {
        (self.log)(&format!("mates: player {} is no longer the first friend", seat.id));
        let mut m = Mate::new(seat.serial);
        m.greeted = self.joined.is_some();
        m.swap(self);
        self.mates.insert(seat.id, m);
        self.body.exact = crate::exact::Exact::open();
        self.shared = Default::default();
        if self.trip.is_some() && self.trip_to.is_none() {
            self.trip_to = Some(seat.id);
        }
        self.partner = None;
    }

    pub(super) fn greet_mates(&mut self, now: f64) {
        for m in self.mates.values_mut().filter(|m| m.greeted && now - m.heard_at < 4000.0) {
            let Some(s) = m.track.latest() else { continue };
            if !s.name.is_empty() {
                m.joined = Some(s.name.clone());
            }
            m.dead[1] = s.flags & state::DEAD != 0;
        }
    }

    pub(super) fn seats_by_id(&self) -> Vec<(Id, (Entity, i32))> {
        self.partner.zip(self.their_seat).into_iter().chain(self.mates.iter().filter_map(|(id, m)| Some((*id, m.their_seat?)))).collect()
    }
    pub(super) fn wheels_by_distance(&self, here: [f32; 3]) -> Vec<Entity> {
        let mut all: Vec<(f32, Entity)> = self.their_seat.into_iter().chain(self.mates_seats()).filter(|t| t.1 == DRIVER && game::alive(t.0))
            .map(|t| (distance(game::position(t.0), here), t.0)).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.into_iter().map(|a| a.1).collect()
    }
    pub(super) fn somebody_brings(&self, now: f64, car: Entity) -> bool {
        let drives = |r: Option<&Ride>| r.is_some_and(|r| !r.yours && i32::from(r.seat) == DRIVER);
        self.friend_car.along(car) && drives(self.their_ride(now))
            || self.mates.values().any(|m| m.friend_car.along(car) && now - m.heard_at < 1000.0 && drives(m.track.latest().and_then(|s| s.ride.as_ref())))
    }
    pub(super) fn cars_in_use(&self) -> Vec<Entity> {
        let friend = (&self.track, &self.friend_car);
        std::iter::once(friend).chain(self.mates.values().map(|m| (&m.track, &m.friend_car)))
            .flat_map(|(t, c)| c.theirs(t.latest().is_some_and(|s| s.ride.is_some())).collect::<Vec<_>>()).collect()
    }

    pub(super) fn promote(&mut self, id: Id) -> bool {
        let Some(mut m) = self.mates.remove(&id) else { return false };
        m.swap(self);
        self.leaving.push(m);
        // A trip to them is one to the friend from now on.
        if self.trip_to == Some(id) {
            self.trip_to = None;
        }
        true
    }

    pub(super) fn from_mate(&mut self, now: f64, from: Id, p: &[u8]) {
        self.with(from, |a| a.from_friend(now, from, p));
        let count = self.seats.len();
        if let Some(m) = self.mates.get_mut(&from).filter(|m| !m.greeted)
            && let Some(name) = m.track.latest().map(|s| s.name.clone())
        {
            (m.greeted, m.joined) = (true, Some(name.clone()));
            self.chat.say(&format!("{name} joined ({} in the game)", count.max(2)), now);
        }
    }

    pub(super) fn mate_name(&self, id: Id) -> Option<String> {
        self.mates.get(&id).and_then(|m| m.joined.clone())
    }

    pub(super) fn figures(&self) -> Vec<Entity> {
        self.body.entity.into_iter().chain(self.aside.as_ref().and_then(|m| m.body.entity)).chain(self.mates.values().filter_map(|m| m.body.entity)).chain(self.others.entities()).collect()
    }

    pub(super) fn players_cars(&self) -> Vec<&FriendCar> {
        std::iter::once(&self.friend_car).chain(self.aside.as_ref().map(|m| &m.friend_car)).chain(self.mates.values().map(|m| &m.friend_car)).collect()
    }

    pub(super) fn knows_car(&self, e: Entity) -> bool {
        self.players_cars().into_iter().any(|c| c.knows(e))
    }

    pub(super) fn friends_at(&self, now: f64) -> Vec<[f32; 3]> {
        let mates = self.mates.values().filter(|m| now - m.heard_at < 4000.0).filter_map(|m| m.track.now(now));
        self.track.now(now).filter(|_| self.heard_lately()).into_iter().chain(mates).map(|f| f.pos).collect()
    }

    pub(super) fn mates_shown(&self, now: f64) -> Vec<(Id, State)> {
        self.mates.iter().filter(|(_, m)| now - m.heard_at < 4000.0).filter_map(|(id, m)| Some((*id, m.track.now(now)?))).collect()
    }

    /// The friends' bodies, and which of them may show how the player's own moves.
    pub(super) fn posed(&self, now: f64) -> Vec<crate::pose::Shown> {
        let one = |id: Id, track: &Track, body: &Body, vitals: &Vitals, swings: &Swings| {
            let entity = body.entity.filter(|e| body.shown() && game::alive(*e))?;
            let may = track.latest().is_some_and(|f| crate::pose::alike(f, entity, self.set.poses_in_cars)) && !track.stale(now) && !vitals.is_down() && !body.moves.untouchable() && !body.moves.lies() && !swings.at_work();
            Some(crate::pose::Shown { id: id.into(), body: entity, may })
        };
        let friend = one(self.partner.unwrap_or(HOST_ID), &self.track, &self.body, &self.vitals, &self.swings);
        friend.into_iter().chain(self.mates.iter().filter_map(|(id, m)| one(*id, &m.track, &m.body, &m.vitals, &m.swings))).collect()
    }

    pub(super) fn mates_posed(&mut self, whole: &[crate::pose::Who]) {
        self.mates.iter_mut().for_each(|(id, m)| m.body.posed = whole.contains(&(*id).into()));
    }

    pub(super) fn mates_ride(&self, now: f64) -> bool {
        self.mates.values().any(|m| now - m.heard_at < 4000.0 && (m.they_climb.as_ref().is_some_and(|w| now - w.2 < CLIMB_MS) || m.track.latest().is_some_and(|f| f.ride.is_some())))
    }
    pub(super) fn mates_seats(&self) -> Vec<(Entity, i32)> {
        self.mates.values().filter_map(|m| m.their_seat).collect()
    }

    pub(super) fn nearest_mate(&self, me: Entity) -> Option<Id> {
        let (now, here) = (self.now(), game::position(me));
        let far = |f: &State| match distance(f.pos, here) {
            d if d < 5.0 && f.flags & state::IN_VEHICLE == 0 => d + 100_000.0,
            d => d,
        };
        let friend = self.track.latest().filter(|_| self.friend_here()).map_or(f32::MAX, &far);
        let near = self.mates_shown(now).into_iter().map(|(id, f)| (far(&f), id)).min_by(|a, b| a.0.total_cmp(&b.0))?;
        (near.0 < friend).then_some(near.1)
    }

    pub(super) fn note_cars(&mut self) {
        let all = self.partner.map(|id| (id, &self.friend_car)).into_iter().chain(self.mates.iter().map(|(id, m)| (*id, &m.friend_car)));
        let mut c = Cars::default();
        for (id, car) in all {
            c.all.extend(car.theirs(true).map(|e| (id, e)));
            let Some(e) = car.entity().filter(|e| game::alive(*e)) else { continue };
            c.of.insert(id, e);
            if car.held() != 0 {
                c.numbers.insert(car.held(), e);
            }
        }
        c.figures = self.partner.zip(self.body.entity).into_iter().chain(self.mates.iter().filter_map(|(id, m)| Some((*id, m.body.entity?)))).collect();
        // Asked once for both: nothing between moves the player.
        let ride = game::once("player", Entity::default(), game::player).and_then(game::ride);
        if let Some((mine, _)) = ride {
            let theirs = self.partner.zip(self.their_seat).into_iter().chain(self.mates.iter().filter_map(|(id, m)| Some((*id, m.their_seat?))));
            c.riders = theirs.filter(|s| s.1.0 == mine).map(|s| s.0).chain([self.me_id]).collect();
            c.riders.sort_unstable();
        }
        self.cars_of = c;
        let mine = ride.map(|m| m.0);
        let mut along = vec![self.me_id];
        if mine.is_some() {
            along.extend(self.partner.filter(|_| self.rides_in() == mine));
            for id in self.mate_ids() {
                if self.with(id, |a| a.rides_in()) == mine {
                    along.push(id);
                }
            }
            along.sort_unstable();
        }
        self.cars_of.along = along;
    }

    pub(super) fn as_they_see(&self, mut s: State, mine: Option<(Entity, i32)>, theirs: Id, knows: bool) -> State {
        let shared = if self.hosting && self.sides.beside(theirs) { state::SHARED } else { 0 };
        s.flags = s.flags & !state::SHARED | shared;
        if let (Some(r), Some((car, _))) = (&mut s.ride, mine) {
            (r.yours, r.id) = self.named(car, theirs, knows);
        }
        s
    }

    pub(super) fn named(&self, car: Entity, theirs: Id, knows: bool) -> (bool, u16) {
        if self.friend_car.entity() == Some(car) {
            return (true, 0);
        }
        if let Some((n, _)) = self.cars_of.numbers.iter().find(|n| *n.1 == car) {
            return (false, *n);
        }
        if knows {
            let told = self.copy_number(car);
            if told != 0 {
                return (false, told);
            }
            if self.cars_of.all.contains(&(theirs, car)) {
                return (true, 0);
            }
            if let Some((id, _)) = self.cars_of.all.iter().find(|o| o.1 == car) {
                return (false, sides::rides_with(*id));
            }
        }
        (false, if self.hosting { self.own_number(car) } else { self.copy_number(car) })
    }

    /// The number the others know a car of this game by, and the one a copy of theirs was told with.
    pub(super) fn own_number(&self, car: Entity) -> u16 {
        self.sender.number_of(&self.cops.1, car)
    }
    pub(super) fn copy_number(&self, car: Entity) -> u16 {
        match self.fleet.id_of(car) {
            // Version 11 counted its police cars like the street's: such a number would mean another car there.
            0 => Some(self.cop_fleet.id_of(car)).filter(|n| sides::of_police(*n)).unwrap_or(0),
            n => n,
        }
    }

    pub(super) fn my_car_of(&self, r: &Ride) -> Option<Entity> {
        let fits = |e: &Entity| game::alive(*e) && game::model(*e) == r.model;
        let far = |e: &Entity| distance(game::position(*e), r.pos);
        let known = |e: &Entity| self.last_car == Some(*e) || self.used.contains(e);
        let rides = |e: &Entity| game::player().and_then(game::ride).is_some_and(|m| m.0 == *e) || far(e) < 40.0;
        if let Some(e) = self.has_mine.filter(|e| fits(e) && known(e) && rides(e)) {
            return Some(e);
        }
        self.last_car.into_iter().chain(self.used.iter().copied()).filter(fits).min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    pub(super) fn my_numbered(&self, id: u16) -> Option<Entity> {
        self.sender.find(id).or_else(|| self.cops.1.find(id)).filter(|_| id != 0 && (self.hosting || self.me_id != HOST_ID && id >> 13 == u16::from(self.me_id)))
    }

    pub(super) fn meant(&self, r: &Ride) -> Meant {
        if r.yours {
            return Meant::Mine;
        }
        let named = match sides::owner_of(r.id) {
            Some(id) if id == self.me_id => return Meant::Mine,
            Some(_) => {
                let kind = self.cars_of.all.iter().map(|c| c.1).filter(|e| game::alive(*e) && game::model(*e) == r.model);
                kind.map(|e| (distance(game::position(e), r.pos), e)).filter(|c| c.0 < 40.0).min_by(|a, b| a.0.total_cmp(&b.0)).map(|c| c.1)
            }
            None => self.cars_of.numbers.get(&r.id).copied().filter(|e| r.id != 0 && game::alive(*e)),
        };
        named.filter(|e| self.friend_car.entity() != Some(*e)).map_or(Meant::Theirs, Meant::Another)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Meant {
    Mine,
    Another(Entity),
    Theirs,
}
