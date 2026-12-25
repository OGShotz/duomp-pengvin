//! The same clothes on the same people in both games. A model has a list of looks (face, hair and clothes),
//! each under a key of 4 bytes. Making someone, the game picks one by chance unless it is told which, so
//! only the model being sent, each game dressed the same person its own way.
//!
//! The host reads the key of each person it shares, and the other game makes its copy with it. Where the
//! key is, and that CREATE_PED takes it in its cells 8 and 9, is from FasterMP (outfit_variants.rs,
//! outfit.rs and world.rs, https://github.com/traidy2222/FasterMP, GPL-3.0-or-later); the model table and
//! the list of looks were read in the game's code for this.
//!
//! What a key that isn't right does: nothing, it can't get in. Told no key, the game takes one from the
//! model's list itself (0xC50380) and writes the same three words into the request as we hand over; from
//! there on both go the same way. So a key is only used if this game has it in its own list for that very
//! model, the words are put together here from this game's table, and nothing of them comes from the other
//! player. Loading the clothes is then the game's own work, as with one it picked.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::game::{self, Entity};
use crate::link::Id;
use crate::world;

pub static ON: AtomicBool = AtomicBool::new(true);

const CODE: [(usize, usize, u64); 13] = [
    (0xB_F810, 0xE3, 0x4698_C913_C1FB_1C5D),
    (0x4E9_29D0, 0x57, 0xDD09_0D0C_3054_BC66),
    (0xDD_DF80, 0x105, 0x8B72_6A68_A7F0_D3C5),
    (0x279_46F0, 0x5D, 0xD8D1_D22C_BBCA_276B),
    (0x279_4750, 0x6E, 0xBCCF_8FDD_728E_9F8A),
    (0x7A_0E70, 0x5, 0xEBB4_FEB7_63C0_8AC4),
    (0x51E_8820, 0xF, 0xF91E_1891_7A35_FAFB),
    (0x50A_16E0, 0x45, 0xE2B5_AF72_649E_7208),
    (0x1E7_06BD, 0x3B, 0xEF2B_FC1E_AFAA_C62C),
    (0x35_0170, 0x31, 0x4E8F_5065_6F6E_6B43),
    (0x4BC_8D17, 0x72, 0x6064_21CB_0956_2D35),
    (0xC5_0380, 0x20, 0xD025_3A41_43FE_E562),
    (0xC5_051E, 0x39, 0xB4A8_3FBF_EB4C_2DA),
];

pub(crate) fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01B3))
}

fn base() -> Option<usize> {
    static BASE: OnceLock<Option<usize>> = OnceLock::new();
    *BASE.get_or_init(|| {
        let b = world::base()?;
        let other = CODE.iter().find(|(at, n, is)| world::code(b + at, *n).is_none_or(|now| sum(&now) != *is));
        if let Some((at, ..)) = other {
            game::note(&format!("clothes: the game's code differs at {at:X}, so people wear what each game picks"));
        }
        other.is_none().then_some(b)
    })
}

pub fn on() -> bool {
    ON.load(Relaxed) && base().is_some()
}

pub(crate) struct Memory<'a>(pub &'a dyn Fn(usize, usize) -> Option<Vec<u8>>);

impl Memory<'_> {
    pub fn read<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        (self.0)(at, N)?.try_into().ok()
    }
    pub fn word(&self, at: usize) -> Option<u32> {
        self.read(at).map(u32::from_le_bytes)
    }
    pub fn long(&self, at: usize) -> Option<u64> {
        self.read(at).map(u64::from_le_bytes)
    }
    pub fn pointer(&self, at: usize) -> Option<usize> {
        self.long(at).map(|p| p as usize).filter(|p| (0x1_0000..1 << 47).contains(p))
    }
}

const MODELS: usize = 0x76D_5CD0;
const KNOWN: usize = 0x76D_5C98;
const KNOWN_SIZE: usize = 0x76D_5CA0;
const THERE: usize = 0x76D_5CC0;
const LOOKS: usize = 0x78A_9640;
const DRESSED_STEP: usize = 0xABB_EECC;
const DRESSED_AT: usize = 0xABB_EED8;
const DRESSED: usize = 0xABB_EEE8;
const LONGEST: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Body {
    list: u32,
    kind: u32,
}

