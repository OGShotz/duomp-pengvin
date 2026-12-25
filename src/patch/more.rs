//! Guards for a busy world: many people and cars made, moved and taken away at once, by several threads of
//! the game's. Xbox 1.0.2.1 only, put in by [`super::start`] with the others.
//!
//! The places and what goes wrong there are from FasterMP (crashfix.rs and native_guards.rs,
//! https://github.com/traidy2222/FasterMP, GPL-3.0-or-later). Each was read again in the game's own code; where
//! ours does something else than theirs, it says so.

use super::{Code, LOCKS, Site, jump};

const FLIP: usize = 28;
const CONTACTS: usize = 29;
const OWNER_JOB: usize = 30;
const OWNER_READ: usize = 31;
const RECORD: usize = 32;
const HANDLE: usize = 33;
const RANK: usize = 34;
const TASK: usize = 35;
const TWIN: usize = 36;
const CLONE: usize = 37;
const OWNER_WRITE: usize = 38;
const OWNER_CLEAN: usize = 39;
const OWNER_WALK: usize = 40;
const OWNER_WALK_2: usize = 41;
const HANDLE_KIND: usize = 42;
const HANDLE_PART: usize = 43;

pub(super) fn with(n: usize) -> &'static [usize] {
    match n {
        OWNER_JOB | OWNER_READ | OWNER_WRITE => &[OWNER_JOB, OWNER_READ, OWNER_WRITE, OWNER_CLEAN, OWNER_WALK, OWNER_WALK_2],
        _ => match super::events::with(n) {
            [] => match super::outline::with(n) {
                [] => super::known::with(n),
                both => both,
            },
            both => both,
        },
    }
}

pub(super) const STOP: usize = 0x21B_9C40;
pub(super) const PURE: usize = 0x5F4_0510;
pub(super) const TEXT: (usize, u32) = (0x1000, 0x5F3_F966);
pub(super) const LISTS: (usize, u32) = (0x5F4_1000, 0x8A_0BFC);

const CONTACT_LOCKS: usize = 64;

const FLIP_IS: [u8; 17] = [0x48, 0x8B, 0x4E, 0x18, 0x48, 0x85, 0xC9, 0x74, 0x0A, 0x48, 0x8B, 0x01, 0xBA, 1, 0, 0, 0];
pub(super) fn flip(data: usize, n: usize, stops: [usize; 2], back: usize, after: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&FLIP_IS[..7]); // mov rcx, [rsi+18h]; test rcx, rcx
    let none = c.hop(0x74);
    c.put(&FLIP_IS[9..12]); // mov rax, [rcx]
    let gone = stops.map(|stop| {
        c.put(&[0x49, 0xB8]).put(&stop.to_le_bytes()).put(&[0x4C, 0x39, 0x00]); // mov r8, stop; cmp [rax], r8
        c.hop(0x74)
    });
    c.put(&FLIP_IS[12..]).put(&jump(back)); // mov edx, 1
    gone.into_iter().for_each(|g| c.land(g));
    c.count(data, n);
    c.land(none);
    c.put(&jump(after));
    c.0
}

const WRAP: [u8; 8] = [0x56, 0x48, 0x83, 0xEC, 0x50, 0x48, 0x89, 0xCE];

const LOOKS: u32 = 1400;
const YIELDS: u32 = 500;
const SLEEPS: u8 = 100;

impl Code {
    fn again(&mut self, op: u8, to: usize) {
        let far = self.0.len() + 2 - to;
        assert!(far <= 0x80);
        self.put(&[op, (far as u8).wrapping_neg()]);
    }
    fn take(&mut self, data: usize, n: usize, sleep: usize) {
        const TRY: [u8; 7] = [0x31, 0xC0, 0xF0, 0x49, 0x0F, 0xB1, 0x12]; // xor eax, eax; lock cmpxchg [r10], rdx
        self.put(&[0x4C, 0x89, 0x54, 0x24, 0x20, 0xC7, 0x44, 0x24, 0x28]).put(&LOOKS.to_le_bytes()); // mov [rsp+20h], r10; mov dword [rsp+28h], LOOKS
        self.put(&[0x0F, 0x31, 0x48, 0xC1, 0xE0, 32]); // rdtsc; shl rax, 32
        self.put(&[0x65, 0x8B, 0x14, 0x25, 0x48, 0, 0, 0]); // mov edx, gs:[48h]
        self.put(&[0x48, 0x09, 0xC2, 0x48, 0x89, 0x54, 0x24, 0x30]); // or rdx, rax; mov [rsp+30h], rdx
        self.put(&TRY);
        let at_once = self.hop(0x74);
        self.count(data, n);
        let look = self.0.len();
        self.put(&[0xF3, 0x90, 0x49, 0x83, 0x3A, 0]); // pause; cmp qword [r10], 0
        let held = self.hop(0x75);
        self.put(&TRY);
        let ours = self.hop(0x74);
        self.land(held);
        self.put(&[0xFF, 0x4C, 0x24, 0x28]); // dec dword [rsp+28h]
        let broken = self.hop(0x74);
        self.put(&[0x81, 0x7C, 0x24, 0x28]).put(&YIELDS.to_le_bytes()); // cmp dword [rsp+28h], YIELDS
        self.again(0x7F, look); // jg
        self.put(&[0x31, 0xC9, 0x83, 0x7C, 0x24, 0x28, SLEEPS, 0x0F, 0x9E, 0xC1]).call(sleep);
        self.put(&[0x4C, 0x8B, 0x54, 0x24, 0x20, 0x48, 0x8B, 0x54, 0x24, 0x30]); // mov r10, [rsp+20h]; mov rdx, [rsp+30h]
        self.again(0xEB, look);
        self.land(broken);
        self.put(&[0x49, 0x87, 0x12]); // xchg [r10], rdx
        [at_once, ours].into_iter().for_each(|h| self.land(h));
    }
    fn give(&mut self) {
        self.put(&[0x48, 0x89, 0xC1, 0x4C, 0x8B, 0x54, 0x24, 0x20, 0x48, 0x8B, 0x44, 0x24, 0x30]);
        self.put(&[0x31, 0xD2, 0xF0, 0x49, 0x0F, 0xB1, 0x12, 0x48, 0x89, 0xC8]);
    }
    fn unwrap(&mut self) {
        self.put(&[0x48, 0x83, 0xC4, 0x50, 0x5E, 0xC3]);
    }
    fn near(&mut self) -> usize {
        self.put(&[0xE8, 0, 0, 0, 0]);
        self.0.len()
    }
    fn here(&mut self, call: usize) {
        let far = (self.0.len() - call) as u32;
        self.0[call - 4..call].copy_from_slice(&far.to_le_bytes());
    }
}

