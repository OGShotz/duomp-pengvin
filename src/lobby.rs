//! Before a race: one player opens it, everybody picks a car and says that they are ready, and only then it goes to
//! the line. Nobody is taken anywhere who hasn't said so. Without the game: only numbers, as in referee.rs.
//!
//! The host's game holds the list and sends it to everybody twice a second. What a player wants goes to the host until
//! the list shows it, so a lost packet costs nothing. A game that is older passes over all of this.
use std::collections::VecDeque;

use crate::link::{HOST_ID, Id, MOST_PLAYERS, Seat};
use crate::referee::{Track, Who, read_track, write_track};
use crate::state::kind::RACE;

const SHEET: u8 = 4;
const WORD: u8 = 5;
/// The opponents nobody plays: apart from the rest, so that version 16 reads that as before and passes over this.
const NPCS: u8 = 6;
const SEND_MS: f64 = 500.0;
const GONE_MS: f64 = 4000.0;
const ANSWER_MS: f64 = 4000.0;
const MOST_UNREAD: usize = 64;
const LONGEST_NAME: usize = 24;
pub const ABREAST: [u8; 4] = [2, 3, 4, 6];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Answer {
    #[default]
    None,
    Ready,
    NotNow,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub track: Track,
    pub name: String,
    /// How many cars stand beside each other on the line.
    pub abreast: u8,
    /// How many opponents nobody plays, and how good they are.
    pub npcs: (u8, u8),
}

#[derive(Clone, Debug, PartialEq)]
struct Sheet {
    plan: Plan,
    by: u8,
    rows: Vec<(Seat, Answer)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Say {
    Open(Plan),
    Ready,
    NotNow,
    /// They drove away from the start again.
    NotYet,
    /// Whoever opened it goes without those who haven't answered.
    Go,
    Close,
}

struct Hall {
    sheet: Sheet,
    heard_at: f64,
    sent_at: f64,
}

struct Wish {
    id: u32,
    say: Say,
    since: f64,
    sent_at: f64,
}

/// Everybody is ready: the race that is to begin, on the host's game.
pub struct Start {
    pub track: Track,
    pub by: Seat,
    pub seats: Vec<Seat>,
    pub npcs: (u8, u8),
}

/// What the menu and the screen show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub id: u32,
    /// Where the start line is.
    pub start: [f32; 3],
    pub name: String,
    pub by: String,
    pub mine: Answer,
    /// Whether this player opened it.
    pub own: bool,
    pub rows: Vec<(String, Answer)>,
    pub npcs: (u8, u8),
}

#[derive(Default)]
pub struct Lobby {
    /// What was heard of the opponents of a race, and what this player wants of the one they open.
    npcs: VecDeque<(u32, (u8, u8))>,
    npcs_at: f64,
    hall: Option<Hall>,
    wishes: Vec<Wish>,
    unread: VecDeque<(f64, Id, Vec<u8>)>,
    /// Those there were: a late packet opens none of them again.
    done: VecDeque<u32>,
    /// How many stand beside each other, for the races this player is ready for.
    lines: VecDeque<(u32, u8)>,
    pub out: Vec<Vec<u8>>,
    pub said: Vec<String>,
    /// What everybody has to see, not only read in the chat.
    pub news: Vec<String>,
}

fn put_seat(b: &mut Vec<u8>, s: Seat) {
    b.push(s.id);
    b.extend(s.serial.to_le_bytes());
}
fn put_plan(b: &mut Vec<u8>, p: &Plan) {
    write_track(b, &p.track);
    b.push(p.abreast);
    b.push(p.name.len() as u8);
    b.extend(p.name.as_bytes());
}
fn take<'a>(p: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, rest) = p.split_at_checked(n)?;
    *p = rest;
    Some(head)
}
fn plan(p: &mut &[u8]) -> Option<Plan> {
    let track = read_track(p)?;
    let head = take(p, 2)?;
    let (abreast, n) = (head[0], usize::from(head[1]));
    let name = take(p, n)?;
    if !ABREAST.contains(&abreast) || !(1..=LONGEST_NAME).contains(&n) || !name.iter().all(|c| c.is_ascii_graphic() || *c == b' ') {
        return None;
    }
    Some(Plan { track, abreast, name: String::from_utf8_lossy(name).into_owned(), npcs: (0, 0) })
}

