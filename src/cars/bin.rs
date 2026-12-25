use super::*;

/// Things on their way out. This is the most delicate thing the mod does to the game, so there is one order of
/// steps, all of it in [`decide`]; what the game says goes in as [`Facts`], and nothing here acts otherwise.
///
/// Time is the bin's own, which stands still in a pause, a loading screen or a hang. One round is one call
/// from one of the game's scripts, about ten in a frame.
///
/// Both:
///  1. Seen: left alone for [`REST_MS`], as something may still be going on with it this frame.
///  2. Asked for: only looked whether it is gone. A second DELETE_PED while the game takes someone apart over
///     several frames crashed it (0x24A5EEE; FasterMP's DeleteLedger, world.rs, GPL-3.0-or-later). Asked again
///     after [`AGAIN_MS`], a car after [`CAR_AGAIN_MS`], as the game refuses that by itself.
///  3. Whose round: the game deletes and gives back only for the script that made it. In any other nothing is
///     done and nothing looked at, for however long. One of the game's own, taken over for a while, holds none
///     of the scripts' places: forgotten after [`GIVE_UP_MS`].
///  4. Physics or animation at work: not this moment.
///
/// Then someone:
///  5. Carried, limp or getting up, in a scene or about to begin one: never deleted. The dead count only when
///     carried. In a scene they are told once to get up; if that doesn't end it they are put out of sight.
///     Limp they go out of sight at once, but keep their collision: without it a limp body falls through the
///     ground. Then it has to be over for [`CALM_MS`].
///  6. In a car that goes too, with everyone in it: the car is stopped, hidden, frozen and without collision
///     first, and they go after [`HALT_FRAMES`] frames, once it stands. In one that stays: once it stands.
///  7. Deleted.
///
/// A car:
///  5. The player or someone made here or by the story uses it: it stays, for however long.
///  6. Anyone else in it, or in it until a moment ago (so people go before their car), or someone near is
///     getting into one: it waits. So it does in the middle of a crash, for [`CRASH_MOST_MS`] at most, or for
///     [`THROWN_MOST_MS`] while it is still thrown about: what the physics still keep of the two would be about
///     a car that is gone.
///  7. Deleted.
///
/// Giving up: what steps 4 to 6 held for [`GIVE_UP_MS`] of its own script's time, or what is still there after
/// it was asked for, is given back: the game then takes it away itself when nobody is near, and the place it
/// held is free. So is the oldest when more than [`MOST_HIDDEN`] are out of sight.
///
/// Bounded: [`LOOKS`] are looked at in a round of the script that made them, [`LOOKS_ELSEWHERE`] in any other,
/// [`MOST_AT_ONCE`] things done, one deleted every [`GONE_MS`], [`MOST_KEPT`] kept.
#[derive(Default)]
pub struct Bin {
    list: Vec<Trash>,
    leaving: Vec<Leaving>,
    /// Cars that stay in the street as the game's own, and since when. It takes them back only from the script that made them.
    given: Vec<(Entity, Option<f64>)>,
    parted: Every,
    deleted: Every,
    halts: Halts,
    clock: Clock,
    turn: usize,
}

struct Trash {
    entity: Entity,
    vehicle: bool,
    next: f64,
    past: Past,
}