/// A list of what something touches is given back: its search is called off (twice), then the list is emptied
/// and freed. Two threads at one list, as when a script moves someone, freed it twice or emptied what the
/// other had just freed. They take turns now, and the later one finds nothing left to do.
///
/// FasterMP holds its lock through the calling off too. That waits for locks of the game's own, whose holders
/// may want ours: each would wait until ours gives up. Ours is held only from there on (`free`, in the middle of
/// the game's function), where nothing but the game's memory is asked for. A list with nothing to free, the
/// usual case, takes no lock at all.
const CONTACTS_IS: [u8; 16] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0x8B, 0x49, 0x18, 0xE8, 0x40, 0, 2, 0];
fn contacts(data: usize, n: usize, call_off: usize, free: usize, sleep: usize) -> (Vec<u8>, usize) {
    let mut c = Code(WRAP.to_vec());
    c.put(&CONTACTS_IS[8..11]).call(call_off); // mov ecx, [rcx+18h]
    c.put(&[0x80, 0x7E, 0x24, 1]); // cmp byte [rsi+24h], 1
    let some = c.hop(0x74);
    c.unwrap();
    c.land(some);
    c.put(&[0x8B, 0x4E, 0x18]).call(call_off); // mov ecx, [rsi+18h]
    c.put(&[0x69, 0xC6, 0xB1, 0x79, 0x37, 0x9E, 0xC1, 0xE8, 26]);
    c.put(&[0x49, 0xBA]).put(&(data + LOCKS).to_le_bytes()).put(&[0x4D, 0x8D, 0x14, 0xC2]); // mov r10, locks; lea r10, [r10+rax*8]
    c.take(data, n, sleep);
    c.put(&[0x80, 0x7E, 0x24, 1]);
    let done = c.hop(0x75);
    let inner = c.near();
    c.land(done);
    c.give();
    c.unwrap();
    let framed = c.0.len();
    c.here(inner);
    c.put(&CONTACTS_IS[..5]).put(&jump(free)); // push rsi; sub rsp, 20h: the frame the game's function has there
    (c.0, framed)
}

/// Whoever carries or touches others (a car, for those in it) keeps a map of them. One job of the game's adds to
/// it, a second takes out of it and a third writes into it, and with many people about two of them were at one
/// map at once: one made it larger while the other read the old one (title+1B392D5, the commonest crash of
/// FasterMP with 3 players and more), or both freed the old one. FasterMP has the first two take turns; the
/// third wrote into what had just been freed all the same. They run one at a time now, whichever map it is, as
/// that is only known in their middle.
///
/// Three more use the maps outside those jobs and share the lock: what takes out all that has gone when an
/// owner is set up anew or ends, and the two that walk a map to see whether anyone in it is still busy (their
/// answer is a yes or no, nothing of the map's). Nothing any of the six calls waits for anything but the game's
/// memory, takes a lock, or comes back here. Not covered: an owner's maps being made in another number, for
/// another model (3D5B4F0 and 3D5BC90), which does much more than that.
const JOB_IS: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x8B, 0x51, 4];
const READ_IS: [u8; 16] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x11, 0x48, 0x81, 0xFA, 0xFF, 0xFF, 1, 0];
const WRITE_IS: [u8; 17] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x51, 4, 0x48, 0x81, 0xFA, 0xFF, 0xFF, 1, 0];
const CLEAN_IS: [u8; 14] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20];
const WALK_IS: [u8; 14] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x31, 0xFF];
const WALK_2_IS: [u8; 19] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x98, 0, 0, 0];
fn in_turn(data: usize, n: usize, first: &[u8], back: usize, sleep: usize) -> (Vec<u8>, usize) {
    let mut c = Code(WRAP.to_vec());
    c.put(&[0x48, 0x89, 0x54, 0x24, 0x38, 0x4C, 0x89, 0x44, 0x24, 0x40]); // mov [rsp+38h], rdx; mov [rsp+40h], r8
    c.put(&[0x49, 0xBA]).put(&(data + LOCKS + CONTACT_LOCKS * 8).to_le_bytes()); // mov r10, lock
    c.take(data, n, sleep);
    c.put(&[0x48, 0x89, 0xF1, 0x48, 0x8B, 0x54, 0x24, 0x38, 0x4C, 0x8B, 0x44, 0x24, 0x40]);
    let inner = c.near();
    c.give();
    c.unwrap();
    let framed = c.0.len();
    c.here(inner);
    c.put(first).put(&jump(back));
    (c.0, framed)
}

const RECORD_IS: [u8; 15] = [0x48, 0x8B, 0x41, 0x10, 0x48, 0x89, 0xCF, 0x89, 0xD6, 0x8B, 0x88, 0x9C, 0, 0, 0];
fn record(data: usize, n: usize, back: usize, none: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&RECORD_IS[..9]).put(&[0x48, 0x85, 0xC0]); // mov rax, [rcx+10h]; mov rdi, rcx; mov esi, edx; test rax, rax
    let gone = c.hop(0x74);
    c.put(&RECORD_IS[9..]).put(&jump(back)); // mov ecx, [rax+9Ch]
    c.land(gone);
    c.count(data, n).put(&[0x31, 0xC0]).put(&jump(none));
    c.0
}

