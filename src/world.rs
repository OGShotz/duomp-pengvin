//! The game's three lists of things still being made. Each has a hundred places and the game doesn't
//! check: one too many lands on a lock, and everything waits for ever (found by ReVIved, A106).
use std::sync::OnceLock;

use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::safely;

const MANAGER: usize = 0x99A_AD30;
const LISTS: [(usize, usize); 3] = [(0x2F60, 0x3428), (0x30F8, 0x3440), (0x3290, 0x3458)];

#[track_caller]
pub fn read<const N: usize>(at: usize) -> Option<[u32; N]> {
    let (mut v, mut got) = ([0u32; N], 0);
    // SAFETY: a checked copy of our own process's memory; a bad address fails.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as _, v.as_mut_ptr().cast(), N * 4, &mut got) };
    (ok != 0 && got == N * 4).then_some(v)
}

#[track_caller]
pub fn bytes(at: usize, n: usize) -> Option<Vec<u8>> {
    let (mut v, mut got) = (vec![0u8; n], 0);
    // SAFETY: as in [`read`].
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as _, v.as_mut_ptr().cast(), n, &mut got) };
    (ok != 0 && got == n).then_some(v)
}

#[track_caller]
pub fn code(at: usize, n: usize) -> Option<Vec<u8>> {
    let mut v = bytes(at, n)?;
    for i in 0..n.saturating_sub(8) {
        if let Some((was, _)) = own_place(at + i, &v[i..i + 9]) {
            v[i..i + 9].copy_from_slice(&was);
        }
    }
    Some(v)
}
#[track_caller]
fn own_place(at: usize, now: &[u8]) -> Option<([u8; 9], u32)> {
    if now[0] != 0xE8 || now[5..9] != [0x0F, 0x1F, 0x40, 0] {
        return None;
    }
    let to = (at + 5).wrapping_add_signed(i32::from_le_bytes(now[1..5].try_into().ok()?) as isize);
    let b = bytes(to, 17)?;
    let mov = b[0] == 0x65 && b[1] & 0xFB == 0x48 && b[2] == 0x8B && b[3] & 0xC7 == 4 && b[4..9] == [0x25, 0x58, 0, 0, 0];
    let lea = b[9] & 0xFA == 0x48 && b[10] == 0x8D && b[11] & 0xC0 == 0x80 && b[16] == 0xC3;
    (mov && lea).then(|| (std::array::from_fn(|i| b[i]), u32::from_le_bytes([b[12], b[13], b[14], b[15]])))
}
#[track_caller]
pub fn thread_place(at: usize) -> Option<u32> {
    let now = bytes(at, 9)?;
    match own_place(at, &now) {
        Some((_, place)) => (place < 0x4000 && place % 8 == 0).then_some(place),
        None => (now[0] == 0x65 && now[4..] == [0x25, 0x58, 0, 0, 0]).then_some(0),
    }
}

const PHYSICS: usize = 0xA95_DEE0;
const AT_WORK: usize = 0x2_0C34;

pub const SIZE: u32 = 0x0B06_D000;

#[track_caller]
pub fn base() -> Option<usize> {
    static BASE: OnceLock<Option<usize>> = OnceLock::new();
    *BASE.get_or_init(|| crate::boot::game().filter(|g| g.1 == SIZE as _).map(|g| g.0 as usize))
}

#[track_caller]
pub(crate) fn pointer(at: usize) -> Option<usize> {
    let [lo, hi] = read::<2>(at)?;
    Some((lo as usize) | (hi as usize) << 32).filter(|p| *p != 0)
}

#[track_caller]
pub fn physics_at_work() -> bool {
    crate::measure::count(crate::measure::GAMEFN, "physics_at_work()", std::panic::Location::caller(), 0);
    base().and_then(|b| read::<1>(pointer(b + PHYSICS)? + AT_WORK)).is_some_and(|b| b[0] & 0xFF != 0)
}

