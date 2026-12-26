//! Opponents that nobody plays. The host's game makes and drives them, and everybody else sees them as they see the
//! street's cars. In the race they are racers like all others (referee.rs), only that the host's game reports for them.
//!
//! The game's own drivers know its roads but not the shape of a track. So they learn it: the line somebody of the host's
//! game drives in a race is kept, a point every ten metres, and from then on they follow it and brake for its bends.
//! Until there is one they find their way along the roads from waypoint to waypoint.
//!
//! The drive task and its order of arguments are as Kerosene has them (src/autodrive.cpp, MIT).
use std::fs;
use std::path::{Path, PathBuf};

use crate::cars::{self, Wheels};
use crate::game::{self, Created, Creating, DRIVER, Entity, f, xy};
use crate::link::Seat;
use crate::paint::{Dress, Wanted};
use crate::referee::{HIT, Progress, Track, distance2, heading_to};

pub const MOST: u8 = 5;
pub const SKILLS: [&str; 3] = ["Easy", "Medium", "Hard"];
const EVERY: f32 = 10.0;
const MOST_LINE: usize = 3000;
const FOLDER: &str = "lines";

/// How far to the side a car can be held, how hard it brakes and how fast it gets, by skill.
const LIMITS: [(f32, f32, f32); 3] = [(5.0, 4.0, 36.0), (7.5, 5.5, 50.0), (10.0, 7.0, 68.0)];
/// Goes round cars, people and things, no lights, any road; and the same straight at the next point.
const BY_ROAD: u64 = 786_468 | 16 | 256 | 512 | 2_097_152;
const STRAIGHT: u64 = 786_468 | 16 | 0x100_0000;
const TELL_MS: f64 = 250.0;
const TASK_MS: f64 = 1500.0;
const STUCK_MS: f64 = 5000.0;
const TOO_FAR_AHEAD: f32 = 220.0;

/// People the game may have; the first of them that this game knows drives.
const DRIVERS: [u64; 1] = [0x4BEC_7AD8_E68C_98D3];

/// The way round a track, as somebody drove it, and how long they took in milliseconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line(Vec<[f32; 3]>, u32);

impl Line {
    fn next(&self, i: usize, more: usize) -> usize {
        (i + more) % self.0.len()
    }
    /// The nearest point, looked for around the last one, or everywhere.
    fn nearest(&self, from: Option<usize>, at: [f32; 3]) -> usize {
        let n = self.0.len();
        let off = |i: &usize| distance2(self.0[*i], at) + (self.0[*i][2] - at[2]).abs() * 2.0;
        let best = |all: &mut dyn Iterator<Item = usize>| all.min_by(|a, b| off(a).total_cmp(&off(b))).unwrap_or(0);
        match from {
            Some(i) => {
                let near = best(&mut (0..n.min(30)).map(|k| (i + n + k - n.min(5)) % n));
                if off(&near) < 60.0 { near } else { best(&mut (0..n)) }
            }
            None => best(&mut (0..n)),
        }
    }
    /// How tight it is at a point: the radius of the circle through it and those beside it.
    fn radius(&self, i: usize) -> f32 {
        let n = self.0.len();
        let (a, b, c) = (self.0[(i + n - 2) % n], self.0[i], self.0[(i + 2) % n]);
        let (ab, bc, ca) = (distance2(a, b), distance2(b, c), distance2(c, a));
        let area = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0;
        if area < 0.5 { 10_000.0 } else { ab * bc * ca / (4.0 * area) }
    }
    /// How fast somebody of this skill may be at a point, for all the bends they still have to brake for.
    fn speed(&self, i: usize, skill: usize) -> f32 {
        let (grip, brakes, top) = LIMITS[skill.min(2)];
        let mut far = 0.0;
        let mut most = top;
        for k in 0..self.0.len().min(40) {
            let at = self.next(i, k);
            let bend = (grip * self.radius(at)).sqrt().max(7.0);
            most = most.min((bend * bend + 2.0 * brakes * far).sqrt());
            far += distance2(self.0[at], self.0[self.next(at, 1)]);
        }
        most
    }
    /// The point this many metres on.
    fn ahead(&self, i: usize, metres: f32) -> [f32; 3] {
        let (mut at, mut left) = (i, metres);
        for _ in 0..self.0.len() {
            let to = self.next(at, 1);
            left -= distance2(self.0[at], self.0[to]);
            at = to;
            if left <= 0.0 { break }
        }
        self.0[at]
    }

