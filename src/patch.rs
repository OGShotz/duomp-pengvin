//! Small changes to the game's own code: guards for places where it reads through a pointer that is gone
//! and ends, and the places that slow time down, which keep full speed while two play together.
//! Xbox 1.0.2.1 only; each goes only over the exact bytes it expects.
//!
//! The places, what goes wrong there and the code put in are from FasterMP (crashfix.rs, native_guards.rs,
//! crash_cam.rs, slow_time.rs and code_patch.rs, https://github.com/traidy2222/FasterMP, GPL-3.0-or-later). Ours are written in one go
//! with the other threads stopped once, and every guard counts how often it was needed.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
#[cfg(target_os = "linux")]
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
#[cfg(target_os = "linux")]
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect};
#[cfg(target_os = "linux")]
use windows_sys::Win32::System::Threading::GetCurrentProcess;
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
#[cfg(windows)]
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, FlushInstructionCache, GetThreadContext, IMAGE_RUNTIME_FUNCTION_ENTRY, ReadProcessMemory, RtlAddFunctionTable, RtlLookupFunctionEntry, RtlVirtualUnwind, UNW_FLAG_NHANDLER};
#[cfg(windows)]
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualAlloc, VirtualProtect, VirtualQuery};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, GetThreadId, ResumeThread, Sleep, SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME, THREAD_SYNCHRONIZE, WaitForSingleObject,
};

mod alone;
mod contacts;
pub mod events;
mod rounds;
mod gone;
mod late;
mod marks;
mod outline;
pub mod parts;
mod swept;
mod unbox;
mod scheme;
mod helpers;
mod known;
mod more;
mod pairs;
mod scripts;
pub mod step;
pub mod tasks;
mod third;
mod trees;
mod vehicles;
mod wheels;

const PAGE: usize = 0x1000;
const CODE: usize = 6 * PAGE;
const ONE: u8 = 0x7C;
const COUNTS: usize = 0x100;
const KEEP: usize = 0x800;
const FRIEND: usize = 0x840;
const GUN: usize = 0x870;
const SLOTS: usize = 6;
const LOCKS: usize = 0x900;
const FRAMES: usize = 0xB40;
const INSIDE: usize = 0xF00;
static DATA: AtomicUsize = AtomicUsize::new(0);
static GUARDS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn is_in(n: usize) -> bool {
    GUARDS[n / 64].load(Relaxed) >> (n % 64) & 1 != 0
}
fn went_in(n: usize) {
    GUARDS[n / 64].fetch_or(1 << (n % 64), Relaxed);
}

const NAMES: [&str; 155] = [
    "no object to ask", "part update", "part place", "list walk", "menu opens", "menu eases", "scripts", "focus", "camera",
    "aim without a gun", "entering", "health", "part link", "part kind", "part near", "held object", "vehicle piece", "missing list",
    "model part", "linked object", "component pool", "seating", "crash camera", "wheel rim", "gone owner",
    "guns shown", "friend's rounds", "freed helper",
    "torn down object", "contacts given back", "owner map", "owner map reader", "record owner", "update handle", "ranked parts",
    "task link", "task link twin", "missing movement",
    "owner map writer", "owner map cleaning", "owner map walk", "owner map second walk",
    "update kind", "update part",
    "model record", "part body", "torn down seat", "torn down seat's end", "listener's owner", "aimed at", "late handle", "changed link",
    "shorter list", "aim list", "handbrake", "vehicle controls", "map marks", "ground check", "world unload",
    "seat taken", "seat taken's end", "seat in use", "seat in use's end", "aim list taken down",
    "nobody's action",
    "destroyed helper", "destroyed helper 2", "destroyed helper 3", "destroyed helper 4", "destroyed helper 5",
    "pair lined up", "pair worked on",
    "tasks being given", "events in use",
    "touch told", "hold of a touch", "hold of a touch twin", "speed of nothing", "part asked about", "part of a model", "part of a model twin", "after a wheel rim",
    "step held back",
    "car record", "body link", "target gone", "scene list", "own character gone", "nobody's flag",
    "part's owner", "hung on", "chain given back", "shared thing", "shared thing hung on", "car gone already", "free place", "late command",
    "events begun", "events done",
    "late answer", "object without a kind", "no object",
    "tasks begun", "tasks done", "destroyed task", "weapon record", "task record", "task record above", "task record below",
    "wheel's ground", "speed of a wheel's ground",
    "contacts begun", "contacts done", "contact gone", "body of a contact", "contact gone early",
    "round begun", "round done", "last round begun", "last round done", "first round begun", "first round done",
    "pose parts exchanged", "event gone", "freed object held", "part without a shape", "answer for a free place",
    "freed object walked", "freed object walked, large",
    "damage list's end", "damage list got shorter",
    "outline worked out", "outline done",
    "empty box opened",
    "swept thing looked at 1", "swept thing looked at 2", "swept thing looked at 3", "swept thing looked at 4", "swept thing looked at 5", "swept thing looked at 6", "swept thing looked at 7",
    "swept thing marked 1", "swept thing marked 2", "swept thing marked 3", "swept thing marked 4", "swept thing marked 5", "swept thing marked 6", "swept thing marked 7",
    "nobody's part updated", "nobody's part updated, alone", "nobody's part turned", "nobody's part let go", "nobody's part placed",
    "no part to take off", "car parts made anew",
];
const SCRIPTS: usize = 6;
const SHOW_GUNS: usize = 25;
const HAS_ROUNDS: usize = 26;

const SPEEDS: usize = 0x6DD_88F0;
const SPEED_NOW: usize = 0x6DF_5B80;
const FLAG: usize = 0xAB7_78B0;

struct Site {
    at: usize,
    expect: &'static [u8],
    code: Vec<u8>,
    out: Vec<(usize, &'static [u8])>,
    framed: usize,
}

impl Site {
    fn out(mut self, at: usize, expect: &'static [u8]) -> Site {
        self.out.push((at, expect));
        self
    }
    fn as_expected(&self) -> bool {
        let is = |at: usize, b: &[u8]| crate::world::bytes(at, b.len()).is_some_and(|now| now == b);
        is(self.at, self.expect) && self.out.iter().all(|(at, b)| is(*at, b))
    }
}

pub(crate) fn jump(to: usize) -> [u8; 14] {
    let mut j = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    j[6..].copy_from_slice(&(to as u64).to_le_bytes());
    j
}

struct Code(Vec<u8>);

impl Code {
    fn put(&mut self, b: &[u8]) -> &mut Code {
        self.0.extend_from_slice(b);
        self
    }
    fn hop(&mut self, op: u8) -> usize {
        self.put(&[op, 0]);
        self.0.len() - 1
    }
    fn land(&mut self, at: usize) {
        let far = self.0.len() - (at + 1);
        assert!(far < 0x80);
        self.0[at] = far as u8;
    }
    fn any_of(&mut self, table: usize) -> usize {
        self.put(&[0x48, 0xB8]).put(&table.to_le_bytes());
        let hits: Vec<usize> = (0..SLOTS).map(|i| {
            match i {
                0 => self.put(&[0x48, 0x3B, 0x08]), // cmp rcx, [rax]
                _ => self.put(&[0x48, 0x3B, 0x48, i as u8 * 8]), // cmp rcx, [rax + 8i]
            };
            self.hop(0x74)
        }).collect();
        let other = self.hop(0xEB);
        hits.into_iter().for_each(|h| self.land(h));
        other
    }
    fn call(&mut self, to: usize) -> &mut Code {
        self.put(&[0xFF, 0x15, 2, 0, 0, 0, 0xEB, 8]).put(&to.to_le_bytes())
    }
    fn count(&mut self, data: usize, n: usize) -> &mut Code {
        self.put(&[0x51, 0x48, 0xB9]).put(&data.to_le_bytes());
        self.counted(n);
        self.put(&[0x59])
    }
    fn counted(&mut self, n: usize) {
        self.put(&[0xF0, 0xFF, 0x81]).put(&((COUNTS + n * 4) as u32).to_le_bytes());
    }
    fn head(&mut self, data: usize) {
        self.put(&[0x9C, 0x51, 0x48, 0xB9]).put(&data.to_le_bytes());
    }
    fn unless_kept(&mut self) -> usize {
        self.put(&[0x80, 0xB9]).put(&(KEEP as u32).to_le_bytes()).put(&[0]);
        self.hop(0x74)
    }
    fn store(&mut self, speed: usize, how: &[u8]) {
        self.put(&[0x48, 0xB9]).put(&speed.to_le_bytes()).put(how).put(&[0x59, 0x9D]);
    }
    fn compare(&mut self, flag: usize) {
        self.put(&[0x50, 0x48, 0xB8]).put(&flag.to_le_bytes()).put(&[0x83, 0x38, 0, 0x58]);
    }
}

fn getter(data: usize, n: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x85, 0xC9]); // test rcx, rcx
    let none = c.hop(0x74);
    c.put(&[0x48, 0x8B, 0x41, 0x68, 0x48, 0x85, 0xC0]); // mov rax, [rcx+68h]; test rax, rax
    let none2 = c.hop(0x74);
    c.put(&[0xC5, 0xFA, 0x10, 0x40, 0x40, 0xC3]); // vmovss xmm0, [rax+40h]; ret
    c.land(none);
    c.land(none2);
    c.count(data, n).put(&[0xC5, 0xF8, 0x57, 0xC0, 0xC3]); // vxorps xmm0, xmm0, xmm0; ret
    c.0
}

fn part(data: usize, n: usize, first: &[u8], back: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x83, 0xB9, 0x80, 0x11, 0, 0, 0]); // cmp qword [rcx+1180h], 0
    let on = c.hop(0x75);
    c.count(data, n).put(&[0x31, 0xC0, 0xC3]); // xor eax, eax; ret
    c.land(on);
    c.put(first).put(&jump(back));
    c.0
}

fn walk(data: usize, n: usize, finished: usize, next: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x49, 0xBC, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]); // mov r12, 0FFFFFFFF00000000h
    c.put(&[0x48, 0x8B, 0x47, 0x10, 0x48, 0x85, 0xC0]); // mov rax, [rdi+10h]; test rax, rax
    let gone = c.hop(0x74);
    c.put(&[0x80, 0x78, 0x28, 0]); // cmp byte [rax+28h], 0
    let on = c.hop(0x78);
    c.put(&jump(finished));
    c.land(gone);
    c.count(data, n).put(&jump(finished));
    c.land(on);
    c.put(&jump(next));
    c.0
}

fn opens(data: usize, n: usize, speed: usize, flag: usize, back: usize, skip: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.head(data);
    let slow = c.unless_kept();
    c.counted(n);
    c.store(speed, &[0xC7, 0x01, 0, 0, 0x80, 0x3F]); // mov dword [rcx], 1.0
    c.put(&jump(skip));
    c.land(slow);
    c.store(speed, &[0xC7, 0x01, 0xCD, 0xCC, 0xCC, 0x3D]); // 0.1
    c.compare(flag);
    c.put(&jump(back));
    c.0
}

fn stores(data: usize, n: usize, x: u8, first: &[u8], speed: usize, flag: Option<usize>, back: usize) -> Vec<u8> {
    let r = 0x41 | x << 3;
    let mut c = Code(Vec::new());
    c.head(data);
    c.put(first);
    let off = c.unless_kept();
    c.put(&[0xC5, 0xF8, 0x2E, r, ONE]); // vucomiss x, [rcx+ONE]
    let full = c.hop(0x73); // jae: not slower
    c.put(&[0xC5, 0xFA, 0x10, r, ONE]); // vmovss x, [rcx+ONE]
    c.counted(n);
    c.land(off);
    c.land(full);
    c.store(speed, &[0xC5, 0xFA, 0x11, 0x01 | x << 3]); // vmovss [rcx], x
    if let Some(flag) = flag {
        c.compare(flag);
    }
    c.put(&jump(back));
    c.0
}

