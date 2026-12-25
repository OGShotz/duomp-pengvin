//! Duomp as a native mod for Pengvin (https://github.com/bit-twins/PengVIn-for-RDNA1, GPL-3.0-or-later), Linux.
//!
//! On Windows Duomp sits on a script hook, ScriptHook VI. This is that hook's part, done with what Pengvin
//! hands its mods: the same table of functions ([`TABLE`]), so the rest of Duomp doesn't know the difference.
//!
//! - The game's functions: Pengvin calls them, and stands by if one fails. What each name stands for is in
//!   `pengvin/natives.in`, from the hook's own table.
//! - Rounds: Pengvin has one a frame, on a script's thread. Some things only work in the round of a script that
//!   may own things; for those Pengvin shows every script as it comes along ([`each_script`]).
//! - Making people and vehicles: the hook runs a piece of the story's script for that. Pengvin's own mods ask the
//!   same function of the game directly, with the running script's own kind of task (villain-wear's
//!   preview_copy.rs and downtown.rs there), and so does this.
//! - The internet: Pengvin takes it away from the game, so what goes over it is a program of its own
//!   ([`remote`], `duomp-net`), which a mod may start when its mod.toml says so.
//! - Guards that sit around one of the game's functions tell Windows how to get out of them, for errors that are
//!   thrown inside. So they do here: Pengvin has those functions of Windows for the game ([`pe`]).
//! - Changes to the game's code go in as the mod is loaded, before any of the game runs.

pub(crate) mod boot;
pub(crate) mod c;
#[path = "clip.rs"]
pub mod clipboard;
use clipboard as clip;
mod keeps;
pub use keeps::{at_start as saves_at_start, title_dir};
pub(crate) mod pe;
pub mod remote;
pub(crate) mod typed;
pub(crate) mod update;
pub mod voice;
pub(crate) mod wine;

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use pengvin_mod::overlay::Overlay;
use pengvin_mod::{ABI_VERSION, HostApi, ModCallbacks, Utf8};

use crate::game::{self, Api, Entity, KeyFn, TickFn};

struct Given(&'static HostApi);
// SAFETY: Pengvin's table never changes, and what is in it may be called from any thread that it says.
unsafe impl Send for Given {}
// SAFETY: as above.
unsafe impl Sync for Given {}
static HOST: OnceLock<Given> = OnceLock::new();

fn host() -> Option<&'static HostApi> {
    HOST.get().map(|h| h.0)
}

const ERROR: u8 = 0;
const INFO: u8 = 2;

fn say(h: &HostApi, level: u8, text: &str) {
    // SAFETY: Pengvin copies the text before it comes back.
    unsafe { (h.log)(h.ctx, level, Utf8::new(text)) }
}
/// A line for the mod's own log file.
pub fn write_down(line: &str) {
    if let Some(h) = host() {
        say(h, INFO, line);
    }
}
fn toast(h: &HostApi, text: &str) {
    // SAFETY: as above.
    unsafe { (h.toast)(h.ctx, Utf8::new(text), 12_000) }
}

/// Runs something of ours that calls the game's code by its address, or reads through its pointers. `None` when it
/// failed: Pengvin takes the thread back out of there, so nothing in it may need to be tidied up.
pub fn guarded<R>(f: impl FnOnce() -> R) -> Option<R> {
    let Some(h) = host() else { return Some(f()) };
    struct Slot<F, R>(Option<F>, Option<R>);
    extern "win64" fn run<F: FnOnce() -> R, R>(slot: *mut Slot<F, R>) -> u64 {
        // SAFETY: the slot below, which outlives the call.
        let slot = unsafe { &mut *slot };
        slot.1 = slot.0.take().map(|f| f());
        1
    }
    fn of<F: FnOnce() -> R, R>(_: &Slot<F, R>) -> extern "win64" fn(*mut Slot<F, R>) -> u64 {
        run::<F, R>
    }
    let mut slot = Slot(Some(f), None);
    let (at, with) = (of(&slot) as *const () as usize, [&raw mut slot as u64]);
    let (mut back, mut signal) = (0u64, 0u32);
    // SAFETY: our own function of the kind Pengvin calls, with its one argument.
    let ok = unsafe { (h.memory.call_win64)(at, with.as_ptr(), 1, &mut back, &mut signal) };
    if ok { slot.1.take() } else { None }
}