impl Sheet {
    fn encode(&self) -> Vec<u8> {
        let mut b = vec![RACE, SHEET];
        put_plan(&mut b, &self.plan);
        b.extend([self.by, self.rows.len() as u8]);
        for (s, a) in &self.rows {
            put_seat(&mut b, *s);
            b.push(*a as u8);
        }
        b
    }
    fn decode(mut p: &[u8]) -> Option<Sheet> {
        let plan = plan(&mut p)?;
        let head = take(&mut p, 2)?;
        let (by, n) = (head[0], head[1]);
        if !(1..=MOST_PLAYERS as u8).contains(&n) || by >= n {
            return None;
        }
        let mut rows: Vec<(Seat, Answer)> = Vec::new();
        for _ in 0..n {
            let r = take(&mut p, 4)?;
            let seat = Seat { id: r[0], serial: u16::from_le_bytes([r[1], r[2]]) };
            let answer = match r[3] { 0 => Answer::None, 1 => Answer::Ready, 2 => Answer::NotNow, _ => return None };
            if usize::from(seat.id) >= MOST_PLAYERS || rows.iter().any(|o| o.0.id == seat.id) {
                return None;
            }
            rows.push((seat, answer));
        }
        p.is_empty().then_some(Sheet { plan, by, rows })
    }
}

fn encode_word(id: u32, say: &Say) -> Vec<u8> {
    let mut b = vec![RACE, WORD];
    b.extend(id.to_le_bytes());
    b.push(match say { Say::Open(_) => 0, Say::Ready => 1, Say::NotNow => 2, Say::Go => 3, Say::Close => 4, Say::NotYet => 5 });
    if let Say::Open(p) = say {
        put_plan(&mut b, p);
    }
    b
}
fn encode_npcs(id: u32, n: (u8, u8)) -> Vec<u8> {
    let mut b = vec![RACE, NPCS];
    b.extend(id.to_le_bytes());
    b.extend([n.0, n.1]);
    b
}
fn decode_npcs(p: &[u8]) -> Option<(u32, (u8, u8))> {
    let p: [u8; 6] = p.try_into().ok()?;
    (p[4] <= crate::rivals::MOST && usize::from(p[5]) < crate::rivals::SKILLS.len()).then_some((u32::from_le_bytes([p[0], p[1], p[2], p[3]]), (p[4], p[5])))
}
fn decode_word(mut p: &[u8]) -> Option<(u32, Say)> {
    let id = u32::from_le_bytes(take(&mut p, 4)?.try_into().ok()?);
    let say = match take(&mut p, 1)?[0] {
        0 => Say::Open(plan(&mut p).filter(|l| l.track.id == id)?),
        1 => Say::Ready,
        2 => Say::NotNow,
        3 => Say::Go,
        4 => Say::Close,
        5 => Say::NotYet,
        _ => return None,
    };
    p.is_empty().then_some((id, say))
}

impl Lobby {
    /// Takes what is about a race that hasn't begun.
    pub fn hear(&mut self, now: f64, from: Id, p: &[u8]) -> bool {
        if !matches!(p, [RACE, SHEET | WORD | NPCS, ..]) {
            return false;
        }
        if self.unread.len() >= MOST_UNREAD {
            self.unread.pop_front();
        }
        self.unread.push_back((now, from, p.to_vec()));
        true
    }

