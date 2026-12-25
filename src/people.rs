use std::collections::{HashMap, HashSet};

use crate::cars::sides::{Hearers, PLAYERS, next_number};
use crate::cars::{Bin, Listener};
use crate::game::{self, Created, Creating, Entity};
use crate::guns::{self, At};
use crate::link::{HOST_ID, Id};
use crate::looks;
use crate::motion::{Beat, Change, LOST, Move, decide, distance, wrap};
use crate::state::State;

pub const TAG: u8 = 5;
const CROWD: u8 = 0;
pub(crate) const HITS: u8 = 1;

pub const MOST_PEOPLE: usize = 30;
const MOST_SENT: usize = 75;
const AROUND: f32 = 130.0;
const AROUND_HOST: f32 = 40.0;
const KEEP: f32 = 1.2;
const FORGET_MS: f64 = 1500.0;
const HELD_UP_MS: f64 = 6000.0;
const GONE_MS: f64 = 5000.0;
const MOST_KNOWN: usize = 400;
const CLOSE: f32 = 40.0;
const WRONG_MS: f64 = 5000.0;
const KNOCK_MS: u32 = 8000;
const FELL_MS: f64 = 40.0;
const ASTRAY: f32 = 4.0;
const FOLLOW_MS: f64 = 2500.0;
const THROWN: f32 = 15.0;
const OWED_MS: f64 = 5000.0;
const MOST_OWED: usize = 60;
const KILL_AGAIN_MS: f64 = 1000.0;
const KILLS: u8 = 5;
const BODY: f32 = 2.0;
const SLOW_MS: f64 = 10_000.0;
const MOST_SLOW: usize = 3;
/// So many people are told of with their whole body, for each friend, when they are this near.
const BODIES: usize = 6;
const BODIES_NEAR: f32 = 25.0;
/// Those who fight come before others, as if they were so much nearer, and so many of them are told of on top.
const FIGHTER: f32 = 0.4;
const MORE_BODIES: usize = 3;
const GUNS_LOOK_MS: f64 = 300.0;
const GUNS_AT_ONCE: usize = 8;
/// Without a word for this long, a copy puts its weapon away.
const GUNS_MS: f64 = 1200.0;
const REPEATS: u8 = 4;
const ASK_AROUND: f32 = 100.0;
/// Those a friend stands beside are looked at this much more often.
const ASK_BESIDE: f32 = 30.0;
const ASK_SOONER: f64 = 3.0;
const ASK_MOST: usize = 10;
pub static ORDERS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Act {
    #[default]
    Up,
    Down,
    Dead,
    Scene(u32),
    Cower,
    Surrender,
    Flee,
    Brawl,
    BrawlYou,
    BrawlWith(Id),
}

const WITH: u32 = 0xFFFF_FF00;

impl Act {
    fn pack(self) -> (u8, u32) {
        match self {
            Act::Up => (0, 0),
            Act::Down => (1, 0),
            Act::Dead => (2, 0),
            Act::Scene(kind) => (3, kind),
            Act::Cower => (4, 0),
            Act::Surrender => (5, 0),
            Act::Flee => (6, 0),
            Act::Brawl => (7, 0),
            Act::BrawlYou => (8, 0),
            Act::BrawlWith(id) => (3, WITH | u32::from(id)),
        }
    }

    fn unpack(n: u8, kind: u32) -> Option<Act> {
        if n == 3 && kind & WITH == WITH {
            return Some(Act::BrawlWith(kind as Id));
        }
        let all = [Act::Up, Act::Down, Act::Dead, Act::Scene(kind), Act::Cower, Act::Surrender, Act::Flee, Act::Brawl, Act::BrawlYou];
        all.get(n as usize).copied().filter(|a| a.pack().1 == kind && *a != Act::Scene(0))
    }

    fn lying(self) -> bool {
        matches!(self, Act::Down | Act::Dead)
    }

    fn posed(self) -> bool {
        matches!(self, Act::Scene(_) | Act::Cower | Act::Surrender | Act::Brawl | Act::BrawlYou | Act::BrawlWith(_))
    }

    fn fight(self) -> bool {
        matches!(self, Act::Brawl | Act::BrawlYou | Act::BrawlWith(_))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Someone {
    pub id: u16,
    pub model: u64,
    pub pos: [f32; 3],
    pub vel: [f32; 2],
    pub heading: f32,
    pub act: Act,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Crowd {
    pub time: u32,
    pub people: Vec<Someone>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub id: u16,
    pub lost: u16,
    pub dead: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hits(pub Vec<Hit>);

const STEPS: f32 = 50.0;
const REACH: f32 = 650.0;
const SPEED: f32 = 10.0;
const TURN: f32 = 128.0 / std::f32::consts::PI;
const HEAD: usize = 18;
const EACH: usize = 24;
const HIT: usize = 5;

fn at<const N: usize>(b: &[u8], from: usize) -> Option<[u8; N]> {
    b.get(from..from + N)?.try_into().ok()
}

impl Crowd {
    pub fn parts(self) -> Vec<Crowd> {
        if self.people.len() <= MOST_PEOPLE {
            return vec![self];
        }
        self.people.chunks(MOST_PEOPLE).zip(self.time..).map(|(p, time)| Crowd { time, people: p.to_vec() }).collect()
    }

    pub fn encode(&self) -> Vec<u8> {
        let middle = self.people.first().map_or([0.0; 3], |p| p.pos);
        let mut b = vec![TAG, CROWD];
        b.extend(self.time.to_le_bytes());
        middle.iter().for_each(|v| b.extend(v.to_le_bytes()));
        let near = |p: &&Someone| p.pos.iter().zip(middle).all(|(a, b)| (a - b).abs() < REACH);
        for p in self.people.iter().filter(near).take(MOST_PEOPLE) {
            b.extend(p.id.to_le_bytes());
            b.extend(p.model.to_le_bytes());
            p.pos.iter().zip(middle).for_each(|(a, m)| b.extend((((a - m) * STEPS).round() as i16).to_le_bytes()));
            b.extend(p.vel.map(|v| (v * SPEED).round() as i8 as u8));
            let (act, kind) = p.act.pack();
            b.extend([(wrap(p.heading) * TURN).round() as i32 as u8, act]);
            b.extend(kind.to_le_bytes());
        }
        b
    }

    pub fn decode(b: &[u8]) -> Option<Crowd> {
        let rest = b.get(HEAD..)?;
        if b[..2] != [TAG, CROWD] || rest.len() % EACH != 0 || rest.len() / EACH > MOST_PEOPLE {
            return None;
        }
        let mut middle = [0.0f32; 3];
        for (i, m) in middle.iter_mut().enumerate() {
            *m = f32::from_le_bytes(at(b, 6 + i * 4)?);
            if !(m.abs() <= 50_000.0) {
                return None;
            }
        }
        let mut people = Vec::new();
        for p in rest.chunks_exact(EACH) {
            let mut pos = middle;
            for (i, v) in pos.iter_mut().enumerate() {
                *v += f32::from(i16::from_le_bytes(at(p, 10 + i * 2)?)) / STEPS;
            }
            people.push(Someone {
                id: u16::from_le_bytes(at(p, 0)?),
                model: u64::from_le_bytes(at(p, 2)?),
                pos,
                vel: [p[16], p[17]].map(|v| f32::from(v as i8) / SPEED),
                heading: f32::from(p[18] as i8) / TURN,
                act: Act::unpack(p[19], u32::from_le_bytes(at(p, 20)?))?,
            });
        }
        people.iter().all(|p| p.id != 0 && p.model != 0).then_some(Crowd { time: u32::from_le_bytes(at(b, 2)?), people })
    }
}

impl Hits {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = vec![TAG, HITS];
        for h in self.0.iter().take(MOST_PEOPLE) {
            b.extend(h.id.to_le_bytes());
            b.extend(h.lost.to_le_bytes());
            b.push(h.dead.into());
        }
        b
    }

    pub fn decode(b: &[u8]) -> Option<Hits> {
        let rest = b.strip_prefix(&[TAG, HITS])?;
        if rest.len() % HIT != 0 || rest.len() / HIT > MOST_PEOPLE || rest.chunks_exact(HIT).any(|h| h[4] > 1) {
            return None;
        }
        let one = |h: &[u8]| Hit { id: u16::from_le_bytes([h[0], h[1]]), lost: u16::from_le_bytes([h[2], h[3]]), dead: h[4] == 1 };
        Some(Hits(rest.chunks_exact(HIT).map(one).collect()))
    }
}

#[derive(Default)]
pub struct Sender {
    ids: HashMap<Entity, Known>,
    next: u16,
    pub police_only: bool,
    pub skip_police: bool,
    pub held: Vec<Entity>,
    pub sent: usize,
    pub hurt: u32,
    pub last_hit: String,
    pub acts: [u32; 9],
    pub friends: Vec<(Id, Entity)>,
    pub me: Id,
    hearers: Hearers,
    to_read: Vec<Entity>,
    owed: Vec<(Hit, f64, Id)>,
    owed_pace: crate::cars::Every,
    pub left_out: [usize; 3],
    pub bodies: usize,
    close: HashSet<Entity>,
    /// Others than the police who are told of too, by one who only tells of the police: those of this player's own
    /// story who fight a player.
    pub also: HashMap<Entity, f64>,
    pub only_also: bool,
    guns_pace: guns::Pace,
}

#[derive(Default)]
struct Known {
    id: u16,
    model: u64,
    human: bool,
    pos: [f32; 3],
    vel: [f32; 3],
    at: f64,
    sent: u8,
    limp: bool,
    act: Act,
    asked_at: f64,
    lost: [u16; PLAYERS],
    dead: bool,
    fell: Option<[f32; 3]>,
    killed: (f64, u8),
    look: looks::Telling,
    gun: guns::Real,
}

const HURT_AROUND: f32 = 60.0;
/// The story's own people don't lie there at once as others do, so nobody has to come near for them to die.
const STORY_AROUND: f32 = 300.0;

impl Sender {
    pub fn police(mut self) -> Self {
        self.police_only = true;
        self
    }

    pub fn look(&mut self, now: f64, me: Entity, friends: &[Listener], not: &[Entity], full: bool) -> Vec<(Id, Crowd)> {
        let id = self.me;
        self.ids.retain(|_, k| crate::cars::sides::is_from(k.id, id));
        if self.hearers.news(now, friends) {
            self.ids.values_mut().for_each(|k| k.look.say_again());
        }
        let owed = &self.owed;
        self.ids.values_mut().filter(|k| k.fell.is_some() && !owed.iter().any(|o| o.0.dead && o.0.id == k.id)).for_each(|k| k.fell = None);
        let here = game::position(me);
        let mut lists: Vec<Vec<(f32, Entity)>> = vec![Vec::new(); friends.len()];
        self.left_out = [0; 3];
        for e in game::peds() {
            if e == me || not.contains(&e) {
                continue;
            }
            let (was_sent, body, fell) = self.ids.get(&e).map_or((0, false, None), |k| (k.sent, k.dead || k.fell.is_some(), k.fell.filter(|_| !k.dead)));
            let pos = fell.unwrap_or_else(|| game::position(e));
            let to_host = distance(pos, here);
            let ranks: Vec<Option<f32>> = friends.iter().map(|f| rank(distance(pos, f.at), to_host, was_sent & Hearers::mask(f.id) != 0).map(|r| if body { r / BODY } else { r })).collect();
            if ranks.iter().all(Option::is_none) {
                self.ids.get_mut(&e).into_iter().for_each(|k| k.sent = 0);
                continue;
            }
            if !self.ids.contains_key(&e) {
                let ids = &self.ids;
                let id = next_number(self.me, &mut self.next, |n| ids.values().any(|k| k.id == n));
                self.ids.insert(e, Known { id, model: game::model(e), human: game::human(e), pos, at: now, ..Known::default() });
            }
            let k = self.ids.get_mut(&e).expect("just put there");
            k.step(pos, now);
            k.sent = 0;
            let rides = k.human && game::in_vehicle(e);
            self.left_out[0] += usize::from(rides);
            self.left_out[1] += usize::from(!k.human);
            if k.human && k.model != 0 && !rides && (if self.police_only { self.also.contains_key(&e) || !self.only_also && game::police(e) } else { !self.skip_police || !game::police(e) }) {
                lists.iter_mut().zip(ranks).for_each(|(l, r)| l.extend(r.map(|r| (r, e))));
            }
        }
        self.ids.retain(|_, k| now - k.at < GONE_MS);
        self.left_out[2] = lists.iter().map(|l| l.len().saturating_sub(MOST_SENT)).max().unwrap_or(0);
        lists.iter_mut().for_each(nearest);
        let mut near: Vec<(f32, Entity)> = lists.iter().flatten().copied().collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut seen = HashSet::new();
        near.retain(|n| seen.insert(n.1));
        self.sent = near.len();
        self.ask(now, me, here, &near, full);
        self.to_read = near.iter().map(|n| n.1).collect();
        for (f, list) in friends.iter().zip(&lists) {
            list.iter().for_each(|(_, e)| self.ids.get_mut(e).expect("just seen").sent |= Hearers::mask(f.id));
        }
        self.bodies = 0;
        let told: HashMap<Entity, Someone> = near.into_iter().map(|(_, e)| (e, self.someone(e))).collect();
        lists.into_iter().zip(friends).map(|(list, f)| {
            let people = list.into_iter().map(|(_, e)| {
                let s = told[&e].clone();
                Someone { act: if s.act == Act::BrawlWith(f.id) { Act::BrawlYou } else { s.act }, ..s }
            });
            (f.id, Crowd { time: now as u32, people: people.collect() })
        }).collect()
    }

    #[cfg(test)]
    fn tell_one(&mut self, now: f64, me: Entity, friend: [f32; 3]) -> Crowd {
        self.look(now, me, &[Listener { id: 1, at: friend, beside: true }], &[], true).remove(0).1
    }

    fn someone(&mut self, e: Entity) -> Someone {
        let k = self.ids.get_mut(&e).expect("just seen");
        let limp = game::limp(e);
        let still = k.vel[0].hypot(k.vel[1]) < 0.3;
        k.dead = game::dead(e);
        let act = if k.dead || k.fell.is_some() {
            self.bodies += 1;
            Act::Dead
        } else if self.held.contains(&e) {
            Act::Down
        } else if limp && k.limp || still && game::knocked_out(e) {
            Act::Down
        } else if !still && matches!(k.act, Act::Scene(_)) {
            Act::Up
        } else {
            k.act
        };
        k.limp = limp;
        self.acts[act.pack().0 as usize] += 1;
        Someone { id: k.id, model: k.model, pos: k.pos, vel: [k.vel[0], k.vel[1]], heading: game::heading(e), act }
    }

    fn ask(&mut self, now: f64, me: Entity, here: [f32; 3], near: &[(f32, Entity)], full: bool) {
        let mut turn: Vec<(f64, Entity)> = near.iter().map(|(far, e)| (*far, &self.ids[e], *e)).filter(|(_, k, _)| !k.dead)
            .map(|(far, k, e)| ((now - k.asked_at) * if far < ASK_BESIDE { ASK_SOONER } else { 1.0 }, e)).collect();
        turn.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, e) in turn.into_iter().take(if full { ASK_MOST * near.len().div_ceil(MOST_SENT).clamp(1, 2) } else { 0 }) {
            let k = self.ids.get_mut(&e).expect("just seen");
            (k.asked_at, k.act) = (now, if distance(k.pos, here) < ASK_AROUND { up_to(e, me, &self.friends) } else { Act::Up });
        }
    }

    fn read_looks(&mut self, now: f64) {
        let near = std::mem::take(&mut self.to_read);
        if !looks::on() {
            return;
        }
        let unread: Vec<Entity> = near.into_iter().filter(|e| self.ids.get(e).is_some_and(|k| k.look.unread(now))).take(looks::READ_AT_ONCE).collect();
        for e in unread.into_iter().filter(|e| game::alive(*e)) {
            let k = self.ids.get_mut(&e).expect("just seen");
            k.look.read(now, looks::of(e, k.model));
        }
    }

    pub fn looks_in_turn(&mut self, now: f64, whose: u8) -> Option<looks::Keys> {
        if self.to_read.is_empty() || !crate::turns::may(crate::turns::Job::Clothes) {
            return None;
        }
        self.looks(now, whose)
    }

    pub fn looks(&mut self, now: f64, whose: u8) -> Option<looks::Keys> {
        self.read_looks(now);
        looks::tell(now, whose, self.ids.values_mut().filter(|k| k.sent != 0).map(|k| (k.id, k.model, &mut k.look)))
    }

    /// Whose bodies are told in full: those nearest to each friend, and for whom it is.
    pub fn closest(&mut self, friends: &[Listener]) -> Vec<(u16, Entity, u8)> {
        let mut out: Vec<(u16, Entity, u8)> = Vec::new();
        for f in friends {
            let bit = Hearers::mask(f.id);
            let near = self.ids.iter().filter(|(_, k)| k.sent & bit != 0 && !k.dead && !k.limp && k.fell.is_none() && !k.act.lying())
                // One of them already stays so for a little longer, or two would take turns.
                .map(|(e, k)| (distance(k.pos, f.at) * if self.close.contains(e) { 0.8 } else { 1.0 } * if k.fights() { FIGHTER } else { 1.0 }, k.id, *e));
            let mut near: Vec<(f32, u16, Entity)> = near.filter(|n| n.0 < BODIES_NEAR).collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            let most = BODIES + near.iter().filter(|n| self.ids[&n.2].fights()).count().min(MORE_BODIES);
            for (_, id, e) in near.into_iter().take(most).filter(|n| game::alive(n.2)) {
                match out.iter_mut().find(|o| o.1 == e) {
                    Some(o) => o.2 |= bit,
                    None => out.push((id, e, bit)),
                }
            }
        }
        self.close = out.iter().map(|o| o.1).collect();
        out
    }

    /// What those near a friend hold, whom they aim at and when they shoot. Every frame, as a shot is only seen in one.
    pub fn armed(&mut self, now: f64, me: Entity, friends: &[Listener]) -> Vec<(Id, guns::Told)> {
        let near = |k: &Known, f: &Listener| k.sent & Hearers::mask(f.id) != 0 && !k.dead && k.fell.is_none() && distance(k.pos, f.at) < guns::NEAR;
        let any_near = |k: &Known| friends.iter().any(|f| near(k, f));
        let mut due: Vec<(f64, Entity)> = self.ids.iter().filter(|(_, k)| now - k.gun.looked_at >= GUNS_LOOK_MS && any_near(k)).map(|(e, k)| (k.gun.looked_at, *e)).collect();
        due.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, e) in due.into_iter().take(GUNS_AT_ONCE) {
            let g = &mut self.ids.get_mut(&e).expect("just seen").gun;
            g.looked_at = now;
            let there = game::alive(e) && !game::dead(e) && !game::limp(e);
            let weapon = if there { crate::moves::held(e) } else { 0 };
            if weapon != std::mem::replace(&mut g.weapon, weapon) {
                g.gun = weapon != 0 && crate::moves::fires(weapon);
            }
            let players = [(self.me, me)].into_iter().chain(self.friends.iter().copied());
            g.fights = if weapon == 0 { None } else { players.into_iter().find(|p| game::fights(e, p.1)).map(|p| p.0) };
        }
        let (mut any, mut shot) = (false, false);
        for (e, k) in self.ids.iter_mut().filter(|(_, k)| k.gun.weapon != 0) {
            if any_near(k) {
                any = true;
                shot |= k.gun.gun && game::alive(*e) && k.gun.shot(now, game::shooting(*e));
            } else {
                k.gun = k.gun.gone();
            }
        }
        if !self.guns_pace.due(now, any, shot) {
            return Vec::new();
        }
        friends.iter().map(|f| {
            let mut all: Vec<(f32, &Known)> = self.ids.values().filter(|k| k.gun.weapon != 0 && near(k, f)).map(|k| (distance(k.pos, f.at) * if k.fights() { FIGHTER } else { 1.0 }, k)).collect();
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            let all = all.into_iter().take(guns::MOST).map(|(_, k)| {
                let at = match k.gun.fights.filter(|_| k.gun.aims(now, k.vel[0].hypot(k.vel[1]))) {
                    None => At::Nobody,
                    Some(id) if id == f.id => At::You,
                    Some(id) if id == self.me => At::Me,
                    Some(id) => At::Another(id),
                };
                guns::Armed { id: k.id, weapon: k.gun.weapon, at, shots: k.gun.shots }
            }).collect();
            (f.id, guns::Told { time: now as u32, police: self.police_only, all })
        }).collect()
    }

    pub fn id_of(&self, e: Entity) -> Option<u16> {
        self.ids.get(&e).filter(|k| k.sent != 0).map(|k| k.id)
    }
    /// Somebody new is player `id`: what the one before dealt out isn't theirs.
    pub fn new_player(&mut self, id: Id) {
        if let Some(at) = Some(usize::from(id)).filter(|i| *i < PLAYERS) {
            self.ids.values_mut().for_each(|k| k.lost[at] = 0);
            // Whom they killed is dead, whoever plays there now.
            self.owed.retain(|o| o.2 != id || o.0.dead);
            self.owed.iter_mut().filter(|o| o.2 == id).for_each(|o| o.0.lost = 0);
        }
    }

    pub fn with_id(&self, id: u16) -> Option<Entity> {
        self.ids.iter().find(|(_, k)| k.id == id).map(|(e, _)| *e)
    }

    pub fn hit(&mut self, from: Id, hits: &Hits, now: f64) {
        if usize::from(from) >= PLAYERS {
            return;
        }
        for h in &hits.0 {
            let room = self.owed.len() < MOST_OWED && self.ids.values().any(|k| k.id == h.id);
            match self.owed.iter_mut().find(|o| o.0.id == h.id && o.2 == from) {
                Some((o, at, _)) => (o.lost, o.dead, *at) = (o.lost.max(h.lost), o.dead || h.dead, now),
                None if room => self.owed.push((*h, now, from)),
                None => continue,
            }
            if h.dead
                && let Some((e, k)) = self.ids.iter_mut().find(|(_, k)| k.id == h.id && k.fell.is_none() && !k.dead)
                && game::alive(*e) && !game::in_vehicle(*e)
            {
                let story = game::in_story(*e);
                crate::arms::told("killed by the friend", &format!("id {}, by player {from}, the story's {story}", h.id));
                (k.fell, k.killed) = ((!story).then_some(k.pos), (f64::MIN, 0));
            }
        }
    }

    pub fn settle(&mut self, now: f64, me: Entity) {
        let ids = &self.ids;
        let waits = |id: u16| ids.values().any(|k| k.id == id && k.fell.is_some() && k.killed.1 < KILLS && now - k.at < GONE_MS);
        self.owed.retain(|o| now - o.1 < OWED_MS || o.0.dead && waits(o.0.id));
        if self.owed.is_empty() || !self.owed_pace.may(now, 30.0) {
            return;
        }
        let here = game::position(me);
        let ids = &mut self.ids;
        self.owed.retain(|(h, _, by)| ids.iter().find(|(_, k)| k.id == h.id).is_some_and(|(e, k)| h.dead && now - k.killed.0 < KILL_AGAIN_MS || game::alive(*e) && !game::dead(*e) && (h.dead || h.lost > k.lost[usize::from(*by)])));
        for i in 0..self.owed.len() {
            let (h, _, by) = self.owed[i];
            let Some((e, k)) = ids.iter_mut().find(|(_, k)| k.id == h.id) else { continue };
            if h.dead && now - k.killed.0 < KILL_AGAIN_MS {
                continue;
            }
            if game::in_vehicle(*e) {
                k.fell = None;
                continue;
            }
            let far = distance(game::position(*e), here);
            if far > HURT_AROUND && (k.fell.is_some() || far > STORY_AROUND) {
                if h.dead {
                    k.killed.0 = now;
                }
                continue;
            }
            let story = game::in_story(*e);
            if far > HURT_AROUND && !story || story && !game::no_friend(*e, me) || !game::hurtable(*e) || !game::still(*e) {
                continue;
            }
            let more = k.owes(by, h.lost);
            self.hurt += 1;
            let before = game::health(*e);
            let friend = self.friends.iter().find(|f| f.0 == by).map(|f| f.1);
            let gap = friend.filter(|f| game::alive(*f)).map(|f| distance(game::position(f), game::position(*e)));
            let harm = |by: u16, reach: f32| match friend.filter(|_| gap.is_some_and(|g| g < reach)) {
                Some(f) if !game::in_vehicle(f) => game::hurt_by(*e, by, f),
                _ => game::hurt(*e, by),
            };
            if h.dead && story {
                // The story counts who fell and by whom, so it is harm that ends them, as a shot would.
                harm(before.max(1000), STORY_AROUND);
                k.killed = (now, k.killed.1 + 1);
                crate::arms::told("the story's own, killed by the friend", &format!("id {}, {far:.0} m off, hp {before} -> {}", h.id, game::health(*e)));
            } else if h.dead {
                game::kill(*e);
                k.killed = (now, k.killed.1 + 1);
                if k.fell.is_some() {
                    return;
                }
            } else {
                harm(more, 40.0);
                self.last_hit = format!("id {} hp {before} -> {} (-{more}), friend {gap:.1?} m away", h.id, game::health(*e));
            }
            self.owed.swap_remove(i);
            return;
        }
    }
}

impl Known {
    fn fights(&self) -> bool {
        self.gun.fights.is_some() || self.act.fight()
    }

