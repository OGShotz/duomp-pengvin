//! A race between two and six players, without the game: who is in it, from which place on the grid, the
//! moment it starts, how it stands and when it is over. Only numbers, so a whole lobby can be tried here
//! (the cars and the map are in race.rs).
//!
//! The host's game is the referee, whoever asked for the race. Three times a second it sends everybody all
//! there is to know, so a lost packet costs nothing; each racer sends it how far they have got. The moment
//! of the start is worked out from the fastest round trip there and back, as FasterMP (GPL-3.0-or-later)
//! takes half a round trip off its countdown.
//!
//! Up to 0.3.6 only the host and the first friend raced, by packets of their own ([`OLD`]). Such a game is
//! still spoken to that way: the referee takes its place in for it.
use std::collections::VecDeque;

use crate::game;
use crate::link::{HOST_ID, Id, MOST_PLAYERS, Seat, Status};
use crate::state::kind::RACE;

pub const OLD: u8 = 21;
/// The oval of Gellhorn Raceway, start line first, about 1.2 km round (the user wanted one set loop,
/// 2026-12-21). The points are FasterMP's, driven there by them (apps/sixm-server/resources/race/
/// races.luau, GPL-3.0-or-later): of its long route, the six on the raceway itself.
pub const OVAL: [[f32; 3]; 6] = [
    [-6720.85, 2212.74, 17.94],
    [-6818.67, 2097.52, 17.92],
    [-6937.61, 2080.54, 17.92],
    [-6910.36, 2238.68, 17.92],
    [-6687.36, 2504.31, 17.92],
    [-6574.38, 2390.24, 17.92],
];
/// The waypoints a race's packets have room for.
pub const MOST_POINTS: usize = 32;
/// From the middle of one car to the next one on the line.
const BESIDE: f32 = 3.6;
pub const HIT: f32 = 22.0;
/// An opponent nobody plays has one of the places no player has, with a number no player's place ever gets to.
const NPC: u16 = 0xFFF0;
const NPC_NAMES: [&str; 5] = ["Rico (NPC)", "Vega (NPC)", "Duke (NPC)", "Nova (NPC)", "Blaze (NPC)"];
pub fn npc(seat: Seat) -> bool {
    seat.serial >= NPC
}
const LEAD_MS: f64 = 30_000.0;
const LEAD_LEAST_MS: f64 = 20_000.0;
const LATE_MOST_MS: f64 = 60_000.0;
const SEND_MS: f64 = 300.0;
const RESULTS_MS: f64 = 12_000.0;
const WAIT_MOST_MS: f64 = 180_000.0;
const RACE_MOST_MS: f64 = 1_200_000.0;
const GONE_MS: f64 = 15_000.0;
const ANSWER_MS: f64 = 3_000.0;
const STOPPED_MS: f64 = 3_000.0;
const MOST_UNREAD: usize = 64;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub id: u32,
    pub model: u64,
    pub laps: u8,
    pub points: Vec<[f32; 3]>,
}

impl Track {
    pub fn total(&self) -> u16 {
        u16::from(self.laps) * self.points.len() as u16
    }
    pub fn next(&self, passed: u16) -> [f32; 3] {
        self.points[(passed as usize + 1) % self.points.len()]
    }
    pub fn grid(&self, slot: u8) -> ([f32; 3], f32) {
        let (a, b) = (self.points[0], self.points[1]);
        let heading = heading_to(a, b);
        let (fx, fy) = (-heading.sin(), heading.cos());
        let side = if slot % 2 == 0 { -2.6 } else { 2.6 };
        let back = 8.0 + 12.0 * f32::from(slot / 2);
        ([a[0] - fx * back + fy * side, a[1] - fy * back - fx * side, a[2] + 0.5], heading)
    }
    /// The same with `abreast` cars beside each other on the line, and the others in rows behind them.
    pub fn line(&self, slot: u8, abreast: u8) -> ([f32; 3], f32) {
        let (a, heading) = (self.points[0], heading_to(self.points[0], self.points[1]));
        let (fx, fy) = (-heading.sin(), heading.cos());
        let n = abreast.max(1);
        let side = (f32::from(slot % n) - f32::from(n - 1) / 2.0) * BESIDE;
        let back = 8.0 + 12.0 * f32::from(slot / n);
        ([a[0] - fx * back + fy * side, a[1] - fy * back - fx * side, a[2] + 0.5], heading)
    }
    pub fn along(&self, metres: f32) -> ([f32; 3], f32) {
        let n = self.points.len();
        let leg = |i: usize| (self.points[i], self.points[(i + 1) % n]);
        let round: f32 = (0..n).map(|i| distance2(leg(i).0, leg(i).1)).sum();
        let mut left = metres.rem_euclid(round.max(1.0));
        for (a, b) in (0..n).map(leg) {
            let long = distance2(a, b);
            if left <= long && long > 0.0 {
                return (std::array::from_fn(|i| a[i] + (b[i] - a[i]) * left / long), heading_to(a, b));
            }
            left -= long;
        }
        (self.points[0], 0.0)
    }
}

pub fn heading_to(a: [f32; 3], b: [f32; 3]) -> f32 {
    (-(b[0] - a[0])).atan2(b[1] - a[1])
}