fn body(m: &Memory, base: usize, model: u64) -> Option<Body> {
    const NO_NUMBER: u32 = 0x3F_FFFF;
    let rows = m.word(base + MODELS + 4)?;
    if model == 0 || rows == 0 {
        return None;
    }
    let row = base + MODELS + (model % u64::from(rows)) as usize * 0x58;
    let n = m.word(row + 0xC)? as usize;
    if n == 0 || n > LONGEST {
        return None;
    }
    let names = (m.0)(m.pointer(row + 0x10)?, n * 8)?;
    let i = names.chunks_exact(8).position(|k| k == model.to_le_bytes())?;
    let number = m.word(m.pointer(row + 0x20)? + i * 4)? & NO_NUMBER;
    let gone = m.word(row + 0x2C)? as usize;
    if number == NO_NUMBER || gone > LONGEST {
        return None;
    }
    if gone > 0 {
        let gone = (m.0)(m.pointer(row + 0x30)?, gone * 4)?;
        if gone.chunks_exact(4).any(|g| u32::from_le_bytes([g[0], g[1], g[2], g[3]]) & NO_NUMBER == number) {
            return None;
        }
    }
    let [there] = m.read(m.pointer(base + THERE)? + number as usize / 8)?;
    if there >> (number % 8) & 1 == 0 {
        return None;
    }
    let known = m.pointer(m.pointer(base + KNOWN)? + number.wrapping_mul(m.word(base + KNOWN_SIZE)?) as usize)?;
    let [what] = m.read(known + 0x99)?;
    (what & 7 == 6 && m.long(known + 0x60)? == model).then_some(())?;
    Some(Body { list: m.word(known + 0x21C)?, kind: m.word(known + 0x264)? })
}

fn has(m: &Memory, base: usize, list: u32, key: u32) -> Option<bool> {
    let all = m.pointer(base + LOOKS)?;
    let rows = m.word(all)? as usize;
    if key == 0 || list == 0 || !rows.is_power_of_two() || rows > 1 << 20 {
        return None;
    }
    let first = m.pointer(all + 8)?;
    for step in 0..rows.min(512) {
        let row = first + ((list as usize + step) & (rows - 1)) * 24;
        match m.word(row)? {
            0 => return Some(false),
            l if l == list => {
                let n = m.word(row + 0xC)? as usize;
                if n == 0 || n > LONGEST {
                    return Some(false);
                }
                let looks = (m.0)(m.pointer(row + 0x10)?, n * 32)?;
                return Some(looks.chunks_exact(32).any(|l| l[..4] == key.to_le_bytes() && l[0x18] != 0));
            }
            _ => {}
        }
    }
    None
}

fn words(m: &Memory, base: usize, model: u64, key: u32) -> Option<[u32; 3]> {
    const ONE_KIND: u32 = 0xF6A7_0676;
    let b = body(m, base, model)?;
    has(m, base, b.list, key)?.then_some([key, b.list, 0xFF03_0404 | u32::from(b.kind != ONE_KIND) << 4])
}

fn key_at(m: &Memory, base: usize, object: usize, model: u64) -> Option<Option<u32>> {
    if m.long(m.pointer(object + 0x20)? + 0x60)? != model {
        return None;
    }
    let id = m.word(object + 0x9C)?;
    if id & 0x3E_0000 != 0x6_0000 {
        return None;
    }
    let place = (id & 0x1_FFFF).wrapping_mul(m.word(base + DRESSED_STEP)?).wrapping_add(7);
    let row = u16::from_le_bytes(m.read(m.pointer(base + DRESSED_AT)? + place as usize * 2)?);
    if row == u16::MAX {
        return None;
    }
    let all = m.pointer(base + DRESSED)?;
    let dressed = m.pointer(all + 0x70)?.checked_add(usize::from(row) * m.word(all + 0x78)? as usize)?;
    let n = m.word(dressed + 0x154)? as usize;
    if n == 0 || n > 96 {
        return None;
    }
    let parts = m.pointer(dressed + 0x158)?;
    let mut first = [0; 3];
    for i in 0..n {
        let part = m.pointer(parts + i * 8)?;
        let w = [m.word(part + 0x3E0)?, m.word(part + 0x3E4)?, m.word(part + 0x3E8)?];
        if w[2] & 15 == 3 {
            return Some(None);
        }
        if i == 0 {
            first = w;
        }
    }
    let same = |w: [u32; 3]| w[1] == first[1] && w[2] as u8 == first[2] as u8 && first[2] & 0x100 == 0;
    Some(words(m, base, model, first[0]).filter(|w| same(*w)).map(|w| w[0]))
}

