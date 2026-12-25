//! Police cars and taxis are the same in both games. Neither is a model of its own: each is an ordinary model
//! in one of its presets, 4 bytes that bring a kit of parts, a livery and a light bar. Only the model being
//! sent, the other game made a plain car of it.
//!
//! Each side reads the preset of the cars it shares, and the other game makes its copy with it. A car that is
//! there already never gets another one: its kit would change under whoever sits in it.
//!
//! Where the preset is, where the game lists them and the two cells that ask for one are from FasterMP
//! (paint_factory.rs and world.rs of its pull request 712 by TideOPL, and POLICE_BASES in vehicle_looks.rs,
//! https://github.com/traidy2222/FasterMP, GPL-3.0-or-later), who made police cars that way in two games. The
//! taxis' kits are from ACDevkit/Kerosene (data/vehicle_parts.txt, MIT, see LICENSE-Kerosene.txt).
//!
//! It was followed through the game's code for this. Our call (0x4A80260) hands its twelve cells on as one
//! piece of 60h bytes to 0x4AB82C0, and that to the same builder (0x4AB8920) CREATE_VEHICLE uses. With a 1 at
//! +46h, which is in cell 8, the first word is a preset and the model is looked up from it (0x4AB91F0); with
//! none found the game says no. The finished car has it put on before anyone sees it (0x3303F0), after one
//! more look whether it is of that model (0x3815820). What isn't in this game's own lists for that very model
//! never gets that far: see [`chosen`].
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use crate::game::{self, Entity};
use crate::looks::{self, Keys, Memory, Telling};
use crate::world;

pub static ON: AtomicBool = AtomicBool::new(true);

const CODE: [(usize, usize, u64); 15] = [
    (0x4A8_0260, 0x7F, 0xFF86_E4DC_642A_06E6),
    (0x4AB_82C0, 0x327, 0xB85F_C81D_79E9_EE54),
    (0x4AB_8720, 0xD8, 0xAEB2_9CBF_09B8_209A),
    (0x4AB_8800, 0x112, 0xD011_2606_A570_07CB),
    (0x4AB_8920, 0x4E6, 0xAD6E_4BE0_BFEA_4E94),
    (0x4AB_91F0, 0x2CF, 0x1AEE_0BDD_A325_C573),
    (0x1_9DA0, 0x3, 0x6ACE_AA1B_0282_ED0B),
    (0x19_8500, 0x4, 0xDCE3_FCDA_7325_FB29),
    (0x33_03F0, 0xA3, 0xF527_3EFB_3FD7_EFBE),
    (0x4A9_0C0, 0x14, 0x268B_81DF_D290_D860),
    (0x4DB_6340, 0x4B, 0x2366_366C_6FD9_9BB0),
    (0x381_5820, 0x1E5, 0x8284_69AC_5C36_E2BA),
    (0x381_5BE0, 0x4B3, 0x914B_4811_B228_59A3),
    (0x4E6_8150, 0x4B, 0x137A_ABAB_9995_CBA4),
    (0x3D4_52C0, 0x13, 0xF7D3_8CAA_3399_B544),
];

fn base() -> Option<usize> {
    static BASE: OnceLock<Option<usize>> = OnceLock::new();
    *BASE.get_or_init(|| {
        let b = world::base()?;
        let other = CODE.iter().find(|(at, n, is)| world::code(b + at, *n).is_none_or(|now| looks::sum(&now) != *is));
        if let Some((at, ..)) = other {
            game::note(&format!("police cars and taxis: the game's code differs at {at:X}, so the other game's are plain cars here"));
        }
        other.is_none().then_some(b)
    })
}

pub fn on() -> bool {
    ON.load(Relaxed) && base().is_some()
}

const PRESETS: usize = 0xA92_2F18;
const KITS: usize = 0xA92_2F20;
const PLACES: usize = 0xAB8_3EC0;
const LONGEST: usize = 20_000;

