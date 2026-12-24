//! Functions of Windows as the game itself gets them: Pengvin puts their places in the game's own list of what it
//! uses, and answers the game's question for any other. Duomp needs three about frames. A guard that sits around one
//! of the game's functions has to say how to get out of it, or an error thrown inside can't pass through.
use std::sync::OnceLock;

fn get<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    super::read(at, &mut b).then_some(b)
}
fn four(at: usize) -> Option<usize> {
    get(at).map(|b| u32::from_le_bytes(b) as usize)
}
fn eight(at: usize) -> Option<usize> {
    get(at).map(|b| u64::from_le_bytes(b) as usize)
}

/// Where the game goes for a function it uses, from the image's own list.
fn import(base: usize, name: &str) -> Option<usize> {
    let head = base + four(base + 0x3C).filter(|h| *h < 0x1000)?;
    if four(head)? != 0x4550 {
        return None;
    }
    let lists = base + four(head + 24 + 112 + 8).filter(|l| *l != 0)?;
    for list in (0..512).map(|i| lists + i * 20) {
        let (names, lib, slots) = (four(list)?, four(list + 12)?, four(list + 16)?);
        if lib == 0 {
            return None;
        }
        if names == 0 {
            continue;
        }
        for i in 0..8192 {
            let one = eight(base + names + i * 8)?;
            if one == 0 {
                break;
            }
            // The highest bit: known by a number, not a name.
            if one >> 63 != 0 {
                continue;
            }
            let mut is = vec![0u8; name.len() + 1];
            if super::read(base + (one & 0x7FFF_FFFF) + 2, &mut is) && is[..name.len()] == *name.as_bytes() && is[name.len()] == 0 {
                return eight(base + slots + i * 8).filter(|at| *at != 0);
            }
        }
    }
    None
}

#[derive(Clone, Copy)]
struct Frames {
    add: usize,
    lookup: usize,
    unwind: usize,
}

fn frames() -> Option<Frames> {
    static FOUND: OnceLock<Option<Frames>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        let base = super::host()?.title_base;
        let [module, place] = [import(base, "GetModuleHandleA")?, import(base, "GetProcAddress")?];
        let ask = |lib: &std::ffi::CStr, name: &std::ffi::CStr| {
            // SAFETY: the game's own two questions, with texts that stay; Pengvin stands by.
            let lib = unsafe { super::call_plain(module, &[lib.as_ptr() as u64]) }.filter(|m| *m != 0)?;
            // SAFETY: as above.
            unsafe { super::call_plain(place, &[lib, name.as_ptr() as u64]) }.filter(|at| *at != 0).map(|at| at as usize)
        };
        let find = |name: &std::ffi::CStr| ask(c"ntdll.dll", name).or_else(|| ask(c"kernel32.dll", name));
        Some(Frames { add: find(c"RtlAddFunctionTable")?, lookup: find(c"RtlLookupFunctionEntry")?, unwind: find(c"RtlVirtualUnwind")? })
    })
}

/// Tells how to get out of code at `base`: `n` entries of three numbers each, counted from `base`.
///
/// # Safety
/// The entries and what they name stay as they are for as long as the game runs.
pub unsafe fn tell_frames(list: *const [u32; 3], n: usize, base: usize) -> bool {
    // SAFETY: by the caller.
    frames().is_some_and(|f| unsafe { super::call_plain(f.add, &[list as u64, n as u64, base as u64]) }.is_some_and(|r| r & 0xFF != 0))
}

/// Room for the registers as the system's functions about frames take them, in the places they have there.
#[repr(C, align(16))]
struct Registers([u64; 0x4D0 / 8]);
const RSP: usize = 0x98 / 8;
const RSI: usize = 0xA8 / 8;
const RIP: usize = 0xF8 / 8;

/// Goes one step out of code at `inside`, as the system does for an error: where that leads, with the stack and rsi
/// as they are then. `base` is what the entry must be counted from.
pub fn step_out(inside: usize, stack: usize, base: usize) -> Option<[u64; 3]> {
    let f = frames()?;
    let mut from = 0u64;
    // SAFETY: a question about an address, with room for the answer.
    let entry = unsafe { super::call_plain(f.lookup, &[inside as u64, &raw mut from as u64, 0]) }.filter(|e| *e != 0)?;
    if from != base as u64 {
        return None;
    }
    let mut r = Box::new(Registers([0; 0x4D0 / 8]));
    (r.0[RIP], r.0[RSP]) = (inside as u64, stack as u64);
    let (mut data, mut frame) = (0u64, 0u64);
    let with = [0, from, inside as u64, entry, &raw mut *r as u64, &raw mut data as u64, &raw mut frame as u64, 0];
    // SAFETY: the system's own function, with a copy of registers and a stack of ours.
    unsafe { super::call_plain(f.unwind, &with) }?;
    Some([r.0[RIP], r.0[RSI], r.0[RSP]])
}
