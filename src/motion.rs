use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use crate::state::{Ride, State};

const DELAY_MS: f64 = 200.0;
const LEAST_DELAY_MS: f64 = 45.0;
const GUESS_MS: f64 = 250.0;
// FasterMP lead_parts: how far ahead of the last message is still a good guess, less on foot
// and less when the messages come unevenly.
const LEAD_CAR_MS: f64 = 185.0;
const LEAD_FOOT_MS: f64 = 185.0;
const LEAD_LEAST_MS: f64 = 35.0;
/// How soon a changed guess of someone on foot is made good, and from how far off they are put there at once.
const CARRY_MS: f64 = 60.0;
const CARRIED: f32 = 1.5;
/// A turn is made good sooner: it is seen at once when it lags.
const TURN_MS: f64 = 25.0;
/// How far ahead a turn is followed, and how much of it: more is seen as shaking.
const SPIN_MS: f64 = 60.0;
const SPIN: f32 = 0.7;
const FALLS: f32 = 9.8;

// Adapted from FasterMP puppets.rs offset_of/steady and carry (GPL-3.0-or-later).
// See COOP-SOURCES.md. Keep milliseconds throughout and allocate nothing per packet.
#[derive(Clone, Copy, Default)]
struct Clock {
    recent: [f64; 31],
    len: usize,
    next: usize,
}

impl Clock {
    fn steady(&mut self, gap: f64, previous: Option<f64>, elapsed: f64) -> f64 {
        self.recent[self.next] = gap;
        self.next = (self.next + 1) % self.recent.len();
        self.len = (self.len + 1).min(self.recent.len());
        let mut scratch = self.recent;
        let median = *scratch[..self.len].select_nth_unstable_by(self.len / 2, f64::total_cmp).1;
        match previous {
            Some(kept) if (median - kept).abs() < 250.0 => {
                let most = 0.15 * elapsed.clamp(0.0, 100.0);
                kept + (median - kept).clamp(-most, most)
            }
            _ => median,
        }
    }
}

thread_local! {
    static AGO: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}
/// How long ago the message came in that is read now, in ms. Messages are read with the game's next picture, all that came
/// since the last one at once. Taken for when they came, that made the best line look as uneven as the pictures are long,
/// and everybody was shown later than need be, by some 50 ms at 30 pictures a second.
pub fn came_ago(ms: f64) {
    AGO.set(ms.max(0.0));
}

/// When a message about the street really was on its way: the time it says, by how long its sender's messages take on
/// average. Counted from when each happens to come in, everything would hop with an uneven line.
#[derive(Clone, Copy, Default)]
pub struct Beat {
    clock: Clock,
    offset: Option<f64>,
    at: f64,
}
impl Beat {
    pub fn came(&mut self, time: u32, now: f64) -> f64 {
        let now = now - AGO.get();
        let gap = now - f64::from(time);
        if self.offset.is_some_and(|o| (gap - o).abs() > 2000.0) { *self = Beat::default() }
        let offset = self.clock.steady(gap, self.offset, now - self.at);
        (self.offset, self.at) = (Some(offset), now);
        // Never far from when it was heard, whatever the clocks do.
        (f64::from(time) + offset).clamp(now - 150.0, now + 60.0)
    }
}

/// How the speed and the facing of a thing in the street changed between its last messages. What is told of its speed
/// is how it went on average since the message before, so half of a change is made good first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Change {
    gain: [f32; 3],
    spin: f32,
    half: f32,
}
impl Change {
    const STEADY: f32 = 0.6;

    /// `gap` seconds went by between the two.
    pub fn told(&mut self, was: ([f32; 3], f32), is: ([f32; 3], f32), gap: f32) {
        let goes = |v: [f32; 3]| distance(v, [0.0; 3]) > 0.4;
        if !(0.03..0.25).contains(&gap) || !goes(was.0) || !goes(is.0) {
            *self = Change::default();
            return;
        }
        for i in 0..3 {
            self.gain[i] += (((is.0[i] - was.0[i]) / gap).clamp(-12.0, 12.0) - self.gain[i]) * Self::STEADY;
        }
        self.spin += ((wrap(is.1 - was.1) / gap).clamp(-2.5, 2.5) - self.spin) * Self::STEADY;
        self.half = gap / 2.0;
    }

    /// What it moved, how fast it goes and how far it turned `t` seconds after it was told to go at `vel`. One that
    /// brakes comes to a stand and doesn't go back.
    pub fn after(&self, vel: [f32; 3], t: f32) -> ([f32; 3], [f32; 3], f32) {
        let from: [f32; 3] = std::array::from_fn(|i| vel[i] + self.gain[i] * self.half);
        let speed = distance(from, [0.0; 3]);
        let along = (0..3).map(|i| self.gain[i] * from[i]).sum::<f32>() / speed.max(0.01);
        let on = if along < -0.01 { t.min(speed / -along) } else { t };
        (std::array::from_fn(|i| (from[i] + 0.5 * self.gain[i] * on) * on), std::array::from_fn(|i| from[i] + self.gain[i] * on), self.spin * t)
    }
}

fn same_ride(a: &Ride, b: &Ride) -> bool {
    (a.model, a.id, a.yours, a.seat) == (b.model, b.id, b.yours, b.seat)
}

pub struct Track {
    clock: Clock,
    samples: VecDeque<State>,
    offset: Option<f64>,
    late: f64,
    shown: f64,
    moved_at: f64,
    lead: f64,
    /// Where someone on foot was shown as the last message came, less where it says: it is taken back bit by bit.
    carry: ([f32; 3], f64),
    /// The same of the way they face.
    turned: f32,
    pub trip: f64,
    pub rejected: u32,
}

impl Default for Track {
    fn default() -> Self { Track { clock: Clock::default(), samples: VecDeque::with_capacity(81), offset: None, late: 100.0, shown: DELAY_MS, moved_at: 0.0, lead: 0.0, carry: ([0.0; 3], 0.0), turned: 0.0, trip: 0.0, rejected: 0 } }
}

impl Track {
    pub fn add(&mut self, s: State, now_ms: f64) -> bool {
        let now_ms = now_ms - AGO.get();
        // Each message changes the guess of where they are, and so the place they are walked to: seen as small hops,
        // worst when messages come unevenly. The change is spread over the next moments instead.
        let shown = if s.ride.is_none() { self.now(now_ms).filter(|w| w.ride.is_none() && w.model == s.model) } else { None };
        let taken = self.take(s, now_ms);
        if taken {
            (self.carry, self.turned) = (([0.0; 3], now_ms), 0.0);
            if let (Some(was), Some(is)) = (shown, self.now(now_ms)) {
                let off: [f32; 3] = std::array::from_fn(|i| was.pos[i] - is.pos[i]);
                if off[0].hypot(off[1]) < CARRIED && off[2].abs() < CARRIED {
                    self.carry.0 = off;
                    self.turned = Some(wrap(was.heading - is.heading)).filter(|t| t.abs() < 1.0).unwrap_or(0.0);
                }
            }
        }
        taken
    }

    fn take(&mut self, s: State, now_ms: f64) -> bool {
        if let Some(last) = self.latest() {
            if now_ms - self.moved_at >= 4000.0 || s.time < last.time && s.time.wrapping_sub(last.time) < 5000 {
                *self = Track { trip: self.trip, ..Self::default() };
            } else if s.time <= last.time {
                self.rejected = self.rejected.saturating_add(1);
                return false;
            }
        }
        let gap = now_ms - f64::from(s.time);
        if self.offset.is_some_and(|o| (gap - o).abs() > 5000.0) { *self = Track { trip: self.trip, ..Track::default() } }
        self.offset = Some(self.clock.steady(gap, self.offset, now_ms - self.moved_at));
        let late = (gap - self.offset.unwrap_or(gap)).abs();
        self.late += (late - self.late) * if late > self.late { 0.5 } else { 0.01 };
        let wanted = (35.0 + self.late * 1.5).clamp(LEAST_DELAY_MS, DELAY_MS);
        let gone = (now_ms - self.moved_at).clamp(0.0, 100.0);
        self.shown += (wanted - self.shown).clamp(-0.06 * gone, 0.12 * gone);
        // All of the way in a vehicle, whose path is steady. On foot too for as long as they go on as they did, and half
        // of it as they turn, start or stop.
        let (way, most) = if s.ride.is_some() { (self.trip, LEAD_CAR_MS) } else { (self.trip * (0.5 + 0.5 * f64::from(self.steady(&s))), LEAD_FOOT_MS) };
        // Taken back at once on foot: what that changes is spread by `carry`.
        let back = if s.ride.is_some() { 0.12 } else { 1.0 };
        let lead = way.min((most - self.late * 1.5).max(LEAD_LEAST_MS));
        self.lead += (lead - self.lead).clamp(-back * gone, 0.12 * gone);
        self.moved_at = now_ms;
        self.samples.push_back(s);
        while self.samples.len() > 80 { self.samples.pop_front(); }
        true
    }

    /// 1 for someone on foot who goes as they did a moment ago, 0 for one who does otherwise.
    fn steady(&self, s: &State) -> f32 {
        let most = self.samples.iter().rev().take_while(|o| s.time.saturating_sub(o.time) <= 130)
            .map(|o| (o.vel[0] - s.vel[0]).hypot(o.vel[1] - s.vel[1])).fold(0.0, f32::max);
        (1.0 - (most - 0.3) / 1.5).clamp(0.0, 1.0)
    }

    /// How fast someone on foot turns, in a millisecond. 0 for one who faces another way at once: that doesn't go on.
    fn spin(&self, newest: &State) -> f32 {
        self.samples.iter().rev().map(|o| (o, newest.time.saturating_sub(o.time))).find(|o| o.1 >= 32).filter(|o| o.1 <= 120)
            .map(|(o, gap)| wrap(newest.heading - o.heading) / gap as f32)
            .filter(|r| r.abs() < 0.015).unwrap_or(0.0)
    }

    pub fn latest(&self) -> Option<&State> { self.samples.back() }

    pub fn delay(&self) -> f64 { self.shown }

    pub fn lead(&self) -> f64 { self.lead }

