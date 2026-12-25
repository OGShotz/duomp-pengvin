//! The game makes an object, and gives somebody a weapon, as an order: it answers with a thing of its scripts' memory
//! that the outcome is written into later. What kind of thing that is, the script says that asks. A mod is no script,
//! and until version 11 this one named the fourth kind the game has built in, as FasterMP does. That one describes a
//! piece of a program (`System.Reflection.MemberInfo`, by ScriptHook VI's list) and is 16 bytes too short: the outcome
//! was written over whatever lay behind it, and the next sweep of that memory ended the game (title+53822C6 and in the
//! crash guard itself, 25 December 2026). Nothing held on to the order either, so its place could be somebody else's
//! by the time the outcome came.
//!
//! So a script asks now, as for people and cars. For objects the game's own scripts have a function that does. For
//! weapons none is known, so one is put together the way ScriptHook VI does it for cars: a copy of the function that
//! makes a character, with another order in it, at the unused end of the scripts' memory. No code of the game changes.
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery};

use crate::world::{base, bytes, pointer, read};

/// The script with the functions that ask for people and objects, by the number of its name.
pub const SCRIPT: u32 = 0x4839_1B87;
const LONG: u32 = 0x3_0528;
const MAKES_PEOPLE: usize = 0x1_8247;
/// What that script calls an order that ends with a thing of the game, and how that kind says so itself.
pub const KIND: u32 = 0xAFA;
const ORDER_OF: u32 = 0x8000_002F;
const ORDER: u32 = 0x8000_002E;
const KIND_LONG: usize = 136;

/// It copies the 13 cells it was called with, adds the kind of order, asks the game and gives the order back.
const PIECE: [u8; 35] = [
    0x37, 0xAB, 0x95, 0x7A, 0x08, 0xB0, 0x17, 0xE0, 0x5E, 0xA4, 0xEB, 0x85, 0xC2, 0x1C, 0xE0, 0xAB, 0x9D, 0xAA, 0x66, 0x33, 0x47, 0x96, 0x6D, 0xA7, 0xB6, 0x1F,
    0xCD, 0x35, 0xA8, 0x8B, 0x22, 0x47, 0xB5, 0x8D, 0xE6,
];
const ITS_KIND: usize = 21;
const ITS_ORDER: usize = 27;
/// `VI_GIVE_ITEM_TO_PED_ASYNC`, and how it begins.
const GIVES: u32 = 0x4A8_7F20;
const GIVES_IS: [u8; 16] = [0x56, 0x57, 0x48, 0x83, 0xEC, 0x68, 0x83, 0x79, 0x10, 0, 0x48, 0x89, 0xCE, 0x78, 0x5C, 0x48];

/// How far from the end of that memory it is put. ScriptHook VI wants the last 1100h bytes for itself.
const FROM_END: usize = 0x1200;
const ROOM: usize = 0x100;

/// A number as it stands in the game's scripts.
fn hidden(n: u32) -> [u8; 4] {
    let (n, key) = (n.to_le_bytes(), [0x85, 0x94, 0xA7, 0xB6]);
    std::array::from_fn(|i| n[i].wrapping_mul(0x65) ^ key[i])
}
fn piece(order: u32) -> [u8; 35] {
    let mut p = PIECE;
    p[ITS_KIND..ITS_KIND + 4].copy_from_slice(&hidden(KIND));
    p[ITS_ORDER..ITS_ORDER + 4].copy_from_slice(&hidden(order));
    p
}

/// The number of the script at work on this thread, and the script with a number: both change nothing.
const AT_WORK: usize = 0x4F6_1F00;
const AT_WORK_IS: [u8; 24] = [0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0, 0, 0, 0x48, 0x8B, 0, 0x48, 0x8B, 0x90, 0x78, 0x14, 0, 0, 0x31, 0xC0, 0x48, 0x85, 0xD2];
const NUMBERED: usize = 0x4F6_1F30;
const NUMBERED_IS: [u8; 22] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0x85, 0xC9, 0x75, 0x08, 0x31, 0xC0, 0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3, 0x89, 0xCE, 0x48, 0x8D, 0x0D];

fn known() -> Option<usize> {
    static KNOWN: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    *KNOWN.get_or_init(|| {
        let b = base()?;
        // The first may have been changed where it asks for this thread's memory: the program that runs the game does.
        let same = crate::patch::holds(b + NUMBERED, &NUMBERED_IS) && crate::patch::holds(b + GIVES as usize, &GIVES_IS);
        let asks = bytes(b + AT_WORK, AT_WORK_IS.len()).is_some_and(|now| now[9..] == AT_WORK_IS[9..]);
        if !(same && asks) {
            crate::game::log("weapons: none can be given to a friend's character (another version of the game)");
        }
        (same && asks).then_some(b)
    })
}

/// The script at work here and those it knows, itself among them; [`SCRIPT`] is one of them in the story.
fn among(at_work: usize) -> Option<usize> {
    let ([n], all) = (read::<1>(at_work + 0x144)?, pointer(at_work + 0x148)?);
    (0..n.min(64) as usize).filter_map(|i| pointer(all + i * 24)).find(|p| read::<1>(p + 0x10) == Some([SCRIPT]))
}