// Calls what is at the eighth argument with the first six as they came, and the first four of them in the other
// kind of register too, so it doesn't matter which of them are fractions.
core::arch::global_asm!(
    ".text",
    ".p2align 4",
    ".globl duomp_both_kinds",
    ".hidden duomp_both_kinds",
    ".type duomp_both_kinds, @function",
    "duomp_both_kinds:",
    "movq xmm0, rcx",
    "movq xmm1, rdx",
    "movq xmm2, r8",
    "movq xmm3, r9",
    "mov rax, [rsp + 0x40]",
    "jmp rax",
    ".size duomp_both_kinds, . - duomp_both_kinds",
);
unsafe extern "C" {
    fn duomp_both_kinds();
}

/// Calls a function that takes whole numbers only, eight at most. `None` when it failed.
///
/// # Safety
/// The function is there and takes these.
pub(crate) unsafe fn call_plain(at: usize, with: &[u64]) -> Option<u64> {
    let (mut back, mut signal) = (0u64, 0u32);
    // SAFETY: by the caller; Pengvin copies the numbers.
    host().filter(|h| with.len() <= 8 && unsafe { (h.memory.call_win64)(at, with.as_ptr(), with.len(), &mut back, &mut signal) }).map(|_| back)
}

/// Calls a function of the game, or the signal it failed with.
///
/// # Safety
/// The function is there and takes these.
pub unsafe fn call_game(at: usize, with: &[u64; 6]) -> Result<u64, u32> {
    let all = [with[0], with[1], with[2], with[3], with[4], with[5], 0, at as u64];
    let (mut back, mut signal) = (0u64, 0u32);
    let through = duomp_both_kinds as *const () as usize;
    // SAFETY: by the caller; the piece of code above only passes them on.
    let ok = unsafe {
        match host() {
            Some(h) => (h.memory.call_win64)(through, all.as_ptr(), 8, &mut back, &mut signal),
            None => {
                type All = extern "win64" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> u64;
                back = std::mem::transmute::<usize, All>(through)(all[0], all[1], all[2], all[3], all[4], all[5], all[6], all[7]);
                true
            }
        }
    };
    if ok { Ok(back) } else { Err(signal) }
}

/// The game's own memory of the thread that asks, or 0.
pub fn thread_block() -> usize {
    host().map_or(0, |h| (h.memory.title_tls_block)())
}

pub fn patch(at: usize, was: &[u8], to: &[u8]) -> bool {
    #[cfg(test)]
    if host().is_none() {
        // No Pengvin in a test: what is changed there is code of our own.
        let mut now = vec![0u8; was.len()];
        let ok = was.len() == to.len() && duomp_win::copy(at, &mut now) && now == was;
        let (first, end) = (at & !0xFFF, (at + to.len()).next_multiple_of(0x1000));
        // SAFETY: a test's own pages, writable for as long as this takes; they stay runnable throughout.
        return ok && unsafe {
            let all = |may| libc::mprotect(first as *mut _, end - first, may) == 0;
            let done = all(libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC);
            if done {
                std::ptr::copy_nonoverlapping(to.as_ptr(), at as *mut u8, to.len());
            }
            done && all(libc::PROT_READ | libc::PROT_EXEC)
        };
    }
    let Some(h) = host() else { return false };
    // SAFETY: Pengvin compares what is there first, and only writes over exactly that.
    was.len() == to.len() && unsafe { (h.memory_ext.patch_live)(h.memory_ext.ctx, at, was.as_ptr(), to.as_ptr(), to.len()) }
}

// ---------------------------------------------------------------- the game's functions

static NATIVES: &[(u32, u64, u32)] = &include!("../../pengvin/natives.in");
const NAMED: u64 = 0x5649_0000_0000_0000;

/// The game's number for a function and where it is in this build, by the hook's number or the game's own.
fn native(id: u64) -> Option<(u64, u32)> {
    if id & 0xFFFF_FFFF_0000_0000 == NAMED {
        let i = NATIVES.binary_search_by_key(&(id as u32), |n| n.0).ok()?;
        return Some((NATIVES[i].1, NATIVES[i].2));
    }
    static BY_ID: OnceLock<HashMap<u64, u32>> = OnceLock::new();
    BY_ID.get_or_init(|| NATIVES.iter().map(|n| (n.1, n.2)).collect()).get(&id).map(|at| (id, *at))
}

const RECT: u64 = game::hash("UI_DRAW_RECT");
const TEXT: u64 = game::hash("UI_DRAW_TEXT");
const HOLD: u64 = game::hash("UI_DISABLE_MENU_CONTROLS");
const OWNS: u64 = game::hash("VI_COOP_REQUEST_PED_REMOVAL_CONTEXT");

