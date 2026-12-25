use crate::cars::{self, Wheels};
use crate::game::{self, Align, DRIVER, Entity};
use crate::link::Id;
use crate::referee::{How, OVAL, Progress, Talk, Track, Who, clock, distance2};

pub const LAPS: u8 = 3;
const CLEAR_MS: f64 = 10_000.0;
const PLACES: u8 = 6;
const THERE: f32 = 30.0;
const AWAY: f32 = 60.0;
const MISSION_MS: f64 = 500.0;
const LEFT_FAR: f32 = 150.0;
const MOST_LEFT: usize = 4;

#[derive(Default)]
pub struct Race {
    pub start_asked: bool,
    pub stop_asked: bool,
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

    pub fn hear(&mut self, now: f64, from: Id, partner: bool, p: &[u8]) -> bool {
        self.talk.hear(now, from, partner, p)
    }

    pub fn run(&mut self, now: f64, me: Entity, who: &Who, friend_in: Option<Entity>) -> (Vec<Vec<u8>>, Vec<String>) {
        self.old_blips.retain(|b| !game::remove_blip(*b));
        self.old_beams.retain(|b| !game::remove_checkpoint(*b));
        if std::mem::take(&mut self.stop_asked) {
            self.talk.stop(now);
        }
        if std::mem::take(&mut self.start_asked) && !self.on() {
            let mission = crate::missions::why();
            match barred(mission, || true).map_or_else(|| make_track(me), |(why, say)| {
                game::note(&format!("race: {why}"));
                Err(say)
            }) {
                Ok(t) => {
                    game::note(&format!("race: wanted here: {:08x}, car {:016X}", t.id, t.model));
                    self.talk.ask(now, t);
                }
                Err(why) => {
                    game::note(&format!("race: not started: {why}"));
                    self.talk.said.push(why.into());
                }
            }
        }
        self.talk.listen(now, who);
        let new = self.talk.run().filter(|r| Some(r.track.id) != self.id).map(|r| r.track.model);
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
        self.keep_up();
        if let Some(r) = self.talk.run() {
            let (t, want) = (r.track.clone(), r.mine.done.is_none().then_some(r.mine.passed));
            self.mark(&t, want);
        }
        self.tidy(here, riding, friend_in, matches!(at, Some((_, _, false))));
        (std::mem::take(&mut self.talk.out), std::mem::take(&mut self.talk.said))
    }

    fn keep_up(&mut self) {
        let id = self.talk.run().map(|r| r.track.id);
        if id == self.id {
            return;
        }
        self.old_blips.extend(self.blip.take().map(|b| b.0));
        self.old_beams.extend(self.beam.take().and_then(|b| b.0));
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
        self.talk.drop_out("the game loaded", None);
        (self.blip, self.beam, self.wheels) = (None, None, Wheels::default());
        self.old_blips.clear();
        self.old_beams.clear();
        self.left.clear();
        self.trash.clear();
    }

    pub fn leave(&mut self) {
        self.talk.leave();
    }

    fn prepare(&mut self, now: f64, me: Entity, here: [f32; 3], riding: Option<Entity>, t: &Track, slot: u8) -> bool {
        let slot = if self.way.behind { slot + PLACES } else { slot };
        let (spot, heading) = t.grid(slot);
        let out = if slot % 2 == 0 { -4.0 } else { 4.0 };
        let by = [spot[0] + heading.cos() * out, spot[1] + heading.sin() * out, spot[2] + 0.5];
        let sight = Sight {
            riding, off: distance2(here, by), low: here[2] < by[2] - 2.5, making: self.wheels.busy(),
            alive: &game::alive, steady: &|| game::steady(me), road: &|| game::road_there(me), clear: &|| !taken(spot, heading),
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
                self.wheels.make(now, t.model, spot, heading);
                if let Some(c) = self.wheels.entity {
                    game::note(&format!("race: car made at {:.0} {:.0}", spot[0], spot[1]));
                    game::face(c, heading);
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
            if !game::owns_things() || !game::exists("BLIP_ADD_FOR_COORDS") {
                return;
            }
            let p = t.next(passed);
            let b = game::call("BLIP_ADD_FOR_COORDS", &[game::hash("BLIP_STYLE_OBJECTIVE") & 0xFFFF_FFFF, game::xy(p), game::f(p[2])])[0] as i32;
            if !matches!(b, 0 | -1) {
                self.blip = Some((b, passed));
            }
        }
    }

    pub fn draw(&self, now: f64, menu_open: bool) {
        let Some(r) = self.talk.run() else { return };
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
        let (x, y, row) = (0.015, 0.30, 0.027);
        game::rect(x, y, 0.2, 0.012 + row * lines.len() as f32, 0x0000_00A0);
        for (i, l) in lines.iter().enumerate() {
            let colour = if i == 0 { 0xFFD2_3CFF } else { 0xFFFF_FFFF };
            game::text(l, x + 0.006, y + 0.004 + row * i as f32, 0.34, colour, Align::Left);
        }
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

fn taken(spot: [f32; 3], heading: f32) -> bool {
    game::vehicles().into_iter().filter(|e| game::alive(*e)).any(|e| blocks(game::position(e), spot, heading))
}

fn make_track(me: Entity) -> Result<Track, &'static str> {
    let here = game::position(me);
    let model = match game::ride(me) {
        Some((c, _)) => game::model(c),
        None => game::vehicles().into_iter().filter(|c| game::alive(*c)).min_by(|a, b| {
            distance2(game::position(*a), here).total_cmp(&distance2(game::position(*b), here))
        }).map_or(0, game::model),
    };
    if model == 0 || !game::vehicle_model(model) {
        return Err("Race: get in a car first, everyone gets that car");
    }
    let id = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_millis()) as u32) | 1;
    Ok(Track { id, model, laps: LAPS, points: OVAL.to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RACER: Entity = Entity { lo: 1, hi: 0 };
    const OTHER: Entity = Entity { lo: 2, hi: 0 };

    fn there() -> Sight<'static> {
        Sight { riding: None, off: 1.0, low: false, making: false, alive: &|_| true, steady: &|| true, road: &|| true, clear: &|| true }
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
        let t = Track { id: 1, model: 1, laps: LAPS, points: OVAL.to_vec() };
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
