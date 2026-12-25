use crate::game::{self, Entity};
use crate::motion::distance;

const TAG: u8 = 10;
const RADIO: u8 = 1;
const ROOM: u8 = 2;

fn fresh(last: &mut Option<u32>, time: u32) -> bool {
    let new = last.is_none_or(|l| time > l || l - time >= 5000);
    if new {
        *last = Some(time);
    }
    new
}

fn take<const N: usize>(b: &mut &[u8]) -> Option<[u8; N]> {
    let (head, rest) = b.split_first_chunk::<N>()?;
    *b = rest;
    Some(*head)
}

fn flag(b: &mut &[u8]) -> Option<bool> {
    match take::<1>(b)?[0] {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn able(names: &[&'static str]) -> bool {
    names.iter().all(|n| game::exists(n))
}

const RADIO_MS: f64 = 500.0;
const LOOK_MS: f64 = 100.0;
const SETTLE_MS: f64 = 3000.0;
const DWELL_MS: f64 = 1500.0;
const RADIO_SILENCE_MS: f64 = 3000.0;
const PRESS_MS: f64 = 100.0;
const TAP_MS: f64 = 900.0;
const NEAR: f32 = 1.5;
const LONGEST_SONG: f32 = 7200.0;

const RADIO_NEEDS: [&str; 3] = ["GET_PLAYER_RADIO_STATION_INDEX", "GET_RADIO_STATION_NAME", "DOES_PLAYER_VEH_HAVE_RADIO"];
const BUTTON: &str = "SET_CONTROL_VALUE_NEXT_FRAME";

const SONG_AT: &str = "_0x9F04FC8DDB7DC4CA";
const SONG_LENGTH: &str = "_0xBD161DCEA2827A85";
const SONG_LABEL: &str = "_0x82C12348BE8EF532";
const SONG_SEEK: &str = "_0xB5F36A8274590B89";

const STATIONS: [(&str, &str); 16] = [
    ("radio_03_blonded", "Blonded"), ("radio_la_ola", "La Ola"), ("radio_symphony_fm", "Symphony FM"),
    ("radio_the_chamber", "The Chamber"), ("radio_emotion", "Emotion"), ("radio_flash_fm", "Flash FM"),
    ("radio_vcrr", "VCRR"), ("radio_cocoteo_fm", "Cocoteo FM"), ("radio_honey_fm", "Honey FM"),
    ("radio_v_rock", "V-Rock"), ("radio_dirty_south_classics", "Dirty South Classics"), ("radio_the_wipe", "The Wipe"),
    ("radio_stockyard_fm", "Stockyard FM"), ("radio_circoloco", "Circoloco"), ("radio_back_country", "Back Country"),
    ("radio_vice_city_fm", "Vice City FM"),
];

fn title(name: u32) -> Option<&'static str> {
    STATIONS.iter().find(|s| game::hash(s.0) as u32 == name).map(|s| s.1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Station {
    index: i32,
    name: u32,
}

impl Station {
    /// One of the game's own, or the radio is off. Another mod's station is only in the game that has that mod.
    fn known(&self) -> bool {
        self.name != 0 || self.index < 0
    }

    fn same(&self, other: &Station) -> bool {
        if self.name != 0 && other.name != 0 { self.name == other.name } else { self.index == other.index }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
struct Stamp {
    n: u32,
    host: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Song {
    label: u32,
    at: f32,
}

impl Song {
    fn good(&self) -> bool {
        self.label != 0 && (0.0..LONGEST_SONG).contains(&self.at)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Tuned {
    time: u32,
    stamp: Stamp,
    station: Station,
    song: Option<Song>,
}

impl Tuned {
    fn encode(&self) -> Vec<u8> {
        let mut b = vec![TAG, RADIO];
        b.extend(self.time.to_le_bytes());
        b.extend(self.stamp.n.to_le_bytes());
        b.push(self.stamp.host.into());
        b.extend(self.station.index.to_le_bytes());
        b.extend(self.station.name.to_le_bytes());
        b.push(self.song.is_some().into());
        if let Some(s) = self.song {
            b.extend(s.label.to_le_bytes());
            b.extend(s.at.to_le_bytes());
        }
        b
    }

    fn decode(mut b: &[u8]) -> Option<Tuned> {
        let b = &mut b;
        if take(b)? != [TAG, RADIO] {
            return None;
        }
        let t = Tuned {
            time: u32::from_le_bytes(take(b)?),
            stamp: Stamp { n: u32::from_le_bytes(take(b)?), host: flag(b)? },
            station: Station { index: i32::from_le_bytes(take(b)?), name: u32::from_le_bytes(take(b)?) },
            song: if flag(b)? {
                Some(Song { label: u32::from_le_bytes(take(b)?), at: f32::from_le_bytes(take(b)?) })
            } else {
                None
            },
        };
        let good = b.is_empty() && (1..u32::MAX / 2).contains(&t.stamp.n) && (-1..1000).contains(&t.station.index);
        (good && t.song.is_none_or(|s| s.good())).then_some(t)
    }
}

#[derive(Default)]
struct Dial {
    agreed: Option<(Stamp, Station)>,
    began: Option<f64>,
    here: Option<Station>,
    turned: Option<f64>,
}

impl Dial {
    fn notice(&mut self, now: f64, host: bool, here: Station, ours: bool) {
        let began = *self.began.get_or_insert(now);
        let changed = self.here.is_some_and(|h| !h.same(&here));
        self.here = Some(here);
        if now - began < SETTLE_MS {
            return;
        }
        if changed {
            self.turned = (!ours).then_some(now);
        }
        if self.turned.is_some_and(|t| now - t >= DWELL_MS) || (host && self.agreed.is_none()) {
            self.turned = None;
            if self.agreed.is_none_or(|(_, s)| !s.same(&here)) {
                let n = self.agreed.map_or(0, |(s, _)| s.n) + 1;
                self.agreed = Some((Stamp { n, host }, here));
            }
        }
    }

    fn hear(&mut self, stamp: Stamp, station: Station) {
        // Of two that turned it at once, the same one wins in every game.
        let as_new = |s: Stamp, was: Station| stamp == s && (station.name, station.index) > (was.name, was.index);
        if self.agreed.is_none_or(|(s, was)| stamp > s || as_new(s, was)) {
            self.agreed = Some((stamp, station));
        }
    }

    fn wanted(&self, now: f64) -> Option<(Stamp, Station)> {
        let here = self.here.filter(|_| self.turned.is_none() && self.began.is_some_and(|b| now - b >= SETTLE_MS))?;
        self.agreed.filter(|(_, s)| s.known() && !s.same(&here))
    }
}

#[derive(Default)]
struct Tuner {
    goal: Option<Stamp>,
    taps: i32,
    unheard: u32,
    moved: bool,
    forward: bool,
    from: i32,
    tapped: Option<f64>,
    lost: bool,
    deaf: bool,
}

impl Tuner {
    fn pressing(&self) -> bool {
        self.tapped.is_some()
    }

    fn stuck(&self) -> bool {
        self.deaf || self.lost
    }

    fn run(&mut self, now: f64, here: i32, want: Option<(Stamp, Station)>, count: i32, busy: bool) -> Option<bool> {
        let Some((stamp, station)) = want else {
            *self = Tuner { deaf: self.deaf, ..Tuner::default() };
            return None;
        };
        if self.goal != Some(stamp) {
            let ahead = (station.index - here).rem_euclid(count.max(1));
            *self = Tuner { goal: Some(stamp), forward: ahead * 2 <= count, deaf: self.deaf, ..Tuner::default() };
        }
        if self.stuck() {
            return None;
        }
        if let Some(t) = self.tapped {
            if now - t < PRESS_MS {
                return Some(self.forward);
            }
            if now - t < TAP_MS || (busy && now - t < 4000.0) {
                return None;
            }
            self.tapped = None;
            if here == self.from {
                self.unheard += 1;
            } else {
                (self.unheard, self.moved) = (0, true);
            }
            if self.unheard >= 3 {
                (self.lost, self.deaf) = (true, !self.moved);
                return None;
            }
        }
        if self.taps > count + 2 {
            self.lost = true;
            return None;
        }
        (self.tapped, self.from) = (Some(now), here);
        self.taps += 1;
        Some(self.forward)
    }
}

#[derive(Default)]
struct Clock {
    last: Option<(f64, Song)>,
    good: u32,
}

impl Clock {
    fn see(&mut self, now: f64, song: Song) {
        let was = std::mem::replace(&mut self.last, song.good().then_some((now, song)));
        self.good = match was {
            Some((_, w)) if song.good() && w.label != song.label => self.good,
            Some((then, w)) if song.good() => {
                let pace = (song.at - w.at) / ((now - then) / 1000.0) as f32;
                if (0.8..1.2).contains(&pace) { self.good + 1 } else { 0 }
            }
            _ => 0,
        };
    }

    fn song(&self, now: f64) -> Option<Song> {
        self.last.filter(|_| self.good >= 2).map(|(then, s)| Song { at: s.at + ((now - then) / 1000.0) as f32, ..s })
    }
}

fn catch_up(mine: Song, theirs: Song, length: f32) -> Option<f32> {
    let far = (theirs.at - mine.at).abs() > NEAR;
    (mine.label == theirs.label && far && theirs.at + 5.0 < length && length < LONGEST_SONG).then_some(theirs.at)
}

#[derive(Default)]
struct Radio {
    dial: Dial,
    tuner: Tuner,
    clock: Clock,
    on: bool,
    heard_time: Option<u32>,
    heard_times: Vec<(crate::link::Id, u32)>,
    heard: Option<(f64, Tuned)>,
    sent_at: Option<f64>,
    looked_at: f64,
    song_at: f64,
    sought_at: Option<f64>,
    misses: u32,
    songs: bool,
    same: crate::radio::Same,
    word: Option<Vec<u8>>,
}

impl Radio {
    fn outgoing(&mut self, now: f64) -> Option<Vec<u8>> {
        let (stamp, station) = self.dial.agreed.filter(|_| self.on)?;
        if self.sent_at.is_some_and(|t| now - t < RADIO_MS) {
            return None;
        }
        self.sent_at = Some(now);
        let there = self.dial.here.is_some_and(|h| h.same(&station));
        let song = self.clock.song(now).filter(|s| there && s.good());
        Some(Tuned { time: now as u32, stamp, station, song }.encode())
    }

    fn hear(&mut self, now: f64, packet: &[u8]) {
        if let Some(t) = Tuned::decode(packet)
            && fresh(&mut self.heard_time, t.time)
        {
            self.heard = Some((now, t));
            self.dial.hear(t.stamp, t.station);
        }
    }

    fn hear_from(&mut self, now: f64, from: crate::link::Id, leads: bool, packet: &[u8]) {
        let Some(t) = Tuned::decode(packet) else { return };
        let mut last = self.heard_times.iter().find(|h| h.0 == from).map(|h| h.1);
        if !fresh(&mut last, t.time) {
            return;
        }
        self.heard_times.retain(|h| h.0 != from);
        self.heard_times.extend(last.map(|l| (from, l)));
        if leads {
            self.heard = Some((now, t));
        }
        self.dial.hear(t.stamp, t.station);
    }

    fn run(&mut self, now: f64, host: bool, together: bool) {
        if !together || !able(&RADIO_NEEDS) {
            if self.on || self.heard.is_some_and(|h| now - h.0 > RADIO_SILENCE_MS) {
                *self = Radio { heard_time: self.heard_time, heard_times: std::mem::take(&mut self.heard_times), songs: self.songs, ..Radio::default() };
            }
            return;
        }
        self.on = true;
        if now - self.looked_at >= LOOK_MS {
            self.looked_at = now;
            let Some(here) = station() else { return };
            if self.dial.here.is_some_and(|h| !h.same(&here)) {
                (self.clock, self.misses, self.sought_at) = (Clock::default(), 0, None);
            }
            self.dial.notice(now, host, here, self.tuner.pressing());
            self.follow_song(now, host, here);
        }
        self.turn_dial(now);
    }

    fn turn_dial(&mut self, now: f64) {
        let Some(here) = self.dial.here else { return };
        self.tuner.deaf |= !game::exists(BUTTON);
        let want = self.dial.wanted(now);
        let (mut count, mut busy) = (30, false);
        if want.is_some() {
            if game::exists("GET_NUM_UNLOCKED_RADIO_STATIONS") {
                count = (game::call("GET_NUM_UNLOCKED_RADIO_STATIONS", &[])[0] as i32).clamp(1, 40);
            }
            busy = game::exists("IS_RADIO_RETUNING") && game::yes(game::call("IS_RADIO_RETUNING", &[]));
        }
        if let Some(forward) = self.tuner.run(now, here.index, want, count, busy) {
            let button = if forward { "INPUT_VEH_NEXT_RADIO" } else { "INPUT_VEH_PREV_RADIO" };
            game::call(BUTTON, &[0, game::hash(button) & 0xFFFF_FFFF, game::f(1.0)]);
        }
    }

    fn follow_song(&mut self, now: f64, host: bool, here: Station) {
        if now - self.song_at < 1000.0 || here.name == 0 || !able(&[SONG_AT, SONG_LABEL]) {
            return;
        }
        self.song_at = now;
        let key = u64::from(here.name);
        let label = game::call(SONG_LABEL, &[key])[0] as u32;
        self.clock.see(now, Song { label, at: game::unf(game::call(SONG_AT, &[key])[0]) });
        if host && self.songs && able(&[SONG_LENGTH]) && let Some(s) = self.clock.song(now).filter(Song::good) {
            let left = game::unf(game::call(SONG_LENGTH, &[key])[0]) - s.at;
            self.word = self.same.outgoing(now, host, here.name, s.label, left);
        }
        if host || self.misses >= 3 || !able(&[SONG_SEEK, SONG_LENGTH]) {
            return;
        }
        let Some((heard, t)) = self.heard.filter(|h| now - h.0 < RADIO_SILENCE_MS && h.1.station.same(&here)) else { return };
        let busy = game::exists("IS_RADIO_RETUNING") && game::yes(game::call("IS_RADIO_RETUNING", &[]));
        if self.songs && !busy && let Some(s) = t.song
            && self.same.follow(now, here.name, label, s.label, s.at + ((now - heard) / 1000.0) as f32)
        {
            (self.sought_at, self.misses, self.clock) = (None, 0, Clock::default());
            return;
        }
        let (Some(theirs), Some(mine)) = (t.song, self.clock.song(now)) else { return };
        let theirs = Song { at: theirs.at + ((now - heard) / 1000.0) as f32, ..theirs };
        let length = game::unf(game::call(SONG_LENGTH, &[key])[0]);
        if let Some(to) = catch_up(mine, theirs, length) {
            self.misses = if self.sought_at.is_some_and(|s| now - s < 10_000.0) { self.misses + 1 } else { 0 };
            if self.misses < 3 {
                game::call(SONG_SEEK, &[key, game::f(to)]);
                (self.sought_at, self.clock) = (Some(now), Clock::default());
            }
        }
    }

    fn hint(&self, now: f64) -> Option<String> {
        let (_, s) = self.dial.wanted(now).filter(|_| self.on && self.tuner.stuck())?;
        Some(match title(s.name) {
            Some(t) => format!("Your friend's radio is on {t}"),
            None => "Your friend's radio is on another station".into(),
        })
    }

    fn status(&self, now: f64) -> String {
        let show = |s: Option<Station>| s.map_or("-".into(), |s| format!("{}/{:08X}", s.index, s.name));
        let song = |s: Option<Song>| s.map_or("-".into(), |s| format!("{:08X} {:.1}", s.label, s.at));
        let button = match &self.tuner {
            t if t.deaf => "ignored",
            t if t.lost => "not found",
            t if t.pressing() => "pressing",
            _ => "idle",
        };
        format!("radio: here {}  agreed {}  button {button}  song {}  friend's {}  bad seeks {}  same: {}", show(self.dial.here),
            show(self.dial.agreed.map(|a| a.1)), song(self.clock.song(now)), song(self.heard.and_then(|h| h.1.song)), self.misses, self.same.status())
    }
}

fn station() -> Option<Station> {
    if !game::yes(game::call("DOES_PLAYER_VEH_HAVE_RADIO", &[])) {
        return None;
    }
    let index = game::call("GET_PLAYER_RADIO_STATION_INDEX", &[])[0] as i32;
    if !(-1..1000).contains(&index) {
        return None;
    }
    let name = if (0..64).contains(&index) { game::call("GET_RADIO_STATION_NAME", &[index as u64])[0] as u32 } else { 0 };
    Some(Station { index, name: title(name).map_or(0, |_| name) })
}

const ROOM_MS: f64 = 500.0;
const ROOM_SILENCE_MS: f64 = 5000.0;
const STEP_MS: f64 = 250.0;
const LINGER_MS: f64 = 3000.0;
const SHOWN: f32 = 250.0;

const ROOM_NEEDS: [&str; 9] = ["GET_INTERIOR_FROM_ENTITY", "GET_ROOM_KEY_FROM_ENTITY", "GET_INTERIOR_AT_COORDS", "IS_VALID_INTERIOR",
    "IS_INTERIOR_READY", "PIN_INTERIOR_IN_MEMORY", "UNPIN_INTERIOR", "FORCE_ROOM_FOR_ENTITY", "CLEAR_ROOM_FOR_ENTITY"];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Inside {
    name: u32,
    room: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Whereabouts {
    time: u32,
    inside: Option<Inside>,
}

impl Whereabouts {
    fn encode(&self) -> Vec<u8> {
        let mut b = vec![TAG, ROOM];
        b.extend(self.time.to_le_bytes());
        b.push(self.inside.is_some().into());
        if let Some(i) = self.inside {
            b.extend(i.name.to_le_bytes());
            b.extend(i.room.to_le_bytes());
        }
        b
    }

    fn decode(mut b: &[u8]) -> Option<Whereabouts> {
        let b = &mut b;
        if take(b)? != [TAG, ROOM] {
            return None;
        }
        let time = u32::from_le_bytes(take(b)?);
        let inside = if flag(b)? {
            Some(Inside { name: u32::from_le_bytes(take(b)?), room: u32::from_le_bytes(take(b)?) })
        } else {
            None
        };
        b.is_empty().then_some(Whereabouts { time, inside })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Nothing,
    Load(i32),
    PutIn(i32),
    TakeOut,
}

fn step(inside: bool, there: Option<i32>, ready: bool, body_in: Option<i32>, forced: bool) -> Step {
    match (inside, there, body_in) {
        (true, Some(id), _) if !ready => Step::Load(id),
        (true, Some(id), Some(b)) if b != id => Step::PutIn(id),
        (false, _, Some(b)) if forced && b != 0 => Step::TakeOut,
        _ => Step::Nothing,
    }
}

#[derive(Default)]
struct Rooms {
    sent_at: Option<f64>,
    heard_time: Option<u32>,
    heard: Option<(f64, Option<Inside>)>,
    stepped_at: f64,
    pinned: Option<(i32, f64)>,
    unwanted: Vec<i32>,
    forced: Option<(Entity, i32, u32)>,
    owed: Option<Entity>,
    doing: &'static str,
}

/// Which buildings are kept loaded for whom: each friend has their own [`Rooms`], and two may be in the same one.
static KEPT: std::sync::Mutex<Vec<i32>> = std::sync::Mutex::new(Vec::new());

fn keep(id: i32) {
    KEPT.lock().unwrap_or_else(|e| e.into_inner()).push(id);
}
/// Whether nobody else is in there.
fn last_out(id: i32) -> bool {
    let mut all = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = all.iter().position(|k| *k == id) {
        all.swap_remove(i);
    }
    !all.contains(&id)
}

impl Rooms {
    fn outgoing(&mut self, now: f64, me: Entity) -> Option<Vec<u8>> {
        if self.sent_at.is_some_and(|t| now - t < ROOM_MS) || !able(&ROOM_NEEDS) {
            return None;
        }
        self.sent_at = Some(now);
        let id = interior_of(me);
        let inside = (id != 0).then(|| Inside { name: name_of(id), room: game::call("GET_ROOM_KEY_FROM_ENTITY", &[me.lo, me.hi])[0] as u32 });
        Some(Whereabouts { time: now as u32, inside }.encode())
    }

    fn hear(&mut self, now: f64, packet: &[u8]) {
        if let Some(w) = Whereabouts::decode(packet)
            && fresh(&mut self.heard_time, w.time)
        {
            self.heard = Some((now, w.inside));
        }
    }

    fn run(&mut self, now: f64, me: Entity, body: Option<Entity>, friend: Option<[f32; 3]>) {
        if now - self.stepped_at < STEP_MS || !able(&ROOM_NEEDS) {
            return;
        }
        self.stepped_at = now;
        let body = body.filter(|b| game::alive(*b));
        self.forced = self.forced.filter(|f| Some(f.0) == body);
        let near = friend.filter(|f| distance(*f, game::position(me)) < SHOWN);
        let said = self.heard.filter(|h| now - h.0 < ROOM_SILENCE_MS).and_then(|h| h.1).zip(near);
        let there = said.and_then(|(i, at)| interior_at(at).filter(|id| same_name(i.name, name_of(*id))));
        let ready = there.is_some_and(|id| game::yes(game::call("IS_INTERIOR_READY", &[id as u64])));
        self.doing = match (said, there) {
            (None, _) => "outside",
            (_, None) => "not found here",
            _ if ready => "inside",
            _ => "loading",
        };
        if let Some(p) = self.pinned.as_mut().filter(|p| there == Some(p.0)) {
            p.1 = now;
        }
        match step(said.is_some(), there, ready, body.map(interior_of), self.forced.is_some()) {
            Step::Load(id) if self.pinned.is_none_or(|p| p.0 != id) => {
                self.unpin();
                if game::owns_things() {
                    game::call("PIN_INTERIOR_IN_MEMORY", &[id as u64]);
                    keep(id);
                    self.pinned = Some((id, now));
                }
            }
            Step::PutIn(id) => {
                let tries = self.forced.filter(|f| f.1 == id).map_or(0, |f| f.2);
                if tries >= 20 {
                    self.doing = "won't stay inside";
                } else if let (Some(b), Some((i, _))) = (body, said.filter(|(i, _)| i.room != 0 && i.name != 0)) {
                    game::call("FORCE_ROOM_FOR_ENTITY", &[b.lo, b.hi, id as u64, i.room.into()]);
                    self.forced = Some((b, id, tries + 1));
                    self.owed = self.owed.filter(|o| *o != b);
                }
            }
            Step::TakeOut => self.take_out(),
            Step::Nothing if said.is_none() => self.forced = None,
            _ => {}
        }
        if self.pinned.is_some_and(|p| now - p.1 > LINGER_MS && interior_of(me) != p.0) {
            self.unpin();
        }
    }

    fn take_out(&mut self) {
        if let Some((b, ..)) = self.forced.take() {
            self.owed = Some(b);
            self.settle();
        }
    }

    fn settle(&mut self) {
        self.let_go();
        let Some(b) = self.owed else { return };
        let (gone, scene) = if game::alive(b) { (false, game::scene_has(b)) } else { (true, false) };
        if let Some(clear) = let_out(gone, scene) {
            self.owed = None;
            if clear {
                game::call("CLEAR_ROOM_FOR_ENTITY", &[b.lo, b.hi]);
            }
        }
    }

    fn unpin(&mut self) {
        if let Some((id, _)) = self.pinned.take() {
            self.unwanted.retain(|u| *u != id);
            self.unwanted.push(id);
        }
        self.let_go();
    }

    fn let_go(&mut self) {
        if !self.unwanted.is_empty() && game::owns_things() {
            for id in self.unwanted.drain(..).filter(|id| last_out(*id) && valid(*id)) {
                game::call("UNPIN_INTERIOR", &[id as u64]);
            }
        }
    }

    fn stop(&mut self) {
        self.take_out();
        self.unpin();
        *self = Rooms { owed: self.owed, unwanted: std::mem::take(&mut self.unwanted), ..Rooms::default() };
    }
}

fn let_out(gone: bool, scene: bool) -> Option<bool> {
    if gone { Some(false) } else { (!scene).then_some(true) }
}

fn valid(id: i32) -> bool {
    id != 0 && game::yes(game::call("IS_VALID_INTERIOR", &[id as u64]))
}

pub(crate) fn interior_of(e: Entity) -> i32 {
    let id = game::call("GET_INTERIOR_FROM_ENTITY", &[e.lo, e.hi])[0] as i32;
    if valid(id) { id } else { 0 }
}

fn interior_at(p: [f32; 3]) -> Option<i32> {
    let id = game::call("GET_INTERIOR_AT_COORDS", &[game::xy(p), game::f(p[2])])[0] as i32;
    valid(id).then_some(id)
}

fn name_of(id: i32) -> u32 {
    if !game::exists("GET_INTERIOR_LOCATION_AND_NAMEHASH") {
        return 0;
    }
    #[repr(C, align(16))]
    struct Cells([u64; 4]);
    let (mut at, mut name) = (Cells([0; 4]), Cells([0; 4]));
    game::call("GET_INTERIOR_LOCATION_AND_NAMEHASH", &[id as u64, at.0.as_mut_ptr() as u64, name.0.as_mut_ptr() as u64]);
    name.0[0] as u32
}

fn same_name(a: u32, b: u32) -> bool {
    a == 0 || b == 0 || a == b
}

#[derive(Default)]
pub struct Ambience {
    radio: Radio,
    rooms: Rooms,
}

impl Ambience {
    pub fn outgoing(&mut self, now: f64, me: Entity) -> Option<Vec<u8>> {
        self.radio.outgoing(now).or_else(|| self.radio.word.take()).or_else(|| self.rooms.outgoing(now, me))
    }

    pub fn songs(&mut self, on: bool) {
        self.radio.songs = on;
    }

    pub fn hear(&mut self, now: f64, packet: &[u8]) -> bool {
        match packet {
            [TAG, RADIO, ..] => self.radio.hear(now, packet),
            [TAG, ROOM, ..] => self.rooms.hear(now, packet),
            [TAG, 3, ..] => self.radio.same.hear(now, packet),
            [TAG, ..] => {}
            _ => return false,
        }
        true
    }

    pub fn run(&mut self, now: f64, host: bool, me: Entity, together: bool, body: Option<Entity>, friend: Option<[f32; 3]>) {
        self.run_radio(now, host, together);
        self.run_room(now, me, body, friend);
    }
    pub fn run_radio(&mut self, now: f64, leads: bool, together: bool) {
        self.radio.run(now, leads, together);
    }
    pub fn run_room(&mut self, now: f64, me: Entity, body: Option<Entity>, friend: Option<[f32; 3]>) {
        self.rooms.run(now, me, body, friend);
    }
    pub fn hear_radio(&mut self, now: f64, from: crate::link::Id, leads: bool, packet: &[u8]) -> bool {
        match packet {
            [TAG, RADIO, ..] => self.radio.hear_from(now, from, leads, packet),
            [TAG, 3, ..] if leads => self.radio.same.hear(now, packet),
            [TAG, 3, ..] => {}
            _ => return false,
        }
        true
    }
    pub fn done(&self) -> bool {
        self.rooms.owed.is_none() && self.rooms.unwanted.is_empty() && self.rooms.pinned.is_none()
    }

    pub fn settle(&mut self) {
        self.rooms.settle();
    }

    pub fn hint(&self, now: f64) -> Option<String> {
        self.radio.hint(now)
    }

    pub fn stop(&mut self) {
        self.rooms.stop();
        self.radio = Radio::default();
    }

    pub fn status(&self, now: f64) -> [String; 2] {
        [self.radio.status(now), format!("friend's building: {}  kept loaded {}", self.rooms.doing, self.rooms.pinned.is_some())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNT: i32 = 20;

    fn st(index: i32) -> Station {
        Station { index, name: 1000u32.wrapping_add_signed(index) }
    }

    fn by(n: u32, host: bool) -> Stamp {
        Stamp { n, host }
    }

    #[test]
    fn nobody_is_let_out_of_a_building_while_a_scene_has_them() {
        assert_eq!((let_out(false, true), let_out(false, false)), (None, Some(true)));
        assert_eq!((let_out(true, false), let_out(true, true)), (Some(false), Some(false)));
    }

    #[test]
    fn messages_survive_the_trip_and_bad_ones_are_refused() {
        let t = Tuned { time: 9, stamp: by(3, true), station: Station { index: 7, name: 0xF7AA_5DA0 }, song: Some(Song { label: 5, at: 61.5 }) };
        assert_eq!(Tuned::decode(&t.encode()), Some(t));
        let mut r = Radio::default();
        let said = |time, n, index| Tuned { time, stamp: by(n, false), station: st(index), song: Some(Song { label: 5, at: 30.0 }) }.encode();
        r.hear_from(0.0, 2, true, &said(900_000, 4, 7));
        r.hear_from(10.0, 5, false, &said(100, 5, 9));
        assert_eq!(r.dial.agreed.map(|a| (a.0.n, a.1.index)), Some((5, 9)), "the newest choice, though that game runs for less long");
        assert_eq!(r.heard.map(|h| h.1.time), Some(900_000));
        r.hear_from(20.0, 5, false, &said(50, 6, 3));
        assert_eq!(r.dial.agreed.map(|a| a.1.index), Some(9), "a late one of the same player");
        let quiet = Tuned { song: None, ..t };
        assert_eq!(Tuned::decode(&quiet.encode()), Some(quiet));
        let song = |at| Some(Song { label: 5, at });
        for bad in [Tuned { song: song(f32::NAN), ..t }, Tuned { song: song(-1.0), ..t }, Tuned { song: song(f32::INFINITY), ..t },
            Tuned { station: st(-5), ..t }, Tuned { station: st(5000), ..t }, Tuned { stamp: by(0, true), ..t }, Tuned { stamp: by(u32::MAX, true), ..t }] {
            assert_eq!(Tuned::decode(&bad.encode()), None, "{bad:?}");
        }
        let w = Whereabouts { time: 4, inside: Some(Inside { name: 1, room: 2 }) };
        assert_eq!(Whereabouts::decode(&w.encode()), Some(w));
        let out = Whereabouts { inside: None, ..w };
        assert_eq!(Whereabouts::decode(&out.encode()), Some(out));
        for whole in [t.encode(), w.encode()] {
            for cut in 0..whole.len() {
                assert!(Tuned::decode(&whole[..cut]).is_none() && Whereabouts::decode(&whole[..cut]).is_none());
            }
            let long = [whole, vec![0]].concat();
            assert!(Tuned::decode(&long).is_none() && Whereabouts::decode(&long).is_none());
        }
        let mut a = Ambience::default();
        assert!(a.hear(0.0, &[TAG]) && a.hear(0.0, &[TAG, RADIO, 1]) && a.hear(0.0, &[TAG, 99]));
        assert!(!a.hear(0.0, &[]) && !a.hear(0.0, &[2, RADIO]));
    }

    #[test]
    fn late_messages_are_dropped_and_a_restarted_sender_is_heard() {
        let mut last = None;
        assert!(fresh(&mut last, 20_000));
        assert!(!fresh(&mut last, 20_000) && !fresh(&mut last, 19_000));
        assert!(fresh(&mut last, 20_500) && fresh(&mut last, 100) && fresh(&mut last, 200));
    }

    #[test]
    fn a_building_with_two_friends_in_it_is_let_go_by_the_last() {
        [7001, 7001, 7002].into_iter().for_each(keep);
        assert_eq!([7001, 7002, 7001].map(last_out), [false, true, true]);
        assert!(last_out(7003), "one it never kept holds nothing up");
    }

    #[test]
    fn stations_are_known_by_the_names_the_game_uses() {
        assert_eq!(title(0xF7AA_5DA0), Some("Vice City FM"));
        assert_eq!(title(0xC93A_6878), Some("V-Rock"));
        assert_eq!(title(0), None);
        let (a, b) = (Station { index: 3, name: 8 }, Station { index: 4, name: 8 });
        let nameless = |index| Station { index, name: 0 };
        assert!(a.same(&b) && !a.same(&nameless(4)) && a.same(&nameless(3)));
    }

    struct Set {
        dial: Dial,
        tuner: Tuner,
        on: i32,
        obeys: bool,
        down: bool,
    }

    impl Set {
        fn new(on: i32, obeys: bool) -> Set {
            Set { dial: Dial::default(), tuner: Tuner::default(), on, obeys, down: false }
        }

        fn run(&mut self, now: f64, host: bool) {
            self.dial.notice(now, host, st(self.on), self.tuner.pressing());
            let press = self.tuner.run(now, self.on, self.dial.wanted(now), COUNT, false);
            if let Some(forward) = press.filter(|_| self.obeys && !self.down) {
                self.on = (self.on + if forward { 1 } else { -1 }).rem_euclid(COUNT);
            }
            self.down = press.is_some();
        }
    }

    fn play(host: &mut Set, guest: &mut Set, from: f64, secs: usize) {
        for i in 0..secs * 50 {
            let now = from + i as f64 * 20.0;
            host.run(now, true);
            guest.run(now, false);
            if i % 25 == 0 && i % 3 != 0 {
                if let Some((s, t)) = host.dial.agreed {
                    guest.dial.hear(s, t);
                }
                if let Some((s, t)) = guest.dial.agreed {
                    host.dial.hear(s, t);
                }
            }
        }
    }

    #[test]
    fn the_guest_gets_the_hosts_station_and_either_can_change_it() {
        let (mut a, mut b) = (Set::new(5, true), Set::new(18, true));
        play(&mut a, &mut b, 0.0, 30);
        assert_eq!((a.on, b.on), (5, 5));
        b.on = 9;
        play(&mut a, &mut b, 30_000.0, 20);
        assert_eq!((a.on, b.on), (9, 9));
        a.on = 2;
        play(&mut a, &mut b, 50_000.0, 20);
        assert_eq!((a.on, b.on), (2, 2));
        a = Set::new(7, true);
        play(&mut a, &mut b, 70_000.0, 30);
        assert_eq!((a.on, b.on), (2, 2));
    }

    #[test]
    fn a_game_that_ignores_the_button_is_left_alone() {
        let (mut a, mut b) = (Set::new(5, true), Set::new(8, false));
        play(&mut a, &mut b, 0.0, 30);
        assert_eq!((a.on, b.on), (5, 8));
        assert!(b.tuner.deaf && !b.tuner.pressing() && b.dial.wanted(30_000.0).is_some());
        for (i, s) in [7, 6, 5].into_iter().enumerate() {
            b.on = s;
            play(&mut a, &mut b, 30_000.0 + i as f64 * 1000.0, 1);
        }
        play(&mut a, &mut b, 33_000.0, 5);
        assert_eq!((a.on, b.on), (5, 5));
        b.on = 12;
        play(&mut a, &mut b, 38_000.0, 20);
        assert_eq!((a.on, b.on), (12, 12));
    }

    #[test]
    fn a_station_that_is_not_there_is_not_looked_for_for_ever() {
        let mut s = Set::new(3, true);
        s.dial.hear(by(1, true), st(500));
        let mut moved = 0;
        for i in 0..6000 {
            let was = s.on;
            s.run(f64::from(i) * 20.0, false);
            moved += i32::from(s.on != was);
        }
        assert!(s.tuner.lost && !s.tuner.deaf && moved == COUNT + 3, "{moved}");
    }

    #[test]
    fn a_station_of_another_mod_is_not_looked_for_and_the_next_known_one_is() {
        let custom = Station { index: 22, name: 0 };
        let mut s = Set::new(3, true);
        s.dial.hear(by(1, true), custom);
        (0..2000).for_each(|i| s.run(f64::from(i) * 20.0, false));
        assert_eq!((s.on, s.tuner.taps), (3, 0), "they keep their own");
        s.dial.hear(by(2, true), st(6));
        (2000..4000).for_each(|i| s.run(f64::from(i) * 20.0, false));
        assert_eq!(s.on, 6);
        s.dial.hear(by(3, true), Station { index: -1, name: 0 });
        assert!(s.dial.wanted(80_000.0).is_some(), "off is something else");
    }

    #[test]
    fn of_two_who_turn_it_at_once_all_games_take_the_same() {
        let (mut a, mut b, mut c) = (Dial::default(), Dial::default(), Dial::default());
        a.hear(by(4, false), st(2));
        b.hear(by(4, false), st(7));
        [st(2), st(7)].iter().for_each(|s| c.hear(by(4, false), *s));
        a.hear(by(4, false), st(7));
        b.hear(by(4, false), st(2));
        assert_eq!((a.agreed, b.agreed), (c.agreed, c.agreed));
    }

    #[test]
    fn of_two_choices_at_once_the_hosts_wins_on_both_sides() {
        let (mut a, mut b) = (Dial::default(), Dial::default());
        a.hear(by(5, true), st(2));
        b.hear(by(5, false), st(3));
        let (x, y) = (a.agreed.unwrap(), b.agreed.unwrap());
        a.hear(y.0, y.1);
        b.hear(x.0, x.1);
        assert_eq!((a.agreed, b.agreed), (Some(x), Some(x)));
    }

    #[test]
    fn the_song_clock_must_tick_like_one() {
        let run = |songs: &[(u32, f32)]| {
            let mut c = Clock::default();
            for (i, (label, at)) in songs.iter().enumerate() {
                c.see(i as f64 * 1000.0, Song { label: *label, at: *at });
            }
            c.song((songs.len() - 1) as f64 * 1000.0 + 500.0)
        };
        assert_eq!(run(&[(7, 30.0), (7, 31.0), (7, 32.0)]), Some(Song { label: 7, at: 32.5 }));
        assert_eq!(run(&[(7, 30.0), (7, 31.0), (7, 32.0), (8, 0.5)]), Some(Song { label: 8, at: 1.0 }));
        for wrong in [[(7, 30.0), (7, 30.0), (7, 30.0)], [(7, 30.0), (7, 31.0), (7, 90.0)], [(0, 1.0), (0, 2.0), (0, 3.0)],
            [(7, 1000.0), (7, 2000.0), (7, 3000.0)], [(7, 1.0), (7, 2.0), (7, f32::NAN)]] {
            assert_eq!(run(&wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn only_the_same_song_is_moved_and_only_when_it_is_worth_it() {
        let s = |label, at| Song { label, at };
        assert_eq!(catch_up(s(1, 10.0), s(1, 60.0), 200.0), Some(60.0));
        assert_eq!(catch_up(s(1, 59.0), s(1, 60.0), 200.0), None);
        assert_eq!(catch_up(s(2, 10.0), s(1, 60.0), 200.0), None);
        assert_eq!(catch_up(s(1, 10.0), s(1, 198.0), 200.0), None);
        assert_eq!(catch_up(s(1, 10.0), s(1, 60.0), f32::NAN), None);
    }

    #[test]
    fn the_character_follows_its_player_in_and_out() {
        assert_eq!(step(true, Some(4), false, Some(0), false), Step::Load(4));
        assert_eq!(step(true, Some(4), true, Some(0), false), Step::PutIn(4));
        assert_eq!(step(true, Some(4), true, Some(4), true), Step::Nothing);
        assert_eq!(step(true, Some(4), true, None, false), Step::Nothing);
        assert_eq!(step(true, None, false, Some(0), false), Step::Nothing);
        assert_eq!(step(false, None, false, Some(4), true), Step::TakeOut);
        assert_eq!(step(false, None, false, Some(4), false), Step::Nothing);
        assert_eq!(step(false, None, false, Some(0), true), Step::Nothing);
        assert!(same_name(0, 5) && same_name(5, 5) && !same_name(5, 6));
    }
}