const MOST_CELLS: usize = 32;
struct Asking {
    id: Cell<u64>,
    cells: Cell<[u64; MOST_CELLS]>,
    n: Cell<usize>,
}
thread_local! {
    // Only cells, which nothing holds on to: a function that fails takes this thread out of the middle.
    static ASKING: Asking = const { Asking { id: Cell::new(0), cells: Cell::new([0; MOST_CELLS]), n: Cell::new(0) } };
    static ANSWER: std::cell::UnsafeCell<[u64; 16]> = const { std::cell::UnsafeCell::new([0; 16]) };
    /// In [`each_script`], where Pengvin doesn't call the game's functions for a mod.
    static BETWEEN: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "C" fn native_init(id: u64) {
    ASKING.with(|a| {
        a.id.set(id);
        a.n.set(0);
    });
}
unsafe extern "C" fn native_push64(v: u64) {
    ASKING.with(|a| {
        let (n, mut all) = (a.n.get(), a.cells.get());
        if n < MOST_CELLS {
            all[n] = v;
            a.cells.set(all);
        }
        a.n.set(n + 1);
    });
}
unsafe extern "C" fn native_call() -> *const u64 {
    let (id, cells, n) = ASKING.with(|a| (a.id.get(), a.cells.get(), a.n.get()));
    let Some(out) = (n <= MOST_CELLS).then(|| ask(id, &cells[..n])).flatten() else { return std::ptr::null() };
    ANSWER.with(|a| {
        // SAFETY: this thread's own, written here only and read before the next question.
        unsafe { *a.get() = out };
        a.get().cast()
    })
}

fn ask(id: u64, cells: &[u64]) -> Option<[u64; 16]> {
    let mut out = [0u64; 16];
    match id {
        RECT if cells.len() >= 5 => draw(Drawn::Rect(std::array::from_fn(|i| game::unf(cells[i])), cells[4] as u32)),
        TEXT if cells.len() >= 7 => {
            // SAFETY: the caller's own text, ended by a nought, for the length of this call.
            let text = unsafe { CStr::from_ptr(cells[0] as *const c_char) }.to_string_lossy().into_owned();
            draw(Drawn::Text(text, std::array::from_fn(|i| game::unf(cells[i + 1])), cells[5] as u32, cells[6] as i32));
        }
        HOLD => MENU_CONTROLS.iter().for_each(|c| {
            ask(game::hash("DISABLE_CONTROL_ACTION"), &[0, u64::from(*c), 0]);
        }),
        OWNS => out[0] = may_own().into(),
        _ => {
            let (id, at) = native(id)?;
            let h = host()?;
            // SAFETY: cells laid out for this function by the caller, and room for all it may answer.
            let ok = if BETWEEN.get() {
                (h.natives.exists)(id) && unsafe { straight(at, cells, &mut out) }
            } else {
                unsafe { (h.natives.invoke)(id, cells.as_ptr(), cells.len(), out.as_mut_ptr(), out.len()) }
            };
            if !ok {
                game::failing(0xC000_0005); // the number Windows has for it: what asked is told so
                return None;
            }
        }
    }
    Some(out)
}

/// As Pengvin itself calls one (script_hook.rs, `invoke_native_16_guarded`).
///
/// # Safety
/// The cells are what the function at this place in the game takes.
unsafe fn straight(at: u32, cells: &[u64], out: &mut [u64; 16]) -> bool {
    #[repr(C)]
    struct Context {
        args: *mut u64,
        ret: *mut u64,
        argc: i32,
        retc: u32,
    }
    #[repr(C, align(16))]
    struct Cells<const N: usize>([u64; N]);
    let Some(base) = crate::world::base() else { return false };
    let (mut args, mut ret) = (Cells([0; MOST_CELLS]), Cells([0u64; 16]));
    args.0[..cells.len()].copy_from_slice(cells);
    let mut c = Context { args: args.0.as_mut_ptr(), ret: ret.0.as_mut_ptr(), argc: cells.len() as i32, retc: 0 };
    // SAFETY: by the caller; the one argument is the piece above.
    let ok = unsafe { call_game(base + at as usize, &[&raw mut c as u64, 0, 0, 0, 0, 0]) }.is_ok();
    *out = ret.0;
    ok
}

/// The hashes of the names in ScriptHook VI's vi_ui_adapters.h: what a menu on the screen keeps from the game.
const MENU_CONTROLS: [u32; 14] = {
    const fn h(name: &str) -> u32 {
        game::hash(name) as u32
    }
    [h("INPUT_FRONTEND_UP"), h("INPUT_FRONTEND_DOWN"), h("INPUT_FRONTEND_LEFT"), h("INPUT_FRONTEND_RIGHT"), h("INPUT_FRONTEND_ACCEPT"),
        h("INPUT_FRONTEND_CANCEL"), h("INPUT_FRONTEND_RDOWN"), h("INPUT_FRONTEND_RRIGHT"), h("INPUT_PHONE"), h("INPUT_CHARACTER_WHEEL"),
        h("INPUT_SELECT_WEAPON_UNARMED"), h("INPUT_ATTACK"), h("INPUT_AIM"), h("INPUT_MELEE_ATTACK")]
};

const OWNER: usize = 0x0A5_4D90;
/// Whether the script that is running may own things: the game asks this before one takes over or deletes a character
/// (ScriptHook VI as changed by 4PlayersCoop, HasCoopPedRemovalContext, GPL-3.0).
fn may_own() -> bool {
    // SAFETY: the game's own question, at its place in the one build `base` accepts. It takes nothing.
    crate::world::base().is_some_and(|b| matches!(unsafe { call_game(b + OWNER, &[0; 6]) }, Ok(r) if r != 0))
}

unsafe extern "C" fn native_exists(id: u64) -> i32 {
    let ours = matches!(id, RECT | TEXT | HOLD | OWNS);
    (ours || native(id).is_some_and(|n| host().is_some_and(|h| (h.natives.exists)(n.0)))).into()
}

// ---------------------------------------------------------------- everybody there is

const PEOPLE: usize = 0xABB_6918;
const VEHICLES: usize = 0xABB_E8C8;
const HANDLE_OF: usize = 0x02A_6520;
const HANDLE_OF_IS: [u8; 16] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38, 0xC5, 0xF8, 0x57, 0xC0, 0x48, 0x89, 0xD6];