/// The aim task reads the gun in the hand of someone whose gun is gone (TalonEye and larp-coop,
/// https://github.com/d1ll3x3/larp-coop, GPL-3.0-or-later, found the crash): as with the bits it reads off.
fn aim(data: usize, n: usize, back: usize, over: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x85, 0xC0]); // test rax, rax
    let none = c.hop(0x74);
    c.put(&AIM).put(&jump(back));
    c.land(none);
    c.count(data, n);
    c.put(&[0x31, 0xC0, 0x31, 0xDB, 0x40, 0x8A, 0x6E, 0x70, 0x40, 0x80, 0xE5, 0xCF]).put(&jump(over));
    c.0
}

fn entering(data: usize, n: usize, look: usize, back: usize, none: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x85, 0xC0]); // test rax, rax
    let a = c.hop(0x74);
    c.put(&ENTERING[..7]).put(&[0x48, 0x85, 0xC9]); // mov rcx, [rax+650h]; test rcx, rcx
    let b = c.hop(0x74);
    // It goes back to the game's own code by itself, which the system knows how to leave when something fails in there.
    c.put(&ENTERING[7..12]).call_for(&[0xFF, 0x25, 8, 0, 0, 0], back).put(&look.to_le_bytes()); // mov edx, 9Dh; jmp [look]
    c.land(a);
    c.land(b);
    c.count(data, n).put(&[0x31, 0xC0]).put(&jump(none)); // xor eax, eax: the game leaves there with nothing found
    c.0
}

fn health(data: usize, n: usize, back: usize, none: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x85, 0xC0]); // test rax, rax
    let a = c.hop(0x74);
    c.put(&[0x48, 0x8B, 0x40, 0x20, 0x48, 0x85, 0xC0]); // mov rax, [rax+20h]; test rax, rax
    let b = c.hop(0x74);
    c.put(&[0x48, 0x8B, 0x48, 0x68, 0x48, 0x85, 0xC9]); // mov rcx, [rax+68h]; test rcx, rcx
    let d = c.hop(0x74);
    c.put(&HEALTH[13..]).put(&jump(back)); // vmovaps xmm1, xmm6
    c.land(a);
    c.land(b);
    c.count(data, n);
    c.land(d);
    c.put(&jump(none));
    c.0
}

fn part_link(data: usize, n: usize, back: usize, other: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&PART_LINK[..7]).put(&[0x4D, 0x85, 0xF6]); // mov r14, [rax+110h]; test r14, r14
    let none = c.hop(0x74);
    c.put(&PART_LINK[7..]).put(&jump(back));
    c.land(none);
    c.count(data, n).put(&jump(other));
    c.0
}
fn part_kind(data: usize, n: usize, back: usize, other: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&PART_KIND[..7]).put(&[0x48, 0x85, 0xC9]); // mov rcx, [rax+110h]; test rcx, rcx
    let none = c.hop(0x74);
    c.put(&PART_KIND[7..11]); // cmp byte [rcx+30h], 2
    let unlike = c.hop(0x75);
    c.put(&jump(back));
    c.land(none);
    c.count(data, n);
    c.land(unlike);
    c.put(&jump(other));
    c.0
}
fn part_near(data: usize, n: usize, look: usize, back: usize, none: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x85, 0xDB]); // test rbx, rbx
    let gone = c.hop(0x74);
    c.put(&PART_NEAR[..6]).call(look).put(&PART_NEAR[11..]).put(&jump(back));
    c.land(gone);
    c.count(data, n).put(&[0x31, 0xFF, 0x48, 0x8B, 0x44, 0x24, 0x40]).put(&jump(none)); // xor edi, edi; mov rax, [rsp+40h]
    c.0
}

fn held(back: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&HELD[..7]).put(&[0x31, 0xC0, 0x48, 0x87, 0x81, 0xC0, 0, 0, 0]).put(&jump(back)); // xor eax, eax; xchg rax, [rcx+C0h]
    c.0
}

fn piece(data: usize, n: usize, back: usize, other: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&PIECE[..4]).put(&[0x48, 0x85, 0xC9]); // mov rcx, [rcx+r15*8]; test rcx, rcx
    let none = c.hop(0x74);
    c.put(&PIECE[4..8]); // cmp byte [rcx+10h], 8
    let unlike = c.hop(0x75);
    c.put(&PIECE[10..]).put(&jump(back));
    c.land(none);
    c.count(data, n);
    c.land(unlike);
    c.put(&jump(other));
    c.0
}

fn list(data: usize, n: usize, back: usize, empty: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x85, 0xC0]); // test rax, rax
    let none = c.hop(0x74);
    c.put(&LIST[..7]); // mov r15d, [rax+4]; test r15, r15
    let nothing = c.hop(0x74);
    c.put(&LIST[13..]).put(&jump(back));
    c.land(none);
    c.count(data, n);
    c.land(nothing);
    c.put(&jump(empty));
    c.0
}

fn model_part(data: usize, n: usize, back: usize, skip: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&MODEL_PART[..4]).put(&[0x48, 0x85, 0xC9]); // mov rcx, [rsi+30h]; test rcx, rcx
    let a = c.hop(0x74);
    c.put(&[0x48, 0x83, 0x79, 0x18, 0]); // cmp qword [rcx+18h], 0
    let b = c.hop(0x74);
    c.put(&MODEL_PART[4..]).put(&jump(back));
    c.land(a);
    c.land(b);
    c.count(data, n).put(&[0xC5, 0xF8, 0x57, 0xC0]).put(&jump(skip)); // vxorps xmm0, xmm0, xmm0
    c.0
}

fn linked(data: usize, n: usize, back: usize, gone: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&LINKED[..7]).put(&[0x48, 0x85, 0xC9]); // mov rcx, [rsi+780h]; test rcx, rcx
    let none = c.hop(0x74);
    c.put(&LINKED[7..]).put(&jump(back));
    c.land(none);
    c.count(data, n).put(&jump(gone));
    c.0
}

fn component(data: usize, n: usize, back: usize, none: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&COMPONENT[..5]); // cmp eax, 1FFFEh
    let some = c.hop(0x75);
    c.count(data, n).put(&jump(none));
    c.land(some);
    c.put(&COMPONENT[11..]).put(&jump(back)); // mov rbx, [rdx+28h]
    c.0
}

const RIM: [u8; 15] = [0x49, 0x8B, 0x46, 0x70, 0x4A, 0x8B, 0x44, 0xE8, 8, 0xC4, 0xE3, 0x71, 0x21, 0xD0, 0x10];
fn rim(data: usize, n: usize, back: usize, end: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&RIM[..4]).put(&[0x48, 0x85, 0xC0]); // mov rax, [r14+70h]; test rax, rax
    let no_list = c.hop(0x74);
    c.put(&RIM[4..9]).put(&[0x48, 0x85, 0xC0]); // mov rax, [rax+r13*8+8]; test rax, rax
    let no_rim = c.hop(0x74);
    c.put(&[0xA8, 0x0F]); // test al, 0Fh
    let moved = c.hop(0x75);
    c.put(&RIM[9..]).put(&jump(back)); // vinsertps xmm2, xmm1, xmm0, 10h
    c.land(no_list);
    c.land(no_rim);
    c.land(moved);
    c.count(data, n).put(&jump(end));
    c.0
}

const OWNER: [u8; 14] = [0x0F, 0xB7, 0x50, 4, 0x8B, 0x08, 0x49, 0x89, 0xC6, 0xE8, 0x1A, 0x42, 0xD4, 0xFC];
fn owner(data: usize, n: usize, look: usize, back: usize, none: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x85, 0xC0]); // test rax, rax
    let gone = c.hop(0x74);
    c.put(&OWNER[..9]).call_for(&[0xFF, 0x25, 8, 0, 0, 0], back).put(&look.to_le_bytes()); // movzx edx, word [rax+4]; mov ecx, [rax]; mov r14, rax; jmp [look], as in `entering`
    c.land(gone);
    c.count(data, n).put(&[0x4C, 0x89, 0xEA, 0xB0, 1]).put(&jump(none));
    c.0
}

fn seating(data: usize, n: usize, back: usize, none: usize, other: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&SEATING[..3]); // cmp edx, -1
    let minus = c.hop(0x74);
    c.put(&SEATING[5..11]); // lea eax, [rdx-3]; cmp eax, 1
    let elsewhere = c.hop(0x76);
    c.put(&[0x48, 0x85, 0xC9]); // test rcx, rcx
    let missing = c.hop(0x74);
    c.put(&SEATING[13..]).put(&jump(back)); // movsxd rax, edx
    c.land(missing);
    c.count(data, n);
    c.land(minus);
    c.put(&jump(none));
    c.land(elsewhere);
    c.put(&jump(other));
    c.0
}

const CRASH: u32 = 0x8EDA_EADB;
/// The game asks each camera whether it wants to show: while full speed is kept, the one for car crashes
/// no longer takes the view away, unless the player turned the cinematic view on (FasterMP's crash_cam.rs).
fn crash_camera(data: usize, n: usize, shows: usize, before: usize, next: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x51, 0x48, 0xB9]).put(&data.to_le_bytes()); // push rcx; mov rcx, data
    let off = c.unless_kept();
    c.put(&[0x48, 0x8B, 0x07, 0x48, 0x85, 0xC0]); // mov rax, [rdi]; test rax, rax
    let none = c.hop(0x74);
    c.put(&[0x81, 0x38]).put(&CRASH.to_le_bytes()); // cmp dword [rax], CRASH
    let other = c.hop(0x75);
    c.put(&[0xF6, 0x47, 0x34, 8]); // test byte [rdi+34h], 8
    let asked = c.hop(0x74);
    c.put(&[0xF6, 0x86, 0xF6, 3, 0, 0, 4]); // test byte [rsi+3F6h], 4
    let own = c.hop(0x75);
    c.put(&[0xF0, 0x80, 0x67, 0x34, 0xF6]); // lock and byte [rdi+34h], ~9
    c.counted(n);
    for at in [off, none, other, asked, own] {
        c.land(at);
    }
    c.put(&[0x59]).put(&CRASH_CAMERA[..5]); // pop rcx; mov al, [rdi+34h]; test al, 1
    let quiet = c.hop(0x74);
    c.put(&jump(shows));
    c.land(quiet);
    c.put(&CRASH_CAMERA[7..9]); // test al, 8
    let a = c.hop(0x74);
    c.put(&CRASH_CAMERA[11..]); // cmp [rsi+290h], rdi
    let b = c.hop(0x75);
    c.put(&jump(before));
    c.land(a);
    c.land(b);
    c.put(&jump(next));
    c.0
}

const SHOWN: [u8; 14] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x31, 0xC0, 0x83, 0xFA, 0xFF];
fn shown(data: usize, n: usize, back: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    let other = c.any_of(data + FRIEND);
    c.put(&[0x48, 0x85, 0xC9]); // test rcx, rcx
    let none = c.hop(0x74);
    c.put(&[0x44, 0x8D, 0x4A, 0xFE, 0x41, 0x83, 0xF9, 12]); // lea r9d, [rdx-2]; cmp r9d, 12
    let hand = c.hop(0x73);
    c.count(data, n).put(&[0xB8, 1, 0, 0, 0, 0xC3]); // mov eax, 1; ret
    [other, none, hand].into_iter().for_each(|h| c.land(h));
    c.put(&SHOWN).put(&jump(back));
    c.0
}

const ROUNDS: [u8; 15] = [0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x41, 0x28, 0x48, 0x89, 0xD6];
fn rounds(data: usize, n: usize, back: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    let other = c.any_of(data + GUN);
    c.put(&[0x48, 0x85, 0xC9]); // test rcx, rcx
    let none = c.hop(0x74);
    c.count(data, n).put(&[0xB8, 1, 0, 0, 0, 0xC3]); // mov eax, 1; ret
    c.land(other);
    c.land(none);
    c.put(&ROUNDS).put(&jump(back));
    c.0
}