fn listed(m: &Memory, base: usize, list: usize, key: u32) -> Option<usize> {
    let (list, places) = (m.pointer(base + list)?, m.pointer(base + PLACES)?);
    let n = m.word(list + 0x14)? as usize;
    if key == 0 || key == u32::MAX || n == 0 || n > LONGEST {
        return None;
    }
    let all = (m.0)(m.pointer(list + 0x18)?, n * 4)?;
    let (mut from, mut to) = (0, n);
    while from < to {
        let i = from + (to - from) / 2;
        let place = u32::from_le_bytes(all[i * 4..i * 4 + 4].try_into().ok()?);
        if place == 0 {
            return None;
        }
        let one = places.checked_add(place as usize)?;
        match m.word(one + 0x20)?.cmp(&key) {
            std::cmp::Ordering::Less => from = i + 1,
            std::cmp::Ordering::Greater => to = i,
            std::cmp::Ordering::Equal => return (m.read(one + 0x19)? == [1]).then_some(one),
        }
    }
    None
}

fn kit(m: &Memory, base: usize, model: u64, preset: u32) -> Option<u32> {
    let one = listed(m, base, PRESETS, preset)?;
    (model != 0 && m.long(one + 0x28)? == model).then_some(())?;
    let kit = m.word(m.pointer(one + 0x10)? + 0x10)?;
    let about = m.pointer(listed(m, base, KITS, kit)? + 0x10)?;
    (m.long(about + 0x18)? == model).then_some(kit)
}

const FIRST: [(u64, u32, u32); 6] = [
    (0xAB8A_9425_D879_B1C4, 0x3EB9_5635, 0xB621_3FB3), // Montagne
    (0xBF0A_70C5_2349_C98F, 0xE94C_8542, 0x8BDE_041C), // Stanier G2
    (0x006F_B871_5D52_8CAE, 0xD5B0_C1FB, 0x845C_4327), // Buffalo
    (0xE72C_8698_3FEF_4C16, 0x5542_604E, 0x25A2_17E7), // Lowline
    (0xBF0A_70C5_2349_C98F, 0xC903_4744, 0x56C5_5834), // Stanier G2, a taxi
    (0xAFB9_906D_03F7_6A66, 0x000E_FAC4, 0x1E35_84FF), // Minivan, a taxi
];

fn special(model: u64) -> bool {
    FIRST.iter().any(|f| f.0 == model)
}

fn preset(model: u64, has: (u32, u32), kit: impl Fn(u32) -> Option<u32>) -> Option<u32> {
    let Some(f) = FIRST.iter().find(|f| (f.0, f.1) == (model, has.0)) else { return Some(0) };
    let one = if [0, u32::MAX].contains(&has.1) { f.2 } else { has.1 };
    Some(if kit(one)? == has.0 { one } else { 0 })
}

fn special_kit(m: &Memory, base: usize, model: u64, preset: u32) -> Option<u32> {
    special(model).then(|| kit(m, base, model, preset)).flatten().filter(|k| FIRST.iter().any(|f| (f.0, f.1) == (model, *k)))
}

fn of(e: Entity, model: u64) -> Option<Option<u32>> {
    let base = base()?;
    if !special(model) {
        return Some(None);
    }
    let has = crate::paint::kit_and_preset(e)?;
    preset(model, has, |p| kit(&Memory(&world::bytes), base, model, p)).map(|p| Some(p).filter(|p| *p != 0))
}

pub fn chosen(model: u64, preset: u32) -> Option<u32> {
    let base = base().filter(|_| may(model, preset))?;
    special_kit(&Memory(&world::bytes), base, model, preset).map(|_| preset)
}

pub fn may(model: u64, preset: u32) -> bool {
    preset != 0 && special(model) && on() && LUCK.lock().unwrap_or_else(|e| e.into_inner()).may(model, preset)
}

pub fn alike(e: Entity, model: u64, want: u32) -> bool {
    let Some(kit) = base().filter(|_| on() && want != 0).and_then(|b| special_kit(&Memory(&world::bytes), b, model, want)) else { return true };
    crate::paint::kit_and_preset(e).is_none_or(|has| has.0 == kit)
}