/// As the game goes through one of its lists itself (ScriptHook VI, vi_ecs.h, `LiveItems`, GPL-3.0).
fn listed(pool: usize) -> Option<Vec<usize>> {
    let [lo, hi, size, places] = crate::world::read::<4>(pool)?;
    let first = lo as usize | (hi as usize) << 32;
    let [lo, hi, must] = crate::world::read::<3>(pool + 0x28)?;
    let about = lo as usize | (hi as usize) << 32;
    if first == 0 || about == 0 || size == 0 || places > 0x1_0000 {
        return None;
    }
    let all = crate::world::bytes(about, places as usize * 4)?;
    let there = |b: &[u8]| must & !u32::from_le_bytes([b[0], b[1], b[2], b[3]]) == 0;
    Some(all.chunks_exact(4).enumerate().filter(|(_, b)| there(b)).map(|(i, _)| first + size as usize * i).collect())
}

unsafe extern "C" fn world_get_all(kind: u32, out: *mut Entity, most: i32) -> i32 {
    static SAME: OnceLock<bool> = OnceLock::new();
    let find = || {
        let base = crate::world::base()?;
        if !*SAME.get_or_init(|| crate::world::bytes(base + HANDLE_OF, 16).is_some_and(|b| b == HANDLE_OF_IS)) {
            return None;
        }
        let [lo, hi] = crate::world::read::<2>(base + if kind == 0 { PEOPLE } else { VEHICLES })?;
        let all = listed(lo as usize | (hi as usize) << 32)?;
        let mut n = 0;
        for at in all.into_iter().take(usize::try_from(most).unwrap_or(0)) {
            let mut e = Entity::default();
            // SAFETY: the game's own function, its bytes just checked: a thing of the game's to what scripts call it by.
            if unsafe { call_game(base + HANDLE_OF, &[at as u64, &raw mut e as u64, 2, 0, 0, 0]) }.is_ok() {
                // SAFETY: the caller's list has room for `most`.
                unsafe { out.add(n).write(e) };
                n += 1;
            }
        }
        Some(n as i32)
    };
    find().unwrap_or(0)
}

// ---------------------------------------------------------------- making people and vehicles

const PERSON: u32 = 0x18247;
const MAKE_PERSON: u64 = 0x84FA_C91E_D5FE_7B56;
const MAKE_VEHICLE: u64 = 0xE964_9529_58DE_F7B3;
/// `VI_CREATE_OBJECT_ASYNC` and `VI_GIVE_ITEM_TO_PED_ASYNC`: as many cells as they read, then what kind of task it is.
const MAKE_OBJECT: (&str, usize) = ("VI_CREATE_OBJECT_ASYNC", 10);
const GIVE: (&str, usize) = ("VI_GIVE_ITEM_TO_PED_ASYNC", 9);
const OBJECT_TASK: u64 = 0x5A67_CA80_1EB4_3EC7;
const PERSON_TASK: u64 = 0x50C4_00F3_3D4A_0D55;
const VEHICLE_TASK: u64 = 0xB160_382E_3F59_FF92;
const PIN: usize = 0x381_A110;
const UNPIN: usize = 0x205_D410;
const PIN_IS: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x89, 0xD7];
const UNPIN_IS: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x83, 0x39, 0x00];