pub fn distance2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub passed: u16,
    pub done: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum How {
    #[default]
    In,
    Silent,
    Out,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    pub seat: Seat,
    pub how: How,
    pub p: Progress,
    echo: Option<(u32, u16)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Over {
    #[default]
    No,
    Done,
    Stopped,
}

#[derive(Clone, Debug, PartialEq)]
struct Sheet {
    track: Track,
    left: i32,
    over: Over,
    by: u8,
    rows: Vec<Row>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Racing,
    Out,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Report {
    id: u32,
    stamp: u32,
    p: Progress,
    what: What,
}

#[derive(Clone, Debug, PartialEq)]
enum Heard {
    OldTrack(Track, u32),
    OldProgress(u32, Progress),
    OldStop(u32),
    Sheet(Sheet),
    Report(Report),
    Ask(Track),
}

fn put_track(b: &mut Vec<u8>, t: &Track, left: [u8; 4]) {
    b.extend(t.id.to_le_bytes());
    b.extend(t.model.to_le_bytes());
    b.push(t.laps);
    b.extend(left);
    b.push(t.points.len() as u8);
    t.points.iter().flatten().for_each(|v| b.extend(v.to_le_bytes()));
}

fn put_progress(b: &mut Vec<u8>, p: Progress) {
    b.extend(p.passed.to_le_bytes());
    b.extend(p.done.unwrap_or(0).to_le_bytes());
}

fn old_track(t: &Track, left_ms: u32) -> Vec<u8> {
    let mut b = vec![OLD, 1];
    put_track(&mut b, t, left_ms.to_le_bytes());
    b
}

fn old_progress(id: u32, p: Progress) -> Vec<u8> {
    let mut b = vec![OLD, 2];
    b.extend(id.to_le_bytes());
    put_progress(&mut b, p);
    b
}

fn old_stop(id: u32) -> Vec<u8> {
    let mut b = vec![OLD, 3];
    b.extend(id.to_le_bytes());
    b
}

impl Sheet {
    fn encode(&self) -> Vec<u8> {
        let mut b = vec![RACE, 1];
        put_track(&mut b, &self.track, self.left.to_le_bytes());
        b.extend([self.over as u8, self.by, self.rows.len() as u8]);
        for r in &self.rows {
            b.push(r.seat.id);
            b.extend(r.seat.serial.to_le_bytes());
            b.push(r.how as u8);
            put_progress(&mut b, r.p);
            let (stamp, held) = r.echo.unwrap_or((0, u16::MAX));
            b.extend(stamp.to_le_bytes());
            b.extend(held.to_le_bytes());
        }
        b
    }
}

impl Report {
    fn encode(&self) -> Vec<u8> {
        let mut b = vec![RACE, 2];
        b.extend(self.id.to_le_bytes());
        b.extend(self.stamp.to_le_bytes());
        put_progress(&mut b, self.p);
        b.push(self.what as u8);
        b
    }
}

fn encode_ask(t: &Track) -> Vec<u8> {
    let mut b = vec![RACE, 3];
    put_track(&mut b, t, [0; 4]);
    b
}

/// A track as the lobby's packets carry it (lobby.rs).
pub fn write_track(b: &mut Vec<u8>, t: &Track) {
    put_track(b, t, [0; 4]);
}
pub fn read_track(p: &mut &[u8]) -> Option<Track> {
    let mut r = Reader(p);
    let t = r.track()?.0;
    *p = r.0;
    Some(t)
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take::<1>().map(|b| b[0])
    }
    fn short(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }
    fn long(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }
    fn track(&mut self) -> Option<(Track, [u8; 4])> {
        let (id, model, laps, left, n) = (self.long()?, u64::from_le_bytes(self.take()?), self.byte()?, self.take()?, self.byte()?);
        if !(2..=MOST_POINTS as u8).contains(&n) || !(1..=9).contains(&laps) {
            return None;
        }
        let mut points = Vec::with_capacity(n.into());
        for _ in 0..n {
            let p = [f32::from_le_bytes(self.take()?), f32::from_le_bytes(self.take()?), f32::from_le_bytes(self.take()?)];
            if !p.iter().all(|c| c.abs() <= 50_000.0) {
                return None;
            }
            points.push(p);
        }
        Some((Track { id, model, laps, points }, left))
    }
    fn progress(&mut self) -> Option<Progress> {
        let (passed, done) = (self.short()?, self.long()?);
        Some(Progress { passed, done: (done > 0).then_some(done) })
    }
}

fn decode(p: &[u8]) -> Option<Heard> {
    let mut r = Reader(p);
    match (r.byte()?, r.byte()?) {
        (OLD, 1) => {
            let (t, left) = r.track()?;
            let left = u32::from_le_bytes(left);
            (left <= 60_000).then_some(Heard::OldTrack(t, left))
        }
        (OLD, 2) => Some(Heard::OldProgress(r.long()?, r.progress()?)),
        (OLD, 3) => Some(Heard::OldStop(r.long()?)),
        (RACE, 1) => {
            let (track, left) = r.track()?;
            let left = i32::from_le_bytes(left);
            let over = match r.byte()? { 0 => Over::No, 1 => Over::Done, 2 => Over::Stopped, _ => return None };
            let (by, n) = (r.byte()?, r.byte()?);
            if !(1..=MOST_PLAYERS as u8).contains(&n) || by >= n || !(-3_600_000..=60_000).contains(&left) {
                return None;
            }
            let mut rows: Vec<Row> = Vec::with_capacity(n.into());
            for _ in 0..n {
                let seat = Seat { id: r.byte()?, serial: r.short()? };
                let how = match r.byte()? { 0 => How::In, 1 => How::Silent, 2 => How::Out, _ => return None };
                let (p, stamp, held) = (r.progress()?, r.long()?, r.short()?);
                if usize::from(seat.id) >= MOST_PLAYERS || rows.iter().any(|o| o.seat.id == seat.id) || p.passed > track.total() {
                    return None;
                }
                rows.push(Row { seat, how, p, echo: (held < u16::MAX).then_some((stamp, held)) });
            }
            Some(Heard::Sheet(Sheet { track, left, over, by, rows }))
        }
        (RACE, 2) => {
            let (id, stamp, p) = (r.long()?, r.long()?, r.progress()?);
            let what = match r.byte()? { 0 => What::Racing, 1 => What::Out, 2 => What::Stop, _ => return None };
            Some(Heard::Report(Report { id, stamp, p, what }))
        }
        (RACE, 3) => Some(Heard::Ask(r.track()?.0)),
        _ => None,
    }
}

#[derive(Clone, Debug, Default)]
pub struct Who {
    pub me: Seat,
    pub my_name: String,
    pub others: Vec<(Seat, String)>,
    pub first: Option<Id>,
    pub connected: bool,
}

impl Who {
    pub fn new(status: &Status, my_name: &str, name: impl Fn(Seat) -> String) -> Who {
        if !status.connected {
            return Who { my_name: my_name.into(), ..Who::default() };
        }
        let me = status.players.iter().copied().find(|s| s.id == status.me).unwrap_or(Seat { id: status.me, serial: 0 });
        let others = status.players.iter().filter(|s| s.id != status.me).map(|s| (*s, name(*s))).collect();
        Who { me, my_name: my_name.into(), others, first: status.primary, connected: true }
    }
    pub fn judges(&self) -> bool {
        !self.connected || self.me.id == HOST_ID
    }
    pub fn seat_of(&self, id: Id) -> Option<Seat> {
        self.others.iter().map(|o| o.0).find(|s| s.id == id)
    }
    pub fn name(&self, seat: Seat) -> Option<&str> {
        self.others.iter().find(|o| o.0 == seat).map(|o| o.1.as_str())
    }
    pub fn everybody(&self) -> Vec<Seat> {
        let mut all: Vec<Seat> = self.others.iter().map(|o| o.0).chain([self.me]).collect();
        all.sort_by_key(|s| s.id);
        all
    }
    fn grid(&self, starter: Seat) -> Vec<Seat> {
        let mut all: Vec<Seat> = self.others.iter().map(|o| o.0).chain([self.me]).collect();
        all.sort_by_key(|s| (*s != starter, Some(s.id) != self.first, s.id));
        all.truncate(MOST_PLAYERS);
        all
    }
}

struct Racer {
    row: Row,
    heard: Option<(f64, Option<u32>)>,
}

struct Referee {
    track: Track,
    racers: Vec<Racer>,
    starter: usize,
    mine: usize,
    old: Option<usize>,
    since: f64,
    go_at: f64,
    first_done: Option<f64>,
    over: Over,
    over_at: f64,
    stopper: usize,
    sent_at: f64,
}

impl Referee {
    fn new(track: Track, seats: Vec<Seat>, starter: Seat, me: Seat, now: f64, go_at: f64) -> Referee {
        let at = |s: Seat| seats.iter().position(|o| *o == s).unwrap_or(0);
        let (starter, mine) = (at(starter), at(me));
        let racers = seats.into_iter().map(|seat| Racer { row: Row { seat, ..Row::default() }, heard: None }).collect();
        Referee { track, racers, starter, mine, old: None, since: now, go_at, first_done: None, over: Over::No, over_at: 0.0, stopper: starter, sent_at: f64::MIN }
    }

    fn end(&mut self, now: f64, over: Over) {
        if self.over == Over::No {
            (self.over, self.over_at, self.sent_at) = (over, now, f64::MIN);
        }
    }

    fn stop(&mut self, now: f64, by: usize) {
        if self.over == Over::No {
            self.stopper = by;
            self.end(now, Over::Stopped);
        }
    }

    fn report(&mut self, i: usize, r: &Report, stamped: bool, at: f64, now: f64) {
        let still = self.racers.iter().filter(|r| r.row.how != How::Out && !npc(r.row.seat)).count();
        let total = self.track.total();
        let Some(them) = self.racers.get_mut(i).filter(|r| r.row.how != How::Out) else { return };
        them.heard = Some((at, stamped.then_some(r.stamp)));
        if self.over != Over::No {
            return;
        }
        match r.what {
            What::Racing => {}
            What::Stop if i == self.starter || still <= 2 => return self.stop(now, i),
            What::Stop | What::Out => {
                them.row.how = How::Out;
                return;
            }
        }
        if at < self.go_at || them.row.p.done.is_some() {
            return;
        }
        them.row.p.passed = them.row.p.passed.max(r.p.passed.min(total));
        if let Some(ms) = r.p.done.filter(|_| r.p.passed == total) {
            let here = at - self.go_at;
            let ms = if (f64::from(ms) - here).abs() < 10_000.0 { ms } else { here as u32 };
            them.row.p = Progress { passed: total, done: Some(ms.max(1)) };
            // Nobody is hurried by an opponent who is there already.
            if !npc(them.row.seat) {
                self.first_done = self.first_done.or(Some(now));
            }
        }
    }

    fn step(&mut self, now: f64, who: &Who) {
        for (i, r) in self.racers.iter_mut().enumerate().filter(|r| r.1.row.how != How::Out) {
            if npc(r.row.seat) {
                continue; // the host's game says how they are
            }
            r.row.how = if i != self.mine && who.name(r.row.seat).is_none() {
                How::Out
            } else {
                match r.heard {
                    _ if i == self.mine => How::In,
                    Some((at, _)) if now - at > GONE_MS => How::Silent,
                    None if now >= self.go_at => How::Silent,
                    _ => How::In,
                }
            };
        }
        let first = self.racers.iter().position(|r| who.connected && who.me.id == HOST_ID && Some(r.row.seat.id) == who.first && r.row.how != How::Out);
        if self.old.is_none() && now - self.since > ANSWER_MS && now < self.go_at && first.is_some_and(|i| self.racers[i].heard.is_none()) {
            game::note("race: the first friend's game doesn't answer: told the old way too");
            self.old = first;
        }
        let mut players = self.racers.iter().filter(|r| !npc(r.row.seat));
        let waiting = players.clone().any(|r| r.row.how == How::In && r.row.p.done.is_none());
        let nobody = players.all(|r| r.row.how == How::Out);
        if nobody || now >= self.go_at && !waiting || self.first_done.is_some_and(|at| now - at > WAIT_MOST_MS) || now - self.go_at > RACE_MOST_MS {
            self.end(now, Over::Done);
        }
    }

    fn finished(&self, now: f64) -> bool {
        match self.over {
            Over::No => false,
            Over::Done => now - self.over_at > RESULTS_MS,
            Over::Stopped => now - self.over_at > STOPPED_MS,
        }
    }

    fn sheet(&self, now: f64) -> Sheet {
        let rows = self.racers.iter().map(|r| Row { echo: r.heard.and_then(|(at, stamp)| Some((stamp?, (now - at).clamp(0.0, 65_535.0) as u16))), ..r.row }).collect();
        Sheet { track: self.track.clone(), left: (self.go_at - now).round().clamp(-3_600_000.0, 60_000.0) as i32, over: self.over,
            by: if self.over == Over::Stopped { self.stopper } else { self.starter } as u8, rows }
    }

    fn send(&mut self, now: f64, who: &Who, out: &mut Vec<Vec<u8>>) {
        if now - self.sent_at < SEND_MS || !who.connected {
            return;
        }
        self.sent_at = now;
        if who.judges() {
            out.push(self.sheet(now).encode());
        }
        let Some(i) = self.old.filter(|i| self.racers[*i].row.how != How::Out) else { return };
        if self.over == Over::Stopped {
            return out.push(old_stop(self.track.id));
        }
        let me = &self.racers[self.mine].row;
        if me.how != How::Out || me.p.done.is_some() {
            out.push(old_progress(self.track.id, me.p));
        }
        if self.starter != i && now < self.go_at && self.over == Over::No {
            out.push(old_track(&self.track, (self.go_at - now) as u32));
        }
    }
}

pub struct Run {
    pub track: Track,
    pub slot: u8,
    seat: Seat,
    rows: Vec<Row>,
    names: Vec<String>,
    local: bool,
    pub go_at: f64,
    trip: f64,
    pub off: bool,
    pub mine: Progress,
    heard_at: f64,
    sent_at: f64,
    pub over: Option<f64>,
    by: usize,
}

impl Run {
    fn starter_is_me(&self) -> bool {
        self.by == usize::from(self.slot)
    }

    pub fn board(&self) -> Vec<(String, How, Progress)> {
        let mut all: Vec<_> = self.names.iter().zip(&self.rows).enumerate().map(|(i, (n, r))| match i == usize::from(self.slot) {
            true => (n.clone(), How::In, self.mine),
            false => (n.clone(), r.how, r.p),
        }).collect();
        standings(&mut all);
        all
    }
}

fn names(rows: &[Row], mine: usize, who: &Who, before: &[Row], had: &[String]) -> Vec<String> {
    rows.iter().enumerate().map(|(i, r)| match who.name(r.seat) {
        _ if i == mine => who.my_name.clone(),
        Some(n) => n.into(),
        None if npc(r.seat) => NPC_NAMES[usize::from(r.seat.serial - NPC) % NPC_NAMES.len()].into(),
        None => before.iter().position(|b| b.seat == r.seat).and_then(|b| had.get(b)).cloned().unwrap_or_else(|| format!("Player {}", r.seat.id)),
    }).collect()
}

fn standings(all: &mut [(String, How, Progress)]) {
    all.sort_by_key(|(_, how, p)| match p.done {
        Some(ms) => (0, ms, 0),
        None => (1 + u8::from(*how == How::Out), 0, u16::MAX - p.passed),
    });
}

pub fn clock(ms: u32) -> String {
    format!("{}:{:02}.{:02}", ms / 60_000, ms / 1000 % 60, ms % 1000 / 10)
}

struct Asking {
    track: Track,
    since: f64,
    sent_at: f64,
}

#[derive(Default)]
pub struct Talk {
    run: Option<Run>,
    referee: Option<Referee>,
    asking: Option<Asking>,
    ended: VecDeque<(u32, What)>,
    unread: VecDeque<(f64, Id, Heard)>,
    pub out: Vec<Vec<u8>>,
    pub said: Vec<String>,
}

impl Talk {
    pub fn run(&self) -> Option<&Run> {
        self.run.as_ref()
    }

    pub fn hear(&mut self, now: f64, from: Id, partner: bool, p: &[u8]) -> bool {
        match p.first() {
            Some(&RACE) => {}
            Some(&OLD) if partner => {}
            _ => return false,
        }
        if let Some(h) = decode(p) {
            if self.unread.len() >= MOST_UNREAD {
                self.unread.pop_front();
            }
            self.unread.push_back((now, from, h));
        }
        true
    }

    pub fn ask(&mut self, now: f64, track: Track) {
        if self.run.is_none() {
            self.asking = Some(Asking { track, since: now, sent_at: f64::MIN });
        }
    }

    /// The opponents of the race that is judged here, each with their place on the line.
    pub fn opponents(&self) -> Option<(u32, Vec<(Seat, u8)>)> {
        let r = self.referee.as_ref().filter(|r| r.over == Over::No)?;
        let all: Vec<(Seat, u8)> = r.racers.iter().enumerate().filter(|r| npc(r.1.row.seat)).map(|(i, r)| (r.row.seat, i as u8)).collect();
        (!all.is_empty()).then_some((r.track.id, all))
    }
    /// How far one of them has got, or that they are out.
    pub fn opponent(&mut self, now: f64, seat: Seat, p: Progress, out: bool) {
        let Some(r) = &mut self.referee else { return };
        if let Some(i) = r.racers.iter().position(|x| x.row.seat == seat) {
            let word = Report { id: r.track.id, stamp: 0, p, what: if out { What::Out } else { What::Racing } };
            r.report(i, &word, false, now, now);
        }
    }

    /// The race that runs here, or is only judged here.
    pub fn running(&self) -> Option<u32> {
        self.run.as_ref().map(|r| r.track.id).or(self.referee.as_ref().map(|r| r.track.id))
    }

    /// On the host's game: a race of those who said that they are ready (lobby.rs).
    pub fn start(&mut self, now: f64, track: Track, by: Seat, mut seats: Vec<Seat>, npcs: u8, who: &Who) {
        seats.sort_by_key(|s| (*s != by, s.id));
        // The host's own place is there also when they don't drive: they are out of it from the start.
        let drives = seats.contains(&who.me);
        if !drives {
            seats.truncate(MOST_PLAYERS - 1);
            seats.push(who.me);
        }
        // The host's game drives the opponents, so there are none where the host isn't.
        if drives {
            let there: Vec<Id> = who.everybody().iter().map(|s| s.id).collect();
            let free = (0..MOST_PLAYERS as Id).filter(|i| !there.contains(i));
            let room = usize::from(npcs).min(MOST_PLAYERS.saturating_sub(seats.len())).min(NPC_NAMES.len());
            seats.extend(free.take(room).zip(NPC..).map(|(id, serial)| Seat { id, serial }));
        } else if npcs > 0 {
            self.said.push("No NPC opponents this time: they need the host in the race".into());
        }
        let id = track.id;
        if self.begin(track, by, seats, now, now + LEAD_MS, who) && !drives {
            self.forget(id, What::Out);
            if let Some(r) = &mut self.referee {
                r.racers[r.mine].row.how = How::Out;
            }
        }
    }

    pub fn stop(&mut self, now: f64) {
        self.asking = None;
        let Some(run) = &self.run else { return };
        if run.over.is_some() {
            return self.end("results closed", What::Out);
        }
        let still = run.rows.iter().filter(|r| r.how != How::Out && !npc(r.seat)).count();
        if let Some(r) = self.referee.as_mut().filter(|_| run.local) {
            r.stop(now, r.mine);
        }
        let all = run.local || run.starter_is_me() || still <= 2;
        self.said.push(if all { "Race stopped" } else { "You left the race" }.into());
        self.end("stopped from the menu", What::Stop);
    }

    pub fn drop_out(&mut self, why: &str, say: Option<&str>) {
        if self.run.is_some() {
            self.said.extend(say.map(String::from));
            self.end(why, What::Out);
        }
    }

    pub fn leave(&mut self) {
        self.end("left the game", What::Out);
        (self.referee, self.asking) = (None, None);
        self.unread.clear();
    }

    fn end(&mut self, why: &str, what: What) {
        if let Some(run) = self.run.take() {
            game::note(&format!("race: ended ({why})"));
            if !run.local {
                self.out.push(Report { id: run.track.id, stamp: 0, p: run.mine, what }.encode());
            }
            self.forget(run.track.id, what);
        }
    }

    fn forget(&mut self, id: u32, what: What) {
        self.ended.push_back((id, what));
        if self.ended.len() > 64 {
            self.ended.pop_front();
        }
    }

    fn was_in(&self, id: u32) -> Option<What> {
        self.ended.iter().find(|e| e.0 == id).map(|e| e.1)
    }

    pub fn listen(&mut self, now: f64, who: &Who) {
        for (at, from, heard) in std::mem::take(&mut self.unread) {
            match heard {
                Heard::Sheet(s) if !who.judges() && from == HOST_ID => self.follow(s, at, now, who, false),
                Heard::Report(r) if who.judges() => self.report(from, r, true, at, now, who),
                Heard::Ask(t) if who.connected && who.judges() && now - at < ANSWER_MS && self.was_in(t.id).is_none() => {
                    if let Some(seat) = who.seat_of(from) {
                        self.begin(t, seat, who.grid(seat), now, now + LEAD_MS, who);
                    }
                }
                Heard::OldTrack(t, left) => self.take_up(t, at + f64::from(left), from, now, who),
                Heard::OldProgress(id, p) => self.report(from, Report { id, stamp: 0, p, what: What::Racing }, false, at, now, who),
                Heard::OldStop(id) => self.report(from, Report { id, stamp: 0, p: Progress::default(), what: What::Stop }, false, at, now, who),
                _ => {}
            }
        }
        self.ask_on(now, who);
        let Some(r) = &mut self.referee else { return };
        r.step(now, who);
        let (sheet, id, mine) = (r.sheet(now), r.track.id, r.mine);
        self.follow(sheet, now, now, who, true);
        if self.run.as_ref().is_none_or(|run| run.track.id != id)
            && let Some(r) = self.referee.as_mut()
        {
            r.racers[mine].row.how = How::Out;
        }
        if self.referee.as_ref().is_some_and(|r| r.finished(now)) {
            self.referee = None;
        }
    }

    fn begin(&mut self, track: Track, starter: Seat, seats: Vec<Seat>, now: f64, go_at: f64, who: &Who) -> bool {
        if self.referee.as_ref().is_some_and(|r| r.over == Over::No) {
            return false;
        }
        game::note(&format!("race: {:08x} for {} players, {} checkpoints, car {:016X}, green in {:.0} ms", track.id, seats.len(), track.points.len(), track.model, go_at - now));
        self.referee = Some(Referee::new(track, seats, starter, who.me, now, go_at));
        true
    }

    fn ask_on(&mut self, now: f64, who: &Who) {
        let Some(a) = &mut self.asking else { return };
        if self.run.is_some() {
            self.asking = None;
        } else if who.judges() {
            let track = std::mem::take(&mut a.track);
            self.asking = None;
            if !self.begin(track, who.me, who.grid(who.me), now, now + LEAD_MS, who)
                && self.referee.as_ref().is_some_and(|r| r.racers[r.mine].row.how == How::Out)
            {
                self.said.push("The others are still racing: wait until it's over".into());
            }
        } else if now - a.since > ANSWER_MS {
            let track = std::mem::take(&mut a.track);
            self.asking = None;
            match who.seat_of(HOST_ID).filter(|_| who.first == Some(who.me.id)) {
                Some(host) => {
                    if self.begin(track, who.me, vec![who.me, host], now, now + LEAD_MS, who)
                        && let Some(r) = &mut self.referee
                    {
                        r.old = Some(1);
                    }
                }
                None => self.said.push("The host's game didn't answer. If it is older than yours, only the host and the first friend can race".into()),
            }
        } else if now - a.sent_at >= SEND_MS {
            a.sent_at = now;
            self.out.push(encode_ask(&a.track));
        }
    }

    fn take_up(&mut self, track: Track, go_at: f64, from: Id, now: f64, who: &Who) {
        let Some(them) = who.seat_of(from) else { return };
        let busy = self.run.as_ref().is_some_and(|r| !r.local) || self.referee.as_ref().is_some_and(|r| r.track.id == track.id || r.over == Over::No && now >= r.go_at);
        if busy || go_at <= now || self.was_in(track.id).is_some() {
            return;
        }
        let mut seats = vec![them, who.me];
        if who.judges() && go_at - now > LEAD_LEAST_MS {
            seats.extend(who.others.iter().map(|o| o.0).filter(|s| *s != them));
        }
        self.referee = None;
        self.begin(track, them, seats, now, go_at, who);
        if let Some(r) = &mut self.referee {
            r.old = Some(0);
        }
    }

    fn report(&mut self, from: Id, word: Report, stamped: bool, at: f64, now: f64, who: &Who) {
        let (Some(r), Some(seat)) = (self.referee.as_mut().filter(|r| r.track.id == word.id), who.seat_of(from)) else { return };
        let Some(i) = r.racers.iter().position(|x| x.row.seat == seat).filter(|i| *i != r.mine) else { return };
        if stamped && r.old == Some(i) {
            r.old = None;
        }
        r.report(i, &word, stamped, at, now);
    }

    fn follow(&mut self, s: Sheet, at: f64, now: f64, who: &Who, local: bool) {
        let (id, go) = (s.track.id, at + f64::from(s.left));
        if self.run.as_ref().is_some_and(|r| r.track.id == id) {
            return self.go_on(s, go, at, now, who, local);
        }
        if s.over != Over::No {
            return;
        }
        let Some(slot) = s.rows.iter().position(|r| r.seat == who.me && r.how != How::Out) else {
            if !local && self.asking.take().is_some() {
                self.said.push("The others are racing already: wait until it's over".into());
            }
            if !local && self.run.as_ref().is_some_and(|r| !r.local && r.over.is_none() && now - r.heard_at > 2000.0) {
                self.drop_out("the host has another race", Some("The race was called off"));
            }
            return;
        };
        if let Some(what) = self.was_in(id) {
            if !local {
                self.out.push(Report { id, stamp: 0, p: Progress::default(), what }.encode());
            }
            return;
        }
        if go <= now {
            self.said.push("A race started without you".into());
            return self.forget(id, What::Out);
        }
        if !local {
            self.referee = None;
        }
        if let Some(was) = self.run.take() {
            game::note("race: another one takes its place");
            self.forget(was.track.id, What::Out);
        }
        self.asking = None;
        let names = names(&s.rows, slot, who, &[], &[]);
        let by = usize::from(s.by);
        self.said.push(match by == slot {
            true => format!("The race goes in {:.0} seconds: {} laps", (go - now) / 1000.0, s.track.laps),
            false => format!("{} started a race: {} laps", names[by], s.track.laps),
        });
        game::note(&format!("race: in race {id:08x} on place {} of {}, car {:016X}", slot + 1, s.rows.len(), s.track.model));
        self.run = Some(Run { track: s.track, slot: slot as u8, seat: who.me, rows: s.rows, names, local, go_at: go, trip: f64::INFINITY, off: false,
            mine: Progress::default(), heard_at: at, sent_at: f64::MIN, over: None, by });
    }

    fn go_on(&mut self, s: Sheet, go: f64, at: f64, now: f64, who: &Who, local: bool) {
        let Some(run) = &mut self.run else { return };
        let Some(slot) = s.rows.iter().position(|r| r.seat == run.seat) else { return };
        if run.local && !local {
            (run.local, run.go_at) = (false, if run.off { run.go_at } else { go });
            self.referee = None;
        }
        if !run.off {
            let trip = s.rows[slot].echo.filter(|_| !local).map(|(stamp, held)| f64::from((at as u64 as u32).wrapping_sub(stamp) as i32) - f64::from(held));
            match trip.filter(|t| (-50.0..10_000.0).contains(t)) {
                Some(t) if t <= run.trip => (run.trip, run.go_at) = (t, go - t.max(0.0) / 2.0),
                Some(_) => {}
                None if local => run.go_at = go,
                None if run.trip == f64::INFINITY => run.go_at = run.go_at.min(go),
                None => {}
            }
        }
        run.names = names(&s.rows, slot, who, &run.rows, &run.names);
        for (i, r) in s.rows.iter().enumerate().filter(|r| r.0 != slot && r.1.how == How::Out && r.1.p.done.is_none() && s.over == Over::No) {
            if run.rows.iter().any(|w| w.seat == r.seat && w.how != How::Out) {
                self.said.push(format!("{} is out of the race", run.names[i]));
            }
        }
        let out = s.rows[slot].how == How::Out;
        (run.slot, run.rows, run.heard_at, run.by) = (slot as u8, s.rows, at, usize::from(s.by));
        match s.over {
            Over::Stopped => {
                self.said.push(format!("{} stopped the race", run.names[run.by]));
                self.end("stopped by another player", What::Out);
            }
            Over::Done => self.over(now),
            Over::No if out => {
                self.said.push("You're out of the race".into());
                self.end("the host counts us out", What::Out);
            }
            Over::No => {}
        }
    }

    fn over(&mut self, now: f64) {
        let Some(run) = self.run.as_mut().filter(|r| r.over.is_none()) else { return };
        run.over = Some(now);
        game::note("race: over");
        let won = run.board().into_iter().next().filter(|b| b.2.done.is_some() && run.names.len() > 1);
        self.said.push(won.map_or("Race over".into(), |w| format!("Race over: {} won", w.0)));
    }

    pub fn drive(&mut self, now: f64, who: &Who, here: [f32; 3], held: bool) {
        if let Some(run) = self.run.as_mut().filter(|r| r.over.is_none()) {
            let (total, k) = (run.track.total(), run.track.points.len() as u16);
            if !run.off {
                if now >= run.go_at && held {
                    run.off = true;
                    game::note(&format!("race: green light, {:.1} s after it was due", (now - run.go_at) / 1000.0));
                } else if now > run.go_at + LATE_MOST_MS {
                    self.drop_out("never got into the race car", Some("Couldn't get you to the race, sorry"));
                }
            } else if run.mine.done.is_none() && run.mine.passed < total && distance2(here, run.track.next(run.mine.passed)) < HIT {
                run.mine.passed += 1;
                let passed = run.mine.passed;
                game::note(&format!("race: checkpoint {passed} of {total}"));
                if passed == total {
                    let ms = ((now - run.go_at) as u32).max(1);
                    run.mine.done = Some(ms);
                    game::note(&format!("race: finished in {}", clock(ms)));
                    self.said.push(format!("Finished! {}", clock(ms)));
                } else if passed % k == 0 {
                    self.said.push(format!("Lap {} of {}", passed / k + 1, run.track.laps));
                }
            }
        }
        if let Some(run) = &mut self.run {
            let alone = !run.local && now - run.heard_at > GONE_MS;
            let word = Report { id: run.track.id, stamp: now as u64 as u32, p: run.mine, what: What::Racing };
            if run.local {
                if let Some(r) = &mut self.referee {
                    r.report(r.mine, &word, false, now, now);
                }
            } else if now - run.sent_at >= SEND_MS {
                run.sent_at = now;
                self.out.push(word.encode());
            }
            if alone && run.mine.done.is_some() || now - run.go_at > RACE_MOST_MS {
                self.over(now);
            }
        }
        if self.run.as_ref().and_then(|r| r.over).is_some_and(|at| now - at > RESULTS_MS) {
            self.end("results shown", What::Out);
        }
        if let Some(r) = &mut self.referee {
            r.send(now, who, &mut self.out);
        }
        if !who.connected {
            self.out.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::kind;

    fn oval(id: u32) -> Track {
        Track { id, model: 0x1234_5678_9ABC_DEF0, laps: 3, points: OVAL.to_vec() }
    }

    #[derive(Default)]
    struct OldRace {
        track: Option<Track>,
        starter: bool,
        slot: u8,
        go_at: f64,
        off: bool,
        mine: Progress,
        finished_at: f64,
        theirs: Option<(Progress, f64)>,
        over_at: Option<f64>,
        sent_at: f64,
        ended: Vec<u32>,
        inbox: Vec<Heard>,
    }

    impl OldRace {
        fn begin(&mut self, t: Track, starter: bool, slot: u8, go_at: f64) {
            self.end();
            (self.track, self.starter, self.slot, self.go_at) = (Some(t), starter, slot, go_at);
        }
        fn end(&mut self) {
            self.ended.extend(self.track.take().map(|t| t.id));
            *self = OldRace { ended: std::mem::take(&mut self.ended), ..OldRace::default() };
        }
        fn run(&mut self, now: f64, friend_here: bool, here: [f32; 3], held: bool) -> Vec<Vec<u8>> {
            let mut out = Vec::new();
            for h in std::mem::take(&mut self.inbox) {
                match h {
                    Heard::OldTrack(t, left) if self.track.is_none() && !self.ended.contains(&t.id) => self.begin(t, false, 1, now + f64::from(left)),
                    Heard::OldProgress(id, p) if self.track.as_ref().is_some_and(|t| t.id == id) => self.theirs = Some((p, now)),
                    Heard::OldStop(id) if self.track.as_ref().is_some_and(|t| t.id == id) => self.end(),
                    _ => {}
                }
            }
            let Some(t) = self.track.clone() else { return out };
            if !self.off {
                if now >= self.go_at && held {
                    self.off = true;
                } else if now > self.go_at + LATE_MOST_MS {
                    self.end();
                    return out;
                }
            } else if self.mine.done.is_none() && self.mine.passed < t.total() && distance2(here, t.next(self.mine.passed)) < HIT {
                self.mine.passed += 1;
                if self.mine.passed == t.total() {
                    self.mine.done = Some((now - self.go_at) as u32);
                    self.finished_at = now;
                }
            }
            let theirs = self.theirs.filter(|(_, at)| friend_here && now - at < GONE_MS).map(|(p, _)| p);
            if self.over_at.is_none() && self.mine.done.is_some() && (theirs.is_none_or(|p| p.done.is_some()) || now - self.finished_at > WAIT_MOST_MS) {
                self.over_at = Some(now);
            }
            if self.over_at.is_some_and(|at| now - at > RESULTS_MS) {
                self.end();
                return out;
            }
            if now - self.sent_at >= SEND_MS {
                self.sent_at = now;
                out.push(old_progress(t.id, self.mine));
                if self.starter && now < self.go_at {
                    out.push(old_track(&t, (self.go_at - now) as u32));
                }
            }
            out
        }
    }

    struct Pc {
        seat: Seat,
        here: bool,
        talk: Talk,
        old: Option<OldRace>,
        clock: f64,
        delay: f64,
        speed: f32,
        mission: bool,
        load: f64,
        away: f64,
        metres: f32,
        race: Option<(u32, f64)>,
        races: Vec<u32>,
        slot: u8,
        green: Option<f64>,
        done: Option<u32>,
        said: Vec<String>,
        board: Vec<String>,
    }

    struct Lan {
        now: f64,
        pcs: Vec<Pc>,
        wire: Vec<(f64, usize, usize, Vec<u8>)>,
        dice: u64,
        loss: f64,
        jitter: f64,
        serial: u16,
    }

    impl Lan {
        fn new(n: u8) -> Lan {
            let mut lan = Lan { now: 1000.0, pcs: Vec::new(), wire: Vec::new(), dice: 88_172_645_463_325_252, loss: 0.2, jitter: 25.0, serial: 0 };
            (0..n).for_each(|_| lan.join());
            lan
        }
        fn join(&mut self) {
            let id = (0..6).find(|i| !self.pcs.iter().any(|p| p.here && p.seat.id == *i)).unwrap();
            let seat = Seat { id, serial: self.serial };
            self.serial += 1;
            let n = f64::from(id);
            self.pcs.push(Pc { seat, here: true, talk: Talk::default(), old: None, clock: 70_000.0 * n + 13.0, delay: [0.0, 15.0, 140.0, 60.0, 95.0, 30.0][usize::from(id)],
                speed: 60.0 - 3.0 * f32::from(id), mission: false, load: 6000.0 + 900.0 * n, away: 0.0, metres: -8.0, race: None, races: Vec::new(), slot: 9, green: None, done: None, said: Vec::new(), board: Vec::new() });
        }
        fn old(mut self, i: usize) -> Lan {
            self.pcs[i].old = Some(OldRace::default());
            self
        }
        fn chance(&mut self) -> f64 {
            self.dice ^= self.dice << 13;
            self.dice ^= self.dice >> 7;
            self.dice ^= self.dice << 17;
            (self.dice >> 11) as f64 / (1u64 << 53) as f64
        }
        fn first(&self) -> Option<Id> {
            self.pcs.iter().filter(|p| p.here && p.seat.id != 0).min_by_key(|p| p.seat.serial).map(|p| p.seat.id)
        }
        fn who(&self, i: usize) -> Who {
            let me = &self.pcs[i];
            let up = me.here && self.pcs[0].here && self.pcs.iter().filter(|p| p.here).count() > 1;
            let name = |s: Seat| format!("P{}", s.id);
            let players = self.pcs.iter().filter(|p| p.here).map(|p| p.seat).collect();
            Who::new(&Status { connected: up, me: me.seat.id, players, primary: self.first(), ..Status::default() }, &name(me.seat), name)
        }
        fn start(&mut self, i: usize, id: u32) {
            let p = &mut self.pcs[i];
            let now = self.now + p.clock;
            match &mut p.old {
                Some(o) => o.begin(oval(id), true, 0, now + LEAD_MS),
                None => p.talk.ask(now, oval(id)),
            }
        }
        fn post(&mut self, i: usize, packet: Vec<u8>) {
            let (first, from) = (self.first(), self.pcs[i].seat.id);
            assert!(packet.len() < 1100, "{}", packet.len());
            assert!(!kind::relayed(&packet));
            for to in 0..self.pcs.len() {
                let id = self.pcs[to].seat.id;
                let goes = match (from, id) {
                    (0, 0) => false,
                    (0, _) => kind::for_everyone(&packet) || Some(id) == first,
                    (_, 0) => kind::from_anyone(&packet) || Some(from) == first,
                    _ => false,
                };
                if goes && self.chance() >= self.loss {
                    let at = self.now + self.pcs[i].delay.max(self.pcs[to].delay) + self.chance() * self.jitter;
                    self.wire.push((at, i, to, packet.clone()));
                }
            }
        }
        fn step(&mut self) {
            const DT: f64 = 16.0;
            self.now += DT;
            let now = self.now;
            let (come, wire): (Vec<_>, Vec<_>) = std::mem::take(&mut self.wire).into_iter().partition(|w| w.0 <= now);
            self.wire = wire;
            let first = self.first();
            for (_, from, to, packet) in come {
                if !self.pcs[from].here || !self.pcs[to].here { continue }
                let (from, me) = (self.pcs[from].seat.id, self.pcs[to].seat.id);
                let partner = me == 0 && Some(from) == first || from == 0 && Some(me) == first;
                let p = &mut self.pcs[to];
                match &mut p.old {
                    Some(o) => o.inbox.extend(decode(&packet).filter(|_| packet[0] == OLD && partner && o.inbox.len() < 32)),
                    None => { p.talk.hear(now + p.clock, from, partner, &packet); }
                }
            }
            for i in 0..self.pcs.len() {
                let who = self.who(i);
                let p = &mut self.pcs[i];
                if now < p.away { continue }
                let local = now + p.clock;
                if p.old.is_none() {
                    p.talk.listen(local, &who);
                    if p.mission {
                        p.talk.drop_out("a mission runs", Some("No race during a mission"));
                    }
                }
                let run = match &p.old {
                    Some(o) => o.track.as_ref().map(|t| (t.clone(), o.slot, o.off)),
                    None => p.talk.run().map(|r| (r.track.clone(), r.slot, r.off)),
                };
                let id = run.as_ref().map(|r| r.0.id);
                if id != p.race.map(|r| r.0) {
                    p.race = id.map(|id| (id, now));
                    if let Some(id) = id {
                        p.races.push(id);
                        (p.metres, p.green, p.done) = (-8.0, None, None);
                    }
                }
                let held = run.as_ref().is_some_and(|r| !r.2) && p.race.is_some_and(|r| now - r.1 > p.load);
                let mut here = [0.0; 3];
                if let Some((t, slot, off)) = &run {
                    p.slot = *slot;
                    if *off {
                        p.green.get_or_insert(now);
                        p.metres += p.speed * DT as f32 / 1000.0;
                    }
                    here = t.along(p.metres).0;
                }
                let out = match &mut p.old {
                    Some(o) => o.run(local, who.connected, here, held),
                    None => {
                        p.talk.drive(local, &who, here, held);
                        p.said.append(&mut p.talk.said);
                        std::mem::take(&mut p.talk.out)
                    }
                };
                if let Some(r) = p.talk.run() {
                    p.board = r.board().into_iter().map(|b| b.0).collect();
                }
                let done = p.old.as_ref().map_or_else(|| p.talk.run().and_then(|r| r.mine.done), |o| o.mine.done);
                p.done = done.or(p.done);
                if p.here {
                    out.into_iter().for_each(|b| self.post(i, b));
                }
            }
        }
        fn run(&mut self, seconds: f64) {
            let end = self.now + seconds * 1000.0;
            while self.now < end { self.step() }
        }
        fn finish(&mut self) -> f64 {
            let began = self.now;
            self.run(5.0);
            while self.pcs.iter().any(|p| p.race.is_some() || p.talk.referee.is_some()) {
                assert!(self.now - began < 600_000.0, "stuck: {:?}", self.pcs.iter().map(|p| (p.race, &p.said)).collect::<Vec<_>>());
                self.step();
            }
            (self.now - began) / 1000.0
        }
        fn raced(&self, these: &[usize]) {
            let greens: Vec<f64> = these.iter().map(|i| self.pcs[*i].green.unwrap_or_else(|| panic!("{i} never started: {:?}", self.pcs[*i].said))).collect();
            let (a, b) = greens.iter().fold((f64::MAX, f64::MIN), |m, g| (m.0.min(*g), m.1.max(*g)));
            assert!(b - a < 50.0, "green {} ms apart: {greens:?}", b - a);
            let mut slots: Vec<u8> = these.iter().map(|i| self.pcs[*i].slot).collect();
            slots.sort_unstable();
            slots.dedup();
            assert_eq!(slots.len(), these.len(), "{slots:?}");
            these.iter().for_each(|i| assert!(self.pcs[*i].done.is_some(), "{i} didn't finish: {:?}", self.pcs[*i].said));
        }
        fn heard(&self, i: usize, what: &str) -> bool {
            self.pcs[i].said.iter().any(|s| s.contains(what))
        }
    }

    #[test]
    fn six_race_over_slow_and_lossy_lines_from_start_to_finish() {
        for starter in [0, 1, 4] {
            let mut lan = Lan::new(6);
            lan.start(starter, 7);
            lan.run(1.5);
            assert!(lan.pcs.iter().all(|p| p.race.is_some()), "all are put in");
            let took = lan.finish();
            lan.raced(&[0, 1, 2, 3, 4, 5]);
            assert!(took < 150.0, "{took}");
            for p in &lan.pcs {
                assert_eq!(p.board, ["P0", "P1", "P2", "P3", "P4", "P5"], "{:?}", p.said);
                assert!(p.said.iter().any(|s| s == "Race over: P0 won"), "{:?}", p.said);
                assert!(p.said.iter().filter(|s| s.starts_with("Lap ")).count() == 2);
            }
            assert_eq!(lan.pcs[starter].slot, 0);
            assert!(lan.heard(5, &format!("P{starter} started a race")));
        }
    }

    #[test]
    fn whoever_leaves_at_any_stage_holds_nobody_up() {
        for at in [0.1, 10.0, 30.0, 60.0, 98.0] {
            for gone in [1, 3] {
                let mut lan = Lan::new(6);
                lan.pcs[3].speed = 66.0;
                lan.start(3, 7);
                lan.run(at);
                lan.pcs[gone].here = false;
                let took = lan.finish();
                let rest: Vec<usize> = (0..6).filter(|i| *i != gone).collect();
                if lan.pcs[0].races.is_empty() {
                    assert!((gone, at) == (3, 0.1), "only when it was never asked for");
                    continue;
                }
                lan.raced(&rest);
                assert!(at + took < 160.0, "{at} {gone}: {took}");
                assert!(at < 1.0 || rest.iter().all(|i| lan.pcs[*i].board.contains(&format!("P{gone}"))), "their name stays");
            }
        }
    }

    #[test]
    fn a_host_who_leaves_ends_nobodys_race() {
        for at in [10.0, 60.0] {
            let mut lan = Lan::new(4);
            lan.start(2, 7);
            lan.run(at);
            lan.pcs[0].here = false;
            assert!(lan.finish() < 160.0);
            assert!((1..4).all(|i| lan.pcs[i].done.is_some()));
        }
    }

    #[test]
    fn one_who_never_gets_there_is_not_waited_for() {
        let mut lan = Lan::new(6);
        lan.pcs[2].away = f64::MAX;
        lan.pcs[3].load = f64::MAX;
        lan.start(0, 7);
        lan.run(70.0);
        lan.pcs[4].away = f64::MAX;
        let mut left = 0.0;
        while lan.pcs[0].race.is_some() {
            lan.step();
            left += 0.016;
        }
        assert!(left < 80.0, "{left}");
        assert!([0, 1, 5].iter().all(|i| lan.pcs[*i].done.is_some()));
        assert!(lan.heard(3, "Couldn't get you to the race"));
        let mut lan = Lan::new(3);
        lan.pcs[2].away = lan.now + 45_000.0;
        lan.start(0, 7);
        lan.finish();
        lan.raced(&[0, 1]);
        assert!(lan.pcs[2].races.is_empty() && lan.heard(2, "without you"));
    }

    #[test]
    fn who_is_in_a_mission_stays_there_and_the_others_race() {
        for busy in [0, 1, 4] {
            let mut lan = Lan::new(6);
            lan.pcs[busy].mission = true;
            lan.start(3, 7);
            assert!(lan.finish() < 150.0);
            lan.raced(&(0..6).filter(|i| *i != busy).collect::<Vec<_>>());
            assert!(lan.pcs[busy].races.is_empty() && lan.heard(busy, "mission"));
        }
    }

    #[test]
    fn someone_who_only_parks_is_waited_for_three_minutes() {
        let mut lan = Lan::new(4);
        lan.pcs[2].speed = 0.0;
        lan.start(0, 7);
        let took = lan.finish();
        lan.raced(&[0, 1, 3]);
        assert!((190.0..320.0).contains(&took), "{took}");
        assert!(lan.heard(2, "Race over: P0 won"));
    }

    #[test]
    fn a_host_back_from_a_loading_screen_ends_nothing() {
        let mut lan = Lan::new(4);
        lan.start(1, 7);
        lan.run(45.0);
        lan.pcs[0].away = lan.now + 25_000.0;
        lan.finish();
        assert!((1..4).all(|i| lan.pcs[i].done.is_some()));
        assert!((1..4).all(|i| lan.pcs[i].board.len() == 4));
    }

    #[test]
    fn of_two_starts_at_the_same_moment_there_is_one_race() {
        for (a, b) in [(0, 1), (0, 3), (1, 4), (2, 5)] {
            let mut lan = Lan::new(6);
            lan.start(a, 7);
            lan.start(b, 9);
            lan.finish();
            lan.raced(&[0, 1, 2, 3, 4, 5]);
            let id = lan.pcs[0].races.clone();
            assert!(id.len() == 1 && lan.pcs.iter().all(|p| p.races == id), "{:?}", lan.pcs.iter().map(|p| &p.races).collect::<Vec<_>>());
        }
    }

    #[test]
    fn who_joins_during_a_race_is_left_alone() {
        let mut lan = Lan::new(3);
        lan.start(0, 7);
        lan.run(5.0);
        lan.join();
        lan.run(40.0);
        lan.pcs[2].here = false;
        lan.join();
        lan.start(4, 11);
        lan.run(2.0);
        assert!(lan.heard(4, "racing already"), "{:?}", lan.pcs[4].said);
        lan.finish();
        lan.raced(&[0, 1]);
        assert!(lan.pcs[3].races.is_empty() && lan.pcs[4].races.is_empty());
        lan.start(4, 13);
        lan.finish();
        lan.raced(&[0, 1, 3, 4]);
    }

    /// Of three, the second leaves in the middle of the race and is back a few seconds later, under the same number
    /// but another serial. Their old row stays out with their name, the one who came back isn't put into it, and
    /// nothing they send now moves that row.
    #[test]
    fn who_leaves_and_comes_back_under_the_same_number_isnt_put_into_their_old_place() {
        for (gone, starter) in [(1, 0), (2, 1), (1, 1)] {
            let mut lan = Lan::new(3);
            lan.start(starter, 7);
            lan.run(40.0);
            let passed = |lan: &Lan, i: usize| lan.pcs[i].talk.run().map(|r| r.rows.iter().filter(|w| w.seat.id == gone as Id).map(|w| (w.how, w.p.passed)).collect::<Vec<_>>());
            lan.pcs[gone].here = false;
            lan.run(3.0);
            lan.join();
            assert_eq!(lan.pcs[3].seat.id, gone as Id, "the same number again");
            lan.run(20.0);
            let before = passed(&lan, 0).unwrap();
            assert!(before.len() == 1 && before[0].0 == How::Out, "{gone} {starter}: {before:?}");
            lan.finish();
            let rest: Vec<usize> = (0..3).filter(|i| *i != gone).collect();
            lan.raced(&rest);
            assert!(lan.pcs[3].races.is_empty(), "{gone} {starter}: {:?}", lan.pcs[3].said);
            for i in rest {
                assert_eq!(lan.pcs[i].board.iter().filter(|n| **n == format!("P{gone}")).count(), 1, "{gone} {starter}: {:?}", lan.pcs[i].board);
            }
        }
    }

    #[test]
    fn its_starter_and_the_host_stop_it_for_all_and_others_only_leave() {
        for (by, all) in [(0, true), (3, true), (1, false), (4, false)] {
            let mut lan = Lan::new(6);
            lan.start(3, 7);
            lan.run(50.0);
            let now = lan.now + lan.pcs[by].clock;
            lan.pcs[by].talk.stop(now);
            lan.run(5.0);
            for i in (0..6).filter(|i| *i != by) {
                assert_eq!(lan.pcs[i].race.is_none(), all, "{by} {i}: {:?}", lan.pcs[i].said);
                assert!(lan.heard(i, &if all { format!("P{by} stopped") } else { format!("P{by} is out") }), "{by} {i}: {:?}", lan.pcs[i].said);
            }
            assert!(lan.pcs[by].race.is_none());
            lan.finish();
            assert!(lan.pcs.iter().all(|p| p.races.len() == 1), "nobody is put in again");
        }
        let mut lan = Lan::new(2);
        lan.start(0, 7);
        lan.run(40.0);
        let now = lan.now + lan.pcs[1].clock;
        lan.pcs[1].talk.stop(now);
        lan.run(2.0);
        assert!(lan.pcs[0].race.is_none());
    }

    #[test]
    fn with_a_0_3_6_game_the_host_and_the_first_friend_race_as_before() {
        for (old, starter, n) in [(0, 0, 2), (0, 1, 2), (1, 0, 2), (1, 1, 2), (0, 0, 4), (0, 1, 4), (1, 0, 4), (1, 1, 4), (1, 3, 4)] {
            let what = format!("old {old}, starter {starter}, {n} players");
            let mut lan = Lan::new(n).old(old);
            lan.start(starter, 7);
            let took = lan.finish();
            assert!(took < 160.0, "{what}: {took}");
            let these: Vec<usize> = if old == 0 { vec![0, 1] } else { (0..n.into()).collect() };
            for i in 0..usize::from(n) {
                assert_eq!(lan.pcs[i].races.len(), usize::from(these.contains(&i)), "{what}: {i} {:?}", lan.pcs[i].said);
            }
            assert!(these.iter().all(|i| lan.pcs[*i].done.is_some()), "{what}");
            let mut slots: Vec<u8> = these.iter().map(|i| lan.pcs[*i].slot).collect();
            slots.sort_unstable();
            assert_eq!(slots, (0..these.len() as u8).collect::<Vec<_>>(), "{what}");
        }
        let mut lan = Lan::new(4).old(2);
        lan.start(1, 7);
        assert!(lan.finish() < 160.0);
        lan.raced(&[0, 1, 3]);
        assert!(lan.pcs[2].races.is_empty());
        let mut lan = Lan::new(4).old(0);
        lan.start(2, 7);
        lan.run(5.0);
        assert!(lan.heard(2, "didn't answer") && lan.pcs.iter().all(|p| p.race.is_none()));
    }

    #[test]
    fn a_0_3_6_friend_stopping_or_starting_at_the_same_moment_leaves_nobody_stuck() {
        let mut lan = Lan::new(4).old(1);
        lan.start(0, 7);
        lan.start(1, 9);
        lan.finish();
        lan.raced(&[0, 2, 3]);
        assert!(lan.pcs.iter().all(|p| p.races.last() == Some(&9) && p.done.is_some()));
        for old in [0, 1] {
            let mut lan = Lan::new(2).old(old);
            lan.loss = 0.0;
            lan.start(1 - old, 7);
            lan.run(40.0);
            assert!(lan.pcs.iter().all(|p| p.race.is_some()));
            lan.pcs[old].old.as_mut().unwrap().end();
            lan.post(old, old_stop(7));
            lan.run(1.0);
            assert!(lan.pcs[1 - old].race.is_none());
            lan.start(old, 9);
            lan.run(40.0);
            assert!(lan.pcs.iter().all(|p| p.race.is_some()));
            let now = lan.now + lan.pcs[1 - old].clock;
            lan.pcs[1 - old].talk.stop(now);
            lan.run(1.0);
            assert!(lan.pcs[old].race.is_none());
        }
    }

    #[test]
    fn a_friend_or_host_busy_loading_as_it_starts_still_gets_in() {
        for busy in [0, 1] {
            let mut lan = Lan::new(4);
            lan.pcs[busy].away = lan.now + 9000.0;
            lan.start(1 - busy, 7);
            lan.finish();
            lan.raced(&[0, 1]);
        }
    }

    #[test]
    fn a_player_alone_can_race_too() {
        let mut lan = Lan::new(1);
        lan.start(0, 7);
        lan.finish();
        lan.raced(&[0]);
        assert!(lan.heard(0, "Race over"));
    }

    fn sheet() -> Sheet {
        let row = |id: u8| Row { seat: Seat { id, serial: u16::from(id) * 300 }, how: How::In, p: Progress { passed: 18, done: Some(61_000 + u32::from(id)) }, echo: Some((7, 120)) };
        Sheet { track: oval(7), left: -5000, over: Over::Stopped, by: 5, rows: (0..6).map(row).collect() }
    }

    #[test]
    fn packets_survive_the_trip_and_cut_ones_are_refused() {
        let ask = Heard::Ask(oval(3));
        let report = Report { id: 7, stamp: 99, p: Progress { passed: 5, done: Some(61_000) }, what: What::Out };
        for (whole, is) in [(sheet().encode(), Heard::Sheet(sheet())), (report.encode(), Heard::Report(report)), (encode_ask(&oval(3)), ask),
            (old_track(&oval(7), 9000), Heard::OldTrack(oval(7), 9000)), (old_progress(7, report.p), Heard::OldProgress(7, report.p)), (old_stop(7), Heard::OldStop(7))] {
            assert_eq!(decode(&whole).as_ref(), Some(&is));
            (0..whole.len()).for_each(|cut| assert!(decode(&whole[..cut]).is_none(), "{is:?} {cut}"));
        }
        let mut far = sheet();
        far.track.points[1][2] = f32::NAN;
        assert!(decode(&far.encode()).is_none());
        let mut twice = sheet();
        twice.rows[1].seat.id = 0;
        assert!(decode(&twice.encode()).is_none());
    }

    #[test]
    fn packets_of_the_race_for_two_are_as_0_3_6_reads_them() {
        let t = Track { id: 0x0403_0201, model: 0x0807_0605_0403_0201, laps: 3, points: vec![[1.0, 0.0, 0.0], [0.0, 2.0, 0.0]] };
        let mut is = vec![21, 1, 1, 2, 3, 4, 1, 2, 3, 4, 5, 6, 7, 8, 3, 0x28, 0x23, 0, 0, 2];
        is.extend([0, 0, 0x80, 0x3F, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0, 0]);
        assert_eq!(old_track(&t, 9000), is);
        assert_eq!(old_progress(1, Progress { passed: 2, done: Some(3) }), [21, 2, 1, 0, 0, 0, 2, 0, 3, 0, 0, 0]);
        assert_eq!(old_stop(1), [21, 3, 1, 0, 0, 0]);
    }

    #[test]
    fn nonsense_from_other_players_breaks_nothing() {
        let mut lan = Lan::new(6);
        lan.start(0, 7);
        lan.run(2.0);
        let good = [sheet().encode(), Report { id: 7, stamp: 0, p: Progress { passed: 60_000, done: Some(1) }, what: What::Racing }.encode(), encode_ask(&oval(3)), old_track(&oval(9), 60_000), old_progress(7, Progress { passed: u16::MAX, done: Some(u32::MAX) }), old_stop(5)];
        for round in 0..60_000 {
            let mut p = good[(lan.chance() * 6.0) as usize].clone();
            for _ in 0..(lan.chance() * 4.0) as usize {
                let at = (lan.chance() * p.len() as f64) as usize;
                p[at] = (lan.chance() * 256.0) as u8;
            }
            if lan.chance() < 0.2 {
                p.truncate((lan.chance() * p.len() as f64) as usize);
            }
            let (to, from) = ((lan.chance() * 6.0) as usize, (lan.chance() * 8.0) as u8);
            let pc = &mut lan.pcs[to];
            pc.talk.hear(lan.now + pc.clock, from, round % 2 == 0, &p);
            assert!(pc.talk.unread.len() <= MOST_UNREAD);
            if round % 8 == 0 {
                lan.step();
                for r in lan.pcs.iter().filter_map(|p| p.talk.run()) {
                    assert!(r.names.len() == r.rows.len() && usize::from(r.slot) < r.rows.len() && r.by < r.rows.len() && r.go_at.is_finite());
                }
                assert!(lan.pcs.iter().all(|p| p.talk.ended.len() <= 64));
            }
        }
        let mut dice = Lan::new(1);
        for _ in 0..200_000 {
            let b: Vec<u8> = (0..(dice.chance() * 60.0) as usize).map(|i| if i == 0 && dice.dice % 2 == 0 { RACE } else if i == 0 { OLD } else { (dice.chance() * 5.0) as u8 }).collect();
            decode(&b);
        }
    }

    #[test]
    fn nobody_wins_with_a_time_that_cannot_be() {
        let seats: Vec<Seat> = (0..3).map(|id| Seat { id, serial: 0 }).collect();
        let mut r = Referee::new(oval(7), seats.clone(), seats[0], seats[0], 0.0, LEAD_MS);
        let word = |passed, done| Report { id: 7, stamp: 0, p: Progress { passed, done }, what: What::Racing };
        r.report(1, &word(18, Some(1)), true, 20_000.0, 20_000.0);
        assert_eq!(r.racers[1].row.p, Progress::default(), "not before the start");
        r.report(1, &word(60_000, Some(1)), true, 90_000.0, 90_000.0);
        assert_eq!(r.racers[1].row.p, Progress { passed: 18, done: None });
        r.report(1, &word(18, Some(1)), true, 100_000.0, 100_000.0);
        assert_eq!(r.racers[1].row.p.done, Some(70_000));
    }

    #[test]
    fn the_six_places_are_on_the_road_apart_and_the_first_two_where_they_were() {
        let t = oval(1);
        let all: Vec<_> = (0..6).map(|s| t.grid(s).0).collect();
        // The straight before the line, driven by FasterMP from the last checkpoint.
        let (a, b) = (OVAL[5], OVAL[0]);
        let long = distance2(a, b);
        let way = [(b[0] - a[0]) / long, (b[1] - a[1]) / long];
        let behind = (6..12).map(|s| t.grid(s).0);
        for (i, p) in all.iter().copied().chain(behind).enumerate() {
            let d = [p[0] - a[0], p[1] - a[1]];
            let (along, beside) = (d[0] * way[0] + d[1] * way[1], d[1] * way[0] - d[0] * way[1]);
            assert!(along > 100.0 && along < long - 5.0, "{i}: {along} of {long}");
            assert!(beside.abs() < if i < 6 { 3.5 } else { 4.0 }, "{i}: {beside} m from the middle");
            for q in (0..i).map(|q| t.grid(q as u8).0) {
                assert!(distance2(p, q) > 5.1, "{p:?} {q:?}");
            }
            if i >= 2 {
                assert!(distance2(p, t.grid(i as u8 - 2).0) > 11.9);
            }
        }
        let h = heading_to(OVAL[0], OVAL[1]);
        let was = |side: f32| [OVAL[0][0] + h.sin() * 8.0 + h.cos() * side, OVAL[0][1] - h.cos() * 8.0 + h.sin() * side];
        for (i, side) in [(0, -2.6), (1, 2.6)] {
            assert!((all[i][0] - was(side)[0]).abs() < 0.01 && (all[i][1] - was(side)[1]).abs() < 0.01);
        }
    }

    #[test]
    fn a_race_without_the_host_is_judged_all_the_same() {
        let mut lan = Lan::new(3);
        let (who, now) = (lan.who(0), lan.now + lan.pcs[0].clock);
        lan.pcs[0].talk.start(now, oval(77), Seat { id: 1, serial: who.seat_of(1).unwrap().serial }, vec![who.seat_of(1).unwrap(), who.seat_of(2).unwrap()], 3, &who);
        lan.finish();
        lan.raced(&[1, 2]);
        assert!(!lan.heard(0, "race goes") && lan.heard(1, "race goes"));
        assert!(lan.heard(0, "need the host"));
    }

    #[test]
    fn opponents_race_along_and_hold_nobody_up() {
        let mut lan = Lan::new(2);
        let (who, now) = (lan.who(0), lan.now + lan.pcs[0].clock);
        lan.pcs[0].talk.start(now, oval(78), who.me, vec![who.me, who.seat_of(1).unwrap()], 5, &who);
        let (id, all) = lan.pcs[0].talk.opponents().expect("some");
        assert_eq!((id, all.len(), all[0].1), (78, 4, 2), "as many as there are places left, behind the players");
        lan.run(35.0);
        let first = Progress { passed: 18, done: Some(4000) };
        lan.pcs[0].talk.opponent(now + 35_000.0, all[0].0, first, false);
        lan.pcs[0].talk.opponent(now + 35_000.0, all[1].0, Progress { passed: 3, done: None }, true);
        lan.run(2.0);
        for pc in &lan.pcs {
            let board = pc.talk.run().expect("they still race").board();
            assert_eq!(board.len(), 6);
            assert_eq!((board[0].0.as_str(), board[0].2.done.is_some(), board[5].1), ("Rico (NPC)", true, How::Out), "{board:?}");
        }
        // Two of them never get anywhere, and the race is over as the players are there.
        lan.finish();
        lan.raced(&[0, 1]);
        assert!(lan.heard(1, "Rico (NPC) won"));
    }

    #[test]
    fn cars_stand_beside_each_other_on_the_line() {
        let t = oval(1);
        for n in [2u8, 3, 4, 6] {
            let all: Vec<_> = (0..12).map(|s| t.line(s, n).0).collect();
            for (i, p) in all.iter().enumerate() {
                assert!(all[..i].iter().all(|q| distance2(*p, *q) > 3.5), "{n}: {i}");
            }
            // The first row is as far from the line for each of them, and its middle is the road's.
            let h = t.line(0, n).1;
            let ahead = |p: [f32; 3]| (OVAL[0][0] - p[0]) * -h.sin() + (OVAL[0][1] - p[1]) * h.cos();
            assert!(all[..usize::from(n)].iter().all(|p| (ahead(*p) - 8.0).abs() < 0.01), "{n}");
            let middle: f32 = all[..usize::from(n)].iter().map(|p| (p[0] - OVAL[0][0]) * h.cos() + (p[1] - OVAL[0][1]) * h.sin()).sum();
            assert!(middle.abs() < 0.05, "{n}: {middle}");
        }
    }

    #[test]
    fn the_oval_is_one_loop_all_turning_one_way() {
        let n = OVAL.len();
        let way = |i: usize| heading_to(OVAL[i % n], OVAL[(i + 1) % n]);
        let turns: Vec<f32> = (0..n).map(|i| crate::motion::wrap(way(i + 1) - way(i))).collect();
        assert!(turns.iter().all(|t| *t < 0.0), "{turns:?}");
        assert!((turns.iter().sum::<f32>() + std::f32::consts::TAU).abs() < 0.01, "{turns:?}");
        (0..n).for_each(|i| assert!(distance2(OVAL[i], OVAL[(i + 1) % n]) > HIT * 4.0));
    }

    #[test]
    fn checkpoints_go_round_and_finish_on_the_line() {
        let t = Track { id: 1, model: 1, laps: 3, points: vec![[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [3.0, 0.0, 0.0]] };
        assert_eq!(t.total(), 12);
        assert_eq!(t.next(0), [1.0, 0.0, 0.0]);
        assert_eq!(t.next(3), [0.0; 3]);
        assert_eq!(t.next(11), [0.0; 3]);
    }

    #[test]
    fn standings_put_the_finished_first_by_time_and_those_who_left_last() {
        let one = |n: &str, how, passed, done| (n.to_string(), how, Progress { passed, done });
        let mut all = vec![one("x", How::Out, 17, None), one("a", How::In, 10, None), one("b", How::Out, 18, Some(90_000)), one("c", How::In, 18, Some(80_000)), one("d", How::Silent, 12, None)];
        standings(&mut all);
        assert_eq!(all.iter().map(|a| a.0.as_str()).collect::<String>(), "cbdax");
        assert_eq!(clock(83_456), "1:23.45");
    }
}