    pub fn on(&self) -> bool {
        self.hall.is_some() || self.wishes.iter().any(|w| matches!(w.say, Say::Open(_)))
    }
    pub fn view(&self, who: &Who) -> Option<View> {
        let s = &self.hall.as_ref()?.sheet;
        let name = |seat: Seat| if seat == who.me { who.my_name.clone() } else { who.name(seat).unwrap_or("Somebody").to_string() };
        let by = s.rows[usize::from(s.by)].0;
        Some(View {
            id: s.plan.track.id, start: s.plan.track.points[0],
            name: s.plan.name.clone(), by: name(by), own: by == who.me,
            mine: self.said_last(s.plan.track.id).unwrap_or_else(|| s.rows.iter().find(|r| r.0 == who.me).map_or(Answer::None, |r| r.1)),
            rows: s.rows.iter().map(|r| (name(r.0), r.1)).collect(),
            npcs: self.npcs_of(s.plan.track.id),
        })
    }
    fn npcs_of(&self, id: u32) -> (u8, u8) {
        self.npcs.iter().rfind(|n| n.0 == id).map_or((0, 0), |n| n.1)
    }
    fn know_npcs(&mut self, id: u32, n: (u8, u8)) {
        self.npcs.retain(|o| o.0 != id);
        self.npcs.push_back((id, n));
        if self.npcs.len() > 16 {
            self.npcs.pop_front();
        }
    }

    /// What the player said and the host's list doesn't show yet: it counts here at once.
    fn said_last(&self, id: u32) -> Option<Answer> {
        self.wishes.iter().filter(|w| w.id == id).find_map(|w| match w.say {
            Say::Ready => Some(Answer::Ready),
            Say::NotNow => Some(Answer::NotNow),
            Say::NotYet => Some(Answer::None),
            _ => None,
        })
    }
    pub fn abreast(&self, id: u32) -> Option<u8> {
        self.lines.iter().find(|l| l.0 == id).map(|l| l.1)
    }

    pub fn open(&mut self, now: f64, plan: Plan) {
        if !self.on() {
            self.know_npcs(plan.track.id, plan.npcs);
            self.wish(now, plan.track.id, Say::Open(plan));
        }
    }
    pub fn ready(&mut self, now: f64) {
        self.about(now, Say::Ready);
    }
    pub fn not_now(&mut self, now: f64) {
        self.about(now, Say::NotNow);
    }
    pub fn not_yet(&mut self, now: f64) {
        self.about(now, Say::NotYet);
    }
    pub fn go(&mut self, now: f64) {
        self.about(now, Say::Go);
    }
    pub fn close(&mut self, now: f64) {
        self.about(now, Say::Close);
    }
    fn about(&mut self, now: f64, say: Say) {
        if let Some(id) = self.hall.as_ref().map(|h| h.sheet.plan.track.id) {
            self.wish(now, id, say);
        }
    }
    fn wish(&mut self, now: f64, id: u32, say: Say) {
        // Of ready and not now the last word counts.
        self.wishes.retain(|w| w.id != id);
        self.wishes.push(Wish { id, say, since: now, sent_at: f64::MIN });
    }

    pub fn leave(&mut self) {
        (self.hall, self.wishes) = (None, Vec::new());
        self.unread.clear();
    }

    fn over(&mut self) {
        if let Some(h) = self.hall.take() {
            self.done.push_back(h.sheet.plan.track.id);
            if self.done.len() > 64 {
                self.done.pop_front();
            }
        }
    }

    /// The host's side of what somebody wants.
    fn apply(&mut self, now: f64, seat: Seat, id: u32, say: Say, who: &Who, busy: bool) {
        if let Say::Open(plan) = say {
            if self.hall.is_none() && !busy && !self.done.contains(&id) {
                let mut rows = vec![(seat, Answer::None)];
                rows.extend(who.everybody().into_iter().filter(|s| *s != seat).map(|s| (s, Answer::None)));
                rows.truncate(MOST_PLAYERS);
                self.hall = Some(Hall { sheet: Sheet { plan, by: 0, rows }, heard_at: now, sent_at: f64::MIN });
                self.told_of(seat, who);
            }
            return;
        }
        let Some(h) = self.hall.as_mut().filter(|h| h.sheet.plan.track.id == id) else { return };
        let opener = h.sheet.rows[usize::from(h.sheet.by)].0;
        let Some(row) = h.sheet.rows.iter_mut().find(|r| r.0 == seat) else { return };
        match say {
            Say::Ready => row.1 = Answer::Ready,
            Say::NotNow => row.1 = Answer::NotNow,
            Say::NotYet => row.1 = Answer::None,
            Say::Go if seat == opener => h.sheet.rows.iter_mut().filter(|r| r.1 == Answer::None).for_each(|r| r.1 = Answer::NotNow),
            Say::Close if seat == opener => {
                self.said.push("The race is called off".into());
                return self.over();
            }
            _ => return,
        }
        h.sent_at = f64::MIN;
    }