    fn read(text: &str) -> Option<Line> {
        let mut lines = text.lines();
        let took: u32 = lines.next()?.strip_prefix("ms=")?.trim().parse().ok()?;
        let mut all = Vec::new();
        for l in lines {
            let p: Vec<f32> = l.split_whitespace().map(|v| v.parse().ok()).collect::<Option<_>>()?;
            let p: [f32; 3] = p.try_into().ok()?;
            if !p.iter().all(|c| c.is_finite() && c.abs() <= 50_000.0) || all.len() == MOST_LINE {
                return None;
            }
            all.push(p);
        }
        (all.len() >= 10).then_some(Line(all, took))
    }
    fn write(&self) -> String {
        format!("ms={}\n", self.1) + &self.0.iter().map(|p| format!("{:.1} {:.1} {:.1}\n", p[0], p[1], p[2])).collect::<String>()
    }
}

/// The name of a track's line: the same waypoints always have the same one.
fn file(dir: &Path, t: &Track) -> PathBuf {
    let sum = t.points.iter().flatten().fold(0xCBF2_9CE4_8422_2325u64, |h, v| (h ^ (v * 10.0).round() as i64 as u64).wrapping_mul(0x100_0000_01B3));
    dir.join(FOLDER).join(format!("{sum:016x}.txt"))
}

/// Writes down the line of whoever plays here, lap by lap.
#[derive(Default)]
struct Learner {
    lap: Option<u16>,
    began: f64,
    seen: Vec<[f32; 3]>,
}
impl Learner {
    /// `passed` waypoints of a track with `k` in a lap. A whole lap, once there is one without a gap.
    fn look(&mut self, now: f64, passed: u16, k: u16, at: [f32; 3]) -> Option<Line> {
        let lap = passed / k;
        let mut done = None;
        if self.lap.is_some_and(|l| l != lap) {
            let all = std::mem::take(&mut self.seen);
            // Whoever fell back to the road somewhere else didn't drive it.
            let whole = all.len() >= 10 && all.len() < MOST_LINE && all.windows(2).all(|w| distance2(w[0], w[1]) < EVERY * 4.0)
                && distance2(all[0], all[all.len() - 1]) < 80.0;
            done = whole.then(|| Line(all, (now - self.began) as u32));
        }
        if self.lap != Some(lap) {
            self.began = now;
        }
        self.lap = Some(lap);
        if self.seen.last().is_none_or(|l| distance2(*l, at) >= EVERY) && self.seen.len() < MOST_LINE {
            self.seen.push(at);
        }
        done
    }
}

struct Rival {
    seat: Seat,
    slot: u8,
    model: u64,
    wheels: Wheels,
    dress: Dress,
    making: Option<(Creating, f64)>,
    retry_at: f64,
    driver: Option<Entity>,
    sit_at: f64,
    sat: bool,
    p: Progress,
    at: Option<usize>,
    aim: Option<[f32; 3]>,
    tasked: f64,
    told: f64,
    slow: Option<f64>,
    out: bool,
}

#[derive(Default)]
pub struct Rivals {
    pub dir: PathBuf,
    id: Option<u32>,
    skill: usize,
    line: Option<Line>,
    learner: Learner,
    all: Vec<Rival>,
}

/// What the race is at, for them.
pub struct Now<'a> {
    pub now: f64,
    pub track: &'a Track,
    pub abreast: u8,
    pub go_at: f64,
    pub off: bool,
    pub over: bool,
    /// The player here drives the race, so their line is worth keeping.
    pub learns: bool,
    /// Where the player here is, and how many waypoints they have passed.
    pub me: ([f32; 3], u16),
}