fn word(at: usize) -> Option<usize> {
    crate::world::read::<2>(at).map(|[lo, hi]| lo as usize | (hi as usize) << 32).filter(|p| *p != 0)
}

/// The script that is running on this thread now.
fn program() -> Option<usize> {
    let thread = host().map(|h| (h.natives.script_thread)()).filter(|t| *t != 0)?;
    word(word(thread + 0x48)? + 8)
}

/// What the running script calls a task that ends with a person, or with a vehicle; not every script knows both
/// (Pengvin, downtown.rs, `find_token`).
fn task_kind(program: usize, kind: u64) -> Option<u32> {
    const RECORD: usize = 136;
    let (table, [count]) = (word(program + 0x148)?, crate::world::read::<1>(program + 0x144)?);
    for i in 0..count.min(64) as usize {
        let entry = table + i * 24;
        let (Some(module), Some([first, end])) = (word(entry), crate::world::read::<2>(entry + 16)) else { continue };
        let Some(records) = word(module + 0x30) else { continue };
        let mut at = first;
        while at < end {
            let n = (end - at).min(512);
            let Some(b) = crate::world::bytes(records + (at - first) as usize * RECORD, n as usize * RECORD) else { break };
            if let Some(k) = b.chunks_exact(RECORD).position(|r| r[0x10..0x18] == kind.to_le_bytes()) {
                return Some(at + k as u32);
            }
            at += n;
        }
    }
    None
}

fn task_for(wrapper: u32) -> Option<u32> {
    static KNOWN: Mutex<Option<HashMap<(usize, u64), Option<u32>>>> = Mutex::new(None);
    let kind = match wrapper {
        PERSON => PERSON_TASK,
        game::MAKES_OBJECTS => OBJECT_TASK,
        // What is given is a thing of the game too, and ends its task the way a vehicle does (VISE, item_give.cpp).
        _ => VEHICLE_TASK,
    };
    let program = program()?;
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = known.get_or_insert_default();
    if known.len() > 4096 {
        known.clear();
    }
    *known.entry((program, kind)).or_insert_with(|| task_kind(program, kind))
}

/// Whether the script that is running now can be asked to make this.
pub fn can_make(wrapper: u32) -> bool {
    task_for(wrapper).is_some()
}

#[repr(C, align(16))]
struct Holder([u32; 8]);

/// Asks the game for a person or a vehicle: the task that makes it, and what holds that task.
pub fn make(wrapper: u32, with: &[u64; 13]) -> Option<(u64, u64)> {
    static SAME: OnceLock<bool> = OnceLock::new();
    let base = crate::world::base()?;
    let is = |at: usize, b: &[u8]| crate::world::bytes(base + at, b.len()).is_some_and(|now| now == b);
    if !*SAME.get_or_init(|| is(PIN, &PIN_IS) && is(UNPIN, &UNPIN_IS)) {
        return None;
    }
    let (what, n) = match wrapper {
        PERSON => (MAKE_PERSON, 13),
        game::MAKES_OBJECTS => (game::hash(MAKE_OBJECT.0), MAKE_OBJECT.1),
        game::GIVES => (game::hash(GIVE.0), GIVE.1),
        _ => (MAKE_VEHICLE, 13),
    };
    let mut cells = [0u64; 14];
    cells[..n].copy_from_slice(&with[..n]);
    cells[n] = task_for(wrapper)?.into();
    let task = ask(what, &cells[..=n])?[0];
    crate::world::bytes(task as usize, 0x40)?;
    let holder = Box::into_raw(Box::new(Holder([0; 8])));
    // SAFETY: the game's own function, its bytes checked, with a holder of ours that stays where it is.
    let held = unsafe { call_game(base + PIN, &[holder as u64, task, 0, 0, 0, 0]) }.is_ok();
    // SAFETY: ours, filled by the call above.
    (held && unsafe { (*holder).0[0] } != 0).then_some((task, holder as u64))
}