    fn told_of(&mut self, by: Seat, who: &Who) {
        let Some(h) = &self.hall else { return };
        self.news.push(match by == who.me {
            true => "Your race is open: drive to the start, it's on your map".into(),
            false => format!("{} opened a race. Drive to the start on your map to join", who.name(by).unwrap_or("Somebody")),
        });
    }

    /// `running` is the race that runs here. What comes back is for the host's game: a race that everybody is ready for.
    pub fn step(&mut self, now: f64, who: &Who, running: Option<u32>) -> Option<Start> {
        let busy = running.is_some();
        for (at, from, p) in std::mem::take(&mut self.unread) {
            match p[1] {
                SHEET if !who.judges() && from == HOST_ID => {
                    let Some(sheet) = Sheet::decode(&p[2..]).filter(|s| !self.done.contains(&s.plan.track.id)) else { continue };
                    let new = self.hall.as_ref().is_none_or(|h| h.sheet.plan.track.id != sheet.plan.track.id);
                    let by = sheet.rows[usize::from(sheet.by)].0;
                    self.hall = Some(Hall { sheet, heard_at: at, sent_at: 0.0 });
                    if new {
                        self.told_of(by, who);
                    }
                }
                WORD if who.judges() && who.connected => {
                    if let (Some((id, say)), Some(seat)) = (decode_word(&p[2..]), who.seat_of(from)) {
                        self.apply(now, seat, id, say, who, busy);
                    }
                }
                NPCS if who.judges() || from == HOST_ID => {
                    if let Some((id, n)) = decode_npcs(&p[2..]) {
                        self.know_npcs(id, n);
                    }
                }
                _ => {}
            }
        }
        self.tell_npcs(now, who);
        if who.judges() {
            for w in std::mem::take(&mut self.wishes) {
                let open = matches!(w.say, Say::Open(_));
                self.apply(now, who.me, w.id, w.say, who, busy);
                if open && self.hall.is_none() {
                    self.said.push("The others are still racing: wait until it's over".into());
                }
            }
            return self.judge(now, who);
        }
        if self.hall.as_ref().is_some_and(|h| now - h.heard_at > GONE_MS || running == Some(h.sheet.plan.track.id)) {
            self.over();
        }
        self.repeat(now, who);
        self.note_line(who);
        None
    }

    /// Whoever opens a race tells the host how many opponents they want, and the host tells everybody.
    fn tell_npcs(&mut self, now: f64, who: &Who) {
        let open = self.wishes.iter().find_map(|w| matches!(w.say, Say::Open(_)).then_some(w.id));
        let id = open.or(self.hall.as_ref().filter(|h| who.judges() || h.sheet.rows[usize::from(h.sheet.by)].0 == who.me).map(|h| h.sheet.plan.track.id));
        if let Some(id) = id.filter(|_| who.connected && now - self.npcs_at >= SEND_MS) {
            self.npcs_at = now;
            let n = self.npcs_of(id);
            if n.0 > 0 {
                self.out.push(encode_npcs(id, n));
            }
        }
    }

