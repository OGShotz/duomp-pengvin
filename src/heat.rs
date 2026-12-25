//! The search the police keep up once the stars are gone: the red stars that stay on screen for up to a
//! minute. No function of the game ends it. It lives in police records in the game's memory; with the level
//! of every one at 0 the game says "Heat cleared" and they go at once.
//!
//! What a record looks like, and that this ends it: Gamen0ut and Kerosene (src/heat.cpp, src/heat_scan.h,
//! research/heat/NOTES.md, MIT). They have no fixed place, so they are looked for on a thread of its own,
//! which only reads. The game's own thread looks at each again right before it changes it.
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery};
use windows_sys::Win32::System::ProcessStatus::{K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

use crate::{game, world};

const LEVELS: [u32; 6] = [0xDCE6_E966, 0xB846_A9F9, 0x7989_9614, 0x622E_EB4E, 0x5D81_EFFB, 0x9326_A70C];
const TAG: u32 = 0x6B14_18B5;
const COUNTS_AT: usize = 0xC0;
const LEVEL_AT: usize = 0xD0;
const RECORD: usize = 0xD8;
#[cfg(not(target_os = "linux"))]
const LIMIT: usize = 8 << 30;
/// Linux: the game's memory is anywhere a program can have some.
#[cfg(target_os = "linux")]
const LIMIT: usize = 1 << 47;
const PAGE: usize = 0x1000;
const PAGES: usize = 256;
const MOST: usize = 32;

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn level(b: &[u8]) -> Option<usize> {
    if b.len() < RECORD || word(b, LEVEL_AT + 4) != TAG {
        return None;
    }
    let (first, second, all, of) = (word(b, 0), word(b, 4), word(b, COUNTS_AT), word(b, COUNTS_AT + 4));
    let fits = (1..=255).contains(&first) && second == 1 && (1..=255).contains(&all) && (1..=all).contains(&of);
    LEVELS.iter().position(|l| *l == word(b, LEVEL_AT)).filter(|_| fits).map(|n| n + 1)
}

fn levels_in(b: &[u8]) -> impl Iterator<Item = usize> + '_ {
    b.chunks_exact(8).enumerate().filter(|(_, c)| word(c, 4) == TAG && LEVELS.contains(&word(c, 0))).map(|(i, _)| i * 8)
}

fn region(at: usize) -> Option<MEMORY_BASIC_INFORMATION> {
    // SAFETY: all zero is a value of it, and the call only fills it: it reads nothing at `at`.
    unsafe {
        let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        (VirtualQuery(at as _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) != 0).then_some(m)
    }
}

fn present(at: usize, pages: usize) -> [bool; PAGES] {
    // SAFETY: all zero is a value of it.
    let mut w: [PSAPI_WORKING_SET_EX_INFORMATION; PAGES] = unsafe { std::mem::zeroed() };
    w.iter_mut().enumerate().for_each(|(i, w)| w.VirtualAddress = (at + i * PAGE) as _);
    let size = (pages * size_of::<PSAPI_WORKING_SET_EX_INFORMATION>()) as u32;
    // SAFETY: that many of them are ours; the pages themselves aren't touched.
    let ok = unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), w.as_mut_ptr().cast(), size) } != 0;
    // SAFETY: a plain number either way; its lowest bit says whether the page is there.
    std::array::from_fn(|i| ok && i < pages && unsafe { w[i].VirtualAttributes.Flags } & 1 != 0)
}

fn find(from: usize, to: usize, found: &mut Vec<usize>) {
    let mut at = from;
    while at < to && found.len() < MOST {
        let Some(m) = region(at) else { return };
        let end = (m.BaseAddress as usize).saturating_add(m.RegionSize);
        if end <= at {
            return;
        }
        if m.State == MEM_COMMIT && m.Type == MEM_PRIVATE && m.Protect == PAGE_READWRITE {
            let mut p = at;
            while p < end.min(to) {
                let pages = ((end.min(to) - p) / PAGE).clamp(1, PAGES);
                let there = present(p, pages);
                let mut i = 0;
                while i < pages {
                    let n = there[i..pages].iter().take_while(|t| **t).count();
                    if n > 0 {
                        look(p + i * PAGE, n * PAGE, found);
                    }
                    i += n + 1;
                }
                p += pages * PAGE;
            }
        }
        at = end;
    }
}

