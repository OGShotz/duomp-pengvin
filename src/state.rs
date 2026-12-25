pub const VERSION: u16 = 11;

pub mod kind {
    pub const PLAYER: u8 = 1;
    pub const CHAT: u8 = 3;
    pub const FOUR: u8 = 4;
    pub const WEATHER: [u8; 2] = [4, 2];
    pub const MOVES: u8 = 6;
    pub const DOORS: u8 = 52;
    pub const LOBBY: u8 = 30;
    pub const SECRET: u8 = 31;
    pub const RACE: u8 = 43;
    pub const RULES: u8 = 44;
    pub const TO: u8 = 60;
    pub const HELLO: [u8; 3] = [DOORS, 0xF1, 1];

    pub fn relayed(p: &[u8]) -> bool {
        matches!(p.first(), Some(&(PLAYER | CHAT | MOVES | DOORS)))
    }
    pub fn told_apart(p: &[u8]) -> bool {
        matches!(p.first(), Some(&(PLAYER | MOVES)))
    }
    pub fn for_everyone(p: &[u8]) -> bool {
        relayed(p) || p.starts_with(&WEATHER) || matches!(p.first(), Some(&(RACE | RULES)))
    }
    pub fn from_anyone(p: &[u8]) -> bool {
        relayed(p) || p.first() == Some(&RACE)
    }
}
pub const IN_VEHICLE: u8 = 1;
pub const DEAD: u8 = 2;
pub const JUMPING: u8 = 4;
pub const HOST: u8 = 8;
pub const SHARED: u8 = 16;
/// The sender's own gait in two bits: 1 walking, 2 running, 3 sprinting, 0 standing or not told (older
/// versions). Taken from the game, as FasterMP does, not guessed from speed.
pub const GAIT_SHIFT: u8 = 5;
pub const GAIT: u8 = 3 << GAIT_SHIFT;
pub const OWN_STARS: u8 = 128;
pub fn gait_of(flags: u8) -> u8 {
    (flags & GAIT) >> GAIT_SHIFT
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ride {
    pub model: u64,
    pub pos: [f32; 3],
    pub rot: [f32; 3],
    pub vel: [f32; 3],
    pub seat: i8,
    pub yours: bool,
    pub id: u16,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub time: u32,
    pub flags: u8,
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    pub heading: f32,
    pub model: u64,
    pub clock: [u8; 3],
    pub health: u16,
    pub summon: u8,
    pub wanted: u8,
    pub ride: Option<Ride>,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Car {
    pub id: u16,
    pub model: u64,
    pub driver: u64,
    pub pos: [f32; 3],
    pub rot: [f32; 3],
    pub vel: [f32; 3],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Traffic {
    pub time: u32,
    pub cars: Vec<Car>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Player(State),
    Traffic(Traffic),
}

pub const MOST_CARS: usize = 24;
const REACH: f32 = 320.0;
const TURN: f32 = 180.0;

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
    fn floats<const N: usize>(&mut self, most: f32) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for v in &mut out {
            *v = f32::from_le_bytes(self.take()?);
            if !(v.abs() <= most) {
                return None;
            }
        }
        Some(out)
    }
    fn small(&mut self, scale: f32) -> Option<[f32; 3]> {
        let mut out = [0.0; 3];
        for v in &mut out {
            *v = f32::from(i16::from_le_bytes(self.take()?)) / scale;
        }
        Some(out)
    }
    fn long(&mut self) -> Option<u64> {
        self.take().map(u64::from_le_bytes)
    }
}

fn floats(b: &mut Vec<u8>, v: &[f32]) {
    v.iter().for_each(|f| b.extend(f.to_le_bytes()));
}
fn small(b: &mut Vec<u8>, v: [f32; 3], scale: f32) {
    v.iter().for_each(|f| b.extend(((f * scale).round() as i16).to_le_bytes()));
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Message::Player(s) => s.encode(),
            Message::Traffic(t) => t.encode(),
        }
    }

    pub fn decode(b: &[u8]) -> Option<Message> {
        let mut r = Reader(b);
        match r.byte()? {
            1 => State::decode(r).map(Message::Player),
            2 => Traffic::decode(r).map(Message::Traffic),
            _ => None,
        }
    }
}

impl State {
    fn encode(&self) -> Vec<u8> {
        // Sent each frame: room for all of it at once (at most about 120 bytes), not grown on the way.
        let mut b = Vec::with_capacity(128);
        b.push(1);
        b.extend(self.time.to_le_bytes());
        b.push(self.flags);
        floats(&mut b, &self.pos);
        floats(&mut b, &self.vel);
        floats(&mut b, &[self.heading]);
        b.extend(self.model.to_le_bytes());
        b.extend(self.clock);
        b.extend(self.health.to_le_bytes());
        b.push(self.summon);
        b.push(self.wanted);
        b.push(self.ride.is_some().into());
        if let Some(c) = &self.ride {
            b.extend(c.model.to_le_bytes());
            [c.pos, c.rot, c.vel].iter().for_each(|v| floats(&mut b, v));
            b.extend([c.seat as u8, c.yours.into()]);
            b.extend(c.id.to_le_bytes());
        }
        put_name(&mut b, &self.name);
        b
    }