const HELPER: [u8; 14] = [0x48, 0x8B, 0x07, 0x48, 0x8D, 0x0D, 0xBC, 9, 0, 0, 0x48, 0x8B, 0x40, 0x10];
fn helper(data: usize, n: usize, game: usize, size: u32, usual: usize, back: usize, none: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    let mut gone = Vec::new();
    c.put(&HELPER[..3]).put(&[0x48, 0xB9]).put(&game.to_le_bytes()); // mov rax, [rdi]; mov rcx, game
    for last in [false, true] {
        c.put(&[0x48, 0x89, 0xC2, 0x48, 0x29, 0xCA, 0x48, 0x81, 0xFA]).put(&size.to_le_bytes());
        gone.push(c.hop(0x73));
        if !last {
            c.put(&HELPER[10..]); // mov rax, [rax+10h]
        }
    }
    c.put(&[0x48, 0xB9]).put(&usual.to_le_bytes()).put(&jump(back)); // mov rcx, usual
    gone.into_iter().for_each(|g| c.land(g));
    c.count(data, n).put(&jump(none));
    c.0
}

const AIM: [u8; 15] = [0x8B, 0x80, 0xFC, 0, 0, 0, 0x40, 0x8A, 0x6E, 0x70, 0xC1, 0xE8, 0x0E, 0x24, 0x10];
const ENTERING: [u8; 17] = [0x48, 0x8B, 0x88, 0x50, 0x06, 0, 0, 0xBA, 0x9D, 0, 0, 0, 0xE8, 0xB9, 0x83, 0xDF, 0x02];
const HEALTH: [u8; 17] = [0x48, 0x8B, 0x40, 0x20, 0x48, 0x8B, 0x48, 0x68, 0x48, 0x85, 0xC9, 0x74, 0x14, 0xC5, 0xF8, 0x28, 0xCE];
const PART_LINK: [u8; 14] = [0x4C, 0x8B, 0xB0, 0x10, 1, 0, 0, 0x41, 0x8B, 0x8E, 0x9C, 0, 0, 0];
const PART_KIND: [u8; 17] = [0x48, 0x8B, 0x88, 0x10, 1, 0, 0, 0x80, 0x79, 0x30, 2, 0x0F, 0x85, 0xED, 0, 0, 0];
const PART_NEAR: [u8; 14] = [0x8B, 0x8B, 0x9C, 0, 0, 0, 0xE8, 0xA0, 0x67, 0xBC, 2, 0x48, 0x89, 0xC7];
const HELD: [u8; 14] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x81, 0xC0, 0, 0, 0];
const PIECE: [u8; 15] = [0x4A, 0x8B, 0x0C, 0xF9, 0x80, 0x79, 0x10, 8, 0x75, 0x41, 0x48, 0x89, 0xD9, 0x89, 0xC2];
const LIST: [u8; 17] = [0x44, 0x8B, 0x78, 4, 0x4D, 0x85, 0xFF, 0x0F, 0x84, 0x1F, 2, 0, 0, 0x48, 0x8B, 0x68, 8];
const MODEL_PART: [u8; 15] = [0x48, 0x8B, 0x4E, 0x30, 0x49, 0x69, 0xC7, 0xB0, 1, 0, 0, 0x48, 3, 0x41, 0x18];
const LINKED: [u8; 24] = [
    0x48, 0x8B, 0x8E, 0x80, 7, 0, 0, 0x48, 0x8D, 0x7C, 0x24, 0x20, 0x48, 0x89, 0xFA, 0x48, 0x8B, 0x01, 0xFF, 0x90, 0xB0, 0, 0, 0,
];
const COMPONENT: [u8; 15] = [0x3D, 0xFE, 0xFF, 1, 0, 0x0F, 0x84, 0xBB, 0, 0, 0, 0x48, 0x8B, 0x5A, 0x28];
const SEATING: [u8; 16] = [0x83, 0xFA, 0xFF, 0x74, 0x11, 0x8D, 0x42, 0xFD, 0x83, 0xF8, 1, 0x76, 0x0C, 0x48, 0x63, 0xC2];
const CRASH_CAMERA: [u8; 18] = [0x8A, 0x47, 0x34, 0xA8, 1, 0x75, 0x2B, 0xA8, 8, 0x74, 0x0D, 0x48, 0x39, 0xBE, 0x90, 2, 0, 0];

const PART_A: [u8; 18] = [0x56, 0x57, 0x48, 0x83, 0xEC, 0x78, 0xC5, 0xF8, 0x29, 0x7C, 0x24, 0x60, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x50];
const PART_B: [u8; 15] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD8, 0, 0, 0];
const EASES: [u8; 22] = [0xC5, 0xFA, 0x10, 0x56, 0x04, 0xC5, 0xF2, 0x5C, 0xCA, 0xC4, 0xE2, 0x79, 0xA9, 0xCA, 0xC5, 0xFA, 0x11, 0x0D, 0x6D, 0xF9, 0xE6, 0x04];
const CAMERA: [u8; 20] = [0xC5, 0xFA, 0x10, 0x56, 0x5C, 0x83, 0x3D, 0x70, 0x57, 0xC2, 0x09, 0, 0xC5, 0xFA, 0x11, 0x15, 0xA8, 0x67, 0xE8, 0x05];

fn sites(b: usize, data: usize) -> Vec<Site> {
    let flag = Some(b + FLAG);
    let site = |at: usize, expect: &'static [u8], code: &dyn Fn(usize) -> Vec<u8>| Site { at: b + at, expect, code: code(b + at + expect.len()), out: Vec::new(), framed: 0 };
    let mut all = vec![
        site(0x4E3_FA80, &[0x48, 0x8B, 0x41, 0x68, 0xC5, 0xFA, 0x10, 0x40, 0x40, 0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC], &|_| getter(data, 0)),
        site(0x506_E0A0, &PART_A, &|back| part(data, 1, &PART_A, back)),
        site(0x5CA_E950, &PART_B, &|back| part(data, 2, &PART_B, back)),
        site(
            0x1EC_8C2F,
            &[0x48, 0x8B, 0x47, 0x10, 0x49, 0xBC, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x80, 0x78, 0x28, 0, 0x0F, 0x88, 0x0C, 0x01, 0, 0],
            &|back| walk(data, 3, back, b + 0x1EC_8D53),
        ),
        site(
            0x225_92D5,
            &[0xC7, 0x05, 0x19, 0xF6, 0xB7, 0x04, 0xCD, 0xCC, 0xCC, 0x3D, 0x83, 0x3D, 0xCA, 0xE5, 0x91, 0x08, 0],
            &|back| opens(data, 4, b + SPEEDS + 8, b + FLAG, back, b + 0x225_94AC),
        )
        .out(b + 0x225_94AC, &[0x83, 0x7E, 8, 0, 0x74, 7]),
        site(0x1F6_8F75, &EASES, &|back| stores(data, 5, 1, &EASES[..14], b + SPEEDS + 8, None, back)),
        site(0x3E9_57C2, &[0xC5, 0xFA, 0x11, 0x05, 0x2A, 0x31, 0xF4, 0x02, 0x83, 0x3D, 0xDF, 0x20, 0xCE, 0x06, 0], &|back| stores(data, SCRIPTS, 0, &[], b + SPEEDS + 4, flag, back)),
        site(0x0C4_A8DC, &[0xC5, 0xFA, 0x11, 0x05, 0x18, 0xE0, 0x18, 0x06, 0x83, 0x3D, 0xC5, 0xCF, 0xF2, 0x09, 0], &|back| stores(data, 7, 0, &[], b + SPEEDS + 12, flag, back)),
        site(0x0F5_2134, &CAMERA, &|back| stores(data, 8, 2, &CAMERA[..5], b + SPEEDS, flag, back)),
        site(0x41_E0A4, &AIM, &|back| aim(data, 9, back, b + 0x41_E0E8)).out(b + 0x41_E0E8, &[0x48, 0xBA, 0x40, 0, 0x40, 0]),
        site(0x214_6676, &ENTERING, &|back| entering(data, 10, b + 0x4F3_EA40, back, b + 0x214_668C)).out(b + 0x214_668C, &[0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F]),
        site(0x1A4_4954, &HEALTH, &|back| health(data, 11, back, b + 0x1A4_4975)).out(b + 0x1A4_4975, &[0xC5, 0xF8, 0x28, 0x74, 0x24, 0x50]),
        site(0x24F_5752, &PART_LINK, &|back| part_link(data, 12, back, b + 0x24F_57A7)).out(b + 0x24F_57A7, &[0x48, 0x8B, 0x4C, 0x24, 0x40]),
        site(0x24F_5431, &PART_KIND, &|back| part_kind(data, 13, back, b + 0x24F_552F)).out(b + 0x24F_552F, &[0x4C, 0x8D, 0xB4, 0x24, 0x70, 1, 0, 0]),
        site(0x24F_4FD5, &PART_NEAR, &|back| part_near(data, 14, b + 0x50B_B780, back, b + 0x24F_58EE)).out(b + 0x24F_58EE, &[0xC5, 0xF8, 0x28, 0xB4, 0x24, 0xE0, 2, 0, 0]),
        site(0x518_D310, &HELD, &held),
        site(0xDE_33DB, &PIECE, &|back| piece(data, 16, back, b + 0xDE_3426)).out(b + 0xDE_3426, &[0x8B, 0x96, 0xC4, 2, 0, 0]),
        site(0x519_FF3C, &LIST, &|back| list(data, 17, back, b + 0x51A_0168)).out(b + 0x51A_0168, &[0x48, 0x83, 0xC4, 0x48, 0x5B, 0x5D]),
        site(0x521_967C, &MODEL_PART, &|back| model_part(data, 18, back, b + 0x521_96AA)).out(b + 0x521_96AA, &[0xC6, 0x44, 0x24, 0x38, 0]),
        site(0x81_2884, &LINKED, &|back| linked(data, 19, back, b + 0x81_299C)).out(b + 0x81_299C, &[0x80, 0xA6, 4, 8, 0, 0, 0xDF]),
        site(0xF9_7642, &COMPONENT, &|back| component(data, 20, back, b + 0xF9_771F)).out(b + 0xF9_771F, &[0x31, 0xDB, 0xEB, 0xD6]),
        site(0x4E6_EA20, &SEATING, &|back| seating(data, 21, back, b + 0x4E6_EA36, b + 0x4E6_EA39)).out(b + 0x4E6_EA36, &[0x31, 0xC0, 0xC3, 0xE9]),
        site(0x506_97FF, &CRASH_CAMERA, &|_| crash_camera(data, 22, b + 0x506_9831, b + 0x506_98B9, b + 0x506_9817))
            .out(b + 0x506_9817, &[0x49, 0x83, 0xC5, 8, 0x4D, 0x39, 0xEE])
            .out(b + 0x506_9831, &[0x48, 0x8B, 0x86, 0x98, 2, 0, 0])
            .out(b + 0x506_98B9, &[0x48, 0xC7, 0x86, 0x98, 2, 0, 0]),
        site(0xAF_EFD1, &RIM, &|back| rim(data, 23, back, b + 0xAF_F02C)).out(b + 0xAF_F02C, &[0x48, 0x83, 0xC4, 0x38, 0x5B, 0x5D, 0x5F, 0x5E]),
        site(0x443_32A8, &OWNER, &|back| owner(data, 24, b + 0x117_74D0, back, b + 0x443_3367)).out(b + 0x443_3367, &[0x31, 0xED, 0x41, 0x80, 0xBE, 0x56, 1, 0, 0, 1]),
        site(0x255_FD10, &SHOWN, &|back| shown(data, SHOW_GUNS, back)),
        site(0x50A_AFB0, &ROUNDS, &|back| rounds(data, HAS_ROUNDS, back)),
        site(0x4EC_F8CA, &HELPER, &|back| helper(data, 27, b, crate::world::SIZE, b + 0x4ED_0290, back, b + 0x4EC_F928))
            .out(b + 0x4EC_F928, &[0xE8, 0x83, 0, 0, 0, 0xB0, 1]),
    ];
    all.extend(more::sites(b, data));
    all.extend(third::sites(b, data));
    all.extend(helpers::sites(b, data));
    all.extend(pairs::sites(b, data));
    all.extend(tasks::sites(b, data));
    all.extend(known::sites(b, data));
    all.extend(step::sites(b, data));
    all.extend(vehicles::sites(b, data));
    all.extend(events::sites(b, data));
    all.extend(scripts::sites(b, data));
    all.extend(trees::sites(b, data));
    all.extend(wheels::sites(b, data));
    all.extend(contacts::sites(b, data));
    all.extend(rounds::sites(b, data));
    all.extend(scheme::sites(b, data));
    all.extend(gone::sites(b, data));
    all.extend(late::sites(b, data));
    all.extend(marks::sites(b, data));
    all.extend(outline::sites(b, data));
    all.extend(unbox::sites(b, data));
    all.extend(swept::sites(b, data));
    all.extend(alone::sites(b, data));
    all.extend(parts::sites(b, data));
    all
}