struct Luck {
    came: u32,
    lost: u32,
    bad: Vec<(u64, u32)>,
}
static LUCK: Mutex<Luck> = Mutex::new(Luck { came: 0, lost: 0, bad: Vec::new() });

impl Luck {
    fn off(&self) -> bool {
        self.lost >= 4 && self.lost * 5 > self.came
    }

    fn may(&self, model: u64, preset: u32) -> bool {
        !self.off() && self.bad.iter().filter(|b| **b == (model, preset)).count() < 3
    }

    fn came(&mut self, model: u64, preset: u32) {
        self.bad.retain(|b| *b != (model, preset));
        self.came += 1;
    }

    fn lost(&mut self, model: u64, preset: u32) {
        if self.bad.len() >= 64 {
            self.bad.remove(0);
        }
        self.bad.push((model, preset));
        self.lost += 1;
    }
}

pub fn lost(model: u64, preset: u32) {
    let mut l = LUCK.lock().unwrap_or_else(|e| e.into_inner());
    let was = l.off();
    l.lost(model, preset);
    crate::arms::told("a car with a preset didn't come", &format!("{model:016X} preset {preset:08X}, {} came and {} didn't", l.came, l.lost));
    if l.off() && !was {
        game::note("police cars and taxis: given up for now, they are plain cars here");
    }
}

pub fn came(e: Entity, model: u64, preset: u32) {
    let mut l = LUCK.lock().unwrap_or_else(|e| e.into_inner());
    l.came(model, preset);
    crate::arms::told("a car was made with a preset", &format!("{model:016X} preset {preset:08X}, kit and preset now {:08X?}", crate::paint::kit_and_preset(e)));
}

pub const TAG: u8 = 40;
const READ_AT_ONCE: usize = 12;

fn pack(k: &Keys) -> Vec<u8> {
    let mut b = k.encode();
    b[0] = TAG;
    b
}
pub fn unpack(p: &[u8]) -> Option<Keys> {
    let (_, rest) = p.split_first().filter(|p| *p.0 == TAG)?;
    Keys::decode(&[&[looks::TAG], rest].concat())
}

#[derive(Default)]
pub struct Known(u64, Telling);

impl Known {
    pub fn say_again(&mut self) {
        self.1.say_again();
    }
}

pub fn read<'a>(now: f64, cars: impl Iterator<Item = (Entity, &'a mut Known)>) {
    if !on() {
        return;
    }
    for (e, k) in cars.filter(|c| c.1.1.unread(now)).take(READ_AT_ONCE).filter(|c| game::alive(c.0)) {
        k.0 = game::model(e);
        k.1.read(now, of(e, k.0));
    }
}

pub fn tell<'a>(now: f64, whose: u8, cars: impl Iterator<Item = (u16, &'a mut Known)>) -> Option<Vec<u8>> {
    looks::tell(now, whose, cars.filter(|c| special(c.1.0)).map(|(id, k)| (id, k.0, &mut k.1))).map(|k| pack(&k))
}

const MINE: u16 = 1;

#[derive(Default)]
pub struct Mine {
    car: Option<Entity>,
    known: Known,
    friend: bool,
}

impl Mine {
    pub fn due(&mut self, now: f64, car: Option<Entity>, friend: bool) -> Option<Vec<u8>> {
        if (car, friend) != (self.car, self.friend) {
            (self.car, self.friend, self.known) = (car, friend, Known::default());
        }
        read(now, car.map(|e| (e, &mut self.known)).into_iter());
        tell(now, looks::PLAYER, std::iter::once((MINE, &mut self.known)))
    }
}

#[derive(Default)]
pub struct Heard(looks::Heard);

impl Heard {
    pub fn hear(&mut self, k: &Keys, now: f64) {
        self.0.hear(k, now);
    }

    pub fn of(&self, id: u16, model: u64) -> u32 {
        self.0.of(id, model).unwrap_or(0)
    }