impl Rivals {
    pub fn begin(&mut self, track: &Track, seats: &[(Seat, u8)], skill: u8, models: &[u64]) {
        self.end();
        self.id = Some(track.id);
        self.skill = usize::from(skill).min(SKILLS.len() - 1);
        self.line = fs::read_to_string(file(&self.dir, track)).ok().and_then(|t| Line::read(&t));
        game::note(&format!("race: {} opponents, {}, {}", seats.len(), SKILLS[self.skill], if self.line.is_some() { "with a line to follow" } else { "by the roads" }));
        let of = |i: usize| models[(track.id as usize / 7 + i * 5) % models.len()];
        self.all = seats.iter().enumerate().map(|(i, (seat, slot))| Rival {
            seat: *seat, slot: *slot, model: of(i), wheels: Wheels::default(), dress: Dress::new(Wanted::Upgraded), making: None, retry_at: 0.0, driver: None,
            sit_at: 0.0, sat: false, p: Progress::default(), at: None, aim: None, tasked: f64::MIN, told: f64::MIN, slow: None, out: false,
        }).collect();
    }

    /// Back to the street with them: they drive on as the game's own, which takes them away once nobody looks.
    pub fn end(&mut self) {
        (self.id, self.learner) = (None, Learner::default());
        for r in self.all.drain(..) {
            if let Some((c, _)) = r.making {
                cars::no_longer_wanted(c);
            }
            match r.wheels.give_up() {
                Some(car) => game::let_go(car, r.driver.filter(|_| r.sat), 15.0),
                None => {
                    if let Some(d) = r.driver { game::let_rider_go(d) }
                }
            }
            if let Some(d) = r.driver.filter(|d| !r.sat && game::alive(*d)) { game::visible(d, true) }
        }
    }
    pub fn world_gone(&mut self) {
        (self.id, self.learner) = (None, Learner::default());
        self.all.clear();
    }
    pub fn id(&self) -> Option<u32> {
        self.id
    }

    /// One picture. How far each of them has got, and whether they are out.
    pub fn run(&mut self, n: &Now, me: Entity) -> Vec<(Seat, Progress, bool)> {
        if n.learns && !n.over && let Some(l) = self.learner.look(n.now, n.me.1, n.track.points.len() as u16, n.me.0)
            // The best lap there was, not the last one.
            && self.line.as_ref().is_none_or(|b| l.1 < b.1)
        {
            game::note(&format!("race: a lap to learn from, {} points in {:.1} s", l.0.len(), f64::from(l.1) / 1000.0));
            let to = file(&self.dir, n.track);
            if let Err(e) = to.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| crate::saves::write_whole(&to, l.write().as_bytes())) {
                game::note(&format!("race: the line couldn't be kept: {e}"));
            }
            self.line = Some(l);
            self.all.iter_mut().for_each(|r| (r.at, r.aim) = (None, None));
        }
        // One car is made at a time: they come one after the other, not all in the same picture.
        let mut may_make = true;
        for r in &mut self.all {
            if r.out {
                continue;
            }
            match r.wheels.entity {
                None if n.off => r.out = true,
                None => {
                    if std::mem::take(&mut may_make) {
                        let (spot, heading) = n.track.line(r.slot, n.abreast);
                        r.wheels.make(n.now, r.model, spot, heading);
                        if let Some(c) = r.wheels.entity { game::face(c, heading) }
                    }
                }
                Some(car) if !game::alive(car) || game::dead(car) || r.driver.is_some_and(|d| game::dead(d)) => {
                    game::note("race: an opponent is out: their car or driver is no more");
                    r.out = true;
                }
                Some(car) => {
                    let ready = r.driver_ready(n.now, me, car);
                    if n.now < n.go_at || !n.off {
                        game::push(car, [0.0; 3]);
                    } else if ready && !n.over {
                        r.drive(n, car, self.line.as_ref(), self.skill);
                    } else if n.now - n.go_at > 20_000.0 && !ready {
                        r.out = true;
                    }
                }
            }
        }
        self.all.iter().map(|r| (r.seat, r.p, r.out)).collect()
    }
}

