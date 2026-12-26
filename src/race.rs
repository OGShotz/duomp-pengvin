use crate::cars::{self, Wheels};
use crate::game::{self, Align, DRIVER, Entity};
use crate::link::Id;
use crate::rivals::{self, Rivals, SKILLS};
use crate::tracks::Tracks;
use crate::lobby::{ABREAST, Answer, Lobby, Plan, View};
use crate::paint::{Dress, Wanted};
use crate::referee::{How, Progress, Talk, Track, Who, clock, distance2};

/// The cars to choose from, by the game's name for each model (the low half of MurmurHash3 x64 of emerus, furia,
/// tempesta, thrax, vitello, zorrusso, banshee, carbonizzare, comet7, coquette4, elegy, growler, italirsx, jugular,
/// neon, cheetah2, infernus2, gauntlet4, dominator9, sultan and vectre).
pub const CARS: [(&str, u64); 21] = [
    ("Emerus", 0x9132_B1FA_6B15_6C7C),
    ("Furia", 0x53A3_F4AE_497E_0C3B),
    ("Tempesta", 0xC5DF_EB18_0225_A12A),
    ("Thrax", 0x9861_6824_B640_027A),
    ("Vitello", 0xB6D4_DCD1_E5AC_CBE0),
    ("Zorrusso", 0xE2DB_600C_92AC_9F01),
    ("Banshee", 0x4892_BE1F_9E76_DE37),
    ("Carbonizzare", 0xAB50_F481_7420_4E80),
    ("Comet S2", 0xF061_C096_18DF_81F2),
    ("Coquette D10", 0x96F7_9E5E_3405_B7E9),
    ("Elegy", 0xD3A1_9CEC_E719_C563),
    ("Growler", 0x45F4_1128_D3E3_CCE2),
    ("Itali RSX", 0xFC18_EF4C_CE88_602D),
    ("Jugular", 0x910B_1F81_91B0_BE04),
    ("Neon", 0xE37C_F089_BDAF_E9F0),
    ("Cheetah", 0xA7F6_AF9F_0637_077C),
    ("Infernus", 0x5416_13F9_417C_82BA),
    ("Gauntlet Hellfire", 0x1E4C_5B33_9626_C217),
    ("Dominator GT", 0x72D7_BF7E_D381_CA0C),
    ("Sultan", 0x17E4_7FD6_41C9_4862),
    ("Vectre", 0xCAD6_2DB3_5E82_D608),
];
/// From how far off the start a player can say that they are ready, and how far they may go from it again.
const AT_START: f32 = 45.0;
const LEFT_START: f32 = 120.0;
const CLEAR_MS: f64 = 10_000.0;
const PLACES: u8 = 6;
const THERE: f32 = 30.0;
const AWAY: f32 = 60.0;
const MISSION_MS: f64 = 500.0;
const LEFT_FAR: f32 = 150.0;
const MOST_LEFT: usize = 4;

const HELD_MS: f64 = 700.0;
const FLASH_MS: f64 = 3500.0;
const GREEN: u32 = 0x5AFF_5AFF;
const RED: u32 = 0xFF5A_5AFF;

/// The horn says what a controller has no key for: a tap and holding it are two different words. Only listened to
/// while a track is made or at the start of an open race.
#[derive(Default)]
struct Horn {
    /// Since when it is held and where that was; whether holding it has been heard.
    since: Option<(f64, [f32; 3], bool)>,
    listening: bool,
    /// It was held already as listening began, so that press isn't meant for this.
    stale: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Honk {
    Tap([f32; 3]),
    Held,
}
impl Horn {
    fn hear(&mut self, now: f64, listens: bool, down: bool, here: [f32; 3]) -> Option<Honk> {
        if !std::mem::replace(&mut self.listening, listens) {
            self.stale = down;
        }
        self.stale &= down;
        if !listens || self.stale {
            self.since = None;
            return None;
        }
        match &mut self.since {
            None if down => self.since = Some((now, here, false)),
            Some((at, _, heard)) if down && !*heard && now - *at >= HELD_MS => {
                *heard = true;
                return Some(Honk::Held);
            }
            Some((_, spot, heard)) if !down => {
                let tap = (!*heard).then_some(Honk::Tap(*spot));
                self.since = None;
                return tap;
            }
            _ => {}
        }
        None
    }
}

/// What the player wants of the race, from the menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Open,
    Ready,
    /// Ready, or not any more.
    Turn,
    NotNow,
    Go,
    Close,
    Stop,
}

/// What a player races in.
pub struct Garage {
    /// One of [`CARS`], or their own behind the last of them.
    at: usize,
    pub upgraded: bool,
    /// How many stand beside each other in a race this player opens: one of [`ABREAST`].
    beside: usize,
    /// Opponents nobody plays in a race this player opens, and how good they are.
    pub npcs: (u8, u8),
    /// As it was when they said that they are ready.
    mine: Option<Mine>,
}
#[derive(Clone, Copy, Debug)]
struct Mine {
    model: u64,
    want: Wanted,
    /// Their own car, that they came in and race in.
    own: Option<Entity>,
    /// The car they came in and leave beside the start.
    leaves: Option<Entity>,
}
impl Default for Garage {
    fn default() -> Garage {
        Garage { at: 0, upgraded: true, beside: 2, npcs: (0, 1), mine: None }
    }
}
impl Garage {
    pub fn next(&mut self) {
        self.at = (self.at + 1) % (CARS.len() + 1);
    }
    pub fn name(&self) -> &'static str {
        CARS.get(self.at).map_or("My own car", |c| c.0)
    }
    pub fn own(&self) -> bool {
        self.at == CARS.len()
    }
    pub fn next_beside(&mut self) {
        self.beside = (self.beside + 1) % ABREAST.len();
    }
    pub fn next_npcs(&mut self) {
        self.npcs.0 = (self.npcs.0 + 1) % (rivals::MOST + 1);
    }
    pub fn next_skill(&mut self) {
        self.npcs.1 = (self.npcs.1 + 1) % SKILLS.len() as u8;
    }
    pub fn beside(&self) -> u8 {
        ABREAST[self.beside]
    }

    /// Keeps what they race in, or says why that can't be.
    fn choose(&mut self, seat: Option<i32>, own: Option<Entity>) -> Result<(), &'static str> {
        let car = match CARS.get(self.at) {
            Some((_, model)) => Mine { model: *model, want: if self.upgraded { Wanted::Upgraded } else { Wanted::AsItComes }, own: None, leaves: own },
            None => {
                let Some(e) = own.filter(|e| game::alive(*e)) else { return Err("Your own car: come to the start in it") };
                if seat.is_some_and(|s| s != DRIVER) {
                    return Err("You ride along in this car: choose one for yourself");
                }
                let model = game::model(e);
                if cars::air::flies(e) || game::train_model(model) || game::floats(e) {
                    return Err("Your own car: this one doesn't drive on roads");
                }
                Mine { model, want: Wanted::AsItComes, own, leaves: None }
            }
        };
        if !game::vehicle_model(car.model) {
            return Err("Your game doesn't have this car: choose another one");
        }
        self.mine = Some(car);
        Ok(())
    }
}