fn memory() -> Option<usize> {
    // SAFETY: new memory, kept for as long as the game runs.
    let at = unsafe { VirtualAlloc(std::ptr::null(), CODE + PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
    if at == 0 {
        return None;
    }
    // SAFETY: ours, writable and in reach.
    unsafe { ((at + CODE + ONE as usize) as *mut f32).write(1.0) };
    Some(at)
}

/// Linux: how to get out of a guard with a frame is told by Windows' own function, which Pengvin has for the game.
#[cfg(target_os = "linux")]
fn lay(at: usize, sites: &[Site]) -> Option<Vec<usize>> {
    let (mut code, mut places, mut frames) = (Vec::new(), Vec::new(), Vec::new());
    for s in sites {
        code.resize(code.len().next_multiple_of(16), 0xCC);
        places.push(at + code.len());
        if s.framed != 0 {
            frames.push([code.len(), code.len() + s.framed, CODE + FRAMES].map(|n| n as u32));
        }
        code.extend_from_slice(&s.code);
    }
    if code.len() > CODE || FRAMES + FRAME.len() + frames.len() * size_of::<[u32; 3]>() > INSIDE {
        return None;
    }
    let (mut old, info) = (0, at + CODE + FRAMES);
    // SAFETY: both fit our pages, checked, and stay for as long as the game runs; nothing runs there yet. In a test
    // there is nobody to tell, and nothing is thrown through a frame.
    let ok = unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
        std::ptr::copy_nonoverlapping(FRAME.as_ptr(), info as *mut u8, FRAME.len());
        let list = (info + FRAME.len()) as *mut [u32; 3];
        std::ptr::copy_nonoverlapping(frames.as_ptr(), list, frames.len());
        VirtualProtect(at as _, CODE, PAGE_EXECUTE_READ, &mut old) != 0
            && (frames.is_empty() || cfg!(test) || crate::linux::pe::tell_frames(list, frames.len(), at))
    };
    ok.then_some(places)
}

/// Linux: they go in as the mod is loaded, when none of the game runs yet, so nothing has to stand still for it.
#[cfg(target_os = "linux")]
fn publish(places: &[(usize, &[u8], usize)], with: &dyn Fn(usize) -> Vec<usize>) -> Result<Vec<bool>, &'static str> {
    let mut good: Vec<bool> = places.iter().map(|(at, was, _)| holds(*at, was)).collect();
    // Those that belong together go in all of them or not at all.
    while let Some((i, w)) = (0..places.len()).find_map(|i| with(i).into_iter().find(|w| good[i] != good[*w]).map(|w| (i, w))) {
        (good[i], good[w]) = (false, false);
    }
    for (i, (at, was, to)) in places.iter().enumerate() {
        let mut over = jump(*to).to_vec();
        over.resize(was.len(), 0x90);
        good[i] = good[i] && crate::linux::patch(*at, was, &over);
    }
    Ok(good)
}

/// Linux: Pengvin makes the changes. Whether it finds the way out of a frame is tried once.
#[cfg(target_os = "linux")]
fn works() -> &'static (Result<(), &'static str>, bool) {
    static WORKS: OnceLock<(Result<(), &'static str>, bool)> = OnceLock::new();
    WORKS.get_or_init(|| {
        let back = finds_back();
        crate::game::note(&format!("linux: the way out of framed code {}", if back { "is found" } else { "isn't found" }));
        (Ok(()), back)
    })
}

#[cfg(target_os = "linux")]
fn finds_back() -> bool {
    let code = vec![0x56, 0x48, 0x83, 0xEC, 0x50, 0x90, 0x48, 0x83, 0xC4, 0x50, 0x5E, 0xC3];
    let site = Site { at: 0, expect: &[], framed: code.len(), code, out: Vec::new() };
    let Some(at) = memory() else { return false };
    let Some(to) = lay(at, &[site]).map(|to| to[0]) else { return false };
    let mut stack = [0u64; 32];
    (stack[10], stack[11]) = (0x1234, 0x5678);
    let top = std::hint::black_box(&stack).as_ptr() as usize;
    crate::linux::pe::step_out(to + 5, top, at) == Some([0x5678, 0x1234, top as u64 + 0x60])
}

const FRAME: [u8; 8] = [1, 5, 2, 0, 5, 0x92, 1, 0x60];

#[cfg(windows)]
fn lay(at: usize, sites: &[Site]) -> Option<Vec<usize>> {
    let (mut code, mut places, mut frames) = (Vec::new(), Vec::new(), Vec::new());
    for s in sites {
        code.resize(code.len().next_multiple_of(16), 0xCC);
        places.push(at + code.len());
        if s.framed != 0 {
            frames.push([code.len(), code.len() + s.framed, CODE + FRAMES].map(|n| n as u32));
        }
        code.extend_from_slice(&s.code);
    }
    if code.len() > CODE || FRAMES + FRAME.len() + frames.len() * size_of::<IMAGE_RUNTIME_FUNCTION_ENTRY>() > INSIDE {
        return None;
    }
    let (mut old, info) = (0, at + CODE + FRAMES);
    // SAFETY: both fit our pages, checked, and stay for as long as the game runs; nothing runs there yet. The
    // three numbers of a frame are what the system's entry holds, counted from `at`.
    let ok = unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
        std::ptr::copy_nonoverlapping(FRAME.as_ptr(), info as *mut u8, FRAME.len());
        let list = (info + FRAME.len()) as *mut [u32; 3];
        std::ptr::copy_nonoverlapping(frames.as_ptr(), list, frames.len());
        VirtualProtect(at as _, CODE, PAGE_EXECUTE_READ, &mut old) != 0
            && FlushInstructionCache(GetCurrentProcess(), at as _, CODE) != 0
            && (frames.is_empty() || RtlAddFunctionTable(list.cast(), frames.len() as u32, at as u64))
    };
    ok.then_some(places)
}

#[cfg(windows)]
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub(crate) fn NtGetNextThread(process: HANDLE, last: HANDLE, access: u32, attributes: u32, flags: u32, next: *mut HANDLE) -> i32;
    fn NtQueryInformationThread(thread: HANDLE, class: i32, into: *mut core::ffi::c_void, size: u32, got: *mut u32) -> i32;
}

/// Where threads begin to be made: every one of them is asked for there.
#[cfg(windows)]
fn maker() -> usize {
    static AT: OnceLock<usize> = OnceLock::new();
    // SAFETY: plain questions with names that end in 0; ntdll is there for as long as the process.
    *AT.get_or_init(|| unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        if ntdll.is_null() { 0 } else { GetProcAddress(ntdll, c"NtCreateThreadEx".as_ptr().cast()).map_or(0, |f| f as usize) }
    })
}

/// Whether that thread really stands still. One that was told to stop in the middle of a call into the system goes on
/// until it is done there. Whoever can't be asked counts as one that goes on.
#[cfg(windows)]
fn asleep(thread: HANDLE) -> bool {
    /// SYSTEM_THREAD_INFORMATION: its state and what it waits for are the numbers at 0x44 and 0x48.
    const ABOUT: i32 = 40;
    const WAITS: u32 = 5;
    const SUSPENDED: u32 = 5;
    let mut about = [0u64; 10];
    // SAFETY: as many bytes as the system fills in, which lives on our own stack.
    let ok = unsafe { NtQueryInformationThread(thread, ABOUT, about.as_mut_ptr().cast(), 0x50, std::ptr::null_mut()) };
    ok >= 0 && ((about[8] >> 32) as u32, about[9] as u32) == (WAITS, SUSPENDED)
}

#[cfg(windows)]
pub(crate) const NO_MORE: i32 = 0x8000_001A_u32 as i32;

#[cfg(windows)]
#[repr(C, align(16))]
struct Registers(CONTEXT);

#[cfg(windows)]
struct Thread {
    handle: HANDLE,
    id: u32,
    held: bool,
    me: bool,
}

#[cfg(windows)]
struct Stopped(Vec<Thread>);

#[cfg(windows)]
impl Stopped {
    const MOST: usize = 4096;
    const WAITS: u32 = 60;

    /// Nothing in here may ask for memory once the first one stands still: that one may hold the lock for it.
    fn all() -> Option<Stopped> {
        let mut out = Stopped(Vec::with_capacity(Stopped::MOST));
        let (maker, mut quiet, mut waits) = (maker(), false, 0);
        // SAFETY: plain calls; every handle is closed, here or on drop. While one is open its number isn't given
        // to another thread.
        unsafe {
            let (me, access) = (GetCurrentThreadId(), THREAD_GET_CONTEXT | THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION | THREAD_SYNCHRONIZE);
            let mut at: Registers = std::mem::zeroed();
            at.0.ContextFlags = 0x10_0001; // CONTEXT_CONTROL
            loop {
                let (before, mut last, mut done) = (out.0.len(), std::ptr::null_mut(), 0);
                while done == 0 {
                    let mut handle = std::ptr::null_mut();
                    done = NtGetNextThread(GetCurrentProcess(), last, access, 0, 0, &mut handle);
                    if !last.is_null() && !out.0.iter().any(|t| t.handle == last) {
                        CloseHandle(last);
                    }
                    last = handle;
                    let id = if done == 0 { GetThreadId(handle) } else { 0 };
                    if done != 0 || out.0.iter().any(|t| t.id == id) {
                        continue;
                    }
                    if out.0.len() == Stopped::MOST {
                        CloseHandle(handle);
                        return None;
                    }
                    let held = id != me && SuspendThread(handle) != u32::MAX;
                    if held {
                        GetThreadContext(handle, &mut at.0);
                    }
                    out.0.push(Thread { handle, id, held, me: id == me });
                }
                if done != NO_MORE {
                    return None;
                }
                if out.0.len() == before && (quiet || waits >= Stopped::WAITS) {
                    return Some(out);
                }
                // One that was in the middle of making another thread as it was told to stop makes it yet. That one is
                // on no list so far, and would run while all others stand still.
                quiet = !out.0.iter().any(|t| t.held && GetThreadContext(t.handle, &mut at.0) != 0
                    && (maker..maker + 0x20).contains(&(at.0.Rip as usize)) && !asleep(t.handle));
                if !quiet {
                    waits += 1;
                    Sleep(1);
                }
            }
        }
    }

    fn inside(&self, spans: &[(usize, usize)], out: &[bool], strict: bool) -> Option<usize> {
        let (first, last) = spans.iter().fold((usize::MAX, 0), |(a, b), (at, n)| (a.min(*at), b.max(at + n)));
        let find = |at: usize, from: usize| {
            let mut all = (first..last).contains(&at).then_some(0..spans.len())?;
            all.find(|i| !out[*i] && (spans[*i].0 + from..spans[*i].0 + spans[*i].1).contains(&at))
        };
        // SAFETY: plain data; the threads are stopped.
        unsafe {
            let mut c: Registers = std::mem::zeroed();
            c.0.ContextFlags = 0x10_0001; // CONTEXT_CONTROL
            self.0.iter().filter(|t| !t.me && WaitForSingleObject(t.handle, 0) != 0).find_map(|t| {
                let is = if t.held && GetThreadContext(t.handle, &mut c.0) != 0 {
                    find(c.0.Rip as usize, 0).or_else(|| on_stack(c.0.Rsp as usize, |v| find(v, 1)))
                } else {
                    Some(UNKNOWN)
                };
                is.filter(|i| strict || *i != UNKNOWN)
            })
        }
    }
}