unsafe extern "C" fn script_object_unpin(pin: u64) -> i32 {
    let Some(base) = crate::world::base().filter(|_| pin != 0) else { return -1 };
    // SAFETY: what [`make`] gave, given back once; the game keeps nothing of it after this.
    unsafe {
        let ok = call_game(base + UNPIN, &[pin, 0, 0, 0, 0, 0]).is_ok();
        if ok {
            drop(Box::from_raw(pin as *mut Holder));
        }
        if ok { 0 } else { -1 }
    }
}
unsafe extern "C" fn script_object_pin(_: u64, _: *mut u64) -> i32 {
    -1 // `make` holds it already
}
unsafe extern "C" fn script_function_call(_: u32, _: u32, _: *const u64, _: u32, _: *mut u64, _: u32) -> i32 {
    -1 // `make` asks the game itself
}

// ---------------------------------------------------------------- what is drawn

enum Drawn {
    Rect([f32; 4], u32),
    Text(String, [f32; 3], u32, i32),
}
/// What this frame draws so far, and what the last one drew.
static DRAWING: Mutex<Vec<Drawn>> = Mutex::new(Vec::new());
static SHOWN: Mutex<Vec<Drawn>> = Mutex::new(Vec::new());

fn draw(what: Drawn) {
    if !BETWEEN.get() {
        DRAWING.lock().unwrap_or_else(|e| e.into_inner()).push(what);
    }
}
fn colour(rgba: u32) -> [f32; 4] {
    rgba.to_be_bytes().map(|c| f32::from(c) / 255.0)
}
/// The hook's letters are this share of the picture high, times their size.
const LETTERS: f32 = 0.06;

unsafe extern "C" fn overlay(_: usize, on: *const Overlay) {
    // SAFETY: Pengvin's, for the length of this call.
    let Some(on) = (unsafe { on.as_ref() }) else { return };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
        if shown.is_empty() || !(on.width > 0.0 && on.height > 0.0) {
            return;
        }
        let (w, h) = (on.width, on.height);
        let tall = on.measure("Ag", 1.0).1;
        let unit = if tall > 0.1 { h * LETTERS / tall } else { 1.0 };
        for d in shown.iter() {
            match d {
                Drawn::Rect(r, c) => on.rect(r[0] * w, r[1] * h, r[2] * w, r[3] * h, colour(*c), 0.0),
                Drawn::Text(t, [x, y, size], c, align) => {
                    // SAFETY: Pengvin copies the text before it comes back.
                    let [r, g, b, a] = colour(*c);
                    unsafe { (on.text)(on.ctx, x * w, y * h, Utf8::new(t), size * unit, r, g, b, a, *align) }
                }
            }
        }
    }));
}

// ---------------------------------------------------------------- the table, and the rounds

unsafe extern "C" fn log(text: *const c_char) {
    if let Some(h) = host() {
        // SAFETY: a C string of Duomp's own.
        say(h, INFO, &unsafe { CStr::from_ptr(text) }.to_string_lossy());
    }
}
unsafe extern "C" fn game_build() -> u32 {
    host().map_or(0, |h| h.title_timestamp)
}

static ROUND: Mutex<Option<(TickFn, KeyFn)>> = Mutex::new(None);
unsafe extern "C" fn tick_register(_: *const c_void, tick: TickFn, _: *mut c_void) -> i32 {
    ROUND.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert((tick, no_key)).0 = tick;
    0
}
unsafe extern "C" fn keyboard_register(key: KeyFn, _: *mut c_void) -> i32 {
    ROUND.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert((no_tick, key)).1 = key;
    0
}
unsafe extern "C" fn no_tick(_: *mut c_void) {}
unsafe extern "C" fn no_key(_: u32, _: i32, _: *mut c_void) {}

static TABLE: OnceLock<Api> = OnceLock::new();
fn table() -> &'static Api {
    TABLE.get_or_init(|| Api::of(game::Hook {
        log, game_build, native_init, native_push64, native_call, keyboard_register, tick_register, world_get_all, native_exists,
        script_function_call, script_object_pin, script_object_unpin,
    }))
}