    pub fn ready(&self, id: u16, model: u64, since: f64, now: f64) -> bool {
        !on() || !special(model) || self.0.ready(id, model, since, now)
    }

    pub fn of_friend(&self, model: u64) -> u32 {
        self.of(MINE, model)
    }
    pub fn friend_ready(&self, model: u64, since: f64, now: f64) -> bool {
        self.ready(MINE, model, since, now)
    }
}

#[cfg(test)]
pub fn message(whose: u8, time: u32, all: &[(u16, u64, u32)]) -> Vec<u8> {
    pack(&Keys { whose, time, all: all.iter().map(|a| looks::Key { id: a.0, model: a.1 as u32, key: a.2 }).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const BASE: usize = 0x1_4000_0000;
    const STANIER: u64 = 0xBF0A_70C5_2349_C98F;
    const POLICE: u32 = 0x8BDE_041C;
    const POLICE_KIT: u32 = 0xE94C_8542;

    #[derive(Clone, Default)]
    struct Fake(BTreeMap<usize, u8>);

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
        fn kit(&self, model: u64, preset: u32) -> Option<u32> {
            kit(&Memory(&|at, n| (at..at + n).map(|a| self.0.get(&a).copied()).collect()), BASE, model, preset)
        }
    }

    const DB: usize = 0x2_0000_0000;
    fn game() -> Fake {
        let mut g = Fake::default();
        g.long(BASE + PLACES, DB as u64);
        let presets: Vec<(u32, u64, u32)> = (1..40).map(|i| (i * 1000, u64::from(i), i * 7)).chain([(POLICE, STANIER, POLICE_KIT), (0xF000_0000, 5, 35)]).collect();
        let kits: Vec<(u32, u64)> = (1..40).map(|i| (i * 7, u64::from(i))).chain([(POLICE_KIT, STANIER)]).collect();
        for (list, at, n) in [(PRESETS, 0x3_0000_0000usize, presets.len()), (KITS, 0x3_1000_0000, kits.len())] {
            g.long(BASE + list, at as u64);
            g.word(at + 0x14, n as u32);
            g.long(at + 0x18, at as u64 + 0x100);
        }
        for (i, (preset, model, kit)) in presets.iter().enumerate() {
            let place = 0x1000 + i * 0x100;
            g.word(0x3_0000_0100 + i * 4, place as u32);
            g.word(DB + place + 0x20, *preset);
            g.put(DB + place + 0x19, &[1]);
            g.long(DB + place + 0x28, *model);
            g.long(DB + place + 0x10, (DB + place + 0x40) as u64);
            g.word(DB + place + 0x50, *kit);
        }
        for (i, (kit, model)) in kits.iter().enumerate() {
            let place = 0x9000 + i * 0x100;
            g.word(0x3_1000_0100 + i * 4, place as u32);
            g.word(DB + place + 0x20, *kit);
            g.put(DB + place + 0x19, &[1]);
            g.long(DB + place + 0x10, (DB + place + 0x40) as u64);
            g.long(DB + place + 0x58, *model);
        }
        g
    }

    #[test]
    fn only_a_preset_this_game_lists_for_that_model_is_taken() {
        let g = game();
        assert_eq!(g.kit(STANIER, POLICE), Some(POLICE_KIT));
        for i in 1..40u32 {
            assert_eq!(g.kit(u64::from(i), i * 1000), Some(i * 7), "each is found, wherever in the list");
        }
        assert_eq!(g.kit(7, POLICE), None, "of another model");
        for made_up in [0, 1, 1500, POLICE + 1, u32::MAX - 1, u32::MAX] {
            assert_eq!(g.kit(STANIER, made_up), None);
        }
        assert_eq!(g.kit(0, POLICE), None);
    }

    #[test]
    fn whatever_is_switched_off_or_cant_be_read_gives_no_preset() {
        let whole = game();
        let broken = |f: &dyn Fn(&mut Fake)| {
            let mut g = whole.clone();
            f(&mut g);
            g.kit(STANIER, POLICE)
        };
        let (preset, kit) = (DB + 0x1000 + 39 * 0x100, DB + 0x9000 + 39 * 0x100);
        assert_eq!(broken(&|_| ()), Some(POLICE_KIT));
        assert_eq!(broken(&|g| g.put(preset + 0x19, &[0])), None);
        assert_eq!(broken(&|g| g.put(kit + 0x19, &[0])), None);
        assert_eq!(broken(&|g| g.long(preset + 0x28, 0)), None, "not tied to its model yet");
        assert_eq!(broken(&|g| g.long(kit + 0x58, 3)), None, "a kit of another model");
        assert_eq!(broken(&|g| g.word(0x3_0000_0014, 0)), None);
        assert_eq!(broken(&|g| g.word(0x3_0000_0014, u32::MAX)), None);
        assert_eq!(broken(&|g| g.long(BASE + KITS, 0)), None);
        for at in whole.0.keys() {
            let mut g = whole.clone();
            g.0.remove(at);
            assert!([None, Some(POLICE_KIT)].contains(&g.kit(STANIER, POLICE)));
        }
    }

    #[test]
    fn a_patrol_that_says_no_preset_is_known_by_its_kit() {
        let kit = |p| FIRST.iter().find(|f| f.2 == p).map(|f| f.1).or((p == 5).then_some(50));
        assert_eq!(preset(STANIER, (POLICE_KIT, 0), kit), Some(POLICE));
        assert_eq!(preset(STANIER, (0xC903_4744, u32::MAX), kit), Some(0x56C5_5834), "a taxi");
        assert_eq!(preset(3, (POLICE_KIT, 0), kit), Some(0), "that kit on another model");
        assert_eq!(preset(STANIER, (0x4F76_927A, 0), kit), Some(0), "an ordinary one");
        assert_eq!(preset(STANIER, (POLICE_KIT, 6), |_| Some(POLICE_KIT)), Some(6), "another of the police's");
        assert_eq!(preset(STANIER, (POLICE_KIT, 5), kit), Some(0), "its kit was changed since");
        assert_eq!(preset(STANIER, (POLICE_KIT, 6), kit), None, "not listed: perhaps later");
    }

    #[test]
    fn an_ordinary_cars_preset_is_neither_told_nor_asked_for() {
        assert_eq!(preset(3, (50, 5), |_| Some(50)), Some(0));
        assert_eq!(preset(STANIER, (0x4F76_927A, 0x463F_FAD6), |_| Some(0x4F76_927A)), Some(0));
        let mut g = game();
        let ask = |g: &Fake, model, preset| {
            let whole = g.kit(model, preset);
            let m = |at, n| (at..at + n).map(|a| g.0.get(&a).copied()).collect::<Option<Vec<u8>>>();
            (whole, special_kit(&Memory(&m), BASE, model, preset))
        };
        assert_eq!(ask(&g, 7, 7000), (Some(49), None), "whoever says so");
        assert_eq!(ask(&g, STANIER, POLICE), (Some(POLICE_KIT), Some(POLICE_KIT)));
        g.long(DB + 0x1000 + 6 * 0x100 + 0x28, STANIER);
        g.long(DB + 0x9000 + 6 * 0x100 + 0x58, STANIER);
        assert_eq!(ask(&g, STANIER, 7000), (Some(49), None));
        let mut k = Known(7, Telling::default());
        k.1.read(0.0, Some(Some(7000)));
        assert!(tell(0.0, looks::STREET, std::iter::once((1, &mut k))).is_none());
    }

    #[test]
    fn messages_are_whole_and_bounded_and_older_games_pass_over_them() {
        let all: Vec<(u16, u64, u32)> = (1..=12).map(|i| (i, STANIER, POLICE + u32::from(i))).collect();
        let p = message(looks::POLICE, 7, &all);
        let back = unpack(&p).unwrap();
        assert_eq!((back.whose, back.time, back.all.len()), (looks::POLICE, 7, 12));
        assert_eq!(back.all[0], looks::Key { id: 1, model: STANIER as u32, key: POLICE + 1 });
        for cut in 0..p.len() {
            assert!(unpack(&p[..cut]).is_none_or(|k| k.all.len() < 12));
        }
        assert!(unpack(&[&p[..], &p[6..]].concat()).is_none(), "too many");
        assert!(unpack(&message(9, 7, &all)).is_none() && unpack(&message(0, 7, &[(0, 1, 1)])).is_none());
        assert!(Keys::decode(&p).is_none());
        let mut clothes = p.clone();
        clothes[0] = looks::TAG;
        assert!(unpack(&clothes).is_none());
        assert!(crate::state::Message::decode(&p).is_none() && crate::moves::Moves::decode(&p).is_none());
        assert!(!crate::state::kind::relayed(&p));
    }

    #[test]
    fn a_street_of_cars_is_told_within_two_seconds() {
        let mut cars: BTreeMap<u16, Known> = (1..=108).map(|id| (id, Known(STANIER, Telling::default()))).collect();
        cars.values_mut().for_each(|k| k.1.read(0.0, Some(Some(POLICE))));
        let mut h = Heard::default();
        for i in 0..20 {
            let now = f64::from(i) * 100.0;
            let p = tell(now, looks::STREET, cars.iter_mut().map(|(id, k)| (*id, k)));
            p.into_iter().for_each(|p| h.hear(&unpack(&p).unwrap(), now));
        }
        assert!((1..=108).all(|id| h.of(id, STANIER) == POLICE));
        assert_eq!((h.of(1, 7), h.of(200, STANIER)), (0, 0), "another model, and one never heard of");
    }

    #[test]
    fn a_car_waits_a_moment_for_its_preset_and_no_longer() {
        let mut h = Heard::default();
        assert!(!h.0.ready(4, STANIER, 1000.0, 1000.0) && !h.0.ready(4, STANIER, 1000.0, 1299.0));
        assert!(h.0.ready(4, STANIER, 1000.0, 1300.0), "an older game never says one");
        h.hear(&unpack(&message(looks::STREET, 5, &[(4, STANIER, POLICE), (5, STANIER, 0)])).unwrap(), 1100.0);
        assert!(h.0.ready(4, STANIER, 1000.0, 1100.0) && h.0.ready(5, STANIER, 1000.0, 1100.0), "nor one without");
        assert!(!h.0.ready(4, 7, 1000.0, 1100.0), "a number given out again");
        assert!(!on() && h.ready(9, STANIER, 0.0, 0.0) && chosen(STANIER, POLICE).is_none());
    }

    #[test]
    fn a_preset_that_brings_no_car_isnt_asked_for_again() {
        let mut l = Luck { came: 0, lost: 0, bad: Vec::new() };
        l.lost(1, 5);
        l.lost(1, 5);
        assert!(l.may(1, 5), "that happens to any car");
        l.lost(1, 5);
        assert!(!l.may(1, 5) && l.may(1, 6) && l.may(2, 5));
        l.lost(2, 7);
        assert!(!l.may(9, 9), "none of four came");
        (0..50).for_each(|_| l.came(2, 7));
        assert!(l.may(9, 9) && !l.may(1, 5));
        for i in 0..2000 {
            if i % 20 == 0 { l.lost(2, 7) } else { l.came(2, 7) }
            assert!(l.may(2, 7));
        }
        (0..1000).for_each(|i| l.lost(i, 1));
        assert!(l.bad.len() == 64 && l.off());
    }

    #[test]
    fn each_police_and_taxi_kit_is_listed_once() {
        let kits: std::collections::BTreeSet<_> = FIRST.iter().map(|f| (f.0, f.1)).collect();
        assert_eq!(kits.len(), FIRST.len());
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let valid = [message(looks::STREET, 5, &[(1, STANIER, POLICE)]), message(looks::POLICE, 6, &[(1, STANIER, POLICE), (2, 7, 8)])];
        let mut heard = Heard::default();
        crate::state::shaken(&valid, |b| {
            if let Some(k) = unpack(b) {
                heard.hear(&k, 0.0);
            }
        });
    }
}