#[cfg(windows)]
const UNKNOWN: usize = usize::MAX;

#[cfg(windows)]
fn on_stack(top: usize, find: impl Fn(usize) -> Option<usize>) -> Option<usize> {
    const MOST: usize = 1 << 20;
    // SAFETY: a question about an address, and checked copies of our own process's memory into our own.
    unsafe {
        let mut is: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        if VirtualQuery(top as _, &mut is, size_of::<MEMORY_BASIC_INFORMATION>()) == 0 || is.State != MEM_COMMIT {
            return Some(UNKNOWN);
        }
        let end = (is.BaseAddress as usize + is.RegionSize).min(top.saturating_add(MOST));
        let (mut at, mut words) = (top.next_multiple_of(8), [0usize; 512]);
        while at + 8 <= end {
            let n = ((end - at) / 8).min(words.len());
            if ReadProcessMemory(GetCurrentProcess(), at as _, words.as_mut_ptr().cast(), n * 8, std::ptr::null_mut()) == 0 {
                return Some(UNKNOWN);
            }
            if let Some(found) = words[..n].iter().find_map(|w| find(*w)) {
                return Some(found);
            }
            at += n * 8;
        }
    }
    None
}

#[cfg(windows)]
fn comes_back(code: &[u8]) -> bool {
    (0..code.len()).any(|i| {
        let long = match (code[i], code.get(i + 1)) {
            (0xE8, _) => 5,
            (0xFF, Some(m)) if m >> 3 & 7 == 2 => match m >> 6 {
                0 if m & 7 == 5 => 6,
                2 => 6,
                1 => 3,
                _ => 2,
            },
            _ => return false,
        };
        i + long < code.len()
    })
}

pub(crate) fn holds(at: usize, code: &[u8]) -> bool {
    let mut now = [0u8; 64];
    // SAFETY: a checked copy of our own process's memory into our own, which has the room.
    code.len() <= now.len()
        && unsafe { ReadProcessMemory(GetCurrentProcess(), at as _, now.as_mut_ptr().cast(), code.len(), std::ptr::null_mut()) } != 0
        && now[..code.len()] == *code
}

#[cfg(windows)]
impl Drop for Stopped {
    fn drop(&mut self) {
        for t in self.0.iter().rev() {
            // SAFETY: our own handles, resumed as often as stopped.
            unsafe {
                if t.held {
                    ResumeThread(t.handle);
                }
                CloseHandle(t.handle);
            }
        }
    }
}

/// Two that stop all other threads at once would stop each other, for good.
#[cfg(windows)]
static PUBLISHING: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(windows)]
fn publish(places: &[(usize, &[u8], usize)], with: &dyn Fn(usize) -> Vec<usize>) -> Result<Vec<bool>, &'static str> {
    let _one = PUBLISHING.lock().unwrap_or_else(|e| e.into_inner());
    let over: Vec<Vec<u8>> = places
        .iter()
        .map(|(_, was, to)| {
            let mut o = jump(*to).to_vec();
            o.resize(was.len(), 0x90);
            o
        })
        .collect();
    let spans: Vec<(usize, usize)> = places.iter().map(|p| (p.0, p.1.len())).collect();
    let with: Vec<Vec<usize>> = (0..places.len()).map(with).collect();
    let (mut out, mut olds, mut strict) = (vec![false; places.len()], vec![0; places.len()], true);
    let leave = |out: &mut [bool], i: usize| {
        out[i] = true;
        with[i].iter().for_each(|i| out[*i] = true);
    };
    for round in 0..100 {
        let stopped = Stopped::all().ok_or("the threads can't be listed")?;
        if let Some(busy) = stopped.inside(&spans, &out, strict) {
            drop(stopped);
            if round >= 25 && busy != UNKNOWN {
                leave(&mut out, busy);
            } else if round >= 25 {
                strict = false;
                (0..places.len()).filter(|i| comes_back(places[*i].1)).for_each(|i| leave(&mut out, i));
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            continue;
        }
        for (i, (at, was, _)) in places.iter().enumerate() {
            if !out[i] && !holds(*at, was) {
                leave(&mut out, i);
            }
        }
        let going = || spans.iter().zip(&over).enumerate().filter(|(i, _)| !out[*i]);
        // SAFETY: the bytes are those of the one build this is for, no thread is in them or comes back into
        // them, and all others stand still. Nothing here allocates.
        let good = unsafe {
            let ready = going().take_while(|(i, ((at, n), _))| VirtualProtect(*at as _, *n, PAGE_EXECUTE_READWRITE, &mut olds[*i]) != 0).count();
            let good = ready == going().count();
            if good {
                going().for_each(|(_, ((at, _), o))| std::ptr::copy_nonoverlapping(o.as_ptr(), *at as *mut u8, o.len()));
            }
            for i in (0..spans.len()).rev().filter(|i| !out[*i]).skip(going().count() - ready) {
                let ((at, n), mut now) = (spans[i], 0);
                VirtualProtect(at as _, n, olds[i], &mut now);
                FlushInstructionCache(GetCurrentProcess(), at as _, n);
            }
            good
        };
        drop(stopped);
        return if good { Ok(out.iter().map(|o| !o).collect()) } else { Err("the code couldn't be written") };
    }
    Err("the game kept running that code")
}

#[cfg(windows)]
fn works() -> &'static (Result<(), &'static str>, bool) {
    static WORKS: OnceLock<(Result<(), &'static str>, bool)> = OnceLock::new();
    WORKS.get_or_init(|| {
        if !crate::wine::on() {
            return (Ok(()), true);
        }
        let began = std::time::Instant::now();
        let r = (tried(), finds_back());
        crate::game::note(&format!("linux: a change to code of our own {}, the way out of framed code {}, {:.1} ms", r.0.err().unwrap_or("worked"), if r.1 { "is found" } else { "isn't found" }, began.elapsed().as_secs_f32() * 1000.0));
        r
    })
}

#[cfg(windows)]
fn tried() -> Result<(), &'static str> {
    const WAS: [u8; 16] = [0xB8, 1, 0, 0, 0, 0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC];
    const NEW: [u8; 6] = [0xB8, 2, 0, 0, 0, 0xC3];
    let site = |code: &[u8]| Site { at: 0, expect: &[], code: code.to_vec(), out: Vec::new(), framed: 0 };
    let to = memory().and_then(|at| lay(at, &[site(&WAS), site(&NEW)])).ok_or("couldn't be made")?;
    // SAFETY: the code just made, called as it is written, before and after.
    let ask = || unsafe { std::mem::transmute::<usize, extern "win64" fn() -> u32>(std::hint::black_box(to[0]))() };
    if ask() != 1 {
        return Err("couldn't be run");
    }
    match publish(&[(to[0], &WAS, to[1])], &|_| Vec::new())?[..] {
        [true] if ask() == 2 => Ok(()),
        _ => Err("didn't take"),
    }
}

#[cfg(windows)]
fn finds_back() -> bool {
    let code = vec![0x56, 0x48, 0x83, 0xEC, 0x50, 0x90, 0x48, 0x83, 0xC4, 0x50, 0x5E, 0xC3];
    let site = Site { at: 0, expect: &[], framed: code.len(), code, out: Vec::new() };
    let Some(at) = memory() else { return false };
    let Some(to) = lay(at, &[site]).map(|to| to[0]) else { return false };
    let mut stack = [0u64; 32];
    (stack[10], stack[11]) = (0x1234, 0x5678);
    // SAFETY: the system's own questions; the registers are a copy of ours, the stack is the one above.
    unsafe {
        let (mut base, inside) = (0u64, to as u64 + 5);
        let entry = RtlLookupFunctionEntry(inside, &mut base, std::ptr::null_mut());
        if entry.is_null() || base != at as u64 {
            return false;
        }
        let mut r: Box<Registers> = Box::new(std::mem::zeroed());
        let top = stack.as_ptr() as u64;
        (r.0.Rip, r.0.Rsp) = (inside, top);
        let (mut data, mut frame) = (std::ptr::null_mut(), 0u64);
        RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, inside, entry, &mut r.0, &mut data, &mut frame, std::ptr::null_mut());
        (r.0.Rip, r.0.Rsi, r.0.Rsp) == (0x5678, 0x1234, top + 0x60)
    }
}

pub fn start(log: &crate::link::Log) {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if ONCE.swap(true, Relaxed) {
        return;
    }
    let Some(base) = crate::world::base() else { return log("guards: another build of the game, none put in") };
    let Some(at) = memory() else { return log("guards: no memory, none put in") };
    let (change, back) = works();
    if let Err(why) = change {
        return log(&format!("guards: none put in: a change to code of our own {why} here"));
    }
    let mut sites = sites(base, at + CODE);
    let unsure: Vec<bool> = sites.iter().map(|s| s.framed != 0 && !back).collect();
    sites.iter_mut().zip(&unsure).filter(|(_, u)| **u).for_each(|(s, _)| s.framed = 0);
    let Some(to) = lay(at, &sites) else { return log("guards: the code couldn't be made, none put in") };
    let mut fine: Vec<bool> = sites.iter().zip(&unsure).map(|(s, unsure)| !unsure && s.as_expected()).collect();
    for n in 0..fine.len() {
        if !fine[n] {
            more::with(n).iter().for_each(|m| fine[*m] = false);
        }
    }
    let (mut places, mut which) = (Vec::new(), Vec::new());
    for (n, (s, to)) in sites.iter().zip(to).enumerate() {
        if fine[n] {
            places.push((s.at, s.expect, to));
            which.push(n);
        } else if unsure[n] {
            log(&format!("guards: {} left alone: the system doesn't find its way out of it here", NAMES[n]));
        } else {
            log(&format!("guards: {} left alone: the game's code there, or for one it needs, isn't as expected", NAMES[n]));
        }
    }
    let with = |i: usize| more::with(which[i]).iter().filter_map(|n| which.iter().position(|w| w == n)).collect();
    let began = std::time::Instant::now();
    match publish(&places, &with) {
        Ok(put) => {
            let took = began.elapsed().as_secs_f32() * 1000.0;
            DATA.store(at + CODE, Relaxed);
            which.iter().zip(&put).filter(|(_, put)| **put).for_each(|(n, _)| went_in(*n));
            for (n, _) in which.iter().zip(&put).filter(|(_, put)| !**put) {
                log(&format!("guards: {} left alone: the game kept running that code, or it changed", NAMES[*n]));
            }
            log(&format!("guards: {} of {} in, after {took:.1} ms", put.iter().filter(|put| **put).count(), NAMES.len()));
        }
        Err(why) => log(&format!("guards: not in: {why}")),
    }
}

pub fn has(name: &str) -> bool {
    NAMES.iter().position(|n| *n == name).is_some_and(is_in)
}

/// The first bytes of a function of the game's that is hooked, and a jump to where it goes on after them.
pub fn beginning(is: &[u8], on: usize) -> Option<usize> {
    let code = [is, &jump(on)].concat();
    lay(memory()?, &[Site { at: 0, expect: &[], code, out: Vec::new(), framed: 0 }]).map(|to| to[0])
}

pub fn hook(at: usize, was: &[u8], to: usize) -> Result<(), &'static str> {
    works().0?;
    match publish(&[(at, was, to)], &|_| Vec::new())?[..] {
        [true] => Ok(()),
        _ => Err("the game kept running that code, or it changed"),
    }
}