#[derive(Default)]
pub struct Race {
    pub asked: Vec<Ask>,
    pub garage: Garage,
    /// The car the player was in last, set by whoever runs this.
    pub last_car: Option<Entity>,
    /// Neither the menu nor the chat has the keys, set by whoever runs this.
    pub listens: bool,
    horn: Horn,
    lobby: Lobby,
    view: Option<View>,
    /// How far the start of the open race is.
    far: f32,
    /// The open race's start on the map and as a beam, for this race.
    sign: Option<(u32, i32, Option<i32>)>,
    /// What everybody has to see at once.
    pub news: Vec<String>,
    /// Whether they are ready now, as they have just said: until when it is shown.
    flash: Option<(f64, bool)>,
    dress: Option<Dress>,
    pub tracks: Tracks,
    pub rivals: Rivals,
    skill: u8,
    talk: Talk,
    id: Option<u32>,
    wheels: Wheels,
    way: Boarding,
    ground_at: f64,
    mission: (f64, u32),
    blip: Option<(i32, u16)>,
    old_blips: Vec<i32>,
    beam: Option<(Option<i32>, u16)>,
    old_beams: Vec<i32>,
    left: Vec<Entity>,
    pub trash: Vec<Entity>,
}

#[derive(Default)]
struct Boarding {
    car: Option<Entity>,
    going: Option<f64>,
    there: Option<f64>,
    seated: f64,
    behind: bool,
}

struct Sight<'a> {
    riding: Option<Entity>,
    off: f32,
    low: bool,
    making: bool,
    /// The car has its parts, so it can be sat in.
    fitted: bool,
    alive: &'a dyn Fn(Entity) -> bool,
    steady: &'a dyn Fn() -> bool,
    road: &'a dyn Fn() -> bool,
    clear: &'a dyn Fn() -> bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    Wait,
    Hold,
    GetOut,
    Go,
    Arrived,
    Up,
    Make,
    Lost,
    Behind,
    Sit,
}

impl Boarding {
    fn next(&self, now: f64, s: &Sight) -> Next {
        if self.car.is_some_and(|c| !(s.alive)(c)) {
            return Next::Lost;
        }
        let again = self.going.is_none_or(|at| now - at > 2500.0);
        match s.riding {
            Some(c) if Some(c) == self.car => return Next::Hold,
            Some(_) => return if again && (s.steady)() { Next::GetOut } else { Next::Wait },
            None => {}
        }
        let Some(there) = self.there.filter(|_| s.off <= AWAY) else {
            return if s.off < THERE { Next::Arrived } else if again && (s.steady)() { Next::Go } else { Next::Wait };
        };
        if s.low && (s.steady)() {
            return Next::Up;
        }
        match self.car {
            Some(_) if !s.fitted => Next::Wait,
            Some(_) if now - self.seated > 2000.0 && (s.steady)() => Next::Sit,
            Some(_) => Next::Wait,
            None if s.making => Next::Make,
            None if now - there <= 1500.0 || !(s.road)() => Next::Wait,
            None if (s.clear)() => Next::Make,
            None if now - there > CLEAR_MS && !self.behind => Next::Behind,
            None => Next::Wait,
        }
    }
}

fn barred(mission: Option<String>, known_car: impl FnOnce() -> bool) -> Option<(String, &'static str)> {
    if let Some(why) = mission {
        return Some((why, "No race during a mission"));
    }
    (!known_car()).then(|| ("this game hasn't the car".into(), "The race is in a car your game doesn't have: you're not in it"))
}

impl Race {
    pub fn placing(&self) -> bool {
        self.talk.run().is_some_and(|r| !r.off)
    }

    pub fn on(&self) -> bool {
        self.talk.run().is_some()
    }

    /// The race that is open and waits for everybody to be ready.
    pub fn open(&self) -> Option<&View> {
        self.view.as_ref()
    }

    pub fn hear(&mut self, now: f64, from: Id, partner: bool, p: &[u8]) -> bool {
        self.lobby.hear(now, from, p) || self.talk.hear(now, from, partner, p)
    }