/// What was read is our own copy in the same memory that is searched: it is passed over, and wiped before it is given
/// back, or a later search finds it, takes it for one of the game's and looks no further than there.
fn look(at: usize, n: usize, found: &mut Vec<usize>) {
    let Some(mut b) = world::bytes(at, n) else { return };
    let ours = b.as_ptr() as usize..b.as_ptr() as usize + b.len();
    for o in levels_in(&b) {
        let Some(r) = (at + o).checked_sub(LEVEL_AT) else { continue };
        if found.len() < MOST && !found.contains(&r) && !(r < ours.end && r + RECORD > ours.start) && level_at(r).is_some() {
            found.push(r);
        }
    }
    wipe(&mut b);
}

fn wipe(b: &mut [u8]) {
    b.fill(0);
    std::hint::black_box(b); // or it is left out: nobody reads it any more
}

fn level_at(r: usize) -> Option<usize> {
    let mut b = world::bytes(r, RECORD)?;
    let l = level(&b);
    wipe(&mut b);
    l
}

fn end(r: usize) -> Option<usize> {
    let was = level_at(r)?;
    if crate::wine::on() {
        return crate::wine::write(r + LEVEL_AT, &[0; 4]).then_some(was);
    }
    let (zero, mut put) = (0u32, 0);
    // SAFETY: goes through the system, so memory that is gone fails the call instead of the game.
    let ok = unsafe { WriteProcessMemory(GetCurrentProcess() as HANDLE, (r + LEVEL_AT) as _, (&raw const zero).cast(), 4, &mut put) };
    (ok != 0 && put == 4).then_some(was)
}

const TRIES: u8 = 4;
const AGAIN_MS: f64 = 1200.0;
const WATCH_MS: f64 = 8000.0;

#[cfg(feature = "dev")]
pub static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Default)]
pub struct Heat {
    due: Option<f64>,
    left: u8,
    began: f64,
    looking: Option<Receiver<Vec<usize>>>,
    near: Vec<(usize, usize)>,
    known: Vec<usize>,
    ended: u32,
}

impl Heat {
    pub fn clear(&mut self, now: f64) {
        (self.due, self.left, self.began) = (Some(now + 200.0), TRIES, now);
    }