const OBJECT: usize = 0x35_0170;
const ANIMATED: usize = 0x4D9_FA40;
const MUST_KNOW: [&str; 2] = ["the look-up of an entity", "the look-up of a body's moves"];
#[track_caller]
pub fn must_know(name: &str) -> bool {
    MUST_KNOW.contains(&name)
}
#[track_caller]
pub fn blind() -> bool {
    MUST_KNOW.iter().any(|n| crate::game::is_broken(n))
}

#[track_caller]
fn found(base: usize, e: &crate::game::Entity) -> Option<usize> {
    // SAFETY: the game's own look-up, at its place in the one build `base` accepts. It only reads, 16 bytes of `e`.
    unsafe { safely::call(MUST_KNOW[0], base + OBJECT, [std::ptr::from_ref(e) as u64]) }.map(|a| a as usize)
}
#[track_caller]
fn animated(base: usize, id: u32) -> Option<usize> {
    // SAFETY: as in [`found`]; it takes the number only.
    unsafe { safely::call(MUST_KNOW[1], base + ANIMATED, [id.into()]) }.map(|a| a as usize)
}

#[track_caller]
fn parts(rows: [u32; 4]) -> impl Iterator<Item = u8> {
    rows.into_iter().flat_map(u32::to_le_bytes).take(12).enumerate().filter(|(i, p)| i % 6 != 0 && *p < 30).map(|(_, p)| p)
}

#[track_caller]
fn object(e: crate::game::Entity) -> Option<(usize, u32)> {
    let base = base()?;
    let object = found(base, &e)?;
    let id = read::<1>(object.checked_add(0x9C).filter(|_| object != 0)?)?[0];
    Some((object, id))
}

#[track_caller]
pub fn place_of(e: crate::game::Entity) -> Option<usize> {
    object(e).map(|o| o.0)
}

const GUN: usize = 0x523_F870;
#[track_caller]
pub fn gun_of(e: crate::game::Entity) -> Option<usize> {
    gun_by(object(e)?.1)
}
#[track_caller]
pub fn gun_by(id: u32) -> Option<usize> {
    static SAME: OnceLock<bool> = OnceLock::new();
    let base = base()?;
    let first = [0x48, 0x83, 0xEC, 0x28, 0xE8, 0x57, 0xA7, 0xCF, 0xFF, 0x48, 0x85, 0xC0, 0x74, 0x0C, 0x48, 0x8B, 0x80, 0x08, 0x1F, 0x00, 0x00, 0x48, 0x83, 0xC4, 0x28, 0xC3];
    if !*SAME.get_or_init(|| bytes(base + GUN, first.len()).is_some_and(|b| b == first)) {
        return None;
    }
    // SAFETY: the game's own look-up, its bytes just checked. It only reads, and gives 0 for anything else.
    unsafe { safely::call("the look-up of a gun", base + GUN, [id.into()]) }.map(|g| g as usize).filter(|g| *g != 0)
}

const CONTROLS: usize = 0x4EC_2D10;
/// Whether it can be steered. The game's steering and handbrake functions read through this without
/// looking, and end the game for something without it, such as a trailer (found by larp-coop,
/// https://github.com/d1ll3x3/larp-coop, GPL-3.0-or-later).
#[track_caller]
pub fn steerable(e: crate::game::Entity) -> bool {
    #[cfg(test)]
    if let Some(k) = crate::game::pretend::kind(e) {
        return k != crate::game::pretend::HITCHED;
    }
    controls_of(e).is_some()
}
#[track_caller]
pub fn controls_of(e: crate::game::Entity) -> Option<usize> {
    static SAME: OnceLock<bool> = OnceLock::new();
    let base = base()?;
    if !*SAME.get_or_init(|| bytes(base + CONTROLS, 12).is_some_and(|b| b == [0x89, 0xC8, 0x25, 0, 0, 0x3E, 0, 0x3D, 0, 0, 0x04, 0])) {
        return None;
    }
    let (_, id) = object(e)?;
    // SAFETY: the game's own look-up, its first bytes just checked. It only reads.
    unsafe { safely::call("the look-up of a car's controls", base + CONTROLS, [id.into()]) }.map(|c| c as usize).filter(|c| *c != 0)
}