#[derive(Clone, Copy, Debug, Default)]
struct Past {
    since: Option<f64>,
    ours: Option<f64>,
    busy: Option<f64>,
    scene: Option<f64>,
    up: Option<f64>,
    out: Option<f64>,
    hidden: bool,
    asked: Option<f64>,
    told: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Whose {
    #[default]
    Here,
    Elsewhere,
    Nobodys,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Seats {
    #[default]
    Empty,
    Strangers,
    Known,
}

#[derive(Clone, Copy, Debug, Default)]
struct Facts {
    whose: Whose,
    still: bool,
    crowded: bool,
    dead: bool,
    down: bool,
    scene: bool,
    begun: bool,
    carried: bool,
    near: bool,
    ride: Option<InCar>,
    seats: Seats,
    crashing: bool,
    thrown: bool,
    boarding: bool,
}

#[derive(Clone, Copy, Debug)]
struct InCar {
    goes: bool,
    held: Option<(f64, u32)>,
    speed: f32,
    up: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    Wait(f64),
    NextRound,
    GetUp,
    GetOut,
    Hide { limp: bool },
    Halt,
    Delete,
    GiveBack,
    Forget,
}

const GIVE_UP_MS: f64 = 120_000.0;
const AGAIN_MS: f64 = 10_000.0;
const CAR_AGAIN_MS: f64 = 1000.0;
const CALM_MS: f64 = 400.0;
const SCENE_MOST_MS: f64 = 6000.0;
const BOARDING_MOST_MS: f64 = 10_000.0;
const HALT_FRAMES: u32 = 3;
const HALT_MS: f64 = 1000.0;
const LOOK_MS: f64 = 50.0;
const MOST_HIDDEN: usize = 16;
const LOOKS: usize = 8;
const LOOKS_ELSEWHERE: usize = 2;
const MOST_AT_ONCE: usize = 3;
const GONE_MS: f64 = 50.0;
const CRASH_MOST_MS: f64 = 2000.0;
const THROWN_MOST_MS: f64 = 15_000.0;
const THROWN: f32 = 2.0;
const MOST_KEPT: usize = 512;
/// Cars and people that weren't there within LATE_S, and whether each is a car.
static LATER: std::sync::Mutex<Vec<(Creating, bool)>> = std::sync::Mutex::new(Vec::new());
const MOST_LATER: usize = 64;

impl Past {
    fn watched(&self, t: f64, vehicle: bool) -> bool {
        self.asked.is_some_and(|a| t - a < if vehicle { CAR_AGAIN_MS } else { AGAIN_MS })
    }
}

fn decide(t: f64, vehicle: bool, p: &mut Past, f: &Facts) -> Do {
    let since = *p.since.get_or_insert(t);
    if p.watched(t, vehicle) {
        return Do::Wait(LOOK_MS);
    }
    match f.whose {
        Whose::Here => {}
        Whose::Nobodys if t - since > GIVE_UP_MS => return Do::Forget,
        Whose::Elsewhere | Whose::Nobodys => return Do::NextRound,
    }
    let ours = t - *p.ours.get_or_insert(t);
    let long = ours > GIVE_UP_MS;
    if vehicle && f.seats == Seats::Known {
        p.busy = Some(t);
        return Do::Wait(if long { 1000.0 } else { 100.0 });
    }
    if long && p.asked.is_some() {
        return Do::GiveBack;
    }
    if !f.still {
        return if ours > 2.0 * GIVE_UP_MS { Do::GiveBack } else { Do::NextRound };
    }
    let step = if vehicle { car(t, ours, p, f) } else { someone(t, p, f) };
    match step {
        Some(Do::Wait(_)) if long || f.crowded && p.hidden => Do::GiveBack,
        Some(step) => step,
        None if p.busy.is_some_and(|b| t - b < CALM_MS) => Do::Wait(LOOK_MS),
        None => {
            p.asked = Some(t);
            Do::Delete
        }
    }
}

fn someone(t: f64, p: &mut Past, f: &Facts) -> Option<Do> {
    let lies = !f.dead && f.down;
    let scene = !f.dead && (f.scene || f.begun && p.up.is_none_or(|u| t - u < CALM_MS));
    if lies || scene || f.carried {
        p.busy = Some(t);
        if scene {
            let since = *p.scene.get_or_insert(t);
            if p.up.is_none() && f.near && !lies && !f.carried {
                p.up = Some(t);
                return Some(Do::GetUp);
            }
            if !p.hidden && !f.carried && !lies && t - since > SCENE_MOST_MS {
                p.hidden = true;
                return Some(Do::Hide { limp: false });
            }
        }
        if lies && !p.hidden && !f.carried {
            p.hidden = true;
            return Some(Do::Hide { limp: true });
        }
        return Some(Do::Wait(if p.hidden && !lies { 1000.0 } else { LOOK_MS }));
    }
    let c = f.ride?;
    let stands = c.speed < STANDS;
    match c.held {
        Some((ms, frames)) if c.goes => (frames < HALT_FRAMES || !stands && ms < HALT_MS).then_some(Do::Wait(LOOK_MS)),
        None if c.goes && !f.boarding => Some(Do::Halt),
        _ if !c.goes && c.up && !f.dead => {
            if p.out.is_some_and(|o| t - o < 1000.0) {
                return Some(Do::Wait(LOOK_MS));
            }
            p.out = Some(t);
            Some(Do::GetOut)
        }
        _ => (!stands).then_some(Do::Wait(LOOK_MS)),
    }
}

fn car(t: f64, ours: f64, p: &mut Past, f: &Facts) -> Option<Do> {
    if f.seats != Seats::Empty {
        p.busy = Some(t);
        return Some(Do::Wait(100.0));
    }
    if f.crashing && ours < if f.thrown { THROWN_MOST_MS } else { CRASH_MOST_MS } {
        return Some(Do::Wait(100.0));
    }
    (f.boarding && ours < BOARDING_MOST_MS).then_some(Do::Wait(KEPT_MS))
}

#[derive(Default)]
struct Clock {
    ms: f64,
    at: f64,
}

impl Clock {
    fn go(&mut self, now: f64) -> f64 {
        self.ms += (now - std::mem::replace(&mut self.at, now)).clamp(0.0, 100.0);
        self.ms
    }
}

struct Leaving {
    car: Entity,
    driver: Entity,
    speed: f32,
    since: Option<f64>,
}

const PART_MS: f64 = 1000.0;

#[derive(Debug, PartialEq)]
enum Parting {
    Go,
    Wait,
    TakeAway,
}

fn parting(waited: f64, there: bool, ours: bool, ready: bool) -> Parting {
    match there && waited <= PART_MS {
        true if ours && ready => Parting::Go,
        true => Parting::Wait,
        false => Parting::TakeAway,
    }
}

/// Cars in the bin held still, out of sight and without collision, while the people in them go. Someone
/// taken out of a car that rolls broke the game's physics a moment later (FasterMP #857 and #945).
#[derive(Default)]
struct Halts {
    cars: Vec<Halt>,
    turn: Every,
    looked: Every,
}

struct Halt {
    car: Entity,
    at: f64,
    frame: u32,
}

fn goes_whole(car: Entity, all: &[(Entity, bool)]) -> bool {
    all.contains(&(car, true)) && !in_use(car) && game::everyone_in(car).into_iter().all(|p| all.contains(&(p, false)))
}

impl Halts {
    fn look(&mut self, t: f64, all: &[(Entity, bool)]) {
        if self.cars.is_empty() || !self.looked.may(t, LOOK_MS) {
            return;
        }
        self.cars.retain(|h| {
            if !game::alive(h.car) {
                return false;
            }
            if goes_whole(h.car, all) || !ready(h.car) {
                return true;
            }
            game::put_away(h.car, false);
            false
        });
    }

    fn held(&self, t: f64, car: Entity) -> Option<(f64, u32)> {
        self.cars.iter().find(|h| h.car == car).map(|h| (t - h.at, game::FRAME.load(Relaxed).wrapping_sub(h.frame)))
    }

    fn halt(&mut self, t: f64, car: Entity) -> bool {
        let may = ready(car) && !crate::paint::busy(car) && self.turn.may(t, LOOK_MS);
        if may {
            game::push(car, [0.0; 3]);
            game::put_away(car, true);
            self.cars.push(Halt { car, at: t, frame: game::FRAME.load(Relaxed) });
        }
        may
    }
}

fn facts(t: f64, x: &Trash, crowded: bool, halts: &Halts, all: &[(Entity, bool)]) -> Facts {
    let (e, p) = (x.entity, &x.past);
    let mut f = Facts { crowded, ..Facts::default() };
    if !game::belongs_here(e) {
        let nobodys = !p.told && p.since.is_some_and(|s| t - s > GIVE_UP_MS) && !game::in_story(e);
        f.whose = if nobodys { Whose::Nobodys } else { Whose::Elsewhere };
        return f;
    }
    f.still = game::still(e) && !crate::paint::busy(e);
    if x.vehicle {
        let seated: Vec<Entity> = game::everyone_in(e);
        f.seats = match () {
            () if in_use(e) || seated.iter().any(|p| game::is_player(*p) || game::belongs_here(*p)) => Seats::Known,
            () if seated.is_empty() => Seats::Empty,
            () => Seats::Strangers,
        };
        f.crashing = f.still && f.seats == Seats::Empty && game::collided(e) && !game::asleep(e);
        f.thrown = f.crashing && game::speed(e) > THROWN;
        f.boarding = f.still && f.seats == Seats::Empty && !f.crashing && someone_boards(e);
        return f;
    }
    if !f.still {
        return f;
    }
    f.carried = game::carried(e);
    f.dead = game::dead(e);
    if !f.dead {
        f.down = game::down(e);
        f.scene = game::in_or_leaving(e);
        f.begun = game::scene_has(e);
        f.near = game::player().is_some_and(|p| distance(game::position(p), game::position(e)) < 100.0);
    }
    if let Some(car) = game::vehicle_of(e) {
        let goes = goes_whole(car, all);
        let c = InCar { goes, held: halts.held(t, car), speed: game::speed(car), up: !goes && super::aboard::airborne(car) };
        f.boarding = c.goes && c.held.is_none() && halts.turn.due(t) && someone_boards(car);
        f.ride = Some(c);
    }
    f
}

fn someone_boards(car: Entity) -> bool {
    people_near(game::position(car)).into_iter().any(game::boarding)
}

impl Bin {
    pub fn vehicles(&self) -> impl Iterator<Item = Entity> + '_ {
        self.list.iter().filter(|x| x.vehicle).map(|x| x.entity).chain(self.leaving.iter().map(|l| l.car))
    }

    pub fn people(&self) -> Vec<Entity> {
        self.list.iter().filter(|x| !x.vehicle).map(|x| x.entity).chain(self.leaving.iter().map(|l| l.driver)).collect()
    }

    pub fn add(&mut self, e: Entity, vehicle: bool) {
        if self.list.iter().any(|x| x.entity == e) {
            return;
        }
        if self.list.len() >= MOST_KEPT {
            self.list.remove(0);
        }
        self.list.push(Trash { entity: e, vehicle, next: 0.0, past: Past::default() });
    }

    pub(super) fn let_go(&mut self, car: Entity, driver: Entity, speed: f32) {
        self.leaving.push(Leaving { car, driver, speed, since: None });
    }

    /// It stays where it is, as this game's own.
    pub fn stays(&mut self, car: Entity) {
        if !self.given.iter().any(|g| g.0 == car) {
            self.given.push((car, None));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.leaving.is_empty() && self.given.is_empty() && self.halts.cars.is_empty()
    }

    pub fn len(&self) -> usize {
        self.list.iter().filter(|x| !x.past.hidden).count() + self.leaving.len()
    }

    /// What is known of one that is still here, for the tests.
    #[cfg(test)]
    pub(super) fn tells(&self, e: Entity) -> String {
        let (t, all) = (self.clock.ms, self.list.iter().map(|x| (x.entity, x.vehicle)).collect::<Vec<_>>());
        self.list.iter().find(|x| x.entity == e).map_or("not in the bin".into(), |x| format!("in the bin at {t:.0}, looked at again at {:.0}, {:?}, {:?}", x.next, x.past, facts(t, x, false, &self.halts, &all)))
    }

    /// Whether that car is to be taken away. One that is only let go isn't.
    pub(super) fn takes(&self, car: Entity) -> bool {
        self.list.iter().any(|x| x.vehicle && x.entity == car)
    }

    pub(super) fn cars(&self) -> usize {
        self.vehicles().count()
    }

    fn pick(&mut self, t: f64, own_round: bool) -> Vec<Entity> {
        for x in self.list.iter_mut().filter(|x| x.past.since.is_none()) {
            (x.past.since, x.next) = (Some(t), t + REST_MS);
        }
        let mut due: Vec<&Trash> = self.list.iter().filter(|x| t >= x.next).collect();
        if due.is_empty() {
            return Vec::new();
        }
        if own_round {
            due.sort_by(|a, b| a.next.total_cmp(&b.next).then(a.vehicle.cmp(&b.vehicle)));
        } else {
            let n = due.len();
            due.rotate_left(self.turn % n);
            self.turn = self.turn.wrapping_add(LOOKS_ELSEWHERE);
        }
        due.truncate(if own_round { LOOKS } else { LOOKS_ELSEWHERE });
        due.into_iter().map(|x| x.entity).collect()
    }

    fn part(&mut self, t: f64) {
        let (mut back, pace) = (Vec::new(), &mut self.parted);
        self.leaving.retain_mut(|l| {
            let (car, d) = (l.car, l.driver);
            let there = game::alive(car) && game::alive(d) && game::in_seat(car, DRIVER) == Some(d) && !in_use(car);
            let ours = there && [car, d].into_iter().all(|e| game::belongs_here(e) || !game::in_story(e));
            match parting(t - *l.since.get_or_insert(t), there, ours, ours && ready(car)) {
                Parting::Go if pace.may(t, AWAY_MS) => {
                    if ground::two_wheels(car) {
                        game::holds_on(d, false);
                    }
                    game::let_go(car, Some(d), l.speed);
                    LET_GO.fetch_add(1, Relaxed);
                }
                Parting::Go | Parting::Wait => return true,
                Parting::TakeAway => {
                    WENT.fetch_add(1, Relaxed);
                    back.extend([(d, false), (car, true)]);
                }
            }
            false
        });
        back.into_iter().for_each(|(e, vehicle)| self.add(e, vehicle));
    }

    pub fn empty(&mut self, now: f64) {
        let mut came = |c: &Creating, vehicle: bool| match c.poll() {
            Created::Waiting => true,
            Created::Failed => false,
            Created::Done(e) => {
                game::note(if vehicle { "a car came after all, and goes away" } else { "a character came after all, and goes away" });
                self.add(e, vehicle);
                false
            }
        };
        // After LATE_S they no longer count as being made, but still go away once they come: the game may have stood
        // still in a menu all that time.
        let mut later = LATER.lock().unwrap_or_else(|e| e.into_inner());
        later.retain(|(c, vehicle)| came(c, *vehicle));
        let mut late = late();
        late.retain(|(c, _, vehicle)| came(c, *vehicle));
        let too_late = late.extract_if(.., |l| l.1.elapsed().as_secs() >= LATE_S).map(|(c, _, vehicle)| (c, vehicle));
        later.extend(too_late);
        let extra = later.len().saturating_sub(MOST_LATER);
        later.drain(..extra);
        drop((late, later));
        let t = self.clock.go(now);
        if self.is_empty() {
            return;
        }
        let all: Vec<(Entity, bool)> = self.list.iter().map(|x| (x.entity, x.vehicle)).collect();
        self.halts.look(t, &all);
        if self.leaving.is_empty() && self.given.is_empty() && self.list.iter().all(|x| t < x.next) {
            return;
        }
        let own_round = game::owns_things();
        self.given.retain_mut(|(e, since)| {
            let long = t - *since.get_or_insert(t) > GIVE_UP_MS;
            let now = game::alive(*e) && (long || (game::belongs_here(*e) || !game::in_story(*e)) && ready(*e));
            if now {
                game::let_go(*e, None, 0.0);
            }
            game::alive(*e) && !now
        });
        self.part(t);
        if !self.deleted.due(t) {
            return;
        }
        let hidden: Vec<Entity> = self.list.iter().filter(|x| x.past.hidden).map(|x| x.entity).collect();
        let mut done = 0;
        for e in self.pick(t, own_round) {
            if done >= if own_round { MOST_AT_ONCE } else { 1 } {
                break;
            }
            let Some(i) = self.list.iter().position(|x| x.entity == e) else { continue };
            if !game::alive(e) {
                self.list.remove(i);
                continue;
            }
            let x = &mut self.list[i];
            if x.past.watched(t, x.vehicle) {
                x.next = t + LOOK_MS;
                continue;
            }
            let crowded = hidden.len() > MOST_HIDDEN && hidden.first() == Some(&e);
            let f = facts(t, x, crowded, &self.halts, &all);
            let step = decide(t, x.vehicle, &mut x.past, &f);
            if x.past.since.is_some_and(|s| t - s > GIVE_UP_MS) && !std::mem::replace(&mut x.past.told, true) && step != Do::Forget {
                game::note(&format!("something made here is still here after two minutes: vehicle {} {step:?} {f:?}", x.vehicle));
            }
            x.next = t + LOOK_MS;
            match step {
                Do::Wait(ms) => x.next = t + ms,
                Do::NextRound => x.next = if own_round && f.whose != Whose::Here { t + 100.0 } else { t },
                Do::GetUp => game::leave_scene(e),
                Do::GetOut => game::get_out_now(e),
                Do::Hide { limp: true } => game::visible(e, false),
                Do::Hide { limp: false } => {
                    game::note("someone made here doesn't get out of a scene: out of sight until they do");
                    game::show(e, false);
                }
                Do::Halt => done += usize::from(game::vehicle_of(e).is_some_and(|c| self.halts.halt(t, c))),
                Do::Delete => {
                    #[cfg(feature = "dev")]
                    if KEEP.load(Relaxed) & if x.vehicle { 2 } else { 1 } != 0 {
                        if x.vehicle { game::put_away(e, true) } else { game::visible(e, false) }
                        x.next = f64::MAX;
                        continue;
                    }
                    let gone = game::delete(e, x.vehicle);
                    self.deleted.may(t, GONE_MS);
                    done = MOST_AT_ONCE;
                    #[cfg(feature = "dev")]
                    game::note(&format!("deleted {gone} car {} in here: {}", x.vehicle, crate::dev::count_line()));
                    if gone {
                        self.list.remove(i);
                    }
                }
                Do::GiveBack => {
                    game::note(&format!("something made here couldn't be deleted: given back to the game (vehicle {})", x.vehicle));
                    game::nothing_more(e);
                    game::let_go(e, None, 0.0);
                    self.list.remove(i);
                }
                Do::Forget => _ = self.list.remove(i),
            }
            done += usize::from(matches!(step, Do::GetUp | Do::GetOut | Do::Hide { .. } | Do::Delete | Do::GiveBack));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(n: u64) -> Entity {
        Entity { lo: n, hi: 1 }
    }

    const FREE: Facts = Facts {
        whose: Whose::Here, still: true, crowded: false, dead: false, down: false, scene: false, begun: false, carried: false, near: true, ride: None,
        seats: Seats::Empty, crashing: false, thrown: false, boarding: false,
    };

    fn all_facts(vehicle: bool) -> Vec<Facts> {
        let mut rides = vec![None];
        for goes in [false, true] {
            for held in [None, Some((40.0, HALT_FRAMES - 1)), Some((40.0, HALT_FRAMES)), Some((HALT_MS, 1)), Some((HALT_MS, 60))] {
                rides.extend([0.0, 8.0, f32::NAN].map(|speed| Some(InCar { goes, held, speed, up: false })));
                rides.push(Some(InCar { goes, held, speed: 30.0, up: true }));
            }
        }
        let mut all = Vec::new();
        for bits in 0..if vehicle { 16 } else { 512 } {
            let is = |n: u32| bits >> n & 1 == 1;
            for whose in [Whose::Here, Whose::Elsewhere, Whose::Nobodys] {
                let f = Facts { whose, still: is(0), crowded: is(1), boarding: is(2), crashing: vehicle && is(3), dead: is(3), down: is(4), scene: is(5), begun: is(6), carried: is(7), near: is(8), ..FREE };
                match vehicle {
                    true => all.extend([Seats::Empty, Seats::Strangers, Seats::Known].map(|seats| Facts { seats, ..f })),
                    false => all.extend(rides.iter().map(|r| Facts { ride: *r, ..f })),
                }
            }
        }
        all
    }

    fn all_pasts() -> Vec<Past> {
        const AGO: fn(f64) -> Option<f64> = |ms| Some(T - ms);
        let mut all = Vec::new();
        for since in [None, AGO(5000.0), AGO(GIVE_UP_MS + 1.0), AGO(2.0 * GIVE_UP_MS + 1.0)] {
            for asked in [None, AGO(100.0), AGO(CAR_AGAIN_MS), AGO(AGAIN_MS)] {
                for busy in [None, AGO(CALM_MS - 1.0), AGO(CALM_MS)] {
                    for (scene, up) in [(None, None), (AGO(100.0), AGO(100.0)), (AGO(SCENE_MOST_MS + 1.0), None), (AGO(SCENE_MOST_MS + 1.0), AGO(CALM_MS))] {
                        for hidden in [false, true] {
                            all.push(Past { since, ours: since, busy, scene, up, out: None, hidden, asked, told: false });
                        }
                    }
                }
            }
        }
        all
    }
    const T: f64 = 1e6;

    /// The game stood still in a menu for longer than one waits for a car. It comes when the game goes on.
    #[test]
    fn a_car_that_comes_a_minute_late_still_goes_away() {
        const MODEL: u64 = 77;
        use crate::game::pretend;
        let _game = pretend::start();
        let long_ago = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(60)).expect("a clock");
        late().push((game::create_vehicle(MODEL, [500.0, 0.0, 0.0], 0.0, None).expect("asked for"), long_ago, true));
        let there = || pretend::with(|w| w.all.values().filter(|t| t.car && t.model == MODEL).count());
        let (mut bin, mut came) = (Bin::default(), false);
        for _ in 0..600 {
            pretend::step(16.0);
            bin.empty(pretend::time().expect("a game").1);
            came |= there() > 0;
        }
        assert!(came && there() == 0, "came {came}, there {}", there());
        assert!(late().iter().all(|l| l.0.model() != MODEL) && LATER.lock().unwrap().iter().all(|l| l.0.model() != MODEL));
    }

    #[test]
    fn whatever_the_game_says_nobody_is_deleted_at_a_bad_moment_and_nothing_waits_for_ever() {
        let (mut n, mut deleted, mut given) = (0, 0, 0);
        for past in all_pasts() {
            for f in all_facts(false) {
                let mut p = past;
                let step = decide(T, false, &mut p, &f);
                let why = || format!("{step:?} {past:?} {f:?}");
                n += 1;
                let here = f.whose == Whose::Here;
                let long = past.ours.is_some_and(|o| T - o > GIVE_UP_MS);
                let watched = past.asked.is_some_and(|a| T - a < AGAIN_MS);
                let scene = !f.dead && (f.scene || f.begun && past.up.is_none_or(|u| T - u < CALM_MS));
                let body = scene || f.carried || !f.dead && f.down;
                if step != Do::Forget && !matches!(step, Do::Wait(_) | Do::NextRound) {
                    assert!(here && !watched, "{}", why());
                    assert!(f.still || step == Do::GiveBack, "{}", why());
                }
                match step {
                    Do::Delete => {
                        deleted += 1;
                        assert!(!body && past.busy.is_none_or(|b| T - b >= CALM_MS), "{}", why());
                        assert!(f.ride.is_none_or(|c| c.speed < STANDS || c.goes && c.held.is_some_and(|h| h.0 >= HALT_MS && h.1 >= HALT_FRAMES)), "{}", why());
                        assert!(f.ride.is_none_or(|c| !c.goes || f.boarding || c.held.is_some_and(|h| h.1 >= HALT_FRAMES)), "{}", why());
                        assert_eq!(p.asked, Some(T), "{}", why());
                    }
                    Do::GetUp => assert!(scene && past.up.is_none() && f.near && !f.down && !f.carried && p.up == Some(T), "{}", why()),
                    Do::GetOut => assert!(!f.carried && !f.dead && f.ride.is_some_and(|c| !c.goes && c.up) && p.out == Some(T), "{}", why()),
                    Do::Hide { limp } => assert!(body && !f.carried && limp == f.down && !past.hidden && p.hidden, "{}", why()),
                    Do::Halt => assert!(!body && !f.boarding && f.ride.is_some_and(|c| c.goes && c.held.is_none()), "{}", why()),
                    Do::GiveBack => {
                        given += 1;
                        assert!(long || f.crowded && past.hidden, "{}", why());
                    }
                    Do::Forget => assert!(f.whose == Whose::Nobodys, "{}", why()),
                    Do::Wait(ms) => assert!(watched || !long || ms <= LOOK_MS && past.busy.is_some_and(|b| T - b < CALM_MS) && !body, "{}", why()),
                    Do::NextRound => assert!(!here || !f.still && past.ours.is_none_or(|o| T - o <= 2.0 * GIVE_UP_MS), "{}", why()),
                }
            }
        }
        assert!(n > 2_000_000 && deleted > 1000 && given > 1000, "{n} {deleted} {given}");
    }

    #[test]
    fn whatever_the_game_says_a_car_never_goes_from_under_someone() {
        for past in all_pasts() {
            for f in all_facts(true) {
                let mut p = past;
                let step = decide(T, true, &mut p, &f);
                let why = || format!("{step:?} {past:?} {f:?}");
                let long = past.ours.is_some_and(|o| T - o > GIVE_UP_MS);
                let watched = past.asked.is_some_and(|a| T - a < CAR_AGAIN_MS);
                let boards = f.boarding && past.ours.is_none_or(|o| T - o < BOARDING_MOST_MS);
                let crashes = f.crashing && past.ours.is_none_or(|o| T - o < CRASH_MOST_MS);
                match step {
                    Do::Delete => assert!(f.whose == Whose::Here && f.still && !watched && f.seats == Seats::Empty && !boards && !crashes
                        && past.busy.is_none_or(|b| T - b >= CALM_MS), "{}", why()),
                    Do::GiveBack => assert!(f.whose == Whose::Here && !watched && f.seats != Seats::Known && (long || f.crowded && past.hidden), "{}", why()),
                    Do::Forget => assert!(f.whose == Whose::Nobodys && !watched, "{}", why()),
                    Do::Wait(_) => assert!(watched || f.seats == Seats::Known || !long || past.busy.is_some_and(|b| T - b < CALM_MS), "{}", why()),
                    Do::NextRound => assert!(f.whose != Whose::Here || !f.still, "{}", why()),
                    Do::GetUp | Do::GetOut | Do::Hide { .. } | Do::Halt => panic!("{}", why()),
                }
            }
        }
    }

    fn life(vehicle: bool, ms: f64, gone_after: f64, says: impl Fn(f64, &Past) -> Facts) -> Vec<(f64, Do)> {
        let (mut p, mut all, mut t) = (Past::default(), Vec::new(), 0.0);
        while t < ms {
            if p.asked.is_some_and(|a| t - a >= gone_after) {
                break;
            }
            let f = says(t, &p);
            let step = decide(t, vehicle, &mut p, &f);
            t += match step {
                Do::Wait(ms) => ms,
                Do::NextRound => 16.0,
                Do::GiveBack | Do::Forget => {
                    all.push((t, step));
                    break;
                }
                _ => {
                    all.push((t, step));
                    LOOK_MS
                }
            };
        }
        all
    }

    fn steps(all: &[(f64, Do)]) -> Vec<Do> {
        all.iter().map(|s| s.1).collect()
    }

    #[test]
    fn someone_is_asked_for_once_and_then_only_watched() {
        assert_eq!(life(false, 60_000.0, 1000.0, |_, _| FREE), [(0.0, Do::Delete)]);
        let all = life(false, 1e6, f64::MAX, |_, _| FREE);
        assert!(all.windows(2).all(|w| w[1].0 - w[0].0 >= AGAIN_MS) && all.len() <= 14, "{all:?}");
        assert!(all.last().is_some_and(|l| l.1 == Do::GiveBack && l.0 < GIVE_UP_MS + 2.0 * AGAIN_MS));
        assert!(all[..all.len() - 1].iter().all(|s| s.1 == Do::Delete));
        for f in [Facts { down: true, ..FREE }, Facts { scene: true, ..FREE }, Facts { whose: Whose::Elsewhere, ..FREE }] {
            assert_eq!(life(false, 9000.0, f64::MAX, |t, _| if t < 1.0 { FREE } else { f }), [(0.0, Do::Delete)]);
        }
    }

    #[test]
    fn whoever_is_in_a_scene_gets_up_before_they_are_deleted() {
        let up = |t: f64, p: &Past| Facts { scene: p.up.is_none_or(|u| t < u + 1500.0), begun: true, ..FREE };
        let all = life(false, 60_000.0, 0.0, up);
        assert_eq!(steps(&all), [Do::GetUp, Do::Delete]);
        assert!((1500.0 + CALM_MS - 60.0..1500.0 + CALM_MS + 100.0).contains(&all[1].0), "{all:?}");
        assert_eq!(steps(&life(false, 60_000.0, 0.0, |t, _| Facts { begun: t < 6000.0, ..FREE })), [Do::GetUp, Do::Delete]);
        let all = life(false, 1e6, 0.0, |_, _| Facts { scene: true, begun: true, ..FREE });
        assert_eq!(steps(&all), [Do::GetUp, Do::Hide { limp: false }, Do::GiveBack]);
        assert!(all[1].0 < 6200.0 && all[2].0 < GIVE_UP_MS + 1100.0, "{all:?}");
        assert_eq!(steps(&life(false, 1e6, 0.0, |t, _| Facts { scene: t < 20_000.0, near: false, ..FREE })), [Do::Hide { limp: false }, Do::Delete]);
        assert_eq!(steps(&life(false, 5000.0, 0.0, |t, _| Facts { scene: t % 400.0 < 300.0, near: false, ..FREE })), []);
    }

    #[test]
    fn someone_lying_is_deleted_only_once_up_a_while() {
        for up in [500.0, 4000.0, 9980.0, 10_000.0, 60_000.0] {
            let all = life(false, 1e6, 0.0, |t, _| Facts { down: t < up, ..FREE });
            assert_eq!(steps(&all), [Do::Hide { limp: true }, Do::Delete]);
            assert!((up + CALM_MS - 60.0..up + CALM_MS + 60.0).contains(&all[1].0), "{all:?}");
        }
        assert_eq!(steps(&life(false, 1e6, 0.0, |_, _| Facts { down: true, ..FREE })), [Do::Hide { limp: true }, Do::GiveBack]);
        assert_eq!(steps(&life(false, 1e6, 0.0, |_, _| Facts { down: true, dead: true, ..FREE })), [Do::Delete]);
        let all = life(false, 1e6, 0.0, |t, _| Facts { down: true, dead: true, carried: t < 30_000.0, ..FREE });
        assert!(all.len() == 1 && all[0].1 == Do::Delete && all[0].0 >= 30_000.0, "{all:?}");
    }

    #[test]
    fn nobody_is_taken_out_of_a_car_that_rolls() {
        let held = |ms, frames, speed| Facts { ride: Some(InCar { goes: true, held: Some((ms, frames)), speed, up: false }), ..FREE };
        let free = |f: Facts| decide(0.0, false, &mut Past::default(), &f) == Do::Delete;
        assert!(!free(held(40.0, HALT_FRAMES - 1, 0.0)) && free(held(40.0, HALT_FRAMES, 0.0)));
        assert!(!free(held(HALT_MS - 1.0, 60, 8.0)) && free(held(HALT_MS, 60, 8.0)), "a second at most");
        assert!(!free(held(HALT_MS, 1, 0.0)), "one long frame isn't a few");
        let stays = |goes, speed| move |_: f64, _: &Past| Facts { ride: Some(InCar { goes, held: None, speed, up: false }), ..FREE };
        for speed in [0.0, 30.0, f32::NAN] {
            assert_eq!(life(false, 1.0, 0.0, stays(true, speed)), [(0.0, Do::Halt)]);
        }
        assert_eq!(steps(&life(false, 1e6, 0.0, stays(false, 0.1))), [Do::Delete]);
        assert_eq!(steps(&life(false, 1e6, 0.0, stays(false, 0.6))), [Do::GiveBack]);
    }

    #[test]
    fn a_car_waits_for_whoever_sits_in_it_and_strangers_may_keep_it() {
        let sits = |seats, until: f64| move |t: f64, _: &Past| if t < until { Facts { seats, ..FREE } } else { FREE };
        let all = life(true, 1e6, 0.0, sits(Seats::Known, 3000.0));
        assert!(steps(&all) == [Do::Delete] && all[0].0 >= 3000.0 + CALM_MS - 100.0, "{all:?}");
        assert_eq!(life(true, 1e6, 0.0, sits(Seats::Known, f64::MAX)), []);
        assert_eq!(steps(&life(true, 1e6, 0.0, sits(Seats::Strangers, f64::MAX))), [Do::GiveBack]);
        let all = life(true, 1e6, 0.0, |_, _| Facts { boarding: true, ..FREE });
        assert!(steps(&all) == [Do::Delete] && (9000.0..12_000.0).contains(&all[0].0), "{all:?}");
        let all = life(true, 1e6, f64::MAX, |_, _| FREE);
        assert!(all.windows(2).all(|w| w[1].0 - w[0].0 >= CAR_AGAIN_MS) && all.last().unwrap().1 == Do::GiveBack);
    }

    #[test]
    fn only_the_script_that_made_it_does_anything_and_its_time_starts_with_its_first_round() {
        for vehicle in [false, true] {
            let other = |whose, until: f64| move |t: f64, _: &Past| Facts { whose: if t < until { whose } else { Whose::Here }, ..FREE };
            assert_eq!(life(vehicle, 1e6, 0.0, other(Whose::Elsewhere, f64::MAX)), []);
            let all = life(vehicle, 1e6, 0.0, other(Whose::Elsewhere, 3.0 * GIVE_UP_MS));
            assert_eq!(steps(&all), [Do::Delete], "not given back untried");
            assert_eq!(steps(&life(vehicle, 1e6, 0.0, other(Whose::Nobodys, f64::MAX))), [Do::Forget]);
            let busy = |t: f64, _: &Past| Facts { still: t % 100.0 > 30.0, ..FREE };
            assert_eq!(steps(&life(vehicle, 1e6, 0.0, busy)), [Do::Delete]);
            assert_eq!(steps(&life(vehicle, 1e6, 0.0, |_, _| Facts { still: false, ..FREE })), [Do::GiveBack]);
        }
    }

    #[test]
    fn a_loading_screen_doesnt_count() {
        let mut c = Clock::default();
        assert!(c.go(1e6) <= 100.0, "the first look is long after the game began");
        (1..100).for_each(|i| _ = c.go(1e6 + f64::from(i) * 16.0));
        let was = c.ms;
        assert!(c.go(1.6e6) - was <= 100.0);
        let was = c.ms;
        assert!((0..10).all(|_| c.go(1.6e6) == was));
    }

    #[test]
    fn what_is_thrown_away_rests_first_and_of_those_due_at_once_people_go_first() {
        let mut b = Bin::default();
        b.add(e(1), true);
        b.add(e(2), false);
        b.add(e(2), false);
        assert_eq!(b.len(), 2);
        assert!(b.pick(1000.0, true).is_empty() && b.pick(1000.0 + REST_MS - 1.0, true).is_empty());
        assert_eq!(b.pick(1000.0 + REST_MS, true), [e(2), e(1)]);
        b.add(e(3), false);
        assert_eq!(b.pick(1000.0 + REST_MS, true), [e(2), e(1)], "the new one rests");
        b.list[1].next = 1000.0 + REST_MS + 50.0;
        assert_eq!(b.pick(1000.0 + REST_MS + 60.0, true), [e(1), e(2)]);
    }

    #[test]
    fn a_full_bin_costs_a_few_looks_a_round_and_all_get_their_turn() {
        let mut b = Bin::default();
        (1..=700).for_each(|n| b.add(e(n), n % 2 == 0));
        assert_eq!(b.list.len(), MOST_KEPT);
        b.pick(0.0, true);
        let mut seen = HashSet::new();
        for frame in 0..64 {
            let t = 1000.0 + f64::from(frame) * 16.0;
            for round in 0..10 {
                let own = round == 3;
                let now = b.pick(t, own);
                assert!(now.len() <= if own { LOOKS } else { LOOKS_ELSEWHERE });
                for x in b.list.iter_mut().filter(|x| own && now.contains(&x.entity)) {
                    x.next = t + LOOK_MS;
                    seen.insert(x.entity);
                }
            }
        }
        assert_eq!(seen.len(), MOST_KEPT);
    }

    #[test]
    fn those_out_of_sight_hold_nothing_up_and_the_oldest_of_too_many_is_given_back() {
        let mut b = Bin::default();
        b.add(e(1), false);
        b.list[0].past.hidden = true;
        assert_eq!((b.len(), b.is_empty(), b.people()), (0, false, vec![e(1)]));
        let mut p = Past { hidden: true, since: Some(0.0), ours: Some(0.0), scene: Some(0.0), up: Some(0.0), ..Past::default() };
        let f = Facts { scene: true, ..FREE };
        assert!(matches!(decide(9000.0, false, &mut p, &f), Do::Wait(_)));
        assert_eq!(decide(9000.0, false, &mut p, &Facts { crowded: true, ..f }), Do::GiveBack);
    }

    #[test]
    fn a_car_is_let_go_only_in_a_round_that_may() {
        assert_eq!(parting(5.0, true, true, true), Parting::Go);
        assert_eq!(parting(5.0, true, false, false), Parting::Wait, "another script's round");
        assert_eq!(parting(5.0, true, true, false), Parting::Wait, "the game is at it");
        assert_eq!(parting(5.0, false, false, false), Parting::TakeAway, "the driver is out");
        assert_eq!(parting(PART_MS + 1.0, true, true, true), Parting::TakeAway, "it stood there too long");
        let mut b = Bin::default();
        b.let_go(e(1), e(2), 12.0);
        assert!(!b.is_empty() && b.people() == [e(2)] && b.vehicles().eq([e(1)]) && (b.len(), b.cars()) == (1, 1));
    }

    #[test]
    fn a_car_still_held_keeps_the_bin_going_until_it_is_let_go() {
        let mut b = Bin::default();
        b.halts.cars.push(Halt { car: e(1), at: 0.0, frame: 0 });
        assert!(!b.is_empty() && b.len() == 0);
    }
}
