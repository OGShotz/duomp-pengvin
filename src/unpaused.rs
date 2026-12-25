//! The world goes on behind the pause menu and the map while friends are in the game: their traffic and
//! people are this game's, and would stand still for them too.
//!
//! The game's clock stops while anyone holds a pause token: a small thing made by one function
//! (+0x22269B0) and given back to another (+0x59A31D0). The menu keeps its token at +0xB8 of itself, the
//! map at +0x20 of what it hangs on, and each asks only while it holds none: once as it opens, the menu
//! again as it comes back from a page over it. Here those two are given none, now and then. Read in this
//! build's own file on 2026-12-22: both look whether they have a token before giving it back, and the
//! function that takes it back does nothing for none. So:
//! - A token taken before friends came stays theirs until they close, and goes back as always.
//! - A menu that opened without one stays without until it is closed, whatever begins meanwhile: the chat
//!   says so at once when the player is alone then, or a mission or a scene may have begun.
//! - The map's place in the code is that of every page of its kind; only the map itself gets none.
//!
//! The places and the idea are from FasterMP (live_pause.rs and map_visibility.rs, #153 and #170,
//! https://github.com/traidy2222/FasterMP, GPL-3.0-or-later). It does so outside the story only. This mod
//! is played in the story, so what is free roam is told here from the scripts that run (missions.rs), the two
//! bytes the story sets for a mission, and the camera; in doubt the game stops as it always did. Being hurt is as ever: nobody
//! is made safe by opening a menu, but the chat says so the first time.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::chat::Press;
use crate::menu::F6;
use crate::world::{base, bytes, read};

const TOKEN: usize = 0x222_69B0;
const TOKEN_IS: [u8; 16] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x89, 0xCB, 0x48, 0x8D, 0x0D, 0xC0, 0xF8, 0x21, 0x05];
const LOCK: usize = 0x744_6280;
const MENU: usize = 0x235_6A59;
const MAP: usize = 0x5EA_9AC0;
const MAP_PAGE: u32 = 0x8646_B488;
const MENU_PAGE: u32 = 0x01C4_6AD2;
const MISSION: usize = 0x98F_84A8;
const ACTIVITY: usize = 0x9E4_0E38;
const PAGES: usize = 0x999_ABD8;
const HELD: usize = 0x744_62F0;
const PAGE_OF: usize = 0x4DF_8430;

const EXPECTED: &[(usize, &[u8])] = &[
    (0x235_6A40, &[
        0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x83, 0xB9, 0xB8, 0, 0, 0, 0, 0x75, 0x11, 0x48, 0x89, 0xCE, 0xB1, 1, 0xE8, 0x57, 0xFF, 0xEC, 0xFF, 0x48, 0x89, 0x86, 0xB8, 0, 0, 0,
    ]),
    (0x235_6EFB, &[0x48, 0x83, 0xBE, 0xB8, 0, 0, 0, 0, 0x74, 0x8E, 0x48, 0x8D, 0x8E, 0xB8, 0, 0, 0, 0xE8, 0xBF, 0xC2, 0x64, 0x03]),
    (0x5EA_9AAF, &[0x48, 0x83, 0x78, 0x20, 0, 0x75, 0xD5, 0x48, 0x89, 0xCE, 0xB1, 1, 0xE8, 0xF0, 0xCE, 0x37, 0xFC, 0x48, 0x8B, 0x4E, 8, 0x48, 0x89, 0x41, 0x20]),
    (0x22F_D570, &[0x48, 0x83, 0x79, 0x20, 0, 0x75, 1, 0xC3, 0x48, 0x83, 0xC1, 0x20, 0xE9, 0x4F, 0x5C, 0x6A, 0x03]),
    (0x59A_3210, &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x85, 0xC9, 0x74, 0x3E]),
    (0x222_6531, &[0x4C, 0x8D, 0x15, 0xB8, 0xFD, 0x21, 0x05]),
    (0x222_6555, &[0x48, 0x8D, 0x5F, 0xFF, 0xF3, 0x48, 0x0F, 0xB8, 0xDB, 0x48, 0x85, 0xFF, 0x41, 0x0F, 0x44, 0xD8, 0x41, 0xFF, 0x04, 0x9A]),
    (0x22F_D51A, &[0x0F, 0xB7, 0x56, 0x28, 0x44, 0x8B, 0x47, 0x18, 0x48, 0x8B, 0x4E, 0x20]),
    (0x3EB_0740, &[0x8A, 0x05, 0x62, 0x7D, 0xA4, 0x05, 0xC3]),
    (0x3E9_5DE0, &[0x38, 0x0D, 0x52, 0xB0, 0xFA, 0x05, 0x74, 6, 0x88, 0x0D, 0x4A, 0xB0, 0xFA, 0x05, 0xC3]),
    (0x4EC_8B50, &[0x48, 0x8B, 0x05, 0x81, 0x20, 0xAD, 0x04, 0xC3]),
    (0x4EC_8A8E, &[0x0F, 0xB7, 0x50, 0x28, 0x48, 0x8B, 0x48, 0x20, 0x41, 0xB8, 0x88, 0xB4, 0x46, 0x86]),
    (0x49F_DB82, &[0x0F, 0xB7, 0x50, 0x28, 0x48, 0x8B, 0x48, 0x20, 0x41, 0xB8, 0xD2, 0x6A, 0xC4, 1]),
    (PAGE_OF, &[0x48, 0x8D, 0x41, 0x18, 0xC3]),
    (0x555_BE07, &[0x48, 0x83, 0xC1, 0x18, 0x0F, 0xB6, 0x49, 0x22]),
    (0x522_9600, &[0x80, 0xF9, 2, 0x0F, 0x94, 0xC0, 0xC3]),
];