    pub fn now(&self, now_ms: f64) -> Option<State> {
        let newest = self.latest()?;
        let clock = now_ms - self.offset? + self.lead;
        let most = GUESS_MS + self.lead;
        let age = (clock - f64::from(newest.time)).max(0.0);
        if newest.ride.is_some() {
            return Some(self.predict_vehicle(newest, age, most));
        }
        let mut s = self.at(now_ms)?;
        let ahead = if s.ride.is_some() || s.model != newest.model {
            // The newest as it is, but in the name's room already taken: a name is the only part that would be got again.
            let mut name = std::mem::take(&mut s.name);
            name.clone_from(&newest.name);
            s = State { name, ride: newest.ride.clone(), ..*newest };
            age.min(most)
        } else {
            let start = f64::from(self.samples.front()?.time);
            let behind = self.delay() + self.lead;
            behind.min((clock - start).max(0.0)).min((most + behind - age).max(0.0))
        };
        let t = (ahead / 1000.0) as f32;
        s.pos = std::array::from_fn(|i| s.pos[i] + s.vel[i] * t);
        let t = (age.min(most) * 0.001) as f32;
        let fresh = [newest.pos[0] + newest.vel[0] * t, newest.pos[1] + newest.vel[1] * t];
        // Even between two messages; what the next one changes about it is what `carry` spreads out.
        s.pos[..2].copy_from_slice(&fresh);
        let (off, since) = self.carry;
        let left = (-(now_ms - since).max(0.0) / CARRY_MS).exp() as f32;
        s.pos = std::array::from_fn(|i| s.pos[i] + off[i] * left);
        s.vel[..2].copy_from_slice(&newest.vel[..2]);
        s.heading = newest.heading;
        let spin = self.spin(newest);
        if spin != 0.0 {
            s.heading = wrap(s.heading + spin * age.min(SPIN_MS) as f32 * SPIN);
        }
        if newest.flags & crate::state::JUMPING != 0 {
            // They rise and fall as everything does, but not below where they left the ground.
            let ground = self.samples.iter().rev().find(|o| o.flags & crate::state::JUMPING == 0).map_or(newest.pos[2], |o| o.pos[2].min(newest.pos[2]));
            s.pos[2] = (newest.pos[2] + (newest.vel[2] - 0.5 * FALLS * t) * t).max(ground) + off[2] * left;
            s.vel[2] = newest.vel[2] - FALLS * t;
        }
        if self.turned != 0.0 {
            s.heading = wrap(s.heading + self.turned * (-(now_ms - since).max(0.0) / TURN_MS).exp() as f32);
        }
        if age >= most {
            s.vel = [0.0; 3];
            s.flags &= !crate::state::JUMPING;
        }
        Some(s)
    }

    // FasterMP measures the recent direction of travel over 200 ms. Our ride and
    // player have distinct origins. Advance both by the same displacement so the
    // name tag stays with the vehicle, and don't carry a turn through a seat swap.
    fn predict_vehicle(&self, newest: &State, age_ms: f64, most: f64) -> State {
        let mut s = newest.clone();
        let r = s.ride.as_mut().unwrap();
        let past = age_ms.min(most) as f32 * 0.001;
        let speed = r.vel[0].hypot(r.vel[1]);
        let start = r.vel[1].atan2(r.vel[0]);
        let mut turn_rate = 0.0;
        if speed > 2.0 && past > 0.0 {
            let mut prev = r.pos;
            for old in self.samples.iter().rev().skip(1) {
                let Some(other) = &old.ride else { break };
                let dt = newest.time - old.time;
                if dt > 350 || !same_ride(r, other) || distance(prev, other.pos) > 15.0 { break; }
                prev = other.pos;
                if dt >= 200 {
                    if other.vel[0].hypot(other.vel[1]) > 2.0 {
                        let angle = wrap(start - other.vel[1].atan2(other.vel[0]));
                        turn_rate = (angle * 1000.0 / dt as f32).clamp(-1.5, 1.5);
                    }
                    break;
                }
            }
        }
        let yaw = turn_rate * past;
        let mut delta = r.vel.map(|v| v * past);
        if yaw.abs() > 0.0001 {
            let (sin, cos) = (start + yaw * 0.5).sin_cos();
            let chord = 2.0 * speed * (yaw * 0.5).sin() / turn_rate;
            (delta[0], delta[1]) = (cos * chord, sin * chord);
            let (sin, cos) = (start + yaw).sin_cos();
            (r.vel[0], r.vel[1]) = (cos * speed, sin * speed);
            r.rot[2] = wrap(r.rot[2] + yaw);
            s.heading = wrap(s.heading + yaw);
        }
        for (i, d) in delta.into_iter().enumerate() {
            s.pos[i] += d;
            r.pos[i] += d;
        }
        if age_ms >= most { r.vel = [0.0; 3]; }
        s.vel = r.vel;
        s
    }

    pub fn stale(&self, now: f64) -> bool {
        self.latest().zip(self.offset).is_none_or(|(s, offset)| now - offset - f64::from(s.time) >= GUESS_MS)
    }

    pub fn at(&self, now_ms: f64) -> Option<State> {
        let t = now_ms - self.offset? - self.delay();
        let last = self.samples.back()?;
        let next = match self.samples.iter().rposition(|s| f64::from(s.time) < t) {
            Some(i) => (i + 1 < self.samples.len()).then_some(i + 1),
            None => Some(0),
        };
        match next {
            Some(0) => self.samples.front().cloned(),
            Some(i) => {
                let (a, b) = (&self.samples[i - 1], &self.samples[i]);
                let f = ((t - f64::from(a.time)) / f64::from(b.time - a.time)) as f32;
                let continuous = a.model == b.model && match (&a.ride, &b.ride) {
                    (None, None) => true,
                    (Some(x), Some(y)) => same_ride(x, y)
                        && distance(x.pos, y.pos) <= 15.0,
                    _ => false,
                };
                if !continuous || distance(a.pos, b.pos) > 15.0 || b.time - a.time > GUESS_MS as u32 {
                    return Some(b.clone());
                }
                let mix = |x: [f32; 3], y: [f32; 3]| std::array::from_fn(|i| x[i] + (y[i] - x[i]) * f);
                let pos = if a.ride.is_none() { curve(a, b, f) } else { mix(a.pos, b.pos) };
                Some(State { pos, vel: mix(a.vel, b.vel),
                    heading: wrap(a.heading + wrap(b.heading - a.heading) * f),
                    ride: match (&a.ride, &b.ride) {
                        (Some(x), Some(y)) if x.model == y.model => Some(Ride { pos: mix(x.pos, y.pos), vel: mix(x.vel, y.vel),
                            rot: turn(x.rot, y.rot, f), ..y.clone() }),
                        _ => b.ride.clone(),
                    },
                    ..b.clone() })
            }
            None => {
                let ahead = ((t - f64::from(last.time)).min(GUESS_MS) / 1000.0) as f32;
                let on = |p: [f32; 3], v: [f32; 3]| std::array::from_fn(|i| p[i] + v[i] * ahead);
                let ride = last.ride.clone().map(|r| Ride { pos: on(r.pos, r.vel), ..r });
                Some(State { pos: on(last.pos, last.vel), ride, ..last.clone() })
            }
        }
    }
}

/// The way on foot between two messages, bent as they were walking at both ends. From FasterMP's walk.rs (hermite,
/// GPL-3.0-or-later), which has it from GotTwoApples: a speed that doesn't fit the way between them isn't gone by.
fn curve(a: &State, b: &State, f: f32) -> [f32; 3] {
    let gap = (b.time - a.time) as f32 / 1000.0;
    let way: [f32; 3] = std::array::from_fn(|i| b.pos[i] - a.pos[i]);
    let chord = way.map(|w| w / gap.max(0.001));
    let fits = |v: [f32; 3]| if distance(v, chord) <= 2.0 + 0.5 * distance(chord, [0.0; 3]) { v } else { chord }.map(|v| v * gap);
    let (u, v) = (fits(a.vel), fits(b.vel));
    let (f2, f3) = (f * f, f * f * f);
    std::array::from_fn(|i| if i == 2 {
        a.pos[2] + way[2] * f
    } else {
        a.pos[i] + (f3 - 2.0 * f2 + f) * u[i] + (3.0 * f2 - 2.0 * f3) * way[i] + (f3 - f2) * v[i]
    })
}

pub fn trim(here: [f32; 3], to: [f32; 3], dt: f32) -> Option<[f32; 3]> {
    let off = distance(here, to);
    if !(off > 0.02) {
        return None;
    }
    // A frame longer than a thirtieth of a second takes as much of the way as the frames it stands for would have
    // (0.72 of it left after each thirtieth), up to a quarter of a second: at 20 a second the body keeps as close as at
    // 30, and after a frame of 200 ms it isn't left far behind. Up to a thirtieth as it always was.
    let part = if dt * 30.0 > 1.0 { 1.0 - 0.72f32.powf((dt * 30.0).min(7.5)) } else { 0.14 * (dt * 60.0).clamp(0.25, 2.0) };
    let share = part.min(8.0 * dt.clamp(0.0, 0.25) / off);
    Some(std::array::from_fn(|i| here[i] + (to[i] - here[i]) * share))
}

pub fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt()
}

pub fn wrap(a: f32) -> f32 { (a + PI).rem_euclid(TAU) - PI }

pub fn turn(from: [f32; 3], to: [f32; 3], share: f32) -> [f32; 3] {
    let round = if from.iter().chain(&to).any(|v| v.abs() > 7.0) { 360.0 } else { TAU };
    std::array::from_fn(|i| from[i] + ((to[i] - from[i] + round / 2.0).rem_euclid(round) - round / 2.0) * share)
}

pub fn spin(from: [f32; 3], to: [f32; 3]) -> Option<[f32; 3]> {
    let off: [f32; 3] = std::array::from_fn(|i| wrap(to[i] - from[i]));
    if off.iter().any(|o| !(o.abs() <= 0.7)) {
        return None;
    }
    let [pitch, roll, yaw] = off.map(|o| (o * 8.0).clamp(-4.0, 4.0));
    let (sin, cos) = from[2].sin_cos();
    Some([cos * pitch - sin * roll, sin * pitch + cos * roll, yaw])
}