pub fn of(e: Entity, model: u64) -> Option<Option<u32>> {
    if [game::LUCIA, game::JASON].contains(&model) {
        return Some(None);
    }
    let base = base()?;
    key_at(&Memory(&world::bytes), base, world::place_of(e)?, model)
}

pub fn chosen(model: u64, key: u32) -> Option<[u32; 3]> {
    words(&Memory(&world::bytes), base().filter(|_| on())?, model, key)
}

pub const TAG: u8 = 36;
pub const STREET: u8 = 0;
pub const POLICE: u8 = 1;
pub const PLAYER: u8 = 2;
const HEAD: usize = 6;
const EACH: usize = 10;
const MOST_KEYS: usize = 12;
pub const READ_AT_ONCE: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub id: u16,
    pub model: u32,
    pub key: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keys {
    pub whose: u8,
    pub time: u32,
    pub all: Vec<Key>,
}

impl Keys {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = vec![TAG, self.whose];
        b.extend(self.time.to_le_bytes());
        for k in self.all.iter().take(MOST_KEYS) {
            b.extend(k.id.to_le_bytes());
            b.extend(k.model.to_le_bytes());
            b.extend(k.key.to_le_bytes());
        }
        b
    }

    pub fn decode(b: &[u8]) -> Option<Keys> {
        let (head, rest) = b.split_at_checked(HEAD)?;
        if head[0] != TAG || head[1] > PLAYER || rest.is_empty() || rest.len() % EACH != 0 || rest.len() / EACH > MOST_KEYS {
            return None;
        }
        let word = |k: &[u8], at: usize| u32::from_le_bytes([k[at], k[at + 1], k[at + 2], k[at + 3]]);
        let all: Vec<Key> = rest.chunks_exact(EACH).map(|k| Key { id: u16::from_le_bytes([k[0], k[1]]), model: word(k, 2), key: word(k, 6) }).collect();
        all.iter().all(|k| k.id != 0).then_some(Keys { whose: head[1], time: word(head, 2), all })
    }
}

#[derive(Default)]
pub struct Telling {
    key: Option<u32>,
    tries: u8,
    look_at: f64,
    said: u8,
    say_at: f64,
}

const TRIES: u8 = 8;
const LOOK_MS: f64 = 400.0;
const SAY_MS: [f64; 4] = [300.0, 1000.0, 3000.0, 10_000.0];

impl Telling {
    pub fn unread(&self, now: f64) -> bool {
        self.key.is_none() && now >= self.look_at
    }

    pub fn read(&mut self, now: f64, got: Option<Option<u32>>) {
        self.tries += 1;
        self.look_at = now + LOOK_MS;
        self.key = got.map(Option::unwrap_or_default).or((self.tries >= TRIES).then_some(0));
    }

    pub fn say_again(&mut self) {
        (self.said, self.say_at) = (0, 0.0);
    }

    fn due(&self, now: f64) -> bool {
        self.key.is_some() && now >= self.say_at
    }

    fn told(&mut self, now: f64) {
        self.say_at = now + SAY_MS[usize::from(self.said).min(SAY_MS.len() - 1)];
        self.said = self.said.saturating_add(1);
    }
}

pub fn tell<'a>(now: f64, whose: u8, people: impl Iterator<Item = (u16, u64, &'a mut Telling)>) -> Option<Keys> {
    let mut due: Vec<_> = people.filter(|p| p.2.due(now)).collect();
    due.sort_by(|a, b| (a.2.said, a.2.say_at).partial_cmp(&(b.2.said, b.2.say_at)).unwrap_or(std::cmp::Ordering::Equal));
    let all: Vec<Key> = due.into_iter().take(MOST_KEYS).map(|(id, model, t)| {
        t.told(now);
        Key { id, model: model as u32, key: t.key.unwrap_or(0) }
    }).collect();
    (!all.is_empty()).then_some(Keys { whose, time: now as u32, all })
}

#[derive(Default)]
pub struct Heard(HashMap<u16, (Key, u32, f64)>);