const YES: u8 = 0;
const UNTIL: u8 = 4;
const REFUSED: u8 = 8;
const GIVEN: u8 = 12;
#[cfg(not(target_os = "linux"))]
const TICKS: u32 = 0x7FFE_0320;
#[cfg(not(target_os = "linux"))]
const TICK_IS: u32 = 0x7FFE_0004;
/// Linux: that page of Windows isn't there. A thread of ours writes the time beside the rest instead, so a yes of a
/// Duomp that stopped runs out here too.
#[cfg(target_os = "linux")]
const CLOCK: u8 = 16;
const GOOD_MS: u64 = 1000;
const PAGE: usize = 0x1000;
const LOOK_MS: f64 = 500.0;
const AFTER_MS: f64 = 250.0;
const SETTLES_MS: f64 = 1000.0;
const OPENS_MS: f64 = 5000.0;

pub const TOLD: &str = "The game goes on while you are in the menu or on the map, for your friends too: you can still be hurt there";

pub const ALONE: &str = "Nobody else is in the game now, but yours still goes on behind the menu or the map: close it, and open it again to pause";
pub const BEGAN: &str = "A mission or a scene may have begun, and it goes on behind the menu or the map: close it";
pub const CHANGED: &str = "Your game still goes on behind the menu or the map: close it, and open it again to pause";

static DATA: AtomicUsize = AtomicUsize::new(0);
static PAGE_UP: AtomicBool = AtomicBool::new(false);

fn stub(data: usize, menu: usize, map: usize, lock: usize, back: usize) -> Vec<u8> {
    let mut c = Vec::new();
    let mut pass = Vec::new();
    fn hop(c: &mut Vec<u8>, op: u8) -> usize {
        c.extend([op, 0]);
        c.len() - 1
    }
    fn land(c: &mut [u8], at: usize) {
        let far = c.len() - (at + 1);
        assert!(far < 0x80);
        c[at] = far as u8;
    }
    c.extend([0x9C, 0x50, 0x52, 0x48, 0xB8]); // pushfq; push rax; push rdx; mov rax, data
    c.extend(data.to_le_bytes());
    c.extend([0x80, 0x78, YES, 0]); // cmp byte [rax+YES], 0
    pass.push(hop(&mut c, 0x74));
    #[cfg(not(target_os = "linux"))]
    {
        c.extend([0x8B, 0x14, 0x25]); // mov edx, [TICKS]
        c.extend(TICKS.to_le_bytes());
    }
    #[cfg(target_os = "linux")]
    c.extend([0x8B, 0x50, CLOCK]); // mov edx, [rax+CLOCK]
    c.extend([0x2B, 0x50, UNTIL]); // sub edx, [rax+UNTIL]
    pass.push(hop(&mut c, 0x79)); // jns: over
    c.extend([0x80, 0xF9, 1]); // cmp cl, 1: the kind that stops the game
    pass.push(hop(&mut c, 0x75));
    c.extend([0x48, 0xBA]); // mov rdx, menu
    c.extend(menu.to_le_bytes());
    c.extend([0x48, 0x39, 0x54, 0x24, 0x18]); // cmp [rsp+18h], rdx: where it goes back to
    let none = hop(&mut c, 0x74);
    c.extend([0x48, 0xBA]); // mov rdx, map
    c.extend(map.to_le_bytes());
    c.extend([0x48, 0x39, 0x54, 0x24, 0x18]);
    pass.push(hop(&mut c, 0x75));
    c.extend([0x81, 0x7E, 0x18]); // cmp dword [rsi+18h], MAP_PAGE: the game itself just read from rsi
    c.extend(MAP_PAGE.to_le_bytes());
    pass.push(hop(&mut c, 0x75));
    land(&mut c, none);
    c.extend([0xF0, 0xFF, 0x40, REFUSED]); // lock inc dword [rax+REFUSED]
    c.extend([0x5A, 0x58, 0x9D, 0xB8, 0, 0, 0, 0, 0xC3]); // pop rdx; pop rax; popfq; mov eax, 0; ret
    pass.into_iter().for_each(|p| land(&mut c, p));
    c.extend([0xF0, 0xFF, 0x40, GIVEN]); // lock inc dword [rax+GIVEN]
    c.extend([0x5A, 0x58, 0x9D]);
    c.extend(&TOKEN_IS[..9]);
    c.extend([0x48, 0xB9]); // mov rcx, lock
    c.extend(lock.to_le_bytes());
    c.extend(crate::patch::jump(back));
    c
}