pub fn faces_otherwise(a: [f32; 3], b: [f32; 3]) -> bool {
    let degrees = a.iter().chain(&b).any(|v| v.abs() > 7.0);
    (turn(a, b, 1.0)[2] - a[2]).abs() > if degrees { 6.0 } else { 0.1 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Push {
    Rest,
    Jump,
    Go([f32; 3]),
}

// Adapted from FasterMP puppets.rs catch_cap, along_travel and eased_correction.
// GPL-3.0-or-later, see COOP-SOURCES.md. One history per vehicle, in game milliseconds.
#[derive(Default)]
pub struct Steering {
    last: Option<f64>,
    correction: [f32; 2],
    turn: Option<(f32, f64, f32)>,
}

impl Steering {
    // FasterMP owner_yaw_rate, using radians and game time. A paused copy
    // starts at zero, so the previous turn cannot leak across a hitch.
    pub fn yaw(&mut self, heading: f32, now: f64) -> f32 {
        let rate = match self.turn {
            Some((_, at, rate)) if (0.0..50.0).contains(&(now - at)) => return rate,
            Some((last, at, rate)) if (50.0..=500.0).contains(&(now - at)) => {
                let seen = wrap(heading - last) * 1000.0 / (now - at) as f32;
                0.5 * (rate + seen.clamp(-4.0, 4.0))
            }
            _ => 0.0,
        };
        self.turn = Some((heading, now, rate));
        rate
    }

    pub fn yaw_command(rate: f32, off: f32, near: bool) -> f32 {
        let cap = if near { 2.5 } else { 4.0 };
        (rate + (off * 4.0).clamp(-1.5, 1.5)).clamp(-cap, cap)
    }

    pub fn ease(&mut self, now: f64, velocity: [f32; 3], goal: [f32; 3]) -> [f32; 3] {
        let elapsed = self.last.replace(now).map(|t| now - t);
        let dt = match elapsed {
            Some(ms) if (0.0..=250.0).contains(&ms) => (ms * 0.001) as f32,
            _ => {
                self.correction = [0.0; 2];
                1.0 / 60.0
            }
        };
        let [vx, vy, _] = velocity;
        let speed = vx.hypot(vy);
        let desired = [goal[0] - vx, goal[1] - vy];
        if speed < 0.5 || desired[0].hypot(desired[1]) < 1.0 {
            self.correction = [0.0; 2];
            return goal;
        }
        let axis = [vx / speed, vy / speed];
        let dot = |v: [f32; 2]| axis[0] * v[0] + axis[1] * v[1];
        let aligned = |v: [f32; 2]| dot(v) > 0.7 * v[0].hypot(v[1]);
        let [x, y] = self.correction;
        let (dx, dy) = (desired[0] - x, desired[1] - y);
        let share = (30.0 * dt.min(0.1) / dx.hypot(dy).max(0.001)).min(1.0);
        let eased = [x + dx * share, y + dy * share];
        let cap = if aligned(desired) && aligned(eased) {
            (7.0 + speed * 0.5).min(20.0)
        } else {
            (2.5 + speed * 0.2).min(7.0)
        };
        let scale = (cap / eased[0].hypot(eased[1]).max(0.001)).min(1.0);
        let longitudinal = (dot(eased) * scale).min(dot(desired)).clamp(-cap, cap);
        let room = (cap * cap - longitudinal * longitudinal).max(0.0).sqrt();
        let lateral = ((axis[0] * eased[1] - axis[1] * eased[0]) * scale).clamp(-room, room);
        self.correction = [axis[0] * longitudinal - axis[1] * lateral,
                           axis[1] * longitudinal + axis[0] * lateral];
        [vx + self.correction[0], vy + self.correction[1], goal[2]]
    }
}

pub fn chase(here: [f32; 3], pos: [f32; 3], vel: [f32; 3]) -> Push {
    let off = distance(here, pos);
    let still = distance(vel, [0.0; 3]) < 0.2;
    if !(off <= 12.0) || still && off > 4.0 {
        return Push::Jump;
    }
    if still && off < 0.2 {
        return Push::Rest;
    }
    let (gain, keep) = if off < 2.0 { (1.5, ((off - 0.15) / off.max(0.001)).max(0.0)) } else { (4.0, 1.0) };
    Push::Go(std::array::from_fn(|i| vel[i] + ((pos[i] - here[i]) * keep * gain).clamp(-10.0, 10.0)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Jump,
    Walk { to: [f32; 3], heading: f32, pace: f32 },
    Stand { heading: f32 },
}

pub fn decide(here: [f32; 3], friend: &State) -> Move {
    decide_ahead(here, friend, friend, 1.5)
}

pub fn decide_ahead(here: [f32; 3], friend: &State, newest: &State, over: f32) -> Move {
    let (dx, dy) = (friend.pos[0] - here[0], friend.pos[1] - here[1]);
    let off = dx.hypot(dy);
    if off > CATCH_UP || (friend.pos[2] - here[2]).abs() > 4.0 {
        return Move::Jump;
    }
    let speed = newest.vel[0].hypot(newest.vel[1]);
    let (ux, uy, pace) = if speed > 0.4 {
        (newest.vel[0] / speed, newest.vel[1] / speed, if speed < 2.4 { 1.0 } else if speed < 5.0 { 2.0 } else { 3.0 })
    } else if off > over {
        (dx / off, dy / off, 1.0)
    } else {
        return Move::Stand { heading: friend.heading };
    };
    Move::Walk { to: [friend.pos[0] + ux * 6.0, friend.pos[1] + uy * 6.0, friend.pos[2]], heading: (-ux).atan2(uy), pace }
}

pub fn stride(here: [f32; 3], friend: &State, newest: &State, pace: f32) -> f32 {
    let speed = newest.vel[0].hypot(newest.vel[1]);
    if speed < 0.4 {
        return 1.0;
    }
    let (ux, uy) = (newest.vel[0] / speed, newest.vel[1] / speed);
    let behind = (friend.pos[0] - here[0]) * ux + (friend.pos[1] - here[1]) * uy;
    let usual = if pace < 1.5 { 1.5 } else if pace < 2.5 { 3.5 } else { 6.5 };
    ((speed + behind * 1.5) / usual).clamp(0.75, 1.5)
}

pub const LOST: f32 = 3.5;
pub const CATCH_UP: f32 = 25.0;

pub fn gait(speed: f32, was: f32) -> f32 {
    let slack = |pace: f32| if was >= pace { -0.5 } else { 0.0 };
    if speed >= 5.0 + slack(3.0) { 3.0 } else if speed >= 2.4 + slack(2.0) { 2.0 } else { 1.0 }
}

/// A real walking task owns the legs. The network supplies a direction and
/// a separate position correction. Adapted from FasterMP walk.rs (see COOP-SOURCES.md).
#[derive(Default)]
pub struct Footwork {
    dir: Option<[f32; 2]>,
    issued: Option<(f64, f32, f32)>,
    retry: f64,
    orders: u32,
    deferred: u32,
    free_frames: u32,
    filtered: Option<(f64, f32)>,
    yaw_samples: u64,
    yaw_total: f64,
    yaw_peak: f32,
    trims: u64,
    snaps: u64,
}

impl Footwork {
    pub fn stop(&mut self) {
        self.dir = None;
        self.filtered = None;
        self.issued = None;
        self.retry = 0.0;
    }

    pub fn plan(&mut self, now: f64, pos: [f32; 3], v: [f32; 3]) -> Option<Step> {
        let speed = v[0].hypot(v[1]);
        if !speed.is_finite() || speed < if self.issued.is_some() { 0.25 } else { 0.35 } {
            self.stop();
            return None;
        }
        let raw = [v[0] / speed, v[1] / speed];
        let (at, prior) = self.filtered.unwrap_or((now, speed));
        let elapsed = (now - at).clamp(0.0, 250.0) as f32;
        let speed = prior + (speed - prior) * (1.0 - (-elapsed / 85.0).exp());
        self.filtered = Some((now, speed));
        let dir = match self.dir {
            Some(d) if d[0] * raw[0] + d[1] * raw[1] > 0.5 => {
                let k = 1.0 - (-elapsed / 40.0).exp();
                unit([d[0] + (raw[0] - d[0]) * k, d[1] + (raw[1] - d[1]) * k])
            }
            _ => raw,
        };
        self.dir = Some(dir);
        let heading = (-dir[0]).atan2(dir[1]);
        let pace = gait(speed, self.issued.map_or(0.0, |x| x.2));
        let order = now >= self.retry && self.issued.is_none_or(|(at, was, old)| {
            let age = now - at;
            let turn = wrap(heading - was).abs();
            age >= 900.0 || (age >= 160.0 && turn > 1.2)
                || (age >= 250.0 && (turn > 0.55 || old != pace))
        });
        let lead = 4.0 + speed.min(9.5) * 1.2;
        let pace = if order { pace } else { self.issued.map_or(pace, |x| x.2) };
        Some(Step { to: [pos[0] + dir[0] * lead, pos[1] + dir[1] * lead, pos[2]], heading, pace, order })
    }

    pub fn record(&mut self, now: f64, step: Step, sent: bool) {
        if sent {
            self.issued = Some((now, step.heading, step.pace));
            self.orders += 1;
        } else {
            self.issued = None;
            self.retry = now + 100.0;
            self.deferred += 1;
        }
    }

    pub fn active(&self) -> bool { self.issued.is_some() }

    // Adapted from FasterMP walk.rs face_step. Use radians and respect
    // game::face's 100 ms cooldown. Aim and special actions own their facing.
    pub fn facing(&mut self, actual: f32, owner: f32, course: f32) -> (f32, Option<f32>) {
        let target = if wrap(owner - course).abs() <= PI / 3.0 { owner } else { course };
        let off = wrap(target - actual);
        if !off.is_finite() { return (course, None) }
        self.yaw_samples += 1;
        self.yaw_total += f64::from(off.abs());
        self.yaw_peak = self.yaw_peak.max(off.abs());
        let correction = (off.abs() > 0.30).then(|| wrap(actual + off.clamp(-1.0, 1.0)));
        (target, correction)
    }

    pub fn rate(&self, here: [f32; 3], target: [f32; 3], pace: f32) -> f32 {
        let Some((_, speed)) = self.filtered else { return 1.0 };
        let [x, y] = self.dir.unwrap_or_default();
        let gap = (target[0] - here[0]) * x + (target[1] - here[1]) * y;
        let usual = if pace < 1.5 { 1.5 } else if pace < 2.5 { 3.5 } else { 6.5 };
        ((speed / usual).clamp(0.75, 1.4) + (gap * 0.45).clamp(-0.18, 0.18)).clamp(0.7, 1.5)
    }

    pub fn correction(&mut self, here: [f32; 3], target: [f32; 3], dt: f32) -> Option<[f32; 3]> {
        let [dx, dy, dz] = std::array::from_fn(|i| target[i] - here[i]);
        let gap = dx.hypot(dy);
        if gap > 2.5 || dz.abs() > 1.5 {
            self.snaps += 1;
            return Some(target);
        }
        let dt = dt.clamp(0.0, 0.08);
        let speed = self.filtered.map_or(1.5, |s| s.1);
        let limit = (speed * 0.65).clamp(1.0, 4.0);
        let step = ((gap - 0.18).max(0.0) * (1.0 - (-8.0 * dt).exp())).min(limit * dt);
        let up = dz.signum() * (dz.abs() - 0.25).max(0.0).min(0.8 * dt);
        if step < 0.002 && up.abs() < 0.002 {
            self.free_frames += 1;
            return None;
        }
        self.trims += 1;
        let k = step / gap.max(0.001);
        Some([here[0] + dx * k, here[1] + dy * k, here[2] + up])
    }

    pub fn line(&self) -> String {
        let mean = self.yaw_total / self.yaw_samples.max(1) as f64;
        format!("footwork: walk tasks sent {} deferred {} stride frames without placement {} trims {} snaps {} facing error mean/peak {:.1}/{:.1} deg ({} frames)",
            self.orders, self.deferred, self.free_frames, self.trims, self.snaps, mean.to_degrees(),
            self.yaw_peak.to_degrees(), self.yaw_samples)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Route {
    at: f64,
    heading: f32,
    pace: f32,
    walking: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub to: [f32; 3],
    pub heading: f32,
    pub pace: f32,
    pub order: bool,
}

impl Route {
    pub fn stop(&mut self) {
        self.walking = false;
    }

    pub fn follow(&mut self, now: f64, here: [f32; 3], friend: &State, newest: &State) -> Step {
        let speed = newest.vel[0].hypot(newest.vel[1]);
        let off = [friend.pos[0] - here[0], friend.pos[1] - here[1]];
        let (dir, pace) = if speed > 0.4 {
            let u = [newest.vel[0] / speed, newest.vel[1] / speed];
            let lead = 1.2 + speed * 0.5;
            let to = [off[0] + u[0] * lead, off[1] + u[1] * lead];
            let ahead = to[0] * u[0] + to[1] * u[1] < 0.3;
            let behind = (off[0] * u[0] + off[1] * u[1] - 0.8).max(0.0);
            (if ahead { u } else { unit(to) }, gait(speed + behind * 1.5, if self.walking { self.pace } else { 0.0 }))
        } else {
            let gap = off[0].hypot(off[1]);
            (unit(off), if gap > 2.5 { gait(gap * 1.2, if self.walking { self.pace } else { 0.0 }) } else { 1.0 })
        };
        let heading = (-dir[0]).atan2(dir[1]);
        let (turn, age) = (wrap(heading - self.heading).abs(), now - self.at);
        let order = !self.walking || turn > 0.32 || age >= 90.0 && (turn > 0.13 || pace != self.pace) || age >= 450.0;
        if order {
            *self = Route { at: now, heading, pace, walking: true };
        }
        let far = if speed > 0.4 { 6.0 + speed * 1.2 } else { off[0].hypot(off[1]) };
        Step { to: [here[0] + dir[0] * far, here[1] + dir[1] * far, friend.pos[2]], heading, pace, order }
    }
}

fn unit(v: [f32; 2]) -> [f32; 2] {
    let l = v[0].hypot(v[1]).max(0.001);
    [v[0] / l, v[1] / l]
}

pub fn nudge(here: [f32; 3], to: [f32; 3], vel: [f32; 3], dt: f32) -> Option<[f32; 3]> {
    let speed = vel[0].hypot(vel[1]);
    if speed < 1.0 {
        return None;
    }
    let u = [vel[0] / speed, vel[1] / speed];
    let d = [to[0] - here[0], to[1] - here[1]];
    let dot = d[0] * u[0] + d[1] * u[1];
    let side = [d[0] - u[0] * dot, d[1] - u[1] * dot];
    let gap = [u[0] * dot.max(0.0) + side[0], u[1] * dot.max(0.0) + side[1]];
    let off = gap[0].hypot(gap[1]);
    if off < 0.15 {
        return None;
    }
    let dt = dt.clamp(0.0, 0.1);
    let most = speed * (0.35 + 0.65 * ((off - 0.6) / 0.6).clamp(0.0, 1.0) + 2.0 * ((off - 1.2) / 0.6).clamp(0.0, 1.0));
    let step = (off * (1.0 - (-4.0 * dt).exp())).min(most * dt);
    Some([here[0] + gap[0] / off * step, here[1] + gap[1] / off * step, here[2]])
}

pub fn glide(here: [f32; 3], friend: &State, dt: f32) -> Option<[f32; 3]> {
    let d: [f32; 3] = std::array::from_fn(|i| friend.pos[i] - here[i]);
    let off = d[0].hypot(d[1]);
    let up = if d[2].abs() > 0.5 { d[2] } else { 0.0 };
    if off < 0.08 && up == 0.0 {
        return None;
    }
    let share = 1.0 - (-6.0 * dt.clamp(0.0, 0.1)).exp();
    Some([here[0] + d[0] * share, here[1] + d[1] * share, here[2] + up * share])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_just_out_of_a_car_is_shown_as_the_newest_says_whatever_their_name_was() {
        for (was, is) in [("Someone Long Ago", "B"), ("A", "Someone Named Later")] {
            let mut t = Track::default();
            for i in 0..=30u32 {
                let ride = Ride { pos: [i as f32, 0.0, 0.0], vel: [60.0, 0.0, 0.0], model: 9, ..Ride::default() };
                t.add(State { time: i * 16, pos: [i as f32, 0.0, 0.0], ride: Some(ride), model: 7, health: 100, name: was.into(), ..State::default() }, f64::from(i * 16) + 20.0);
            }
            let out = State { time: 496, pos: [31.0, 2.0, 0.0], heading: 1.0, model: 8, health: 200, wanted: 2, name: is.into(), ..State::default() };
            assert!(t.add(out.clone(), 516.0));
            assert!(t.at(516.0).unwrap().ride.is_some(), "the one shown a moment ago is still in the car");
            let s = t.now(516.0).unwrap();
            assert_eq!((s.name.as_str(), s.ride, s.model, s.health, s.wanted, s.time, s.heading), (is, None, out.model, out.health, out.wanted, out.time, out.heading));
            assert!((s.pos[0] - out.pos[0]).abs() < 1e-4 && (s.pos[1] - out.pos[1]).abs() < 1e-4, "{:?}", s.pos);
        }
    }

    #[test]
    fn someone_who_walks_is_seen_at_an_even_speed() {
        for (real, legs) in [(1.0f32, 1.5f32), (1.2, 1.5), (2.0, 1.5), (7.0, 6.4)] {
            for fps in [30.0f32, 55.0, 144.0] {
                let (dt, mut to, mut here) = (1.0 / fps, [0.0f32, 0.0, 5.0], [0.0f32, 0.0, 5.0]);
                for i in 0..(10.0 * fps) as u32 {
                    let was = here[0];
                    (to[0], here[0]) = (to[0] + real * dt, here[0] + legs * dt);
                    here = trim(here, to, dt).unwrap_or(here);
                    if i as f32 > 5.0 * fps {
                        assert!(((here[0] - was) / dt - real).abs() < 0.05 && distance(here, to) < 0.2, "{real} at {fps}: {}", (here[0] - was) / dt);
                    }
                }
            }
        }
        assert!(trim([0.0; 3], [0.01, 0.0, 0.0], 0.016).is_none() && trim([0.0; 3], [f32::NAN, 0.0, 0.0], 0.016).is_none());
        let far = trim([0.0; 3], [100.0, 0.0, 0.0], 0.016).unwrap();
        assert!((far[0] - 0.128).abs() < 1e-3, "{far:?}");
    }

    #[test]
    fn a_slow_frame_closes_the_gap_as_the_quick_frames_it_stands_for_would() {
        let steps = |dt: f32, n: u32| (0..n).fold([0.0f32; 3], |here, _| trim(here, [0.5, 0.0, 0.0], dt).unwrap_or(here))[0];
        // A tenth of a second at 30 and at 20 a second, and one frame of 200 ms against six of a thirtieth.
        let (at30, at20) = (steps(1.0 / 30.0, 3), steps(0.05, 2));
        assert!((at30 - at20).abs() < 1e-3, "{at30} {at20}");
        let (at30, slow) = (steps(1.0 / 30.0, 6), steps(0.2, 1));
        assert!((at30 - slow).abs() < 1e-3, "{at30} {slow}");
        // As it was up to a thirtieth, never past where it goes, and never faster than 8 m/s however long the frame.
        assert!((steps(1.0 / 30.0, 1) - 0.14).abs() < 1e-6 && (steps(1.0 / 60.0, 1) - 0.07).abs() < 1e-6);
        for dt in [0.05f32, 0.2, 0.5, 3.0] {
            let to = trim([0.0; 3], [100.0, 0.0, 0.0], dt).unwrap()[0];
            assert!(to > 0.0 && to <= 8.0 * dt.min(0.25) + 1e-4, "{dt}: {to}");
            assert!(trim([0.0; 3], [0.3, 0.0, 0.0], dt).unwrap()[0] < 0.3);
        }
    }

    #[test]
    fn a_turn_is_seen_without_steps_and_soon() {
        // Half a turn a second, told of 20 times a second, looked at 100 times.
        let (mut t, mut was, mut most, mut late) = (Track::default(), None::<f32>, 0.0f32, 0.0f32);
        for ms in (0..2000u32).step_by(10) {
            let is = ms as f32 / 1000.0 * PI - PI;
            if ms % 50 == 0 { t.add(State { time: ms, heading: is, ..State::default() }, f64::from(ms)); }
            let seen = t.now(f64::from(ms)).unwrap().heading;
            if ms > 200 {
                most = most.max(was.map_or(0.0, |w| wrap(seen - w).abs()));
                late = late.max(wrap(is - seen).abs());
            }
            was = Some(seen);
        }
        assert!(most < 0.08 && late < 0.25, "steps {most}, behind {late}");
    }

    #[test]
    fn now_is_where_they_are_not_where_they_were() {
        let mut t = Track::default();
        for i in 0..400u32 {
            let sent = f64::from(i) * 16.0;
            let x = sent as f32 * 0.03;
            let ride = Ride { pos: [x, 0.0, 0.0], vel: [30.0, 0.0, 0.0], ..Ride::default() };
            t.add(State { time: sent as u32, pos: [x, 0.0, 0.0], vel: [30.0, 0.0, 0.0], ride: Some(ride), ..State::default() }, sent + 20.0);
        }
        let now = 399.0 * 16.0 + 20.0;
        let (was, is) = (t.at(now).unwrap(), t.now(now).unwrap());
        let real = 399.0 * 16.0 * 0.03;
        assert!(real - was.pos[0] > 1.0, "shown as they were: {} m behind", real - was.pos[0]);
        assert!((real - is.pos[0]).abs() < 0.7 && (real - is.ride.unwrap().pos[0]).abs() < 0.7, "{}", real - is.pos[0]);
    }

    // How far from where they really are, at 60 messages a second that take `way` ms: a drive of `speed` m/s that turns
    // `turn` rad/s, or a walk.
    fn off(way: f64, trip: f64, speed: f32, turn: f32, drive: bool) -> f32 {
        let there = |ms: f64| {
            let a = (ms / 1000.0) as f32 * turn;
            let pos = if turn == 0.0 { [speed * (ms / 1000.0) as f32, 0.0, 0.0] } else { [speed / turn * a.sin(), speed / turn * (1.0 - a.cos()), 0.0] };
            (pos, [speed * a.cos(), speed * a.sin(), 0.0])
        };
        let (mut t, mut worst) = (Track { trip, ..Track::default() }, 0.0f32);
        for i in 0..600u32 {
            let sent = f64::from(i) * 16.0;
            let (pos, vel) = there(sent);
            let ride = drive.then(|| Ride { pos, vel, rot: [0.0, 0.0, vel[1].atan2(vel[0])], ..Ride::default() });
            t.add(State { time: sent as u32, pos, vel, ride, ..State::default() }, sent + way);
            if i > 300 {
                let now = sent + way + 8.0;
                worst = worst.max(distance(t.now(now).unwrap().pos, there(now).0));
            }
        }
        worst
    }

    #[test]
    fn the_time_a_message_takes_is_made_up_for() {
        for way in [15.0, 40.0, 80.0, 150.0] {
            for turn in [0.0, 0.3] {
                let (before, after) = (off(way, 0.0, 30.0, turn, true), off(way, way, 30.0, turn, true));
                assert!(before > 0.029 * way as f32 && after < 0.1 + before * 0.08, "{way} ms, turn {turn}: {before} m, then {after} m");
            }
            let (before, after) = (off(way, 0.0, 6.0, 0.0, false), off(way, way, 6.0, 0.0, false));
            assert!(after < before * 0.6 + 0.02, "on foot, {way} ms: {before} m, then {after} m");
        }
    }

    /// Someone who walks a winding way with stops, seen over a line that shakes and loses messages: how much their
    /// speed changes from frame to frame at worst and on average, and how far off they are shown.
    fn walked(hops: bool) -> (f32, f32, f32) {
        let mut seed = 7u32;
        let mut chance = move || { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (seed >> 8) as f32 / (1u32 << 24) as f32 };
        let speed = |t: f32| if t % 6.0 > 4.8 { 0.0 } else { 3.6 };
        let (mut at, mut way) = ([0.0f32; 3], Vec::new());
        for ms in 0..30_000u32 {
            let t = ms as f32 / 1000.0;
            let turn = (t * 1.3).sin() * 1.4;
            let vel = [speed(t) * turn.cos(), speed(t) * turn.sin(), 0.0];
            at = std::array::from_fn(|i| at[i] + vel[i] / 1000.0);
            way.push((at, vel));
        }
        let mut coming: Vec<(f64, u32)> = (0..1800u32).map(|i| i * 16).filter_map(|t| {
            let (lost, late) = (chance() < 0.08, chance());
            (!lost).then(|| (f64::from(t) + 40.0 + f64::from(late * late * 45.0), t))
        }).collect();
        coming.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut t, mut next, mut last, mut all) = (Track { trip: 40.0, ..Track::default() }, 0, None::<([f32; 3], [f32; 3])>, Vec::new());
        let mut off = 0.0;
        for frame in 0..1700u32 {
            let now = f64::from(frame) * 16.667;
            while next < coming.len() && coming[next].0 <= now {
                let (pos, vel) = way[coming[next].1 as usize];
                t.add(State { time: coming[next].1, pos, vel, ..State::default() }, coming[next].0);
                if hops { t.carry.0 = [0.0; 3] }
                next += 1;
            }
            let Some(s) = t.now(now).filter(|_| frame > 200) else { continue };
            off += distance(s.pos, way[(now as usize).min(way.len() - 1)].0);
            let v = last.map_or([0.0; 3], |(p, _)| std::array::from_fn(|i| (s.pos[i] - p[i]) / 0.016_667));
            if let Some((_, was)) = last { all.push(distance(v, was)) }
            last = Some((s.pos, v));
        }
        all.remove(0);
        (all.iter().copied().fold(0.0, f32::max), all.iter().sum::<f32>() / all.len() as f32, off / all.len() as f32)
    }

    #[test]
    fn someone_on_foot_does_not_hop_with_each_message() {
        let (before, after) = (walked(true), walked(false));
        println!("changes of speed at worst, on average, and off by: {before:?}, then {after:?}");
        assert!(after.0 < before.0 * 0.6 && after.1 < before.1 * 0.6, "{before:?}, then {after:?}");
        assert!(after.2 < before.2 + 0.06, "{before:?}, then {after:?}");
    }

    /// How far off a runner is shown on average, in the place and in the height, over a line that takes 45 ms and shakes:
    /// going straight on, turning, stopping, jumping.
    fn runner(kind: u8) -> (f32, f32) {
        let mut seed = 99u32;
        let mut chance = move || { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (seed >> 8) as f64 / f64::from(1u32 << 24) };
        let (mut at, mut vel, mut way) = ([0.0f32; 3], [0.0f32; 3], Vec::new());
        for ms in 0..20_000u32 {
            let t = ms as f32 / 1000.0;
            let (speed, dir) = match kind { 1 => (6.0, [0.0f32, 1.57, 0.0, -1.57][(t / 1.2) as usize % 4]), 2 if t % 2.0 > 1.2 => (0.0, 0.0), _ => (6.5, 0.0) };
            for (v, want) in vel.iter_mut().zip([speed * dir.cos(), speed * dir.sin()]) { *v += (want - *v).clamp(-0.045, 0.045) }
            if kind == 3 {
                if ms % 2000 == 0 { vel[2] = 3.2 } else if at[2] > 0.0 { vel[2] -= 0.0098 } else { (vel[2], at[2]) = (0.0, 0.0) }
            }
            at = std::array::from_fn(|i| at[i] + vel[i] / 1000.0);
            way.push((at, vel));
        }
        let mut coming: Vec<(f64, u32)> = (0..1240u32).map(|i| i * 16).filter_map(|t| { let (l, j) = (chance(), chance()); (l > 0.02).then(|| (f64::from(t) + 45.0 + j * j * 25.0, t)) }).collect();
        coming.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut t, mut next, mut off, mut n) = (Track { trip: 45.0, ..Track::default() }, 0, (0.0, 0.0), 0.0);
        for frame in 0..1180u32 {
            let now = f64::from(frame) * 16.667;
            while next < coming.len() && coming[next].0 <= now {
                let (pos, vel) = way[coming[next].1 as usize];
                t.add(State { time: coming[next].1, pos, vel, flags: if pos[2] > 0.0 { crate::state::JUMPING } else { 0 }, ..State::default() }, coming[next].0);
                next += 1;
            }
            let Some(s) = t.now(now).filter(|_| frame > 200) else { continue };
            let is = way[now as usize].0;
            off = (off.0 + (s.pos[0] - is[0]).hypot(s.pos[1] - is[1]), off.1 + (s.pos[2] - is[2]).abs());
            n += 1.0;
        }
        (off.0 / n, off.1 / n)
    }

    #[test]
    fn what_brakes_stands_and_what_turns_goes_round() {
        let mut c = Change::default();
        (0..8).for_each(|i| { let v = |i: i32| 14.0 - 0.4 * i as f32; c.told(([v(i), 0.0, 0.0], 0.0), ([v(i + 1), 0.0, 0.0], 0.0), 0.066); });
        let (moved, speed, turned) = c.after([4.0, 0.0, 0.0], 10.0);
        assert!((1.0..1.4).contains(&moved[0]) && speed[0].abs() < 0.05 && turned == 0.0, "{moved:?} {speed:?}");
        let v = |a: f32| [-a.sin() * 8.0, a.cos() * 8.0, 0.0];
        let mut c = Change::default();
        (0..12).for_each(|i| { let a = i as f32 * 0.04; c.told((v(a), a), (v(a + 0.04), a + 0.04), 0.066); });
        let a = 12.0 * 0.04;
        let (moved, _, turned) = c.after(v(a), 0.2);
        let goes = c.after(v(a), 0.0).1;
        assert!((turned - 0.121).abs() < 0.005 && moved[0] < goes[0] * 0.2 && goes[0] < v(a)[0], "{turned} {moved:?} {goes:?}");
        // One that stood has nothing to go on with, nor has one not heard of for long.
        c.told(([0.0; 3], 0.0), (v(0.0), 1.0), 0.066);
        assert_eq!(c, Change::default());
        c.told((v(0.0), 0.0), (v(0.1), 0.1), 0.5);
        assert_eq!(c, Change::default());
    }

    #[test]
    fn a_shaky_line_does_not_shake_the_street() {
        let (mut b, mut most) = (Beat::default(), 0.0f64);
        for i in 0..300u32 {
            let late = f64::from(i * 7919 % 40);
            let came = b.came(i * 66, f64::from(i * 66) + 500.0 + late);
            if i > 40 { most = most.max((came - f64::from(i * 66) - 520.0).abs()) }
        }
        assert!(most < 6.0, "{most} ms");
        // Their game was started again.
        assert!((b.came(5, 30_000.0) - 30_000.0).abs() < 0.1);
    }

    #[test]
    fn a_runner_is_shown_where_they_are() {
        // Before, it was 18, 18, 13, 18 cm.
        let off = [0, 1, 2, 3].map(runner);
        println!("straight on, turning, stopping, jumping: off by {off:?} m");
        assert!(off[0].0 < 0.05 && off[1].0 < 0.12 && off[2].0 < 0.09 && off[3].0 < 0.06 && off[3].1 < 0.04, "{off:?}");
    }

    #[test]
    fn a_friend_who_falls_silent_stops_and_does_not_drive_on() {
        let mut t = Track { trip: 100.0, ..Track::default() };
        for i in 0..200u32 {
            let ride = Ride { pos: [i as f32 * 0.48, 0.0, 0.0], vel: [30.0, 0.0, 0.0], ..Ride::default() };
            t.add(State { time: i * 16, pos: ride.pos, vel: ride.vel, ride: Some(ride), ..State::default() }, f64::from(i) * 16.0 + 100.0);
        }
        let (last, end) = (199.0 * 0.48, 199.0 * 16.0 + 100.0);
        let (soon, late) = (t.now(end + 1000.0).unwrap(), t.now(end + 3000.0).unwrap());
        assert!(soon.pos[0] - last < 30.0 * 0.351 && soon.pos == late.pos && late.vel == [0.0; 3], "{:?} after {last}", soon.pos);
        assert!(t.lead() == 100.0, "{}", t.lead());
    }

    #[test]
    fn a_nudge_closes_a_trailing_gap_smoothly() {
        let (dt, v, mut here, mut worst) = (1.0 / 60.0, [4.0f32, 0.0, 0.0], [-2.0f32, 0.0, 0.0], 0.0f32);
        for frame in 1..=180 {
            here[0] += 4.0 * dt;
            if let Some(to) = nudge(here, [4.0 * frame as f32 * dt, 0.0, 0.0], v, dt) {
                worst = worst.max(distance(to, here) / dt);
                here = to;
            }
        }
        let gap = 12.0 - here[0];
        assert!(gap < 0.6, "{gap} m behind after three seconds");
        assert!(worst <= 12.0 + 0.01, "{worst} m/s on top of the legs");
        let near = nudge([0.0; 3], [0.5, 0.0, 0.0], v, dt).unwrap();
        assert!(near[0] / dt <= 4.0 * 0.35 + 0.01, "{near:?}");
        assert!(nudge([1.0, 0.0, 0.0], [0.0; 3], v, dt).is_none());
        let side = nudge([0.0; 3], [-1.0, 2.0, 0.0], v, dt).unwrap();
        assert!(side[1] > 0.0 && side[0] == 0.0, "{side:?}");
        assert!(nudge([0.0; 3], [2.0, 0.0, 0.0], [0.0; 3], dt).is_none());
    }

    #[test]
    fn a_steady_line_shows_the_friend_sooner_and_a_shaky_one_later() {
        let feed = |shake: &dyn Fn(u32) -> f64| {
            let mut t = Track::default();
            for i in 0..1500u32 {
                let sent = f64::from(i) * 33.0;
                t.add(State { time: sent as u32, ..State::default() }, sent + 20.0 + shake(i));
            }
            t.delay()
        };
        assert_eq!(feed(&|_| 0.0), LEAST_DELAY_MS);
        let shaky = feed(&|i| if i % 3 == 0 { 90.0 } else { 0.0 });
        assert!(shaky > 100.0 && shaky <= DELAY_MS, "{shaky}");
    }

    #[test]
    fn a_late_message_never_moves_the_friend_back() {
        let (mut t, mut last, mut sent) = (Track::default(), f32::MIN, 0u32);
        let due = |i: u32| f64::from(i) * 33.0 + 20.0 + if i > 600 && i % 40 == 0 { 120.0 } else { 0.0 };
        for frame in 0..2500u32 {
            let now = f64::from(frame) * 16.0;
            while due(sent) <= now {
                t.add(State { time: sent * 33, pos: [sent as f32 * 0.99, 0.0, 0.0], vel: [30.0, 0.0, 0.0], ..State::default() }, now);
                sent += 1;
            }
            if let Some(f) = t.at(now).filter(|_| frame > 600) {
                assert!(f.pos[0] >= last - 0.05, "back from {last} to {} at {now}", f.pos[0]);
                last = f.pos[0];
            }
        }
    }

    #[test]
    fn a_spin_turns_the_short_way_and_tilts_around_the_cars_own_sides() {
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
        assert!(near(spin([0.0, 0.0, 3.1], [0.0, 0.0, -3.1]).unwrap(), [0.0, 0.0, 0.0832 * 8.0]));
        assert_eq!(spin([0.0; 3], [0.0, 0.0, 1.5]), None);
        let west = std::f32::consts::FRAC_PI_2;
        assert!(near(spin([0.0, 0.0, west], [0.1, 0.0, west]).unwrap(), [0.0, 0.8, 0.0]));
        assert!(near(spin([0.0, 0.0, west], [0.0, 0.1, west]).unwrap(), [-0.8, 0.0, 0.0]));
    }

    #[test]
    fn catch_up_is_bounded_and_braking_cancels_the_boost() {
        let mut steering = Steering::default();
        let v = [20.0, 0.0, 0.0];
        let goal = [30.0, 0.0, 0.0];
        assert_eq!(steering.ease(0.0, v, goal)[0], 20.5);
        for i in 1..25 { steering.ease(i as f64 * 16.0, v, goal); }
        assert_eq!(steering.ease(400.0, v, goal)[0], 30.0);
        assert_eq!(steering.ease(416.0, v, [16.0, 0.0, 0.0])[0], 16.0);
        assert_eq!(steering.ease(900.0, v, goal)[0], 20.5);
        assert_eq!(steering.ease(916.0, [0.0; 3], [0.0; 3]), [0.0; 3]);
    }

    #[test]
    fn yaw_wraps_filters_and_resets_after_a_pause() {
        let mut s = Steering::default();
        assert_eq!(s.yaw(PI - 0.05, 0.0), 0.0);
        assert_eq!(s.yaw(PI - 0.01, 40.0), 0.0);
        assert!((s.yaw(-PI + 0.05, 100.0) - 0.5).abs() < 0.001);
        assert_eq!(s.yaw(0.0, 700.0), 0.0);
        assert_eq!(Steering::yaw_command(2.0, 1.0, true), 2.5);
        assert_eq!(Steering::yaw_command(-2.0, -1.0, false), -3.5);
    }

    #[test]
    fn lateral_correction_is_frame_rate_independent() {
        for rate in [30, 60, 120] {
            let mut steering = Steering::default();
            let v = [10.0, 0.0, 0.0];
            let mut result = v;
            for i in 0..=rate {
                result = steering.ease(1000.0 * i as f64 / rate as f64, v, [10.0, 10.0, 0.0]);
                if i == rate / 10 { assert!((result[1] - 3.5).abs() < 0.001); }
            }
            assert_eq!(result[1], 4.5);
        }
    }

    #[test]
    fn cars_catch_up_smoothly_and_then_rest() {
        let dt = 1.0 / 60.0;
        let (mut here, mut at) = ([0.0, 3.0, 0.5], [0.0; 3]);
        for frame in 0..900 {
            let v = if frame < 600 { [25.0, 0.0, 0.0] } else { [0.0; 3] };
            at[0] += v[0] * dt;
            match chase(here, at, v) {
                Push::Jump => panic!("jumped at frame {frame}"),
                Push::Rest => assert!(frame > 600),
                Push::Go(p) => here = std::array::from_fn(|i| here[i] + p[i] * dt),
            }
            if frame > 200 { assert!(distance(here, at) < 0.45, "frame {frame}: {here:?} {at:?}"); }
        }
        assert_eq!(chase(here, at, [0.0; 3]), Push::Rest);
        assert_eq!(chase([0.0; 3], [40.0, 0.0, 0.0], [9.0, 0.0, 0.0]), Push::Jump);
    }

    fn start_and_stop(speed: f32) -> f32 {
        let dt = 1.0 / 60.0;
        let went = |t: f32| speed * (t.clamp(1.0, 5.0) - 1.0);
        let state = |t: f32| State { pos: [0.0, went(t), 0.0], vel: [0.0, if (1.0..5.0).contains(&t) { speed } else { 0.0 }, 0.0], ..State::default() };
        let (mut here, mut legs, mut worst, mut over) = ([0.0f32; 3], 0.0f32, 0.0f32, false);
        let mut orders = VecDeque::from(vec![(0.0f32, 1.0f32); 15]);
        for frame in 0..600 {
            let t = frame as f32 * dt;
            let (friend, newest) = (state(t - DELAY_MS as f32 / 1000.0), state(t - 0.04));
            orders.push_back(match decide_ahead(here, &friend, &newest, if over { 0.3 } else { 0.9 }) {
                Move::Walk { pace, heading, .. } => {
                    over = newest.vel[1] == 0.0;
                    ([1.5, 3.5, 6.5][pace as usize - 1] * stride(here, &friend, &newest, pace), heading.cos())
                }
                Move::Stand { .. } => { over = false; (0.0, 1.0) }
                Move::Jump => panic!("jumped"),
            });
            let (told, way) = orders.pop_front().unwrap();
            legs += (told * way - legs).clamp(-20.0 * dt, 20.0 * dt);
            here[1] += legs * dt;
            worst = worst.max(distance(here, friend.pos));
        }
        assert!(distance(here, state(20.0).pos) < 0.95, "{speed} m/s ended at {here:?}");
        worst
    }

    #[test]
    fn legs_alone_keep_up_without_being_put_in_place() {
        for speed in [1.5, 3.5, 6.5] {
            let off = start_and_stop(speed);
            println!("{speed} m/s: furthest off {off:.2} m");
            assert!(off < LOST * 0.7, "{speed} m/s: {off}");
        }
    }

    /// The game's walker as far as it is known: it turns at a limited rate, slows down near its goal and
    /// answers late. With the orders of 0.2.4 it showed the hitches seen in the real game. Returns the
    /// mean and the largest distance from the friend, and its slowest moment as a share of their speed.
    fn walk(path: u8, speed: f32, bump: f32) -> (f32, f32, f32) {
        let dt = 1.0f32 / 60.0;
        let vel = |t: f32| {
            let a = match path {
                0 => 0.0,
                1 => [0.0, 1.57, 0.0, -1.57, 0.0, 0.0][((t - 1.0).max(0.0) / 2.0) as usize % 6],
                _ => 0.9 * ((t - 1.0) * 1.3).sin(),
            };
            if (1.0..11.0).contains(&t) { [-a.sin() * speed, a.cos() * speed, 0.0] } else { [0.0; 3] }
        };
        let mut places = vec![[0.0f32; 3]];
        for i in 0..900 {
            let (p, v) = (places[i], vel(i as f32 * dt));
            places.push([p[0] + v[0] * dt, p[1] + v[1] * dt, 0.0]);
        }
        let state = |t: f32| State { pos: places[(t / dt).max(0.0) as usize], vel: vel(t), ..State::default() };
        let (mut here, mut head, mut legs, mut route) = ([0.0f32; 3], 0.0f32, 0.0f32, Route::default());
        let mut late: VecDeque<Option<(Step, f32)>> = VecDeque::from(vec![None; 9]);
        let (mut offs, mut slowest) = (Vec::new(), 1.0f32);
        let mut goal = [0.0f32; 3];
        for i in 0..800 {
            let t = i as f32 * dt;
            let (friend, newest) = (state(t - 0.2), state(t - 0.04));
            if i == 300 {
                here[0] += bump;
            }
            let moving = newest.vel[0].hypot(newest.vel[1]) > 0.4 || distance(here, friend.pos) > 0.9;
            late.push_back(if moving {
                let mut s = route.follow(f64::from(t) * 1000.0, here, &friend, &newest);
                if s.order { goal = s.to } else { s.to = goal }
                Some((s, stride(here, &friend, &newest, s.pace)))
            } else {
                route.stop();
                None
            });
            let want = late.pop_front().unwrap().map_or(0.0, |(s, rate)| {
                let d = [s.to[0] - here[0], s.to[1] - here[1]];
                let full = [1.5, 3.5, 6.5][s.pace as usize - 1] * rate;
                head = wrap(head + wrap((-d[0]).atan2(d[1]) - head).clamp(-7.0 * dt, 7.0 * dt));
                full * (d[0].hypot(d[1]) / (1.0 + full * 0.45)).min(1.0)
            });
            legs += (want - legs).clamp(-18.0 * dt, 12.0 * dt);
            here = [here[0] - head.sin() * legs * dt, here[1] + head.cos() * legs * dt, 0.0];
            if t > 1.2 {
                offs.push(distance(here, friend.pos));
            }
            if (3.0..11.0).contains(&t) {
                slowest = slowest.min(legs / speed);
            }
        }
        assert!(*offs.last().unwrap() < 0.95, "ended {} m off", offs.last().unwrap());
        (offs.iter().sum::<f32>() / offs.len() as f32, offs.iter().copied().fold(0.0, f32::max), slowest)
    }

    #[test]
    fn the_walker_stays_close_without_slowing_down_at_each_order() {
        for path in 0..3 {
            for speed in [1.5, 3.5, 6.5] {
                let (mean, worst, slowest) = walk(path, speed, 0.0);
                assert!(mean < 0.5 && worst < 1.8 && slowest > 0.9, "path {path} at {speed}: {mean} {worst} {slowest}");
            }
        }
    }

    #[test]
    fn the_walker_finds_back_after_being_pushed_aside() {
        for speed in [1.5, 3.5, 6.5] {
            let (mean, ..) = walk(0, speed, 3.0);
            assert!(mean < 0.9, "{speed}: {mean}");
        }
    }

    #[test]
    fn running_follows_owner_and_turns_the_short_way() {
        let mut w = Footwork::default();
        let (target, turn) = w.facing(0.0, 0.4, 0.0);
        assert_eq!(target, 0.4);
        assert!((turn.unwrap() - 0.4).abs() < 0.001);
        let (_, turn) = w.facing(PI - 0.2, -PI + 0.25, PI);
        assert!((turn.unwrap() - (-PI + 0.25)).abs() < 0.001);
        let (target, turn) = w.facing(0.0, 0.0, PI);
        assert_eq!(target, PI);
        assert!((turn.unwrap().abs() - 1.0).abs() < 0.001);
        assert!(w.facing(0.0, 0.05, 0.0).1.is_none());
    }

    #[test]
    fn buffered_run_cannot_continue_forward_after_a_reversal_or_stop() {
        let mut t = Track::default();
        for i in 0..=10 {
            let ms = i * 20;
            t.add(State { time: ms, pos: [0.0, ms as f32 * 0.006, 0.0],
                vel: [0.0, 6.0, 0.0], ..State::default() }, ms as f64);
        }
        t.add(State { time: 220, pos: [0.0, 1.1, 0.0], vel: [0.0, -6.0, 0.0],
            heading: PI, ..State::default() }, 220.0);
        let reverse = t.now(230.0).unwrap();
        // Within a hand's width at once, and there a moment later.
        assert!((reverse.pos[1] - 1.04).abs() < 0.21, "{:?}", reverse.pos);
        assert_eq!((reverse.vel[1], reverse.heading), (-6.0, PI));
        t.add(State { time: 240, pos: [0.0, 1.0, 0.0], ..State::default() }, 240.0);
        let stop = t.now(250.0).unwrap();
        assert!((stop.pos[1] - 1.0).abs() < 0.16 && stop.vel[1] == 0.0, "{:?}", stop.pos);
        let later = t.now(650.0).unwrap();
        assert!((later.pos[1] - 1.0).abs() < 0.005, "{:?}", later.pos);
    }

    #[test]
    fn uneven_ground_and_sideways_error_do_not_lift_feet_or_change_stride() {
        let mut w = Footwork::default();
        w.plan(0.0, [0.0; 3], [0.0, 3.5, 0.0]).unwrap();
        assert!(w.correction([0.0; 3], [0.1, 0.0, 0.22], 0.033).is_none());
        for fps in [30, 60, 120] {
            let dt = 1.0 / fps as f32;
            let step = w.correction([0.0; 3], [0.6, 0.0, 0.5], dt).unwrap();
            assert!(step[2] <= 0.8 * dt && step[0] <= 2.28 * dt);
        }
        assert_eq!(w.rate([0.0; 3], [0.5, 0.0, 0.0], 2.0), 1.0);
        assert!(w.rate([0.0; 3], [0.0, 0.3, 0.0], 2.0) > 1.0);
        assert!(w.rate([0.0; 3], [0.0, -0.3, 0.0], 2.0) < 1.0);
    }

    #[test]
    fn short_speed_dips_do_not_restart_the_sprint() {
        for fps in [30, 60, 120] {
            let mut w = Footwork::default();
            for i in 0..fps * 5 {
                let now = 1000.0 * i as f64 / fps as f64;
                let speed = if i % 6 == 3 { 3.8 } else { 5.5 };
                let step = w.plan(now, [0.0; 3], [0.0, speed, 0.0]).unwrap();
                if step.order { w.record(now, step, true); }
                assert_eq!(step.pace, 3.0);
            }
            assert_eq!(w.orders, 6);
        }
    }

    #[test]
    fn mirrored_walk_starts_retries_and_restarts_after_a_stop() {
        let mut w = Footwork::default();
        let plan = |w: &mut Footwork, now, speed| w.plan(now, [0.0; 3], [speed, 0.0, 0.0]);
        let step = plan(&mut w, 0.0, 1.8).unwrap();
        assert!(step.order && step.to[0] > 4.0 && step.pace == 1.0);
        w.record(0.0, step, false);
        assert!(!w.active() && !plan(&mut w, 50.0, 1.8).unwrap().order);
        let retry = plan(&mut w, 100.0, -1.8).unwrap();
        assert!(retry.order && retry.to[0] < -4.0);
        w.record(100.0, retry, true);
        assert!(w.active() && !plan(&mut w, 130.0, -1.8).unwrap().order);
        assert!(plan(&mut w, 170.0, -0.3).is_some());
        assert!(plan(&mut w, 180.0, 0.0).is_none() && !w.active());
        assert!(plan(&mut w, 190.0, 1.8).unwrap().order);
    }

    #[test]
    fn mirrored_gait_changes_are_limited_but_turns_and_interruptions_retarget() {
        let mut w = Footwork::default();
        let plan = |w: &mut Footwork, now, speed| w.plan(now, [0.0; 3], [0.0, speed, 0.0]).unwrap();
        let step = plan(&mut w, 0.0, 3.0);
        w.record(0.0, step, true);
        assert!(!plan(&mut w, 50.0, 6.0).order);
        let sprint = plan(&mut w, 260.0, 6.0);
        assert!(sprint.order && sprint.pace == 3.0);
        w.record(260.0, sprint, true);
        assert!(!plan(&mut w, 500.0, 6.0).order);
        assert!(plan(&mut w, 1160.0, 6.0).order);
        let reversed = plan(&mut w, 1200.0, -6.0);
        assert!(reversed.order && reversed.to[1] < 0.0);
        w.stop();
        assert!(plan(&mut w, 1210.0, 1.5).order);
    }

    #[test]
    fn mirrored_stride_leaves_small_errors_to_the_legs() {
        let mut w = Footwork::default();
        let dt = 1.0 / 60.0;
        assert!(w.correction([0.0; 3], [0.15, 0.0, 0.0], dt).is_none());
        let step = w.correction([0.0; 3], [1.0, 0.0, 0.0], dt).unwrap();
        assert!(step[0] > 0.0 && step[0] <= dt);
        assert_eq!(w.correction([0.0; 3], [2.0; 3], dt), Some([2.0; 3]));
    }

    #[test]
    fn the_pace_does_not_flicker_at_a_border() {
        let mut pace = 1.0;
        let changes = (0..200).filter(|i| {
            let now = gait(if i % 2 == 0 { 4.85 } else { 5.15 }, pace);
            std::mem::replace(&mut pace, now) != now
        });
        assert!(changes.count() <= 2);
        assert_eq!([gait(1.5, 3.0), gait(3.5, 1.0), gait(6.5, 2.0)], [1.0, 2.0, 3.0]);
    }

    #[test]
    fn turning_takes_the_short_way_in_degrees_and_radians() {
        assert!((turn([0.0, 0.0, 179.0], [0.0, 0.0, -179.0], 0.5)[2] - 180.0).abs() < 0.01);
        assert!((turn([0.0, 0.0, 3.1], [0.0, 0.0, -3.1], 1.0)[2] - (TAU - 3.1)).abs() < 0.01);
        assert_eq!(turn([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], 0.3), [1.0, 2.0, 3.0]);
        assert!(faces_otherwise([0.0, 0.0, 90.0], [0.0, 0.0, -90.0]) && faces_otherwise([0.0, 0.0, 1.5], [0.0, 0.0, -1.5]));
        assert!(!faces_otherwise([0.0, 0.0, 179.0], [0.0, 0.0, -179.0]) && !faces_otherwise([0.1, 0.0, 3.1], [0.0, 0.0, -3.12]));
    }

    #[test]
    fn a_curve_is_followed() {
        for (radius, turn) in [(4.0f32, 0.4f32), (3.0, 1.0), (8.0, 0.8)] {
            let dt = 1.0 / 60.0;
            let mut route = Route::default();
            let (mut here, mut facing, mut worst) = ([radius, -0.5, 0.0], 0.0f32, 0.0f32);
            for frame in 0..1800 {
                let t = frame as f32 * dt;
                let (sin, cos) = (t * turn).sin_cos();
                let f = State { pos: [radius * cos, radius * sin, 0.0], vel: [-radius * turn * sin, radius * turn * cos, 0.0], ..State::default() };
                let step = route.follow(f64::from(frame) * 1000.0 / 60.0, here, &f, &f);
                let speed = f.vel[0].hypot(f.vel[1]) * stride(here, &f, &f, step.pace) * 0.95;
                facing += wrap(step.heading - facing).clamp(-3.0 * dt, 3.0 * dt);
                here = [here[0] - facing.sin() * speed * dt, here[1] + facing.cos() * speed * dt, 0.0];
                if frame > 120 { worst = worst.max(distance(here, f.pos)); }
            }
            eprintln!("radius {radius} turn {turn}: worst {worst:.2} m");
            assert!(worst < 1.0, "radius {radius}: {worst} m behind");
        }
    }

    #[test]
    fn left_behind_it_runs_to_catch_up() {
        for walking in [1.6f32, 0.0] {
            let dt = 1.0 / 60.0;
            let mut route = Route::default();
            let (mut here, mut facing, mut caught) = ([-8.0f32, 0.0, 0.0], std::f32::consts::FRAC_PI_2 * -1.0, None);
            for frame in 0..600 {
                let x = walking * frame as f32 * dt;
                let f = State { pos: [x, 0.0, 0.0], vel: [walking, 0.0, 0.0], ..State::default() };
                let step = route.follow(f64::from(frame) * 1000.0 / 60.0, here, &f, &f);
                let usual = [1.5, 3.5, 6.5][step.pace as usize - 1];
                let speed = usual * if walking > 0.4 { stride(here, &f, &f, step.pace) } else { 1.0 } * 0.95;
                facing += wrap(step.heading - facing).clamp(-3.0 * dt, 3.0 * dt);
                here = [here[0] - facing.sin() * speed * dt, here[1] + facing.cos() * speed * dt, 0.0];
                if caught.is_none() && distance(here, f.pos) < 1.0 { caught = Some(frame as f32 * dt); }
            }
            let caught = caught.expect("never caught up");
            eprintln!("walking {walking}: caught up after {caught:.1} s");
            assert!(caught < 4.0, "{caught} s");
        }
    }

    fn walker(t: u32) -> State {
        State { time: t, pos: [t as f32 * 0.002, 0.0, 0.0], vel: [2.0, 0.0, 0.0], ..State::default() }
    }

    #[test]
    fn the_friend_moves_smoothly_through_uneven_delivery() {
        let mut track = Track::default();
        let mut last = None::<f32>;
        let mut waiting: Vec<(f64, State)> = (0..200).map(|i| (i as f64 * 33.0 + 1000.0 + [20.0, 70.0, 35.0][i % 3], walker(i as u32 * 33))).collect();
        waiting.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut next = waiting.into_iter().peekable();
        for frame in 0..400 {
            let now = 1300.0 + f64::from(frame) * 15.0;
            while next.peek().is_some_and(|(at, _)| *at <= now) { let (at, s) = next.next().unwrap(); track.add(s, at); }
            let x = track.at(now).unwrap().pos[0];
            if let Some(last) = last { assert!((0.02..0.045).contains(&(x - last)), "frame {frame}: {}", x - last); }
            last = Some(x);
        }
    }

    /// Someone runs at 5 m/s, and their messages come over a good line. This game manages 30 pictures a second, and every
    /// tenth takes longer. How long they are kept back, and how far behind they are shown on average.
    fn seen_in_pictures(by_arrival: bool) -> (f64, f32) {
        let (mut t, mut now, mut next) = (Track::default(), 0.0, 0u32);
        let (mut kept, mut behind, mut n) = (0.0, 0.0, 0);
        let way = |i: u32| 100.0 + f64::from(i * 7 % 5);
        for frame in 0..900 {
            now += if frame % 10 == 0 { 80.0 } else { 33.3 };
            while f64::from(next) * 16.0 + way(next) <= now {
                let time = next * 16;
                came_ago(if by_arrival { now - f64::from(time) - way(next) } else { 0.0 });
                let pos = [time as f32 * 0.005, 0.0, 0.0];
                assert!(t.add(State { time: time + 7000, pos, vel: [5.0, 0.0, 0.0], ..State::default() }, now));
                next += 1;
            }
            came_ago(0.0);
            if frame > 300 {
                (kept, n) = (kept + t.delay(), n + 1);
                behind += now as f32 * 0.005 - t.at(now).unwrap().pos[0];
            }
        }
        (kept / f64::from(n), behind / n as f32)
    }

    #[test]
    fn messages_count_from_when_they_came_in_and_not_from_the_picture_that_read_them() {
        let ((was, far), (is, near)) = (seen_in_pictures(false), seen_in_pictures(true));
        println!("kept back {was:.0} ms before and {is:.0} now, {:.0} cm behind and {:.0}", far * 100.0, near * 100.0);
        assert!(is < LEAST_DELAY_MS + 5.0 && was > is + 25.0, "{was:.0} and {is:.0}");
        // The way itself is 100 ms, half a metre.
        assert!(near < 0.8 && far > near + 0.15, "{far:.2} and {near:.2}");
    }

    #[test]
    fn median_clock_resists_a_single_fast_packet() {
        let mut c = Clock::default();
        for _ in 0..31 { c.steady(80.0, None, 16.0); }
        assert_eq!(c.steady(5.0, Some(80.0), 16.0), 80.0);
        for _ in 0..20 { c.steady(130.0, None, 16.0); }
        assert_eq!(c.steady(130.0, Some(80.0), 20.0), 83.0);
    }

    #[test]
    fn predicts_a_bend_and_stops_at_a_seat_change() {
        let mut t = Track::default();
        for ms in (0..=200).step_by(20) {
            let a = ms as f32 / 1000.0;
            let (sn, cs) = a.sin_cos();
            let pos = [20.0 * sn, 20.0 * (1.0 - cs), 0.0];
            let ride = Ride { id: 8, pos, vel: [20.0 * cs, 20.0 * sn, 0.0], ..Ride::default() };
            t.add(State { time: ms, pos, ride: Some(ride), ..State::default() }, ms as f64);
        }
        let r = t.now(400.0).unwrap().ride.unwrap();
        assert!(distance(r.pos, [20.0 * 0.4_f32.sin(), 20.0 * (1.0 - 0.4_f32.cos()), 0.0]) < 0.001);
        assert!((r.rot[2] - 0.2).abs() < 0.001);
        let ride = Ride { id: 8, seat: -1, vel: [20.0, 0.0, 0.0], ..Ride::default() };
        t.add(State { time: 220, ride: Some(ride), ..State::default() }, 220.0);
        assert_eq!(t.now(320.0).unwrap().ride.unwrap().rot[2], 0.0);
        t.add(walker(240), 240.0);
        let exit = t.now(240.0).unwrap();
        assert!(exit.ride.is_none());
        assert_eq!(exit.pos, walker(240).pos);
    }

    #[test]
    fn stale_frames_cannot_skew_timing_or_replay_actions() {
        let mut t = Track::default();
        for i in 0..500 { assert!(t.add(walker(i * 16), f64::from(i * 16))); }
        let before = (t.delay(), t.offset, t.moved_at);
        for time in [7984, 7970, 50] {
            assert!(!t.add(State { summon: 1, ..walker(time) }, 8050.0));
        }
        assert_eq!(before, (t.delay(), t.offset, t.moved_at));
        assert_eq!(t.latest().unwrap().summon, 0);
        assert_eq!(t.rejected, 3);
    }

    #[test]
    fn one_prediction_budget_even_when_the_stream_stalls() {
        let mut t = Track::default();
        let vel = [40.0, 0.0, 0.0];
        t.add(State { vel, ride: Some(Ride { vel, ..Ride::default() }), ..State::default() }, 1000.0);
        for ms in [0, 60, 200, 250, 275, 400, 3000] {
            let s = t.now(1000.0 + f64::from(ms)).unwrap();
            let car = s.ride.unwrap();
            assert!((s.pos[0] - 0.04 * ms.min(250) as f32).abs() < 0.001);
            assert_eq!(s.pos, car.pos);
            assert_eq!(car.vel, if ms >= 250 { [0.0; 3] } else { vel });
        }
        assert!(t.add(walker(3001), 4001.0));
        assert!(!t.stale(4001.0));
    }

    #[test]
    fn two_cars_of_one_model_never_blend() {
        let mut t = Track::default();
        for id in [1, 2] {
            let ride = Ride { id, model: 42, pos: [f32::from(id) * 5.0, 0.0, 0.0], ..Ride::default() };
            t.add(State { time: u32::from(id) * 100, ride: Some(ride), ..State::default() }, f64::from(id) * 100.0);
        }
        assert_eq!(t.at(t.delay() + 150.0).unwrap().ride.unwrap().pos[0], 10.0);
    }

    #[test]
    fn silence_stops_the_guess_and_a_restart_starts_over() {
        let mut track = Track::default();
        for i in 0..20 { track.add(walker(90_000 + i * 33), f64::from(i) * 33.0); }
        assert_eq!(track.at(5000.0).unwrap().pos, track.at(60_000.0).unwrap().pos);
        track.add(walker(10), 61_000.0);
        assert_eq!(track.latest().unwrap().time, 10);
    }

    #[test]
    fn the_character_stays_with_the_friend_without_visible_jumps() {
        let dt = 1.0 / 60.0;
        for speed in [1.5f32, 3.5, 6.5] {
            let (mut here, mut x, mut going) = ([0.0, -1.0, 0.0], 0.0, 0.0f32);
            for frame in 0..1200 {
                let v = if frame < 900 { speed } else { 0.0 };
                x += v * dt;
                let friend = State { pos: [x, 0.0, 0.0], vel: [v, 0.0, 0.0], heading: 1.0, ..State::default() };
                let was = here;
                match decide(here, &friend) {
                    Move::Jump => panic!("jumped at {speed} m/s, frame {frame}"),
                    Move::Walk { heading, .. } => {
                        going = (going + dt * 2.0).min(1.0);
                        let stuck = (300..420).contains(&frame);
                        let step = if stuck { 0.0 } else { speed * 0.75 * going * dt };
                        here[0] -= heading.sin() * step;
                        here[1] += heading.cos() * step;
                    }
                    Move::Stand { heading } => { assert_eq!(heading, 1.0); going = 0.0; }
                }
                if let Some(to) = glide(here, &friend, dt) { here = to }
                assert!(distance(was, here) < 0.2, "{speed} m/s, frame {frame}: a step of {}", distance(was, here));
                if frame > 60 { assert!(distance(here, friend.pos) < 1.2, "{speed} m/s, frame {frame}: {here:?}"); }
            }
            assert!(here[0] - x < 0.1 && x - here[0] < 0.1);
        }
        let far = State { pos: [50.0, 0.0, 0.0], ..State::default() };
        assert_eq!(decide([0.0; 3], &far), Move::Jump);
        let upstairs = State { pos: [0.0, 0.0, 1.0], ..State::default() };
        assert!(glide([0.0; 3], &upstairs, dt).unwrap()[2] > 0.05);
        assert!(glide([0.0; 3], &State { pos: [0.0, 0.05, 0.3], ..State::default() }, dt).is_none());
    }
}