const HURT: usize = 0x111_DC50;
const HURT_WALK: usize = 0x524_5750;
const HURT_ONE: usize = 0x58;
const HURT_COUNT: usize = 0x370;
#[track_caller]
pub fn hurt_by(e: crate::game::Entity) -> Option<Vec<usize>> {
    static SAME: OnceLock<bool> = OnceLock::new();
    let base = base()?;
    let same = *SAME.get_or_init(|| {
        bytes(base + HURT, 29).is_some_and(|b| b == [
            0xB8, 0x11, 0x05, 0, 0, 0x48, 0x8D, 0x15, 0x54, 0x17, 0xAA, 0x09, 0xC4, 0xE2, 0x78, 0xF7, 0xC1, 0x4C, 0x69, 0xC0, 0x38, 0x02, 0, 0, 0x41, 0x8B, 0x44, 0x10, 0x14,
        ]) && bytes(base + HURT_WALK, 41).is_some_and(|b| b == [
            0x48, 0x85, 0xC9, 0x74, 0x24, 0x8B, 0x81, 0x70, 0x03, 0, 0, 0x4C, 0x6B, 0xC0, 0x58, 0x49, 0x01, 0xC8, 0x8D, 0x48, 0x01, 0xFF, 0xC9, 0x85, 0xC9, 0x7E, 0x0E,
            0x49, 0x8D, 0x40, 0xA8, 0x49, 0x39, 0x50, 0xB0, 0x49, 0x89, 0xC0, 0x75, 0xED, 0xC3,
        ])
    });
    if !same {
        return None;
    }
    let (_, id) = object(e)?;
    // SAFETY: the game's own look-up, its bytes just checked. It only reads, and gives 0 for one without.
    let hurt = unsafe { safely::call("the look-up of who hurt it", base + HURT, [id.into()]) }? as usize;
    culprits(&bytes(pointer(hurt.checked_add(0x10).filter(|_| hurt != 0)?)?, HURT_COUNT + 4)?)
}

#[track_caller]
fn culprits(list: &[u8]) -> Option<Vec<usize>> {
    let n = u32::from_le_bytes(list.get(HURT_COUNT..HURT_COUNT + 4)?.try_into().ok()?) as usize;
    let who = |i: usize| list[i * HURT_ONE + 8..][..8].try_into().map_or(0, usize::from_le_bytes);
    (n <= HURT_COUNT / HURT_ONE).then(|| (0..n).map(who).filter(|w| *w != 0).collect())
}

const TAKE_OFF: usize = 0x3F3_0D40;
pub enum Off {
    Not,
    Taken,
    Cant,
}
/// Takes a vehicle about to be deleted off the list of half-made ones: a deleted one would hold its
/// place there for good (ReVIved-MP's veh_pending_drop, GPL-3.0).
#[track_caller]
pub fn take_off(e: crate::game::Entity) -> Off {
    #[track_caller]
    fn look(e: crate::game::Entity) -> Option<Off> {
        static SAME: OnceLock<bool> = OnceLock::new();
        let base = base()?;
        let manager = pointer(base + MANAGER)?;
        let list = manager + LISTS[2].0;
        let [room, n] = read::<2>(list)?;
        if room != 100 || n == 0 {
            return None;
        }
        let (object, id) = object(e)?;
        if id & 0x3E_0000 != 0x4_0000 || !read::<100>(list + 8)?[..n.min(100) as usize].contains(&id) {
            return None;
        }
        let same = *SAME.get_or_init(|| {
            bytes(base + TAKE_OFF, 22).is_some_and(|b| b == [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x8B, 0x81, 0x58, 0x34, 0, 0])
                && bytes(base + TAKE_OFF + 0xEF, 11).is_some_and(|b| b == [0x48, 0x81, 0xC7, 0x90, 0x32, 0, 0, 0x48, 0x89, 0xFA, 0xE8])
        });
        if !same {
            return None;
        }
        // SAFETY: the game's own function, checked just now; it takes the list's lock itself.
        let did = unsafe { safely::call("taking a car off the list of unfinished ones", base + TAKE_OFF, [manager as u64, object as u64]) };
        Some(if did.is_some() { Off::Taken } else { Off::Cant })
    }
    look(e).unwrap_or(Off::Not)
}

