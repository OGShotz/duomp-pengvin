//! Parts that come off a car wait in a list. The game takes them out of it when it makes the car's parts anew, on any of
//! its threads, and looks at each without asking whether it is one: a host's game ended there while a friend's car got
//! its paint and parts (title+3D430D4, 26 December 2026). Every part lies in the game's one book of them, within
//! 4 GB of where that begins. What lies elsewhere is passed over now.
//!
//! And while we give a car its parts, the game's threads wait before they make that car's parts anew (title+12A9930):
//! nothing there is locked, so they would work on the lists we are writing. Other cars go on.
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};

use super::{Code, Site, jump};

const NO_PART: usize = 153;
const ANEW: usize = 154;
/// Whose parts are being given, then by which thread.
const GIVEN: usize = 0x760;
const _: () = assert!(GIVEN + 16 <= super::KEEP);
/// Some 30 ms. All parts of a car take a few.
const TICKS: u32 = 100_000_000;

/// The pushes a function begins with, and mov eax, 1098h
const ANEW_IS: [u8; 17] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0xB8, 0x98, 0x10, 0, 0];

/// rcx is the car's parts; rdx and r8 are given too.
fn anew(data: usize, back: usize) -> Vec<u8> {
    const NOW: [u8; 9] = [0x0F, 0x31, 0x48, 0xC1, 0xE2, 0x20, 0x48, 0x09, 0xD0]; // rdtsc; shl rdx, 20h; or rax, rdx
    let mut c = Code(Vec::new());
    c.put(&[0x49, 0xBA]).put(&(data + GIVEN).to_le_bytes()).put(&[0x49, 0x39, 0x0A]); // mov r10, given; cmp [r10], rcx
    let other = c.hop(0x75);
    c.put(&[0x65, 0x8B, 0x04, 0x25, 0x48, 0, 0, 0, 0x41, 0x39, 0x42, 8]); // mov eax, gs:[48h]; cmp [r10+8], eax: it would wait for itself
    let own = c.hop(0x74);
    c.count(data, ANEW);
    c.put(&[0x49, 0x89, 0xD3]).put(&NOW).put(&[0x4C, 0x8D, 0x88]).put(&TICKS.to_le_bytes()); // mov r11, rdx; lea r9, [rax+TICKS]
    let still = c.0.len();
    c.put(&[0xF3, 0x90, 0x49, 0x39, 0x0A]); // pause; cmp [r10], rcx
    let done = c.hop(0x75);
    c.put(&NOW).put(&[0x4C, 0x39, 0xC8]); // cmp rax, r9
    let by = still as i64 - (c.0.len() as i64 + 2);
    c.put(&[0x72, by as i8 as u8]); // jb still
    c.land(done);
    c.put(&[0x4C, 0x89, 0xDA]); // mov rdx, r11
    c.land(other);
    c.land(own);
    c.put(&ANEW_IS).put(&jump(back));
    c.0
}

fn given(data: usize) -> (&'static AtomicU64, &'static AtomicU32) {
    // SAFETY: our own page, there for as long as the game runs; both lie where such numbers may.
    unsafe { (&*((data + GIVEN) as *const AtomicU64), &*((data + GIVEN + 8) as *const AtomicU32)) }
}
fn hold_in(data: usize, parts: usize) {
    let (whose, by) = given(data);
    // SAFETY: a plain question.
    by.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, SeqCst);
    whose.store(parts as u64, SeqCst);
}
/// The game's threads wait with this car's parts from now on, until 0 is given.
pub fn hold(parts: usize) {
    let data = super::DATA.load(SeqCst);
    if data != 0 {
        hold_in(data, parts);
    }
}

/// mov r13, [r12]; mov eax, [rsi+2ACh]; test rax, rax; je (none stay on)
const TAKEN_IS: [u8; 19] = [0x4D, 0x8B, 0x2C, 0x24, 0x8B, 0x86, 0xAC, 2, 0, 0, 0x48, 0x85, 0xC0, 0x0F, 0x84, 0x25, 2, 0, 0];

/// r12 is the place in the list, r14 the last one. `book` holds the address of the book.
fn taken(data: usize, book: usize, again: usize, back: usize, none: usize, end: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&TAKEN_IS[..4]);
    c.put(&[0x48, 0xB9]).put(&book.to_le_bytes()).put(&[0x48, 0x8B, 0x09]); // mov rcx, book; mov rcx, [rcx]
    c.put(&[0x4C, 0x89, 0xEA, 0x48, 0x29, 0xCA, 0x48, 0xC1, 0xEA, 32]); // mov rdx, r13; sub rdx, rcx; shr rdx, 32
    let no_part = c.hop(0x75);
    c.put(&TAKEN_IS[4..13]);
    let nothing = c.hop(0x74);
    c.put(&jump(back));
    c.land(nothing);
    c.put(&jump(none));
    c.land(no_part);
    c.count(data, NO_PART);
    c.put(&[0x4D, 0x39, 0xF4, 0x4D, 0x8D, 0x64, 0x24, 8]); // cmp r12, r14; lea r12, [r12+8]
    let last = c.hop(0x74);
    c.put(&jump(again));
    c.land(last);
    c.put(&jump(end));
    c.0
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let at = b + 0x3D4_30BA;
    let code = taken(data, b + 0xAB8_3EC0, at, b + 0x3D4_30CD, b + 0x3D4_32F2, b + 0x3D4_33EC);
    vec![Site { at, expect: &TAKEN_IS, code, out: Vec::new(), framed: 0 }
        .out(b + 0x3D4_30CD, &[0x48, 0x8B, 0xAE, 0xB0, 2, 0, 0, 0x41, 0x8B, 0x5D, 0x20])
        .out(b + 0x3D4_32F2, &[0x48, 0x8B, 0x4E, 8])
        .out(b + 0x3D4_33EC, &[0x48, 0x8B, 0xBE, 0x90, 2, 0, 0]),
        Site { at: b + 0x12A_9930, expect: &ANEW_IS, code: anew(data, b + 0x12A_9941), out: Vec::new(), framed: 0 }
        .out(b + 0x12A_9941, &[0xE8, 0xFA, 0xD7, 0x39, 4, 0x48, 0x29, 0xC4])]
}