    pub fn run(&mut self, now: f64, me: Entity, who: &Who, friend_in: Option<Entity>) -> (Vec<Vec<u8>>, Vec<String>) {
        self.old_blips.retain(|b| !game::remove_blip(*b));
        self.old_beams.retain(|b| !game::remove_checkpoint(*b));
        self.tracks.show();
        self.hear_horn(now, me);
        for ask in std::mem::take(&mut self.asked) {
            self.wanted(now, me, ask);
        }
        if let Some(s) = self.lobby.step(now, who, self.talk.running()) {
            game::note(&format!("race: {} are ready", s.seats.len()));
            self.skill = s.npcs.1;
            self.talk.start(now, s.track, s.by, s.seats, s.npcs.0, who);
        }
        self.talk.listen(now, who);
        self.view = self.lobby.view(who).filter(|_| !self.on());
        self.show_start(now, me);
        self.news.append(&mut self.lobby.news);
        self.talk.out.append(&mut self.lobby.out);
        self.talk.said.append(&mut self.lobby.said);
        let new = self.talk.run().filter(|r| Some(r.track.id) != self.id).map(|r| self.car_for(&r.track).model);
        if let Some((why, say)) = new.and_then(|model| barred(crate::missions::why(), || game::vehicle_model(model))) {
            self.talk.drop_out(&why, Some(say));
        }
        if self.placing() && game::race_off() {
            self.talk.drop_out("the game failed in what takes the player there", Some("You're out of the race: the game couldn't get you there. Restart the game to race again"));
        }
        self.keep_up();
        if self.placing() && now - self.mission.0 > MISSION_MS {
            let why = crate::missions::why();
            self.mission = (now, if why.is_some() { self.mission.1 + 1 } else { 0 });
            if let Some(why) = why.filter(|_| self.mission.1 >= 2) {
                self.talk.drop_out(&why, Some("A mission starts: you're out of the race"));
                self.keep_up();
            }
        }
        let here = game::position(me);
        let riding = game::ride(me).map(|r| r.0);
        let at = self.talk.run().map(|r| (r.track.clone(), r.slot, r.off));
        let held = match &at {
            Some((t, slot, false)) if !crate::travel::holds() => self.prepare(now, me, here, riding, t, *slot),
            _ => false,
        };
        self.talk.drive(now, who, here, held);
        self.run_rivals(now, me, here);
        self.keep_up();
        if let Some(r) = self.talk.run() {
            let (t, want) = (r.track.clone(), r.mine.done.is_none().then_some(r.mine.passed));
            self.mark(&t, want);
        }
        self.tidy(here, riding, friend_in, matches!(at, Some((_, _, false))));
        (std::mem::take(&mut self.talk.out), std::mem::take(&mut self.talk.said))
    }

    /// The opponents nobody plays, on the host's game.
    fn run_rivals(&mut self, now: f64, me: Entity, here: [f32; 3]) {
        let there = self.talk.opponents();
        let Some(r) = self.talk.run() else {
            if self.rivals.id().is_some() {
                self.rivals.end();
            }
            // The host left the race, and with them whoever their game drives.
            for (seat, _) in there.into_iter().flat_map(|t| t.1) {
                self.talk.opponent(now, seat, Progress::default(), true);
            }
            return;
        };
        let track = r.track.clone();
        if let Some((_, seats)) = there.filter(|t| t.0 == track.id && self.rivals.id() != Some(t.0)) {
            self.rivals.begin(&track, &seats, self.skill, &CARS.map(|c| c.1));
        }
        // A race alone is learnt from too: the line is there for the next one.
        if self.rivals.id() != Some(track.id) {
            self.rivals.begin(&track, &[], self.skill, &CARS.map(|c| c.1));
        }
        let n = rivals::Now { now, track: &track, abreast: self.lobby.abreast(track.id).unwrap_or(2), go_at: r.go_at, off: now >= r.go_at,
            over: r.over.is_some(), learns: r.off, me: (here, r.mine.passed) };
        for (seat, p, out) in self.rivals.run(&n, me) {
            self.talk.opponent(now, seat, p, out);
        }
    }

    fn hear_horn(&mut self, now: f64, me: Entity) {
        let making = self.tracks.making().is_some();
        // Whoever said not this time only honks. They can still say it with the key or in the menu.
        let turned_down = self.view.as_ref().is_some_and(|v| v.mine == Answer::NotNow);
        let listens = self.listens && (making || self.at_start() && !turned_down) && !self.on() && game::ride(me).is_some_and(|r| r.1 == DRIVER);
        let down = listens && crate::signals::horn_held();
        match self.horn.hear(now, listens, down, game::position(me)) {
            Some(Honk::Tap(at)) if making => {
                if let Err(why) = self.tracks.put(at) {
                    self.news.push(why.into());
                }
            }
            Some(Honk::Held) if making => {
                self.tracks.take_back();
            }
            Some(Honk::Tap(_)) => self.asked.push(Ask::Turn),
            _ => {}
        }
    }