const NOT_YET: u32 = 0;
const RUNS: u32 = 1;
const OFF: u32 = 2;
static STATE: AtomicU32 = AtomicU32::new(NOT_YET);
static TOLD: AtomicBool = AtomicBool::new(false);
static WAITED: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn tick(_: usize, _: u32, _: f64, player: bool) {
    let _ = catch_unwind(|| {
        if STATE.load(Relaxed) == NOT_YET {
            // The player is there: so is all the rest. Before that some of the game's functions have nothing to say.
            if !player || WAITED.fetch_add(1, Relaxed) < 30 {
                return;
            }
            // SAFETY: the table above.
            let state = match unsafe { crate::plugin::meet(table()) } {
                Ok(()) => {
                    game::log("Duomp ready: F6 opens the menu");
                    RUNS
                }
                Err(why) => {
                    if let Some(h) = host() {
                        say(h, ERROR, &format!("not started: {why}"));
                        toast(h, &format!("Duomp isn't running: {why}"));
                    }
                    OFF
                }
            };
            STATE.store(state, Relaxed);
            if let Some(h) = host().filter(|_| state == RUNS && !TOLD.swap(true, Relaxed)) {
                toast(h, concat!("Duomp ", env!("CARGO_PKG_VERSION"), " for Pengvin: F6 opens the menu"));
            }
        }
        if STATE.load(Relaxed) != RUNS {
            return;
        }
        typed::pass_on();
        let round = ROUND.lock().unwrap_or_else(|e| e.into_inner()).map(|r| r.0);
        if let Some(round) = round {
            // SAFETY: Duomp's own, on the script's thread as it wants to be called.
            unsafe { round(std::ptr::null_mut()) };
        }
        typed::want(crate::plugin::types());
        let new = std::mem::take(&mut *DRAWING.lock().unwrap_or_else(|e| e.into_inner()));
        *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = new;
    });
}

/// Every script as it comes along. Things are made, taken over and deleted in the round of one that may own them.
/// True keeps Pengvin showing the rest of this frame's scripts too.
unsafe extern "C" fn each_script(_: usize, _: usize, _: u32) -> bool {
    if STATE.load(Relaxed) != RUNS || !game::waits_for_a_script() {
        return false;
    }
    struct Over;
    impl Drop for Over {
        fn drop(&mut self) {
            BETWEEN.set(false);
        }
    }
    BETWEEN.set(true);
    let _over = Over;
    let _ = catch_unwind(|| {
        if may_own() {
            crate::plugin::between();
        }
    });
    game::waits_for_a_script()
}

unsafe extern "C" fn on_key(_: usize, vk: u8, down: bool, _: u16, modifiers: u8) -> bool {
    let _ = catch_unwind(|| {
        duomp_win::MODIFIERS.store(modifiers, Relaxed);
        if vk == 0x14 && down {
            duomp_win::CAPITALS.fetch_xor(1, Relaxed);
        }
        let round = ROUND.lock().unwrap_or_else(|e| e.into_inner()).map(|r| r.1);
        if let Some(key) = round {
            // SAFETY: Duomp's own; it only writes the key down.
            unsafe { key(vk.into(), down.into(), std::ptr::null_mut()) };
        }
    });
    // Only as they go down: one the game saw go down it has to see come up.
    down && crate::plugin::keeps_keys()
}

unsafe extern "C" fn shutdown(_: usize) {
    STATE.store(OFF, Relaxed);
    let _ = catch_unwind(crate::plugin::end);
}

#[unsafe(no_mangle)]
extern "C" fn duomp_read(from: *const c_void, to: *mut c_void, n: usize) -> i32 {
    // SAFETY: our C files, with a buffer of this size.
    let to = unsafe { std::slice::from_raw_parts_mut(to.cast::<u8>(), n) };
    read(from as usize, to).into()
}

fn read(from: usize, to: &mut [u8]) -> bool {
    // SAFETY: Pengvin checks where it reads from; the room is ours.
    host().is_some_and(|h| unsafe { (h.memory.read)(from, to.as_mut_ptr(), to.len()) })
}

/// Where Duomp keeps its own files, and where the mod itself is.
static PLACES: OnceLock<[PathBuf; 2]> = OnceLock::new();
pub fn mod_dir() -> Option<&'static PathBuf> {
    PLACES.get().map(|p| &p[1])
}

unsafe fn begin(h: &'static HostApi, back: &mut ModCallbacks) -> Result<(), String> {
    if h.abi_version != ABI_VERSION || (h.size as usize) < size_of::<HostApi>() {
        return Err("it needs a newer Pengvin, one whose mod interface is 1.4 or later".into());
    }
    if h.title_timestamp != game::BUILD {
        return Err(format!("it is made for game version 1.0.2.1, and this is another one ({})", h.title_timestamp));
    }
    // SAFETY: Pengvin's own two paths, which it keeps.
    let path = |p: Utf8| unsafe { p.text(4096) }.map(PathBuf::from).ok_or("Pengvin didn't say where its mods are");
    let (data, own) = (path(h.data_dir)?, path(h.mod_dir)?);
    std::fs::create_dir_all(&data).map_err(|e| format!("its folder {} can't be made: {e}", data.display()))?;
    let _ = PLACES.set([data.clone(), own]);
    let _ = HOST.set(Given(h));
    let _ = duomp_win::HOST.set(duomp_win::Host {
        read,
        thread: || host().map_or(0, |h| (h.memory.win32_tid)()),
        key_down: |vk| host().is_some_and(|h| (h.input.is_key_down)(vk)),
    });
    crate::plugin::begin(data);
    // SAFETY: a function of this mod's, which stays loaded.
    unsafe { (h.memory_ext.register_script_observer)(h.memory_ext.ctx, each_script, 0) };
    *back = ModCallbacks {
        size: back.size, user: 0, tick: Some(tick), overlay: Some(overlay), on_key: Some(on_key), on_mouse: None, on_gamepad: None, shutdown: Some(shutdown),
    };
    Ok(())
}