    fn step(&mut self, pos: [f32; 3], now: f64) {
        let dt = ((now - self.at) / 1000.0) as f32;
        if dt > 0.01 {
            let v: [f32; 3] = std::array::from_fn(|i| (pos[i] - self.pos[i]) / dt);
            self.vel = if dt > 1.0 || distance(v, [0.0; 3]) > 12.0 { [0.0; 3] } else { v };
        }
        (self.pos, self.at) = (pos, now);
    }

    fn owes(&mut self, by: Id, lost: u16) -> u16 {
        let mine = &mut self.lost[usize::from(by)];
        let more = lost.saturating_sub(*mine);
        *mine += more;
        more
    }
}

fn up_to(e: Entity, me: Entity, friends: &[(Id, Entity)]) -> Act {
    if game::surrendering(e) {
        Act::Surrender
    } else if game::cowering(e) {
        Act::Cower
    } else if game::fleeing(e) {
        Act::Flee
    } else if game::brawling(e, me) {
        Act::Brawl
    } else if let Some((id, _)) = friends.iter().find(|f| game::brawling(e, f.1)) {
        Act::BrawlWith(*id)
    } else {
        match game::scene(e) {
            0 => Act::Up,
            kind => Act::Scene(kind),
        }
    }
}

fn rank(to_friend: f32, to_host: f32, sent: bool) -> Option<f32> {
    let more = if sent { KEEP } else { 1.0 };
    (to_friend < AROUND * more || to_host < AROUND_HOST * more).then_some(to_friend / more)
}

fn nearest<T>(near: &mut Vec<(f32, T)>) {
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(MOST_SENT);
}

fn pace(speed: f32) -> f32 {
    if speed < 2.2 { (0.31 + (speed - 0.86) * 0.83).clamp(0.2, 1.0) } else if speed < 5.0 { 2.0 } else { 3.0 }
}

#[derive(Clone, Copy, Default)]
struct Posed {
    act: Act,
    tries: u8,
    at: f64,
    seen: f64,
    ending: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    Scene(u32),
    Spot(u32),
    Cower,
    Surrender,
    Brawl,
    GiveUp,
}

const COWER_MS: u32 = 4000;
const HOLD_MS: f64 = 700.0;

impl Posed {
    fn wanted(&mut self, now: f64, act: Act, speed: f32) -> Act {
        if act == self.act {
            self.seen = now;
        }
        let gap = act == Act::Up && matches!(self.act, Act::Scene(_)) && speed < 0.3 && now - self.seen < HOLD_MS;
        if gap { self.act } else { act }
    }

    fn next(&self, now: f64, holds: bool) -> Option<Order> {
        let waited = now - self.at;
        let missed = waited > 2500.0 && !holds;
        match (self.act, self.tries) {
            (Act::Scene(kind), 0) => Some(Order::Scene(kind)),
            (Act::Scene(kind), 1) if missed => Some(Order::Spot(kind)),
            (Act::Scene(_), 2) if missed => Some(Order::GiveUp),
            (Act::Surrender, 0) => Some(Order::Surrender),
            (Act::Surrender, 1) if missed => Some(Order::Surrender),
            (Act::Surrender, 2) if missed => Some(Order::Cower),
            (Act::Surrender, 3..) | (Act::Cower, _) if self.tries == 0 || waited > 3000.0 => Some(Order::Cower),
            (Act::Brawl | Act::BrawlYou, _) if self.tries == 0 || waited > 20_000.0 => Some(Order::Brawl),
            _ => None,
        }
    }

    fn told(&mut self, now: f64) {
        (self.at, self.tries) = (now, (self.tries + 1).min(9));
    }
}

pub type Figures<'a> = &'a dyn Fn(Id) -> Option<Entity>;

fn rival(act: Act, other: Option<Entity>, busy: bool, player: Entity) -> Option<Entity> {
    match act {
        Act::Brawl | Act::BrawlWith(_) => other.filter(|_| !busy),
        Act::BrawlYou => Some(player),
        _ => None,
    }
}

#[derive(Default)]
pub struct Health {
    last: Option<u16>,
    pub lost: u16,
    pub dead: bool,
}

impl Health {
    pub fn see(&mut self, hp: u16, most: u16, dead: bool) -> bool {
        let before = match self.last {
            Some(0) => most,
            Some(v) => v,
            None => hp,
        };
        self.last = Some(hp);
        let less = if hp > 0 { before.saturating_sub(hp) } else { 0 };
        self.lost = self.lost.saturating_add(less);
        let died = dead && !self.dead;
        self.dead = dead;
        less > 0 || died
    }

    /// The same of one who lies there: only what this player does counts then, not what the fall did.
    fn lies(&mut self, hp: u16, by_player: bool, died: bool) -> bool {
        let less = self.last.filter(|_| by_player && hp > 0).map_or(0, |v| v.saturating_sub(hp));
        self.last = Some(hp).filter(|h| *h > 0);
        self.lost = self.lost.saturating_add(less);
        let news = died && !self.dead;
        self.dead |= died;
        less > 0 || news
    }

    pub fn start_over(&mut self) {
        (self.last, self.dead) = (None, false);
    }
}

#[derive(Default)]
/// Told a few times, as each may be lost. That somebody died is told for longer: the line may be gone for a while, and
/// they would live on over there.
pub struct Reports(HashMap<u16, (Id, Hit, u8, f64)>);
const KILL_REPEATS: u8 = REPEATS + 9;

impl Reports {
    pub fn add(&mut self, to: Id, h: Hit) {
        self.0.insert(h.id, (to, h, if h.dead { KILL_REPEATS } else { REPEATS }, 0.0));
    }

    /// A new line to player `to`, who counts from nothing again. `same`: it is still the game they were in before, so
    /// whoever was killed there just before the line broke, or while it was gone, is told of again.
    pub fn forget(&mut self, to: Id, same: bool) {
        self.0.retain(|_, r| r.0 != to || same && r.1.dead);
        self.0.values_mut().filter(|r| r.0 == to).for_each(|(_, h, left, next)| (h.lost, *left, *next) = (0, KILL_REPEATS, 0.0));
    }