const MOST_HEARD: usize = 220;
const KEEP_MS: f64 = 25_000.0;
pub const WAIT_MS: f64 = 300.0;

impl Heard {
    pub fn hear(&mut self, k: &Keys, now: f64) {
        self.0.retain(|_, h| now - h.2 < KEEP_MS);
        for one in &k.all {
            let known = self.0.get(&one.id);
            if known.is_some_and(|h| k.time < h.1 && h.1 - k.time < 5000) || known.is_none() && self.0.len() >= MOST_HEARD {
                continue;
            }
            self.0.insert(one.id, (*one, k.time, now));
        }
    }

    pub fn of(&self, id: u16, model: u64) -> Option<u32> {
        self.0.get(&id).filter(|h| h.0.model == model as u32).map(|h| h.0.key)
    }

    pub fn ready(&self, id: u16, model: u64, since: f64, now: f64) -> bool {
        now - since >= WAIT_MS || self.of(id, model).is_some()
    }
}

#[derive(Default)]
pub struct Trust {
    bad: Vec<(u64, u32, u8)>,
    never: u32,
    right: u32,
    wrong: u32,
    off: bool,
}

impl Trust {
    pub fn may(&self, model: u64, key: u32) -> bool {
        key != 0 && !self.off && self.bad.iter().all(|b| (b.0, b.1) != (model, key) || b.2 < 2)
    }

    fn mark(&mut self, model: u64, key: u32, by: u8) {
        if let Some(b) = self.bad.iter_mut().find(|b| (b.0, b.1) == (model, key)) {
            b.2 = b.2.saturating_add(by);
            return;
        }
        if self.bad.len() >= 64 {
            self.bad.remove(0);
        }
        self.bad.push((model, key, by));
    }

    pub fn refused(&mut self, model: u64, key: u32) {
        self.mark(model, key, 1);
    }

    pub fn never_came(&mut self, model: u64, key: u32) {
        self.mark(model, key, 2);
        self.never += 1;
        self.give_up(self.never >= 3);
    }

    pub fn seen(&mut self, model: u64, key: u32, wears: Option<u32>) {
        let same = wears == Some(key);
        *(if same { &mut self.right } else { &mut self.wrong }) += 1;
        crate::arms::told(if same { "someone has the look of the other game's" } else { "someone has another look than asked for" },
            &format!("{model:016X} key {key:08X}, {} right and {} wrong so far", self.right, self.wrong));
        self.give_up(self.wrong >= 5 && self.right == 0);
    }

    fn give_up(&mut self, yes: bool) {
        if yes && !self.off {
            self.off = true;
            game::note(&format!("clothes: given up for now, {} never came, {} right, {} wrong", self.never, self.right, self.wrong));
        }
    }
}

#[derive(Default)]
pub struct Mine {
    model: u64,
    telling: Telling,
    look_at: f64,
    friend: bool,
}

impl Mine {
    pub fn due(&mut self, now: f64, me: Entity, friend: bool) -> Option<Keys> {
        if now >= self.look_at && on() && crate::turns::may(crate::turns::Job::Mine) {
            self.look_at = now + 1000.0;
            let model = game::model(me);
            self.step(model, of(me, model), friend);
        }
        tell(now, PLAYER, std::iter::once((1, self.model, &mut self.telling)))
    }

    fn step(&mut self, model: u64, got: Option<Option<u32>>, friend: bool) {
        let key = got.flatten();
        if model != self.model || key != self.telling.key || friend != self.friend {
            (self.model, self.friend, self.telling) = (model, friend, Telling { key, ..Telling::default() });
        }
    }
}

struct Friend {
    who: Id,
    model: u32,
    key: u32,
    used: Vec<Instant>,
}
static FRIENDS: Mutex<Vec<Friend>> = Mutex::new(Vec::new());

pub fn friend_is(who: Id, k: &Keys) {
    let Some(k) = k.all.first() else { return };
    let mut all = FRIENDS.lock().unwrap_or_else(|e| e.into_inner());
    if !all.iter().any(|f| (f.who, f.model, f.key) == (who, k.model, k.key)) {
        all.retain(|f| f.who != who);
        all.push(Friend { who, model: k.model, key: k.key, used: Vec::new() });
    }
}

pub fn forget_friend(who: Id) {
    FRIENDS.lock().unwrap_or_else(|e| e.into_inner()).retain(|f| f.who != who);
}