    fn judge(&mut self, now: f64, who: &Who) -> Option<Start> {
        let h = self.hall.as_mut()?;
        let opener = h.sheet.rows[usize::from(h.sheet.by)].0;
        let here = who.everybody();
        if !here.contains(&opener) {
            self.said.push("Whoever opened the race left the game".into());
            self.over();
            return None;
        }
        // Who left doesn't hold anybody up, and who comes is asked too.
        h.sheet.rows.retain(|r| here.contains(&r.0));
        for s in here {
            if h.sheet.rows.len() < MOST_PLAYERS && !h.sheet.rows.iter().any(|r| r.0 == s) {
                h.sheet.rows.push((s, Answer::None));
            }
        }
        h.sheet.by = h.sheet.rows.iter().position(|r| r.0 == opener)? as u8;
        let seats: Vec<Seat> = h.sheet.rows.iter().filter(|r| r.1 == Answer::Ready).map(|r| r.0).collect();
        let all = h.sheet.rows.iter().all(|r| r.1 != Answer::None);
        if who.connected && (all || now - h.sent_at >= SEND_MS) {
            h.sent_at = now;
            self.out.push(h.sheet.encode());
        }
        self.note_line(who);
        if !all {
            return None;
        }
        let track = self.hall.as_ref()?.sheet.plan.track.clone();
        let npcs = self.npcs_of(track.id);
        self.over();
        if seats.is_empty() {
            self.said.push("Nobody wants to race now".into());
            return None;
        }
        Some(Start { track, by: if seats.contains(&opener) { opener } else { seats[0] }, seats, npcs })
    }

    /// What was asked for is said again until the host's list shows it.
    fn repeat(&mut self, now: f64, who: &Who) {
        let sheet = self.hall.as_ref().map(|h| &h.sheet);
        let mine = sheet.and_then(|s| s.rows.iter().find(|r| r.0 == who.me)).map(|r| r.1);
        let (out, said) = (&mut self.out, &mut self.said);
        self.wishes.retain_mut(|w| {
            let there = sheet.is_some_and(|s| s.plan.track.id == w.id);
            let met = match w.say {
                Say::Open(_) => there,
                Say::Ready => !there || mine == Some(Answer::Ready),
                Say::NotNow => !there || mine == Some(Answer::NotNow),
                Say::NotYet => !there || mine == Some(Answer::None),
                Say::Go | Say::Close => !there,
            };
            if met || !who.connected {
                return false;
            }
            if now - w.since > ANSWER_MS {
                if matches!(w.say, Say::Open(_)) {
                    said.push("The host's game didn't open the race: a race is running there, or it needs the newest version".into());
                }
                return false;
            }
            if now - w.sent_at >= SEND_MS {
                w.sent_at = now;
                out.push(encode_word(w.id, &w.say));
            }
            true
        });
    }