    pub fn due(&mut self, now: f64) -> Vec<(Id, Hits)> {
        let mut out: Vec<(Id, Hits)> = Vec::new();
        self.0.retain(|_, (to, h, left, next)| {
            let i = out.iter().position(|o| o.0 == *to).unwrap_or(out.len());
            if now >= *next && out.get(i).is_none_or(|o| o.1.0.len() < MOST_PEOPLE) {
                if i == out.len() {
                    out.push((*to, Hits::default()));
                }
                out[i].1.0.push(*h);
                let done = if h.dead { KILL_REPEATS } else { REPEATS } - *left;
                (*left, *next) = (*left - 1, now + if done + 1 < REPEATS { 600.0 } else { 2000.0 });
            }
            *left > 0
        });
        out
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Doing {
    Nothing,
    Walking,
    Standing,
    Lying,
    Posing,
    Aiming,
}

#[derive(Default)]
struct Lie {
    since: Option<f64>,
    at: f64,
    times: u32,
    dead: bool,
    fell: bool,
    first: bool,
    pushed: f64,
    due: Option<f64>,
}

struct Shown {
    from: Id,
    lost: bool,
    who: Someone,
    heard: f64,
    /// When it was told, by the even beat of the host, and what had changed since the time before.
    came: f64,
    stamp: u32,
    change: Change,
    nudged: f64,
    /// The game draws them as the host's does, by [`crate::pose`].
    posed_whole: bool,
    feedback: crate::exact::Feedback,
    since: f64,
    look: Option<u32>,
    entity: Option<Entity>,
    tries: u32,
    retry_at: f64,
    moved_at: f64,
    made_at: f64,
    looked_at: f64,
    doing: Doing,
    posed: Posed,
    order: (f64, f32, f32),
    lying: (bool, bool),
    lie: Lie,
    wrong_since: Option<f64>,
    health: Health,
    unseen: bool,
    guns: Option<(guns::Armed, f64)>,
    gunner: crate::moves::Gunner,
}

struct Making {
    id: u16,
    model: u64,
    since: f64,
    what: Creating,
    look: Option<u32>,
}

const MOST_ON: usize = 8;
const ON_NEAR: f32 = 50.0;
const ON_MS: f64 = 30_000.0;
const ON_MOST_MS: f64 = 60_000.0;
const ON_WAIT_MS: f64 = 500.0;
const ON_SAME: f32 = 4.0;
const LAID_AROUND: f32 = HURT_AROUND - 5.0;
const LAID_MS: f64 = 1000.0;
const UNSEEN_MS: f64 = 3000.0;

/// Someone the host's game took away beside this player, who walks on here (FasterMP hands them to the game
/// that still sees them, npcs.rs, GPL-3.0-or-later). They stay this mod's and go into the bin in the end: the
/// game's own people are hidden here, and deleting one of those crashed it.
struct On {
    id: u16,
    model: u64,
    entity: Entity,
    since: f64,
}

struct Left {
    act: Act,
    walking: bool,
    lying: bool,
    speed: f32,
    far: f32,
}

impl Left {
    fn strolls(&self) -> bool {
        self.act == Act::Up && self.walking && !self.lying && (0.5..2.2).contains(&self.speed) && self.far < ON_NEAR
    }
}

fn on_over(age: f64, far: f32, seen: bool) -> bool {
    age > ON_MOST_MS || far > 2.0 * ON_NEAR || !seen && (age > ON_MS || far > 1.4 * ON_NEAR)
}

/// Longer than anyone's number stays theirs once nobody is near them.
/// Whoever has the real one counts for as long as they live: who comes back into view meanwhile isn't begun anew.
const DEALT_MS: f64 = 600_000.0;

#[derive(Default)]
pub struct Walkers {
    people: HashMap<u16, Shown>,
    pub held: Vec<Entity>,
    on: Vec<On>,
    on_look: crate::cars::Every,
    on_pace: crate::cars::Every,
    sources: [Source; PLAYERS],
    pace: crate::cars::Pace,
    fells: crate::cars::Every,
    next_at: f64,
    making: Vec<Making>,
    reports: Reports,
    /// What was dealt to each, by their number, and when last.
    dealt: HashMap<u16, (u16, f64)>,
    own: Own,
    looks: looks::Heard,
    trust: looks::Trust,
    pub keep_own: bool,
    pub keep_police: bool,
    pub quiet: bool,
    pub silent: u8,
    ran: f64,
    guns_at: [u32; PLAYERS],
}

#[derive(Clone, Copy, Default)]
struct Source {
    time: u32,
    heard: f64,
    spoke: f64,
    beat: Beat,
}

impl Walkers {
    /// A new line to player `id`: what was dealt to their people counts from nothing again, as it does there.
    pub fn new_player(&mut self, id: Id, same: bool) {
        self.dealt.retain(|n, _| !crate::cars::sides::is_from(*n, id));
        self.people.values_mut().filter(|s| s.from == id).for_each(|s| s.health.lost = 0);
        self.reports.forget(id, same);
    }

    pub fn keeping_own(mut self) -> Self {
        self.keep_own = true;
        self
    }

    pub fn hear_from(&mut self, from: Id, mut c: Crowd, now: f64, full: bool) {
        let Some(source) = self.sources.get_mut(usize::from(from)) else { return };
        if !full {
            for w in &mut c.people {
                w.act = match w.act {
                    Act::Down | Act::Dead => Act::Down,
                    Act::Flee => Act::Flee,
                    _ => Act::Up,
                };
            }
        }
        if c.time <= source.time && source.time - c.time < 5000 {
            return;
        }
        let came = source.beat.came(c.time, now);
        (source.time, source.heard, source.spoke) = (c.time, now, now);
        for who in c.people {
            let room = self.people.len() < MOST_KNOWN;
            match self.people.get_mut(&who.id) {
                Some(s) if s.from == from && s.who.model == who.model => {
                    let told = |w: &Someone| ([w.vel[0], w.vel[1], 0.0], w.heading);
                    s.change.told(told(&s.who), told(&who), c.time.saturating_sub(s.stamp) as f32 / 1000.0);
                    (s.who, s.heard, s.came, s.stamp) = (who, now, came, c.time);
                }
                Some(_) => {}
                None if !room => {}
                None => {
                    let id = who.id;
                    let mut s = Shown::new(from, who, now);
                    // Whoever has the real one counts all that was ever told of it, so a copy made anew goes on from there.
                    s.health.lost = self.dealt.get(&id).filter(|d| now - d.1 < DEALT_MS).map_or(0, |d| d.0);
                    self.people.insert(id, s);
                }
            }
        }
    }

    pub fn hear_guns(&mut self, from: Id, t: &guns::Told, now: f64) {
        let Some(last) = self.guns_at.get_mut(usize::from(from)) else { return };
        if t.time < *last && *last - t.time < 5000 {
            return;
        }
        *last = t.time;
        for a in &t.all {
            if let Some(s) = self.people.get_mut(&a.id).filter(|s| s.from == from) {
                s.guns = Some((*a, now));
            }
        }
    }

    pub fn hear_looks(&mut self, k: &looks::Keys, now: f64) {
        self.looks.hear(k, now);
    }

    pub fn active(&self, now: f64) -> bool {
        self.sources.iter().any(|s| s.time != 0 && now - s.heard < FORGET_MS)
    }

    pub fn held_up(&self, now: f64) -> bool {
        let s = self.sources[usize::from(HOST_ID)];
        s.time != 0 && (700.0..HELD_UP_MS).contains(&(now - s.spoke))
    }

    pub fn slept(&mut self, ms: f64) {
        self.sources.iter_mut().for_each(|s| s.heard += ms);
        self.people.values_mut().for_each(|s| (s.heard, s.came) = (s.heard + ms, s.came + ms));
    }

    pub fn gaps(&self) -> Vec<f32> {
        let there = self.people.values().filter_map(|s| s.entity.filter(|e| game::alive(*e)).map(|e| (e, s.who.pos)));
        there.map(|(e, p)| distance(game::position(e), p)).collect()
    }

    pub fn stay(&self) -> (usize, usize) {
        (self.people.values().filter(|s| s.entity.is_some() && s.lying.1).count(), self.own.story.len())
    }

    pub fn count(&self) -> (usize, usize) {
        (self.people.values().filter(|s| s.entity.is_some()).count(), self.people.len())
    }

    pub fn busy(&self, now: f64) -> bool {
        self.making.iter().filter(|m| now - m.since < SLOW_MS).count() >= 2 || self.making.len() > MOST_SLOW
    }

    pub fn hits(&mut self, now: f64) -> Vec<(Id, Hits)> {
        self.reports.due(now)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run(&mut self, now: f64, me: Entity, ahead: [f32; 3], figures: Figures, not: &[Entity], wait: bool, bin: &mut Bin) {
        let here = game::position(me);
        let since = now - std::mem::replace(&mut self.ran, now);
        if self.quiet {
            self.slept(since.clamp(0.0, 250.0));
            self.people.values_mut().for_each(|s| s.who.vel = [0.0; 2]);
        } else if self.silent != 0 {
            for s in self.people.values_mut().filter(|s| self.silent & Hearers::mask(s.from) != 0) {
                s.heard += since.clamp(0.0, 250.0);
                s.who.vel = [0.0; 2];
            }
        }
        self.walk_on(now, here, bin);
        self.collect(now, bin);
        for s in self.people.values_mut() {
            s.come_out(now);
            if s.entity.is_some_and(|e| self.held.contains(&e)) {
                continue;
            }
            if s.drive(now, me, here, figures, &mut self.fells, bin) {
                self.reports.add(s.from, Hit { id: s.who.id, lost: s.health.lost, dead: s.health.dead });
                self.dealt.retain(|_, d| now - d.1 < DEALT_MS);
                self.dealt.insert(s.who.id, (s.health.lost, now));
            }
            if std::mem::take(&mut s.lost)
                && let Some(e) = s.entity.take()
            {
                bin.add(e, false);
                s.retry_at = now + 500.0;
            }
        }
        self.check_look(now);
        let active = self.active(now);
        if active {
            if !self.keep_own {
                game::no_own_people();
            }
            if !wait {
                self.start(now, ahead, here);
            }
        }
        let made = |e| self.people.values().any(|s| s.entity == Some(e)) || self.on.iter().any(|o| o.entity == e);
        let others: Vec<Entity> = (0..PLAYERS as Id).filter_map(figures).collect();
        let (keep, police) = (self.keep_own, self.keep_police);
        self.own.run(now, active && !keep, here, |e| e == me || others.contains(&e) || not.contains(&e) || made(e) || police && game::police(e));
    }

    fn check_look(&mut self, now: f64) {
        let Some(s) = self.people.values_mut().find(|s| s.look.is_some() && now - s.made_at > 2000.0) else { return };
        let (Some(key), Some(e)) = (s.look.take(), s.entity) else { return };
        if game::alive(e)
            && let Some(wears) = looks::of(e, s.who.model)
        {
            self.trust.seen(s.who.model, key, wears);
        }
    }

    pub fn id_of(&self, e: Entity) -> Option<u16> {
        self.people.iter().find(|(_, s)| s.entity == Some(e)).map(|(id, _)| *id)
    }
    pub fn with_id(&self, id: u16) -> Option<Entity> {
        self.people.get(&id)?.entity
    }

    /// Who may be shown as the host's game draws them, of those it tells that of.
    pub fn posed(&self, now: f64, told: impl Fn(crate::pose::Who) -> bool) -> Vec<crate::pose::Shown> {
        self.people.iter().filter(|(id, _)| told(crate::pose::person(**id))).filter_map(|(id, s)| {
            let body = s.entity.filter(|e| game::alive(*e))?;
            let may = !s.who.act.lying() && !s.lying.0 && s.doing != Doing::Lying && !s.unseen && now - s.made_at > 500.0 && !self.held.contains(&body) && !game::limp(body);
            Some(crate::pose::Shown { id: crate::pose::person(*id), body, may })
        }).collect()
    }
    pub fn set_posed(&mut self, whole: &[crate::pose::Who]) {
        self.people.iter_mut().for_each(|(id, s)| s.posed_whole = whole.contains(&crate::pose::person(*id)));
    }

    pub fn made(&self) -> Vec<Entity> {
        self.people.values().filter_map(|s| s.entity).chain(self.on.iter().map(|o| o.entity)).collect()
    }

    fn walk_on(&mut self, now: f64, here: [f32; 3], bin: &mut Bin) {
        let active = self.active(now) && !self.keep_own;
        let people = &mut self.people;
        self.on.retain(|o| match people.get_mut(&o.id).filter(|s| s.who.model == o.model) {
            None => true,
            Some(s) => {
                if s.entity.is_none() && game::alive(o.entity) && distance(game::position(o.entity), s.who.pos) < ON_SAME {
                    s.made(o.entity, now);
                } else {
                    bin.add(o.entity, false);
                }
                false
            }
        });
        if !active || self.on_look.may(now, 200.0) {
            let short = !self.on.is_empty() && crate::world::movements_left().is_some_and(|n| n <= 280);
            self.on.retain(|o| {
                if !game::alive(o.entity) {
                    return false;
                }
                let pos = game::position(o.entity);
                let keep = active && !short && !on_over(now - o.since, distance(pos, here), game::on_screen(pos).is_some());
                if !keep {
                    bin.add(o.entity, false);
                }
                keep
            });
        }
        let (on, pace, dealt) = (&mut self.on, &mut self.on_pace, &mut self.dealt);
        people.retain(|id, s| {
            let late = now - s.heard - FORGET_MS;
            if late < 0.0 {
                return true;
            }
            if s.health.lost > 0 {
                dealt.insert(*id, (s.health.lost, now));
            }
            let Some(e) = s.entity else { return false };
            if active && on.len() < MOST_ON && s.lies_on(e, here) {
                crate::arms::told("body lies on here", &format!("{} do", on.len() + 1));
                on.push(On { id: *id, model: s.who.model, entity: e, since: now });
                return false;
            }
            if active && late < ON_WAIT_MS && on.len() < MOST_ON && s.strolls_off(e, here) {
                if !game::still(e) || !pace.may(now, 100.0) {
                    return true;
                }
                if !by_a_vehicle(game::position(e)) && stroll(e) {
                    crate::arms::told("person walks on here", &format!("{} do", on.len() + 1));
                    on.push(On { id: *id, model: s.who.model, entity: e, since: now });
                    return false;
                }
            }
            bin.add(e, false);
            false
        });
    }

    fn collect(&mut self, now: f64, bin: &mut Bin) {
        let people = &mut self.people;
        while let Some(i) = self.making.iter().position(|m| now - m.since > crate::cars::TOO_LONG_MS && matches!(m.what.poll(), Created::Waiting)) {
            let m = self.making.remove(i);
            people.get_mut(&m.id).into_iter().for_each(|s| s.retry_at = now + 10_000.0);
            m.look.into_iter().for_each(|k| self.trust.never_came(m.model, k));
            crate::cars::too_late(m.what, m.model);
        }
        let trust = &mut self.trust;
        self.making.retain(|m| {
            let who = people.get_mut(&m.id).filter(|s| s.who.model == m.model && s.entity.is_none());
            match m.what.poll() {
                Created::Waiting => return true,
                Created::Failed => {
                    who.into_iter().for_each(|s| s.retry_at = now + 3000.0);
                    m.look.into_iter().for_each(|k| trust.refused(m.model, k));
                }
                Created::Done(e) => match who {
                    Some(s) => {
                        game::passer_by(e);
                        s.made(e, now);
                        if s.who.act.lying() {
                            game::visible(e, false);
                            s.unseen = true;
                        }
                        s.look = m.look;
                    }
                    None => bin.add(e, false),
                },
            }
            false
        });
    }

    fn start(&mut self, now: f64, here: [f32; 3], is: [f32; 3]) {
        if self.busy(now) || now < self.next_at || !self.pace.may(now) {
            return;
        }
        self.next_at = now + 30.0;
        if !self.on.is_empty() && self.count().0 + self.on.len() + self.making.len() >= MOST_SENT {
            return;
        }
        if crate::world::movements_left().is_some_and(|n| n <= 280) {
            return;
        }
        let far = |s: &Shown| distance(s.who.pos, here);
        let (making, looks) = (&self.making, &self.looks);
        let ready = |s: &Shown| !looks::on() || looks.ready(s.who.id, s.who.model, s.since, now);
        let can_lie = |s: &Shown| !s.who.act.lying() || distance(s.who.pos, is) < LAID_AROUND;
        let wanting = self.people.values_mut().filter(|s| s.entity.is_none() && now >= s.retry_at && can_lie(s) && ready(s) && !making.iter().any(|m| m.id == s.who.id));
        let far = |s: &Shown| far(s) * if s.guns.is_some_and(|g| g.0.at != At::Nobody) || s.who.act.fight() { FIGHTER } else { 1.0 };
        let Some(s) = wanting.min_by(|a, b| far(a).total_cmp(&far(b))) else { return };
        if !game::person_model(s.who.model) {
            s.retry_at = now + 60_000.0;
            return;
        }
        game::load_model(s.who.model);
        s.refused(now);
        let key = looks.of(s.who.id, s.who.model).filter(|k| self.trust.may(s.who.model, *k));
        let mut look = None;
        let made = game::create_as(s.who.model, s.who.pos, s.who.heading, || {
            let words = looks::chosen(s.who.model, key?);
            look = key.filter(|_| words.is_some());
            words
        });
        if let Some(what) = made {
            self.pace.begin(now);
            self.making.push(Making { id: s.who.id, model: s.who.model, since: now, what, look });
        }
    }
}

fn by_a_vehicle(at: [f32; 3]) -> bool {
    crate::cars::any_near(at, 2.5)
}

fn stroll(e: Entity) -> bool {
    const ASK: &str = "TASK_WANDER_STANDARD";
    if !game::exists(ASK) || !game::still(e) || game::in_vehicle(e) || !game::steady(e) {
        return false;
    }
    game::ordered(e);
    // As FasterMP, ReVIved-MP and Kerosene ask it in this build.
    game::call(ASK, &[e.lo, e.hi, game::f(10.0), 10]);
    true
}

/// Their legs only follow by and by. What is left of the way is closed bit by bit while they walk, as it is for a
/// friend's character (body.rs), or at once when it is far: taken away and made again they would vanish for a moment.
const NUDGED_NEAR: f32 = 45.0;
const NUDGE_FROM: f32 = 0.06;
const NUDGE_FAR_MS: f64 = 50.0;
/// So many of them are put anew in one round of the game at most.
const MOST_NUDGED: u32 = 24;
static NUDGED: std::sync::Mutex<(f64, u32)> = std::sync::Mutex::new((0.0, 0));
/// Whoever waited for long goes on top of those, or in a full street it would always be the same ones.
const WAITED_MS: f64 = 120.0;
fn may_nudge(now: f64, waited: f64) -> bool {
    let mut n = NUDGED.lock().unwrap_or_else(|e| e.into_inner());
    if n.0 != now { *n = (now, 0) }
    let may = n.1 < if waited > WAITED_MS { 2 * MOST_NUDGED } else { MOST_NUDGED };
    n.1 += u32::from(may);
    may
}
fn exact() -> Option<crate::exact::Exact> {
    static EXACT: std::sync::OnceLock<Option<crate::exact::Exact>> = std::sync::OnceLock::new();
    EXACT.get_or_init(crate::exact::Exact::open).filter(|_| !crate::exact::Exact::broken())
}

/// Where to put one who is `here` and should be at `to`, `gone` seconds after the last time. None: close enough. A
/// step up or down is left to the feet.
fn nudged(here: [f32; 3], to: [f32; 3], gone: f32, exactly: bool) -> Option<[f32; 3]> {
    let flat = (to[0] - here[0]).hypot(to[1] - here[1]);
    let up = if (to[2] - here[2]).abs() > 0.5 { to[2] } else { here[2] };
    if flat > LOST { return Some(to) }
    // With the host's own steps their feet slide unless they are right where the host has them.
    let (from, pace) = if exactly { (0.01, 22.0) } else { (NUDGE_FROM, 9.0) };
    if flat < from && up == here[2] { return None }
    // Most of it within a quarter of a second, and never faster than one can run up.
    let share = (1.0 - (-gone.clamp(0.0, 0.2) * pace).exp()).min(5.0 * gone.clamp(0.0, 0.2) / flat.max(0.01));
    Some([here[0] + (to[0] - here[0]) * share, here[1] + (to[1] - here[1]) * share, here[2] + (up - here[2]) * share])
}

impl Shown {
    /// False when they are far from where they should be and can't be put there.
    fn nudge(&mut self, now: f64, e: Entity, here: [f32; 3], to: [f32; 3], vel: [f32; 3], me: [f32; 3]) -> bool {
        let (far, off) = (distance(here, me), distance(here, to));
        if far < 1.2 { return true }
        let gone = now - self.nudged;
        if far > NUDGED_NEAR && off <= LOST || off <= LOST && far > 15.0 && !self.posed_whole && gone < NUDGE_FAR_MS { return true }
        let Some(x) = exact().filter(|_| off < crate::motion::CATCH_UP && !game::limp(e)) else { return off <= LOST };
        let Some(at) = nudged(here, to, (gone / 1000.0) as f32, self.posed_whole) else {
            self.nudged = now;
            return true;
        };
        if distance(at, me) < 1.0 || !may_nudge(now, gone) { return true }
        self.nudged = now;
        // Its own legs carry it on from there.
        let on = if off > LOST { vel } else { [0.0; 3] };
        x.want(e, at, on, here, &mut self.feedback);
        true
    }

    fn strolls_off(&self, e: Entity, me: [f32; 3]) -> bool {
        let w = &self.who;
        let left = |far| Left { act: w.act, walking: self.doing == Doing::Walking, lying: self.lying.0, speed: w.vel[0].hypot(w.vel[1]), far };
        if !left(0.0).strolls() || !game::alive(e) {
            return false;
        }
        let pos = game::position(e);
        left(distance(pos, me)).strolls() && !game::in_vehicle(e) && game::steady(e) && !game::falling(e) && game::on_screen(pos).is_some()
    }

    fn lies_on(&self, e: Entity, me: [f32; 3]) -> bool {
        self.who.act == Act::Dead && self.lying.1 && !self.unseen && game::alive(e) && {
            let pos = game::position(e);
            distance(pos, me) < ON_NEAR && game::on_screen(pos).is_some()
        }
    }

    fn come_out(&mut self, now: f64) {
        let down = !self.who.act.lying() || self.lying.0 && now - self.lie.at > LAID_MS || now - self.made_at > UNSEEN_MS;
        if self.unseen && down {
            self.unseen = false;
            self.entity.filter(|e| game::alive(*e)).into_iter().for_each(|e| game::visible(e, true));
        }
    }

    fn new(from: Id, who: Someone, now: f64) -> Shown {
        Shown {
            from,
            who,
            heard: now,
            came: now,
            stamp: 0,
            change: Change::default(),
            nudged: now,
            posed_whole: false,
            feedback: Default::default(),
            since: now,
            look: None,
            entity: None,
            tries: 0,
            retry_at: 0.0,
            moved_at: now,
            made_at: now,
            looked_at: 0.0,
            doing: Doing::Nothing,
            posed: Posed::default(),
            order: (0.0, 0.0, 0.0),
            lying: (false, false),
            lie: Lie::default(),
            wrong_since: None,
            lost: false,
            health: Health::default(),
            unseen: false,
            guns: None,
            gunner: Default::default(),
        }
    }

    fn refused(&mut self, now: f64) {
        self.tries += 1;
        self.retry_at = now + if self.tries < 50 { 100.0 } else { 3000.0 };
    }

    fn made(&mut self, e: Entity, now: f64) {
        (self.made_at, self.unseen) = (now, false);
        (self.entity, self.tries, self.moved_at, self.looked_at) = (Some(e), 0, now, 0.0);
        (self.doing, self.lying, self.wrong_since, self.posed) = (Doing::Nothing, (false, false), None, Posed::default());
        self.lie = Lie::default();
        self.health.start_over();
        self.gunner = Default::default();
    }

    /// The weapon goes into the hand or away. Whom it is aimed at, if anybody.
    fn arm(&mut self, now: f64, e: Entity, player: Entity, figures: Figures) -> Option<(guns::Armed, Option<[f32; 3]>)> {
        let (a, heard) = self.guns?;
        if now - heard > GUNS_MS {
            self.gunner.hold(now, e, 0);
            self.gunner.lower();
            if now - heard > 4.0 * GUNS_MS {
                self.guns = None;
            }
            return None;
        }
        self.gunner.hold(now, e, a.weapon);
        let who = match a.at {
            At::Nobody => None,
            At::You => Some(player),
            At::Me => figures(self.from),
            At::Another(id) => figures(id),
        };
        Some((a, who.filter(|w| game::alive(*w)).map(game::position)))
    }

    fn drive(&mut self, now: f64, player: Entity, me: [f32; 3], figures: Figures, fells: &mut crate::cars::Every, bin: &mut Bin) -> bool {
        let Some(e) = self.entity else { return false };
        if distance(self.who.pos, me) > CLOSE && now - self.moved_at < 50.0 {
            return false;
        }
        let there = game::alive(e);
        if there && (now - self.made_at < 300.0 || !game::still(e)) {
            return false;
        }
        self.moved_at = now;
        if !there {
            (self.entity, self.retry_at) = (None, now + 2000.0);
            return false;
        }
        let news = self.look(now, e, player);
        let here = game::position(e);
        if self.who.act.lying() {
            let since = *self.lie.since.get_or_insert_with(|| {
                self.lie.first = self.lying.0;
                now
            });
            let near = distance(here, me) < HURT_AROUND;
            if near {
                self.lie(now, e, fells);
            }
            self.posed = Posed::default();
            let off = distance(here, self.who.pos);
            let coming = near && off < THROWN && (self.lie.first || now - since < FOLLOW_MS);
            let stands = self.who.act == Act::Dead && !near && !self.lying.1 && now - since > LAID_MS;
            self.lost = off > ASTRAY && !coming || stands;
            if coming && !self.lie.first {
                self.follow(now, e, here);
            }
            return news;
        }
        if self.doing == Doing::Lying {
            if !self.lie.fell && !game::dead(e) {
                game::get_out_now(e);
            }
            self.doing = Doing::Nothing;
        }
        self.lie = Lie::default();
        if self.lying.0 {
            (self.doing, self.posed) = (Doing::Nothing, Posed::default());
            if now - *self.wrong_since.get_or_insert(now) > WRONG_MS {
                bin.add(e, false);
                (self.entity, self.retry_at) = (None, now + 500.0);
            }
            return news;
        }
        self.wrong_since = None;
        let armed = self.arm(now, e, player, figures);
        if self.pose(now, e, player, here, me, figures) {
            self.doing = Doing::Posing;
            return news;
        }
        if let Some((a, at)) = armed {
            self.gunner.shoot(now, e, here, a.weapon, a.shots, at);
        }
        self.walk(now, e, here, me, armed.and_then(|(a, at)| at.map(|at| (a.weapon, at))));
        news
    }

    fn look(&mut self, now: f64, e: Entity, player: Entity) -> bool {
        if now - self.looked_at < 200.0 {
            return false;
        }
        self.looked_at = now;
        let dead = game::dead(e);
        self.lying = (dead || game::limp(e) || game::knocked_out(e), dead);
        if self.who.act.lying() || self.doing == Doing::Lying {
            if self.who.act == Act::Dead || self.lie.dead {
                self.health.last = None;
                return false;
            }
            return self.health.lies(game::health(e), game::harmed(e, player), dead);
        }
        self.health.see(game::health(e), game::max_health(e), dead)
    }

    fn lie(&mut self, now: f64, e: Entity, fells: &mut crate::cars::Every) {
        let dead = self.who.act == Act::Dead;
        if if dead { self.lying.1 } else { self.lying.0 } {
            return;
        }
        let l = &self.lie;
        let same = self.doing == Doing::Lying && l.dead == dead;
        let wait = match (dead, l.times) {
            (true, ..3) => 400.0,
            (true, _) => 2000.0,
            (false, _) if l.fell => 1000.0,
            (false, _) => 4000.0,
        };
        if same && now - l.at < wait || game::dead(e) || !dead && game::down(e) {
            return;
        }
        if !game::still(e) && now - *self.lie.due.get_or_insert(now) < 300.0 || !fells.may(now, FELL_MS) {
            return;
        }
        let mut fell = false;
        if dead {
            game::only_mine_to_hurt(e, false);
            game::kill(e);
        } else {
            fell = !same && game::steady(e) && !game::in_vehicle(e) && crate::moves::fall_over(e, false);
            if !fell {
                game::knock_out(e, KNOCK_MS);
            }
        }
        self.lie = Lie { at: now, times: if same { self.lie.times + 1 } else { 1 }, dead, fell, due: None, ..std::mem::take(&mut self.lie) };
        self.doing = Doing::Lying;
    }

    /// Pushes a limp body to where the host's one lies: someone thrown over a wall goes over it here too. By its speed
    /// only, as the friend's own character is when it falls (moves.rs) and as FasterMP does with the dead: moving a
    /// limp body by hand ends the fall, and that can crash the game.
    fn follow(&mut self, now: f64, e: Entity, here: [f32; 3]) {
        let gap: [f32; 3] = std::array::from_fn(|i| self.who.pos[i] - here[i]);
        let off = distance(here, self.who.pos);
        if off < 0.7 || !off.is_finite() || now - self.lie.pushed < 50.0 || !game::limp(e) {
            return;
        }
        self.lie.pushed = now;
        let speed = (off * 3.0).min(8.0);
        game::push(e, gap.map(|g| g / off * speed));
    }

    fn pose(&mut self, now: f64, e: Entity, player: Entity, here: [f32; 3], me: [f32; 3], figures: Figures) -> bool {
        let w = &self.who;
        let off = distance(here, w.pos);
        let speed = w.vel[0].hypot(w.vel[1]);
        let p = &mut self.posed;
        let wanted = p.wanted(now, w.act, speed);
        if wanted != p.act {
            if p.act.posed() && p.tries > 0 {
                if wanted != Act::Up || speed > 2.0 || off > 3.0 {
                    game::get_out_now(e);
                } else {
                    game::finish(e);
                    p.ending = Some(now);
                }
            }
            *p = Posed { act: wanted, seen: now, ending: p.ending.filter(|_| wanted == Act::Up), ..Posed::default() };
        }
        if let Some(since) = p.ending {
            let busy = game::in_scene(e);
            if busy && now - since < 1500.0 && off < 3.0 {
                return true;
            }
            if busy {
                game::get_out_now(e);
            }
            p.ending = None;
        }
        let other = match wanted {
            Act::Brawl => figures(self.from),
            Act::BrawlWith(id) => figures(id),
            _ => None,
        };
        let busy = other.is_some_and(game::scene_has);
        if busy {
            p.tries = 0;
        }
        let rival = rival(wanted, other, busy, player);
        let rival = rival.filter(|r| distance(game::position(*r), here) < 5.0);
        if !p.act.posed() || wanted.fight() && rival.is_none() {
            return false;
        }
        let room = distance(w.pos, me) > 1.2;
        let far = match wanted {
            Act::Scene(_) if p.tries == 0 => 0.1,
            Act::Scene(_) | Act::Brawl | Act::BrawlYou => 3.0,
            _ => 1.5,
        };
        if off > far && off > LOST && room {
            self.lost = true;
            return true;
        }
        if p.tries > 0 && self.looked_at != now {
            return !matches!((p.act, p.tries), (Act::Scene(_), 3..));
        }
        let holds = p.tries > 0 && match p.act {
            Act::Scene(_) => game::in_scene(e),
            Act::Surrender => game::surrendering(e),
            _ => true,
        };
        if let Some(order) = p.next(now, holds) {
            p.told(now);
            ORDERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if p.tries == 1 && !wanted.fight() {
                game::face(e, w.heading);
            }
            match order {
                Order::Scene(kind) => game::start_scene(e, kind),
                Order::Spot(kind) => game::use_spot(e, kind, w.pos),
                Order::Cower => game::cower(e, COWER_MS),
                Order::Surrender => game::surrender(e, player),
                Order::Brawl => rival.into_iter().for_each(|h| game::brawl(e, h)),
                Order::GiveUp => game::finish(e),
            }
        }
        !matches!((p.act, p.tries), (Act::Scene(_), 3..))
    }

    fn walk(&mut self, now: f64, e: Entity, here: [f32; 3], me: [f32; 3], aims: Option<(u32, [f32; 3])>) {
        let w = &self.who;
        let age = ((now - self.came).clamp(-60.0, 400.0) + crate::lag::of(self.from)).max(0.0) / 1000.0;
        let (moved, vel, turned) = self.change.after([w.vel[0], w.vel[1], 0.0], age as f32);
        let pos = [w.pos[0] + moved[0], w.pos[1] + moved[1], w.pos[2]];
        let speed = vel[0].hypot(vel[1]);
        let goal = State { pos, vel, heading: if turned == 0.0 { w.heading } else { wrap(w.heading + turned) }, ..State::default() };
        let way = decide(here, &goal);
        if way != Move::Jump
            && let Some((weapon, at)) = aims
            && self.gunner.aim(now, e, here, pos, vel, weapon, at)
        {
            self.doing = Doing::Aiming;
            self.lost |= !self.nudge(now, e, here, pos, vel, me);
            return;
        }
        self.gunner.lower();
        match way {
            Move::Jump => {
                self.lost = true;
                return;
            }
            Move::Walk { to, heading, .. } => {
                let pace = if speed > 0.4 { pace(speed) } else { 1.0 };
                let pace = if w.act == Act::Flee { pace.max(2.0) } else { pace };
                let (at, dir, was) = self.order;
                let old = now - at > 3000.0 / f64::from(speed.max(1.0));
                if self.doing != Doing::Walking || old || (pace - was).abs() > 0.25 || wrap(heading - dir).abs() > 0.25 {
                    if !game::walk(e, to, pace) { return }
                    game::steer(e, heading, pace, 1.0);
                    (self.order, self.doing) = ((now, heading, pace), Doing::Walking);
                }
            }
            Move::Stand { heading } => {
                if self.doing != Doing::Standing {
                    game::steer(e, heading, 0.0, 1.0);
                    game::stand(e);
                    self.doing = Doing::Standing;
                }
                if !self.posed_whole && self.looked_at == now && wrap(game::heading(e) - heading).abs() > 0.35 {
                    game::face(e, heading);
                }
            }
        }
        if self.posed_whole && wrap(game::heading(e) - goal.heading).abs() > 0.03 && distance(here, me) > 1.2 {
            game::face_at_once(e, goal.heading);
        }
        self.lost |= !self.nudge(now, e, here, pos, vel, me);
    }
}

#[derive(Default)]
struct Own {
    aside: crate::cars::Every,
    hidden: HashSet<Entity>,
    known: HashSet<Entity>,
    seen: HashSet<Entity>,
    story: HashSet<Entity>,
    left: Vec<Entity>,
    next_at: f64,
}

const A_FRAME: usize = 12;

impl Own {
    fn run(&mut self, now: f64, active: bool, here: [f32; 3], ours: impl Fn(Entity) -> bool) {
        if !active {
            self.left.clear();
            self.known.clear();
            self.seen.clear();
            self.story.clear();
            let some: Vec<Entity> = self.hidden.iter().copied().take(A_FRAME).collect();
            some.into_iter().for_each(|e| self.show(e));
            return;
        }
        if self.left.is_empty() {
            if now < self.next_at {
                return;
            }
            self.next_at = now + 500.0;
            self.known = std::mem::take(&mut self.seen);
            self.left = game::peds();
            let left: HashSet<&Entity> = self.left.iter().collect();
            self.hidden.retain(|e| left.contains(e));
            self.story.retain(|e| left.contains(e));
        }
        for _ in 0..A_FRAME {
            let Some(e) = self.left.pop() else { return };
            if ours(e) || game::in_vehicle(e) {
                if self.hidden.contains(&e) {
                    self.show(e);
                }
                continue;
            }
            self.seen.insert(e);
            if self.hidden.contains(&e) {
                game::visible(e, false);
            } else if self.known.contains(&e) && distance(game::position(e), here) < 2.0 * AROUND && game::human(e) && !self.storys(e)
                && game::still(e) && self.aside.may(now, 10.0) {
                game::set_aside(e, true);
                crate::arms::told("own person put aside", &format!("{} aside", self.hidden.len() + 1));
                self.hidden.insert(e);
            }
        }
    }

    fn storys(&mut self, e: Entity) -> bool {
        let is = game::in_story(e);
        if is && self.story.insert(e) {
            crate::arms::told("own person stays", &format!("the story's, model {:016X}, dead {}", game::model(e), game::dead(e)));
        } else if !is {
            self.story.remove(&e);
        }
        is
    }

    fn show(&mut self, e: Entity) {
        self.hidden.remove(&e);
        if game::alive(e) {
            game::set_aside(e, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn someone(i: usize) -> Someone {
        let acts = [Act::Up, Act::Down, Act::Dead, Act::Scene(0x9C6D_D335), Act::Cower, Act::Surrender, Act::Flee, Act::Brawl, Act::BrawlYou];
        let pos = [-2350.0 + i as f32 * 4.0, -5520.0 - i as f32 * 7.0, 6.5];
        Someone { id: i as u16 + 1, model: 0x6B13_B6B4_3F95_9856 + i as u64, pos, vel: [1.4, -6.3], heading: -3.1 + i as f32 * 0.2, act: acts[i % 9] }
    }

    #[test]
    fn who_walks_is_brought_closer_without_a_jump() {
        // Walks at 1.4 m/s with legs that go at 1.1, behind by a metre at first.
        for fps in [30.0f32, 60.0, 144.0] {
            let (mut to, mut here, mut most) = ([1.0f32, 0.0, 5.0], [0.0f32, 0.0, 5.02], 0.0f32);
            for i in 0..(4.0 * fps) as u32 {
                to[0] += 1.4 / fps;
                here[0] += 1.1 / fps;
                let at = nudged(here, to, 1.0 / fps, false).unwrap_or(here);
                most = most.max((at[0] - here[0]) * fps);
                here = at;
                assert!(here[2] == 5.02 && here[0] <= to[0] + 0.01, "{i}");
            }
            assert!(to[0] - here[0] < 0.1 && most <= 5.01, "{fps}: {} off, {most} m/s", to[0] - here[0]);
        }
        assert_eq!((nudged([0.0; 3], [0.03, 0.0, 0.1], 0.016, false), nudged([0.0; 3], [9.0, 0.0, 1.0], 0.016, true)), (None, Some([9.0, 0.0, 1.0])));
    }

    #[test]
    fn a_full_crowd_fits_one_packet_and_stays_exact() {
        let c = Crowd { time: 5, people: (0..50).map(someone).collect() };
        let sent = c.encode();
        assert!(sent[0] == 5 && sent.len() < 1000, "{}", sent.len());
        let got = Crowd::decode(&sent).unwrap();
        assert_eq!((got.time, got.people.len()), (5, MOST_PEOPLE));
        for (a, b) in got.people.iter().zip(&c.people) {
            assert_eq!((a.id, a.model, a.act), (b.id, b.model, b.act));
            assert!(distance(a.pos, b.pos) < 0.03, "{a:?} {b:?}");
            assert!(wrap(a.heading - b.heading).abs() < 0.02);
            assert!((a.vel[0] - b.vel[0]).abs() < 0.06 && (a.vel[1] - b.vel[1]).abs() < 0.06);
        }
        assert_eq!(Crowd::decode(&Crowd::default().encode()), Some(Crowd::default()));
        let far = Crowd { time: 1, people: vec![someone(0), Someone { pos: [9000.0, 0.0, 0.0], ..someone(1) }] };
        assert_eq!(Crowd::decode(&far.encode()).unwrap().people.len(), 1);
    }

    #[test]
    fn malformed_messages_are_refused() {
        let whole = Crowd { time: 5, people: (0..4).map(someone).collect() }.encode();
        for cut in 0..whole.len() {
            let fits = cut >= HEAD && (cut - HEAD) % EACH == 0;
            assert_eq!(Crowd::decode(&whole[..cut]).is_some(), fits, "{cut}");
        }
        let with = |at: usize, v: &[u8]| {
            let mut b = whole.clone();
            b[at..at + v.len()].copy_from_slice(v);
            Crowd::decode(&b)
        };
        assert!(with(0, &[4]).is_none() && with(1, &[HITS]).is_none());
        for v in [f32::NAN, f32::INFINITY, -60_000.0] {
            assert!(with(10, &v.to_le_bytes()).is_none());
        }
        assert!(with(HEAD, &[0, 0]).is_none() && with(HEAD + 2, &[0; 8]).is_none() && with(HEAD + 19, &[9]).is_none());
        assert!(with(HEAD + 19, &[3]).is_none() && with(HEAD + 20, &[1]).is_none() && with(HEAD + 19, &[3, 1]).is_some());
        let mut many = whole[..HEAD].to_vec();
        many.extend(whole[HEAD..HEAD + EACH].repeat(MOST_PEOPLE + 1));
        assert!(Crowd::decode(&many).is_none());

        let hits = Hits(vec![Hit { id: 7, lost: 300, dead: true }, Hit { id: 9, lost: 20, dead: false }]);
        let sent = hits.encode();
        assert_eq!(Hits::decode(&sent), Some(hits));
        assert!(Hits::decode(&sent[..sent.len() - 1]).is_none() && Crowd::decode(&sent).is_none() && Hits::decode(&whole).is_none());
        assert!(Hits::decode(&[5, 1, 1, 0, 0, 0, 2]).is_none() && Hits::decode(&[]).is_none());
        let mut x = 1u32;
        let mut byte = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        };
        for n in 0..3000 {
            let mut b: Vec<u8> = (0..n % 900).map(|_| byte()).collect();
            b.iter_mut().zip([5, (n % 2) as u8]).for_each(|(b, v)| *b = v);
            let _ = (Crowd::decode(&b), Hits::decode(&b));
        }
    }

    #[test]
    fn the_nearest_are_chosen_and_do_not_flicker() {
        assert!(rank(131.0, 200.0, false).is_none() && rank(131.0, 200.0, true).is_some() && rank(160.0, 200.0, true).is_none());
        assert!(rank(240.0, 10.0, false).is_some() && rank(f32::NAN, f32::NAN, true).is_none());
        let mut sent = [true, false];
        for round in 0..20 {
            let off = if round % 2 == 0 { 3.0 } else { -3.0 };
            let mut near: Vec<(f32, usize)> = (2..MOST_SENT + 1).map(|i| (1.0, i)).collect();
            near.extend([(rank(60.0 + off, 99.0, sent[0]).unwrap(), 0), (rank(60.0 - off, 99.0, sent[1]).unwrap(), 1)]);
            nearest(&mut near);
            assert_eq!(near.len(), MOST_SENT);
            sent = [0, 1].map(|i| near.iter().any(|n| n.1 == i));
            assert_eq!(sent, [true, false], "round {round}");
        }
        assert!(rank(40.0, 99.0, false) < rank(60.0, 99.0, true));
    }

    #[test]
    fn speed_comes_from_places_but_not_from_jumps() {
        let mut k = Known::default();
        k.step([0.15, 0.0, 0.0], 100.0);
        assert!((k.vel[0] - 1.5).abs() < 0.01);
        k.step([30.0, 0.0, 0.0], 200.0);
        assert_eq!(k.vel, [0.0; 3]);
        assert!((pace(1.4) - 0.76).abs() < 0.02 && pace(0.5) >= 0.2 && pace(1.9) == 1.0 && pace(3.5) == 2.0 && pace(7.0) == 3.0);
    }

    #[test]
    fn late_messages_are_dropped_and_a_restarted_host_is_heard() {
        let c = |time, x, model| Crowd { time, people: vec![Someone { id: 3, model, pos: [x, 0.0, 0.0], ..Someone::default() }] };
        let mut w = Walkers::default();
        assert!(!w.active(0.0));
        w.hear_from(0, c(20_000, 1.0, 1), 0.0, true);
        w.hear_from(0, c(19_900, 9.0, 1), 10.0, true);
        w.hear_from(0, c(20_000, 9.0, 1), 10.0, true);
        assert_eq!(w.people[&3].who.pos[0], 1.0);
        w.hear_from(0, c(100, 2.0, 1), 20.0, true);
        assert_eq!(w.people[&3].who.pos[0], 2.0);
        w.hear_from(0, c(200, 5.0, 2), 120.0, true);
        assert_eq!((w.people[&3].who.model, w.people[&3].heard), (1, 20.0));
        assert!(w.active(1000.0) && !w.active(2000.0) && !w.busy(0.0));
        assert_eq!(w.count(), (0, 1));
    }

    #[test]
    fn without_the_extras_people_stand_walk_and_fall_and_nothing_else() {
        let crowd = |time| {
            let who = |id, act| Someone { id, model: 1, act, ..Someone::default() };
            Crowd { time, people: vec![who(1, Act::Dead), who(2, Act::Down), who(3, Act::Scene(9)), who(4, Act::Brawl), who(5, Act::Up)] }
        };
        let mut w = Walkers::default();
        w.hear_from(0, crowd(100), 0.0, false);
        let mut ids: Vec<u16> = w.people.keys().copied().collect();
        ids.sort();
        assert_eq!(ids, [1, 2, 3, 4, 5]);
        assert_eq!([1, 2, 3, 4, 5].map(|i| w.people[&i].who.act), [Act::Down, Act::Down, Act::Up, Act::Up, Act::Up]);
        w.hear_from(0, crowd(200), 100.0, true);
        assert_eq!(w.count().1, 5);
    }

    #[test]
    fn only_a_plain_walker_close_by_walks_on_without_the_host() {
        let left = || Left { act: Act::Up, walking: true, lying: false, speed: 1.4, far: 20.0 };
        assert!(left().strolls());
        for act in [Act::Down, Act::Dead, Act::Scene(9), Act::Cower, Act::Surrender, Act::Flee, Act::Brawl, Act::BrawlYou] {
            assert!(!Left { act, ..left() }.strolls(), "{act:?}");
        }
        assert!(!Left { walking: false, ..left() }.strolls() && !Left { lying: true, ..left() }.strolls());
        for speed in [0.0, 0.4, 2.3, 7.0, f32::NAN] {
            assert!(!Left { speed, ..left() }.strolls(), "{speed}");
        }
        assert!(!Left { far: 51.0, ..left() }.strolls() && !Left { far: f32::NAN, ..left() }.strolls());
    }

    #[test]
    fn who_walked_on_goes_out_of_view_and_in_the_end_always() {
        assert!(!on_over(1000.0, 10.0, true) && !on_over(29_000.0, 60.0, false));
        assert!(!on_over(31_000.0, 10.0, true), "not before their eyes");
        assert!(on_over(31_000.0, 10.0, false) && on_over(61_000.0, 10.0, true));
        assert!(on_over(1000.0, 71.0, false) && !on_over(1000.0, 71.0, true) && on_over(1000.0, 101.0, true));
    }

    #[test]
    fn who_is_no_longer_heard_of_is_forgotten_and_nobody_unmade_walks_on() {
        let c = |time, ids: &[u16]| Crowd { time, people: ids.iter().map(|id| Someone { id: *id, model: 1, vel: [1.4, 0.0], ..Someone::default() }).collect() };
        let (mut w, mut bin) = (Walkers::default(), Bin::default());
        w.hear_from(0, c(100, &[1, 2]), 0.0, true);
        w.hear_from(0, c(200, &[2]), 1400.0, true);
        w.walk_on(1499.0, [0.0; 3], &mut bin);
        assert_eq!(w.count().1, 2);
        w.walk_on(1500.0, [0.0; 3], &mut bin);
        assert_eq!((w.people.keys().copied().collect::<Vec<_>>(), w.on.len(), bin.len()), (vec![2], 0, 0));
    }

    #[test]
    fn a_big_crowd_arrives_whole_in_several_packets() {
        let people = (1..=MOST_SENT as u16).map(|id| Someone { id, model: 1, ..Someone::default() }).collect();
        let parts = Crowd { time: 500, people }.parts();
        assert_eq!(parts.len(), 3);
        let mut w = Walkers::default();
        for p in parts {
            w.hear_from(0, Crowd::decode(&p.encode()).unwrap(), 10.0, false);
        }
        assert_eq!(w.count().1, MOST_SENT);
    }

    fn orders(act: Act, holds: impl Fn(u8) -> bool) -> Vec<(u32, Order)> {
        let mut p = Posed { act, ..Posed::default() };
        let mut said = Vec::new();
        for i in 0..100 {
            let now = f64::from(i) * 200.0;
            if let Some(o) = p.next(now, holds(p.tries)) {
                p.told(now);
                said.push((i, o));
            }
        }
        said
    }

    #[test]
    fn an_activity_is_started_once_and_tried_another_way_only_when_it_fails() {
        assert_eq!(orders(Act::Scene(7), |_| true), [(0, Order::Scene(7))]);
        assert_eq!(orders(Act::Scene(7), |tries| tries == 2), [(0, Order::Scene(7)), (13, Order::Spot(7))]);
        assert_eq!(orders(Act::Scene(7), |_| false), [(0, Order::Scene(7)), (13, Order::Spot(7)), (26, Order::GiveUp)]);
    }

    #[test]
    fn nobody_is_sent_to_fight_someone_in_a_scene() {
        let [host, player] = [1, 2].map(|n| Entity { lo: n, hi: 1 });
        assert_eq!(rival(Act::Brawl, Some(host), false, player), Some(host));
        assert_eq!(rival(Act::Brawl, Some(host), true, player), None);
        assert_eq!(rival(Act::BrawlYou, Some(host), true, player), Some(player));
        assert_eq!(rival(Act::Up, Some(host), false, player), None);
        let p = Posed { act: Act::Brawl, ..Posed::default() };
        assert_eq!(p.next(1.0, false), Some(Order::Brawl));
    }

    #[test]
    fn fear_lasts_as_long_as_the_hosts() {
        assert_eq!(orders(Act::Surrender, |_| true), [(0, Order::Surrender)]);
        let failed = orders(Act::Surrender, |_| false);
        assert_eq!(failed[..3], [(0, Order::Surrender), (13, Order::Surrender), (26, Order::Cower)]);
        let cowers = orders(Act::Cower, |_| true);
        assert!(cowers.len() > 5 && cowers.windows(2).all(|w| f64::from(w[1].0 - w[0].0) * 200.0 < f64::from(COWER_MS)));
        assert!(failed[2..].windows(2).all(|w| f64::from(w[1].0 - w[0].0) * 200.0 < f64::from(COWER_MS)));
        assert_eq!(orders(Act::Brawl, |_| true).len(), 1);
        assert_eq!(orders(Act::BrawlYou, |_| true).len(), 1);
        assert!(orders(Act::Up, |_| false).is_empty() && orders(Act::Flee, |_| false).is_empty());
    }

    #[test]
    fn a_short_gap_does_not_end_an_activity_but_walking_off_or_fright_does() {
        let sit = Act::Scene(7);
        let mut p = Posed { act: sit, ..Posed::default() };
        assert_eq!(p.wanted(1000.0, sit, 0.0), sit);
        assert_eq!(p.wanted(1300.0, Act::Up, 0.0), sit);
        assert_eq!(p.wanted(1300.0, Act::Up, 1.0), Act::Up);
        assert_eq!(p.wanted(1300.0, Act::Cower, 0.0), Act::Cower);
        assert_eq!(p.wanted(1300.0, Act::Scene(8), 0.0), Act::Scene(8));
        assert_eq!(p.wanted(1800.0, Act::Up, 0.0), Act::Up);
    }

    #[test]
    fn harm_is_noticed_whether_or_not_health_reads_at_first() {
        let mut h = Health::default();
        assert!(!h.see(0, 150, false) && !h.see(0, 150, false));
        assert!(h.see(120, 150, false) && h.lost == 30);
        assert!(!h.see(120, 150, false) && !h.see(150, 150, false));
        assert!(h.see(100, 150, false) && h.lost == 80);
        assert!(h.see(0, 150, true) && h.dead && !h.see(0, 150, true));
        h.start_over();
        assert!(!h.see(90, 150, false) && h.lost == 80 && !h.dead);
    }

    #[test]
    fn looks_are_told_of_those_shared_and_known_beside_the_crowd() {
        let mut s = Sender::default();
        for id in 1..=40u16 {
            let mut k = Known { id, model: 7, sent: u8::from(id <= 30), ..Known::default() };
            if id != 5 {
                k.look.read(0.0, Some(Some(u32::from(id) + 100)));
            }
            s.ids.insert(Entity { lo: id.into(), hi: 1 }, k);
        }
        let mut w = Walkers::default();
        for look in 0..5 {
            s.looks(f64::from(look) * 90.0, looks::STREET).into_iter().for_each(|k| w.hear_looks(&looks::Keys::decode(&k.encode()).unwrap(), 0.0));
        }
        for id in 1..=40u16 {
            assert_eq!(w.looks.of(id, 7), (id <= 30 && id != 5).then_some(u32::from(id) + 100), "{id}");
        }
        assert_eq!((HEAD, EACH, TAG, CROWD, HITS), (18, 24, 5, 0, 1));
    }

    #[test]
    fn in_a_full_street_everyone_gets_a_turn() {
        // 60 who all want to be put anew each round, asked in the same order each time.
        let mut last = [0.0f64; 60];
        let mut worst = 0.0f64;
        for round in 1..200 {
            let now = 7e9 + f64::from(round) * 16.0;
            for l in &mut last {
                let waited = if *l == 0.0 { 0.0 } else { now - *l };
                worst = worst.max(waited);
                if may_nudge(now, waited) || *l == 0.0 { *l = now }
            }
        }
        assert!(worst < 250.0, "{worst} ms");
    }

    #[test]
    fn who_comes_anew_starts_with_nothing_dealt() {
        let mut c = Sender::default();
        let mut k = Known::default();
        (k.id, k.lost) = (7, [40; PLAYERS]);
        c.ids.insert(Entity { lo: 5, hi: 0 }, k);
        c.owed.push((Hit { id: 7, lost: 50, dead: false }, 0.0, 2));
        c.new_player(2);
        let k = &c.ids[&Entity { lo: 5, hi: 0 }];
        assert_eq!((k.lost[1], k.lost[2], c.owed.len()), (40, 0, 0));
        c.new_player(200);
    }

    #[test]
    fn reports_are_repeated_then_stop_and_count_once() {
        let mut r = Reports::default();
        assert!(r.due(0.0).is_empty());
        r.add(0, Hit { id: 4, lost: 30, dead: false });
        let mut k = Known::default();
        let (mut said, mut taken) = (0, 0);
        for frame in 0..600 {
            let now = f64::from(frame) * 16.0;
            if frame == 60 {
                r.add(0, Hit { id: 4, lost: 75, dead: false });
            }
            for h in r.due(now).into_iter().flat_map(|h| h.1.0) {
                (said, taken) = (said + 1, taken + k.owes(1, h.lost));
            }
        }
        assert_eq!((said, taken), (2 + i32::from(REPEATS), 75));
        assert!(r.0.is_empty());
        // That somebody died gets through a line that is gone for ten seconds, and isn't told for ever.
        r.add(0, Hit { id: 4, lost: 75, dead: true });
        let told: Vec<f64> = (600..4000).map(|frame| f64::from(frame) * 16.0).filter(|now| !r.due(*now).is_empty()).collect();
        assert_eq!((told.len(), told.iter().filter(|t| *t - told[0] < 2000.0).count()), (usize::from(KILL_REPEATS), usize::from(REPEATS)));
        assert!(told.windows(2).all(|w| w[1] - w[0] < 2100.0) && (15_000.0..25_000.0).contains(&(told[told.len() - 1] - told[0])), "{told:?}");
        assert!(r.0.is_empty());
    }

    use crate::game::pretend::{self, Thing};

    struct Street {
        w: Walkers,
        bin: Bin,
        now: f64,
    }

    const THERE: [f32; 3] = [10.0, 0.0, 0.0];

    impl Street {
        fn with(ids: std::ops::RangeInclusive<u16>) -> (Street, Vec<Entity>) {
            let now = pretend::time().unwrap().1;
            let mut s = Street { w: Walkers::default(), bin: Bin::default(), now };
            s.says(ids.clone(), Act::Up, THERE);
            let all = ids.map(|id| {
                let e = pretend::add(Thing { pos: THERE, model: 7, hp: 150, most: 150, ..Thing::default() });
                s.w.people.get_mut(&id).unwrap().made(e, now);
                e
            });
            let all = all.collect();
            s.goes_on(600.0, 1, Act::Up, THERE, |_| false);
            (s, all)
        }
        fn says(&mut self, ids: std::ops::RangeInclusive<u16>, act: Act, pos: [f32; 3]) {
            let people = ids.map(|id| Someone { id, model: 7, pos, vel: [0.0; 2], heading: 0.0, act }).collect();
            self.w.hear_from(0, Crowd { time: self.now as u32, people }, self.now, true);
        }
        fn goes_on(&mut self, ms: f64, most: u16, act: Act, pos: [f32; 3], until: impl Fn(&Street) -> bool) -> f64 {
            let (from, mut said) = (self.now, 0.0);
            while self.now - from < ms && !until(self) {
                if self.now - said >= 90.0 {
                    said = self.now;
                    self.says(1..=most, act, pos);
                }
                pretend::step(16.0);
                self.now += 16.0;
                self.w.run(self.now, pretend::with(|w| w.me), [0.0; 3], &|_| None, &[], true, &mut self.bin);
            }
            self.now - from
        }
    }

    fn odd() -> Vec<String> {
        pretend::with(|w| w.odd.keys().filter(|k| !k.contains("_THIS_FRAME")).cloned().collect())
    }

    fn body(e: Entity) -> Thing {
        pretend::with(|w| w.all[&e].clone())
    }

    #[test]
    fn who_is_knocked_down_and_then_dies_lies_at_once_and_is_dead_at_once() {
        let _game = pretend::start();
        let (mut s, all) = Street::with(1..=1);
        let e = all[0];
        let now = |s: &Street| s.now;
        let took = s.goes_on(3000.0, 1, Act::Down, THERE, |s| body(e).limp > now(s));
        assert!(took < 150.0, "{took} ms until they fell");
        s.goes_on(200.0, 1, Act::Down, THERE, |_| false);
        let took = s.goes_on(5000.0, 1, Act::Dead, THERE, |_| body(e).dead);
        assert!(took < 150.0, "{took} ms until they were dead");
        s.goes_on(5000.0, 1, Act::Dead, THERE, |_| false);
        assert_eq!(pretend::often("APPLY_DAMAGE_TO_PED"), 1);
        assert_eq!(odd(), Vec::<String>::new());
    }

    #[test]
    fn who_lies_on_at_the_host_after_the_fall_is_kept_down_here() {
        let _game = pretend::start();
        let (mut s, all) = Street::with(1..=1);
        s.goes_on(6000.0, 1, Act::Down, THERE, |_| false);
        assert!(body(all[0]).out > s.now && pretend::often("_0x54B629567F80CD9A") == 1);
        assert_eq!(pretend::often("TASK_KNOCKED_OUT"), 1);
        s.goes_on(200.0, 1, Act::Up, THERE, |_| false);
        assert_eq!(pretend::often("CLEAR_PED_TASKS"), 1);
    }

    #[test]
    fn who_is_thrown_over_a_wall_falls_there_in_the_same_body() {
        let _game = pretend::start();
        let (mut s, all) = Street::with(1..=1);
        let e = all[0];
        let lands = [17.0, 3.0, 0.0];
        s.goes_on(200.0, 1, Act::Down, [12.0, 1.0, 1.0], |_| false);
        s.goes_on(1500.0, 1, Act::Down, lands, |_| false);
        s.goes_on(1500.0, 1, Act::Dead, lands, |_| false);
        assert_eq!(s.w.people[&1].entity, Some(e), "made again");
        let b = body(e);
        assert!(b.dead && distance(b.pos, lands) < 1.5, "{:?}", b.pos);
        assert_eq!(odd(), Vec::<String>::new());
    }

    #[test]
    fn a_body_that_cannot_get_to_where_it_lies_is_made_again_there() {
        let _game = pretend::start();
        let (mut s, all) = Street::with(1..=1);
        pretend::with(|w| w.all.get_mut(&all[0]).unwrap().anchored = true);
        s.goes_on(2000.0, 1, Act::Dead, [18.0, 0.0, 0.0], |_| false);
        assert_eq!(s.w.people[&1].entity, Some(all[0]));
        s.goes_on(1500.0, 1, Act::Dead, [18.0, 0.0, 0.0], |_| false);
        assert_eq!(s.w.people[&1].entity, None);
    }

    #[test]
    fn a_whole_crowd_blown_up_is_dead_soon_but_never_in_one_frame() {
        let _game = pretend::start();
        let (mut s, all) = Street::with(1..=20);
        let dead = || all.iter().filter(|e| body(**e).dead).count();
        let (mut was, mut most) = (0, 0);
        for _ in 0..125 {
            s.goes_on(16.0, 20, Act::Dead, THERE, |_| false);
            (was, most) = (dead(), most.max(dead() - was));
        }
        assert_eq!((was, most), (20, 1));
    }

    #[test]
    fn what_the_friend_did_is_done_as_soon_as_the_real_one_can_be_touched() {
        let _game = pretend::start();
        let me = pretend::with(|w| w.me);
        for falls in (0..4500).step_by(300) {
            let mut now = pretend::time().unwrap().1;
            let up = now + f64::from(falls);
            let e = pretend::add(Thing { pos: THERE, model: 7, hp: 150, most: 150, limp: up, ..Thing::default() });
            let (mut host, mut friend) = (Sender::default(), Reports::default());
            host.tell_one(now, me, THERE);
            friend.add(0, Hit { id: host.ids[&e].id, lost: 150, dead: true });
            while !body(e).dead && now < up + 1000.0 {
                pretend::step(16.0);
                now += 16.0;
                friend.due(now).into_iter().for_each(|h| host.hit(1, &h.1, now));
                host.settle(now, me);
                assert!(!body(e).dead || now >= up, "hurt while falling");
            }
            assert!(now - up < 100.0, "{} ms after they were up", now - up);
            pretend::remove(e);
        }
    }

    #[test]
    fn someone_who_fights_back_is_hurt_by_the_friend_all_the_same() {
        let _game = pretend::start();
        let me = pretend::with(|w| w.me);
        let now = pretend::time().unwrap().1;
        let e = pretend::add(Thing { pos: THERE, model: 7, hp: 150, most: 150, melee: f64::MAX, ..Thing::default() });
        let mut host = Sender::default();
        host.tell_one(now, me, THERE);
        assert!(!game::steady(e) && game::hurtable(e));
        host.hit(1, &Hits(vec![Hit { id: host.ids[&e].id, lost: 40, dead: false }]), now);
        host.settle(now, me);
        assert_eq!(body(e).hp, 110);
    }

    #[test]
    fn hits_are_done_one_at_a_time_counted_once_and_forgotten_in_the_end() {
        let _game = pretend::start();
        let me = pretend::with(|w| w.me);
        let mut now = pretend::time().unwrap().1;
        let all: Vec<Entity> = (0..8).map(|_| pretend::add(Thing { pos: THERE, model: 7, hp: 150, most: 150, ..Thing::default() })).collect();
        let mut host = Sender::default();
        host.tell_one(now, me, THERE);
        let ids: Vec<u16> = all.iter().map(|e| host.ids[e].id).collect();
        for _ in 0..200 {
            host.hit(1, &Hits(ids.iter().map(|id| Hit { id: *id, lost: 40, dead: false }).chain((900..1000).map(|id| Hit { id, lost: 9, dead: true })).collect()), now);
            let was = pretend::often("APPLY_DAMAGE_TO_PED");
            host.settle(now, me);
            assert!(pretend::often("APPLY_DAMAGE_TO_PED") - was <= 1);
            pretend::step(16.0);
            now += 16.0;
        }
        assert!(all.iter().all(|e| body(*e).hp == 110) && host.owed.len() <= all.len());
        pretend::with(|w| w.all.get_mut(&all[0]).unwrap().limp = now + OWED_MS);
        host.hit(1, &Hits(vec![Hit { id: ids[0], lost: 90, dead: false }]), now);
        pretend::step(OWED_MS + 100.0);
        host.settle(now + OWED_MS + 100.0, me);
        assert!(host.owed.is_empty() && body(all[0]).hp == 110);
    }

    #[test]
    fn whom_this_player_kills_as_they_lie_is_told_of_once_and_stays_down() {
        let _game = pretend::start();
        let (mut s, all) = Street::with(1..=1);
        s.goes_on(1000.0, 1, Act::Down, THERE, |_| false);
        assert!(s.w.hits(s.now).is_empty());
        pretend::with(|w| w.all.get_mut(&all[0]).unwrap().dead = true);
        s.goes_on(300.0, 1, Act::Down, THERE, |_| false);
        assert_eq!(s.w.hits(s.now), [(0, Hits(vec![Hit { id: 1, lost: 0, dead: true }]))]);
        let mut said = 1;
        for _ in 0..300 {
            s.goes_on(100.0, 1, Act::Down, THERE, |_| false);
            said += s.w.hits(s.now).iter().map(|h| h.1.0.len()).sum::<usize>();
        }
        assert_eq!(said, usize::from(KILL_REPEATS));
        s.goes_on(10_000.0, 1, Act::Dead, THERE, |_| false);
        assert!(s.w.people[&1].entity == Some(all[0]) && s.w.hits(s.now).is_empty());
        assert_eq!(odd(), Vec::<String>::new());
    }

    #[test]
    fn what_this_player_does_to_one_who_lies_there_counts_and_the_fall_does_not() {
        let _game = pretend::start();
        let (mut s, all) = Street::with(1..=1);
        s.goes_on(1000.0, 1, Act::Down, THERE, |_| false);
        let harm = |by: u16, player: bool| pretend::with(|w| {
            let t = w.all.get_mut(&all[0]).unwrap();
            (t.hp, t.harmed) = (t.hp - by, player);
        });
        harm(30, false);
        s.goes_on(500.0, 1, Act::Down, THERE, |_| false);
        assert!(s.w.hits(s.now).is_empty());
        harm(45, true);
        s.goes_on(500.0, 1, Act::Down, THERE, |_| false);
        assert_eq!(s.w.hits(s.now), [(0, Hits(vec![Hit { id: 1, lost: 45, dead: false }]))]);
        // Up again, nothing more is counted.
        s.goes_on(3000.0, 1, Act::Up, THERE, |_| false);
        assert_eq!(s.w.people[&1].health.lost, 45);
        assert_eq!(odd(), Vec::<String>::new());
    }

    #[test]
    fn those_of_the_story_die_by_a_friends_hand_too_but_not_the_players_own_side() {
        for (stands, off, dies) in [(0, 10.0, true), (5, 80.0, true), (5, 101.0, true), (5, 280.0, true), (5, 301.0, false), (3, 10.0, true), (2, 10.0, false), (1, 10.0, false)] {
            let _game = pretend::start();
            let me = pretend::with(|w| { w.humans = true; w.me });
            let pos = [off, 0.0, 0.0];
            let e = pretend::add(Thing { pos, model: 7, hp: 1500, most: 1500, story: true, stands, ..Thing::default() });
            let mut host = Sender::default();
            let mut now = pretend::time().unwrap().1;
            host.tell_one(now, me, pos);
            let id = host.ids[&e].id;
            host.hit(1, &Hits(vec![Hit { id, lost: 40, dead: false }]), now);
            for _ in 0..10 {
                pretend::step(16.0);
                now += 16.0;
                host.settle(now, me);
            }
            assert_eq!(body(e).hp, if dies { 1460 } else { 1500 }, "{stands} {off}");
            host.hit(1, &Hits(vec![Hit { id, lost: 200, dead: true }]), now);
            for i in 0..400 {
                pretend::step(16.0);
                now += 16.0;
                // Nobody of the story is said to be dead before they are.
                if i % 6 == 0 { assert_eq!(host.tell_one(now, me, pos).people[0].act == Act::Dead, body(e).dead) }
                host.settle(now, me);
            }
            assert_eq!((body(e).dead, pretend::often("SET_ENTITY_HEALTH")), (dies, 0), "{stands} {off}");
            assert!(host.owed.is_empty());
        }
    }

    const RIFLE: u32 = 0x5DD5_E66D;
    /// Piece 11, both games in one: the host's real people, told to the friend as a crowd, and what the friend does to
    /// their copies told back, every message through its bytes. `shoot`: what the friend's player does to a copy.
    struct Both11 {
        host: Sender,
        friend: Walkers,
        bin: Bin,
        now: f64,
        me: Entity,
        near: [Listener; 1],
        /// The friend's character in the host's game, where the friend's player is.
        theirs: Entity,
        /// Nothing the friend says gets through.
        cut: bool,
    }
    impl Both11 {
        fn new() -> Both11 {
            let me = pretend::with(|w| { w.humans = true; w.me });
            let theirs = pretend::add(Thing { pos: body(me).pos, model: 70, ..Thing::default() });
            let host = Sender { friends: vec![(1, theirs)], ..Sender::default() };
            let near = [Listener { id: 1, at: body(me).pos, beside: true }];
            Both11 { host, friend: Walkers::default().keeping_own(), bin: Bin::default(), now: pretend::time().unwrap().1, me, near, theirs, cut: false }
        }
        fn frame(&mut self, i: u32, real: &[Entity]) {
            pretend::step(16.0);
            self.now += 16.0;
            if i % 6 == 0 {
                let mut made = self.friend.made();
                made.push(self.theirs);
                for (_, c) in self.host.look(self.now, self.me, &self.near, &made, true) {
                    self.friend.hear_from(HOST_ID, Crowd::decode(&c.encode()).expect("a crowd"), self.now, true);
                }
                for (_, t) in self.host.armed(self.now, self.me, &self.near) {
                    self.friend.hear_guns(HOST_ID, &guns::Told::decode(&t.encode()).expect("guns"), self.now);
                }
            }
            // Made at once where they are told to be: how a copy is asked of the game is tried elsewhere.
            for s in self.friend.people.values_mut().filter(|s| s.entity.is_none()) {
                let e = pretend::add(Thing { pos: s.who.pos, model: s.who.model, hp: 150, most: 150, ..Thing::default() });
                s.made(e, self.now);
            }
            let mut not = real.to_vec();
            not.push(self.theirs);
            self.friend.run(self.now, self.me, [0.0; 3], &|_| None, &not, true, &mut self.bin);
            for (_, h) in if self.cut { Vec::new() } else { self.friend.hits(self.now) } {
                self.host.hit(1, &Hits::decode(&h.encode()).expect("hits"), self.now);
            }
            self.host.settle(self.now, self.me);
        }
        fn copy_of(&self, e: Entity) -> Option<Entity> {
            self.host.ids.get(&e).and_then(|k| self.friend.with_id(k.id))
        }
    }

    #[test]
    fn piece11_one_of_the_story_the_friend_shoots_dies_once_at_the_host_and_lies_dead_at_the_friend() {
        let _game = pretend::start();
        let real = pretend::add(Thing { pos: THERE, model: 7, hp: 150, most: 150, story: true, ..Thing::default() });
        let mut b = Both11::new();
        let (mut copy, mut shot_at) = (None, None);
        let mut copies = HashSet::new();
        for i in 0..900 {
            b.frame(i, &[real]);
            let c = b.copy_of(real);
            copies.extend(c);
            copy = copy.or(c);
            if let Some(c) = copy.filter(|_| shot_at.is_none() && i > 150) {
                pretend::with(|w| { let t = w.all.get_mut(&c).unwrap(); (t.hp, t.dead, t.harmed) = (0, true, true) });
                shot_at = Some(i);
            }
        }
        println!("piece11: friend knows {:?}, host sent {}, ids {:?}, made {}", b.friend.count(), b.host.sent, b.host.ids.values().map(|k| k.id).collect::<Vec<_>>(), pretend::often("made"));
        let copy = copy.expect("the friend sees a copy");
        let k = &b.host.ids[&real];
        println!("piece11: shot at frame {shot_at:?}; real: dead {} hp {}, killed {} times; copy: dead {} seen {}; copies made {}; owed {}",
            body(real).dead, body(real).hp, k.killed.1, body(copy).dead, !body(copy).unseen, copies.len(), b.host.owed.len());
        assert!(body(real).dead, "dies in the host's game");
        assert_eq!(k.killed.1, 1, "once");
        assert!(body(copy).dead && b.copy_of(real) == Some(copy) && copies.len() == 1, "lies dead in the friend's game, the same body");
        assert_eq!(odd(), Vec::<String>::new());
    }

    /// The friend kills somebody while the line is gone, and joins again half a minute later under another number. In a game
    /// begun anew over there it is somebody else who has that number, and they live.
    #[test]
    fn whoever_was_killed_while_the_line_was_gone_dies_once_it_is_back() {
        for same in [true, false] {
            let _game = pretend::start();
            let real = pretend::add(Thing { pos: THERE, model: 7, hp: 150, most: 150, ..Thing::default() });
            let mut b = Both11::new();
            (0..200).for_each(|i| b.frame(i, &[real]));
            let copy = b.copy_of(real).expect("the friend sees a copy");
            b.cut = true;
            pretend::with(|w| { let t = w.all.get_mut(&copy).unwrap(); (t.hp, t.dead, t.harmed) = (0, true, true) });
            (0..60).for_each(|i| b.frame(i, &[real]));
            assert!(!body(real).dead);
            b.friend.new_player(HOST_ID, same);
            b.host.new_player(1);
            b.cut = false;
            (0..200).for_each(|i| b.frame(i, &[real]));
            assert_eq!(body(real).dead, same);
            // Told of just before it broke, and not done yet: that is done whoever sits there now.
            let other = pretend::add(Thing { pos: THERE, model: 7, hp: 150, most: 150, ..Thing::default() });
            (0..60).for_each(|i| b.frame(i, &[real, other]));
            let id = b.host.ids[&other].id;
            b.host.hit(1, &Hits(vec![Hit { id, lost: 150, dead: true }]), b.now);
            b.host.new_player(1);
            (0..60).for_each(|i| b.frame(i, &[real, other]));
            assert!(body(other).dead);
        }
    }

    #[test]
    fn piece11_one_of_the_story_who_shoots_at_the_friend_is_seen_armed_aiming_and_firing_and_does_no_harm() {
        let _game = pretend::start();
        let me = pretend::with(|w| w.me);
        let gun = pretend::add(Thing { model: 9, ..Thing::default() });
        // In the host's game they fight the friend's character, which stands where the friend's player stands.
        let mut b = Both11::new();
        let real = pretend::add(Thing { pos: THERE, model: 7, hp: 150, most: 150, story: true, foe: b.theirs, weapon: RIFLE, has: vec![RIFLE], arm: gun, ..Thing::default() });
        let mut copy = None;
        let before = body(me).hp;
        for i in 0..400 {
            pretend::with(|w| w.all.get_mut(&real).unwrap().fires = i > 120 && i % 30 == 0);
            b.frame(i, &[real]);
            if let Some(c) = b.copy_of(real).filter(|_| copy.is_none()) {
                pretend::with(|w| { let t = w.all.get_mut(&c).unwrap(); (t.has, t.arm) = (vec![RIFLE], gun) });
                copy = Some(c);
            }
        }
        let copy = copy.expect("the friend sees a copy");
        let shots = pretend::often("SHOOT_SINGLE_BULLET_BETWEEN_COORDS_IGNORE_ENTITY");
        let bullets = pretend::with(|w| w.bullets.clone());
        println!("piece11: the copy holds {:X}, aiming {:?}, aimed {} times, {shots} shots: {bullets:?}", body(copy).weapon, b.friend.people.values().next().map(|p| p.doing == Doing::Aiming), pretend::often("TASK_GO_TO_COORD_WHILE_AIMING_AT_COORD"));
        assert_eq!(body(copy).weapon, RIFLE, "holds the weapon");
        assert!(b.friend.people.values().any(|p| p.doing == Doing::Aiming), "aims");
        assert!(shots >= 5, "fires");
        let at = body(me).pos;
        for (to, damage) in &bullets {
            assert_eq!(*damage, 0, "a copy's shot does no harm");
            assert!(distance(*to, [at[0], at[1], at[2] + 0.5]) > 0.5, "goes past the player");
        }
        assert_eq!(body(me).hp, before);
    }


    #[test]
    fn an_armed_enemy_is_told_of_with_whom_they_fight_and_each_shot() {
        let _game = pretend::start();
        let me = pretend::with(|w| { w.humans = true; w.me });
        let friend = pretend::add(Thing { pos: [5.0, 0.0, 0.0], model: 70, ..Thing::default() });
        let one = |x: f32, foe, weapon| pretend::add(Thing { pos: [x, 0.0, 0.0], model: 7, hp: 100, most: 100, foe, weapon, ..Thing::default() });
        let (a, b, _calm, far) = (one(10.0, friend, RIFLE), one(12.0, me, RIFLE), one(14.0, Entity::default(), 0), one(110.0, friend, RIFLE));
        let mut host = Sender { friends: vec![(1, friend)], ..Sender::default() };
        let near = [Listener { id: 1, at: [5.0, 0.0, 0.0], beside: true }];
        let (mut said, mut shots) = (Vec::new(), 0u8);
        for i in 0..200 {
            pretend::step(16.0);
            let now = pretend::time().unwrap().1;
            if i % 5 == 0 { host.look(now, me, &near, &[friend], true); }
            // A single shot is seen in one frame only.
            let fires = i > 60 && i % 40 == 0;
            shots += u8::from(fires);
            pretend::with(|w| w.all.get_mut(&a).unwrap().fires = fires);
            said.extend(host.armed(now, me, &near));
        }
        let ids = [a, b, far].map(|e| host.ids[&e].id);
        let last = &said.last().unwrap().1;
        let of = |id: u16| last.all.iter().find(|x| x.id == id).copied();
        assert_eq!(of(ids[0]), Some(guns::Armed { id: ids[0], weapon: RIFLE, at: At::You, shots }));
        assert_eq!(of(ids[1]).map(|x| x.at), Some(At::Me));
        assert_eq!((of(ids[2]), last.all.len(), last.police), (None, 2, false));
        assert!((20..30).contains(&said.len()), "{} messages in 3.2 s", said.len());
        // They come first of those whose whole body is told, although others stand nearer.
        for x in 0..12 { one(8.5 + x as f32 * 0.1, Entity::default(), 0); }
        host.look(pretend::time().unwrap().1, me, &near, &[friend], true);
        let bodies = host.closest(&near);
        assert!(bodies.len() == BODIES + 2 && [a, b].iter().all(|e| bodies.iter().any(|o| o.1 == *e)));
        // Without anything in their hands any more: said twice, then nothing.
        pretend::with(|w| for e in [a, b] { w.all.get_mut(&e).unwrap().weapon = 0 });
        let mut empty = 0;
        for _ in 0..100 {
            pretend::step(16.0);
            empty += host.armed(pretend::time().unwrap().1, me, &near).iter().filter(|t| t.1.all.is_empty()).count();
        }
        assert_eq!(empty, 2);
    }

    #[test]
    fn a_copy_takes_the_weapon_aims_and_shoots_and_puts_it_away_after() {
        let _game = pretend::start();
        let (mut s, all) = Street::with(1..=2);
        let gun = pretend::add(Thing { model: 9, ..Thing::default() });
        pretend::with(|w| { let t = w.all.get_mut(&all[0]).unwrap(); (t.has, t.arm) = (vec![RIFLE], gun) });
        let tell = |s: &mut Street, shots: u8| s.w.hear_guns(0, &guns::Told { time: s.now as u32, police: false, all: vec![guns::Armed { id: 1, weapon: RIFLE, at: At::You, shots }] }, s.now);
        for i in 0..20 {
            tell(&mut s, 250u8.wrapping_add(i));
            s.goes_on(150.0, 2, Act::Up, THERE, |_| false);
        }
        assert_eq!((body(all[0]).weapon, body(all[1]).weapon), (RIFLE, 0));
        assert!(s.w.people[&1].doing == Doing::Aiming && s.w.people[&2].doing != Doing::Aiming);
        assert_eq!(pretend::often("SHOOT_SINGLE_BULLET_BETWEEN_COORDS_IGNORE_ENTITY"), 19);
        let aimed = pretend::often("TASK_GO_TO_COORD_WHILE_AIMING_AT_COORD");
        assert!((1..=3).contains(&aimed), "{aimed} orders in 3 s");
        // One who says nothing more of it.
        s.goes_on(4.5 * GUNS_MS, 2, Act::Up, THERE, |_| false);
        assert!(body(all[0]).weapon == 0 && s.w.people[&1].guns.is_none() && s.w.people[&1].doing != Doing::Aiming);
        // From somebody else, or of somebody who isn't there.
        s.w.hear_guns(3, &guns::Told { time: s.now as u32 + 9, police: false, all: vec![guns::Armed { id: 1, weapon: RIFLE, at: At::You, shots: 0 }, guns::Armed { id: 99, weapon: RIFLE, ..guns::Armed::default() }] }, s.now);
        assert!(s.w.people.values().all(|p| p.guns.is_none()));
        assert_eq!(odd(), Vec::<String>::new());
    }

    #[test]
    fn who_died_by_the_hosts_hand_is_not_told_back() {
        let _game = pretend::start();
        let (mut s, _) = Street::with(1..=1);
        s.goes_on(1000.0, 1, Act::Down, THERE, |_| false);
        for _ in 0..30 {
            s.goes_on(100.0, 1, Act::Dead, THERE, |_| false);
            assert!(s.w.hits(s.now).is_empty());
        }
    }

    fn comes_up_to(s: &mut Street, pos: [f32; 3], ms: f64) -> Vec<(bool, bool)> {
        let mut seen = Vec::new();
        for _ in 0..(ms / 16.0) as u32 {
            pretend::step(16.0);
            s.now += 16.0;
            let who = Someone { id: 1, model: 700, pos, act: Act::Dead, ..Someone::default() };
            s.w.hear_from(0, Crowd { time: s.now as u32, people: vec![who] }, s.now, true);
            s.w.run(s.now, pretend::with(|w| w.me), [0.0; 3], &|_| None, &[], false, &mut s.bin);
            if let Some(e) = s.w.people[&1].entity {
                let b = body(e);
                seen.push((!b.unseen, b.dead));
            }
        }
        seen
    }

    #[test]
    fn one_who_died_before_the_player_came_is_never_seen_to_stand() {
        let _game = pretend::start();
        let mut s = Street { w: Walkers::default(), bin: Bin::default(), now: pretend::time().unwrap().1 };
        assert!(comes_up_to(&mut s, [80.0, 0.0, 0.0], 8000.0).is_empty());
        let seen = comes_up_to(&mut s, [50.0, 0.0, 0.0], 8000.0);
        assert!(seen.iter().all(|(seen, dead)| !seen || *dead), "stood there");
        assert_eq!(seen.last(), Some(&(true, true)));
        assert_eq!((s.w.count(), s.w.stay().0), ((1, 1), 1));
    }

    #[test]
    fn who_dies_too_far_off_to_be_laid_down_does_not_stand_there() {
        let _game = pretend::start();
        let (mut s, all) = Street::with(1..=1);
        let far = [80.0, 0.0, 0.0];
        pretend::with(|w| w.all.get_mut(&all[0]).unwrap().pos = far);
        s.goes_on(2000.0, 1, Act::Dead, far, |_| false);
        assert_eq!((s.w.people[&1].entity, body(all[0]).dead), (None, false));
        let (mut s, all) = Street::with(1..=1);
        s.goes_on(2000.0, 1, Act::Dead, THERE, |_| false);
        pretend::with(|w| { let me = w.me; w.all.get_mut(&me).unwrap().pos = [-90.0, 0.0, 0.0] });
        s.goes_on(20_000.0, 1, Act::Dead, THERE, |_| false);
        assert_eq!((s.w.people[&1].entity, body(all[0]).dead), (Some(all[0]), true));
    }

    #[test]
    fn a_body_the_hosts_game_takes_away_does_not_vanish_before_this_players_eyes() {
        for sees in [true, false] {
            let _game = pretend::start();
            let (mut s, all) = Street::with(1..=2);
            s.goes_on(2000.0, 2, Act::Dead, THERE, |_| false);
            pretend::with(|w| w.sees = sees);
            s.goes_on(5000.0, 1, Act::Dead, THERE, |_| false);
            assert_eq!((s.w.on.len(), s.w.made().contains(&all[1])), (usize::from(sees), sees));
            s.goes_on(2000.0, 2, Act::Dead, THERE, |_| false);
            assert!(s.w.on.is_empty() && s.w.people[&2].entity == sees.then_some(all[1]) && s.w.people[&1].entity == Some(all[0]));
            s.goes_on(5000.0, 1, Act::Dead, THERE, |_| false);
            pretend::with(|w| w.sees = false);
            s.goes_on(ON_MS, 1, Act::Dead, THERE, |_| false);
            assert!(s.w.on.is_empty() && !s.w.made().contains(&all[1]));
        }
    }

    #[test]
    fn bodies_are_told_of_before_the_people_who_come_to_look_and_cost_no_more() {
        let _game = pretend::start();
        pretend::with(|w| w.humans = true);
        let me = pretend::with(|w| w.me);
        let at = |x: f32| Thing { pos: [x, 0.0, 0.0], model: 7, hp: 100, most: 100, ..Thing::default() };
        let mut host = Sender::default();
        let look = |host: &mut Sender| {
            pretend::step(90.0);
            pretend::asked();
            let c = host.tell_one(pretend::time().unwrap().1, me, [0.0; 3]);
            (c, pretend::asked())
        };
        let bodies: Vec<Entity> = (0..10).map(|i| pretend::add(at(90.0 + i as f32))).collect();
        let stand = (look(&mut host), look(&mut host).1).1;
        bodies.iter().for_each(|e| pretend::with(|w| w.all.get_mut(e).unwrap().dead = true));
        look(&mut host);
        assert!(look(&mut host).1 <= stand);
        (0..100).for_each(|i| { pretend::add(at(60.0 + i as f32 * 0.2)); });
        for _ in 0..5 {
            let (c, _) = look(&mut host);
            let told: HashSet<u16> = c.people.iter().filter(|p| p.act == Act::Dead).map(|p| p.id).collect();
            assert_eq!((c.people.len(), told.len(), host.bodies), (MOST_SENT, 10, 10));
            assert!(bodies.iter().all(|e| told.contains(&host.ids[e].id)));
            assert_eq!(host.left_out, [0, 0, 110 - MOST_SENT]);
        }
    }

    #[test]
    fn those_killed_far_off_wait_for_the_host_at_little_cost() {
        let _game = pretend::start();
        pretend::with(|w| w.humans = true);
        let me = pretend::with(|w| w.me);
        let far = [100.0, 0.0, 0.0];
        let all: Vec<Entity> = (0..30).map(|_| pretend::add(Thing { pos: far, model: 7, hp: 100, most: 100, ..Thing::default() })).collect();
        let mut host = Sender::default();
        let frames = |host: &mut Sender, n: u32| {
            let mut asked = 0;
            for i in 0..n {
                pretend::step(16.0);
                let now = pretend::time().unwrap().1;
                if i % 6 == 0 { host.tell_one(now, me, far); }
                pretend::asked();
                host.settle(now, me);
                asked += pretend::asked();
            }
            asked as f32 / n as f32
        };
        frames(&mut host, 1);
        host.hit(1, &Hits(all.iter().map(|e| Hit { id: host.ids[e].id, lost: 100, dead: true }).collect()), pretend::time().unwrap().1);
        let cost = frames(&mut host, 4000);
        assert!(cost < 5.0 && host.bodies == 30 && all.iter().all(|e| !body(*e).dead), "{cost} questions a frame");
        pretend::with(|w| w.all.get_mut(&me).unwrap().pos = [60.0, 0.0, 0.0]);
        frames(&mut host, 200);
        assert!(all.iter().all(|e| body(*e).dead));
    }

    #[test]
    fn a_death_that_does_not_take_is_asked_for_again_and_given_up_in_the_end() {
        let _game = pretend::start();
        pretend::with(|w| w.humans = true);
        let me = pretend::with(|w| w.me);
        let e = pretend::add(Thing { pos: THERE, model: 7, ..Thing::default() });
        let mut host = Sender::default();
        let mut acts = Vec::new();
        for i in 0..1000 {
            pretend::step(16.0);
            let now = pretend::time().unwrap().1;
            if i % 6 == 0 {
                acts.push(host.tell_one(now, me, THERE).people[0].act);
            }
            if i == 3 {
                host.hit(1, &Hits(vec![Hit { id: host.ids[&e].id, lost: 0, dead: true }]), now);
            }
            host.settle(now, me);
            pretend::with(|w| w.all.get_mut(&e).unwrap().dead = false);
        }
        assert_eq!(pretend::often("APPLY_DAMAGE_TO_PED"), u32::from(KILLS));
        let up = acts.iter().rposition(|a| *a == Act::Dead).unwrap() + 1;
        assert!(acts[0] == Act::Up && acts[1..up].iter().all(|a| *a == Act::Dead) && (40..90).contains(&up), "{up}");
        assert!(host.owed.is_empty() && host.ids[&e].fell.is_none());
    }

    #[test]
    fn who_this_player_threw_stays_where_they_were_seen_to_land() {
        let _game = pretend::start();
        let (mut s, all) = Street::with(1..=1);
        pretend::with(|w| w.all.get_mut(&all[0]).unwrap().dead = true);
        s.goes_on(400.0, 1, Act::Up, THERE, |_| false);
        pretend::asked();
        s.goes_on(6000.0, 1, Act::Dead, [17.0, 0.0, 0.0], |_| false);
        assert_eq!((s.w.people[&1].entity, pretend::often("SET_ENTITY_VELOCITY")), (Some(all[0]), 0));
    }

    #[test]
    fn each_of_three_friends_is_told_of_their_own_street_and_all_know_someone_by_one_number() {
        let _game = pretend::start();
        let me = pretend::with(|w| { w.humans = true; w.me });
        let mut dice = 1u32;
        let mut next = |most: f32| { dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (dice >> 8) as f32 / 16_777_216.0 * most };
        for middle in [-200.0, 200.0] {
            for _ in 0..100 {
                pretend::add(Thing { model: 77, pos: [middle + next(120.0) - 60.0, next(120.0) - 60.0, 0.0], ..Thing::default() });
            }
        }
        let mut host = Sender::default();
        let friends = |off: f32| [(1, -200.0), (2, -190.0), (3, 200.0)].map(|(id, x)| Listener { id, at: [x, off, 0.0], beside: true });
        let mut numbers: HashMap<u16, (u64, [i32; 2])> = HashMap::new();
        let mut before: Vec<HashSet<u16>> = vec![HashSet::new(); 3];
        for round in 0..30 {
            let off = if round % 2 == 0 { 1.5 } else { -1.5 };
            let all = host.look(pretend::time().unwrap().1, me, &friends(off), &[], true);
            assert_eq!(all.iter().map(|c| (c.0, c.1.people.len())).collect::<Vec<_>>(), [(1, MOST_SENT), (2, MOST_SENT), (3, MOST_SENT)]);
            for (i, (_, crowd)) in all.iter().enumerate() {
                let side = if i < 2 { -200.0 } else { 200.0 };
                assert!(crowd.people.iter().all(|p| (p.pos[0] - side).abs() < 61.0));
                for p in &crowd.people {
                    let is = (p.model, [p.pos[0].round() as i32, p.pos[1].round() as i32]);
                    assert_eq!(*numbers.entry(p.id).or_insert(is), is, "one number, one person");
                }
                let ids: HashSet<u16> = crowd.people.iter().map(|p| p.id).collect();
                assert!(round == 0 || ids.symmetric_difference(&before[i]).count() == 0, "nobody comes and goes with a step");
                before[i] = ids;
            }
            pretend::step(100.0);
        }
        assert!(host.ids.values().filter(|k| k.sent & Hearers::mask(1) != 0).count() == MOST_SENT);
        assert!(host.with_id(*before[2].iter().next().unwrap()).is_some());
    }

    #[test]
    fn two_friends_hurt_the_same_person_and_both_count() {
        let _game = pretend::start();
        let me = pretend::with(|w| { w.humans = true; w.me });
        let e = pretend::add(Thing { model: 77, pos: THERE, hp: 200, ..Thing::default() });
        let mut host = Sender::default();
        host.tell_one(pretend::time().unwrap().1, me, THERE);
        let id = host.ids[&e].id;
        for (by, lost) in [(1, 30), (2, 30), (1, 30), (2, 50)] {
            host.hit(by, &Hits(vec![Hit { id, lost, dead: false }]), pretend::time().unwrap().1);
            for _ in 0..20 {
                pretend::step(16.0);
                host.settle(pretend::time().unwrap().1, me);
            }
        }
        assert_eq!((host.ids[&e].lost[1], host.ids[&e].lost[2], host.hurt), (30, 50, 3));
    }

    #[test]
    fn who_fights_one_friend_is_seen_by_the_others_to_fight_them() {
        for (act, over) in [(Act::BrawlWith(3), (3, 0xFFFF_FF03)), (Act::BrawlYou, (8, 0)), (Act::Brawl, (7, 0))] {
            assert_eq!(act.pack(), over);
            assert_eq!(Act::unpack(over.0, over.1), Some(act));
            assert!(act.posed() && act.fight());
        }
    }

    #[test]
    fn two_players_police_never_push_each_other_out() {
        let who = |id: u16, x: f32| Someone { id, model: 7, pos: [x, 0.0, 0.0], ..Someone::default() };
        let mut w = Walkers::default().keeping_own();
        let far = |from: Id| u16::from(from) << 13;
        for t in 0..10u32 {
            let now = f64::from(t) * 150.0;
            w.hear_from(1, Crowd { time: 90_000 + t * 150, people: vec![who(far(1) | 5, 1.0)] }, now, true);
            w.hear_from(2, Crowd { time: 10 + t * 150, people: vec![who(far(2) | 5, 2.0)] }, now, true);
            w.hear_from(2, Crowd { time: 11 + t * 150, people: vec![who(far(1) | 5, 9.0)] }, now, true);
        }
        assert_eq!(w.people.len(), 2);
        assert!(w.people[&(far(1) | 5)].who.pos[0] == 1.0 && w.people[&(far(2) | 5)].from == 2 && w.active(2000.0));
        let mut r = Reports::default();
        r.add(1, Hit { id: 5, lost: 1, dead: false });
        r.add(2, Hit { id: 6, lost: 1, dead: false });
        let mut to: Vec<Id> = r.due(1.0).into_iter().map(|h| h.0).collect();
        to.sort_unstable();
        assert_eq!(to, [1, 2]);
    }

    /// Found by [`a_street_over_a_bad_line_for_minutes`], left for the code to be put right: a copy that lies here
    /// after the host's fall and then dies here (this player killed it, and the host never heard or couldn't kill
    /// theirs yet), told to stand again, has its tasks cleared although it is dead. `Shown::drive` calls
    /// `game::get_out_now` for whoever was `Doing::Lying` without `lie.fell`, before it looks at `self.lying`.
    #[test]
    fn a_copy_that_died_here_is_not_told_to_get_up() {
        let _game = pretend::start();
        let (mut s, all) = Street::with(1..=1);
        s.goes_on(3000.0, 1, Act::Down, THERE, |_| false);
        pretend::with(|w| w.all.get_mut(&all[0]).unwrap().dead = true);
        s.goes_on(1000.0, 1, Act::Down, THERE, |_| false);
        s.goes_on(1000.0, 1, Act::Up, THERE, |_| false);
        assert_eq!(odd(), Vec::<String>::new());
    }

    /// Rolls for [`a_street_over_a_bad_line_for_minutes`].
    struct Dice(u64);
    impl Dice {
        fn of(&mut self, from: f32, to: f32) -> f32 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            from + (to - from) * ((self.0 >> 40) as f32 / 16_777_216.0)
        }
        /// So many times a second, rolled each frame of 16 ms.
        fn often(&mut self, a_second: f32) -> bool {
            self.of(0.0, 1.0) < a_second * 0.016
        }
        fn pick<T: Copy>(&mut self, of: &[T]) -> Option<T> {
            (!of.is_empty()).then(|| of[(self.of(0.0, of.len() as f32) as usize).min(of.len() - 1)])
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Says {
        Crowd,
        Guns,
        Hits,
    }

    /// The host's game and the friend's, each a whole [`pretend`] world, taking turns in this thread.
    struct Town {
        d: Dice,
        now: f64,
        away: game::pretend::World,
        host: Sender,
        walkers: Walkers,
        bin: Bin,
        line: Vec<(f64, bool, Says, Vec<u8>)>,
        lose: f32,
        late: f32,
        cut: f64,
        perfect: bool,
        crowd_at: f64,
        me: Entity,
        friend: Entity,
        friend_me: Entity,
        host_there: Entity,
        friend_at: [f32; 3],
        cars: Vec<Entity>,
        /// What the friend took off each, by their number.
        dealt: HashMap<u16, u32>,
        /// Where each of the host's people is and how they go, by number, for the friend's game to move its copies by.
        street: HashMap<u16, ([f32; 3], [f32; 3])>,
        host_at: [f32; 3],
        sent: [u32; 3],
        heard: [u32; 3],
        models: u64,
        /// Every number each of the host's people had.
        numbers: HashMap<Entity, HashSet<u16>>,
    }

    const HP: u16 = 150;

    fn change(e: Entity, f: impl FnOnce(&mut Thing)) {
        pretend::with(|w| if let Some(t) = w.all.get_mut(&e) { f(t) });
    }

    fn swap(away: &mut game::pretend::World) {
        pretend::with(|w| std::mem::swap(w, away));
    }

    impl Town {
        fn new(seed: u64) -> Town {
            let mut d = Dice(seed);
            let me = pretend::with(|w| { w.humans = true; w.me });
            change(me, |t| *t = Thing::default());
            let now = pretend::time().unwrap().1;
            let friend_at = [d.of(-30.0, 30.0), d.of(-30.0, 30.0), 0.0];
            let friend = pretend::add(Thing { pos: friend_at, model: 70, hp: 200, most: 200, ..Thing::default() });
            let mut away = game::pretend::World::default();
            (away.ms, away.frame, away.fists, away.humans) = (now, pretend::time().unwrap().0, 1.0, true);
            swap(&mut away);
            let friend_me = pretend::add(Thing { pos: friend_at, model: 70, hp: 200, most: 200, ..Thing::default() });
            pretend::with(|w| w.me = friend_me);
            let host_there = pretend::add(Thing { model: 71, hp: 200, most: 200, ..Thing::default() });
            swap(&mut away);
            let mut t = Town { d, now, away, host: Sender { friends: vec![(1, friend)], ..Sender::default() }, walkers: Walkers::default(), bin: Bin::default(), line: Vec::new(),
                lose: 0.0, late: 0.0, cut: 0.0, perfect: false, crowd_at: 0.0, me, friend, friend_me, host_there, friend_at, host_at: [0.0; 3], cars: Vec::new(), dealt: HashMap::new(), street: HashMap::new(), sent: [0; 3], heard: [0; 3], models: 0, numbers: HashMap::new() };
            t.lose = t.d.of(0.0, 0.35);
            t.late = t.d.of(20.0, 300.0);
            for _ in 0..t.d.of(10.0, 45.0) as u32 {
                t.someone_new();
            }
            t
        }

        /// Everyone their own model: the game makes no more than eight of one in ten seconds, by the clock on the wall.
        fn model(&mut self) -> u64 {
            self.models += 1;
            0x5EED_0000 + self.models
        }

        fn someone_new(&mut self) {
            let (way, far) = (self.d.of(-3.2, 3.2), self.d.of(2.0, 75.0));
            let speed = self.d.pick(&[0.0, 0.0, 1.2, 1.4, 1.6, 5.0]).unwrap();
            let pos = [far * way.cos(), far * way.sin(), 0.0];
            let story = self.d.of(0.0, 1.0) < 0.1;
            pretend::add(Thing { pos, vel: [speed * way.sin(), -speed * way.cos(), 0.0], model: self.model(), hp: HP, most: HP, story, ..Thing::default() });
        }

        fn people(&self) -> Vec<Entity> {
            let (me, friend) = (self.me, self.friend);
            pretend::with(|w| w.order.iter().copied().filter(|e| *e != me && *e != friend && !w.all[e].car).collect())
        }

        /// Whatever happens in the host's street: people die, fall, arm themselves, drive off, go and come.
        fn trouble(&mut self) {
            let all = self.people();
            let some = |d: &mut Dice| d.pick(&all);
            let ms = self.now;
            if self.d.often(0.05)
                && let Some(e) = some(&mut self.d)
            {
                change(e, |t| (t.dead, t.vel) = (true, [0.0; 3]));
            }
            if self.d.often(0.15)
                && let Some(e) = some(&mut self.d)
            {
                let long = f64::from(self.d.of(800.0, 4000.0));
                change(e, |t| t.limp = ms + long);
            }
            if self.d.often(0.1)
                && let Some(e) = some(&mut self.d)
            {
                let foe = self.d.pick(&[self.me, self.friend, Entity::default()]).unwrap();
                change(e, |t| (t.has, t.weapon, t.foe) = (vec![RIFLE], RIFLE, foe));
            }
            if self.d.often(0.05)
                && let Some(e) = some(&mut self.d)
            {
                change(e, |t| (t.weapon, t.foe, t.fires) = (0, Entity::default(), false));
            }
            if self.d.often(0.08)
                && let Some(e) = some(&mut self.d)
            {
                let (foe, long) = (self.d.pick(&[self.me, self.friend]).unwrap(), f64::from(self.d.of(500.0, 6000.0)));
                change(e, |t| (t.melee, t.foe) = (ms + long, foe));
            }
            // The host walks about too, not far.
            if self.d.often(0.2) {
                let (way, speed) = (self.d.of(-3.2, 3.2), self.d.pick(&[0.0, 1.4, 5.0]).unwrap());
                change(self.me, |t| t.vel = if distance(t.pos, [0.0; 3]) > 30.0 { t.pos.map(|p| -p / 15.0) } else { [speed * way.sin(), -speed * way.cos(), 0.0] });
            }
            if self.d.often(0.03)
                && let Some(e) = some(&mut self.d)
                && !game::in_vehicle(e)
            {
                let (pos, way) = (game::position(e), self.d.of(-3.2, 3.2));
                let speed = self.d.of(0.0, 14.0);
                let mut seats = [Entity::default(); 16];
                seats[1] = e;
                self.cars.push(pretend::add(Thing { car: true, model: 20, pos: [pos[0] + 1.0, pos[1], pos[2]], vel: [speed * way.sin(), -speed * way.cos(), 0.0], seats, ..Thing::default() }));
            }
            if self.d.often(0.02)
                && let Some(c) = self.d.pick(&self.cars)
            {
                // Out again, wherever the car is.
                pretend::with(|w| {
                    let t = w.all.get_mut(&c).unwrap();
                    t.vel = [0.0; 3];
                    let out = std::mem::take(&mut t.seats[1]);
                    let pos = t.pos;
                    w.all.entry(out).and_modify(|t| (t.pos, t.vel) = ([pos[0] - 1.5, pos[1], pos[2]], [0.0; 3]));
                });
            }
            if self.d.often(0.05)
                && let Some(e) = some(&mut self.d)
            {
                pretend::remove(e);
            }
            if self.d.often(0.08) && all.len() < 60 {
                self.someone_new();
            }
            if self.d.often(0.3)
                && let Some(e) = some(&mut self.d)
            {
                let (way, speed) = (self.d.of(-3.2, 3.2), self.d.pick(&[0.0, 1.0, 1.4, 1.8, 3.0, 6.0]).unwrap());
                change(e, |t| if !t.dead { t.vel = [speed * way.sin(), -speed * way.cos(), 0.0] });
            }
            // Those who shoot do so a frame at a time.
            let shoot = self.d.of(0.0, 1.0) < 0.05;
            pretend::with(|w| w.all.values_mut().for_each(|t| t.fires = shoot && t.weapon != 0 && !t.dead));
            // Who walks off too far goes home, and those in a car go with it.
            pretend::with(|w| {
                let cars: Vec<([f32; 3], Entity)> = w.all.values().filter(|t| t.car).map(|t| (t.pos, t.seats[1])).collect();
                for (pos, e) in cars {
                    w.all.entry(e).and_modify(|t| (t.pos, t.vel) = (pos, [0.0; 3]));
                }
                w.all.values_mut().filter(|t| !t.car && distance(t.pos, [0.0; 3]) > 140.0).for_each(|t| t.vel = t.pos.map(|p| -p / 100.0));
            });
            self.cars.retain(|c| pretend::with(|w| w.all.contains_key(c)));
        }

        fn send(&mut self, to_friend: bool, says: Says, b: Vec<u8>) {
            self.sent[says as usize] += 1;
            if !self.perfect && (self.now < self.cut || self.d.of(0.0, 1.0) < self.lose) {
                return;
            }
            let late = if self.perfect { 30.0 } else { self.d.of(10.0, self.late) };
            self.line.push((self.now + f64::from(late), to_friend, says, b.clone()));
            if !self.perfect && self.d.of(0.0, 1.0) < 0.03 {
                self.line.push((self.now + f64::from(self.d.of(10.0, 2.0 * self.late)), to_friend, says, b));
            }
        }

        fn arrived(&mut self, to_friend: bool) -> Vec<(Says, Vec<u8>)> {
            let now = self.now;
            let mut out = Vec::new();
            self.line.retain(|(at, to, says, b)| {
                let due = *at <= now && *to == to_friend;
                if due { out.push((*says, b.clone())) }
                !due
            });
            out
        }

        fn host_frame(&mut self, events: bool) {
            if events {
                self.trouble();
            }
            let friend_at = self.friend_at;
            change(self.friend, |t| t.pos = friend_at);
            for (says, b) in self.arrived(false) {
                assert_eq!(says, Says::Hits);
                self.heard[says as usize] += 1;
                self.host.hit(1, &Hits::decode(&b).expect("hits whole"), self.now);
            }
            let near = [Listener { id: 1, at: friend_at, beside: true }];
            if self.now - self.crowd_at >= 66.0 {
                self.crowd_at = self.now;
                for (id, crowd) in self.host.look(self.now, self.me, &near, &[self.friend], true) {
                    assert_eq!(id, 1);
                    crowd.parts().into_iter().for_each(|c| self.send(true, Says::Crowd, c.encode()));
                }
            }
            if self.host.sent > 0 {
                for (_, t) in self.host.armed(self.now, self.me, &near) {
                    self.send(true, Says::Guns, t.encode());
                }
            }
            self.host.settle(self.now, self.me);
            let ids: Vec<(Entity, u16)> = self.host.ids.iter().map(|(e, k)| (*e, k.id)).collect();
            ids.iter().for_each(|(e, id)| { self.numbers.entry(*e).or_default().insert(*id); });
            self.host_at = game::position(self.me);
            self.street = pretend::with(|w| ids.into_iter().filter_map(|(e, id)| w.all.get(&e).map(|t| (id, (t.pos, t.vel)))).collect());
            pretend::step(16.0);
        }

        /// In order of their numbers, so that the dice pick the same ones each time.
        fn copies(&self) -> Vec<(u16, Entity)> {
            let mut all: Vec<(u16, Entity)> = self.walkers.people.iter().filter_map(|(id, s)| s.entity.map(|e| (*id, e))).filter(|(_, e)| game::alive(*e)).collect();
            all.sort_unstable_by_key(|c| c.0);
            all
        }

        fn friend_frame(&mut self, events: bool) {
            let (me, there) = (self.friend_me, self.host_there);
            if events {
                if self.d.often(0.2) {
                    let (way, speed) = (self.d.of(-3.2, 3.2), self.d.pick(&[0.0, 1.4, 5.0]).unwrap());
                    change(me, |t| t.vel = [speed * way.sin(), -speed * way.cos(), 0.0]);
                }
                let copies = self.copies();
                let at = self.friend_at;
                let near: Vec<(u16, Entity)> = copies.into_iter().filter(|(_, e)| distance(game::position(*e), at) < 40.0 && !game::dead(*e)).collect();
                if self.d.often(0.4)
                    && let Some((id, e)) = self.d.pick(&near)
                {
                    let by = self.d.of(5.0, 60.0) as u16;
                    let took = pretend::with(|w| {
                        let t = w.all.get_mut(&e).unwrap();
                        let took = by.min(t.hp.saturating_sub(1));
                        (t.hp, t.harmed) = (t.hp - took, true);
                        took
                    });
                    *self.dealt.entry(id).or_default() += u32::from(took);
                }
                if self.d.often(0.04)
                    && let Some((_, e)) = self.d.pick(&near)
                {
                    change(e, |t| (t.dead, t.harmed) = (true, true));
                }
                if self.d.often(0.1)
                    && let Some((_, e)) = self.d.pick(&near)
                {
                    let long = f64::from(self.d.of(800.0, 3000.0));
                    let ms = self.now;
                    change(e, |t| t.limp = ms + long);
                }
            }
            // The friend keeps near the host. Copies get their health, and their legs follow whom they are of.
            let ids: HashMap<Entity, u16> = self.walkers.people.iter().filter_map(|(id, s)| s.entity.map(|e| (e, *id))).collect();
            let (street, host_at) = (&self.street, self.host_at);
            change(there, |t| t.pos = host_at);
            pretend::with(|w| {
                let t = w.all.get_mut(&me).unwrap();
                if distance(t.pos, [0.0; 3]) > 40.0 {
                    t.vel = t.pos.map(|p| -p / 20.0);
                }
                for (e, t) in w.all.iter_mut().filter(|(e, t)| **e != me && **e != there && !t.car) {
                    if t.most == 0 {
                        (t.hp, t.most) = (HP, HP);
                    }
                    let Some((pos, vel)) = ids.get(e).and_then(|id| street.get(id)) else { continue };
                    if !t.dead && t.limp <= w.ms && t.out <= w.ms && !t.held {
                        t.vel = std::array::from_fn(|i| if i == 2 { 0.0 } else { vel[i] + (pos[i] - t.pos[i]).clamp(-3.0, 3.0) });
                    }
                }
            });
            self.friend_at = game::position(me);
            for (says, b) in self.arrived(true) {
                self.heard[says as usize] += 1;
                match says {
                    Says::Crowd => self.walkers.hear_from(0, Crowd::decode(&b).expect("a crowd whole"), self.now, true),
                    Says::Guns => self.walkers.hear_guns(0, &guns::Told::decode(&b).expect("guns whole"), self.now),
                    Says::Hits => panic!("hits go to the host"),
                }
            }
            let ahead = self.friend_at;
            // As the mod has it: who is in the bin is nobody's to hide.
            let not: Vec<Entity> = [there].into_iter().chain(self.bin.people()).collect();
            self.walkers.run(self.now, me, ahead, &|id| (id == HOST_ID).then_some(there), &not, false, &mut self.bin);
            for (to, h) in self.walkers.hits(self.now) {
                assert_eq!(to, HOST_ID);
                self.send(false, Says::Hits, h.encode());
            }
            self.bin.empty(self.now);
            pretend::step(16.0);
        }

        fn frame(&mut self, events: bool) {
            self.host_frame(events);
            swap(&mut self.away);
            self.friend_frame(events);
            swap(&mut self.away);
            self.now += 16.0;
            game::FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if events && !self.perfect && self.d.often(0.05) {
                self.cut = self.now + f64::from(self.d.of(300.0, 6000.0));
            }
        }

        /// Whatever the pretend game found odd in the friend's world, and in the host's.
        fn odd_in_both(&mut self) -> (Vec<String>, Vec<String>) {
            let host = odd();
            swap(&mut self.away);
            let friend = odd();
            swap(&mut self.away);
            (friend, host)
        }
    }

    #[test]
    fn a_street_over_a_bad_line_for_minutes() {
        let _game = pretend::start();
        let seeds = std::env::var("STREETS").ok().and_then(|n| n.parse().ok()).unwrap_or(3u64);
        let from = std::env::var("STREETS_FROM").ok().and_then(|n| n.parse().ok()).unwrap_or(1u64);
        let minutes = std::env::var("STREET_MINUTES").ok().and_then(|n| n.parse().ok()).unwrap_or(1.0f64);
        for seed in from..from + seeds {
            let mut t = Town::new(seed);
            let end = t.now + minutes * 60_000.0;
            while t.now < end {
                t.frame(true);
            }
            let (friend, host) = t.odd_in_both();
            assert!(friend.is_empty() && host.is_empty(), "seed {seed}: the friend's game {friend:?}, the host's {host:?}");
            // Whatever the friend dealt counted once at most, whoever it was.
            for (e, k) in &t.host.ids {
                let dealt = t.dealt.get(&k.id).copied().unwrap_or(0);
                assert!(u32::from(k.lost[1]) <= dealt, "seed {seed}: {} counted of {dealt} dealt to {}", k.lost[1], k.id);
                // Under whatever numbers they had.
                let dealt: u32 = t.numbers[e].iter().map(|id| t.dealt.get(id).copied().unwrap_or(0)).sum();
                if let Some(b) = pretend::with(|w| w.all.get(e).cloned()).filter(|b| !b.dead) {
                    assert!(u32::from(HP - b.hp) <= dealt, "seed {seed}: {} taken off {} of {dealt} dealt", HP - b.hp, k.id);
                }
            }
            swap(&mut t.away);
            let copies = t.copies().len();
            swap(&mut t.away);
            let dead = pretend::with(|w| w.all.values().filter(|b| b.dead && !b.car).count());
            println!("seed {seed}: sent {:?}, heard {:?}, dealt {}, hurt {}, {dead} dead, {} known, {copies} copies, {} walk on", t.sent, t.heard, t.dealt.values().sum::<u32>(), t.host.hurt, t.walkers.people.len(), t.walkers.on.len());
            // A good line for a while and nothing new: the friend has what the host has.
            t.perfect = true;
            t.cut = 0.0;
            (0..800).for_each(|_| t.frame(false));
            swap(&mut t.away);
            let copies = t.copies();
            let at = t.friend_at;
            let near = copies.iter().filter(|(_, e)| distance(game::position(*e), at) < 50.0).count();
            let lying = copies.iter().filter(|(_, e)| distance(game::position(*e), at) < 50.0 && game::dead(*e)).count();
            println!("  after a good line: {near} copies near, {lying} of them dead");
            let wrong: Vec<String> = copies.iter().filter(|(id, e)| {
                let s = &t.walkers.people[id];
                let dead = game::dead(*e);
                distance(game::position(*e), at) < 50.0 && t.now - s.made_at > 3000.0 && dead != (s.who.act == Act::Dead) && !(dead && s.who.act == Act::Down)
            }).map(|(id, e)| format!("{id}: {:?} told, dead here {}", t.walkers.people[id].who.act, game::dead(*e))).collect();
            swap(&mut t.away);
            assert!(wrong.is_empty(), "seed {seed}: {wrong:?}");
            // The host goes quiet: in the end nothing of theirs is left.
            t.cut = f64::MAX;
            t.perfect = false;
            (0..(70_000.0 / 16.0) as u32).for_each(|_| t.frame(false));
            swap(&mut t.away);
            let left = pretend::with(|w| w.all.values().filter(|b| b.born.is_some()).count());
            swap(&mut t.away);
            assert!(t.walkers.people.is_empty() && t.walkers.on.is_empty() && left <= 3, "seed {seed}: {} known, {} walk on, {left} left over", t.walkers.people.len(), t.walkers.on.len());
            let (friend, host) = t.odd_in_both();
            assert!(friend.is_empty() && host.is_empty(), "seed {seed}, after the end: the friend's game {friend:?}, the host's {host:?}");
            pretend::with(|w| { let me = w.me; w.all.retain(|e, _| *e == me); w.order.retain(|e| *e == me); w.calls.clear() });
        }
    }
}