/// An object's update looks its number up at its start, works on it, and looks it up again at its end to mark it,
/// without asking whether it is still there. Not marked then, the way the update ends when it isn't there at the
/// start. Two more such looks are in its middle: for the kind of the object, and then for a part of it. There
/// it goes on as with an object of another kind, or without that part.
///
/// The start asks four things: a number at all (1FFFFh is none), a page, something in the page, and the same
/// object still. So do these; the first and third are ours, FasterMP asks the other two, at the end only.
const HANDLE_IS: [u8; 58] = [
    0x48, 0x8B, 0x14, 0xD7, 0x25, 0xFF, 0xFF, 1, 0, 0x4C, 0x8B, 0x42, 0x28, 0x44, 0x8B, 0x52, 0x30, 0x45, 0x8B, 0x04, 0x80, 0x0F, 0xAF, 0x42, 8,
    0x48, 3, 2, 0x31, 0xD2, 0xC4, 0x42, 0x30, 0xF7, 0xC8, 0x45, 0x21, 0xD0, 0x45, 0x31, 0xD0, 0x44, 0x31, 0xC9, 0x44, 9, 0xC1, 0x48, 0x0F, 0x44,
    0xD0, 0x83, 0x8A, 0xEC, 0, 0, 0, 2,
];
const KIND_IS: [u8; 55] = [
    0x48, 0x8B, 0x14, 0xD7, 0x25, 0xFF, 0xFF, 1, 0, 0x4C, 0x8B, 0x42, 0x28, 0x44, 0x8B, 0x52, 0x30, 0x45, 0x8B, 0x04, 0x80, 0x0F, 0xAF, 0x42, 8,
    0x48, 3, 2, 0x31, 0xD2, 0xC4, 0x42, 0x30, 0xF7, 0xC8, 0x45, 0x21, 0xD0, 0x45, 0x31, 0xD0, 0x44, 0x31, 0xC9, 0x44, 9, 0xC1, 0x48, 0x0F, 0x44,
    0xD0, 0x80, 0x7A, 0x30, 3,
];
const PART_IS: [u8; 58] = [
    0x48, 0x8B, 0x14, 0xD7, 0x81, 0xE1, 0xFF, 0xFF, 1, 0, 0x4C, 0x8B, 0x42, 0x28, 0x44, 0x8B, 0x52, 0x30, 0x45, 0x8B, 0x04, 0x88, 0x0F, 0xAF, 0x4A, 8,
    0x48, 3, 0x0A, 0x31, 0xD2, 0xC4, 0x42, 0x30, 0xF7, 0xC8, 0x45, 0x21, 0xD0, 0x45, 0x31, 0xD0, 0x44, 0x31, 0xC8, 0x44, 9, 0xC0, 0x48, 0x0F, 0x44,
    0xD1, 0x8B, 0x8A, 0x9C, 0, 0, 0,
];
fn handle(data: usize, n: usize, is: &[u8], (number, used): (usize, usize), back: usize, gone: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&is[..number]); // mov rdx, [rdi+rdx*8]; and eax|ecx, 1FFFFh
    c.put(if number == 9 { &[0x3D, 0xFF, 0xFF, 1, 0] } else { &[0x81, 0xF9, 0xFF, 0xFF, 1, 0] });
    let mut none = vec![c.hop(0x74)];
    c.put(&[0x48, 0x85, 0xD2]); // test rdx, rdx
    none.push(c.hop(0x74));
    c.put(&[0x48, 0x83, 0x3A, 0]); // cmp qword [rdx], 0
    none.push(c.hop(0x74));
    c.put(&is[number..used]).put(&[0x48, 0x85, 0xD2]); // the game's look; test rdx, rdx
    none.push(c.hop(0x74));
    c.put(&is[used..]).put(&jump(back));
    none.into_iter().for_each(|h| c.land(h));
    c.count(data, n).put(&jump(gone));
    c.0
}

const RANK_IS: [u8; 16] = [0x41, 0x0F, 0xB6, 0x54, 0x0E, 0x30, 0xC5, 0xEA, 0x2A, 0xC2, 0x49, 0x63, 0xD5, 0x41, 0xFF, 0xC5];
fn rank(data: usize, n: usize, back: usize, next: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x8D, 0x55, 0xC0, 0x48, 0x29, 0xFA, 0x48, 0xC1, 0xEA, 4, 0x41, 0x39, 0xD5]);
    let full = c.hop(0x73);
    c.put(&RANK_IS).put(&jump(back));
    c.land(full);
    c.count(data, n).put(&jump(next));
    c.0
}

const TASK_IS: [u8; 21] = [0x49, 0x8B, 0x4E, 0x18, 0x48, 0x85, 0xC9, 0x0F, 0x84, 0x9D, 0, 0, 0, 0x48, 0x8B, 1, 0xBA, 0x99, 0xB4, 0x2F, 0x34];
const TWIN_IS: [u8; 21] = [0x49, 0x8B, 0x4E, 0x18, 0x48, 0x85, 0xC9, 0x0F, 0x84, 0xAC, 0, 0, 0, 0x48, 0x8B, 1, 0xBA, 0x99, 0xB4, 0x2F, 0x34];
fn task(data: usize, n: usize, lists: (usize, u32), text: (usize, u32), stops: [usize; 2], back: usize, none: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&TASK_IS[..7]); // mov rcx, [r14+18h]; test rcx, rcx
    let linked = c.hop(0x75);
    c.put(&jump(none));
    c.land(linked);
    c.put(&TASK_IS[13..16]).put(&[0xA8, 7]); // mov rax, [rcx]; test al, 7
    let mut bad = vec![c.hop(0x75)];
    for (load, (start, long)) in [(&[0x49, 0x89, 0xC1][..], lists), (&[0x4C, 0x8B, 0x48, 8], text)] {
        c.put(load).put(&[0x49, 0xB8]).put(&start.to_le_bytes()).put(&[0x4D, 0x29, 0xC1, 0x49, 0x81, 0xF9]).put(&long.to_le_bytes());
        bad.push(c.hop(0x73));
    }
    for stop in stops {
        c.put(&[0x49, 0xB8]).put(&stop.to_le_bytes()).put(&[0x4C, 0x39, 0x40, 8]); // mov r8, stop; cmp [rax+8], r8
        bad.push(c.hop(0x74));
    }
    c.put(&TASK_IS[16..]).put(&jump(back)); // mov edx, 342FB499h
    bad.into_iter().for_each(|h| c.land(h));
    c.count(data, n).put(&jump(none));
    c.0
}