pub fn full_speed(on: bool) {
    static SLOW: AtomicBool = AtomicBool::new(false);
    let data = DATA.load(Relaxed);
    if data != 0 {
        // SAFETY: our own page; the hooks read this one byte.
        unsafe { ((data + KEEP) as *mut u8).write_volatile(on.into()) };
    }
    if !on {
        return;
    }
    // The three speeds without a hook, and anything set before this began (as VI:MP does, slowmo.h).
    let Some(base) = crate::world::base().filter(|_| is_in(SCRIPTS)) else { return crate::game::normal_speed() };
    let Some([now]) = crate::world::read::<1>(base + SPEED_NOW).map(|v| v.map(f32::from_bits)) else { return };
    if !(0.001..0.99).contains(&now) {
        SLOW.store(false, Relaxed);
        return;
    }
    let Some(all) = crate::world::read::<7>(base + SPEEDS).map(|v| v.map(f32::from_bits)) else { return };
    if !SLOW.swap(true, Relaxed) {
        crate::game::note(&format!("time: the game slowed to {now:.2} (its seven speeds {all:.2?}), put back"));
    }
    for (i, s) in all.into_iter().enumerate() {
        if s > 0.001 && s < 0.999 {
            // SAFETY: one of the seven, in the game's own writable data in the one build this is for.
            unsafe { ((base + SPEEDS + i * 4) as *mut f32).write_volatile(1.0) };
        }
    }
    crate::game::normal_speed();
}

pub fn friend(who: crate::link::Id, body: Option<usize>, gun: Option<usize>) -> bool {
    let (data, slot) = (DATA.load(Relaxed), usize::from(who));
    if data == 0 || slot >= SLOTS {
        return false;
    }
    write_slot(data, slot, body, gun);
    is_in(SHOW_GUNS) && is_in(HAS_ROUNDS)
}

pub fn others(bodies: &[usize]) {
    let data = DATA.load(Relaxed);
    if data == 0 {
        return;
    }
    for slot in 1..SLOTS {
        write_slot(data, slot, bodies.get(slot - 1).copied(), None);
    }
}
pub fn no_friends() {
    others(&[]);
    friend(0, None, None);
}

fn write_slot(data: usize, slot: usize, body: Option<usize>, gun: Option<usize>) {
    for (at, is) in [(FRIEND, body), (GUN, gun)] {
        let at = at + slot * 8;
        // SAFETY: our own page, on borders of eight; the code only compares with these.
        unsafe { ((data + at) as *mut usize).write_volatile(is.unwrap_or(0)) };
    }
}