    fn note_line(&mut self, who: &Who) {
        let Some(s) = self.hall.as_ref().map(|h| &h.sheet) else { return };
        let line = (s.plan.track.id, s.plan.abreast);
        if s.rows.iter().any(|r| r.0 == who.me) && !self.lines.contains(&line) {
            self.lines.push_back(line);
            if self.lines.len() > 16 {
                self.lines.pop_front();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::referee::OVAL;

    fn a_plan(id: u32) -> Plan {
        Plan { track: Track { id, model: 7, laps: 2, points: OVAL.to_vec() }, name: "Harbour run".into(), abreast: 4, npcs: (0, 0) }
    }
    fn seat(id: Id) -> Seat {
        Seat { id, serial: 10 + u16::from(id) }
    }
    fn who(me: Id, n: Id) -> Who {
        Who { me: seat(me), my_name: format!("P{me}"), others: (0..n).filter(|i| *i != me).map(|i| (seat(i), format!("P{i}"))).collect(), first: None, connected: n > 1 }
    }

    /// A lobby of games, with a line that loses some of what is sent.
    struct Room {
        all: Vec<Lobby>,
        here: Id,
        now: f64,
        dice: u32,
        lose: u32,
        starts: Vec<(usize, Start)>,
    }
    impl Room {
        fn new(n: Id, lose: u32) -> Room {
            Room { all: (0..n).map(|_| Lobby::default()).collect(), here: n, now: 0.0, dice: 5, lose, starts: Vec::new() }
        }
        fn run(&mut self, seconds: f64) {
            let end = self.now + seconds * 1000.0;
            while self.now < end {
                self.now += 16.0;
                for i in 0..usize::from(self.here) {
                    let w = who(i as Id, self.here);
                    if let Some(s) = self.all[i].step(self.now, &w, None) {
                        self.starts.push((i, s));
                    }
                    for p in std::mem::take(&mut self.all[i].out) {
                        for to in 0..usize::from(self.here) {
                            self.dice = self.dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                            if to != i && (i == 0 || to == 0) && (self.dice >> 16) % 100 >= self.lose {
                                assert!(self.all[to].hear(self.now, i as Id, &p));
                            }
                        }
                    }
                }
            }
        }
        fn mine(&self, i: usize) -> Option<Answer> {
            self.all[i].view(&who(i as Id, self.here)).map(|v| v.mine)
        }
    }

    #[test]
    fn nobody_races_before_everybody_said_so() {
        for (opener, lose) in [(0, 0), (1, 0), (2, 40)] {
            let mut r = Room::new(3, lose);
            r.all[opener].open(0.0, a_plan(9));
            r.run(4.0);
            assert!((0..3).all(|i| r.mine(i) == Some(Answer::None) && r.all[i].news.len() == 1), "{opener}");
            assert_eq!(r.all[opener].view(&who(opener as Id, 3)).map(|v| (v.own, v.rows.len(), v.name)), Some((true, 3, "Harbour run".into())));
            let now = r.now;
            r.all[0].ready(now);
            r.all[1].ready(now);
            r.run(30.0);
            assert!(r.starts.is_empty() && r.mine(2) == Some(Answer::None), "one hasn't answered yet");
            let now = r.now;
            r.all[2].ready(now);
            r.run(4.0);
            assert_eq!(r.starts.len(), 1);
            let (at, s) = &r.starts[0];
            assert_eq!((*at, s.by, s.seats.len(), &s.track), (0, seat(opener as Id), 3, &a_plan(9).track));
            assert!(r.all.iter().all(|l| l.abreast(9) == Some(4)));
            r.run(6.0);
            assert!(r.all.iter().all(|l| !l.on()) && r.starts.len() == 1, "and it is over with that");
        }
    }

    #[test]
    fn the_host_hears_how_many_opponents_a_guest_wants_and_everybody_sees_it() {
        let mut r = Room::new(3, 30);
        r.all[2].open(0.0, Plan { npcs: (3, 2), ..a_plan(9) });
        r.run(6.0);
        assert!((0..3).all(|i| r.all[i].view(&who(i as Id, 3)).map(|v| v.npcs) == Some((3, 2))));
        let now = r.now;
        r.all.iter_mut().for_each(|l| l.ready(now));
        r.run(4.0);
        assert_eq!(r.starts.iter().map(|s| s.1.npcs).collect::<Vec<_>>(), [(3, 2)]);
        let p = encode_npcs(9, (3, 2));
        assert_eq!(decode_npcs(&p[2..]), Some((9, (3, 2))));
        assert!([encode_npcs(9, (6, 0)), encode_npcs(9, (1, 3)), p[..7].to_vec()].iter().all(|p| decode_npcs(&p[2..]).is_none()));
    }

    #[test]
    fn who_doesnt_want_to_or_isnt_there_is_left_alone() {
        let mut r = Room::new(4, 0);
        r.all[1].open(0.0, a_plan(3));
        r.run(2.0);
        r.all[1].ready(2000.0);
        r.all[2].ready(2000.0);
        r.run(1.0);
        r.all[1].not_yet(3000.0);
        r.run(1.0);
        assert_eq!((r.mine(1), r.mine(2)), (Some(Answer::None), Some(Answer::Ready)), "one drove away again");
        let now = r.now;
        r.all[1].ready(now);
        r.run(1.0);
        r.all[2].not_now(3000.0);
        r.all[3].go(3000.0);
        r.run(5.0);
        assert!(r.starts.is_empty(), "only whoever opened it can go without the others");
        let now = r.now;
        r.all[1].go(now);
        r.run(2.0);
        assert_eq!(r.starts.iter().map(|s| s.1.seats.clone()).collect::<Vec<_>>(), [vec![seat(1)]]);
    }

    #[test]
    fn it_is_called_off_by_its_opener_or_as_they_leave() {
        let mut r = Room::new(3, 0);
        r.all[1].open(0.0, a_plan(3));
        r.run(1.0);
        r.all[2].close(1000.0);
        r.run(1.0);
        assert!(r.all[0].on());
        let now = r.now;
        r.all[1].close(now);
        r.run(6.0);
        assert!(r.all.iter().all(|l| !l.on()) && r.starts.is_empty());
        let now = r.now;
        r.all[2].open(now, a_plan(5));
        r.run(1.0);
        assert!(r.all[1].on());
        r.here = 2;
        r.run(6.0);
        assert!(!r.all[0].on() && !r.all[1].on() && r.starts.is_empty());
    }

    #[test]
    fn a_player_alone_goes_as_soon_as_they_are_ready() {
        let mut r = Room::new(1, 0);
        r.all[0].open(0.0, a_plan(3));
        r.run(5.0);
        assert!(r.starts.is_empty() && r.all[0].on());
        r.all[0].ready(5000.0);
        r.run(0.1);
        assert!(r.starts.len() == 1 && r.all[0].out.is_empty());
    }

    #[test]
    fn a_host_with_an_older_game_or_a_race_opens_nothing() {
        let mut l = Lobby::default();
        l.open(0.0, a_plan(3));
        for t in 0..400 {
            assert!(l.step(f64::from(t) * 16.0, &who(1, 2), None).is_none());
        }
        assert!(!l.on() && l.said.len() == 1 && (5..12).contains(&l.out.len()), "{:?} {}", l.said, l.out.len());
        let mut h = Lobby::default();
        h.open(0.0, a_plan(4));
        assert!(h.step(1.0, &who(0, 2), Some(1)).is_none() && !h.on() && h.said.len() == 1);
    }

    #[test]
    fn packets_survive_the_trip_and_nonsense_breaks_nothing() {
        let s = Sheet { plan: a_plan(8), by: 1, rows: vec![(seat(0), Answer::Ready), (seat(3), Answer::None), (seat(5), Answer::NotNow)] };
        let p = s.encode();
        assert_eq!(Sheet::decode(&p[2..]), Some(s));
        assert!((2..p.len()).all(|n| Sheet::decode(&p[2..n]).is_none()));
        let words = [Say::Open(a_plan(8)), Say::Ready, Say::NotNow, Say::Go, Say::Close, Say::NotYet].map(|w| (encode_word(8, &w), w));
        for (p, w) in &words {
            assert_eq!(decode_word(&p[2..]), Some((8, w.clone())));
            assert!((2..p.len()).all(|n| decode_word(&p[2..n]).is_none()));
        }
        // The biggest one still fits into one packet.
        let big = Plan { track: Track { id: 1, model: 1, laps: 9, points: vec![[1.0; 3]; crate::referee::MOST_POINTS] }, name: "W".repeat(LONGEST_NAME), abreast: 6, npcs: (0, 0) };
        assert!(encode_word(1, &Say::Open(big)).len() < 1000);
        let valid: Vec<Vec<u8>> = words.iter().map(|w| w.0.clone()).chain([p, encode_npcs(8, (2, 1))]).collect();
        let (mut host, mut guest) = (Lobby::default(), Lobby::default());
        let mut now = 0.0;
        crate::state::shaken(&valid, |bad| {
            now += 1.0;
            host.hear(now, 1, bad);
            guest.hear(now, HOST_ID, bad);
            host.step(now, &who(0, 3), None);
            guest.step(now, &who(1, 3), None);
            host.view(&who(0, 3));
            guest.view(&who(1, 3));
            for l in [&mut host, &mut guest] {
                l.out.clear();
                l.said.clear();
                l.news.clear();
                assert!(l.done.len() <= 64 && l.lines.len() <= 16);
            }
        });
    }
}