#[track_caller]
pub fn moves_at_work(e: crate::game::Entity) -> bool {
    crate::measure::count(crate::measure::GAMEFN, "moves_at_work()", std::panic::Location::caller(), 0);
    #[track_caller]
    fn look(e: crate::game::Entity) -> Option<bool> {
        let base = base()?;
        let object = found(base, &e)?;
        let id = read::<1>(object.checked_add(0x9C).filter(|_| object != 0)?)?[0];
        let moves = animated(base, id)?;
        let rows = read::<4>(moves.checked_add(0x18).filter(|_| moves != 0)?)?;
        Some(parts(rows).any(|p| {
            let state = pointer(moves + 0xA0 + usize::from(p) * 8).and_then(|t| read::<1>(t + 0x38 + 0xC5));
            state.is_some_and(|s| s[0] & 0xFFFF != 0)
        }))
    }
    look(e).unwrap_or_else(blind)
}

#[cfg(feature = "dev")]
#[track_caller]
pub fn moves_line(e: crate::game::Entity) -> String {
    let Some(base) = base() else { return "?".into() };
    let Some(object) = found(base, &e) else { return "?".into() };
    if object == 0 { return "none".into() }
    let id = read::<1>(object + 0x9C).map_or(0, |i| i[0]);
    let Some(moves) = animated(base, id) else { return "?".into() };
    if moves == 0 { return "no moves".into() }
    let Some(rows) = read::<4>(moves + 0x18) else { return "?".into() };
    let state = |p: u8| if p >= 30 { "--".to_string() } else {
        pointer(moves + 0xA0 + usize::from(p) * 8).and_then(|t| read::<1>(t + 0x38 + 0xC5)).map_or("??".into(), |s| format!("{:x}{:x}", s[0] & 0xFF, s[0] >> 8 & 0xFF))
    };
    let row: Vec<String> = rows.iter().flat_map(|r| r.to_le_bytes()).take(12).map(state).collect();
    let n = |at: usize| read::<1>(base + at).map_or(9, |v| v[0] & 0xFF);
    format!("{} / {} rows {}{} ph {}", row[..6].join(" "), row[6..].join(" "), n(0x9E4_0E88), n(0x9E3_9D98), u8::from(physics_at_work()))
}

const THREADS: usize = 0x9DF_7858;
const THREAD_COUNT: usize = 0x9DF_7860;

#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub id: u32,
    pub state: u8,
    pub hash: u32,
    pub text: String,
}

#[track_caller]
pub fn threads() -> Vec<Thread> {
    let Some(base) = base() else { return Vec::new() };
    let (Some(list), Some(n)) = (pointer(base + THREADS), read::<1>(base + THREAD_COUNT)) else { return Vec::new() };
    let n = (n[0] & 0xFFFF).min(512) as usize;
    (0..n).filter_map(|i| {
        let t = pointer(list + i * 8)?;
        let [id] = read::<1>(t + 0x348)?;
        let state = (read::<1>(t + 0x344)?[0] & 0xFF) as u8;
        let [hash] = read::<1>(t + 0x2B8)?;
        let raw: Vec<u8> = read::<16>(t + 0x278)?.into_iter().flat_map(u32::to_le_bytes).collect();
        let text = printable(&raw);
        (id != 0 && state < 4).then_some(Thread { id, state, hash, text })
    }).collect()
}