    fn decode(mut r: Reader) -> Option<State> {
        let s = State {
            time: u32::from_le_bytes(r.take()?),
            flags: r.byte()?,
            pos: r.floats(50_000.0)?,
            vel: r.floats(1000.0)?,
            heading: r.floats::<1>(100.0)?[0],
            model: r.long()?,
            clock: r.take()?,
            health: u16::from_le_bytes(r.take()?),
            summon: r.byte()?,
            wanted: r.byte()?.min(6),
            ride: match r.byte()? {
                0 => None,
                _ => Some(Ride {
                    model: r.long()?,
                    pos: r.floats(50_000.0)?,
                    rot: r.floats(400.0)?,
                    vel: r.floats(1000.0)?,
                    seat: r.byte()? as i8,
                    yours: r.byte()? != 0,
                    id: u16::from_le_bytes(r.take()?),
                }),
            },
            name: clean_name(std::str::from_utf8(r.0).ok()?),
        };
        let seat = s.ride.as_ref().map_or(0, |c| c.seat);
        (s.clock[0] < 24 && s.clock[1] < 60 && s.clock[2] < 60 && (-1..8).contains(&seat)).then_some(s)
    }
}

impl Traffic {
    fn encode(&self) -> Vec<u8> {
        let middle = self.cars.first().map_or([0.0; 3], |c| c.pos);
        let near = |c: &&Car| c.pos.iter().zip(middle).all(|(a, b)| (a - b).abs() < REACH);
        let mut b = vec![2];
        b.extend(self.time.to_le_bytes());
        floats(&mut b, &middle);
        for c in self.cars.iter().filter(near).take(MOST_CARS) {
            b.extend(c.id.to_le_bytes());
            b.extend(c.model.to_le_bytes());
            b.extend(c.driver.to_le_bytes());
            small(&mut b, std::array::from_fn(|i| c.pos[i] - middle[i]), 100.0);
            small(&mut b, c.rot, TURN);
            small(&mut b, c.vel, 100.0);
        }
        b
    }

    fn decode(mut r: Reader) -> Option<Traffic> {
        let time = u32::from_le_bytes(r.take()?);
        let middle: [f32; 3] = r.floats(50_000.0)?;
        let mut cars = Vec::new();
        while !r.0.is_empty() {
            let (id, model, driver) = (u16::from_le_bytes(r.take()?), r.long()?, r.long()?);
            let (off, rot, vel) = (r.small(100.0)?, r.small(TURN)?, r.small(100.0)?);
            cars.push(Car { id, model, driver, pos: std::array::from_fn(|i| middle[i] + off[i]), rot, vel });
        }
        (cars.len() <= MOST_CARS).then_some(Traffic { time, cars })
    }
}

/// What `clean_name` gives, written straight in: no String of its own each frame.
fn put_name(b: &mut Vec<u8>, name: &str) {
    let start = b.len();
    // Only ASCII is kept, so each char is one byte.
    b.extend(name.trim().chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(20).map(|c| c as u8));
    if b.len() == start {
        b.extend(b"Player");
    }
}

pub fn clean_name(name: &str) -> String {
    let name: String = name.trim().chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(20).collect();
    if name.is_empty() { "Player".into() } else { name }
}