const CLONE_IS: [u8; 18] = [0x8B, 0x81, 0x28, 1, 0, 0, 0x48, 0x89, 0xCE, 0x83, 0xF8, 2, 0x0F, 0x85, 0xBA, 0, 0, 0];
const ROOM: usize = 0xA9E_8AD0;
const MOVING: [u8; 21] = [2, 3, 4, 5, 7, 8, 10, 11, 12, 14, 16, 20, 21, 28, 30, 34, 36, 37, 38, 45, 46];
fn copy(data: usize, n: usize, room: usize, unready: [usize; 2], back: usize, other: usize, none: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&CLONE_IS[..9]).put(&[0x83, 0xF8, 63]); // mov eax, [rcx+128h]; mov rsi, rcx; cmp eax, 63
    let mut on = vec![c.hop(0x77)];
    let kinds = MOVING.iter().fold(0u64, |all, k| all | 1 << k);
    c.put(&[0x49, 0xB8]).put(&kinds.to_le_bytes()).put(&[0x49, 0x0F, 0xA3, 0xC0]); // mov r8, kinds; bt r8, rax
    on.push(c.hop(0x73));
    c.put(&[0x48, 0x83, 0xBE, 0x48, 1, 0, 0, 0]); // cmp qword [rsi+148h], 0
    on.push(c.hop(0x75));
    c.put(&[0x49, 0xB8]).put(&room.to_le_bytes()).put(&[0x4D, 0x8B, 0x00, 0x45, 0x8B, 0x48, 0x0C, 0x45, 0x3B, 0x48, 0x10]);
    on.push(c.hop(0x74));
    for from in unready {
        c.put(&[0x49, 0xB8]).put(&from.to_le_bytes()).put(&[0x4C, 0x39, 0x44, 0x24, 0x38]);
        on.push(c.hop(0x74));
    }
    c.count(data, n).put(&[0x31, 0xFF]).put(&jump(none)); // xor edi, edi
    on.into_iter().for_each(|h| c.land(h));
    c.put(&CLONE_IS[9..12]); // cmp eax, 2
    let others = c.hop(0x75);
    c.put(&jump(back));
    c.land(others);
    c.put(&jump(other));
    c.0
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let sleep = windows_sys::Win32::System::Threading::Sleep as *const () as usize;
    let site = |at: usize, expect: &'static [u8], code: &dyn Fn(usize) -> Vec<u8>| Site { at: b + at, expect, code: code(b + at + expect.len()), out: Vec::new(), framed: 0 };
    let framed = |at: usize, expect: &'static [u8], (code, framed): (Vec<u8>, usize)| Site { at: b + at, expect, code, out: Vec::new(), framed };
    let task = |n: usize, back: usize, none: usize| task(data, n, (b + LISTS.0, LISTS.1), (b + TEXT.0, TEXT.1), [b + STOP, b + PURE], back, none);
    const STOPS: &[u8] = &[0x0F, 0x0B, 0xCC, 0xCC];
    const PURES: &[u8] = &[0xFF, 0x25, 0x1A, 0x3E, 0x85, 0, 0xCC, 0xCC];
    const ASKS: &[u8] = &[0xFF, 0x50, 8]; // call [rax+8]
    vec![
        site(0x9B_2AF4, &FLIP_IS, &|back| flip(data, FLIP, [b + STOP, b + PURE], back, back + 2)).out(b + 0x9B_2B05, &[0xFF, 0x10, 0x48, 0xC7, 0x46, 0x18, 0, 0, 0, 0]).out(b + STOP, STOPS).out(b + PURE, PURES),
        framed(0x4E5_10E0, &CONTACTS_IS, contacts(data, CONTACTS, b + 0x4E7_1130, b + 0x4E5_1104, sleep))
            .out(b + 0x4E7_1130, &[0x83, 0xF9, 0xFF, 0x0F, 0x85])
            .out(b + 0x4E5_10F0, &[0x80, 0x7E, 0x24, 1, 0x74, 6, 0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3, 0x8B, 0x4E, 0x18, 0xE8, 0x2C, 0, 2, 0, 0x66, 0xC7, 0x46, 0x1E, 0, 0]),
        framed(0x471_8CC0, &JOB_IS, in_turn(data, OWNER_JOB, &JOB_IS, b + 0x471_8CD0, sleep)).out(b + 0x471_8D90, &[0x4C, 0x8B, 0xB0, 0x28, 2, 0, 0]),
        framed(0x471_76F0, &READ_IS, in_turn(data, OWNER_READ, &READ_IS, b + 0x471_7700, sleep)).out(b + 0x471_77D1, &[0x48, 0x8B, 0x98, 0x28, 2, 0, 0]),
        site(0x4EF_D386, &RECORD_IS, &|back| record(data, RECORD, back, b + 0x4EF_D3D1)).out(b + 0x4EF_D3D1, &[0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3]),
        site(0x82_1437, &HANDLE_IS, &|end| handle(data, HANDLE, &HANDLE_IS, (9, 51), end, end)).out(b + 0x82_1471, &[0x48, 0x83, 0xC4, 0x48, 0x5B, 0x5F, 0x5E, 0x41, 0x5E, 0xC3]),
        site(0x388_B703, &RANK_IS, &|back| rank(data, RANK, back, b + 0x388_B749))
            .out(b + 0x388_B749, &[0x48, 0xFF, 0xC1, 0x48, 0x39, 0xC8, 0x75, 0x8B])
            .out(b + 0x388_B57C, &[0x48, 0x83, 0xEC, 0x48, 0x48, 0x8D, 0x6C, 0x24, 0x40])
            .out(b + 0x388_B5D1, &[0x48, 0x29, 0xC4, 0x48, 0x89, 0xE7]),
        site(0x9F_24EB, &TASK_IS, &|back| task(TASK, back, b + 0x9F_2595)).out(b + 0x9F_2500, ASKS).out(b + 0x9F_2595, &[0x31, 0xC0, 0x89, 6, 0x89, 7]).out(b + STOP, STOPS).out(b + PURE, PURES),
        site(0xA7_B71A, &TWIN_IS, &|back| task(TWIN, back, b + 0xA7_B7D3)).out(b + 0xA7_B72F, ASKS).out(b + 0xA7_B7D3, &[0x31, 0xC0, 0x89, 7, 0x89, 6]).out(b + STOP, STOPS).out(b + PURE, PURES),
        site(0x19E_3406, &CLONE_IS, &|back| copy(data, CLONE, b + ROOM, [b + 0x33C_DF1D, b + 0x33D_248F], back, b + 0x19E_34D2, b + 0x19E_34C3))
            .out(b + 0x19E_3400, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28])
            .out(b + 0x34F_051B, &[0x48, 0x8B, 0x0D, 0xAE, 0x85, 0x4F, 7, 0x8B, 0x41, 0x0C, 0x3B, 0x41, 0x10])
            .out(b + 0x33C_DF1A, &[0xFF, 0x50, 0x20, 0x48, 0x89, 0xF9])
            .out(b + 0x33D_248C, &[0xFF, 0x50, 0x20, 0x48, 0x89, 0xF9])
            .out(b + 0x19E_34C3, &[0x48, 0x89, 0xF8, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3])
            .out(b + 0x19E_34D2, &[0x31, 0xFF, 0x83, 0xC0, 0xFD, 0x83, 0xF8, 0x2B, 0x77, 0xE7]),
        framed(0x471_96C0, &WRITE_IS, in_turn(data, OWNER_WRITE, &WRITE_IS, b + 0x471_96D1, sleep)).out(b + 0x471_977E, &[0x48, 0x8B, 0x88, 0x28, 2, 0, 0]),
        framed(0x172_EF40, &CLEAN_IS, in_turn(data, OWNER_CLEAN, &CLEAN_IS, b + 0x172_EF4E, sleep)).out(b + 0x172_EF7D, &[0x48, 0x8B, 0x96, 0x28, 2, 0, 0, 0x8B, 0x86, 0x24, 2, 0, 0]),
        framed(0x3D6_1790, &WALK_IS, in_turn(data, OWNER_WALK, &WALK_IS, b + 0x3D6_179E, sleep)).out(b + 0x3D6_179E, &[0x41, 0x83, 0xF8, 0xFF]),
        framed(0x3D6_1950, &WALK_2_IS, in_turn(data, OWNER_WALK_2, &WALK_2_IS, b + 0x3D6_1963, sleep)).out(b + 0x3D6_196C, &[0x41, 0x83, 0xF8, 0xFF]),
        site(0x82_1522, &KIND_IS, &|back| handle(data, HANDLE_KIND, &KIND_IS, (9, 51), back, b + 0x82_138E))
            .out(b + 0x82_1559, &[0x0F, 0x85, 0x2F, 0xFE, 0xFF, 0xFF])
            .out(b + 0x82_138E, &[0x0F, 0xB7, 0x5E, 0x10]),
        site(0x82_1595, &PART_IS, &|back| handle(data, HANDLE_PART, &PART_IS, (10, 52), back, b + 0x82_138E))
            .out(b + 0x82_15CF, &[0xE8, 0xEC, 0xE1, 0x57, 4, 0x48, 0x85, 0xC0, 0x0F, 0x84, 0xB1, 0xFD, 0xFF, 0xFF])
            .out(b + 0x82_138E, &[0x0F, 0xB7, 0x5E, 0x10]),
    ]
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::tests::{RESTORE, SAVE, as_a_thread_of_the_game, counted, made, thing};
    use super::super::{CODE, COUNTS, lay, memory};
    use super::*;
    use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::SeqCst};

    pub(in crate::patch) const RAX: usize = 0;
    pub(in crate::patch) const RCX: usize = 1;
    pub(in crate::patch) const RDX: usize = 2;
    pub(in crate::patch) const RSP: usize = 4;
    pub(in crate::patch) const RBP: usize = 5;
    pub(in crate::patch) const RSI: usize = 6;
    pub(in crate::patch) const RDI: usize = 7;
    pub(in crate::patch) const R9: usize = 9;
    pub(in crate::patch) const R13: usize = 13;
    pub(in crate::patch) const R14: usize = 14;
    pub(in crate::patch) const WAY: usize = 16;
    pub(in crate::patch) const FLAGS: usize = 17;
    pub(in crate::patch) const XMM0: usize = 18;

    pub(in crate::patch) fn mark(i: usize) -> u64 {
        0x0BCD_0000_0000_0100 * (i as u64 + 1)
    }
    pub(in crate::patch) struct Rig(usize);
    impl Rig {
        pub(in crate::patch) fn new() -> Rig {
            Rig(Box::leak(Box::new([0u64; 32])).as_ptr() as usize)
        }
        pub(in crate::patch) fn way(&self, n: u8) -> usize {
            let mut c = vec![0x9C, 0x6A, n, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x41, 0x53, 0x41, 0x52, 0x41, 0x51, 0x41, 0x50];
            c.extend([0x57, 0x56, 0x55, 0x54, 0x53, 0x52, 0x51, 0x50]);
            c.extend([0x48, 0x89, 0xE6, 0x48, 0xBF]); // mov rsi, rsp; mov rdi, ours
            c.extend(self.0.to_le_bytes());
            c.extend([0xB9, 18, 0, 0, 0, 0xFC, 0xF3, 0x48, 0xA5]); // mov ecx, 18; cld; rep movsq
            c.extend([0xC5, 0xF9, 0xD6, 0x07, 0x48, 0x8B, 0x67, 0x08]); // vmovq [rdi], xmm0; mov rsp, [rdi+8]
            made(|_| [&c, RESTORE].concat()).0
        }
        pub(in crate::patch) fn run(&self, code: usize, regs: &[(usize, u64)]) -> [u64; 19] {
            as_a_thread_of_the_game();
            let mut r: [u64; 16] = std::array::from_fn(mark);
            regs.iter().for_each(|(i, v)| r[*i] = *v);
            let mut c = [SAVE, &[0x48, 0xB8]].concat(); // mov rax, ours; mov [rax+98h], rsp
            c.extend(self.0.to_le_bytes());
            c.extend([0x48, 0x89, 0xA0, 0x98, 0, 0, 0, 0xC5, 0xF8, 0x57, 0xC0]); // vxorps xmm0, xmm0, xmm0
            for i in (0..16).filter(|i| ![RCX, RSP].contains(i)).chain([RCX]) {
                c.extend([0x48 | (i as u8 >> 3) << 2, 0x8B, 0x41 | (i as u8 & 7) << 3, i as u8 * 8]); // mov r, [rcx+8i]
            }
            c.extend(jump(code));
            let go = made(|_| c.clone()).0;
            // The game's code keeps none of xmm6 to xmm15 (one way out loads xmm6 from the game's frame, which here is
            // ours), so the call says it changes them all. Called as a plain function, a build may keep a number of
            // the test's there across it: CI's did (LTO off), and read a length that was no length.
            // SAFETY: the code just made, called as it is written, with the room a call has above it; it ends in one of
            // our ways, which give back rbx, rbp, rsi, rdi and r12 to r15 and the stack.
            unsafe {
                std::arch::asm!(
                    "sub rsp, 32", "call {go}", "add rsp, 32",
                    go = in(reg) go, in("rcx") std::hint::black_box(&r).as_ptr(), clobber_abi("win64"),
                    out("xmm6") _, out("xmm7") _, out("xmm8") _, out("xmm9") _, out("xmm10") _,
                    out("xmm11") _, out("xmm12") _, out("xmm13") _, out("xmm14") _, out("xmm15") _,
                );
            }
            // SAFETY: ours, leaked, and written by the way it ended in.
            unsafe { std::ptr::read_volatile(self.0 as *const [u64; 19]) }
        }
        pub(in crate::patch) fn games(&self, is: &[u8]) -> usize {
            let to = self.way(1);
            made(|_| [is, &jump(to)].concat()).0
        }
    }
    pub(in crate::patch) fn alike(a: &[u64; 19], b: &[u64; 19], but: &[usize]) {
        for i in (0..=XMM0).filter(|i| *i != RSP && !but.contains(i)) {
            assert_eq!(a[i], b[i], "register {i}");
        }
    }
    pub(in crate::patch) fn at(v: &[u64]) -> u64 {
        std::hint::black_box(v).as_ptr() as u64
    }

    #[test]
    fn a_thing_taken_down_already_is_not_deleted_again() {
        let rig = Rig::new();
        let (stop, pure) = (rig.way(9), rig.way(8));
        let (code, data) = made(|d| flip(d, FLIP, [stop, pure], rig.way(1), rig.way(2)));
        let (whole, torn) = (thing(&[(0, 0x1234)]), thing(&[(0, stop as u64)]));
        let ask = |list: &Vec<u64>| {
            let o = thing(&[(0, at(list))]);
            let holder = thing(&[(0x18, at(&o))]);
            (rig.run(code, &[(RSI, at(&holder))]), rig.run(rig.games(&FLIP_IS), &[(RSI, at(&holder))]), at(&o), at(&holder))
        };
        let (ours, theirs, o, holder) = ask(&whole);
        alike(&ours, &theirs, &[8, FLAGS]);
        assert_eq!((ours[WAY], ours[RCX], ours[RAX], ours[RDX], ours[RSI], counted(data, FLIP)), (1, o, at(&whole), 1, holder, 0));
        for (n, list) in [torn, thing(&[(0, pure as u64)])].iter().enumerate() {
            let (ours, _, _, holder) = ask(list);
            assert_eq!((ours[WAY], ours[RSI], counted(data, FLIP)), (2, holder, n as u32 + 1));
        }
        assert_eq!((rig.run(code, &[(RSI, at(&thing(&[])))])[WAY], counted(data, FLIP)), (2, 2));
    }

    #[test]
    fn a_record_without_an_owner_is_as_one_whose_owner_isnt_found() {
        let rig = Rig::new();
        let (code, data) = made(|d| record(d, RECORD, rig.way(1), rig.way(2)));
        let owner = thing(&[(0x98, 77 << 32)]);
        let (with, without) = (thing(&[(0x10, at(&owner))]), thing(&[]));
        let ours = rig.run(code, &[(RCX, at(&with)), (RDX, 5)]);
        alike(&ours, &rig.run(rig.games(&RECORD_IS), &[(RCX, at(&with)), (RDX, 5)]), &[FLAGS]);
        assert_eq!((ours[WAY], ours[RCX], ours[RSI], ours[RDI], counted(data, RECORD)), (1, 77, 5, at(&with), 0));
        let ours = rig.run(code, &[(RCX, at(&without)), (RDX, 5)]);
        assert_eq!((ours[WAY], ours[RAX], counted(data, RECORD)), (2, 0, 1));
    }

    #[test]
    fn only_an_object_that_is_still_there_is_used() {
        for (n, is, at_, number, age) in [(HANDLE, &HANDLE_IS[..], (9, 51), RAX, RCX), (HANDLE_KIND, &KIND_IS[..], (9, 51), RAX, RCX), (HANDLE_PART, &PART_IS[..], (10, 52), RCX, RAX)] {
            let rig = Rig::new();
            let (code, data) = made(|d| handle(d, n, is, at_, rig.way(1), rig.way(2)));
            let games = rig.games(is);
            let objects = thing(&[(0x630, 3), (0x698, 77 << 32)]);
            let ages = thing(&[(8, (0x8000_0000 | 5 << 17) << 32)]);
            let page = |objects: u64| thing(&[(0, objects), (8, 0x200), (0x28, at(&ages)), (0x30, 0x8000_0000)]);
            let run = |code: usize, page: u64, which: u64, old: u64| {
                let pages = thing(&[(0x10, page)]);
                let out = rig.run(code, &[(RDI, at(&pages)), (RDX, 2), (number, which), (age, old), (R9, 0xA11)]);
                // SAFETY: ours; read and put back.
                let mark = unsafe { ((at(&objects) + 0x6EC) as *mut u32).replace(0) };
                (out, mark, at(&pages))
            };
            let good = page(at(&objects));
            let (ours, theirs) = (run(code, at(&good), 3, 5), run(games, at(&good), 3, 5));
            let but: &[usize] = if n == HANDLE_PART { &[RDI, FLAGS] } else { &[RDI] };
            alike(&ours.0, &theirs.0, but);
            let marked = if n == HANDLE { 2 } else { 0 };
            assert_eq!((ours.1, theirs.1, ours.0[RDI], ours.0[RDX], counted(data, n)), (marked, marked, ours.2, at(&objects) + 0x600, 0));
            if n == HANDLE_PART {
                assert_eq!(ours.0[RCX], 77);
            }
            let empty = page(0);
            for (i, (page, which, old)) in [(at(&good), 3, 6), (0, 3, 5), (at(&empty), 3, 5), (at(&good), 0x1FFFF, 5), (at(&good), 0xFFFF_FFFF, 5)].into_iter().enumerate() {
                let gone = run(code, page, which, old);
                assert_eq!((gone.0[WAY], gone.0[RDI], gone.0[RSI], gone.1, counted(data, n)), (2, gone.2, mark(RSI), 0, i as u32 + 1));
            }
        }
    }

    #[test]
    fn parts_past_the_list_are_not_ranked() {
        let rig = Rig::new();
        let (code, data) = made(|d| rank(d, RANK, rig.way(1), rig.way(2)));
        let (frame, part) = (thing(&[]), thing(&[(0x30, 200 << 8)]));
        let end = at(&frame) + 0x400;
        let run = |code: usize, taken: u64| rig.run(code, &[(RBP, end + 0x40), (RDI, end - 4 * 16), (R13, taken), (R14, at(&part)), (RCX, 1)]);
        for taken in 0..4 {
            let ours = run(code, taken);
            alike(&ours, &run(rig.games(&RANK_IS), taken), &[FLAGS]);
            assert_eq!((ours[WAY], ours[R13], ours[RDX], ours[XMM0] as u32), (1, taken + 1, taken, 200f32.to_bits()));
        }
        assert_eq!(counted(data, RANK), 0);
        for taken in [4, 5] {
            let ours = run(code, taken);
            assert_eq!((ours[WAY], ours[R13], ours[RCX], ours[RDI], ours[RBP], ours[R14]), (2, taken, 1, end - 64, end + 0x40, at(&part)));
        }
        assert_eq!((counted(data, RANK), frame.iter().all(|w| *w == 0)), (2, true));
        assert_eq!(rig.run(code, &[(RBP, end + 0x40), (RDI, end), (R13, 0), (R14, at(&part)), (RCX, 1)])[WAY], 2);
    }

    #[test]
    fn only_a_link_to_something_of_the_games_is_asked() {
        let game = thing(&[]);
        let base = at(&game);
        let fill = |place: u64, to: u64| {
            // SAFETY: ours; only this test looks at it.
            unsafe { ((base + place) as *mut u64).write_volatile(to) };
        };
        fill(0x108, base + 0x480);
        fill(0x208, base + 0x500);
        fill(0x308, base + 0x3F8);
        let rig = Rig::new();
        fill(0x388, base + 0x508);
        let ranges = ((base as usize, 0x3F0), (base as usize + 0x400, 0x200));
        let (code, data) = made(|d| task(d, TASK, ranges.0, ranges.1, [base as usize + 0x500, base as usize + 0x508], rig.way(1), rig.way(2)));
        let run = |code: usize, list: Option<u64>| {
            let o = list.map(|l| thing(&[(0, l)]));
            let holder = thing(&[(0x18, o.as_ref().map_or(0, |o| at(o)))]);
            let out = rig.run(code, &[(R14, at(&holder))]);
            assert_eq!(out[R14], at(&holder));
            (out, o.map_or(0, |o| at(&o)))
        };
        let (ours, o) = run(code, Some(base + 0x100));
        assert_eq!((ours[WAY], ours[RCX], ours[RAX], ours[RDX], counted(data, TASK)), (1, o, base + 0x100, 0x342F_B499, 0));
        let same = thing(&[(0, base + 0x100)]);
        let holder = thing(&[(0x18, at(&same))]);
        for is in [&TASK_IS, &TWIN_IS] {
            alike(&rig.run(code, &[(R14, at(&holder))]), &rig.run(rig.games(is), &[(R14, at(&holder))]), &[8, R9, FLAGS]);
        }
        assert_eq!((run(code, None).0[WAY], counted(data, TASK)), (2, 0));
        let outside = thing(&[(8, base + 0x480)]);
        for (n, list) in [base + 0x200, base + 0x380, base + 0x300, base + 0x104, at(&outside), 0, u64::MAX, base - 8, base + 0x3F0].into_iter().enumerate() {
            assert_eq!((run(code, Some(list)).0[WAY], counted(data, TASK)), (2, n as u32 + 1), "{list:x}");
        }
    }

    #[test]
    fn a_task_without_its_movement_is_copied_only_as_the_game_can() {
        let rig = Rig::new();
        let (roomy, full) = (thing(&[(8, 40 << 32), (0x10, 39)]), thing(&[(8, 40 << 32), (0x10, 40)]));
        let room = thing(&[]);
        let set = |to: &Vec<u64>| {
            // SAFETY: ours; only this test looks at it.
            unsafe { (at(&room) as *mut u64).write_volatile(at(to)) };
        };
        let (a, b) = (0x7777_0000, 0x7777_1000);
        let (code, data) = made(|d| copy(d, CLONE, at(&room) as usize, [a, b], rig.way(1), rig.way(2), rig.way(3)));
        let of = |kind: u64, movement: u64| thing(&[(0x128, kind), (0x148, movement)]);
        let ask = |kind: u64, movement: u64, from: usize| {
            let mut c = Code(vec![0x49, 0xBB]); // mov r11, from; push r11; sub rsp, 38h
            c.put(&from.to_le_bytes()).put(&[0x41, 0x53, 0x48, 0x83, 0xEC, 0x38]).put(&jump(code));
            let t = of(kind, movement);
            let out = rig.run(made(|_| c.0.clone()).0, &[(RCX, at(&t))]);
            assert_eq!(out[RSI], at(&t));
            (out[WAY], out[RAX], out[RDI])
        };
        set(&roomy);
        let t = of(2, 1);
        alike(&rig.run(code, &[(RCX, at(&t))]), &rig.run(rig.games(&CLONE_IS), &[(RCX, at(&t))]), &[8]);
        let mut gone = 0;
        for kind in (0..70).chain([u32::MAX.into()]) {
            let games = if kind == 2 { 1 } else { 2 };
            assert_eq!(ask(kind, 1, 0), (games, kind, mark(RDI)));
            if MOVING.iter().any(|k| u64::from(*k) == kind) {
                gone += 1;
                assert_eq!(ask(kind, 0, 0), (3, kind, 0));
                assert_eq!([a, b].map(|from| ask(kind, 0, from)), [(games, kind, mark(RDI)); 2]);
                set(&full);
                assert_eq!(ask(kind, 0, 0), (games, kind, mark(RDI)));
                set(&roomy);
            } else {
                assert_eq!(ask(kind, 0, 0), (games, kind, mark(RDI)));
            }
            assert_eq!(counted(data, CLONE), gone);
        }
        assert_eq!(gone, 21);
    }

    fn sleep() -> usize {
        windows_sys::Win32::System::Threading::Sleep as *const () as usize
    }
    pub(in crate::patch) fn framed(make: impl Fn(usize) -> (Vec<u8>, usize)) -> (usize, usize) {
        as_a_thread_of_the_game();
        let at = memory().unwrap();
        let (code, framed) = make(at + CODE);
        (lay(at, &[Site { at: 0, expect: &[], code, out: Vec::new(), framed }]).unwrap()[0], at + CODE)
    }
    fn lock_at(data: usize, i: usize) -> &'static AtomicU64 {
        // SAFETY: a word of a page of ours that is never given back.
        unsafe { &*((data + LOCKS + i * 8) as *const AtomicU64) }
    }
    pub(in crate::patch) fn called(rig: &Rig, code: usize) -> usize {
        let mut c = Code(vec![0x48, 0x83, 0xEC, 0x28]);
        c.call(code).put(&[0x48, 0x83, 0xC4, 0x28]).put(&jump(rig.way(1)));
        made(|_| c.0.clone()).0
    }
    pub(in crate::patch) const KEPT: [usize; 8] = [3, RBP, RSI, RDI, 12, R13, R14, 15];

    #[test]
    fn a_list_of_contacts_is_given_back_by_one_thread_only() {
        static CALLED_OFF: AtomicU32 = AtomicU32::new(0);
        static FREED: AtomicU32 = AtomicU32::new(0);
        extern "win64" fn call_off(search: u32) {
            assert_eq!(search, 7);
            CALLED_OFF.fetch_add(1, SeqCst);
        }
        extern "win64" fn give_back(list: *const AtomicUsize) {
            // SAFETY: the list of this test, five words long.
            let (what, flag) = unsafe { (&*list, &*list.add(4)) };
            assert_eq!(what.load(SeqCst), 0x5000, "freed twice");
            std::thread::yield_now();
            FREED.fetch_add(1, SeqCst);
            what.store(0, SeqCst);
            flag.store(0, SeqCst);
        }
        let mut rest = Code(vec![0x48, 0x89, 0xF1]);
        rest.call(give_back as *const () as usize).put(&[0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3]);
        let free = made(|_| rest.0.clone()).0;
        let (code, data) = framed(|d| contacts(d, CONTACTS, call_off as *const () as usize, free, sleep()));
        // SAFETY: the code just made, called as it is written.
        let go: extern "win64" fn(*const AtomicUsize) = unsafe { std::mem::transmute(code) };
        let list = |flag: usize| [0x5000, 0, 0, 7, flag << 32].map(AtomicUsize::new);
        let (full, empty) = (list(1), list(0));
        go(empty.as_ptr());
        assert_eq!((CALLED_OFF.load(SeqCst), FREED.load(SeqCst), empty[0].load(SeqCst)), (1, 0, 0x5000));
        go(full.as_ptr());
        assert_eq!((CALLED_OFF.load(SeqCst), FREED.load(SeqCst), full[0].load(SeqCst)), (3, 1, 0));
        assert_eq!(counted(data, CONTACTS), 0);

        let (one, line) = (std::sync::Arc::new(list(0)), std::sync::Arc::new(std::sync::Barrier::new(4)));
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let (one, line) = (one.clone(), line.clone());
                std::thread::spawn(move || {
                    as_a_thread_of_the_game();
                    for _ in 0..300 {
                        if line.wait().is_leader() {
                            one[0].store(0x5000, SeqCst);
                            one[4].store(1 << 32, SeqCst);
                        }
                        line.wait();
                        go(one.as_ptr());
                        assert_eq!(one[0].load(SeqCst), 0);
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        assert_eq!(FREED.load(SeqCst), 301);
        assert!((0..CONTACT_LOCKS).all(|i| lock_at(data, i).load(SeqCst) == 0));

        let rig = Rig::new();
        for flag in [0, 1] {
            let l = list(flag);
            let out = rig.run(called(&rig, code), &[(RCX, l.as_ptr() as u64)]);
            assert!(KEPT.iter().all(|r| out[*r] == mark(*r)));
        }
    }

    fn turns<const N: usize>(job: usize) -> ([usize; N], usize) {
        as_a_thread_of_the_game();
        let base = memory().unwrap();
        let data = base + CODE;
        let all: Vec<Site> = (0..N)
            .map(|n| {
                let (code, framed) = in_turn(data, n, &[0x90], job, sleep());
                Site { at: 0, expect: &[], code, out: Vec::new(), framed }
            })
            .collect();
        (lay(base, &all).unwrap().try_into().unwrap(), data)
    }

    #[test]
    fn those_at_the_maps_take_turns_and_a_broken_one_holds_nobody_up() {
        static INSIDE: AtomicU32 = AtomicU32::new(0);
        static RUNS: AtomicU32 = AtomicU32::new(0);
        extern "win64-unwind" fn job(what: usize, more: usize, last: usize) -> usize {
            assert_eq!(INSIDE.fetch_add(1, SeqCst), 0, "two at once");
            std::thread::yield_now();
            RUNS.fetch_add(1, SeqCst);
            INSIDE.fetch_sub(1, SeqCst);
            if what == 13 {
                panic!("broke on purpose");
            }
            what + more * 10_000 + last * 1_000_000
        }
        let (all, data) = turns::<3>(job as *const () as usize);
        // SAFETY: the code just made, called as it is written; a panic can cross it.
        let all = all.map(|f| unsafe { std::mem::transmute::<usize, extern "win64-unwind" fn(usize, usize, usize) -> usize>(f) });
        let threads: Vec<_> = (0..6).map(|n| std::thread::spawn(move || {
            as_a_thread_of_the_game();
            (100..400).for_each(|i| assert_eq!(all[n % 3](i, n, 7), 7_000_000 + n * 10_000 + i))
        })).collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        let lock = lock_at(data, CONTACT_LOCKS);
        assert_eq!((RUNS.load(SeqCst), lock.load(SeqCst)), (1800, 0));

        #[cfg(windows)]
        assert!(std::panic::catch_unwind(|| all[0](13, 0, 0)).is_err());
        // Linux: nothing finds its way out through made code, so the lock is left as a broken job leaves it.
        #[cfg(not(windows))]
        // SAFETY: a plain question.
        lock.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() } as _, SeqCst);
        // SAFETY: a plain question.
        assert_eq!(lock.load(SeqCst) as u32, unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() });
        let waited = counted(data, 1);
        let began = std::time::Instant::now();
        assert_eq!(all[1](1, 0, 0), 1);
        assert!(began.elapsed().as_secs() < 5);
        assert_eq!((lock.load(SeqCst), counted(data, 1), all[1](2, 0, 0), counted(data, 1)), (0, waited + 1, 2, waited + 1));

        let rig = Rig::new();
        let out = rig.run(called(&rig, all[0] as usize), &[(RCX, 40), (RDX, 2), (8, 3)]);
        assert_eq!((out[RAX], lock.load(SeqCst)), (3_020_040, 0));
        assert!(KEPT.iter().all(|r| out[*r] == mark(*r)));
    }

    #[test]
    fn a_slow_holder_gives_back_only_what_is_still_its_own() {
        static STEP: AtomicU32 = AtomicU32::new(0);
        static LOCK: AtomicUsize = AtomicUsize::new(0);
        extern "win64" fn job(what: u64) -> u64 {
            // SAFETY: set before the first call, a word of our own page.
            let lock = unsafe { &*(LOCK.load(SeqCst) as *const AtomicU64) };
            if what == 1 {
                STEP.store(1, SeqCst);
                while STEP.load(SeqCst) != 2 {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                return 1;
            }
            let mine = lock.load(SeqCst);
            STEP.store(2, SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(60));
            u64::from(mine != 0 && lock.load(SeqCst) == mine) * 2
        }
        let (both, data) = turns::<2>(job as *const () as usize);
        let lock = lock_at(data, CONTACT_LOCKS);
        LOCK.store(lock as *const _ as usize, SeqCst);
        // SAFETY: the code just made, called as it is written.
        let both = both.map(|f| unsafe { std::mem::transmute::<usize, extern "win64" fn(u64) -> u64>(f) });
        let slow = std::thread::spawn(move || {
            as_a_thread_of_the_game();
            both[0](1)
        });
        while STEP.load(SeqCst) != 1 {
            std::thread::yield_now();
        }
        assert_eq!((both[1](2), slow.join().unwrap(), lock.load(SeqCst)), (2, 1, 0));
    }

    #[test]
    fn without_one_job_none_of_the_maps_users_goes_in() {
        for n in [OWNER_JOB, OWNER_READ, OWNER_WRITE] {
            assert_eq!(with(n), [OWNER_JOB, OWNER_READ, OWNER_WRITE, OWNER_CLEAN, OWNER_WALK, OWNER_WALK_2]);
        }
        assert!([FLIP, CONTACTS, CLONE, OWNER_CLEAN, OWNER_WALK, OWNER_WALK_2].iter().all(|n| with(*n).is_empty()));
    }

    #[test]
    fn the_places_are_in_the_order_of_their_names() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        for (n, at, name) in [
            (FLIP, 0x9B_2AF4, "torn down object"), (CONTACTS, 0x4E5_10E0, "contacts given back"), (OWNER_JOB, 0x471_8CC0, "owner map"),
            (OWNER_READ, 0x471_76F0, "owner map reader"), (RECORD, 0x4EF_D386, "record owner"), (HANDLE, 0x82_1437, "update handle"),
            (RANK, 0x388_B703, "ranked parts"), (TASK, 0x9F_24EB, "task link"), (TWIN, 0xA7_B71A, "task link twin"), (CLONE, 0x19E_3406, "missing movement"),
            (OWNER_WRITE, 0x471_96C0, "owner map writer"), (OWNER_CLEAN, 0x172_EF40, "owner map cleaning"), (OWNER_WALK, 0x3D6_1790, "owner map walk"),
            (OWNER_WALK_2, 0x3D6_1950, "owner map second walk"), (HANDLE_KIND, 0x82_1522, "update kind"), (HANDLE_PART, 0x82_1595, "update part"),
        ] {
            assert_eq!((all[n].at, super::super::NAMES[n]), (0x1_4000_0000 + at, name));
            let own = [&[0xF0, 0xFF, 0x81][..], &((COUNTS + n * 4) as u32).to_le_bytes()].concat();
            assert_eq!(all[n].code.windows(7).filter(|w| w[..3] == own[..3]).filter(|w| **w != own[..]).count(), 0);
            assert!(all[n].code.windows(7).any(|w| *w == own[..]));
        }
    }
}