/// Only which scripts run, by the names' hashes: this is asked several times a second, and the rest of [`threads`] takes
/// five looks at each of them.
#[track_caller]
pub fn running() -> Vec<u32> {
    let Some(base) = base() else { return Vec::new() };
    let (Some(list), Some(n)) = (pointer(base + THREADS), read::<1>(base + THREAD_COUNT)) else { return Vec::new() };
    let n = (n[0] & 0xFFFF).min(512) as usize;
    let hash = |t: usize| {
        let t = read::<37>(t + 0x2B8)?; // up to 0x34C
        (t[36] != 0 && t[35] & 0xFF < 4).then_some(t[0])
    };
    (0..n).filter_map(|i| hash(pointer(list + i * 8)?)).collect()
}

#[track_caller]
fn printable(raw: &[u8]) -> String {
    raw.split(|b| !(0x20..0x7F).contains(b)).filter(|r| r.len() >= 4).max_by_key(|r| r.len()).map_or(String::new(), |r| String::from_utf8_lossy(r).into())
}

const SCRIPT_CARS: usize = 0xA4A_CA50;

#[track_caller]
pub fn script_cars() -> Option<u32> {
    read::<1>(base()? + SCRIPT_CARS).map(|b| b[0]).filter(|n| *n < 1000)
}

#[track_caller]
pub fn unfinished() -> Option<[(u32, u32); 3]> {
    let manager = pointer(base()? + MANAGER)?;
    let mut all = [(0, 0); 3];
    for (out, (list, lock)) in all.iter_mut().zip(LISTS) {
        let [room, n] = read::<2>(manager + list)?;
        if room != 100 {
            return None;
        }
        *out = (n, read::<1>(manager + lock)?[0]);
    }
    Some(all)
}

/// Pools of the game with a fixed number of places: it doesn't look, and ends or misbehaves without one.
/// Where the pointer to each is, the size of a thing in it, and the bits of a place's number, which one
/// less than all of ends the list of free places. From FasterMP (drawable_health.rs, script_tracker.rs,
/// GPL-3.0-or-later).
struct Pool(usize, u32, u32);
const SCRIPT_THINGS: Pool = Pool(0x7BC_4FD8, 120, 0x1_FFFF);
const MOVEMENTS: Pool = Pool(0xA9E_8AD0, 1536, 0xFF_FFFF);
const DRAWABLES: Pool = Pool(0x8FE_0848, 1792, 0x1_FFFF);

#[track_caller]
fn places_left(p: &Pool, w: [u32; 13]) -> Option<u32> {
    let (room, used, first, end) = (w[3], w[4], w[8], p.2 - 1);
    let sound = w[2] == p.1 && w[12] == p.2 && room != 0 && room <= end && used <= room && (first < room || first == end);
    sound.then(|| if first == end { 0 } else { room - used })
}
#[track_caller]
fn left_in(p: &Pool) -> Option<u32> {
    places_left(p, read(pointer(base()? + p.0)?)?)
}

#[track_caller]
pub fn script_room() -> bool {
    left_in(&SCRIPT_THINGS).is_none_or(|n| n >= 48)
}
#[track_caller]
pub fn script_places() -> Option<u32> {
    left_in(&SCRIPT_THINGS)
}
#[track_caller]
pub fn movements_left() -> Option<u32> {
    left_in(&MOVEMENTS)
}
#[track_caller]
pub fn drawables_left() -> Option<u32> {
    left_in(&DRAWABLES)
}

#[track_caller]
pub fn pools_line() -> String {
    let n = |v: Option<u32>| v.map_or("?".into(), |n| n.to_string());
    format!("room left: script things {}  movements {}  drawables {}", n(left_in(&SCRIPT_THINGS)), n(movements_left()), n(drawables_left()))
}