    pub fn run(&mut self, now: f64, stars: u8) {
        #[cfg(feature = "dev")]
        if ASKED.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.clear(now);
        }
        if stars > 0 {
            (self.due, self.left) = (None, 0);
        }
        // The records found before are ended at once, also while a new search still runs: that one can take seconds.
        if stars == 0 && self.began > 0.0 && now - self.began < WATCH_MS {
            self.known.iter().filter_map(|r| end(*r)).for_each(|l| {
                self.ended += 1;
                game::note(&format!("heat: a known record ended, level {l}, {:.1} s after the stars", (now - self.began) / 1000.0));
            });
        }
        let got = match self.looking.as_ref().map(Receiver::try_recv) {
            Some(Ok(all)) => Some(all),
            Some(Err(TryRecvError::Empty)) => return,
            Some(Err(TryRecvError::Disconnected)) => {
                self.looking = None;
                None
            }
            None => None,
        };
        if let Some(all) = got {
            let levels: Vec<usize> = if stars == 0 { all.iter().filter_map(|r| end(*r)).collect() } else { Vec::new() };
            game::note(&format!("heat: {} record(s) found, ended levels {levels:?}, {} ended so far, {:.1} s after the stars", all.len(), self.ended, (now - self.began) / 1000.0));
            if !all.is_empty() {
                self.near = all.iter().filter_map(|r| region(*r)).map(|m| (m.BaseAddress as usize, m.BaseAddress as usize + m.RegionSize)).collect();
                self.near.dedup();
                self.known = all;
            }
            self.ended += levels.len() as u32;
            self.left = if levels.is_empty() { self.left } else { self.left.min(1) };
            self.due = (self.left > 0 && stars == 0).then_some(now + AGAIN_MS);
        }
        if self.looking.is_none() && self.due.is_some_and(|d| now >= d) {
            (self.due, self.left) = (None, self.left.saturating_sub(1));
            self.looking = self.start();
        }
    }

    fn start(&self) -> Option<Receiver<Vec<usize>>> {
        world::base()?;
        let ((tell, hear), near) = (channel(), self.near.clone());
        let work = move || {
            // SAFETY: this thread's own standing: the game's come first.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            let mut found = Vec::new();
            near.iter().for_each(|n| find(n.0, n.1, &mut found));
            if found.is_empty() {
                find(0x1_0000, LIMIT, &mut found);
            }
            let _ = tell.send(found);
        };
        std::thread::Builder::new().name("duomp-heat".into()).spawn(work).ok()?;
        Some(hear)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(l: u32) -> Vec<u8> {
        let mut b = vec![0u8; RECORD];
        for (at, w) in [(0, 1), (4, 1), (COUNTS_AT, 6), (COUNTS_AT + 4, 5), (LEVEL_AT, l), (LEVEL_AT + 4, TAG)] {
            b[at..at + 4].copy_from_slice(&u32::to_le_bytes(w));
        }
        b
    }

    #[test]
    fn only_a_whole_record_is_one() {
        for (i, l) in LEVELS.iter().enumerate() {
            assert_eq!(level(&record(*l)), Some(i + 1));
        }
        assert!(level(&record(0)).is_none() && level(&record(LEVELS[0])[..RECORD - 1]).is_none() && level(&[]).is_none());
        for at in [0, 4, COUNTS_AT, COUNTS_AT + 4, LEVEL_AT, LEVEL_AT + 4] {
            let mut b = record(LEVELS[2]);
            b[at..at + 4].fill(0xFF);
            assert!(level(&b).is_none(), "{at:X}");
        }
    }

    #[test]
    fn one_in_memory_is_found_and_ended_and_nothing_near_it_changes() {
        let mut m = vec![0u64; 4096];
        let bytes = |m: &mut Vec<u64>| m.as_mut_ptr() as usize;
        let base = bytes(&mut m);
        let mut broken = record(LEVELS[1]);
        broken[4] = 9;
        for (at, r) in [(64usize, record(LEVELS[1])), (1024, broken)] {
            for (i, c) in r.chunks_exact(8).enumerate() {
                m[at + i] = u64::from_le_bytes(c.try_into().unwrap());
            }
        }
        let before = m.clone();
        let mut found = Vec::new();
        look(base, m.len() * 8, &mut found);
        assert_eq!(found, [base + 64 * 8]);
        assert_eq!((end(found[0]), end(found[0]), end(base + 1024 * 8)), (Some(2), None, None));
        let m = std::hint::black_box(m);
        let changed: Vec<usize> = (0..m.len()).filter(|i| m[*i] != before[*i]).collect();
        assert_eq!(changed, [64 + LEVEL_AT / 8]);
        assert!(end(8).is_none());
    }

    #[test]
    fn a_search_never_takes_its_own_copies_for_records() {
        // The copy is made in memory that was read before, and looked through as part of what comes after it.
        let mut m = vec![0u64; 1 << 17];
        for (i, c) in record(LEVELS[3]).chunks_exact(8).enumerate() {
            m[4096 + i] = u64::from_le_bytes(c.try_into().unwrap());
        }
        let m = std::hint::black_box(m);
        let r = &raw const m[4096] as usize;
        for _ in 0..20 {
            let mut found = Vec::new();
            look(m.as_ptr() as usize, m.len() * 8, &mut found);
            assert_eq!(found, [r]);
            assert_eq!(level_at(r), Some(4));
        }
        let mut b = record(LEVELS[3]);
        wipe(&mut b);
        assert!(b.iter().all(|b| *b == 0));
    }

    #[test]
    fn the_search_goes_through_memory_as_the_system_lists_it() {
        let mut m = vec![0u64; 1 << 18];
        let at = 100_000;
        for (i, c) in record(LEVELS[5]).chunks_exact(8).enumerate() {
            m[at + i] = u64::from_le_bytes(c.try_into().unwrap());
        }
        let m = std::hint::black_box(m);
        let r = &raw const m[at] as usize;
        let mut found = Vec::new();
        let g = region(r).unwrap();
        find(g.BaseAddress as usize, g.BaseAddress as usize + g.RegionSize, &mut found);
        assert!(found.contains(&r), "{found:X?} {r:X}");
    }
}