    fn wanted(&mut self, now: f64, me: Entity, ask: Ask) {
        let ready = self.view.as_ref().is_some_and(|v| v.mine == Answer::Ready);
        if ask == Ask::Turn && ready {
            game::note("race: not ready any more");
            self.lobby.not_yet(now);
            self.flash = Some((now + FLASH_MS, false));
            return;
        }
        let ride = game::ride(me);
        // On foot it is the one they left here, not one at the other end of the town.
        let near = |e: &Entity| game::alive(*e) && distance2(game::position(*e), game::position(me)) < LEFT_START;
        let own = ride.map(|r| r.0).or(self.last_car.filter(near));
        let mission = || barred(crate::missions::why(), || true).map_or(Ok(()), |(why, say)| {
            game::note(&format!("race: {why}"));
            Err(say)
        });
        let done = match ask {
            Ask::Stop => {
                self.talk.stop(now);
                Ok(())
            }
            Ask::Open if self.on() || self.lobby.on() => Ok(()),
            Ask::Open => mission().map(|()| {
                let c = self.tracks.chosen();
                let id = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_millis()) as u32) | 1;
                let model = CARS.get(self.garage.at).unwrap_or(&CARS[0]).1;
                game::note(&format!("race: opened here: {id:08x} on {}, {} abreast", c.name, self.garage.beside()));
                self.lobby.open(now, Plan { track: Track { id, model, laps: self.tracks.laps, points: c.points.clone() }, name: c.name.clone(), abreast: self.garage.beside(), npcs: self.garage.npcs });
            }),
            Ask::Ready | Ask::Turn if self.far > AT_START && !ready => Err("Drive to the start first: it's on your map"),
            Ask::Ready | Ask::Turn => mission().and_then(|()| self.garage.choose(ride.map(|r| r.1), own)).map(|()| {
                game::note(&format!("race: ready with {}: {:?}", self.garage.name(), self.garage.mine));
                self.lobby.ready(now);
                self.flash = Some((now + FLASH_MS, true));
            }),
            Ask::NotNow => {
                self.lobby.not_now(now);
                Ok(())
            }
            Ask::Go => {
                self.lobby.go(now);
                Ok(())
            }
            Ask::Close => {
                self.lobby.close(now);
                Ok(())
            }
        };
        if let Err(why) = done {
            game::note(&format!("race: {ask:?}: {why}"));
            self.talk.said.push(why.into());
        }
    }

    /// What this player drives in a race: what they chose, or the race's car in one that an older game started.
    fn car_for(&self, t: &Track) -> Mine {
        self.garage.mine.filter(|_| self.lobby.abreast(t.id).is_some()).unwrap_or(Mine { model: t.model, want: Wanted::AsItComes, own: None, leaves: None })
    }

    /// Whether the player stands at the start of the open race.
    pub fn at_start(&self) -> bool {
        self.far <= AT_START && self.view.is_some()
    }

    /// Whether they are ready, right after that changed: what to say and in which colour.
    pub fn flash(&self, now: f64) -> Option<(&'static str, u32)> {
        let (_, ready) = self.flash.filter(|f| now < f.0)?;
        Some(if ready { ("Ready", GREEN) } else { ("Not Ready", RED) })
    }

    /// The start of the open race on the map, for everybody who may still come, and whether they are there.
    fn show_start(&mut self, now: f64, me: Entity) {
        let Some(v) = &self.view else {
            self.far = f32::INFINITY;
            return self.hide_start();
        };
        self.far = distance2(game::position(me), v.start);
        if v.mine == Answer::Ready && self.far > LEFT_START {
            self.lobby.not_yet(now);
            self.flash = Some((now + FLASH_MS, false));
            self.news.push("You left the start: you're not ready any more".into());
            if let Some(v) = &mut self.view { v.mine = Answer::None }
            return;
        }
        let (id, at) = (v.id, v.start);
        if v.mine == Answer::NotNow || self.sign.is_some_and(|s| s.0 != id) {
            self.hide_start();
        } else if self.sign.is_none() && game::owns_things() {
            self.sign = Some((id, game::objective_blip(at).unwrap_or(0), game::add_checkpoint(at, true)));
        }
    }
    fn hide_start(&mut self) {
        if let Some((_, blip, beam)) = self.sign.take() {
            self.old_blips.extend(Some(blip).filter(|b| *b != 0));
            self.old_beams.extend(beam);
        }
    }

    fn keep_up(&mut self) {
        let id = self.talk.run().map(|r| r.track.id);
        if id == self.id {
            return;
        }
        self.old_blips.extend(self.blip.take().map(|b| b.0));
        self.old_beams.extend(self.beam.take().and_then(|b| b.0));
        self.dress = None;
        if id.is_none() {
            // Their own car is theirs again.
            self.garage.mine = None;
        }
        let was = std::mem::take(&mut self.wheels);
        self.left.extend(was.give_up());
        if self.left.len() > MOST_LEFT {
            self.trash.push(self.left.remove(0));
        }
        (self.id, self.way, self.ground_at, self.mission) = (id, Boarding::default(), 0.0, (0.0, 0));
    }

    fn tidy(&mut self, here: [f32; 3], riding: Option<Entity>, friend_in: Option<Entity>, another: bool) {
        let trash = &mut self.trash;
        self.left.retain(|e| {
            if !game::alive(*e) {
                return false;
            }
            let keep = keeps(*e, riding, friend_in, cars::in_use(*e), another, distance2(game::position(*e), here));
            if !keep {
                trash.push(*e);
            }
            keep
        });
    }

    pub fn world_gone(&mut self) {
        self.far = f32::INFINITY;
        self.rivals.world_gone();
        self.talk.drop_out("the game loaded", None);
        (self.blip, self.beam, self.wheels, self.dress) = (None, None, Wheels::default(), None);
        (self.sign, self.garage.mine) = (None, None);
        self.old_blips.clear();
        self.old_beams.clear();
        self.tracks.world_gone();
        self.left.clear();
        self.trash.clear();
    }

    pub fn leave(&mut self) {
        self.lobby.leave();
        self.view = None;
        self.talk.leave();
    }

    fn prepare(&mut self, now: f64, me: Entity, here: [f32; 3], riding: Option<Entity>, t: &Track, slot: u8) -> bool {
        let slot = if self.way.behind { slot + PLACES } else { slot };
        let (spot, heading) = match self.lobby.abreast(t.id) {
            Some(n) => t.line(slot, n),
            None => t.grid(slot),
        };
        let Mine { own, leaves, .. } = self.car_for(t);
        // The car they came in may stand where somebody starts: it waits beside the road.
        if let Some(c) = leaves.filter(|c| riding != Some(*c) && game::alive(*c)) {
            let n = self.lobby.abreast(t.id).unwrap_or(2);
            let at = game::position(c);
            let in_the_way = (0..PLACES).any(|s| { let (p, _) = t.line(s, n); distance2(p, at) < 7.0 });
            let (p, _) = t.line(slot % PLACES / 2 * n, n);
            let out = (f32::from(n) * 1.8 + 8.0) * if slot % 2 == 0 { -1.0 } else { 1.0 };
            let middle = f32::from(n - 1) * 1.8;
            let aside = [p[0] + heading.cos() * (middle + out), p[1] + heading.sin() * (middle + out), p[2] + 0.5];
            if !in_the_way || cars::line_up(c, aside, heading) {
                if let Some(m) = &mut self.garage.mine { m.leaves = None }
            }
        }
        // They wait behind their car: beside it others stand.
        const BEHIND: f32 = 4.5;
        let by = [spot[0] + heading.sin() * BEHIND, spot[1] - heading.cos() * BEHIND, spot[2] + 0.5];
        let fitted = match (self.way.car, &mut self.dress) {
            (Some(c), Some(d)) if riding != Some(c) && game::alive(c) => d.step(now, c),
            _ => true,
        };
        // Whoever came here by themselves is put behind their place too: cars come where they stand now.
        let off = match distance2(here, by) {
            near if self.way.going.is_none() && self.way.there.is_none() && riding.is_none() && near > 2.0 => near.max(THERE),
            off => off,
        };
        let sight = Sight {
            riding, off, low: here[2] < by[2] - 2.5, making: self.wheels.busy(), fitted,
            alive: &game::alive, steady: &|| game::steady(me), road: &|| game::road_there(me), clear: &|| !taken(spot, heading, own),
        };
        let next = self.way.next(now, &sight);
        if next != Next::Hold && now - self.ground_at > 300.0 {
            self.ground_at = now;
            game::load_ground(by);
        }
        match next {
            Next::Wait => {}
            Next::Hold => game::push(riding.unwrap_or_default(), [0.0; 3]),
            Next::GetOut => {
                self.way.going = Some(now);
                game::get_out_now(me);
            }
            Next::Go => {
                (self.way.going, self.way.there) = (Some(now), None);
                game::place(me, by);
            }
            Next::Arrived => {
                self.way.there = Some(now);
                game::note("race: at the grid");
            }
            Next::Up => game::place(me, by),
            Next::Make => {
                let mine = self.car_for(t);
                if let Some(own) = mine.own {
                    if !game::alive(own) {
                        game::note("race: their own car is gone, another of its kind");
                        if let Some(m) = &mut self.garage.mine { m.own = None }
                    } else if cars::line_up(own, spot, heading) {
                        game::note("race: their own car stands on the line");
                        (self.way.car, self.way.seated) = (Some(own), now - 1000.0);
                    }
                    return false;
                }
                self.wheels.make(now, mine.model, spot, heading);
                if let Some(c) = self.wheels.entity {
                    game::note(&format!("race: car made at {:.0} {:.0}", spot[0], spot[1]));
                    game::face(c, heading);
                    self.dress = Some(Dress::new(mine.want));
                    (self.way.car, self.way.seated) = (Some(c), now - 1000.0);
                }
            }
            Next::Lost => {
                game::note("race: the race car is gone, another one");
                self.wheels = Wheels::default();
                (self.way.car, self.way.there) = (None, Some(now));
            }
            Next::Behind => {
                game::note("race: something stands on the place for good: one behind the grid");
                (self.way.behind, self.way.there, self.way.going) = (true, None, None);
            }
            Next::Sit => {
                self.way.seated = now;
                game::sit(me, self.way.car.unwrap_or_default(), DRIVER);
            }
        }
        next == Next::Hold
    }

    fn light(&mut self, t: &Track, want: Option<u16>) {
        if self.beam.map(|b| b.1) == want {
            return;
        }
        if let Some((Some(b), _)) = self.beam.take() {
            self.old_beams.push(b);
        }
        if let Some(passed) = want.filter(|_| game::owns_things()) {
            let last = passed + 1 == t.total();
            let made = game::add_checkpoint(t.next(passed), last);
            game::note(&format!("race: beam {} of {}{}: {}", passed + 1, t.total(), if last { ", the finish" } else { "" }, made.map_or("refused by the game".into(), |m| format!("number {m}"))));
            self.beam = Some((made, passed));
        }
    }

    fn mark(&mut self, t: &Track, want: Option<u16>) {
        self.light(t, want);
        if self.blip.map(|b| b.1) == want {
            return;
        }
        if let Some((b, _)) = self.blip.take() {
            self.old_blips.push(b);
        }
        if let Some(passed) = want {
            self.blip = game::objective_blip(t.next(passed)).map(|b| (b, passed)).or(self.blip);
        }
    }

    fn draw_open(&self, v: &View) {
        let mut lines = vec![format!("RACE: {}", v.name)];
        lines.extend(v.rows.iter().map(|(name, a)| format!("{name}   {}", match a {
            Answer::None => "not ready yet",
            Answer::Ready => "ready",
            Answer::NotNow => "doesn't race",
        })));
        if v.npcs.0 > 0 {
            lines.push(format!("NPC opponents: {}, {}", v.npcs.0, SKILLS[usize::from(v.npcs.1) % SKILLS.len()].to_lowercase()));
        }
        match v.mine {
            Answer::Ready => lines.push("Not ready after all? Tap the horn again".into()),
            Answer::NotNow if self.far > AT_START => {}
            _ if self.far <= AT_START => {
                lines.push(format!("You race in: {}", self.garage.name()));
                lines.push("Ready: tap the horn, or the ; key".into());
            }
            _ => {
                lines.push(format!("Drive to the start: {:.0} m", self.far));
                lines.push("F6, Race: pick a car, or not this time".into());
            }
        }
        board(&lines);
    }

    pub fn draw(&self, now: f64, menu_open: bool) {
        let Some(r) = self.talk.run() else {
            if let Some(v) = self.view.as_ref().filter(|_| !menu_open) {
                self.draw_open(v);
            }
            return;
        };
        let t = &r.track;
        if now < r.go_at {
            let left = ((r.go_at - now) / 1000.0).ceil() as u32;
            if left <= 3 {
                game::text(&left.to_string(), 0.5, 0.3, 0.9, 0xFFD2_3CFF, Align::Centre);
            } else {
                game::text(&format!("Race starts in {left}"), 0.5, 0.12, 0.5, 0xFFFF_FFFF, Align::Centre);
            }
        } else if !r.off {
            game::text("Getting you to the race...", 0.5, 0.12, 0.5, 0xFFFF_FFFF, Align::Centre);
        } else if now - r.go_at < 1200.0 {
            game::text("GO!", 0.5, 0.3, 0.9, 0x5AFF_5AFF, Align::Centre);
        }
        if menu_open {
            return;
        }
        let k = t.points.len() as u16;
        let lap = |p: Progress| (p.passed / k + 1).min(u16::from(t.laps));
        let mut lines = vec![if r.over.is_some() {
            "RACE OVER".to_string()
        } else if r.mine.done.is_some() {
            "Finished: waiting for the others".to_string()
        } else {
            format!("Lap {}/{}   checkpoint {}/{}", lap(r.mine), t.laps, r.mine.passed % k + 1, k)
        }];
        for (i, (name, how, p)) in r.board().iter().enumerate() {
            let far = match (p.done, how) {
                (Some(ms), _) => clock(ms),
                (None, How::Out) => "out".into(),
                (None, How::Silent) => "no answer".into(),
                (None, How::In) => format!("lap {}/{}", lap(*p), t.laps),
            };
            lines.push(format!("{}. {name}   {far}", i + 1));
        }
        board(&lines);
    }
}