pub fn line() -> String {
    let data = DATA.load(Relaxed);
    if data == 0 {
        return "guards: not in".into();
    }
    // SAFETY: our own page, counted up by the guards.
    let n = |i: usize| unsafe { ((data + COUNTS + i * 4) as *const u32).read_volatile() };
    let all: Vec<String> = NAMES.iter().enumerate().filter(|(i, _)| n(*i) != 0).map(|(i, name)| format!("{name} {}", n(i))).collect();
    if all.is_empty() { "guards: not needed yet".into() } else { format!("guards needed: {}", all.join(", ")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's code finds the number of its thread at gs:[48h]. In the game Pengvin sees to that, here nobody would.
    #[cfg(not(windows))]
    pub(super) fn as_a_thread_of_the_game() {
        const ARCH_SET_GS: i32 = 0x1001;
        thread_local!(static BLOCK: [u64; 64] = {
            // SAFETY: a plain question.
            std::array::from_fn(|i| if i == 0x48 / 8 { unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }.into() } else { 0 })
        });
        // SAFETY: only this thread's gs, which nothing else on Linux uses; the block lasts as long as the thread.
        BLOCK.with(|b| assert_eq!(unsafe { libc::syscall(libc::SYS_arch_prctl, ARCH_SET_GS, b.as_ptr()) }, 0));
    }
    #[cfg(windows)]
    pub(super) fn as_a_thread_of_the_game() {}

    pub(super) fn made(make: impl Fn(usize) -> Vec<u8>) -> (usize, usize) {
        as_a_thread_of_the_game();
        let at = memory().unwrap();
        let s = Site { at: 0, expect: &[], code: make(at + CODE), out: Vec::new(), framed: 0 };
        (lay(at, &[s]).unwrap()[0], at + CODE)
    }
    pub(super) fn counted(data: usize, n: usize) -> u32 {
        // SAFETY: a page `made` handed over.
        unsafe { ((data + COUNTS + n * 4) as *const u32).read_volatile() }
    }
    fn put(places: &[(usize, &[u8], usize)], with: &dyn Fn(usize) -> Vec<usize>) -> Result<Vec<bool>, &'static str> {
        let _held = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        publish(places, with)
    }
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[test]
    fn a_hook_that_did_not_go_in_is_an_error() {
        const WAS: [u8; 16] = [0xB8, 1, 0, 0, 0, 0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC];
        let (at, to) = (made(|_| WAS.to_vec()).0, out(2, &[0xC3]));
        // SAFETY: the code just made, called as it is written.
        let ask = || unsafe { std::mem::transmute::<usize, extern "win64" fn() -> u32>(std::hint::black_box(at))() };
        let _held = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        assert!(hook(at, &[0x90; 16], to).is_err(), "other bytes are there");
        assert_eq!(ask(), 1);
        assert_eq!((hook(at, &WAS, to), ask()), (Ok(()), 2));
    }
    #[cfg(windows)]
    #[test]
    fn what_is_tried_first_under_wine_works_here() {
        let _held = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!((tried(), finds_back()), (Ok(()), true));
        assert_eq!(*works(), (Ok(()), true));
    }
    fn alone(_: usize) -> Vec<usize> {
        Vec::new()
    }
    fn keep(data: usize, on: u8) {
        // SAFETY: as above.
        unsafe { ((data + KEEP) as *mut u8).write_volatile(on) }
    }
    fn out(n: u8, rest: &'static [u8]) -> usize {
        made(|_| [&[0xB8, n, 0, 0, 0], rest].concat()).0
    }

    #[test]
    fn a_getter_without_an_object_gives_nought() {
        let (at, data) = made(|d| getter(d, 0));
        // SAFETY: the code just made, called as it is written.
        let get: extern "win64" fn(*const u64) -> f32 = unsafe { std::mem::transmute(at) };
        let mut inner = [0f32; 32];
        inner[16] = 2.5; // +40h
        let mut o = [0u64; 16];
        o[13] = std::hint::black_box(&inner).as_ptr() as u64; // +68h
        assert_eq!((get(std::hint::black_box(&o).as_ptr()), counted(data, 0)), (2.5, 0));
        o[13] = 0;
        assert_eq!((get(std::hint::black_box(&o).as_ptr()), get(std::ptr::null()), counted(data, 0)), (0.0, 0.0, 2));
    }

    #[test]
    fn only_the_friends_guns_are_shown_and_only_theirs_never_runs_out() {
        let own = made(|_| vec![0xB8, 7, 0, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5F, 0x5E, 0x41, 0x5E, 0xC3]).0;
        let (at, data) = made(|d| shown(d, SHOW_GUNS, own));
        // SAFETY: as above.
        let ask: extern "win64" fn(usize, u32, usize) -> u32 = unsafe { std::mem::transmute(at) };
        // SAFETY: a page `made` handed over.
        let set = |data: usize, what: usize, to: usize| unsafe { ((data + what) as *mut usize).write_volatile(to) };
        assert_eq!((ask(0x5000, 9, 1), ask(0, 9, 1)), (7, 7));
        set(data, FRIEND, 0x5000);
        assert_eq!([2, 3, 9, 13].map(|p| ask(0x5000, p, 1)), [1; 4]);
        assert_eq!([0, 1, 14, 17, u32::MAX].map(|p| ask(0x5000, p, 1)), [7; 5]);
        assert_eq!((ask(0x5010, 9, 1), counted(data, SHOW_GUNS)), (7, 4));
        set(data, FRIEND + 5 * 8, 0x5010);
        set(data, FRIEND + 2 * 8, 0x5020);
        assert_eq!([0x5000, 0x5010, 0x5020].map(|e| ask(e, 9, 1)), [1; 3]);
        assert_eq!((ask(0x5030, 9, 1), ask(0, 9, 1), counted(data, SHOW_GUNS)), (7, 7, 7));

        let own = made(|_| vec![0xB8, 7, 0, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5D, 0x5F, 0x5E, 0xC3]).0;
        let (at, data) = made(|d| rounds(d, HAS_ROUNDS, own));
        // SAFETY: as above.
        let ask: extern "win64" fn(*const u64, usize) -> u32 = unsafe { std::mem::transmute(at) };
        let gun = thing(&[]);
        assert_eq!(ask(gun.as_ptr(), 0), 7);
        set(data, GUN, gun.as_ptr() as usize);
        assert_eq!((ask(gun.as_ptr(), 0), ask(thing(&[]).as_ptr(), 0), counted(data, HAS_ROUNDS)), (1, 7, 1));
        let theirs = thing(&[]);
        set(data, GUN + 4 * 8, theirs.as_ptr() as usize);
        assert_eq!((ask(theirs.as_ptr(), 0), ask(thing(&[]).as_ptr(), 0), counted(data, HAS_ROUNDS)), (1, 7, 2));
    }

    #[test]
    fn a_part_that_is_gone_is_passed_over() {
        let rest = out(7, &[0xC3]);
        let (at, data) = made(|d| part(d, 1, &[0x90, 0x90], rest));
        // SAFETY: as above.
        let go: extern "win64" fn(*const u64) -> u32 = unsafe { std::mem::transmute(at) };
        let mut p = vec![0u64; 0x1190 / 8];
        assert_eq!((go(std::hint::black_box(&p).as_ptr()), counted(data, 1)), (0, 1));
        p[0x1180 / 8] = 1;
        assert_eq!((go(std::hint::black_box(&p).as_ptr()), counted(data, 1)), (7, 1));
    }

    #[test]
    fn the_list_walk_finishes_a_gone_entry_and_keeps_its_other_ways() {
        let (finished, next) = (out(1, &[0x41, 0x5C, 0x5F, 0xC3]), out(2, &[0x41, 0x5C, 0x5F, 0xC3]));
        let (at, data) = made(|d| [vec![0x57, 0x41, 0x54, 0x48, 0x89, 0xCF], walk(d, 3, finished, next)].concat());
        // SAFETY: as above.
        let go: extern "win64" fn(*const u64) -> u32 = unsafe { std::mem::transmute(at) };
        let entry = |flags: Option<u8>| {
            let inner = [flags.unwrap_or(0); 0x30];
            let e = [0u64, 0, if flags.is_some() { std::hint::black_box(&inner).as_ptr() as u64 } else { 0 }];
            go(std::hint::black_box(&e).as_ptr())
        };
        assert_eq!((entry(None), counted(data, 3)), (1, 1));
        assert_eq!((entry(Some(0)), entry(Some(0x80)), counted(data, 3)), (1, 2, 1));
    }

    #[test]
    fn a_rim_in_memory_used_again_is_left_alone() {
        let (back, end) = (out(1, &[0x41, 0x5E, 0x41, 0x5D, 0xC3]), out(2, &[0x41, 0x5E, 0x41, 0x5D, 0xC3]));
        let (at, data) = made(|d| [vec![0x41, 0x55, 0x41, 0x56, 0x49, 0x89, 0xCE, 0x49, 0x89, 0xD5], rim(d, 23, back, end)].concat());
        // SAFETY: as above.
        let go: extern "win64" fn(*const u64, u64) -> u32 = unsafe { std::mem::transmute(at) };
        let list = [0u64, 0x1000, 0x1004, 0];
        let mut car = [0u64; 16];
        assert_eq!((go(std::hint::black_box(&car).as_ptr(), 0), counted(data, 23)), (2, 1));
        car[14] = std::hint::black_box(&list).as_ptr() as u64; // +70h
        assert_eq!([0, 1, 2].map(|n| go(std::hint::black_box(&car).as_ptr(), n)), [1, 2, 2]);
        assert_eq!(counted(data, 23), 3);
    }

    #[test]
    fn one_whose_owner_is_gone_goes_the_way_of_one_without() {
        let look = made(|_| vec![0x8D, 0x04, 0x11, 0xC3]).0; // lea eax, [rcx+rdx]; ret
        let (back, _) = made(|_| vec![0x41, 0x5E, 0x41, 0x5D, 0xC3]);
        let (none, _) = made(|_| vec![0x0F, 0xB6, 0xC0, 0x01, 0xD0, 0x41, 0x5E, 0x41, 0x5D, 0xC3]);
        let (at, data) = made(|d| [vec![0x41, 0x55, 0x41, 0x56, 0x48, 0x89, 0xC8, 0x49, 0x89, 0xD5], owner(d, 24, look, back, none)].concat());
        // SAFETY: as above.
        let go: extern "win64" fn(*const u32, u64) -> u32 = unsafe { std::mem::transmute(at) };
        let piece = [100u32, 7];
        assert_eq!((go(std::hint::black_box(&piece).as_ptr(), 40), counted(data, 24)), (107, 0));
        assert_eq!((go(std::ptr::null(), 40), counted(data, 24)), (41, 1));
    }

    #[test]
    fn slower_speeds_are_kept_off_only_while_asked() {
        let (speed, flag): (*mut f32, *mut u32) = (Box::leak(Box::new(0.0)), Box::leak(Box::new(0)));
        let (back, _) = made(|_| vec![0x0F, 0x94, 0xC0, 0x0F, 0xB6, 0xC0, 0xC3]);
        let (at, data) = made(|d| stores(d, 6, 0, &[], speed as usize, Some(flag as usize), back));
        // SAFETY: as above.
        let set: extern "win64" fn(f32) -> u32 = unsafe { std::mem::transmute(at) };
        // SAFETY: leaked above.
        let now = || unsafe { speed.read_volatile() };
        assert_eq!((set(0.1), now(), counted(data, 6)), (1, 0.1, 0));
        keep(data, 1);
        assert_eq!((set(0.1), now(), counted(data, 6)), (1, 1.0, 1));
        assert_eq!((set(1.5), now(), counted(data, 6)), (1, 1.5, 1));
        // SAFETY: leaked above.
        unsafe { flag.write_volatile(3) };
        assert_eq!(set(0.3), 0);

        let (ret, _) = made(|_| vec![0x5E, 0xC3]); // pop rsi; ret
        let mut o = [0f32; 32];
        (o[23], o[1]) = (0.25, 0.5);
        for (x, n, first, want) in [(2u8, 8, &CAMERA[..5], 0.25f32), (1, 5, &EASES[..14], 0.75)] {
            let (at, data) = made(|d| {
                [vec![0x56, 0x48, 0x89, 0xCE, 0xC5, 0xF8, 0x28, 0xC2], stores(d, n, x, first, speed as usize, (x == 2).then_some(flag as usize), ret)].concat()
            });
            // SAFETY: as above.
            let go: extern "win64" fn(*const f32, f32, f32) = unsafe { std::mem::transmute(at) };
            go(std::hint::black_box(&o).as_ptr(), 1.0, 0.5);
            assert_eq!((now(), counted(data, n)), (want, 0));
            keep(data, 1);
            go(std::hint::black_box(&o).as_ptr(), 1.0, 0.5);
            assert_eq!((now(), counted(data, n)), (1.0, 1));
        }
    }

    #[test]
    fn the_opening_menu_slows_time_only_when_let() {
        let (speed, flag): (*mut f32, *mut u32) = (Box::leak(Box::new(0.0)), Box::leak(Box::new(0)));
        let (back, skip) = (out(1, &[0xC3]), out(2, &[0xC3]));
        let (at, data) = made(|d| opens(d, 4, speed as usize, flag as usize, back, skip));
        // SAFETY: as above.
        let go: extern "win64" fn() -> u32 = unsafe { std::mem::transmute(at) };
        // SAFETY: leaked above.
        let now = || unsafe { speed.read_volatile() };
        assert_eq!((go(), now()), (1, 0.1));
        keep(data, 1);
        assert_eq!((go(), now(), counted(data, 4)), (2, 1.0, 1));
    }

    pub(super) const SAVE: &[u8] = &[0x53, 0x56, 0x57, 0x55, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57];
    pub(super) const RESTORE: &[u8] = &[0x41, 0x5F, 0x41, 0x5E, 0x41, 0x5D, 0x41, 0x5C, 0x5D, 0x5F, 0x5E, 0x5B, 0xC3];
    fn end(first: &[u8]) -> usize {
        made(|_| [first, RESTORE].concat()).0
    }
    fn way(n: u8) -> usize {
        end(&[0xB8, n, 0, 0, 0])
    }
    type Go = extern "win64" fn(*const u64, *const u64) -> u64;
    fn go(setup: &[u8], make: impl Fn(usize) -> Vec<u8>) -> (Go, usize) {
        let (at, data) = made(|d| [SAVE, setup, &make(d)].concat());
        // SAFETY: the code just made, called as it is written.
        (unsafe { std::mem::transmute::<usize, Go>(at) }, data)
    }
    pub(super) fn thing(words: &[(usize, u64)]) -> Vec<u64> {
        let mut v = vec![0u64; 0x800 / 8];
        words.iter().for_each(|(at, w)| v[at / 8] = *w);
        std::hint::black_box(v)
    }
    const NONE: *const u64 = std::ptr::null();
    const RAX_IS_FIRST: &[u8] = &[0x48, 0x89, 0xC8];

    #[test]
    fn a_freed_helper_is_as_none() {
        let game = thing(&[]);
        let base = game.as_ptr() as usize;
        let list = |third: usize| {
            // SAFETY: ours; only this test looks at it.
            unsafe { ((base + 0x100 + 0x10) as *mut usize).write_volatile(third) };
        };
        let back = end(&[0x48, 0x29, 0xC8]);
        let (f, data) = go(&[0x48, 0x89, 0xCF], |d| helper(d, 27, base, 0x800, base + 0x200, back, way(9)));
        let ask = |of: usize| f(thing(&[(0, of as u64)]).as_ptr(), NONE);
        list(base + 0x240);
        assert_eq!((ask(base + 0x100), counted(data, 27)), (0x40, 0));
        list(base + 0x200);
        assert_eq!((ask(base + 0x100), counted(data, 27)), (0, 0));
        for third in [0, base - 8, base + 0x800] {
            list(third);
            assert_eq!(ask(base + 0x100), 9, "{third:x}");
        }
        list(base + 0x240);
        assert_eq!([0, base - 8, base + 0x800, usize::MAX].map(ask), [9; 4]);
        assert_eq!(counted(data, 27), 7);
    }

    #[test]
    fn aiming_without_a_gun_is_aiming_with_nothing() {
        let bits = end(&[0x40, 0x0F, 0xB6, 0xC5]);
        let (f, data) = go(&[RAX_IS_FIRST, &[0x48, 0x89, 0xD6]].concat(), |d| aim(d, 9, way(7), bits));
        let (gun, task) = (thing(&[(0xF8, 0x4000 << 32)]), thing(&[(0x70, 0xFF)]));
        assert_eq!((f(gun.as_ptr(), task.as_ptr()), counted(data, 9)), (7, 0));
        assert_eq!((f(NONE, task.as_ptr()), counted(data, 9)), (0xCF, 1));
    }

    #[test]
    fn questions_about_what_is_gone_are_answered_with_none() {
        let look = made(|_| vec![0x89, 0xD0, 0xC3]).0; // mov eax, edx; ret
        // What the game does there hands on what is in rax: nothing, or what was asked about would pass for an answer.
        let (f, data) = go(RAX_IS_FIRST, |d| entering(d, 10, look, end(&[]), end(&[])));
        let (a, bare) = (thing(&[(0x650, 1)]), thing(&[]));
        assert_eq!((f(a.as_ptr(), NONE), f(bare.as_ptr(), NONE), f(NONE, NONE), counted(data, 10)), (0x9D, 0, 0, 2));

        let (f, data) = go(RAX_IS_FIRST, |d| health(d, 11, way(1), way(2)));
        let whole = thing(&[(0x68, 1)]);
        let of = |p: &Vec<u64>| {
            let o = thing(&[(0x20, p.as_ptr() as u64)]);
            f(o.as_ptr(), NONE)
        };
        assert_eq!((of(&whole), of(&bare), counted(data, 11)), (1, 2, 0));
        assert_eq!((f(bare.as_ptr(), NONE), f(NONE, NONE), counted(data, 11)), (2, 2, 2));
    }

    #[test]
    fn a_part_whose_thing_went_goes_the_way_of_another_kind() {
        let on = thing(&[(0x98, 5 << 32), (0x30, 2)]);
        let (part, bare) = (thing(&[(0x110, on.as_ptr() as u64)]), thing(&[]));
        let (f, data) = go(RAX_IS_FIRST, |d| part_link(d, 12, end(&[0x89, 0xC8]), way(2))); // mov eax, ecx
        assert_eq!((f(part.as_ptr(), NONE), f(bare.as_ptr(), NONE), counted(data, 12)), (5, 2, 1));

        let (f, data) = go(RAX_IS_FIRST, |d| part_kind(d, 13, way(1), way(2)));
        let unlike = thing(&[(0x110, bare.as_ptr() as u64)]);
        assert_eq!((f(part.as_ptr(), NONE), f(unlike.as_ptr(), NONE), counted(data, 13)), (1, 2, 0));
        assert_eq!((f(bare.as_ptr(), NONE), counted(data, 13)), (2, 1));

        let look = made(|_| vec![0x89, 0xC8, 0xC3]).0;
        let found = end(&[0x48, 0x89, 0xF8]);
        let (f, data) = go(&[0x48, 0x89, 0xCB], |d| part_near(d, 14, look, found, found));
        assert_eq!((f(on.as_ptr(), NONE), f(NONE, NONE), counted(data, 14)), (5, 0, 1));
    }

    #[test]
    fn what_is_held_is_taken_only_once() {
        let back = end(&[0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E]);
        let (f, _) = go(&[], |_| held(back));
        let o = thing(&[(0xC0, 77)]);
        assert_eq!((f(o.as_ptr(), NONE), f(o.as_ptr(), NONE)), (77, 0));
    }

    #[test]
    fn missing_pieces_and_lists_are_passed_over() {
        let (like, unlike) = (thing(&[(0x10, 8)]), thing(&[]));
        let in_a = |f: Go, at: usize, p: *const u64| {
            let o = thing(&[(at, p as u64)]);
            f(o.as_ptr(), NONE)
        };
        let (f, data) = go(&[0x45, 0x31, 0xFF], |d| piece(d, 16, way(1), way(2)));
        assert_eq!((in_a(f, 0, like.as_ptr()), in_a(f, 0, unlike.as_ptr()), counted(data, 16)), (1, 2, 0));
        assert_eq!((in_a(f, 0, NONE), counted(data, 16)), (2, 1));

        let (f, data) = go(RAX_IS_FIRST, |d| list(d, 17, end(&[0x48, 0x89, 0xE8]), way(2))); // mov rax, rbp
        let three = thing(&[(0, 3 << 32), (8, 9)]);
        assert_eq!((f(three.as_ptr(), NONE), f(unlike.as_ptr(), NONE), counted(data, 17)), (9, 2, 0));
        assert_eq!((f(NONE, NONE), counted(data, 17)), (2, 1));

        let (f, data) = go(&[0x48, 0x89, 0xCE, 0x41, 0xBF, 2, 0, 0, 0], |d| model_part(d, 18, end(&[]), way(2)));
        let model = thing(&[(0x18, 0x1000)]);
        assert_eq!((in_a(f, 0x30, model.as_ptr()), counted(data, 18)), (0x1360, 0));
        assert_eq!((in_a(f, 0x30, unlike.as_ptr()), in_a(f, 0x30, NONE), counted(data, 18)), (2, 2, 2));
    }

    #[test]
    fn a_linked_object_that_went_ends_the_update() {
        let method = made(|_| vec![0xB8, 6, 0, 0, 0, 0xC3]).0;
        let table = thing(&[(0xB0, method as u64)]);
        let o = thing(&[(0, table.as_ptr() as u64)]);
        let (back, gone) = (end(&[0x48, 0x83, 0xC4, 0x48]), end(&[0x48, 0x83, 0xC4, 0x48, 0xB8, 2, 0, 0, 0]));
        let (f, data) = go(&[0x48, 0x83, 0xEC, 0x48, 0x48, 0x89, 0xCE], |d| linked(d, 19, back, gone));
        let (on, off) = (thing(&[(0x780, o.as_ptr() as u64)]), thing(&[]));
        assert_eq!((f(on.as_ptr(), NONE), f(off.as_ptr(), NONE), counted(data, 19)), (6, 2, 1));
    }

    #[test]
    fn a_full_pool_gives_none_and_seating_waits_for_its_animation() {
        let n = |n: usize| std::ptr::without_provenance::<u64>(n);
        let (f, data) = go(RAX_IS_FIRST, |d| component(d, 20, end(&[0x48, 0x89, 0xD8]), way(2))); // mov rax, rbx
        let pool = thing(&[(0x28, 44)]);
        assert_eq!((f(n(5), pool.as_ptr()), counted(data, 20)), (44, 0));
        assert_eq!((f(n(0x1_FFFE), pool.as_ptr()), counted(data, 20)), (2, 1));

        let (f, data) = go(&[], |d| seating(d, 21, end(&[]), way(200), way(100)));
        let c = pool.as_ptr();
        assert_eq!([f(c, n(5)), f(c, n(0xFFFF_FFFF)), f(c, n(3)), f(c, n(4)), f(NONE, n(3)), counted(data, 21).into()], [5, 200, 100, 100, 100, 0]);
        assert_eq!((f(NONE, n(5)), counted(data, 21)), (200, 1));
    }

    #[test]
    fn only_the_crash_camera_is_kept_off_and_only_while_asked() {
        let (f, data) = go(&[0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6], |d| crash_camera(d, 22, way(1), way(2), way(3)));
        let (crash, other) = (thing(&[(0, CRASH.into())]), thing(&[(0, 5)]));
        let camera = |of: &Vec<u64>, flags: u64| thing(&[(0, of.as_ptr() as u64), (0x30, flags << 32)]);
        let plain = thing(&[]);
        let ask = |c: &Vec<u64>, d: &Vec<u64>| f(c.as_ptr(), d.as_ptr());
        assert_eq!((ask(&camera(&crash, 9), &plain), ask(&camera(&crash, 8), &plain), ask(&camera(&crash, 0), &plain)), (1, 3, 3));
        let c = camera(&crash, 8);
        assert_eq!(ask(&c, &thing(&[(0x290, c.as_ptr() as u64)])), 2);
        keep(data, 1);
        assert_eq!((ask(&camera(&crash, 9), &plain), counted(data, 22)), (3, 1));
        assert_eq!((ask(&camera(&crash, 9), &thing(&[(0x3F0, 4 << 48)])), ask(&camera(&other, 9), &plain), ask(&camera(&crash, 1), &plain)), (1, 1, 1));
        assert_eq!(counted(data, 22), 1);
    }

    // On Linux changes go in before any of the game runs, so no thread is ever stopped for one.
    #[cfg(windows)]
    #[test]
    fn code_is_changed_while_other_threads_run_it() {
        let (old, _) = made(|_| [vec![0xB8, 1, 0, 0, 0, 0xC3], vec![0xCC; 10]].concat());
        let new = out(2, &[0xC3]);
        // SAFETY: as above.
        let go: extern "win64" fn() -> u32 = unsafe { std::mem::transmute(old) };
        assert_eq!(go(), 1);
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let busy: Vec<_> = (0..3)
            .map(|_| {
                let stop = stop.clone();
                std::thread::spawn(move || {
                    while !stop.load(Relaxed) {
                        assert!(matches!(go(), 1 | 2))
                    }
                })
            })
            .collect();
        let was = crate::world::bytes(old, 16).unwrap();
        assert_eq!(put(&[(old, &was, new)], &alone).unwrap(), [true]);
        assert_eq!(go(), 2);
        stop.store(true, Relaxed);
        busy.into_iter().for_each(|b| b.join().unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn two_places_on_one_page_both_change_and_the_page_ends_as_it_was() {
        let one = vec![0xB8, 1, 0, 0, 0, 0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC];
        let at = made(|_| one.repeat(3)).0;
        let new = out(2, &[0xC3]);
        let places: Vec<_> = (0..3).map(|i| (at + i * 16, &one[..], new)).collect();
        assert_eq!(put(&places, &alone).unwrap(), [true; 3]);
        // SAFETY: the code just made, called as it is written; and a question about its page.
        unsafe {
            assert!((0..3).all(|i| std::mem::transmute::<usize, extern "win64" fn() -> u32>(at + i * 16)() == 2));
            let mut is: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            VirtualQuery(at as _, &mut is, size_of::<MEMORY_BASIC_INFORMATION>());
            assert_eq!(is.Protect, PAGE_EXECUTE_READ);
        }
    }

    #[test]
    fn code_changed_by_someone_else_meanwhile_is_left_alone_with_what_needs_it() {
        let one = vec![0xB8, 1, 0, 0, 0, 0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC];
        let at = made(|_| one.repeat(3)).0;
        let mut seen = one.clone();
        seen[1] = 3;
        let new = out(2, &[0xC3]);
        let places = [(at, &one[..], new), (at + 16, &seen[..], new), (at + 32, &one[..], new)];
        assert_eq!(put(&places, &|i| if i == 1 { vec![2] } else { Vec::new() }).unwrap(), [true, false, false]);
        assert_eq!(crate::world::bytes(at + 16, 32).unwrap(), one.repeat(2));
    }

    #[cfg(windows)]
    #[test]
    fn a_thread_told_to_stop_is_known_to_stand_still() {
        assert!(maker() != 0);
        let _held = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let one = std::thread::spawn({ let stop = stop.clone(); move || while !stop.load(Relaxed) { std::hint::spin_loop() } });
        let handle = std::os::windows::io::AsRawHandle::as_raw_handle(&one) as HANDLE;
        assert!(!asleep(handle), "it runs");
        // SAFETY: our own thread, which holds nothing, stopped for a moment.
        unsafe {
            SuspendThread(handle);
            let began = std::time::Instant::now();
            while !asleep(handle) {
                assert!(began.elapsed().as_secs() < 5, "never known to stand still");
                Sleep(1);
            }
            ResumeThread(handle);
        }
        stop.store(true, Relaxed);
        one.join().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn threads_made_while_others_are_being_stopped_stop_too() {
        static RAN: AtomicUsize = AtomicUsize::new(0);
        static DONE: AtomicBool = AtomicBool::new(false);
        fn go() {
            RAN.fetch_add(1, Relaxed);
            if !DONE.load(Relaxed) {
                std::thread::spawn(go);
            }
        }
        (0..4).for_each(|_| drop(std::thread::spawn(go)));
        let _held = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..50 {
            let stopped = Stopped::all().unwrap();
            let before = RAN.load(Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(2));
            let after = RAN.load(Relaxed);
            drop(stopped);
            assert_eq!(before, after);
            std::thread::yield_now();
        }
        DONE.store(true, Relaxed);
        assert!(RAN.load(Relaxed) > 50);
    }

    #[cfg(windows)]
    #[test]
    fn only_code_with_a_call_in_its_middle_may_be_come_back_into() {
        let all: Vec<usize> = sites(0, 0x5000).iter().enumerate().filter(|(_, s)| comes_back(s.expect)).map(|(n, _)| n).collect();
        assert_eq!(all.iter().map(|n| NAMES[*n]).collect::<Vec<_>>(), ["part near", "wheel rim", "late handle", "events in use", "after a wheel rim",
            "own character gone", "part's owner", "shared thing", "shared thing hung on", "free place"]);
    }

    #[cfg(windows)]
    #[test]
    fn code_a_thread_comes_back_into_is_left_alone_until_it_has() {
        static WAIT: AtomicUsize = AtomicUsize::new(0);
        extern "win64" fn wait() {
            WAIT.store(1, Relaxed);
            while WAIT.load(Relaxed) == 1 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        let mut c = Code(vec![0x48, 0x83, 0xEC, 0x28]);
        c.call(wait as *const () as usize).put(&[0xB8, 1, 0, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0xC3]);
        let old = made(|_| c.0.clone()).0;
        let other = out(1, &[0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC]);
        let new = out(2, &[0xC3]);
        // SAFETY: the code just made, called as it is written.
        let [go, plain] = [old, other].map(|f| unsafe { std::mem::transmute::<usize, extern "win64" fn() -> u32>(f) });
        let waiting = std::thread::spawn(move || go());
        while WAIT.load(Relaxed) == 0 {
            std::thread::yield_now();
        }
        let (was, theirs) = (crate::world::bytes(old, 20).unwrap(), crate::world::bytes(other, 15).unwrap());
        assert_eq!(put(&[(old, &was, new), (other, &theirs, new)], &alone).unwrap(), [false, true]);
        assert_eq!((crate::world::bytes(old, 20).unwrap(), plain()), (was.clone(), 2));
        let third = out(1, &[0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC]);
        let fourth = out(1, &[0xC3, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC]);
        assert_eq!(put(&[(third, &theirs, new), (old, &was, new), (fourth, &theirs, new)], &|_| vec![0, 1, 2]).unwrap(), [false; 3]);
        assert_eq!([third, fourth].map(|f| crate::world::bytes(f, 15).unwrap()), [theirs.clone(), theirs]);
        WAIT.store(2, Relaxed);
        assert_eq!(waiting.join().unwrap(), 1);
        assert_eq!((put(&[(old, &was, new)], &alone).unwrap(), go()), (vec![true], 2));
    }

    #[test]
    fn a_place_past_the_sixty_fourth_has_its_own_mark() {
        assert!([63, 64, 190, 191].iter().all(|n| !is_in(*n)));
        went_in(190);
        assert_eq!([62, 63, 64, 190, 191].map(is_in), [false, false, false, true, false]);
        assert!(NAMES.len() <= 190);
    }

    #[test]
    fn no_two_of_them_lie_over_each_other() {
        let mut all: Vec<_> = sites(0, 0x5000).iter().enumerate().map(|(n, s)| (s.at, s.at + s.expect.len(), NAMES[n])).collect();
        all.sort();
        all.windows(2).for_each(|w| assert!(w[0].1 <= w[1].0, "{:?}", w));
    }

    #[test]
    fn all_of_them_can_really_be_laid_out() {
        let at = memory().unwrap();
        let s = sites(0x1_4000_0000, at + CODE);
        let n: usize = s.iter().map(|s| s.code.len().next_multiple_of(16)).sum();
        println!("{} places take {n} of {CODE} bytes, {} with a frame", s.len(), s.iter().filter(|s| s.framed != 0).count());
        assert_eq!(lay(at, &s).map(|v| v.len()), Some(NAMES.len()), "{n} of {CODE}");
    }

    #[test]
    fn every_place_has_room_for_the_jump_and_all_fit_the_page() {
        let s = sites(0x1_4000_0000, 0x5000);
        assert!(s.iter().all(|s| s.expect.len() >= 14));
        assert_eq!((s.len(), NAMES[SCRIPTS]), (NAMES.len(), "scripts"));
        assert!(COUNTS >= usize::from(ONE) + 4 && COUNTS + NAMES.len() * 4 <= KEEP);
        assert_eq!((NAMES[SHOW_GUNS], NAMES[HAS_ROUNDS], s[SHOW_GUNS].at, s[HAS_ROUNDS].at), ("guns shown", "friend's rounds", 0x1_4255_FD10, 0x1_450A_AFB0));
        assert!(s.iter().map(|s| s.code.len().next_multiple_of(16)).sum::<usize>() < CODE);
    }
}