fn script() -> Option<usize> {
    let (b, mut n) = (known()?, 0u64);
    // SAFETY: both are there, their bytes looked at: one writes that number, the other only looks it up.
    let one = unsafe {
        crate::safely::call("the script at work", b + AT_WORK, [&raw mut n as u64])?;
        if n == 0 {
            return None;
        }
        crate::safely::call("the script at work", b + NUMBERED, [n & 0xFFFF_FFFF])? as usize
    };
    among(pointer(one.checked_add(0x380).filter(|p| *p > 0x1_0000)?)?)
}

/// Where in that script's code `piece` stands, put there if it doesn't yet.
fn place(script: usize, piece: &[u8; 35]) -> Result<u32, &'static str> {
    let word = |at: usize| read::<1>(script + at).map(|w| w[0]);
    let code = pointer(script + 0xE8).filter(|_| word(0xF8) == Some(LONG)).ok_or("another version of the scripts")?;
    let kind = pointer(script + 0x30).filter(|_| word(0x2C).is_some_and(|n| n > KIND)).ok_or("no kinds")? + KIND as usize * KIND_LONG;
    let of = pointer(kind + 0x20).and_then(|o| read::<1>(o + 0x1C));
    if (read::<1>(kind + 0x1C), read::<1>(kind + 0x34), of) != (Some([KIND]), Some([ORDER_OF]), Some([ORDER])) {
        return Err("that kind is another");
    }
    if bytes(code + MAKES_PEOPLE, PIECE.len()).as_deref() != Some(&PIECE) {
        return Err("the function to copy is another");
    }
    let kind_of = |at: usize| {
        // SAFETY: all numbers; it only says what kind of memory that is.
        let (mut m, size) = (unsafe { std::mem::zeroed::<MEMORY_BASIC_INFORMATION>() }, size_of::<MEMORY_BASIC_INFORMATION>());
        // SAFETY: as above.
        (unsafe { VirtualQuery(at as _, &mut m, size) } != 0).then_some(m)
    };
    let scripts = kind_of(code).ok_or("no memory for the scripts")?.AllocationBase;
    let theirs = |m: &MEMORY_BASIC_INFORMATION| m.AllocationBase == scripts && m.State == MEM_COMMIT && m.Protect == PAGE_READWRITE;
    let mut last = code + LONG as usize;
    // The list of the scripts it knows may lie behind it in the same memory, or somewhere else altogether.
    if let (Some(known), Some(n)) = (pointer(script + 0x148), word(0x144))
        && known > last
        && n < 4096
        && kind_of(known).is_some_and(|m| m.AllocationBase == scripts)
    {
        last = known + n as usize * 24;
    }
    let m = kind_of(last).filter(theirs).ok_or("no memory behind the scripts")?;
    let at = (m.BaseAddress as usize + m.RegionSize).saturating_sub(FROM_END);
    if at < last + ROOM * 17 {
        return Err("no room behind the scripts");
    }
    let from = u32::try_from(at - code).map_err(|_| "too far behind the scripts")?;
    let now = bytes(at - ROOM * 16, ROOM * 17).ok_or("unreadable")?;
    let (before, here) = now.split_at(ROOM * 16);
    let there = here[..35] == piece[..];
    if before.iter().any(|b| *b != 0) || here[if there { 35 } else { 0 }..].iter().any(|b| *b != 0) {
        return Err("the end of the scripts is in use");
    }
    if !there {
        // SAFETY: memory that may be written, looked at just now, that nothing uses: 1100h noughts.
        unsafe { std::ptr::copy_nonoverlapping(piece.as_ptr(), at as *mut u8, piece.len()) };
    }
    Ok(from)
}

/// Whether nothing can be asked for in this round, as the script at work doesn't know [`SCRIPT`].
pub fn not_now() -> bool {
    known().is_some() && script().is_none()
}