fn board(lines: &[String]) {
    let (x, y, row) = (0.015, 0.30, 0.027);
    game::rect(x, y, 0.2, 0.012 + row * lines.len() as f32, 0x0000_00A0);
    for (i, l) in lines.iter().enumerate() {
        let colour = if i == 0 { 0xFFD2_3CFF } else { 0xFFFF_FFFF };
        game::text(l, x + 0.006, y + 0.004 + row * i as f32, 0.34, colour, Align::Left);
    }
}

fn keeps(e: Entity, riding: Option<Entity>, friend_in: Option<Entity>, in_use: bool, another: bool, off: f32) -> bool {
    riding == Some(e) || friend_in == Some(e) || in_use || !another && off < LEFT_FAR
}

fn blocks(at: [f32; 3], spot: [f32; 3], heading: f32) -> bool {
    let (dx, dy) = (at[0] - spot[0], at[1] - spot[1]);
    let (sin, cos) = heading.sin_cos();
    (dy * cos - dx * sin).abs() < 6.0 && (dx * cos + dy * sin).abs() < 2.5 && (at[2] - spot[2]).abs() < 5.0
}

fn taken(spot: [f32; 3], heading: f32, but: Option<Entity>) -> bool {
    game::vehicles().into_iter().filter(|e| Some(*e) != but && game::alive(*e)).any(|e| blocks(game::position(e), spot, heading))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::Seat;

    const RACER: Entity = Entity { lo: 1, hi: 0 };
    const OTHER: Entity = Entity { lo: 2, hi: 0 };

    fn there() -> Sight<'static> {
        Sight { riding: None, off: 1.0, low: false, making: false, fitted: true, alive: &|_| true, steady: &|| true, road: &|| true, clear: &|| true }
    }
    fn way() -> Boarding {
        Boarding { there: Some(0.0), ..Boarding::default() }
    }

    #[test]
    fn a_rematch_begins_with_getting_out_also_right_at_the_line() {
        let in_a_car = || Sight { riding: Some(OTHER), ..there() };
        assert_eq!(Boarding::default().next(0.0, &in_a_car()), Next::GetOut);
        assert_eq!(Boarding { going: Some(0.0), ..way() }.next(2000.0, &in_a_car()), Next::Wait);
        assert_eq!(way().next(60_000.0, &in_a_car()), Next::GetOut);
        assert_eq!(Boarding { car: Some(RACER), ..way() }.next(60_000.0, &in_a_car()), Next::GetOut);
        assert_eq!(Boarding { car: Some(RACER), ..way() }.next(60_000.0, &Sight { steady: &|| false, ..in_a_car() }), Next::Wait);
        assert_eq!(Boarding::default().next(0.0, &Sight { off: 900.0, ..there() }), Next::Go);
        assert_eq!(Boarding::default().next(0.0, &there()), Next::Arrived);
        assert_eq!(way().next(1000.0, &there()), Next::Wait);
        assert_eq!(way().next(1600.0, &there()), Next::Make);
        assert_eq!(Boarding { car: Some(RACER), ..way() }.next(9000.0, &there()), Next::Sit);
        assert_eq!(Boarding { car: Some(RACER), ..way() }.next(9000.0, &Sight { riding: Some(RACER), ..there() }), Next::Hold);
    }

    /// A player alone, from opening the race until it goes: they drive to the start and nobody takes them there.
    #[test]
    fn a_race_is_opened_driven_to_and_then_lined_up_for() {
        use crate::game::pretend::{self, Thing};
        for own in [false, true] {
            let _game = pretend::start();
            let me = pretend::with(|w| { w.scripts = vec![crate::missions::STORY]; w.me });
            let mut r = Race::default();
            r.tracks = Tracks::load(std::path::Path::new("nowhere at all"));
            let start = r.tracks.chosen().points[0];
            let far = [start[0] + 900.0, start[1], start[2]];
            let car = pretend::add(Thing { car: true, model: 5, pos: far, ..Thing::default() });
            game::sit(me, car, DRIVER);
            pretend::with(|w| w.all.get_mut(&me).unwrap().pos = far);
            if own { (0..CARS.len()).for_each(|_| r.garage.next()) } else { r.garage.npcs = (2, 1) }
            let who = Who { my_name: "Sam".into(), ..Who::default() };
            let mut said = Vec::new();
            let mut left = 0;
            let mut go = |r: &mut Race, seconds: f64| {
                for _ in 0..(seconds * 60.0) as u32 {
                    pretend::step(16.6);
                    said.extend(r.run(pretend::time().unwrap().1, me, &who, None).1);
                    // The pretend game doesn't get anybody out by itself.
                    if pretend::often("TASK_LEAVE_VEHICLE") > left {
                        left = pretend::often("TASK_LEAVE_VEHICLE");
                        pretend::with(|w| w.all.values_mut().for_each(|t| t.seats = Default::default()));
                    }
                }
                std::mem::take(&mut said)
            };
            r.asked.push(Ask::Open);
            go(&mut r, 5.0);
            assert_eq!(r.open().map(|v| v.mine), Some(Answer::None));
            assert_eq!(r.news.len(), 1);
            assert!(!r.on() && game::position(me) == far && !r.at_start(), "nobody is taken anywhere");
            assert!(r.sign.is_some(), "it is on the map");
            r.asked.push(Ask::Ready);
            assert!(go(&mut r, 1.0).iter().any(|s| s.contains("Drive to the start")) && !r.on());
            // They drive there.
            let there = [start[0] + 10.0, start[1] + 12.0, start[2]];
            pretend::with(|w| { w.all.get_mut(&car).unwrap().pos = there; w.all.get_mut(&me).unwrap().pos = there });
            go(&mut r, 1.0);
            assert!(r.at_start() && !r.on());
            // A tap of the horn is enough. Not while the menu is open.
            for listens in [false, true] {
                r.listens = listens;
                go(&mut r, 0.1);
                pretend::with(|w| w.honks = true);
                go(&mut r, 0.2);
                pretend::with(|w| w.honks = false);
                go(&mut r, 0.2);
                assert_eq!(r.on(), listens);
            }
            go(&mut r, 28.6);
            let t = r.talk.run().expect("a race").track.clone();
            let ride = game::ride(me).expect("in a car");
            assert_eq!((ride.0 == car, ride.1), (own, DRIVER));
            assert!(distance2(game::position(ride.0), t.line(0, 4).0) < 1.0, "on the line");
            assert_eq!(game::model(ride.0), if own { 5 } else { CARS[0].1 });
            assert!(!r.talk.run().unwrap().off && r.sign.is_none());
            // Two opponents beside them, each in a car with somebody at the wheel.
            let beside: Vec<Entity> = game::vehicles().into_iter().filter(|c| *c != ride.0 && game::in_seat(*c, DRIVER).is_some()).collect();
            assert_eq!(beside.len(), if own { 0 } else { 2 });
            assert!((1..=beside.len() as u8).all(|s| beside.iter().any(|c| distance2(game::position(*c), t.line(s, 4).0) < 1.0)));
            go(&mut r, 3.0);
            assert!(r.talk.run().unwrap().off, "and off they go");
            // The horn is the nitrous too: in a race it means nothing here, not even while a track is being made.
            r.tracks.begin();
            for seconds in [0.2, 1.5] {
                pretend::with(|w| w.honks = true);
                go(&mut r, seconds);
                pretend::with(|w| w.honks = false);
                go(&mut r, 0.2);
            }
            assert!(r.on() && r.asked.is_empty() && r.tracks.making() == Some(0) && r.flash(pretend::time().unwrap().1).is_none());
            r.tracks.give_up();
            r.asked.push(Ask::Stop);
            go(&mut r, 1.0);
            assert!(beside.iter().all(|c| pretend::with(|w| w.all[c].born.is_none())), "the opponents drive off as the street's");
            assert!(!r.on() && game::alive(car) && !r.trash.contains(&car), "their own car is never taken away");
            assert!(pretend::with(|w| w.odd.clone()).is_empty(), "{:?}", pretend::with(|w| w.odd.clone()));
        }
    }

    #[test]
    fn a_player_who_drives_away_again_isnt_ready() {
        use crate::game::pretend;
        let _game = pretend::start();
        let me = pretend::with(|w| { w.scripts = vec![crate::missions::STORY]; w.me });
        let mut r = Race::default();
        let start = r.tracks.chosen().points[0];
        let guest = Seat { id: 1, serial: 4 };
        let who = Who { my_name: "Sam".into(), others: vec![(guest, "Kim".into())], connected: true, ..Who::default() };
        let mut go = |r: &mut Race, at: [f32; 3]| {
            pretend::with(|w| w.all.get_mut(&me).unwrap().pos = at);
            for _ in 0..60 {
                pretend::step(16.6);
                r.run(pretend::time().unwrap().1, me, &who, None);
            }
        };
        r.asked.push(Ask::Open);
        go(&mut r, start);
        r.asked.push(Ask::Ready);
        go(&mut r, start);
        assert_eq!(r.open().map(|v| v.mine), Some(Answer::Ready));
        // Said again it is taken back, and once more they are ready: each is shown at once.
        for (ready, text, colour) in [(false, "Not Ready", RED), (true, "Ready", GREEN)] {
            r.asked.push(Ask::Turn);
            go(&mut r, start);
            assert_eq!(r.open().map(|v| v.mine == Answer::Ready), Some(ready));
            assert_eq!(r.flash(pretend::time().unwrap().1), Some((text, colour)));
        }
        assert_eq!(r.flash(pretend::time().unwrap().1 + FLASH_MS), None);
        go(&mut r, [start[0] + 100.0, start[1], start[2]]);
        assert_eq!(r.open().map(|v| v.mine), Some(Answer::Ready), "a little way doesn't count");
        go(&mut r, [start[0] + 300.0, start[1], start[2]]);
        assert_eq!(r.open().map(|v| v.mine), Some(Answer::None));
        r.asked.push(Ask::NotNow);
        go(&mut r, start);
        assert!(r.sign.is_none() && r.open().is_some_and(|v| v.mine == Answer::NotNow));
        r.leave();
        assert!(r.open().is_none() && !r.on());
    }

    #[test]
    fn a_tap_of_the_horn_and_holding_it_are_told_apart() {
        let mut h = Horn::default();
        let at = |x: f32| [x, 0.0, 0.0];
        assert_eq!([false, true].map(|d| h.hear(0.0, true, d, at(1.0))), [None; 2]);
        assert_eq!(h.hear(200.0, true, false, at(9.0)), Some(Honk::Tap(at(1.0))), "where it was pressed, however fast they go");
        assert_eq!([(1000.0, true), (1600.0, true), (1700.0, true), (1800.0, true), (1900.0, false), (2000.0, false)].map(|(t, d)| h.hear(t, true, d, at(0.0))),
            [None, None, Some(Honk::Held), None, None, None], "heard once, and no tap after it");
        // Held since before it is listened to, or over the menu, it is an ordinary honk.
        h.hear(3000.0, false, true, at(0.0));
        assert_eq!([(3100.0, true), (4000.0, true), (4100.0, false)].map(|(t, d)| h.hear(t, true, d, at(0.0))), [None; 3]);
        assert_eq!([(5000.0, true), (5100.0, false)].map(|(t, d)| h.hear(t, true, d, at(2.0))), [None, Some(Honk::Tap(at(2.0)))]);
        h.hear(6000.0, true, true, at(0.0));
        h.hear(6100.0, false, true, at(0.0));
        assert_eq!(h.hear(6200.0, true, false, at(0.0)), None);
    }

    #[test]
    fn nobody_sits_in_a_car_that_is_still_being_fitted() {
        let there_with = |fitted| Sight { fitted, ..there() };
        assert_eq!([false, true].map(|f| Boarding { car: Some(RACER), ..way() }.next(9000.0, &there_with(f))), [Next::Wait, Next::Sit]);
    }

    #[test]
    fn every_car_and_the_own_one_can_be_chosen() {
        let mut g = Garage::default();
        let names: Vec<_> = (0..=CARS.len()).map(|_| { g.next(); g.name() }).collect();
        assert_eq!((names.len(), names[CARS.len() - 1], names[CARS.len()]), (CARS.len() + 1, "My own car", "Emerus"));
        assert_eq!(names.iter().collect::<std::collections::HashSet<_>>().len(), names.len());
        assert_eq!(CARS.iter().map(|c| c.1).collect::<std::collections::HashSet<_>>().len(), CARS.len());
        assert_eq!([0; 4].map(|_| { g.next_beside(); g.beside() }), [6, 2, 3, 4]);
    }

    #[test]
    fn no_car_is_made_inside_another() {
        let full = || Sight { clear: &|| false, ..there() };
        assert_eq!(way().next(9000.0, &full()), Next::Wait);
        assert_eq!(way().next(10_001.0, &full()), Next::Behind);
        assert_eq!(Boarding { behind: true, ..way() }.next(60_000.0, &full()), Next::Wait);
        assert_eq!(way().next(1600.0, &Sight { making: true, ..full() }), Next::Make);
    }

    #[test]
    fn taken_off_the_grid_they_come_back() {
        let far = || Sight { off: 800.0, ..there() };
        assert_eq!(way().next(5000.0, &far()), Next::Go);
        assert_eq!(Boarding { car: Some(RACER), ..way() }.next(5000.0, &far()), Next::Go, "not seated from afar");
        assert_eq!(way().next(5000.0, &Sight { off: 45.0, ..there() }), Next::Make, "a few steps aside don't count");
    }

    #[test]
    fn a_race_car_that_vanished_is_let_go_of() {
        let gone = Sight { alive: &|_| false, ..there() };
        assert_eq!(Boarding { car: Some(RACER), ..way() }.next(5000.0, &gone), Next::Lost);
        assert_eq!(Boarding { there: Some(5000.0), ..way() }.next(5016.0, &there()), Next::Wait);
        assert_eq!(Boarding { there: Some(5000.0), ..way() }.next(6600.0, &there()), Next::Make);
    }

    #[test]
    fn a_mission_or_an_unknown_car_keeps_a_player_out() {
        assert!(barred(Some("a mission runs".into()), || true).is_some_and(|b| b.1.contains("mission")));
        assert!(barred(None, || false).is_some_and(|b| b.1.contains("car")));
        assert_eq!(barred(None, || true), None);
    }

    #[test]
    fn a_car_somebody_has_is_never_taken_away() {
        let far = LEFT_FAR + 1.0;
        assert!(keeps(RACER, Some(RACER), None, false, true, 0.0));
        assert!(keeps(RACER, None, Some(RACER), false, true, far), "the friend drives it far from here");
        assert!(keeps(RACER, None, None, true, true, far));
        assert!(!keeps(RACER, Some(OTHER), Some(OTHER), false, false, far));
        assert!(keeps(RACER, None, None, false, false, 20.0) && !keeps(RACER, None, None, false, true, 20.0));
    }

    #[test]
    fn a_car_in_the_way_is_seen_lengthwise_and_the_next_place_is_not_in_the_way() {
        let t = Track { id: 1, model: 1, laps: 3, points: crate::referee::OVAL.to_vec() };
        for slot in 0..2 * PLACES {
            let (spot, heading) = t.grid(slot);
            let at = |ahead: f32, beside: f32| [spot[0] - heading.sin() * ahead + heading.cos() * beside, spot[1] + heading.cos() * ahead + heading.sin() * beside, spot[2]];
            for p in [at(0.0, 0.0), at(4.0, 0.0), at(-5.5, 1.0), at(5.0, -2.0)] {
                assert!(blocks(p, spot, heading), "{slot} {p:?}");
            }
            for p in [at(7.0, 0.0), at(0.0, 3.0), at(4.0, -3.0)] {
                assert!(!blocks(p, spot, heading), "{slot} {p:?}");
            }
            for other in (0..2 * PLACES).filter(|o| *o != slot) {
                assert!(!blocks(t.grid(other).0, spot, heading), "{slot} {other}");
            }
        }
    }
}