impl Rival {
    /// Puts somebody at the wheel once the car has its parts. Whether they sit there.
    fn driver_ready(&mut self, now: f64, me: Entity, car: Entity) -> bool {
        if self.sat || !self.dress.step(now, car) {
            return self.sat;
        }
        if let Some((c, since)) = self.making.take() {
            match c.poll() {
                Created::Done(d) => {
                    game::tame(d, me);
                    game::visible(d, false);
                    (self.driver, self.sit_at) = (Some(d), now + 400.0);
                }
                Created::Waiting if now - since > cars::TOO_LONG_MS => {
                    cars::no_longer_wanted(c);
                    self.retry_at = now + 3000.0;
                }
                Created::Waiting => self.making = Some((c, since)),
                Created::Failed => self.retry_at = now + 2000.0,
            }
            return false;
        }
        let Some(d) = self.driver.filter(|d| game::alive(*d)) else {
            if now >= self.retry_at {
                self.retry_at = now + 500.0;
                // One of those this game has, or somebody like whoever walks by.
                let known = DRIVERS.into_iter().find(|m| game::person_model(*m));
                let model = known.or_else(|| game::peds().into_iter().filter(|p| *p != me && game::human(*p)).map(game::model).find(|m| game::person_model(*m)));
                if let Some(m) = model {
                    game::load_model(m);
                    let p = game::position(car);
                    self.making = game::create_as(m, [p[0], p[1], p[2] + 2.5], 0.0, || None).map(|c| (c, now));
                }
            }
            return false;
        };
        if game::in_seat(car, DRIVER) == Some(d) {
            game::visible(d, true);
            game::engine_on(car);
            self.sat = true;
        } else if now >= self.sit_at {
            self.sit_at = now + 700.0;
            game::sit(d, car, DRIVER);
        }
        self.sat
    }

    fn drive(&mut self, n: &Now, car: Entity, line: Option<&Line>, skill: usize) {
        let (at, total) = (game::position(car), n.track.total());
        if self.p.done.is_none() && distance2(at, n.track.next(self.p.passed)) < HIT {
            self.p.passed += 1;
            self.aim = None;
            if self.p.passed == total {
                self.p.done = Some(((n.now - n.go_at) as u32).max(1));
            }
        }
        let Some(d) = self.driver else { return };
        let speed = game::speed(car);
        // Who hangs somewhere for a while is put back on the way.
        let fine = speed > 2.0 || self.p.done.is_some();
        self.slow = if fine { None } else { self.slow.or(Some(n.now)) };
        if self.slow.is_some_and(|s| n.now - s > STUCK_MS) {
            self.slow = Some(n.now);
            self.back(n, car, line);
            return;
        }
        if n.now - self.told < TELL_MS {
            return;
        }
        self.told = n.now;
        let (_, _, top) = LIMITS[skill];
        let i = line.map(|l| l.nearest(self.at, at));
        self.at = i;
        let mut most = match (line, i) {
            (Some(l), Some(i)) => l.speed(i, skill),
            _ => top * 0.7,
        };
        // Far from the player the game doesn't keep a car on its wheels, so whoever leads by a lot waits a little.
        if self.p.passed > n.me.1 && distance2(at, n.me.0) > TOO_FAR_AHEAD {
            most = most.min(14.0);
        }
        if self.p.done.is_some() {
            most = most.min(12.0);
        }
        let (aim, flags, near) = match (line, i) {
            (Some(l), Some(i)) => (l.ahead(i, (speed * 1.8).clamp(25.0, 90.0)), STRAIGHT, 200.0),
            _ => (n.track.next(self.p.passed), BY_ROAD, 30.0),
        };
        let first = self.tasked == f64::MIN;
        if first {
            let able = [0.4f32, 0.75, 1.0][skill];
            game::tell("SET_DRIVER_ABILITY", &[d.lo, d.hi, f(able)]);
            game::tell("SET_DRIVER_AGGRESSIVENESS", &[d.lo, d.hi, f(able * 0.8)]);
            game::tell("SET_DRIVER_RACING_MODIFIER", &[d.lo, d.hi, f(able)]);
        }
        let moved = self.aim.is_none_or(|a| distance2(a, aim) > if line.is_some() { 12.0 } else { 1.0 });
        if first || moved && (line.is_some() || self.aim.is_none()) || line.is_some() && n.now - self.tasked > TASK_MS {
            (self.aim, self.tasked) = (Some(aim), n.now);
            game::tell("TASK_VEHICLE_DRIVE_TO_COORD", &[d.lo, d.hi, car.lo, car.hi, xy(aim), f(aim[2]), f(most), 1, 0, flags, f(3.0), f(near)]);
        }
        game::tell("SET_DRIVE_TASK_CRUISE_SPEED", &[d.lo, d.hi, f(most)]);
    }