#[track_caller]
pub fn line() -> String {
    unfinished().map_or("unknown".into(), |l| format!("objects {} people {} vehicles {}  locks {:x} {:x} {:x}", l[0].0, l[1].0, l[2].0, l[0].1, l[1].1, l[2].1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_vodka_changed_for_the_threads_reads_as_the_file_has_it() {
        let file = [0x48, 0x8B, 0x19, 0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0, 0, 0, 0x48, 0x89, 0xCE];
        let lines = [0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0, 0, 0, 0x48, 0x8D, 0x80, 0x70, 0, 0, 0, 0xC3];
        let r9 = [0x65, 0x4C, 0x8B, 0x0C, 0x25, 0x58, 0, 0, 0, 0x4D, 0x8D, 0x89, 0x70, 0, 0, 0, 0xC3];
        for (lines, file) in [(lines, file), (r9, std::array::from_fn(|i| if (3..12).contains(&i) { r9[i - 3] } else { file[i] }))] {
            let mut all = lines.to_vec();
            all.resize(32, 0xCC);
            all.extend(file);
            let at = all.as_ptr() as usize;
            assert_eq!((code(at + 32, 15).unwrap(), thread_place(at + 35)), (file.to_vec(), Some(0)), "as the file has it");
            all[35..40].copy_from_slice(&[0xE8, 0xD8, 0xFF, 0xFF, 0xFF]);
            all[40..44].copy_from_slice(&[0x0F, 0x1F, 0x40, 0]);
            assert_eq!((code(at + 32, 15).unwrap(), thread_place(at + 35)), (file.to_vec(), Some(0x70)), "as VODKA has it");
            assert_ne!(bytes(at + 32, 15).unwrap(), file);
            all[16] = 0xC2;
            assert_ne!(code(at + 32, 15).unwrap(), file);
            assert_eq!(thread_place(at + 35), None);
        }
    }

    #[test]
    fn who_hurt_it_is_read_from_a_sound_list_only() {
        let list = |n: u32| {
            let mut b = vec![0u8; HURT_COUNT + 4];
            for (i, who) in [0x1000u64, 0, 0x3000].into_iter().enumerate() {
                b[i * HURT_ONE + 8..][..8].copy_from_slice(&who.to_le_bytes());
            }
            b[HURT_COUNT..].copy_from_slice(&n.to_le_bytes());
            b
        };
        assert_eq!(culprits(&list(0)), Some(vec![]));
        assert_eq!(culprits(&list(1)), Some(vec![0x1000]));
        assert_eq!(culprits(&list(3)), Some(vec![0x1000, 0x3000]));
        assert!(culprits(&list(10)).is_some() && culprits(&list(11)).is_none() && culprits(&list(u32::MAX)).is_none());
        assert!(culprits(&list(1)[..HURT_COUNT + 3]).is_none() && culprits(&[]).is_none());
    }

    #[test]
    fn names_are_found_among_bytes() {
        assert_eq!(printable(b"\0\x01ab\0main_story\0\xff"), "main_story");
        assert_eq!(printable(b"\0abc\0"), "");
    }

    #[test]
    fn places_left_are_told_only_from_a_sound_pool() {
        let head = |size, room, used, first, bits| {
            let mut w = [0; 13];
            (w[2], w[3], w[4], w[8], w[12]) = (size, room, used, first, bits);
            w
        };
        let left = |w| places_left(&DRAWABLES, w);
        assert_eq!(left(head(1792, 200, 150, 3, 0x1_FFFF)), Some(50));
        assert_eq!((left(head(1792, 200, 200, 0x1_FFFE, 0x1_FFFF)), left(head(1792, 200, 199, 0x1_FFFE, 0x1_FFFF))), (Some(0), Some(0)));
        for bad in [head(1536, 200, 1, 3, 0x1_FFFF), head(1792, 0, 0, 0, 0x1_FFFF), head(1792, 200, 201, 3, 0x1_FFFF), head(1792, 200, 1, 200, 0x1_FFFF), head(1792, 200, 1, 3, 0)] {
            assert_eq!(left(bad), None);
        }
    }

    #[test]
    fn the_first_byte_of_a_row_is_no_part() {
        let bytes = [30, 3, 4, 5, 6, 7, 1, 30, 30, 30, 30, 30, 9, 9, 9, 9];
        let rows = std::array::from_fn(|i| u32::from_le_bytes(std::array::from_fn(|n| bytes[i * 4 + n])));
        assert_eq!(parts(rows).collect::<Vec<_>>(), [3, 4, 5, 6, 7]);
    }
}