#[cfg(test)]
mod tests {
    use super::super::more::tests::{FLAGS, RCX, RDX, RSI, Rig, WAY, alike, at, mark};
    use super::super::tests::{as_a_thread_of_the_game, counted, made, thing};
    use super::super::{COUNTS, NAMES};
    use super::*;
    const R12: usize = 12;
    const R13: usize = 13;
    const R14: usize = 14;

    #[test]
    fn a_part_is_taken_off_as_before_and_what_is_none_is_passed_over() {
        let rig = Rig::new();
        let begin = 0x1_2345_0000u64;
        let book = [begin];
        let (code, data) = made(|d| taken(d, at(&book) as usize, rig.way(4), rig.way(1), rig.way(2), rig.way(3)));
        let mut passed = 0;
        for stay in [0u64, 7] {
            let car = thing(&[(0x2A8, stay << 32)]);
            for part in [begin + 0x40, begin + 0xFFFF_FFF8, 0, 8, begin - 8, begin + (1 << 32), 1 << 47, u64::MAX] {
                let list = [part, 0x55];
                for last in [0, 8] {
                    let good = part >= begin && part - begin < 1 << 32;
                    let r = rig.run(code, &[(RSI, at(&car)), (R12, at(&list)), (R14, at(&list) + last)]);
                    let way = if !good { if last == 0 { 3 } else { 4 } } else if stay == 0 { 2 } else { 1 };
                    passed += u32::from(!good);
                    assert_eq!((r[WAY], r[R13], r[R12], counted(data, NO_PART)), (way, part, at(&list) + if good { 0 } else { 8 }, passed), "{part:X} {last}");
                    if good {
                        assert_eq!(r[0], stay);
                        // As the game's own code leaves it, but for two registers it fills anew before it reads them.
                        const OWN: [u8; 13] = [0x4D, 0x8B, 0x2C, 0x24, 0x8B, 0x86, 0xAC, 2, 0, 0, 0x48, 0x85, 0xC0];
                        let own = rig.run(rig.games(&OWN), &[(RSI, at(&car)), (R12, at(&list)), (R14, at(&list) + last)]);
                        alike(&r, &own, &[RCX, RDX, FLAGS, WAY]);
                    } else {
                        assert_eq!((r[0], r[RSI]), (mark(0), at(&car)));
                    }
                }
            }
        }
    }

    #[test]
    fn the_games_threads_wait_for_the_car_that_is_given_its_parts() {
        use std::time::{Duration, Instant};
        const OUT: [u8; 13] = [0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3];
        // What it was given, once it goes on: lea rax, [rdx+r8]; add rax, rcx
        let rest = made(|_| [&[0x4A, 0x8D, 0x04, 0x02, 0x48, 0x01, 0xC8][..], &OUT].concat()).0;
        let (code, data) = made(|d| anew(d, rest));
        // SAFETY: the code just made, called as it is written.
        let ask = unsafe { std::mem::transmute::<usize, extern "win64" fn(u64, u64, u64) -> u64>(code) };
        let sum = |car| ask(car, 20, 3);
        assert_eq!((sum(0x5000), counted(data, ANEW)), (0x5017, 0));
        std::thread::scope(|s| {
            hold_in(data, 0x5000);
            assert_eq!((sum(0x5000), counted(data, ANEW)), (0x5017, 0), "not for itself");
            let other = s.spawn(move || { as_a_thread_of_the_game(); ask(0x6000, 20, 3) });
            assert_eq!((other.join().unwrap(), counted(data, ANEW)), (0x6017, 0), "nor for another car");
            let began = Instant::now();
            let waits = s.spawn(move || { as_a_thread_of_the_game(); (ask(0x5000, 20, 3), Instant::now()) });
            while counted(data, ANEW) == 0 {
                std::thread::yield_now();
            }
            let seen = Instant::now();
            while seen.elapsed() < Duration::from_micros(300) {
                std::hint::spin_loop();
            }
            let let_go = Instant::now();
            hold_in(data, 0);
            let (sum, went) = waits.join().unwrap();
            assert_eq!(sum, 0x5017);
            // On a busy machine this thread may stand still for longer than the other one waits.
            assert!(went > let_go || went - began > Duration::from_millis(15), "it waited {:?} only", went - began);
            // Never for good.
            hold_in(data, 0x5000);
            assert_eq!(s.spawn(move || { as_a_thread_of_the_game(); ask(0x5000, 20, 3) }).join().unwrap(), 0x5017);
            hold_in(data, 0);
        });
        assert_eq!(counted(data, ANEW), 2);
    }

    #[test]
    fn the_place_is_in_the_order_of_its_name() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        assert_eq!((all.len(), all[NO_PART].at, NAMES[NO_PART]), (NAMES.len(), 0x1_43D4_30BA, "no part to take off"));
        let own = [&[0xF0, 0xFF, 0x81][..], &((COUNTS + NO_PART * 4) as u32).to_le_bytes()].concat();
        assert_eq!((all[ANEW].at, NAMES[ANEW]), (0x1_412A_9930, "car parts made anew"));
        assert!(all[NO_PART].code.windows(7).any(|w| *w == own[..]));
    }
}