    fn back(&mut self, n: &Now, car: Entity, line: Option<&Line>) {
        let k = n.track.points.len();
        let (to, heading) = match line {
            Some(l) => {
                let i = l.next(l.nearest(None, game::position(car)), 1);
                (l.0[i], heading_to(l.0[i], l.0[l.next(i, 1)]))
            }
            // The last waypoint they had, on their way to the next one.
            None => {
                let last = n.track.points[usize::from(self.p.passed) % k];
                (last, heading_to(last, n.track.next(self.p.passed)))
            }
        };
        let free = |r: f32| !game::vehicles().into_iter().any(|e| e != car && game::alive(e) && distance2(game::position(e), to) < r);
        if !free(6.0) || distance2(n.me.0, to) < 8.0 {
            return;
        }
        game::note("race: an opponent hangs somewhere: back on the way");
        game::place(car, [to[0], to[1], to[2] + 0.7]);
        game::rotate(car, [0.0, 0.0, heading]);
        game::push(car, [0.0; 3]);
        (self.at, self.aim, self.tasked) = (None, None, f64::MIN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A track of two straights and two half circles.
    fn oval(straight: f32, r: f32) -> Line {
        let mut all = Vec::new();
        let n = (straight / EVERY) as usize;
        let m = (std::f32::consts::PI * r / EVERY) as usize;
        (0..n).for_each(|i| all.push([0.0, i as f32 * EVERY, 0.0]));
        (0..m).for_each(|i| { let a = std::f32::consts::PI * i as f32 / m as f32; all.push([-r + r * a.cos(), straight + r * a.sin(), 0.0]) });
        (0..n).for_each(|i| all.push([-2.0 * r, straight - i as f32 * EVERY, 0.0]));
        (0..m).for_each(|i| { let a = std::f32::consts::PI * i as f32 / m as f32; all.push([-r - r * a.cos(), -r * a.sin(), 0.0]) });
        Line(all, 30_000)
    }

    #[test]
    fn they_brake_before_a_bend_and_the_better_ones_later() {
        let l = oval(600.0, 40.0);
        let bend = 63;
        for skill in 0..3 {
            let (grip, brakes, top) = LIMITS[skill];
            let v: Vec<f32> = (0..=bend).map(|i| l.speed(i, skill)).collect();
            assert!((v[5] - top).abs() < 0.1 || skill == 2 && v[5] > 60.0, "{skill}: {}", v[5]);
            assert!((v[bend] - (grip * 40.0).sqrt()).abs() < 1.5, "{skill}: {} in the bend", v[bend]);
            // Never harder on the brakes than they can.
            assert!(v.windows(2).all(|w| w[0] * w[0] - w[1] * w[1] <= 2.0 * brakes * EVERY * 1.2 + 1.0), "{skill}");
        }
        assert!(l.speed(50, 0) < l.speed(50, 1) && l.speed(50, 1) < l.speed(50, 2));
    }

    #[test]
    fn a_lap_is_learnt_kept_and_followed_round_the_end() {
        let (l, k) = (oval(300.0, 50.0), 4);
        let mut learner = Learner::default();
        let n = l.0.len();
        let lap = |learner: &mut Learner, laps: usize, gap: bool| (0..=n * laps).filter_map(|i| {
            let at = l.0[i % n];
            learner.look(i as f64 * 100.0, (i * k / n) as u16, k as u16, if gap && i > n / 2 { [at[0] + 500.0, at[1], at[2]] } else { at })
        }).collect::<Vec<_>>();
        let got = lap(&mut learner, 2, false);
        assert_eq!(got.len(), 2);
        assert!(got[1].0.len().abs_diff(n) < 6, "{} of {n}", got[1].0.len());
        assert!(lap(&mut Learner::default(), 1, true).is_empty(), "a jump isn't a line");
        assert!(got[1].1.abs_diff(n as u32 * 100) < 300, "{} ms", got[1].1);
        assert_eq!(Line::read(&l.write()).map(|r| (r.0.len(), r.1)), Some((n, 30_000)));
        assert!(["", "1 2 3", "a b c", &"1 2 3\n".repeat(20), &format!("ms=5\n{}", "1 2 NaN\n".repeat(20)), "ms=5\n1 2 3"].iter().all(|t| Line::read(t).is_none()));
        let last = n - 1;
        assert_eq!((l.nearest(Some(last), l.0[2]), l.nearest(None, l.0[7]), l.nearest(Some(3), l.0[last])), (2, 7, last));
        assert!(distance2(l.ahead(last, 25.0), l.0[2]) < 11.0);
    }

    #[test]
    fn they_line_up_race_and_are_let_go() {
        use crate::game::pretend;
        let _game = pretend::start();
        let me = pretend::with(|w| w.me);
        let around = oval(400.0, 60.0);
        let n = around.0.len();
        let track = Track { id: 21, model: 5, laps: 2, points: (0..6).map(|i| around.0[i * n / 6]).collect() };
        let dir = std::env::temp_dir().join(format!("duomp-lines-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let to = file(&dir, &track);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::write(&to, around.write()).unwrap();
        let mut r = Rivals { dir: dir.clone(), ..Rivals::default() };
        let seats: Vec<(Seat, u8)> = (1..4).map(|i| (Seat { id: i, serial: 0xFFF0 + u16::from(i) }, i)).collect();
        r.begin(&track, &seats, 2, &[5, 5]);
        assert!(r.line.is_some());
        let go_at = pretend::time().unwrap().1 + 30_000.0;
        let mut last = Vec::new();
        for _ in 0..60 * 140 {
            pretend::step(16.6);
            let now = pretend::time().unwrap().1;
            let off = now >= go_at;
            // What the game's own driver does with its task: straight to the point, as fast as told.
            for x in r.all.iter().filter(|x| off && x.sat) {
                let (Some(aim), Some(car)) = (x.aim, x.wheels.entity) else { continue };
                let v = x.at.map_or(20.0, |i| r.line.as_ref().unwrap().speed(i, 2));
                pretend::with(|w| {
                    let t = w.all.get_mut(&car).unwrap();
                    let far = distance2(t.pos, aim).max(0.1);
                    t.vel = [(aim[0] - t.pos[0]) / far * v, (aim[1] - t.pos[1]) / far * v, 0.0];
                });
            }
            last = r.run(&Now { now, track: &track, abreast: 4, go_at, off, over: false, learns: false, me: (around.0[0], 12) }, me);
            if !off && now > go_at - 100.0 {
                assert!(r.all.iter().all(|x| x.sat && distance2(game::position(x.wheels.entity.unwrap()), track.line(x.slot, 4).0) < 0.5), "they wait on the line");
            }
        }
        assert!(last.iter().all(|x| x.1.passed == track.total() && x.1.done.is_some_and(|ms| ms > 20_000) && !x.2), "{last:?}");
        let cars: Vec<Entity> = r.all.iter().map(|x| x.wheels.entity.unwrap()).collect();
        r.end();
        assert!(r.all.is_empty() && cars.iter().all(|c| pretend::with(|w| w.all[c].born.is_none())), "they are the street's now");
        assert!(pretend::with(|w| w.odd.clone()).is_empty(), "{:?}", pretend::with(|w| w.odd.clone()));
        let _ = fs::remove_dir_all(&dir);
    }
}