pub fn friends(who: Id, model: u64) -> Option<[u32; 3]> {
    let mut all = FRIENDS.lock().unwrap_or_else(|e| e.into_inner());
    let f = all.iter_mut().find(|f| f.who == who && f.model == model as u32)?;
    f.used.retain(|t| t.elapsed().as_secs() < 60);
    if f.used.len() >= 2 {
        return None;
    }
    let look = chosen(model, f.key)?;
    f.used.push(Instant::now());
    Some(look)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: usize = 0x1_4000_0000;
    const MAN: u64 = 0x5E3E_A502_45DD_7619;
    const LIST: u32 = 0x1234_5678;

    #[derive(Default)]
    struct Fake(std::collections::BTreeMap<usize, u8>);

    impl Fake {
        fn put(&mut self, at: usize, b: &[u8]) {
            self.0.extend(b.iter().enumerate().map(|(i, v)| (at + i, *v)));
        }
        fn word(&mut self, at: usize, v: u32) {
            self.put(at, &v.to_le_bytes());
        }
        fn long(&mut self, at: usize, v: u64) {
            self.put(at, &v.to_le_bytes());
        }
        fn ask<T>(&self, f: impl Fn(&Memory) -> T) -> T {
            f(&Memory(&|at, n| (at..at + n).map(|a| self.0.get(&a).copied()).collect()))
        }
    }

    fn game() -> Fake {
        let mut g = Fake::default();
        g.word(BASE + MODELS + 4, 7);
        for r in 0..7 {
            let row = BASE + MODELS + r * 0x58;
            g.word(row + 0xC, 0);
        }
        let row = BASE + MODELS + (MAN % 7) as usize * 0x58;
        g.word(row + 0xC, 2);
        g.long(row + 0x10, 0x20_0000);
        g.long(row + 0x20, 0x20_1000);
        g.word(row + 0x2C, 1);
        g.long(row + 0x30, 0x20_2000);
        g.long(0x20_0000, 99);
        g.long(0x20_0008, MAN);
        g.word(0x20_1000, 4);
        g.word(0x20_1004, 0xABC0_0013);
        g.word(0x20_2000, 4);
        g.long(BASE + THERE, 0x20_3000);
        g.put(0x20_3002, &[1 << 3]);
        g.long(BASE + KNOWN, 0x20_4000);
        g.word(BASE + KNOWN_SIZE, 16);
        g.long(0x20_4000 + 0x13 * 16, 0x30_0000);
        g.put(0x30_0099, &[0xF6]);
        g.long(0x30_0060, MAN);
        g.word(0x30_021C, LIST);
        g.word(0x30_0264, 5);
        g.long(BASE + LOOKS, 0x40_0000);
        g.word(0x40_0000, 4);
        g.long(0x40_0008, 0x40_1000);
        (0..4).for_each(|r| g.word(0x40_1000 + r * 24, 0));
        g.word(0x40_1000, 0x1234_567C);
        g.word(0x40_1000 + 24, LIST);
        g.word(0x40_1000 + 24 + 0xC, 3);
        g.long(0x40_1000 + 24 + 0x10, 0x40_2000);
        for i in 0..3 {
            g.put(0x40_2000 + i * 32, &[0; 32]);
            g.word(0x40_2000 + i * 32, 0xA0 + i as u32);
            g.put(0x40_2000 + i * 32 + 0x18, &[1]);
        }
        g.long(0x50_0020, 0x30_0000);
        g.word(0x50_009C, 0x6_0002);
        g.word(BASE + DRESSED_STEP, 10);
        g.long(BASE + DRESSED_AT, 0x51_0000);
        g.put(0x51_0000 + 27 * 2, &3u16.to_le_bytes());
        g.long(BASE + DRESSED, 0x52_0000);
        g.long(0x52_0070, 0x53_0000);
        g.long(0x52_0078, 0x400);
        g.word(0x53_0C00 + 0x154, 2);
        g.long(0x53_0C00 + 0x158, 0x54_0000);
        for (i, w) in [[0xA1, LIST, 0xFF0F_0614], [0x77, 0, 0xFF03_0001]].into_iter().enumerate() {
            let part = 0x55_0000 + i * 0x1000;
            g.long(0x54_0000 + i * 8, part as u64);
            w.into_iter().enumerate().for_each(|(n, v)| g.word(part + 0x3E0 + n * 4, v));
        }
        g
    }

    #[test]
    fn a_key_is_only_good_for_a_model_that_has_it_here() {
        let g = game();
        assert_eq!(g.ask(|m| body(m, BASE, MAN)), Some(Body { list: LIST, kind: 5 }));
        assert_eq!(g.ask(|m| words(m, BASE, MAN, 0xA2)), Some([0xA2, LIST, 0xFF03_0414]));
        for (model, key) in [(MAN, 0), (MAN, 0xA3), (MAN, u32::MAX), (MAN + 7, 0xA1), (99, 0xA1), (0, 0xA1)] {
            assert_eq!(g.ask(|m| words(m, BASE, model, key)), None, "{model:X} {key:X}");
        }
        let mut g = game();
        g.put(0x40_2000 + 2 * 32 + 0x18, &[0]);
        assert_eq!((g.ask(|m| words(m, BASE, MAN, 0xA2)), g.ask(|m| words(m, BASE, MAN, 0xA1)).is_some()), (None, true));
        let mut g = game();
        g.word(0x30_0264, 0xF6A7_0676);
        assert_eq!(g.ask(|m| words(m, BASE, MAN, 0xA0)), Some([0xA0, LIST, 0xFF03_0404]));
        let spoiled: [fn(&mut Fake); 4] = [|g| g.put(0x30_0099, &[5]), |g| g.word(0x20_2000, 0x13), |g| g.put(0x20_3002, &[0]), |g| g.long(0x30_0060, 1)];
        for f in spoiled {
            let mut g = game();
            f(&mut g);
            assert_eq!(g.ask(|m| words(m, BASE, MAN, 0xA0)), None);
        }
    }

    #[test]
    fn someones_key_is_read_only_when_all_of_it_adds_up() {
        let read = |g: &Fake| g.ask(|m| key_at(m, BASE, 0x50_0000, MAN));
        assert_eq!(read(&game()), Some(Some(0xA1)));
        let with = |f: fn(&mut Fake)| {
            let mut g = game();
            f(&mut g);
            read(&g)
        };
        assert_eq!(with(|g| g.word(0x55_13E8, 0xFF03_0003)), Some(None));
        assert_eq!(with(|g| g.word(0x55_03E8, 0xFF03_0514)), Some(None));
        assert_eq!(with(|g| g.word(0x55_03E4, 9)), Some(None));
        assert_eq!(with(|g| g.word(0x55_03E0, 0xB0)), Some(None));
        assert_eq!(with(|g| g.word(0x53_0C00 + 0x154, 0)), None);
        assert_eq!(with(|g| g.long(0x54_0008, 0)), None);
        assert_eq!(with(|g| g.put(0x51_0000 + 54, &[0xFF; 2])), None);
        assert_eq!(game().ask(|m| key_at(m, BASE, 0x50_0000, 99)), None);
    }

    #[test]
    fn whatever_is_in_memory_reading_it_ends() {
        let mut x = 9u32;
        let mut roll = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            x >> 8
        };
        let good = game();
        let places: Vec<usize> = good.0.keys().copied().collect();
        for _ in 0..3000 {
            let mut g = game();
            for _ in 0..1 + roll() % 4 {
                let at = places[roll() as usize % places.len()];
                if roll() % 4 == 0 { g.0.remove(&at); } else { g.put(at, &[roll() as u8]); }
            }
            g.ask(|m| (words(m, BASE, MAN, 0xA1), key_at(m, BASE, 0x50_0000, MAN)));
        }
    }

    fn keys(time: u32, all: &[(u16, u64, u32)]) -> Keys {
        Keys { whose: STREET, time, all: all.iter().map(|k| Key { id: k.0, model: k.1 as u32, key: k.2 }).collect() }
    }

    #[test]
    fn keys_survive_the_trip_and_bad_messages_are_refused() {
        let many: Vec<_> = (1..=20).map(|i| (i, MAN, 7 * u32::from(i))).collect();
        let k = keys(5, &many);
        let sent = k.encode();
        assert_eq!(sent.len(), HEAD + EACH * MOST_KEYS);
        assert_eq!(Keys::decode(&sent), Some(Keys { all: k.all[..MOST_KEYS].to_vec(), ..k }));
        for n in 0..sent.len() {
            assert_eq!(Keys::decode(&sent[..n]).is_some(), n > HEAD && (n - HEAD) % EACH == 0, "{n}");
        }
        let with = |at: usize, v: &[u8]| {
            let mut b = sent.clone();
            b[at..at + v.len()].copy_from_slice(v);
            Keys::decode(&b)
        };
        assert!(with(0, &[5]).is_none() && with(1, &[3]).is_none() && with(HEAD, &[0, 0]).is_none());
        assert!(Keys::decode(&[&sent[..], &sent[HEAD..HEAD + EACH]].concat()).is_none());
    }

    #[test]
    fn games_before_this_pass_over_the_message() {
        let b = keys(5, &[(1, MAN, 7)]).encode();
        assert!(crate::state::Message::decode(&b).is_none() && crate::people::Crowd::decode(&b).is_none());
        assert!(crate::people::Hits::decode(&b).is_none() && crate::police::Police::decode(&b).is_none() && crate::moves::Moves::decode(&b).is_none());
        assert!(!crate::state::kind::for_everyone(&b) && !crate::state::kind::from_anyone(&b));
        assert!(![1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 20, 21, 22, 23, 24, 25, 30, 31].contains(&b[0]));
    }

    #[test]
    fn everybody_hears_every_key_though_messages_get_lost() {
        let mut people: Vec<(u16, Telling)> = (1..=50).map(|i| (i, Telling::default())).collect();
        people.iter_mut().for_each(|p| p.1.read(0.0, Some(Some(u32::from(p.0) + 100))));
        let (mut h, mut sent, mut all_by) = (Heard::default(), 0, None);
        for look in 0..700 {
            let now = f64::from(look) * 90.0;
            let Some(k) = tell(now, STREET, people.iter_mut().map(|p| (p.0, MAN, &mut p.1))) else { continue };
            assert!(k.all.len() <= MOST_KEYS);
            sent += 1;
            if sent % 3 == 0 {
                h.hear(&Keys::decode(&k.encode()).unwrap(), now);
            }
            if all_by.is_none() && (1..=50).all(|i| h.of(i, MAN) == Some(u32::from(i) + 100)) {
                all_by = Some(now);
            }
        }
        assert!(all_by.is_some_and(|t| t < 30_000.0), "{all_by:?}");
        assert!(sent < 90, "{sent}");
        people.iter_mut().for_each(|p| p.1.say_again());
        let mut h = Heard::default();
        for look in 0..6 {
            let now = 70_000.0 + f64::from(look) * 90.0;
            tell(now, STREET, people.iter_mut().map(|p| (p.0, MAN, &mut p.1))).into_iter().for_each(|k| h.hear(&k, now));
        }
        assert_eq!(h.0.len(), 50);
    }

    #[test]
    fn a_late_message_or_an_id_given_out_again_dresses_nobody_wrong() {
        let mut h = Heard::default();
        h.hear(&keys(20_000, &[(3, MAN, 7)]), 0.0);
        h.hear(&keys(19_000, &[(3, MAN, 8)]), 10.0);
        assert_eq!(h.of(3, MAN), Some(7));
        assert_eq!(h.of(3, 99), None);
        h.hear(&keys(21_000, &[(3, 99, 9)]), 20.0);
        assert_eq!((h.of(3, 99), h.of(3, MAN)), (Some(9), None));
        h.hear(&keys(50, &[(3, MAN, 5)]), 30.0);
        assert_eq!(h.of(3, MAN), Some(5));
    }

    #[test]
    fn someone_waits_a_moment_for_their_key_and_no_longer() {
        let mut h = Heard::default();
        assert!(!h.ready(3, MAN, 1000.0, 1000.0) && !h.ready(3, MAN, 1000.0, 1299.0) && h.ready(3, MAN, 1000.0, 1300.0));
        h.hear(&keys(1, &[(3, MAN, 7), (4, MAN, 0)]), 1100.0);
        assert!(h.ready(3, MAN, 1100.0, 1100.0));
        assert!(h.ready(4, MAN, 1100.0, 1100.0) && !h.ready(5, MAN, 1100.0, 1100.0));
    }

    #[test]
    fn each_players_look_is_their_own_and_goes_with_them() {
        let keys = |model: u64, key| Keys { whose: PLAYER, time: 1, all: vec![Key { id: 1, model: model as u32, key }] };
        friend_is(200, &keys(MAN, 7));
        friend_is(201, &keys(MAN, 8));
        let of = |who| FRIENDS.lock().unwrap().iter().filter(|f| f.who == who).map(|f| (f.model, f.key)).collect::<Vec<_>>();
        assert_eq!((of(200), of(201)), (vec![(MAN as u32, 7)], vec![(MAN as u32, 8)]));
        friend_is(200, &keys(99, 9));
        assert_eq!((of(200), of(201)), (vec![(99, 9)], vec![(MAN as u32, 8)]));
        forget_friend(200);
        assert_eq!((of(200), of(201)), (vec![], vec![(MAN as u32, 8)]));
        assert_eq!(friends(200, MAN), None);
        forget_friend(201);
    }

    #[test]
    fn what_is_kept_has_a_limit() {
        let mut h = Heard::default();
        for i in 1..1000u16 {
            h.hear(&keys(u32::from(i), &[(i, MAN, 7)]), f64::from(i));
        }
        assert_eq!(h.0.len(), MOST_HEARD);
        h.hear(&keys(2000, &[(1, MAN, 8), (999, MAN, 8)]), 2000.0);
        assert_eq!((h.of(1, MAN), h.of(999, MAN)), (Some(8), None));
        h.hear(&keys(40_000, &[(999, MAN, 8)]), 40_000.0);
        assert_eq!((h.0.len(), h.of(999, MAN)), (1, Some(8)));
        let mut t = Trust::default();
        (0..500).for_each(|i| t.refused(i, 1));
        assert_eq!(t.bad.len(), 64);
    }

    #[test]
    fn someone_who_cannot_be_read_is_asked_a_few_times_and_then_said_to_have_none() {
        let (mut t, mut now, mut looks) = (Telling::default(), 0.0, 0);
        while now < 20_000.0 {
            if t.unread(now) {
                t.read(now, None);
                looks += 1;
            }
            now += 90.0;
        }
        assert_eq!((looks, t.key), (TRIES, Some(0)));
    }

    #[test]
    fn three_that_never_come_end_it_however_many_did() {
        let mut t = Trust { right: 5000, ..Trust::default() };
        for i in 0..3 {
            assert!(!t.off, "{i}");
            t.never_came(MAN, 100 + i);
        }
        assert!(t.off);
    }

    #[test]
    fn a_look_that_never_comes_is_not_asked_for_again() {
        let mut t = Trust::default();
        assert!(t.may(MAN, 7) && !t.may(MAN, 0));
        t.refused(MAN, 7);
        assert!(t.may(MAN, 7));
        t.refused(MAN, 7);
        assert!(!t.may(MAN, 7) && t.may(MAN, 8) && t.may(1, 7));
        t.never += 1;
        t.mark(MAN, 8, 2);
        assert!(!t.may(MAN, 8) && !t.off);
    }

    #[test]
    fn a_player_says_their_key_and_says_a_new_one_at_once() {
        let mut m = Mine::default();
        let mut say = |now: f64, model, key, friend| {
            m.step(model, key, friend);
            tell(now, PLAYER, std::iter::once((1, m.model, &mut m.telling))).map(|k| k.all[0].key)
        };
        assert_eq!((say(0.0, 1, Some(None), false), say(1000.0, 1, None, false)), (None, None));
        assert_eq!(say(2000.0, MAN, Some(Some(7)), false), Some(7));
        assert_eq!(say(2100.0, MAN, Some(Some(7)), false), None);
        assert_eq!(say(2100.0, MAN, Some(Some(7)), true), Some(7));
        assert_eq!(say(2200.0, MAN, Some(Some(8)), true), Some(8));
        assert_eq!(say(2200.0, 1, Some(None), true), None);
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let many: Vec<_> = (1..=MOST_KEYS as u16).map(|i| (i, MAN, u32::from(i))).collect();
        let valid = [keys(5, &[(1, MAN, 7)]), keys(9, &many)].map(|k| k.encode());
        let mut heard = Heard::default();
        crate::state::shaken(&valid, |b| {
            if let Some(k) = Keys::decode(b) {
                assert!(k.all.len() <= MOST_KEYS && k.whose <= PLAYER);
                heard.hear(&k, 0.0);
            }
        });
        assert!(heard.0.len() <= MOST_HEARD);
    }
}