/// The function that gives a weapon, as [`SCRIPT`] knows it. Not in every round: a script that knows that one must be
/// at work. `Err` is for good.
pub fn gives() -> Result<Option<u32>, ()> {
    known().ok_or(())?;
    let Some(script) = script() else { return Ok(None) };
    place(script, &piece(GIVES)).map(Some).map_err(|why| {
        static TOLD: std::sync::Once = std::sync::Once::new();
        TOLD.call_once(|| crate::game::log(&format!("weapons: none can be given to a friend's character ({why})")));
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_RESERVE, VirtualAlloc};

    #[test]
    fn a_number_is_hidden_as_the_game_does() {
        // The order in the game's own function is VI_CREATE_PED_ASYNC, and ScriptHook VI puts these two in for a car.
        assert_eq!(hidden(0x4BC_8CF0), PIECE[ITS_ORDER..ITS_ORDER + 4]);
        let car = piece(0x4A8_0260);
        assert_eq!((&car[..21], &car[25..27], &car[31..]), (&PIECE[..21], &PIECE[25..27], &PIECE[31..]));
        assert_eq!(hidden(KIND)[2..], PIECE[ITS_KIND + 2..ITS_KIND + 4]);
        assert_ne!(hidden(KIND), PIECE[ITS_KIND..ITS_KIND + 4]);
    }

    /// Memory of our own laid out as the game's: the script, what it knows, its kinds and its code.
    struct Scripts {
        at: usize,
        size: usize,
    }
    const CODE: usize = 0x20_0000;
    impl Scripts {
        fn put(&self, at: usize, what: &[u8]) {
            assert!(at + what.len() <= self.size);
            // SAFETY: inside the pages of this test.
            unsafe { std::ptr::copy_nonoverlapping(what.as_ptr(), (self.at + at) as *mut u8, what.len()) };
        }
        fn new(size: usize) -> Scripts {
            // SAFETY: fresh pages, kept.
            let at = unsafe { VirtualAlloc(std::ptr::null(), size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
            assert_ne!(at, 0);
            let s = Scripts { at, size };
            let far = |to: usize| (at + to).to_le_bytes();
            s.put(0x10, &SCRIPT.to_le_bytes());
            s.put(0x2C, &4028u32.to_le_bytes());
            s.put(0x30, &far(0x1000));
            s.put(0xE8, &far(CODE));
            s.put(0xF8, &LONG.to_le_bytes());
            s.put(0x144, &1u32.to_le_bytes());
            s.put(0x148, &far(0x600));
            s.put(0x600, &far(0));
            let kind = 0x1000 + KIND as usize * KIND_LONG;
            s.put(kind + 0x1C, &KIND.to_le_bytes());
            s.put(kind + 0x20, &far(0x700));
            s.put(kind + 0x34, &ORDER_OF.to_le_bytes());
            s.put(0x71C, &ORDER.to_le_bytes());
            s.put(CODE, &vec![0x11; LONG as usize]);
            s.put(CODE + MAKES_PEOPLE, &PIECE);
            s
        }
    }

    #[test]
    fn it_is_put_behind_the_scripts_once_and_clear_of_the_script_hooks_own() {
        let s = Scripts::new(CODE + 0x4_0000);
        let mine = piece(GIVES);
        let at = place(s.at, &mine).unwrap() as usize + CODE;
        assert_eq!((at, bytes(s.at + at, 35).unwrap()), (s.size - FROM_END, mine.to_vec()));
        // Where ScriptHook VI looks for noughts, there still are some.
        assert!(bytes(s.at + s.size - 0x1100, 0x1100).unwrap().iter().all(|b| *b == 0));
        assert_eq!(place(s.at, &mine), Ok((at - CODE) as u32));
        // Once it has put its own there, nothing changes for this one.
        s.put(s.size - 0x100, &PIECE);
        assert_eq!(place(s.at, &mine), Ok((at - CODE) as u32));
        assert_eq!(place(s.at, &piece(0x123)), Err("the end of the scripts is in use"));
    }

    #[test]
    fn nothing_is_put_where_anything_is_other_than_known() {
        let bad = |change: &dyn Fn(&Scripts)| {
            let s = Scripts::new(CODE + 0x4_0000);
            change(&s);
            let before = bytes(s.at, s.size).unwrap();
            let why = place(s.at, &piece(GIVES)).unwrap_err();
            assert_eq!(bytes(s.at, s.size).unwrap(), before);
            why
        };
        let kind = 0x1000 + KIND as usize * KIND_LONG;
        assert_eq!(bad(&|s| s.put(0xF8, &[1])), "another version of the scripts");
        assert_eq!(bad(&|s| s.put(0x2C, &KIND.to_le_bytes())), "no kinds");
        assert_eq!(bad(&|s| s.put(kind + 0x34, &[0])), "that kind is another");
        assert_eq!(bad(&|s| s.put(0x71C, &[0])), "that kind is another");
        assert_eq!(bad(&|s| s.put(CODE + MAKES_PEOPLE + 5, &[0])), "the function to copy is another");
        assert_eq!(bad(&|s| s.put(s.size - FROM_END + 80, &[1])), "the end of the scripts is in use");
        assert_eq!(bad(&|s| s.put(s.size - FROM_END - 0x900, &[1])), "the end of the scripts is in use");
        let small = Scripts::new(CODE + LONG as usize + 0x1000);
        assert_eq!(place(small.at, &piece(GIVES)), Err("no room behind the scripts"));
    }

    #[test]
    fn the_script_is_found_among_those_that_one_knows() {
        let (one, other) = (Scripts::new(CODE + 0x4_0000), Scripts::new(CODE + 0x4_0000));
        one.put(0x10, &0x5B5E_EFFEu32.to_le_bytes());
        assert_eq!(among(one.at), None);
        assert_eq!(among(other.at), Some(other.at));
        one.put(0x144, &3u32.to_le_bytes());
        one.put(0x600 + 48, &other.at.to_le_bytes());
        assert_eq!(among(one.at), Some(other.at));
        assert_eq!(among(0x10), None);
    }
}