/// Pengvin calls this once it has loaded the mod, before any of the game runs.
///
/// # Safety
/// Pengvin's own two tables.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pengvin_mod_entry(host: *const HostApi, back: *mut ModCallbacks) -> bool {
    // SAFETY: by the caller. The first stays for as long as the game runs.
    let (Some(h), Some(back)) = (unsafe { host.as_ref::<'static>() }, unsafe { back.as_mut() }) else { return false };
    // SAFETY: as above.
    match catch_unwind(AssertUnwindSafe(|| unsafe { begin(h, back) })) {
        Ok(Ok(())) => true,
        Ok(Err(why)) => {
            say(h, ERROR, &format!("Duomp can't run here: {why}"));
            false
        }
        Err(_) => {
            say(h, ERROR, "Duomp can't run here: an error of its own");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_leads_to_the_games_own_number() {
        assert!(NATIVES.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(native(game::hash("PLAYER_PED_ID")), Some((0x6471_F11F_F69D_8A77, 0x450_4480)));
        assert_eq!(native(MAKE_PERSON), Some((MAKE_PERSON, 0x4BC_8CF0)));
        assert_eq!(native(game::hash("VI_CREATE_VEHICLE_ASYNC")), Some((MAKE_VEHICLE, 0x4A8_0260)));
        assert_eq!(native(game::hash("NO_SUCH_THING_AT_ALL")), None);
        assert_eq!(MENU_CONTROLS[0], game::hash("input_frontend_up") as u32);
    }

    #[test]
    fn every_function_duomp_cannot_do_without_is_in_the_table() {
        for n in game::NEEDED {
            assert!(matches!(game::hash(n), RECT | TEXT | HOLD | OWNS) || native(game::hash(n)).is_some(), "{n}");
        }
    }

    #[test]
    fn whole_numbers_and_fractions_both_arrive() {
        extern "win64" fn mixed(a: u64, b: f32, c: u64, d: f32, e: u64, f: u64) -> u64 {
            assert_eq!((a, b, c, d, e, f), (1, 2.5, 3, 4.5, 5, 6));
            99
        }
        let with = [1, game::f(2.5), 3, game::f(4.5), 5, 6];
        // SAFETY: the function above takes these.
        assert_eq!(unsafe { call_game(mixed as *const () as usize, &with) }, Ok(99));
        assert_eq!(guarded(|| 7), Some(7));
    }

    #[test]
    fn a_list_of_the_games_gives_the_live_ones() {
        let about = [0x20u32, 0, 0x20, 0x21, 0];
        let mut pool = [0u32; 14];
        pool[0] = 0x1000;
        (pool[2], pool[3]) = (0x100, 5);
        let at = about.as_ptr() as u64;
        (pool[10], pool[11], pool[12]) = (at as u32, (at >> 32) as u32, 0x20);
        assert_eq!(listed(pool.as_ptr() as usize), Some(vec![0x1000, 0x1200, 0x1300]));
        assert_eq!(listed(16), None);
    }

    #[test]
    fn a_script_that_knows_the_task_is_found_by_its_kind() {
        let mut records = vec![0u8; 136 * 3];
        records[136 * 2 + 0x10..][..8].copy_from_slice(&PERSON_TASK.to_le_bytes());
        let mut module = [0u64; 8];
        module[6] = records.as_ptr() as u64;
        let imports = [module.as_ptr() as u64, 0, 40 | 43 << 32];
        let mut program = [0u64; 0x150 / 8 + 1];
        program[0x140 / 8] = 1 << 32;
        program[0x148 / 8] = imports.as_ptr() as u64;
        let at = program.as_ptr() as usize;
        assert_eq!((task_kind(at, PERSON_TASK), task_kind(at, VEHICLE_TASK)), (Some(42), None));
    }
}