/// What a broken or hostile peer might send, from one or more valid messages: every cut of each, each with a
/// little more behind it, with every byte changed, with a few bytes changed at random, and random bytes of any
/// length up to 300, half of them behind the first bytes of a valid one so they get past its kind. A fixed
/// seed, so a failure is found again. Each decoder's test runs its decoder on all of these: nothing another
/// player sends may end this game.
#[cfg(test)]
pub(crate) fn shaken(valid: &[Vec<u8>], mut each: impl FnMut(&[u8])) {
    let mut seed = 7u32;
    let mut dice = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 8
    };
    for v in valid {
        (0..=v.len()).for_each(|n| each(&v[..n]));
        for n in 1..=8 {
            each(&v.iter().copied().chain((0..n).map(|_| dice() as u8)).collect::<Vec<u8>>());
        }
        let mut c = v.clone();
        for i in 0..c.len() {
            for x in [1, 0x80, 0xFF] {
                c[i] ^= x;
                each(&c);
                c[i] ^= x;
            }
        }
        for _ in 0..300.min(v.len() * 20) {
            let mut c = v.clone();
            for _ in 0..1 + dice() % 4 {
                let at = dice() as usize % c.len();
                c[at] = dice() as u8;
            }
            each(&c);
        }
    }
    for i in 0..3000 {
        let head = valid.get(i / 2 % valid.len().max(1)).filter(|_| i % 2 == 0).map_or(&[][..], |v| &v[..v.len().min(1 + i / 8 % 4)]);
        let n = dice() as usize % 300;
        let b: Vec<u8> = head.iter().copied().chain((0..n).map(|_| dice() as u8)).collect();
        each(&b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_written_straight_in_is_the_same_as_its_clean_name() {
        let names = ["", "   ", "Jo", "  Jo  ", "\u{e9}\u{e9}\u{e9}", "a \u{e9}", "A name that is much longer than twenty letters",
            "tab\there", "\u{3000}wide space\u{3000}", "Zo\u{eb} K", "!@#$%^&*()_+-=[]{}|;:,.<>?"];
        for n in names {
            let mut b = Vec::new();
            put_name(&mut b, n);
            assert_eq!(b, clean_name(n).into_bytes(), "{n:?}");
        }
    }

    fn trip(m: Message) -> Option<Message> {
        Message::decode(&m.encode())
    }

    #[test]
    fn players_survive_the_trip_and_bad_ones_are_refused() {
        let ride = Ride { model: 9, pos: [1.0, 2.0, 3.0], rot: [0.1, -0.2, 179.0], vel: [30.0, 0.0, 0.5], seat: -1, yours: true, id: 77 };
        let s = State { time: 7, flags: IN_VEHICLE | HOST, pos: [1.0, -2.5, 3.0], vel: [0.0, 4.0, -1.0], heading: 1.5,
            model: 0xFBF1_DAE4_1545_B75D, clock: [23, 59, 1], health: 200, summon: 9, wanted: 3, ride: Some(ride.clone()), name: "Bro 2".into() };
        assert_eq!(trip(Message::Player(s.clone())), Some(Message::Player(s.clone())));
        let walking = State { ride: None, ..s.clone() };
        assert_eq!(trip(Message::Player(walking.clone())), Some(Message::Player(walking.clone())));
        for bad in [State { pos: [f32::NAN, 0.0, 0.0], ..s.clone() }, State { vel: [f32::INFINITY, 0.0, 0.0], ..s.clone() },
            State { clock: [24, 0, 0], ..s.clone() }, State { ride: Some(Ride { seat: 40, ..ride }), ..s.clone() }] {
            assert!(trip(Message::Player(bad)).is_none());
        }
        let whole = Message::Player(s).encode();
        for cut in 0..whole.len() - 5 {
            assert!(Message::decode(&whole[..cut]).is_none(), "{cut}");
        }
        assert_eq!(clean_name(" \u{7}\n "), "Player");
    }

    #[test]
    fn traffic_fits_one_packet_and_stays_exact() {
        let car = |i: usize| Car { id: i as u16 + 1, model: i as u64 * 7, driver: i as u64, vel: [13.5, -20.25, 0.0],
            pos: [-2350.0 + i as f32 * 9.0, -5520.0 - i as f32 * 7.0, 6.0], rot: [0.02, -0.01, 3.1] };
        let t = Traffic { time: 5, cars: (0..40).map(car).collect() };
        let sent = Message::Traffic(t.clone()).encode();
        assert!(sent.len() < 1000, "{}", sent.len());
        let Some(Message::Traffic(got)) = Message::decode(&sent) else { panic!() };
        assert_eq!(got.cars.len(), MOST_CARS);
        for (a, b) in got.cars.iter().zip(&t.cars) {
            assert_eq!((a.id, a.model, a.driver), (b.id, b.model, b.driver));
            for i in 0..3 {
                assert!((a.pos[i] - b.pos[i]).abs() < 0.02 && (a.rot[i] - b.rot[i]).abs() < 0.01 && (a.vel[i] - b.vel[i]).abs() < 0.02);
            }
        }
        assert!(Message::decode(&sent[..sent.len() - 3]).is_none());
        assert_eq!(trip(Message::Traffic(Traffic::default())), Some(Message::Traffic(Traffic::default())));
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let ride = Ride { model: 9, pos: [1.0, 2.0, 3.0], rot: [0.1, -0.2, 179.0], vel: [30.0, 0.0, 0.5], seat: 2, yours: false, id: 77 };
        let s = State { time: 7, flags: IN_VEHICLE, pos: [1.0, -2.5, 3.0], heading: 1.5, model: 5, clock: [3, 4, 5], health: 200,
            ride: Some(ride), name: "Bro".into(), ..State::default() };
        let car = Car { id: 1, model: 2, driver: 3, pos: [10.0, 20.0, 30.0], rot: [0.1; 3], vel: [1.0; 3] };
        let valid = [Message::Player(s.clone()), Message::Player(State { ride: None, ..s }), Message::Traffic(Traffic { time: 1, cars: vec![car; 3] })].map(|m| m.encode());
        shaken(&valid, |b| match Message::decode(b) {
            Some(Message::Player(s)) => assert!(s.name.len() <= 20 && s.wanted <= 6),
            Some(Message::Traffic(t)) => assert!(t.cars.len() <= MOST_CARS),
            None => {}
        });
    }
}