fn lay(make: impl FnOnce(usize) -> Vec<u8>) -> Option<usize> {
    // SAFETY: new memory of our own, kept for as long as the game runs; nothing runs there yet.
    unsafe {
        let at = VirtualAlloc(std::ptr::null(), 2 * PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
        if at == 0 {
            return None;
        }
        let (code, mut old) = (make(at + PAGE), 0);
        assert!(code.len() <= PAGE);
        std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
        #[cfg(target_os = "linux")]
        run_clock(at + PAGE);
        (VirtualProtect(at as _, PAGE, PAGE_EXECUTE_READ, &mut old) != 0 && FlushInstructionCache(GetCurrentProcess(), at as _, PAGE) != 0).then_some(at)
    }
}

pub fn start(log: &crate::link::Log) {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if ONCE.swap(true, Relaxed) {
        return;
    }
    let put = || {
        let b = base().ok_or("another build of the game")?;
        let is = |(at, want): &(usize, &[u8])| bytes(b + at, want.len()).is_some_and(|now| now == *want);
        if !is(&(TOKEN, &TOKEN_IS)) || !EXPECTED.iter().all(is) {
            return Err("the game's code there isn't as expected");
        }
        let at = lay(|data| stub(data, b + MENU, b + MAP, b + LOCK, b + TOKEN + TOKEN_IS.len())).ok_or("no memory")?;
        crate::patch::hook(b + TOKEN, &TOKEN_IS, at)?;
        DATA.store(at + PAGE, Relaxed);
        Ok(())
    };
    match put() {
        Ok(()) => log("menus: the world goes on behind the menu and the map while friends are here"),
        Err(why) => log(&format!("menus: they stop the game as always: {why}")),
    }
}

#[cfg(target_os = "linux")]
fn ticks() -> u32 {
    static BEGAN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    BEGAN.get_or_init(std::time::Instant::now).elapsed().as_millis() as u32
}

/// Keeps the time in a data page. The thread asks for nothing of the game's and ends with it.
#[cfg(target_os = "linux")]
fn run_clock(data: usize) {
    let write = move || {
        // SAFETY: our own page, kept for as long as the game runs; the code only reads this.
        unsafe { ((data + CLOCK as usize) as *mut u32).write_volatile(ticks()) }
    };
    write();
    let _ = std::thread::Builder::new().name("duomp-clock".into()).spawn(move || loop {
        write();
        std::thread::sleep(std::time::Duration::from_millis(8));
    });
}

#[cfg(target_os = "linux")]
fn good_for() -> u32 {
    GOOD_MS as u32
}

#[cfg(not(target_os = "linux"))]
fn ticks() -> u32 {
    // SAFETY: Windows has this page in every process, readable.
    unsafe { (TICKS as usize as *const u32).read_volatile() }
}

#[cfg(not(target_os = "linux"))]
fn good_for() -> u32 {
    // SAFETY: as above.
    in_ticks(unsafe { (TICK_IS as usize as *const u32).read_volatile() })
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn in_ticks(tick_is: u32) -> u32 {
    if tick_is == 0 { 64 } else { ((GOOD_MS << 24) / u64::from(tick_is)).clamp(1, 1000) as u32 }
}

fn say_yes(data: usize, yes: bool, now: u32) {
    // SAFETY: our own page; the code only reads these two. The time first, so an old one never counts.
    unsafe {
        ((data + UNTIL as usize) as *mut u32).write_volatile(now.wrapping_add(good_for()));
        ((data + YES as usize) as *mut u8).write_volatile(yes.into());
    }
}

pub fn off() {
    let data = DATA.load(Relaxed);
    if data != 0 {
        say_yes(data, false, ticks());
    }
}

fn count(data: usize, which: u8) -> u32 {
    // SAFETY: our own page, counted up by the code.
    unsafe { ((data + which as usize) as *const u32).read_volatile() }
}

pub fn page_up() -> bool {
    PAGE_UP.load(Relaxed)
}

fn busy(mission: Option<String>, bytes: [Option<u8>; 2], loading: bool) -> Option<String> {
    mission.or_else(|| match bytes {
        [Some(0), Some(0)] if loading => Some("a loading screen".into()),
        [Some(0), Some(0)] => None,
        [Some(a), Some(b)] => Some(format!("the story says it is busy ({a} {b})")),
        _ => Some("the story's bytes can't be read".into()),
    })
}

fn ask(name: &'static str) -> Option<bool> {
    crate::game::exists(name).then(|| crate::game::call(name, &[])[0] & 0xFF != 0)
}

fn page(list: &[u32], name: u32) -> Option<usize> {
    let row = list.chunks_exact(4).find(|r| r[0] == name)?;
    Some(row[2] as usize | (row[3] as usize) << 32).filter(|p| *p != 0)
}

fn showing(base: usize) -> Option<u32> {
    let place = |at: usize| read::<2>(at).map(|[lo, hi]| lo as usize | (hi as usize) << 32).filter(|p| *p != 0);
    let root = place(base + PAGES)?;
    let table = place(root.checked_add(0x20)?)?;
    let n = (read::<1>(root.checked_add(0x28)?)?[0] & 0xFFFF) as usize;
    if n == 0 || n > 256 {
        return None;
    }
    let list: Vec<u32> = bytes(table, n * 16)?.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    [MAP_PAGE, MENU_PAGE].into_iter().find(|name| page(&list, *name).is_some_and(|p| {
        let same = place(p).and_then(|first| place(first.checked_add(0x28)?)) == Some(base + PAGE_OF);
        same && p.checked_add(0x18 + 0x22).and_then(|at| bytes(at, 1)).is_some_and(|b| b[0] == 2)
    }))
}

struct Seen {
    shown: Option<u32>,
    refused: u32,
    held: bool,
    friends: bool,
    settled: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Why {
    Alone,
    Busy(String),
    Unsettled,
}

struct Behind {
    since: f64,
    seen: bool,
    told: Option<std::mem::Discriminant<Why>>,
}

struct Page {
    name: u32,
    since: f64,
    camera: bool,
}

pub struct Unpaused {
    looked: f64,
    up: f64,
    was_up: bool,
    page: Option<Page>,
    behind: Option<Behind>,
    why: Option<Why>,
    refused: u32,
    told: bool,
    waiting: Vec<Press>,
}

impl Default for Unpaused {
    fn default() -> Unpaused {
        Unpaused { looked: f64::MIN, up: f64::MIN, was_up: false, page: None, behind: None, why: Some(Why::Unsettled), refused: 0, told: false, waiting: Vec::new() }
    }
}

impl Unpaused {
    pub fn run(&mut self, now: f64, friends: bool, settled: bool) -> Option<&'static str> {
        let (data, base) = (DATA.load(Relaxed), base()?);
        if data == 0 {
            return None;
        }
        let held = read::<1>(base + HELD).is_none_or(|n| n[0] != 0);
        let seen = Seen { shown: showing(base), refused: count(data, REFUSED), held, friends, settled };
        let said = self.step(now, &seen, || {
            let bytes = [MISSION, ACTIVITY].map(|at| bytes(base + at, 1).map(|b| b[0]));
            let loading = ask("GET_IS_LOADING_SCREEN_ACTIVE") != Some(false);
            (busy(crate::missions::why(), bytes, loading), ask("IS_GAMEPLAY_CAM_RENDERING") == Some(true))
        });
        PAGE_UP.store(self.up(now), Relaxed);
        say_yes(data, self.why.is_none(), ticks());
        said
    }

    fn up(&self, now: f64) -> bool {
        now - self.up < AFTER_MS
    }

    fn step(&mut self, now: f64, s: &Seen, look: impl FnOnce() -> (Option<String>, bool)) -> Option<&'static str> {
        if s.shown.is_some() {
            self.up = now;
        }
        let up = self.up(now);
        let was_up = std::mem::replace(&mut self.was_up, up);
        let left = self.page.is_some() && s.shown.is_none() || was_up && !self.was_up;
        match (&self.page, s.shown) {
            (Some(p), Some(name)) if p.name == name => {}
            (_, shown) => self.page = shown.map(|name| Page { name, since: now, camera: false }),
        }
        let first = std::mem::replace(&mut self.refused, s.refused) != s.refused;
        if first {
            self.behind = Some(Behind { since: now, seen: false, told: None });
        }
        self.behind = self.behind.take().filter(|b| !s.held && (s.shown.is_some() || !b.seen && now - b.since < OPENS_MS));
        if let Some(b) = &mut self.behind {
            b.seen |= s.shown.is_some();
        }
        if !s.settled {
            (self.looked, self.why) = (f64::MIN, Some(Why::Unsettled));
        } else if !s.friends && self.behind.is_none() {
            (self.looked, self.why) = (f64::MIN, Some(Why::Alone));
        } else if left || self.looked == f64::MIN || now - self.looked >= LOOK_MS {
            self.looked = now;
            let (story, camera) = look();
            let scene = match &mut self.page {
                Some(p) if now - p.since < SETTLES_MS => false,
                Some(p) => {
                    p.camera |= camera;
                    p.camera && !camera
                }
                None => !camera,
            };
            let story = story.or_else(|| scene.then(|| "a scene, or another camera".into()));
            self.why = story.map(Why::Busy).or((!s.friends).then_some(Why::Alone));
        } else if !s.friends && self.why.is_none() {
            self.why = Some(Why::Alone);
        } else if s.friends && self.why == Some(Why::Alone) {
            self.why = None;
        }
        if let Some(b) = &mut self.behind {
            let kind = self.why.as_ref().map(std::mem::discriminant);
            if std::mem::replace(&mut b.told, kind) != kind && let Some(why) = &self.why {
                return Some(match why {
                    Why::Alone => ALONE,
                    Why::Busy(_) => BEGAN,
                    Why::Unsettled => CHANGED,
                });
            }
        }
        (first && !std::mem::replace(&mut self.told, true)).then_some(TOLD)
    }

    pub fn keys(&mut self, pressed: impl IntoIterator<Item = Press>, open: bool, typing: bool) -> Vec<Press> {
        self.sort_keys(pressed, page_up(), open, typing)
    }

    fn sort_keys(&mut self, pressed: impl IntoIterator<Item = Press>, up: bool, mut open: bool, typing: bool) -> Vec<Press> {
        if !up {
            return self.waiting.drain(..).chain(pressed).collect();
        }
        let mut ours = Vec::new();
        for p in pressed {
            if p.vk == F6 && open {
                open = false;
                ours.push(p);
            } else if p.vk == F6 {
                if self.waiting.pop().is_none() {
                    self.waiting.push(p);
                }
            } else if typing {
                ours.push(p);
            }
        }
        ours
    }

    pub fn line(&self) -> String {
        let data = DATA.load(Relaxed);
        if data == 0 {
            return "menus: stop the game".into();
        }
        let how = match &self.why {
            None => "let it go on".into(),
            Some(Why::Alone) => "stop the game (nobody else is here)".into(),
            Some(Why::Unsettled) => "stop the game (the world isn't there, or changed a moment ago)".into(),
            Some(Why::Busy(what)) => format!("stop the game ({what})"),
        };
        format!("menus: {how}, up {}, went on {} times, tokens given {}", page_up(), self.refused, count(data, GIVEN))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAX: u64 = 0x1111_2222_3333_4444;

    struct Game {
        data: usize,
        calls: [usize; 3],
    }

    fn caller(to: usize) -> (Vec<u8>, usize) {
        let mut c = vec![0x53, 0x56, 0x57, 0x48, 0x89, 0xCB, 0x48, 0x89, 0xD6]; // push rbx; push rsi; push rdi; mov rbx, rcx; mov rsi, rdx
        c.extend([0x4C, 0x89, 0xC1]); // mov rcx, r8: the kind
        c.extend([0xBA, 0xD0, 0xD0, 0, 0]); // mov edx, 0D0D0h
        c.extend([0x41, 0xB8, 0x80, 0x80, 0, 0, 0x41, 0xB9, 0x90, 0x90, 0, 0]); // r8d, r9d
        c.extend([0x41, 0xBA, 0xA0, 0xA0, 0, 0, 0x41, 0xBB, 0xB0, 0xB0, 0, 0]); // r10d, r11d
        c.extend([0x48, 0xB8]); // mov rax, RAX
        c.extend(RAX.to_le_bytes());
        c.extend([0x68, 0xD7, 0x0A, 0, 0, 0x9D]); // push 0AD7h; popfq: CF PF AF ZF SF OF
        c.extend([0xFF, 0x15, 2, 0, 0, 0, 0xEB, 8]); // call [rip+2]; jmp over it
        let back = c.len() - 2;
        c.extend(to.to_le_bytes());
        c.push(0x9C); // pushfq
        for (reg, at) in [([0x48, 0x89, 0x43], 0u8), ([0x48, 0x89, 0x53], 8), ([0x4C, 0x89, 0x43], 16), ([0x4C, 0x89, 0x4B], 24), ([0x4C, 0x89, 0x53], 32), ([0x4C, 0x89, 0x5B], 40), ([0x48, 0x89, 0x4B], 48), ([0x48, 0x89, 0x73], 56)] {
            c.extend(reg); // mov [rbx+at], rax, rdx, r8, r9, r10, r11, rcx, rsi
            c.push(at);
        }
        c.extend([0x58, 0x48, 0x89, 0x43, 64]); // pop rax; mov [rbx+64], rax: the flags
        c.extend([0x5F, 0x5E, 0x5B, 0xC3]);
        (c, back)
    }

    fn game() -> Game {
        let rest = lay(|_| vec![0x48, 0x89, 0x01, 0xB8, 7, 0, 0, 0, 0x48, 0x83, 0xC4, 0x30, 0x5B, 0x5F, 0x5E, 0xC3]).unwrap();
        let mut to_hook = 0;
        let gate = lay(|slot| {
            to_hook = slot;
            [&[0xFF, 0x25][..], &((PAGE - 6) as u32).to_le_bytes()].concat() // jmp [slot]
        })
        .unwrap();
        let mut calls = [(0, 0); 3];
        for one in &mut calls {
            let (code, back) = caller(gate);
            let at = lay(|_| code).unwrap();
            *one = (at, at + back);
        }
        let hook = lay(|data| stub(data, calls[0].1, calls[1].1, rest + PAGE, rest)).unwrap();
        // SAFETY: the data page of `gate`.
        unsafe { (to_hook as *mut usize).write_volatile(hook) };
        Game { data: hook + PAGE, calls: calls.map(|c| c.0) }
    }

    impl Game {
        fn ask(&self, who: usize, page: u32, kind: u64) -> [u64; 9] {
            let mut out = [0u64; 9];
            let mut it = [0u32; 16];
            it[6] = page; // +18h
            // SAFETY: the code made above, called as it is written.
            let f: extern "win64" fn(*mut u64, *const u32, u64) = unsafe { std::mem::transmute(self.calls[who]) };
            f(out.as_mut_ptr(), std::hint::black_box(&it).as_ptr(), kind);
            assert_eq!(out[7], it.as_ptr() as u64, "rsi");
            out
        }
        fn token(&self, who: usize, page: u32, kind: u64) -> bool {
            match self.ask(who, page, kind)[0] {
                7 => true,
                0 => false,
                n => panic!("{n:x}"),
            }
        }
    }

    #[test]
    fn only_the_menu_and_the_map_get_no_token_and_only_while_it_is_allowed() {
        let g = game();
        let all = || [(0, MENU_PAGE), (1, MAP_PAGE), (1, MENU_PAGE), (1, 0), (2, MAP_PAGE)].map(|(who, page)| g.token(who, page, 1));
        assert_eq!(all(), [true; 5], "nobody said yes");
        say_yes(g.data, true, ticks());
        assert_eq!(all(), [false, false, true, true, true]);
        assert_eq!([0, 1].map(|who| g.token(who, MAP_PAGE, 2)), [true; 2], "the other kind is the system's");
        say_yes(g.data, false, ticks());
        assert_eq!(all(), [true; 5]);
        assert_eq!((count(g.data, REFUSED), count(g.data, GIVEN)), (2, 15));
    }

    #[test]
    fn a_yes_runs_out_when_the_mod_stops_coming_round() {
        let g = game();
        say_yes(g.data, true, ticks().wrapping_sub(good_for() + 1));
        assert!(g.token(0, 0, 1));
        say_yes(g.data, true, ticks().wrapping_sub(good_for() * 9 / 10));
        assert!(!g.token(0, 0, 1));
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(g.token(0, 0, 1));
    }

    #[test]
    fn a_yes_is_good_for_a_second_whatever_a_tick_is() {
        assert_eq!([0x0FA0_0000, 1 << 24, 0, 1, u32::MAX].map(in_ticks), [64, 1000, 64, 1000, 3]);
        assert!(crate::wine::on() || good_for() == if cfg!(target_os = "linux") { 1000 } else { 64 });
    }

    #[test]
    fn registers_and_flags_are_kept() {
        let g = game();
        say_yes(g.data, true, ticks());
        const FLAGS: u64 = 0x8D5;
        for (who, refused) in [(0, true), (1, true), (2, false)] {
            let r = g.ask(who, MAP_PAGE, 1);
            assert_eq!(r[1..6], [0xD0D0, 0x8080, 0x9090, 0xA0A0, 0xB0B0], "rdx, r8 to r11");
            if refused {
                assert_eq!((r[0], r[6], r[8] & FLAGS), (0, 1, FLAGS), "rax, rcx, the flags");
            }
        }
    }

    #[test]
    fn the_function_goes_on_as_if_nothing_was_in_front() {
        let g = game();
        let r = g.ask(2, 0, 1);
        // The stand-in wrote the rax it was given to where rcx points: the lock.
        // SAFETY: rcx is the stand-in's own data page.
        assert_eq!((r[0], unsafe { (r[6] as *const u64).read_volatile() }), (7, RAX));
    }

    #[test]
    fn a_mission_a_load_or_any_doubt_is_no_free_roam() {
        let none = [Some(0), Some(0)];
        assert_eq!(busy(None, none, false), None);
        assert_eq!(busy(Some("a mission runs".into()), none, false).as_deref(), Some("a mission runs"));
        for bytes in [[Some(1), Some(0)], [Some(0), Some(1)], [None, Some(0)], [Some(0), None]] {
            assert!(busy(None, bytes, false).is_some());
        }
        assert!(busy(None, none, true).is_some());
        assert!(crate::missions::why().is_some());
    }

    struct Play {
        u: Unpaused,
        now: f64,
        seen: Seen,
        mission: bool,
        camera: bool,
        looks: u32,
    }

    impl Play {
        fn new() -> Play {
            let seen = Seen { shown: None, refused: 0, held: false, friends: true, settled: true };
            let mut p = Play { u: Unpaused::default(), now: 0.0, seen, mission: false, camera: true, looks: 0 };
            assert!(p.run(1000.0).is_empty());
            p
        }
        fn frame(&mut self) -> Option<&'static str> {
            self.now += 50.0;
            let (mission, camera, looks) = (self.mission, self.camera, &mut self.looks);
            self.u.step(self.now, &self.seen, || {
                *looks += 1;
                (mission.then(|| "a mission runs".into()), camera)
            })
        }
        fn run(&mut self, ms: f64) -> Vec<&'static str> {
            (0..(ms / 50.0) as u32).filter_map(|_| self.frame()).collect()
        }
        fn open(&mut self, page: u32) -> Vec<&'static str> {
            match self.u.why {
                None => self.seen.refused += 1,
                Some(_) => self.seen.held = true,
            }
            let mut said = self.run(100.0);
            self.seen.shown = Some(page);
            said.extend(self.run(100.0));
            said
        }
        fn close(&mut self) {
            (self.seen.shown, self.seen.held) = (None, false);
        }
    }

    #[test]
    fn that_one_can_be_hurt_behind_a_page_is_told_once() {
        let mut p = Play::new();
        assert_eq!(p.open(MENU_PAGE), [TOLD]);
        p.close();
        p.run(1000.0);
        assert_eq!((p.open(MAP_PAGE), p.run(5000.0)), (vec![], vec![]));
    }

    #[test]
    fn left_alone_behind_a_page_is_told_every_time() {
        let mut p = Play::new();
        p.u.told = true;
        for _ in 0..3 {
            assert_eq!(p.open(MENU_PAGE), Vec::<&str>::new());
            for _ in 0..2 {
                p.seen.friends = false;
                assert_eq!(p.frame(), Some(ALONE));
                assert_eq!(p.run(5000.0), Vec::<&str>::new());
                p.seen.friends = true;
                assert_eq!((p.run(1000.0), &p.u.why), (vec![], &None));
            }
            p.close();
            p.run(1000.0);
        }
        p.open(MAP_PAGE);
        p.seen.settled = false;
        assert_eq!(p.run(1000.0), [CHANGED]);
    }

    #[test]
    fn nothing_is_told_while_the_game_stands_still_or_no_page_is_up() {
        let mut p = Play::new();
        p.u.told = true;
        p.seen.friends = false;
        p.run(100.0);
        p.open(MENU_PAGE);
        p.mission = true;
        assert_eq!(p.run(3000.0), Vec::<&str>::new());
        p.close();
        (p.seen.friends, p.mission) = (true, false);
        p.run(1000.0);
        p.open(MENU_PAGE);
        p.close();
        p.run(50.0);
        (p.seen.friends, p.mission) = (false, true);
        assert_eq!(p.run(6000.0), Vec::<&str>::new());
    }

    #[test]
    fn a_mission_or_a_scene_that_begins_behind_a_page_is_told() {
        let mut p = Play::new();
        p.u.told = true;
        p.open(MENU_PAGE);
        p.run(2000.0);
        p.mission = true;
        assert_eq!(p.run(LOOK_MS), [BEGAN]);
        assert_eq!(p.run(3000.0), Vec::<&str>::new());
        p.mission = false;
        p.run(1000.0);
        p.camera = false;
        assert_eq!(p.run(LOOK_MS), [BEGAN]);
        p.camera = true;
        p.run(1000.0);
        p.seen.friends = false;
        assert_eq!(p.frame(), Some(ALONE));
        p.mission = true;
        assert_eq!(p.run(LOOK_MS), [BEGAN]);
    }

    #[test]
    fn the_maps_own_camera_is_no_scene() {
        let mut p = Play::new();
        p.u.told = true;
        p.open(MAP_PAGE);
        p.camera = false;
        assert_eq!((p.run(5000.0), &p.u.why), (vec![], &None));
    }

    #[test]
    fn it_looks_again_at_once_when_a_page_goes() {
        let mut p = Play::new();
        p.open(MAP_PAGE);
        p.camera = false;
        p.run(3000.0);
        assert_eq!(p.u.why, None);
        p.close();
        p.frame();
        assert!(matches!(p.u.why, Some(Why::Busy(_))), "opened again now the menu stops the game");
        p.camera = true;
        let looks = p.looks;
        p.run(AFTER_MS);
        assert_eq!((p.looks, &p.u.why), (looks + 1, &None));
    }

    #[test]
    fn keys_over_a_page_are_the_games_and_f6_waits() {
        let key = |vk| Press { vk, text: String::new(), dead: false, repeat: false, alt: false, at: std::time::Instant::now() };
        let mut u = Unpaused::default();
        let mut sort = |keys: &[u32], up, open, typing| u.sort_keys(keys.iter().map(|k| key(*k)), up, open, typing).iter().map(|p| p.vk).collect::<Vec<_>>();
        const ENTER: u32 = 0x0D;
        assert_eq!(sort(&[ENTER, F6, ENTER], true, false, false), []);
        assert_eq!(sort(&[ENTER], false, false, false), [F6, ENTER]);
        assert_eq!(sort(&[], false, false, false), []);
        assert_eq!((sort(&[F6, F6], true, false, false), sort(&[], false, false, false)), (vec![], vec![]));
        assert_eq!(sort(&[ENTER, F6, ENTER], true, true, false), [F6]);
        assert_eq!(sort(&[0x41, ENTER], true, false, true), [0x41, ENTER]);
    }

    #[test]
    fn a_page_is_found_by_its_name() {
        let list = [1, 0, 0x10, 0, MENU_PAGE, 0, 0x20, 1, MAP_PAGE, 0, 0, 0];
        assert_eq!([1, MENU_PAGE, MAP_PAGE, 5].map(|n| page(&list, n)), [Some(0x10), Some(0x1_0000_0020), None, None]);
        assert_eq!(page(&list[..7], MENU_PAGE), None);
    }

    #[test]
    fn outside_the_game_nothing_happens() {
        off();
        let mut u = Unpaused::default();
        assert_eq!((u.run(0.0, true, true), page_up(), u.line()), (None, false, "menus: stop the game".into()));
    }
}
