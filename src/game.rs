use std::ffi::{CString, c_char, c_void};
use std::sync::OnceLock;

use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};

use crate::world::Off;

#[cfg(test)]
pub mod pretend;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Entity {
    pub lo: u64,
    pub hi: u64,
}

impl Entity {
    #[track_caller]
    pub fn some(self) -> Option<Entity> {
        (self.lo != 0 || self.hi != 0).then_some(self)
    }
}

/// What the Linux build puts in the table: all that is used of it here.
#[cfg(target_os = "linux")]
pub struct Hook {
    pub log: unsafe extern "C" fn(*const c_char),
    pub game_build: unsafe extern "C" fn() -> u32,
    pub native_init: unsafe extern "C" fn(u64),
    pub native_push64: unsafe extern "C" fn(u64),
    pub native_call: unsafe extern "C" fn() -> *const u64,
    pub keyboard_register: unsafe extern "C" fn(KeyFn, *mut c_void) -> i32,
    pub tick_register: unsafe extern "C" fn(*const c_void, TickFn, *mut c_void) -> i32,
    pub world_get_all: unsafe extern "C" fn(u32, *mut Entity, i32) -> i32,
    pub native_exists: unsafe extern "C" fn(u64) -> i32,
    pub script_function_call: unsafe extern "C" fn(u32, u32, *const u64, u32, *mut u64, u32) -> i32,
    pub script_object_pin: unsafe extern "C" fn(u64, *mut u64) -> i32,
    pub script_object_unpin: unsafe extern "C" fn(u64) -> i32,
}
#[cfg(target_os = "linux")]
impl Api {
    #[track_caller]
    pub fn of(h: Hook) -> Api {
        let none = std::ptr::null();
        Api {
            size: size_of::<Api>() as u32, major: 1, minor: 7, log: h.log, game_name: none, game_build: h.game_build, is_blocked: none, script_register: none,
            module_unregister: none, script_wait: none, native_init: h.native_init, native_push64: h.native_push64, native_call: h.native_call, global_ptr: none,
            keyboard_register: h.keyboard_register, tick_register: h.tick_register, world_get_all: h.world_get_all, entity_ptr: none, static_ptr: none,
            present_register: none, present_unregister: none, native_exists: h.native_exists, script_function_call: h.script_function_call,
            script_object_pin: h.script_object_pin, script_object_unpin: h.script_object_unpin,
        }
    }
}

#[repr(C)]
pub struct Api {
    size: u32,
    major: u16,
    minor: u16,
    log: unsafe extern "C" fn(*const c_char),
    game_name: *const c_void,
    game_build: unsafe extern "C" fn() -> u32,
    is_blocked: *const c_void,
    script_register: *const c_void,
    module_unregister: *const c_void,
    script_wait: *const c_void,
    native_init: unsafe extern "C" fn(u64),
    native_push64: unsafe extern "C" fn(u64),
    native_call: unsafe extern "C" fn() -> *const u64,
    global_ptr: *const c_void,
    keyboard_register: unsafe extern "C" fn(KeyFn, *mut c_void) -> i32,
    tick_register: unsafe extern "C" fn(*const c_void, TickFn, *mut c_void) -> i32,
    world_get_all: unsafe extern "C" fn(u32, *mut Entity, i32) -> i32,
    entity_ptr: *const c_void,
    static_ptr: *const c_void,
    present_register: *const c_void,
    present_unregister: *const c_void,
    native_exists: unsafe extern "C" fn(u64) -> i32,
    script_function_call: unsafe extern "C" fn(u32, u32, *const u64, u32, *mut u64, u32) -> i32,
    script_object_pin: unsafe extern "C" fn(u64, *mut u64) -> i32,
    script_object_unpin: unsafe extern "C" fn(u64) -> i32,
}
// SAFETY: a table of functions that never changes once handed over.
unsafe impl Send for Api {}
// SAFETY: as above.
unsafe impl Sync for Api {}

pub type KeyFn = unsafe extern "C" fn(u32, i32, *mut c_void);
pub type TickFn = unsafe extern "C" fn(*mut c_void);

pub const BUILD: u32 = 1_794_606_036;
static API: OnceLock<&'static Api> = OnceLock::new();

#[track_caller]
fn api() -> &'static Api {
    API.get().expect("the hook handed over its table")
}

/// # Safety
/// `table` is what the hook passed to `shvi_plugin_load`.
#[track_caller]
pub unsafe fn start(table: *const Api, tick: TickFn, key: KeyFn) -> Result<(), String> {
    // SAFETY: the hook's table, alive for the whole run; its header is checked before the rest.
    let api: &'static Api = unsafe { table.as_ref() }.ok_or("no function table")?;
    if api.major != 1 || (api.size as usize) < size_of::<Api>() {
        return Err("an unsupported script hook version".into());
    }
    // SAFETY: the table is whole.
    let build = unsafe { (api.game_build)() };
    if build != BUILD {
        return Err(format!("an unsupported game version ({build})"));
    }
    let _ = API.set(api);
    let missing: Vec<&str> = NEEDED.iter().copied().filter(|n| !exists(n)).collect();
    if !missing.is_empty() {
        return Err(format!("the script hook lacks {}", missing.join(", ")));
    }
    // SAFETY: both callbacks live as long as this module, which is never unloaded.
    let ok = unsafe {
        (api.tick_register)(tick as *const c_void, tick, std::ptr::null_mut()) == 0
            && (api.keyboard_register)(key, std::ptr::null_mut()) == 0
    };
    if ok { Ok(()) } else { Err("the script hook refused it".into()) }
}

#[track_caller]
pub fn log(text: &str) {
    if let Ok(text) = CString::new(text) {
        // SAFETY: a C string, copied by the hook.
        unsafe { (api().log)(text.as_ptr()) }
    }
}

pub const fn hash(name: &str) -> u64 {
    let (b, mut h, mut i) = (name.as_bytes(), 0u32, 0);
    while i < b.len() {
        h = h.wrapping_add(b[i].to_ascii_lowercase() as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    0x5649_0000_0000_0000 | h as u64
}

#[repr(C, align(16))]
pub struct Aligned(pub [u64; 2]);

#[track_caller]
pub fn exists(name: &'static str) -> bool {
    crate::measure::count(crate::measure::GAMEFN, "exists?", std::panic::Location::caller(), 0);
    #[cfg(test)]
    if let Some(yes) = pretend::exists() {
        return yes;
    }
    let fact = Fact::of(name);
    // One that is there stays there; one that isn't may come once the game is further.
    if fact.is & Fact::THERE != 0 {
        return true;
    }
    // SAFETY: a query the hook answers for any hash.
    let there = unsafe { (api().native_exists)(fact.hash) != 0 };
    if let Some(s) = fact.slot.filter(|_| there) {
        s.is.fetch_or(Fact::THERE, std::sync::atomic::Ordering::Relaxed);
    }
    there
}

/// What each function of the game is, by its name. Worked out once: this is asked for some thousand times a frame.
#[derive(Clone, Copy)]
struct Fact {
    hash: u64,
    is: u8,
    slot: Option<&'static Slot>,
}
struct Slot {
    /// Where the name lies and how long it is; 0: free, 1: being written. Written once and never changed.
    key: std::sync::atomic::AtomicUsize,
    hash: std::sync::atomic::AtomicU64,
    is: std::sync::atomic::AtomicU8,
}
const SLOTS: usize = 2048;
static FACTS: [Slot; SLOTS] = [const {
    Slot { key: std::sync::atomic::AtomicUsize::new(0), hash: std::sync::atomic::AtomicU64::new(0), is: std::sync::atomic::AtomicU8::new(0) }
}; SLOTS];

impl Fact {
    const TASK: u8 = 1;
    const CHANGES: u8 = 2;
    const DELETES: u8 = 4;
    const THERE: u8 = 8;
    const CALLED: u8 = 16;

    #[track_caller]
    fn work_out(name: &str) -> (u64, u8) {
        let is = |yes: bool, bit: u8| if yes { bit } else { 0 };
        (hash(name), is(gives_a_task(name), Fact::TASK) | is(crate::patch::step::changes(name), Fact::CHANGES) | is(crate::patch::events::deletes(name), Fact::DELETES))
    }

    #[track_caller]
    fn of(name: &'static str) -> Fact {
        use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
        let key = name.as_ptr() as usize ^ name.len() << 48;
        // 1 stands for a slot that is being written, and is where an empty name is.
        if key <= 1 {
            let (hash, is) = Fact::work_out(name);
            return Fact { hash, is, slot: None };
        }
        let first = (key ^ key >> 11 ^ name.len() * 37) % SLOTS;
        for i in 0..8 {
            let s = &FACTS[(first + i) % SLOTS];
            let k = s.key.load(Acquire);
            if k == key {
                return Fact { hash: s.hash.load(Relaxed), is: s.is.load(Relaxed), slot: Some(s) };
            }
            if k == 0 && s.key.compare_exchange(0, 1, Acquire, Relaxed).is_ok() {
                let (hash, is) = Fact::work_out(name);
                s.hash.store(hash, Relaxed);
                s.is.store(is, Relaxed);
                s.key.store(key, Release);
                return Fact { hash, is, slot: Some(s) };
            }
        }
        let (hash, is) = Fact::work_out(name);
        Fact { hash, is, slot: None }
    }
}

#[track_caller]
pub fn call(name: &'static str, args: &[u64]) -> [u64; 2] {
    crate::measure::count(crate::measure::NATIVE, name, std::panic::Location::caller(), 0);
    crate::measure::dup(name, args);
    if name == TELEPORT {
        crate::cars::moved(Entity { lo: args[0], hi: args[1] });
    }
    #[cfg(feature = "dev")]
    {
        if crate::dev::skipped(name) {
            return [0; 2];
        }
        crate::dev::chain("before", name);
        let r = call_it(name, args);
        crate::dev::chain("after", name);
        return r;
    }
    #[cfg(not(feature = "dev"))]
    call_it(name, args)
}

static BROKE: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());
static ANY_BROKE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[track_caller]
pub fn broke(name: &'static str, how: &str) {
    if let Some(n) = strike(name) {
        note(&format!("{name} failed, time {n}: {how}. Asked again in a moment"));
        return;
    }
    {
        let mut all = BROKE.lock().unwrap_or_else(|e| e.into_inner());
        if all.contains(&name) {
            return;
        }
        all.push(name);
        ANY_BROKE.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    note(&format!("{name} broke: {how}. Not called again until the game is started again"));
    if let Some(off) = missed(name) {
        let mut all = OFF.lock().unwrap_or_else(|e| e.into_inner());
        if !all.1.contains(&off) {
            all.1.push(off);
        }
    }
}
const STRIKES: u32 = 4;
const STRUCK_MS: u128 = 1500;
static STRUCK: std::sync::Mutex<Vec<(&str, u32, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
#[track_caller]
fn strike(name: &'static str) -> Option<u32> {
    if !(MUST_KNOW.contains(&name) || name == MAKE || crate::world::must_know(name)) {
        return None;
    }
    let n = strikes(&mut STRUCK.lock().unwrap_or_else(|e| e.into_inner()), name, std::time::Instant::now());
    ANY_BROKE.store(true, std::sync::atomic::Ordering::Relaxed);
    (n < STRIKES).then_some(n)
}
#[track_caller]
fn strikes(all: &mut Vec<(&'static str, u32, std::time::Instant)>, name: &'static str, now: std::time::Instant) -> u32 {
    let before = all.iter().position(|s| s.0 == name).map(|i| all.swap_remove(i)).filter(|s| now.saturating_duration_since(s.2).as_secs() < 120);
    let n = before.map_or(1, |s| s.1 + 1);
    all.push((name, n, now));
    n
}
#[track_caller]
fn struck(names: impl Fn(&str) -> bool) -> bool {
    ANY_BROKE.load(std::sync::atomic::Ordering::Relaxed)
        && STRUCK.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|s| names(s.0) && s.2.elapsed().as_millis() < STRUCK_MS)
}
#[track_caller]
pub fn is_broken(name: &str) -> bool {
    ANY_BROKE.load(std::sync::atomic::Ordering::Relaxed) && BROKE.lock().unwrap_or_else(|e| e.into_inner()).contains(&name)
}

static OFF: std::sync::Mutex<(Option<(std::time::Instant, usize)>, Vec<&str>)> = std::sync::Mutex::new((None, Vec::new()));
const TELEPORT: &str = "SET_ENTITY_COORDS_NO_OFFSET";
const BOARD: &str = "TASK_WARP_PED_INTO_VEHICLE";
const SEAT: &str = "SET_PED_INTO_VEHICLE";
const MAKE: &str = "the script that makes things";
pub const TELEPORT_OFF: &str = "Teleporting is off until you restart the game: the game failed in it";
pub const BOARD_OFF: &str = "Getting into a friend's car this way is off until you restart the game: the game failed in it";

#[track_caller]
fn missed(name: &str) -> Option<&'static str> {
    match name {
        TELEPORT => Some(TELEPORT_OFF),
        BOARD => Some(BOARD_OFF),
        SEAT => Some("Friends are no longer seated in cars until you restart the game: the game failed in it"),
        MAKE => Some("New friends and cars can't be shown until you restart the game: the game failed in it"),
        "car part" | "a car's parts" => Some("Friends' cars keep the look they have until you restart the game: the game failed in it"),
        _ if MUST_KNOW.contains(&name) || crate::world::must_know(name) => Some("Friends and cars are left alone until you restart the game: the game failed in something needed for them"),
        _ if TRIP.contains(&name) => Some(TELEPORT_OFF),
        _ if CALM.contains(&name) => Some("Teleporting and getting in are off until you restart the game: the game failed in something needed for them"),
        _ => None,
    }
}
#[track_caller]
pub fn switched_off() -> Option<&'static str> {
    if !ANY_BROKE.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let mut all = OFF.lock().unwrap_or_else(|e| e.into_inner());
    next_off(&mut all, std::time::Instant::now())
}
#[track_caller]
fn next_off(all: &mut (Option<(std::time::Instant, usize)>, Vec<&'static str>), now: std::time::Instant) -> Option<&'static str> {
    let told = match all.0 {
        Some((at, _)) if now.saturating_duration_since(at).as_secs() < 8 => return None,
        last => last.map_or(0, |l| l.1),
    };
    let next = all.1.get(told).copied()?;
    all.0 = Some((now, told + 1));
    Some(next)
}

const MUST_KNOW: [&str; 6] = ["DOES_ENTITY_EXIST", "IS_ENTITY_DEAD", "IS_PED_RAGDOLL", "IS_PED_IN_ANY_VEHICLE", "GET_PED_IN_VEHICLE_SEAT", "GET_ENTITY_ATTACHED_TO"];
const CALM: [&str; 6] = ["IS_PED_ACTIVE_IN_SCENARIO", "IS_PED_IN_MELEE_COMBAT", "IS_PED_CLIMBING", "IS_PED_VAULTING", "IS_PED_JUMPING", "IS_PED_GETTING_UP"];
#[track_caller]
fn any_broken(names: &[&str]) -> bool {
    ANY_BROKE.load(std::sync::atomic::Ordering::Relaxed) && names.iter().any(|n| is_broken(n))
}
#[track_caller]
pub fn blind() -> bool {
    any_broken(&MUST_KNOW) || crate::world::blind() || struck(|n| n != MAKE)
}
const TRIP: [&str; 5] = ["REQUEST_COLLISION_AT_COORD", "SET_FOCUS_POS_AND_VEL", "CLEAR_FOCUS", "GET_GROUND_Z_AND_NORMAL_FOR_3D_COORD", "FREEZE_ENTITY_POSITION"];
#[track_caller]
pub fn teleport_off() -> bool {
    blind() || any_broken(&CALM) || any_broken(&[TELEPORT, ENTERING]) || any_broken(&TRIP)
}
#[track_caller]
pub fn board_off() -> bool {
    teleport_off() || is_broken(BOARD)
}
#[track_caller]
pub fn race_off() -> bool {
    teleport_off() || any_broken(&[SEAT, MAKE])
}
#[track_caller]
pub fn entering_known() -> bool {
    !blind() && !is_broken(ENTERING)
}

pub static ROUNDS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static FAULT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
const INT3: u32 = 0x8000_0003;

#[track_caller]
fn on_our_thread() -> bool {
    // SAFETY: a plain question.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() == ROUNDS.load(std::sync::atomic::Ordering::Relaxed) }
}

#[track_caller]
fn breaks(code: u32) -> bool {
    matches!(code, 0xC000_0005 | 0xC000_0006 | 0xC000_001D | 0xC000_008C | 0xC000_0094 | 0xC000_0095 | 0xC000_0096 | 0xC000_00FD | INT3)
}
#[track_caller]
pub fn failing(code: u32) -> bool {
    let ours = breaks(code) && on_our_thread() && INSIDE.load(std::sync::atomic::Ordering::Relaxed);
    if ours {
        FAULT.store(code, std::sync::atomic::Ordering::Relaxed);
    }
    ours
}

/// Pengvin tells by itself when one of the game's functions failed.
#[cfg(target_os = "linux")]
#[allow(dead_code)]
#[track_caller]
pub fn watch_faults() {}
#[cfg(windows)]
#[allow(dead_code)]
#[track_caller]
pub fn watch_faults() {
    use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS};
    unsafe extern "system" fn fault(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system hands a valid record.
        failing(unsafe { (*(*info).ExceptionRecord).ExceptionCode } as u32);
        0 // EXCEPTION_CONTINUE_SEARCH: whatever would have happened still does.
    }
    // SAFETY: the handler only looks at what it is given.
    unsafe { AddVectoredExceptionHandler(0, Some(fault)) };
    watch_settled();
}
#[cfg(windows)]
#[track_caller]
pub fn watch_settled() {
    use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredContinueHandler, EXCEPTION_POINTERS};
    unsafe extern "system" fn settled(_: *mut EXCEPTION_POINTERS) -> i32 {
        if FAULT.load(std::sync::atomic::Ordering::Relaxed) != 0 && on_our_thread() {
            FAULT.store(0, std::sync::atomic::Ordering::Relaxed);
        }
        0
    }
    // SAFETY: the handler looks at nothing of the game's.
    unsafe { AddVectoredContinueHandler(0, Some(settled)) };
}

#[track_caller]
pub fn watched<T>(name: &'static str, run: impl FnOnce() -> T, answered: impl FnOnce(&T) -> bool) -> Option<T> {
    watch(crate::safely::locks(), name, run, answered)
}
#[track_caller]
fn watch<T>(locks: &[crate::safely::Lock], name: &'static str, run: impl FnOnce() -> T, answered: impl FnOnce(&T) -> bool) -> Option<T> {
    use std::sync::atomic::Ordering::Relaxed;
    if is_broken(name) {
        return None;
    }
    let before = crate::safely::depths(locks);
    FAULT.store(0, Relaxed);
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = name;
    INSIDE.store(true, Relaxed);
    let r = run();
    INSIDE.store(false, Relaxed);
    let code = FAULT.swap(0, Relaxed);
    let freed = crate::safely::back_to(locks, before);
    if code == 0 && freed.is_none() {
        return Some(r);
    }
    if code == INT3 && freed.is_none() && answered(&r) {
        return Some(r);
    }
    broke(name, &format!("{code:08x}, {}", freed.as_deref().unwrap_or("no lock was left held")));
    None
}

#[track_caller]
fn call_it(name: &'static str, args: &[u64]) -> [u64; 2] {
    #[cfg(test)]
    if let Some(r) = crate::measure::quiet(|| pretend::call(name, args)) {
        return r;
    }
    if is_broken(name) {
        return [0; 2];
    }
    let fact = Fact::of(name);
    if fact.is & Fact::CALLED == 0 {
        let new = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).insert(name);
        if let Some(s) = fact.slot {
            s.is.fetch_or(Fact::CALLED, std::sync::atomic::Ordering::Relaxed);
        }
        if new && let Some(log) = LOG.get() {
            log(&format!("first {name}"));
        }
    }
    let _giving = (fact.is & Fact::TASK != 0).then(crate::patch::tasks::giving).flatten();
    let _turn = if fact.is & Fact::CHANGES != 0 {
        Some(crate::patch::step::turn())
    } else {
        (fact.is & Fact::DELETES != 0).then(crate::patch::step::turn_events)
    };
    watched(name, || run(fact.hash, args), |r| *r != [0; 2]).unwrap_or_default()
}

#[track_caller]
fn gives_a_task(name: &str) -> bool {
    name.starts_with("TASK_") || name.starts_with("_TASK_")
}

static KNOWN: std::sync::Mutex<std::collections::BTreeSet<&str>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
pub static LOG: std::sync::OnceLock<crate::link::Log> = std::sync::OnceLock::new();

static LAST: std::sync::Mutex<&str> = std::sync::Mutex::new("none");
static INSIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[track_caller]
pub fn last() -> (&'static str, bool) {
    (LAST.try_lock().map_or("unknown", |l| *l), INSIDE.load(std::sync::atomic::Ordering::Relaxed))
}

#[track_caller]
fn run(hash: u64, args: &[u64]) -> [u64; 2] {
    // SAFETY: the hook checks the name; the argument layouts follow this build's native table.
    unsafe {
        (api().native_init)(hash);
        for a in args {
            (api().native_push64)(*a);
        }
        let r = (api().native_call)();
        if r.is_null() { [0; 2] } else { [*r, *r.add(1)] }
    }
}

pub(crate) const NEEDED: &[&str] = &[
    "PLAYER_PED_ID", "GET_ENTITY_COORDS", "GET_ENTITY_HEADING", "GET_ENTITY_MODEL", "GET_ENTITY_HEALTH",
    "DOES_ENTITY_EXIST", "IS_ENTITY_DEAD", "IS_PED_IN_ANY_VEHICLE", "IS_PED_JUMPING",
    "SET_ENTITY_COORDS_NO_OFFSET", "SET_ENTITY_HEADING", "SET_ENTITY_VISIBLE", "SET_ENTITY_COLLISION",
    "SET_ENTITY_INVINCIBLE", "SET_ENTITY_NO_COLLISION_ENTITY", "REQUEST_MODEL", "SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "SET_PED_KEEP_TASK",
    "TASK_GO_TO_COORD_ANY_MEANS", "TASK_STAND_STILL", "TASK_JUMP", "SET_PED_DESIRED_HEADING",
    "SET_PED_DESIRED_MOVE_BLEND_RATIO", "SET_PED_MOVE_RATE_OVERRIDE", "GET_CLOCK_HOURS", "GET_CLOCK_MINUTES",
    "GET_CLOCK_SECONDS", "SET_CLOCK_TIME", "GET_SCREEN_COORD_FROM_WORLD_COORD", "REQUEST_COLLISION_AT_COORD",
    "GET_PED_RELATIONSHIP_GROUP_HASH", "SET_PED_RELATIONSHIP_GROUP_HASH", "IS_SCREEN_FADED_IN", "GET_VEHICLE_PED_IS_USING",
    "GET_PED_IN_VEHICLE_SEAT", "IS_VEHICLE_SEAT_FREE", "SET_PED_INTO_VEHICLE", "TASK_WARP_PED_INTO_VEHICLE", "TASK_LEAVE_VEHICLE", "CLEAR_PED_TASKS",
    "GET_ENTITY_ROTATION", "SET_ENTITY_ROTATION", "SET_ENTITY_VELOCITY", "SET_VEHICLE_ENGINE_ON", "DELETE_VEHICLE", "DELETE_PED",
    "SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME", "SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME",
    "SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME", "SET_ENTITY_AS_NO_LONGER_NEEDED",
    "VI_COOP_REQUEST_PED_REMOVAL_CONTEXT",
    "UI_DRAW_RECT", "UI_DRAW_TEXT",
];

#[track_caller]
pub fn f(v: f32) -> u64 {
    u64::from(v.to_bits())
}
#[track_caller]
pub fn unf(v: u64) -> f32 {
    f32::from_bits(v as u32)
}
#[track_caller]
pub fn xy(p: [f32; 3]) -> u64 {
    f(p[0]) | f(p[1]) << 32
}
#[track_caller]
pub fn yes(r: [u64; 2]) -> bool {
    r[0] & 0xFF != 0
}

#[track_caller]
pub fn player() -> Option<Entity> {
    let r = call("PLAYER_PED_ID", &[]);
    Entity { lo: r[0], hi: r[1] }.some()
}
#[track_caller]
pub fn alive(e: Entity) -> bool {
    yes(call("DOES_ENTITY_EXIST", &[e.lo, e.hi]))
}
#[track_caller]
pub fn can_undo(e: Entity) -> bool {
    alive(e) || is_broken(MUST_KNOW[0]) && player() == Some(e)
}
#[track_caller]
pub fn position(e: Entity) -> [f32; 3] {
    let r = call("GET_ENTITY_COORDS", &[e.lo, e.hi, 1]);
    [unf(r[0]), unf(r[0] >> 32), unf(r[1])]
}
#[track_caller]
pub fn heading(e: Entity) -> f32 {
    unf(call("GET_ENTITY_HEADING", &[e.lo, e.hi])[0])
}
#[track_caller]
pub fn model(e: Entity) -> u64 {
    call("GET_ENTITY_MODEL", &[e.lo, e.hi])[0]
}
#[track_caller]
pub fn health(e: Entity) -> u16 {
    (call("GET_ENTITY_HEALTH", &[e.lo, e.hi])[0] as i32).clamp(0, 65535) as u16
}
#[track_caller]
pub fn dead(e: Entity) -> bool {
    yes(call("IS_ENTITY_DEAD", &[e.lo, e.hi]))
}
#[track_caller]
pub fn in_vehicle(e: Entity) -> bool {
    yes(call("IS_PED_IN_ANY_VEHICLE", &[e.lo, e.hi, 0, 0, 0]))
}
#[track_caller]
pub fn jumping(e: Entity) -> bool {
    yes(call("IS_PED_JUMPING", &[e.lo, e.hi]))
}
#[track_caller]
pub fn screen_ready() -> bool {
    yes(call("IS_SCREEN_FADED_IN", &[]))
}

#[track_caller]
pub fn switching() -> bool {
    exists("IS_PLAYER_SWITCH_IN_PROGRESS") && yes(call("IS_PLAYER_SWITCH_IN_PROGRESS", &[]))
}

#[track_caller]
pub fn place(e: Entity, p: [f32; 3]) {
    static LATELY: Seldom = Seldom::new(400.0);
    if !real(p) || entering(e).is_some() || is_broken(ENTERING) || !LATELY.may(e) {
        return;
    }
    when_still(e, TELEPORT, &[e.lo, e.hi, xy(p), f(p[2]), 1, 0, 0, f(-1.0)]);
}

struct Held {
    of: Entity,
    name: &'static str,
    with: Vec<u64>,
    since: std::time::Instant,
}
static HELD: std::sync::Mutex<Vec<Held>> = std::sync::Mutex::new(Vec::new());
pub static WAITS: [std::sync::atomic::AtomicU32; 3] = [const { std::sync::atomic::AtomicU32::new(0) }; 3];
const HELD_MS: u128 = 2000;

#[track_caller]
pub fn still(e: Entity) -> bool {
    !crate::world::physics_at_work() && !crate::world::moves_at_work(e) && !blind()
}

const INTO: &[&str] = &["SET_PED_INTO_VEHICLE", "TASK_WARP_PED_INTO_VEHICLE"];
const OUT: &[&str] = &["TASK_LEAVE_VEHICLE"];

#[track_caller]
fn take_back(held: &mut Vec<Held>, of: Entity, names: &[&str]) {
    held.retain(|h| h.of != of || !names.is_empty() && !names.contains(&h.name));
}
#[track_caller]
fn forget(of: Entity, names: &[&str]) {
    take_back(&mut HELD.lock().unwrap_or_else(|e| e.into_inner()), of, names);
}

#[track_caller]
fn when_still(of: Entity, name: &'static str, with: &[u64]) {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let since = held.iter().find(|h| h.of == of && h.name == name).map_or_else(std::time::Instant::now, |h| h.since);
    held.retain(|h| h.of != of || h.name != name);
    let waits = held.iter().any(|h| h.of == of) || !still(of);
    WAITS[usize::from(waits)].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if waits {
        held.push(Held { of, name, with: with.to_vec(), since });
    } else {
        drop(held);
        call(name, with);
    }
}

const HOLD: &str = "FREEZE_ENTITY_POSITION";
#[track_caller]
pub fn keep_there(e: Entity, on: bool) {
    if exists(HOLD) {
        when_still(e, HOLD, &[e.lo, e.hi, on.into()]);
    }
}
#[track_caller]
fn patience(h: &Held) -> u128 {
    if h.name == HOLD && h.with.get(2) == Some(&0) { 30_000 } else { HELD_MS }
}

#[track_caller]
fn seated(e: Entity) -> bool {
    entering(e).is_some() || ask("IS_ENTITY_A_PED", e, false) && in_vehicle(e)
}

#[track_caller]
pub fn held_calls() {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if held.is_empty() {
        return;
    }
    let mut blocked: Vec<Entity> = Vec::new();
    let mut go = Vec::new();
    held.retain(|h| {
        if h.since.elapsed().as_millis() > patience(h) || !alive(h.of) {
            WAITS[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return false;
        }
        if blocked.contains(&h.of) || !still(h.of) {
            blocked.push(h.of);
            return true;
        }
        blocked.push(h.of);
        go.push((h.of, h.name, h.with.clone()));
        false
    });
    drop(held);
    for (of, name, with) in go {
        if INTO.contains(&name) && !(can_sit(of, Entity { lo: with[2], hi: with[3] }, with[4] as i32) && !down(of)) {
            continue;
        }
        if OUT.contains(&name) && with.len() > 3 && !alive(Entity { lo: with[2], hi: with[3] }) {
            continue;
        }
        if name == TELEPORT && seated(of) {
            continue;
        }
        call(name, &with);
    }
}
#[track_caller]
pub fn face(e: Entity, heading: f32) {
    static LATELY: Seldom = Seldom::new(100.0);
    if !LATELY.may(e) {
        return;
    }
    call("SET_ENTITY_HEADING", &[e.lo, e.hi, f(heading)]);
}
/// Once per picture, for somebody whose legs aren't moved by the game here, so nothing begins anew (FasterMP turns
/// everybody that often).
#[track_caller]
pub fn face_at_once(e: Entity, heading: f32) {
    call("SET_ENTITY_HEADING", &[e.lo, e.hi, f(heading)]);
}
#[track_caller]
pub fn load_ground(p: [f32; 3]) {
    call("REQUEST_COLLISION_AT_COORD", &[xy(p), f(p[2])]);
}
#[track_caller]
pub fn show(e: Entity, on: bool) {
    call("SET_ENTITY_VISIBLE", &[e.lo, e.hi, on.into()]);
    call("SET_ENTITY_COLLISION", &[e.lo, e.hi, on.into(), 0, 0]);
}

#[track_caller]
pub fn pass_through(e: Entity, other: Entity) {
    call("SET_ENTITY_NO_COLLISION_ENTITY", &[e.lo, e.hi, other.lo, other.hi, 0]);
}

#[track_caller]
pub fn tame(e: Entity, player: Entity) {
    call("SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", &[e.lo, e.hi, 1]);
    lawless(e);
    call("SET_PED_KEEP_TASK", &[e.lo, e.hi, 1]);
    call("SET_ENTITY_INVINCIBLE", &[e.lo, e.hi, 1]);
    let group = call("GET_PED_RELATIONSHIP_GROUP_HASH", &[player.lo, player.hi])[0] & 0xFFFF_FFFF;
    if group != 0 {
        call("SET_PED_RELATIONSHIP_GROUP_HASH", &[e.lo, e.hi, group]);
    }
}

#[track_caller]
pub fn falling(e: Entity) -> bool {
    maybe("IS_PED_FALLING", e)
}

#[track_caller]
pub fn gait(e: Entity) -> u8 {
    if ask("IS_PED_SPRINTING", e, false) { 3 } else if ask("IS_PED_RUNNING", e, false) { 2 } else if ask("IS_PED_WALKING", e, false) { 1 } else { 0 }
}
/// Straight towards a point far ahead at a gait (1 to 3): the game runs the legs, and as the point is
/// never reached it never slows down or turns round (FasterMP's walk.rs, go_straight; GPL-3.0-or-later).
/// The argument block as FasterMP packs it: the point, the gait, no time limit, a 0.25 m slide, no heading.
#[track_caller]
pub fn go_straight(e: Entity, to: [f32; 3], gait: f32) -> bool {
    if !still(e) || in_vehicle(e) || down(e) || !to.iter().all(|v| v.is_finite()) {
        return false;
    }
    ordered(e);
    if other_way(STRAIGHT, ANY_MEANS, is_broken) {
        any_means(e, to, gait);
    } else {
        straight(e, to, gait);
    }
    true
}
const STRAIGHT: &str = "TASK_GO_STRAIGHT_TO_COORD";
const ANY_MEANS: &str = "TASK_GO_TO_COORD_ANY_MEANS";
#[track_caller]
fn other_way(first: &str, second: &str, broken: impl Fn(&str) -> bool) -> bool {
    broken(first) && !broken(second)
}
#[track_caller]
fn any_means(e: Entity, to: [f32; 3], pace: f32) {
    call(ANY_MEANS, &[e.lo, e.hi, xy(to), f(to[2]), f(pace), 0, 0, 0, 0, 0]);
}
#[track_caller]
fn straight(e: Entity, to: [f32; 3], gait: f32) {
    let pair = |lo: f32, hi: u32| u64::from(lo.to_bits()) | u64::from(hi) << 32;
    call(STRAIGHT, &[e.lo, e.hi, xy(to), f(to[2]), pair(gait.clamp(1.0, 3.0), u32::MAX), u64::from(0.25f32.to_bits()) << 32, f(40000.0), 0, 0, 0, 0, 0]);
}
/// Takes a map blip away; whether it is gone. Only in a round on a script thread that may own things,
/// as blips are made, and only one that still exists: removed from anywhere else the game faulted
/// (game+5e5331d, twice in the 0.2.47 race test). FasterMP checks it exists first too.
///
/// The game says it exists only to the script that made it, and the rounds come inside many scripts. So one that is
/// there but another's stays for now: it goes in a round of its own script.
#[track_caller]
pub fn remove_blip(b: i32) -> bool {
    #[repr(C, align(16))]
    struct Held([u64; 2]);
    if !owns_things() {
        return false;
    }
    if !yes(call("DOES_BLIP_EXIST", &[b as u32 as u64])) {
        return blip_at(b).is_none();
    }
    let mut h = Held([b as u32 as u64, 0]);
    call("REMOVE_BLIP", &[h.0.as_mut_ptr() as u64]);
    true
}
/// Where a map blip is, whichever script made it. None for one that isn't there: the game says the middle of the world
/// then.
#[track_caller]
pub fn blip_at(b: i32) -> Option<[f32; 3]> {
    if !exists("GET_BLIP_COORDS") {
        return None;
    }
    let r = call("GET_BLIP_COORDS", &[b as u32 as u64]);
    Some([unf(r[0]), unf(r[0] >> 32), unf(r[1])]).filter(|p| *p != [0.0; 3])
}
/// What the game's own `_CREATE_MARKER` is handed, 8 bytes past a 16-byte boundary as it reads it: a
/// pointer to the kind's table, then its fields from +8 on. This is the race checkpoint: the place, the
/// finish flag (+18h), no trigger of its own (+19h: with one the game takes it away when reached), the
/// beam (+1Ah). Layout and meaning from FasterMP's script_markers.rs (GPL-3.0-or-later).
#[repr(C, align(16))]
struct Beam {
    before: u64,
    table: u64,
    at: [f32; 4],
    flags: [u8; 4],
    rest: [u8; 0x54],
}
const CREATE_MARKER: &str = "_0x3EE3A8EDB00C611A";
const REMOVE_MARKER: &str = "_0xAD5DE3C4D6CD6A2C";

#[track_caller]
fn beam(table: &[u64; 3], at: [f32; 3], finish: bool) -> Beam {
    Beam { before: 0, table: table.as_ptr() as u64, at: [at[0], at[1], at[2], 0.0], flags: [finish.into(), 1, 1, 0], rest: [0; 0x54] }
}

#[track_caller]
pub fn add_checkpoint(at: [f32; 3], finish: bool) -> Option<i32> {
    if !exists(CREATE_MARKER) || !exists(REMOVE_MARKER) {
        return None;
    }
    let table = [0u64, 0, 0xE13A_804E_0E7E_7522];
    let b = beam(&table, at, finish);
    let made = call(CREATE_MARKER, &[(&raw const b.table) as u64])[0] as i32;
    (made != 0).then_some(made)
}
#[track_caller]
pub fn remove_checkpoint(m: i32) -> bool {
    if !owns_things() {
        return false;
    }
    call(REMOVE_MARKER, &[m as u32 as u64]);
    true
}
#[track_caller]
pub fn achieve_heading(e: Entity, heading: f32) {
    call("TASK_ACHIEVE_HEADING", &[e.lo, e.hi, f(heading), 1000]);
}
#[track_caller]
pub fn walk(e: Entity, to: [f32; 3], pace: f32) -> bool {
    if !still(e) || in_vehicle(e) || !steady(e) { return false }
    ordered(e);
    if other_way(ANY_MEANS, STRAIGHT, is_broken) && to.iter().all(|v| v.is_finite()) {
        straight(e, to, pace);
    } else {
        any_means(e, to, pace);
    }
    true
}
#[track_caller]
pub fn steer(e: Entity, heading: f32, pace: f32, rate: f32) {
    call("SET_PED_DESIRED_HEADING", &[e.lo, e.hi, f(heading)]);
    call("SET_PED_DESIRED_MOVE_BLEND_RATIO", &[e.lo, e.hi, f(pace)]);
    call("SET_PED_MOVE_RATE_OVERRIDE", &[e.lo, e.hi, f(rate)]);
}
#[track_caller]
pub fn ordered(e: Entity) {
    forget(e, &["CLEAR_PED_TASKS"]);
}
#[track_caller]
pub fn stand(e: Entity) {
    ordered(e);
    call("TASK_STAND_STILL", &[e.lo, e.hi, -1i64 as u64]);
}
#[track_caller]
pub fn jump(e: Entity) {
    ordered(e);
    call("TASK_JUMP", &[e.lo, e.hi, 0]);
}

pub const DRIVER: i32 = -1;

#[track_caller]
pub fn ride(e: Entity) -> Option<(Entity, i32)> {
    if !in_vehicle(e) {
        return None;
    }
    let r = call("GET_VEHICLE_PED_IS_USING", &[e.lo, e.hi, 0]);
    let car = Entity { lo: r[0], hi: r[1] }.some()?;
    SEATS.into_iter().find(|s| in_seat(car, *s) == Some(e)).map(|s| (car, s))
}
const SEATS: std::ops::Range<i32> = DRIVER..15;
#[track_caller]
fn passengers(car: Entity) -> Option<i32> {
    const MOST: &str = "GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS";
    exists(MOST).then(|| call(MOST, &[car.lo, car.hi])[0] as i32)
}
#[track_caller]
pub fn everyone_in(car: Entity) -> Vec<Entity> {
    let end = passengers(car).map_or(8, |n| n.clamp(8, SEATS.end));
    (DRIVER..end).filter_map(|s| in_seat(car, s)).collect()
}
#[track_caller]
pub fn in_seat(car: Entity, seat: i32) -> Option<Entity> {
    let r = call("GET_PED_IN_VEHICLE_SEAT", &[car.lo, car.hi, seat as i64 as u64]);
    Entity { lo: r[0], hi: r[1] }.some()
}
#[track_caller]
pub fn seat_free(car: Entity, seat: i32) -> bool {
    in_seat(car, seat).is_none() && yes(call("IS_VEHICLE_SEAT_FREE", &[car.lo, car.hi, seat as i64 as u64]))
}
const ENTERING: &str = "GET_VEHICLE_PED_IS_ENTERING";
#[track_caller]
pub fn entering(e: Entity) -> Option<(Entity, i32)> {
    if !exists(ENTERING) || !exists("GET_SEAT_PED_IS_TRYING_TO_ENTER") {
        return None;
    }
    let r = call(ENTERING, &[e.lo, e.hi, 0]);
    let car = Entity { lo: r[0], hi: r[1] }.some().filter(|c| alive(*c))?;
    let seat = call("GET_SEAT_PED_IS_TRYING_TO_ENTER", &[e.lo, e.hi])[0] as i32;
    Some((car, if SEATS.contains(&seat) { seat } else { DRIVER }))
}
#[track_caller]
pub fn pulls_out(e: Entity, other: Entity) -> bool {
    ask("IS_PED_JACKING", e, false) && alive(other) && ask("IS_PED_BEING_JACKED", other, false)
}
#[track_caller]
fn has_seat(seat: i32, passengers: Option<i32>) -> bool {
    (DRIVER..passengers.map_or(8, |n| n.clamp(DRIVER, SEATS.end))).contains(&seat)
}
/// Whether anyone can be put into this seat at all: not into a wreck, which ended the game for FasterMP
/// (world.rs, seatable, GPL-3.0-or-later), nor into one that isn't there.
#[track_caller]
pub fn seatable(car: Entity, seat: i32) -> bool {
    alive(car) && !dead(car) && has_seat(seat, passengers(car))
}
#[track_caller]
fn can_sit(e: Entity, car: Entity, seat: i32) -> bool {
    let ok = seatable(car, seat) && in_seat(car, seat).is_none_or(|p| p == e) && !blind();
    static TOLD: Seldom = Seldom::new(5000.0);
    if !ok && TOLD.may(car) {
        note(&format!("seats: seat {seat} of {:016X} isn't there, is taken or in a wreck: not put into it (there {}, wreck {}, passengers {:?}, in it {:?})",
            model(car), alive(car), dead(car), passengers(car), in_seat(car, seat)));
    }
    ok
}
#[track_caller]
pub fn seats_people() -> bool {
    !is_broken("SET_PED_INTO_VEHICLE")
}
#[track_caller]
pub fn sit(e: Entity, car: Entity, seat: i32) {
    if !can_sit(e, car, seat) {
        return;
    }
    forget(e, OUT);
    when_still(e, "SET_PED_INTO_VEHICLE", &[e.lo, e.hi, car.lo, car.hi, seat as i64 as u64]);
}
#[track_caller]
pub fn attacker(e: Entity, player: Entity, friend: Option<Entity>) -> Option<(u64, u32)> {
    let at = |t: Entity| ask2("IS_PED_IN_COMBAT", e, t);
    if !at(player) && !friend.is_some_and(at) {
        return None;
    }
    let group = call("GET_PED_RELATIONSHIP_GROUP_HASH", &[e.lo, e.hi])[0] & 0xFFFF_FFFF;
    let was = if exists("GET_RELATIONSHIP_BETWEEN_PEDS") { call("GET_RELATIONSHIP_BETWEEN_PEDS", &[e.lo, e.hi, player.lo, player.hi])[0] as u32 } else { 3 };
    (group != 0).then_some((group, was))
}
#[track_caller]
fn ask2(what: &'static str, a: Entity, b: Entity) -> bool {
    exists(what) && yes(call(what, &[a.lo, a.hi, b.lo, b.hi]))
}
#[track_caller]
pub fn group(e: Entity) -> u64 {
    call("GET_PED_RELATIONSHIP_GROUP_HASH", &[e.lo, e.hi])[0] & 0xFFFF_FFFF
}
#[track_caller]
pub fn peace(me: Entity, group: u64, how: u32, on: bool) {
    let mine = self::group(me);
    if group == mine {
        return;
    }
    tell("SET_ENTITY_CAN_BE_DAMAGED_BY_RELATIONSHIP_GROUP", &[me.lo, me.hi, (!on).into(), group]);
    tell("SET_RELATIONSHIP_BETWEEN_GROUPS", &[how.into(), group, mine]);
    tell("SET_RELATIONSHIP_BETWEEN_GROUPS", &[how.into(), mine, group]);
}
#[track_caller]
pub fn only_driver(car: Entity, who: Option<Entity>) {
    let who = who.unwrap_or_default();
    tell("SET_VEHICLE_EXCLUSIVE_DRIVER", &[car.lo, car.hi, who.lo, who.hi, 0]);
}
/// Marks a character as not to be dragged out of a car, or ends that. The game's own check whether one may
/// pull another out (0x167D380) says no to it before anything begins, whoever asks. The only-driver above
/// isn't enough: a way in can skip it, and a copy in the player's own group was still dragged out (0.3.8,
/// two players; the same measured in FasterMP, world.rs, GPL-3.0-or-later).
#[track_caller]
pub fn stays_in(e: Entity, on: bool) {
    const DRAGGED: u64 = 3;
    tell("SET_PED_CONFIG_FLAG", &[e.lo, e.hi, DRAGGED, on.into()]);
    static TOLD: Seldom = Seldom::new(60_000.0);
    if on && exists("GET_PED_CONFIG_FLAG") && !yes(call("GET_PED_CONFIG_FLAG", &[e.lo, e.hi, DRAGGED])) && TOLD.may(e) {
        note("seats: the game didn't take it that the friend stays in the car");
    }
}
#[track_caller]
pub fn enter_button() -> [bool; 2] {
    ["IS_CONTROL_JUST_PRESSED", "IS_CONTROL_PRESSED"].map(|n| exists(n) && yes(call(n, &[0, hash("INPUT_ENTER") & 0xFFFF_FFFF])))
}
#[track_caller]
pub fn wanted(me: Entity) -> u8 {
    if !exists("GET_PLAYER_WANTED_LEVEL") {
        return 0;
    }
    (call("GET_PLAYER_WANTED_LEVEL", &[me.lo, me.hi])[0] as i32).clamp(0, 6) as u8
}
#[track_caller]
pub fn most_wanted() -> u8 {
    if !exists("GET_MAX_WANTED_LEVEL") {
        return 5;
    }
    (call("GET_MAX_WANTED_LEVEL", &[])[0] as i32).clamp(0, 6) as u8
}
#[track_caller]
pub fn raise_wanted(me: Entity, stars: u8) {
    let stars = stars.min(most_wanted());
    if stars > 0 {
        tell("VI_RAISE_PLAYER_WANTED_LEVEL", &[me.lo, me.hi, stars.into()]);
    }
}
#[track_caller]
pub fn clear_wanted(me: Entity) {
    tell("CLEAR_PLAYER_WANTED_LEVEL", &[me.lo, me.hi]);
}
#[track_caller]
pub fn police(e: Entity) -> bool {
    group(e) == hash("COP") & 0xFFFF_FFFF
}
/// A copy made here never acts as this game's police: a police model brings the game's law duties with
/// it (answering crimes, arresting), which would run it over the mod's orders (Kerosene's finding).
#[track_caller]
pub fn lawless(e: Entity) {
    tell("_SET_PED_LAW_BEHAVIOUR", &[e.lo, e.hi, 0]);
}
/// The street's people: in the group the player is liked by, guards walked after the player, and left in
/// their own they went on shooting (FasterMP, npcs.rs, 2026-12-18).
const STREET: u64 = 0x7669_4550;
#[track_caller]
pub fn stand_down(e: Entity, group: u64, on: bool) -> bool {
    let join = |g: u64| call("SET_PED_RELATIONSHIP_GROUP_HASH", &[e.lo, e.hi, g]);
    join(if on { STREET } else { group });
    if on && self::group(e) != STREET {
        join(group);
        return false;
    }
    call("SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", &[e.lo, e.hi, on.into()]);
    if on && (ask2("IS_PED_IN_COMBAT", e, Entity::default()) || ask("IS_PED_IN_MELEE_COMBAT", e, false)) && !limp(e) {
        finish(e);
    }
    true
}
#[track_caller]
fn most_to_set(before: &mut Option<u8>, off: bool, now: u8) -> Option<u8> {
    if !off {
        return before.take();
    }
    *before = Some(before.map_or(now, |b| b.max(now)));
    (now > 0).then_some(0)
}
#[track_caller]
pub fn no_police(me: Entity, on: bool) {
    static BEFORE: std::sync::Mutex<Option<u8>> = std::sync::Mutex::new(None);
    let mut before = BEFORE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(n) = most_to_set(&mut before, on, most_wanted()) {
        tell("SET_MAX_WANTED_LEVEL", &[n.into()]);
    }
    drop(before);
    if on && exists("GET_PLAYER_WANTED_LEVEL") && call("GET_PLAYER_WANTED_LEVEL", &[me.lo, me.hi])[0] as i32 > 0 {
        tell("CLEAR_PLAYER_WANTED_LEVEL", &[me.lo, me.hi]);
    }
    tell("SET_CREATE_RANDOM_COPS", &[(!on).into()]);
    tell("SET_POLICE_IGNORE_PLAYER", &[me.lo, me.hi, on.into()]);
}
#[track_caller]
pub fn board(me: Entity, car: Entity, seat: i32) {
    if !can_sit(me, car, seat) {
        return;
    }
    forget(me, OUT);
    when_still(me, BOARD, &[me.lo, me.hi, car.lo, car.hi, seat as i64 as u64]);
}
#[track_caller]
fn can_climb_out(upright: f32, speed: f32, airborne: bool) -> bool {
    upright > 0.5 && speed < 3.0 && !airborne
}
#[track_caller]
pub fn get_out(e: Entity, car: Entity) {
    let get = |name: &'static str, missing: f32| if exists(name) { unf(call(name, &[car.lo, car.hi])[0]) } else { missing };
    if ride(e).is_none_or(|r| r.0 != car) || !can_climb_out(get("GET_ENTITY_UPRIGHT_VALUE", 1.0), get("GET_ENTITY_SPEED", 0.0), crate::cars::aboard::airborne(car)) {
        return get_out_now(e);
    }
    forget(e, INTO);
    when_still(e, "TASK_LEAVE_VEHICLE", &[e.lo, e.hi, car.lo, car.hi, 0, 0, 0, 0, 0]);
}
#[track_caller]
pub fn get_out_now(e: Entity) {
    forget(e, INTO);
    match ride(e) {
        Some((car, _)) => when_still(e, "TASK_LEAVE_VEHICLE", &[e.lo, e.hi, car.lo, car.hi, 16, 0, 0, 0, 0]),
        None => finish(e),
    };
}
#[track_caller]
pub fn holds_on(e: Entity, on: bool) {
    tell("SET_PED_CAN_BE_KNOCKED_OFF_VEHICLE", &[e.lo, e.hi, on.into()]);
}
#[track_caller]
pub fn keeps_feet(e: Entity, on: bool) {
    tell("SET_PED_CAN_RAGDOLL", &[e.lo, e.hi, (!on).into()]);
}
#[track_caller]
pub fn stands_on(e: Entity, vehicle: Entity) -> bool {
    const ON: &str = "IS_PED_ON_SPECIFIC_VEHICLE";
    exists(ON) && !is_broken(ON) && yes(call(ON, &[e.lo, e.hi, vehicle.lo, vehicle.hi]))
}
#[track_caller]
pub fn rotation(e: Entity) -> [f32; 3] {
    let r = call("GET_ENTITY_ROTATION", &[e.lo, e.hi, 2]);
    [unf(r[0]), unf(r[0] >> 32), unf(r[1])]
}
pub struct Seldom(std::sync::Mutex<Vec<(Entity, f64)>>, f64);

impl Seldom {
    pub const fn new(ms: f64) -> Seldom {
        Seldom(std::sync::Mutex::new(Vec::new()), ms)
    }
    #[track_caller]
    pub fn may(&self, e: Entity) -> bool {
        let now = clock_ms();
        let mut lately = self.0.lock().unwrap_or_else(|e| e.into_inner());
        lately.retain(|l| now - l.1 < self.1);
        let may = lately.iter().all(|l| l.0 != e);
        if may {
            lately.push((e, now));
        }
        may
    }
    #[track_caller]
    pub fn did(&self, e: Entity) -> bool {
        let now = clock_ms();
        self.0.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|l| l.0 == e && now - l.1 < self.1)
    }
}

#[track_caller]
pub fn clock_ms() -> f64 {
    #[cfg(test)]
    if let Some(t) = pretend::time() {
        return t.1;
    }
    static BEGAN: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    BEGAN.elapsed().as_secs_f64() * 1000.0
}

#[track_caller]
fn real(v: [f32; 3]) -> bool {
    v.iter().all(|v| v.is_finite())
}

#[track_caller]
pub fn rotate(e: Entity, r: [f32; 3]) {
    static LATELY: Seldom = Seldom::new(400.0);
    if !real(r) || !LATELY.may(e) {
        return;
    }
    call("SET_ENTITY_ROTATION", &[e.lo, e.hi, xy(r), f(r[2]), 2, 1]);
}
#[track_caller]
pub fn whole(car: Entity) {
    tell("SET_DISABLE_SUPERDUMMY", &[car.lo, car.hi, 1]);
}

#[track_caller]
pub fn road_there(e: Entity) -> bool {
    ask("HAS_COLLISION_LOADED_AROUND_ENTITY", e, true)
}

#[track_caller]
pub fn asleep(e: Entity) -> bool {
    ask("IS_ENTITY_STATIC", e, false)
}

#[track_caller]
pub fn wake(e: Entity) {
    static LATELY: Seldom = Seldom::new(100.0);
    if ask("IS_ENTITY_STATIC", e, false) && LATELY.may(e) {
        tell("ACTIVATE_PHYSICS", &[e.lo, e.hi]);
    }
}
#[track_caller]
pub fn spin(e: Entity, v: [f32; 3]) -> bool {
    let can = exists("SET_ENTITY_ANGULAR_VELOCITY");
    if can && real(v) {
        call("SET_ENTITY_ANGULAR_VELOCITY", &[e.lo, e.hi, xy(v), f(v[2])]);
    }
    can
}
#[track_caller]
pub fn push(e: Entity, v: [f32; 3]) {
    if !real(v) {
        return;
    }
    call("SET_ENTITY_VELOCITY", &[e.lo, e.hi, xy(v), f(v[2])]);
}
#[track_caller]
pub fn engine_on(car: Entity) {
    call("SET_VEHICLE_ENGINE_ON", &[car.lo, car.hi, 1, 1, 0]);
}
#[track_caller]
pub fn in_air(e: Entity) -> bool {
    ask("IS_ENTITY_IN_AIR", e, false)
}
#[track_caller]
pub fn above_ground(e: Entity) -> Option<f32> {
    const HIGH: &str = "GET_ENTITY_HEIGHT_ABOVE_GROUND";
    exists(HIGH).then(|| unf(call(HIGH, &[e.lo, e.hi, 0])[0])).filter(|h| h.is_finite())
}
#[track_caller]
pub fn speed(e: Entity) -> f32 {
    if exists("GET_ENTITY_SPEED") { unf(call("GET_ENTITY_SPEED", &[e.lo, e.hi])[0]) } else { 0.0 }
}
#[track_caller]
pub fn vehicle_of(e: Entity) -> Option<Entity> {
    if !in_vehicle(e) {
        return None;
    }
    let r = call("GET_VEHICLE_PED_IS_USING", &[e.lo, e.hi, 0]);
    Entity { lo: r[0], hi: r[1] }.some().filter(|c| alive(*c))
}
/// Someone is getting into a vehicle, pulling somebody out of one, or being pulled out. The first of these
/// questions goes the same way through the game as GET_VEHICLE_PED_IS_ENTERING, which broke there for anyone
/// but the player (0x2146676; FasterMP #876, GPL-3.0-or-later): asked only with the guard for that place in.
/// Without it only the pulling is seen.
#[track_caller]
pub fn boarding(e: Entity) -> bool {
    const IN: &str = "IS_PED_GETTING_INTO_A_VEHICLE";
    crate::patch::has("entering") && !is_broken(IN) && ask(IN, e, false) || maybe("IS_PED_JACKING", e) || maybe("IS_PED_BEING_JACKED", e)
}
#[track_caller]
pub fn carried(e: Entity) -> bool {
    maybe("IS_ENTITY_ATTACHED_TO_ANY_PED", e)
}
#[track_caller]
pub fn hangs(e: Entity) -> bool {
    maybe("IS_ENTITY_ATTACHED", e)
}
#[track_caller]
pub fn hangs_on(e: Entity, on: Entity) -> bool {
    exists("GET_ENTITY_ATTACHED_TO") && call("GET_ENTITY_ATTACHED_TO", &[e.lo, e.hi]) == [on.lo, on.hi]
}
#[track_caller]
pub fn siren(car: Entity) -> bool {
    ask("IS_VEHICLE_SIREN_ON", car, false)
}
#[track_caller]
pub fn vehicles() -> Vec<Entity> {
    #[cfg(test)]
    if let Some(all) = pretend::list(true) {
        return all;
    }
    let mut all = vec![Entity::default(); 512];
    // SAFETY: our buffer with its length.
    crate::measure::count(crate::measure::LIST, "world_get_all(vehicles)", std::panic::Location::caller(), 0);
    let n = unsafe { (api().world_get_all)(1, all.as_mut_ptr(), all.len() as i32) };
    all.truncate(n.clamp(0, 512) as usize);
    all.retain(|e| e.some().is_some());
    all
}
#[track_caller]
pub fn normal_speed() {
    call("SET_TIME_SCALE", &[f(1.0)]);
}
#[track_caller]
pub fn no_own_traffic() {
    traffic(0.0);
}
/// How much traffic of its own the game makes in this frame, of what it would.
#[track_caller]
pub fn traffic(share: f32) {
    for n in ["SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME", "SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME",
        "SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME"] {
        call(n, &[f(share)]);
    }
}
/// The game's own lasting limits on its traffic and its people in the street, 0 to 1.
const LIMITS: [&str; 2] = ["_0x5500241FDEFFE663", "_0x370CEFE995818886"];

/// What to set a limit to now, if anything: 0 again and again while it is on, as the game's scripts may
/// set it too, and 1 once when it is over.
#[track_caller]
fn limit(was: &mut Option<f64>, on: bool, now: f64) -> Option<f32> {
    if !on {
        return was.take().map(|_| 1.0);
    }
    if was.is_some_and(|at| now - at < 2000.0) {
        return None;
    }
    *was = Some(now);
    Some(0.0)
}

#[track_caller]
pub fn limits(now: f64, cars: bool, people: bool) {
    static WAS: std::sync::Mutex<[Option<f64>; 2]> = std::sync::Mutex::new([None; 2]);
    let mut was = WAS.lock().unwrap_or_else(|e| e.into_inner());
    for (i, on) in [cars, people].into_iter().enumerate() {
        let before = was[i].is_some();
        if let Some(v) = limit(&mut was[i], on, now) {
            tell(LIMITS[i], &[f(v)]);
            if on != before {
                note(&format!("own {} {}", ["traffic", "street people"][i], if on { "kept out" } else { "back as usual" }));
            }
        }
    }
}
/// Hands a car this mod held, with whoever drives it, to the game's own traffic: it drives on by itself
/// as one of this game's (the way ReVIved-MP hands cars between the games, 2026-12-20).
#[track_caller]
pub fn let_go(car: Entity, driver: Option<Entity>, speed: f32) {
    #[repr(C, align(16))]
    struct Held([u64; 2]);
    if let Some(d) = driver.filter(|d| alive(*d)) {
        call("SET_ENTITY_INVINCIBLE", &[d.lo, d.hi, 0]);
        only_mine_to_hurt(d, false);
        call("SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", &[d.lo, d.hi, 0]);
        visible(d, true);
        if !floats(car) && !crate::cars::air::flies(car) {
            tell("TASK_VEHICLE_DRIVE_WANDER", &[d.lo, d.hi, car.lo, car.hi, f(speed.max(10.0)), 786_603, 0]);
        }
        let h = Held([d.lo, d.hi]);
        call("SET_ENTITY_AS_NO_LONGER_NEEDED", &[h.0.as_ptr() as u64]);
    }
    if alive(car) {
        let h = Held([car.lo, car.hi]);
        call("SET_ENTITY_AS_NO_LONGER_NEEDED", &[h.0.as_ptr() as u64]);
    }
}
#[track_caller]
pub fn hold(car: Entity, driver: Option<Entity>) {
    whole(car);
    if let Some(d) = driver.filter(|d| alive(*d)) {
        finish(d);
        call("SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", &[d.lo, d.hi, 1]);
        call("SET_PED_KEEP_TASK", &[d.lo, d.hi, 1]);
    }
}
#[track_caller]
pub fn clear(p: [f32; 3], radius: f32) {
    tell("CLEAR_AREA", &[xy(p), f(p[2]), f(radius), 0x0B5C_0583]);
}
#[track_caller]
pub fn put_away(car: Entity, on: bool) {
    if on {
        unseen(car);
    } else {
        in_and(car).into_iter().for_each(|e| visible(e, true));
    }
    call("SET_ENTITY_COLLISION", &[car.lo, car.hi, (!on).into(), 0, 0]);
    keep_there(car, on);
}
#[track_caller]
fn in_and(car: Entity) -> Vec<Entity> {
    everyone_in(car).into_iter().chain([car]).collect()
}
#[track_caller]
pub fn set_aside(e: Entity, on: bool) {
    visible(e, !on);
    if on {
        keep_there(e, true);
        call("SET_ENTITY_COLLISION", &[e.lo, e.hi, 0, 0, 0]);
    } else {
        call("SET_ENTITY_COLLISION", &[e.lo, e.hi, 1, 0, 0]);
        keep_there(e, false);
    }
}
#[track_caller]
pub fn unseen(car: Entity) {
    in_and(car).into_iter().for_each(|e| visible(e, false));
}
#[track_caller]
pub fn owns_things() -> bool {
    let yes = call("VI_COOP_REQUEST_PED_REMOVAL_CONTEXT", &[])[0] as u32 != 0;
    AWAITED.store(!yes, std::sync::atomic::Ordering::Relaxed);
    yes
}
pub static AWAITED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[track_caller]
pub fn belongs_here(e: Entity) -> bool {
    ask("DOES_ENTITY_BELONG_TO_THIS_SCRIPT", e, true)
}
#[track_caller]
pub fn delete(e: Entity, vehicle: bool) -> bool {
    if !alive(e) {
        return true;
    }
    forget(e, &[]);
    #[cfg(any(windows, target_os = "linux"))]
    match vehicle.then(|| crate::world::take_off(e)) {
        Some(Off::Taken) => note(&format!("a car deleted half made, taken off the game's list: {}", crate::world::line())),
        Some(Off::Cant) => return false,
        _ => {}
    }
    let mut handed = Aligned([e.lo, e.hi]);
    call(if vehicle { "DELETE_VEHICLE" } else { "DELETE_PED" }, &[&raw mut handed.0 as u64]);
    !alive(e)
}
#[track_caller]
pub fn steady(e: Entity) -> bool {
    let calm = !dead(e) && !in_scene(e) && !["IS_PED_RAGDOLL", "IS_PED_IN_MELEE_COMBAT", "IS_PED_CLIMBING", "IS_PED_VAULTING", "IS_PED_JUMPING", "IS_PED_GETTING_UP"].into_iter().any(|n| ask(n, e, false));
    calm && !blind() && !any_broken(&CALM)
}

#[track_caller]
pub fn clock() -> [u8; 3] {
    ["GET_CLOCK_HOURS", "GET_CLOCK_MINUTES", "GET_CLOCK_SECONDS"].map(|n| (call(n, &[])[0] as u32).min(59) as u8)
}
#[track_caller]
pub fn set_clock(c: [u8; 3]) {
    call("SET_CLOCK_TIME", &[c[0].into(), c[1].into(), c[2].into(), 0]);
}

#[track_caller]
pub fn on_screen(p: [f32; 3]) -> Option<(f32, f32)> {
    let mut at = [[0f32; 2]; 2];
    let [x, y] = &mut at;
    let args = [xy(p), f(p[2]), x.as_mut_ptr() as u64, y.as_mut_ptr() as u64];
    let seen = yes(call("GET_SCREEN_COORD_FROM_WORLD_COORD", &args));
    let (x, y) = (at[0][0], at[1][0]);
    (seen && (0.0..1.0).contains(&x) && (0.0..1.0).contains(&y)).then_some((x, y))
}

enum Drawn {
    Rect([u64; 5]),
    Text(CString, [u64; 6]),
}
static DRAWN: std::sync::Mutex<Vec<Drawn>> = std::sync::Mutex::new(Vec::new());

pub static BUSY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub static FRAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

type Once = std::collections::HashMap<(&'static str, Entity), Box<dyn std::any::Any>>;
thread_local! {
    static ONCE: std::cell::RefCell<(u32, Once)> = std::cell::RefCell::new((0, Once::new()));
    #[cfg(test)]
    pub static ONCE_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
#[track_caller]
pub fn once<T: Clone + 'static>(what: &'static str, e: Entity, read: impl FnOnce() -> T) -> T {
    #[cfg(test)]
    if !ONCE_ON.get() {
        return read();
    }
    let frame = FRAME.load(std::sync::atomic::Ordering::Relaxed);
    let known = ONCE.with_borrow_mut(|o| {
        if o.0 != frame {
            (o.0, _) = (frame, o.1.clear());
        }
        o.1.get(&(what, e)).and_then(|v| v.downcast_ref::<T>().cloned())
    });
    known.unwrap_or_else(|| {
        let v = read();
        ONCE.with_borrow_mut(|o| o.1.insert((what, e), Box::new(v.clone())));
        v
    })
}
#[track_caller]
pub fn once_more(e: Entity) {
    ONCE.with_borrow_mut(|o| o.1.retain(|k, _| k.1 != e));
}

#[track_caller]
pub fn new_frame() -> bool {
    static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
    let mut drawn = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    let busy = crate::world::physics_at_work();
    BUSY.fetch_add(busy.into(), std::sync::atomic::Ordering::Relaxed);
    if !busy && (!exists("GET_FRAME_COUNT") || {
        let n = call("GET_FRAME_COUNT", &[])[0] & 0xFFFF_FFFF;
        SEEN.swap(n, std::sync::atomic::Ordering::Relaxed) != n
    }) {
        drawn.clear();
        FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return true;
    }
    for d in drawn.iter() {
        match d {
            Drawn::Rect(a) => call("UI_DRAW_RECT", a),
            Drawn::Text(s, a) => call("UI_DRAW_TEXT", &[s.as_ptr() as u64, a[0], a[1], a[2], a[3], a[4], a[5]]),
        };
    }
    false
}

#[track_caller]
pub fn rect(x: f32, y: f32, w: f32, h: f32, rgba: u32) {
    let a = [f(x), f(y), f(w), f(h), rgba.into()];
    DRAWN.lock().unwrap_or_else(|e| e.into_inner()).push(Drawn::Rect(a));
    call("UI_DRAW_RECT", &a);
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Centre,
    Right,
}

#[track_caller]
pub fn text(s: &str, x: f32, y: f32, scale: f32, rgba: u32, align: Align) {
    let Ok(s) = CString::new(s) else { return };
    let a = [f(x), f(y), f(scale), 0, rgba.into(), align as u64];
    call("UI_DRAW_TEXT", &[s.as_ptr() as u64, a[0], a[1], a[2], a[3], a[4], a[5]]);
    DRAWN.lock().unwrap_or_else(|e| e.into_inner()).push(Drawn::Text(s, a));
}

#[track_caller]
pub fn hold_controls() {
    call("UI_DISABLE_MENU_CONTROLS", &[]);
}

#[track_caller]
pub fn vehicle_model(model: u64) -> bool {
    let ask = |name: &'static str| !exists(name) || yes(call(name, &[model]));
    model != 0 && ask("IS_MODEL_IN_CDIMAGE") && ask("IS_MODEL_A_VEHICLE")
}

#[track_caller]
pub fn floats(e: Entity) -> bool {
    boat_model(model(e))
}
#[track_caller]
pub fn boat_model(model: u64) -> bool {
    static KNOWN: Known = Known::new(Vec::new());
    model_is("IS_THIS_MODEL_A_BOAT", &KNOWN, model)
}
#[track_caller]
pub fn train_model(model: u64) -> bool {
    static KNOWN: Known = Known::new(Vec::new());
    model_is("IS_THIS_MODEL_A_TRAIN", &KNOWN, model)
}
type Known = std::sync::Mutex<Vec<(u64, bool)>>;
#[track_caller]
fn model_is(question: &'static str, known: &Known, model: u64) -> bool {
    if model == 0 || !exists(question) {
        return false;
    }
    let mut known = known.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = known.iter().find(|k| k.0 == model) {
        return k.1;
    }
    let is = yes(call(question, &[model]));
    if known.len() < 1000 && !is_broken(question) {
        known.push((model, is));
    }
    is
}
/// The game anchors a boat nobody of its own steers, or one far from the camera, and again whenever it stops:
/// its speed is ignored then, and a copy sat where it was while its owner went on (measured by FasterMP,
/// GPL-3.0-or-later). Both functions look themselves whether it is a boat and has an anchor (5E8B8E0, 4AA3890).
#[track_caller]
pub fn weigh_anchor(e: Entity) {
    static LATELY: Seldom = Seldom::new(500.0);
    const ANCHOR: &str = "SET_BOAT_ANCHOR";
    if !exists(ANCHOR) || !still(e) || !LATELY.may(e) {
        return;
    }
    call(ANCHOR, &[e.lo, e.hi, 0]);
    if exists("SET_BOAT_LOW_LOD_ANCHOR_DISTANCE") {
        call("SET_BOAT_LOW_LOD_ANCHOR_DISTANCE", &[e.lo, e.hi, f(9999.0)]);
    }
}

pub const LUCIA: u64 = 0x6B13_B6B4_3F95_9856;
pub const JASON: u64 = 0xFBF1_DAE4_1545_B75D;

#[track_caller]
pub fn person_model(model: u64) -> bool {
    let ask = |name: &'static str, unknown: bool| if exists(name) { yes(call(name, &[model])) } else { unknown };
    model == LUCIA || model == JASON || model != 0 && ask("IS_MODEL_IN_CDIMAGE", true) && !ask("IS_MODEL_A_VEHICLE", false) && !is_broken("IS_MODEL_A_VEHICLE")
}
#[track_caller]
pub fn object_model(model: u64) -> bool {
    model != LUCIA && model != JASON && person_model(model) && !(exists("IS_MODEL_A_PED") && yes(call("IS_MODEL_A_PED", &[model]))) && !is_broken("IS_MODEL_A_PED")
}

#[track_caller]
pub fn model_ready(model: u64) -> bool {
    if exists("HAS_MODEL_LOADED") && !yes(call("HAS_MODEL_LOADED", &[model])) {
        load_model(model);
        return false;
    }
    true
}

#[track_caller]
pub fn note(text: &str) {
    if let Some(log) = LOG.get() {
        log(text);
    }
}

#[track_caller]
pub fn hangs_on_a_vehicle(e: Entity) -> bool {
    ask("IS_ENTITY_ATTACHED_TO_ANY_VEHICLE", e, false)
}

#[track_caller]
pub fn load_model(model: u64) {
    MODELS.lock().unwrap_or_else(|e| e.into_inner()).entry(model).or_insert((0, std::time::Instant::now())).1 = std::time::Instant::now();
    call("REQUEST_MODEL", &[model, 0]);
}

static MODELS: std::sync::Mutex<std::collections::BTreeMap<u64, (u32, std::time::Instant)>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

#[track_caller]
fn unneeded(all: &mut std::collections::BTreeMap<u64, (u32, std::time::Instant)>, rest: std::time::Duration) -> Vec<u64> {
    let done: Vec<u64> = all.iter().filter(|(_, (making, at))| *making == 0 && at.elapsed() >= rest).map(|(m, _)| *m).collect();
    all.retain(|m, _| !done.contains(m));
    done
}

#[track_caller]
fn release_models() {
    let done = unneeded(&mut MODELS.lock().unwrap_or_else(|e| e.into_inner()), std::time::Duration::from_secs(3));
    if done.is_empty() {
        return;
    }
    let own = player().map(model);
    done.into_iter().filter(|m| Some(*m) != own).for_each(|m| tell("SET_MODEL_AS_NO_LONGER_NEEDED", &[m]));
}

pub struct Creating(std::sync::Arc<std::sync::Mutex<Asked>>, u64);

impl Creating {
    #[track_caller]
    pub fn model(&self) -> u64 {
        self.1
    }
    #[cfg(test)]
    #[track_caller]
    pub fn waiting(model: u64) -> Creating {
        Creating(std::sync::Arc::new(std::sync::Mutex::new(Asked::Waiting { wrapper: 0, with: [0; 13] })), model)
    }
}

impl Drop for Creating {
    #[track_caller]
    fn drop(&mut self) {
        if let Some(m) = MODELS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&self.1) {
            *m = (m.0.saturating_sub(1), std::time::Instant::now());
        }
    }
}

enum Asked {
    Waiting { wrapper: u32, with: [u64; 13] },
    Running { task: u64, pin: u64 },
    Refused,
}

static ASKED: std::sync::Mutex<Vec<std::sync::Weak<std::sync::Mutex<Asked>>>> = std::sync::Mutex::new(Vec::new());

/// Weapons and things for hands are asked for only once the player's settings and what happened last time are known.
static HANDS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static HANDS_WAIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Whether something was to be put into a hand in this start of the game.
#[track_caller]
pub fn hands_wait() -> bool {
    HANDS_WAIT.load(std::sync::atomic::Ordering::Relaxed)
}
/// Once a frame, right after it was noted that the first one comes now.
#[track_caller]
pub fn fill_hands(on: bool) {
    HANDS.store(if !on { 2 } else { hands_wait().into() }, std::sync::atomic::Ordering::Relaxed);
}

#[track_caller]
pub fn make_asked() {
    release_models();
    let_go_of(&mut UNDONE.lock().unwrap_or_else(|e| e.into_inner()), |task| look(task).is_none_or(|t| t.0), |pin| {
        // SAFETY: the pin came from the hook and is released once.
        unsafe { (api().script_object_unpin)(pin) };
    });
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    asked.retain(|a| a.strong_count() > 0);
    if asked.is_empty() || !owns_things() {
        return;
    }
    let (mut later, mut not) = (Vec::new(), None);
    for one in asked.drain(..).filter_map(|a| a.upgrade()) {
        let mut a = one.lock().unwrap_or_else(|e| e.into_inner());
        if let Asked::Waiting { wrapper, with } = &*a {
            let hand = matches!(*wrapper, GIVES | MAKES_OBJECTS).then(|| HANDS.load(std::sync::atomic::Ordering::Relaxed));
            if hand == Some(2) {
                *a = Asked::Refused;
                continue;
            }
            if hand == Some(0) {
                HANDS_WAIT.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            if hand == Some(0) || not_now(*wrapper, &mut not) {
                later.push(std::sync::Arc::downgrade(&one));
                continue;
            }
            let gone = *wrapper == GIVES && !alive(Entity { lo: with[0], hi: with[1] });
            *a = if gone { None } else { request(*wrapper, with) }.map_or(Asked::Refused, |(task, pin)| Asked::Running { task, pin });
        }
    }
    asked.append(&mut later);
}
/// Whether something waits for the round of a script that may own things.
#[cfg(target_os = "linux")]
#[track_caller]
pub fn waits_for_a_script() -> bool {
    AWAITED.load(std::sync::atomic::Ordering::Relaxed) || ASKED.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|a| a.strong_count() > 0)
}

/// Whether the script at work in this round can't make that, but another one may. `not`: what was found out in this round.
#[cfg(target_os = "linux")]
#[track_caller]
fn not_now(wrapper: u32, _: &mut Option<bool>) -> bool {
    !crate::linux::can_make(wrapper)
}
#[cfg(windows)]
#[track_caller]
fn not_now(wrapper: u32, not: &mut Option<bool>) -> bool {
    wrapper == GIVES && *not.get_or_insert_with(crate::orders::not_now)
}

#[track_caller]
fn ask_for(wrapper: u32, model: u64, with: [u64; 13]) -> Option<Creating> {
    let one = std::sync::Arc::new(std::sync::Mutex::new(Asked::Waiting { wrapper, with }));
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).push(std::sync::Arc::downgrade(&one));
    if wrapper == GIVES {
        return Some(Creating(one, 0));
    }
    MODELS.lock().unwrap_or_else(|e| e.into_inner()).entry(model).or_insert((0, std::time::Instant::now())).0 += 1;
    Some(Creating(one, model))
}

pub enum Created {
    Waiting,
    Done(Entity),
    Failed,
}

#[track_caller]
fn person_cells(model: u64, at: [f32; 3], heading: f32, look: [u32; 3]) -> [u64; 13] {
    let mut a = [0u64; 13];
    (a[0], a[1], a[2], a[3], a[6], a[10]) = (model, xy(at), f(at[2]), f(heading), 1, 1);
    (a[8], a[9]) = (u64::from(look[0]) | u64::from(look[1]) << 32, look[2].into());
    a
}

#[track_caller]
pub fn create_as(model: u64, at: [f32; 3], heading: f32, look: impl FnOnce() -> Option<[u32; 3]>) -> Option<Creating> {
    create_if(model, at, heading, look, Need::Street).ok()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Need {
    Street,
    Player,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    Failed,
    Full,
    TooOften,
}

#[track_caller]
pub fn create_if(model: u64, at: [f32; 3], heading: f32, look: impl FnOnce() -> Option<[u32; 3]>, need: Need) -> Result<Creating, Refused> {
    // A hundred characters being made at once freezes the game (ReVIved-MP found the list it fills),
    // and the friend saw a hundred of themselves come in before their game froze (0.2.36). However it
    // comes about, no more than this many of one kind in ten seconds, and the log says who asked.
    const MOST: usize = 8;
    static LATELY: std::sync::Mutex<Vec<(u64, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
    static TOLD: std::sync::Mutex<Vec<(u64, &'static std::panic::Location<'static>, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
    let caller = std::panic::Location::caller();
    room_to_make(caller, need)?;
    if crate::world::movements_left().is_some_and(|n| n <= if need == Need::Player { 12 } else { 60 }) {
        return Err(Refused::Full);
    }
    {
        let mut lately = LATELY.lock().unwrap_or_else(|e| e.into_inner());
        lately.retain(|l| l.1.elapsed().as_secs() < 10);
        let made = lately.iter().filter(|l| l.0 == model).count();
        if made >= if need == Need::Player { MOST * 2 } else { MOST } {
            let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
            told.retain(|t| t.2.elapsed().as_secs() < 10);
            if !told.iter().any(|t| t.0 == model && t.1 == caller) {
                told.push((model, caller, std::time::Instant::now()));
                note(&format!("characters: refused another {model:016X} from {}:{}, {made} made in ten seconds", caller.file(), caller.line()));
            }
            return Err(Refused::TooOften);
        }
        lately.push((model, std::time::Instant::now()));
    }
    ask_for(0x18247, model, person_cells(model, at, heading, look().unwrap_or_default())).ok_or(Refused::Failed)
}

/// The game keeps a hundred half-made characters and a hundred half-made vehicles at most, and freezes
/// past that (ReVIved-MP, a106). As ReVIved-MP does: nothing new while either list holds 60.
const MOST_UNFINISHED: u32 = 60;
#[track_caller]
fn room_to_make(caller: &'static std::panic::Location<'static>, need: Need) -> Result<(), Refused> {
    static TOLD: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    if blind() || is_broken(MAKE) {
        return Err(Refused::Failed);
    }
    let (room, most) = match need {
        Need::Street => (crate::world::script_room(), MOST_UNFINISHED),
        Need::Player => (crate::world::script_places().is_none_or(|n| n >= 8), MOST_UNFINISHED + 25),
    };
    if !room {
        return Err(Refused::Full);
    }
    let Some(l) = crate::world::unfinished() else { return Ok(()) };
    let full = l[1].0 >= most || l[2].0 >= most;
    if full {
        let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
        if told.is_none_or(|t| t.elapsed().as_secs() >= 5) {
            *told = Some(std::time::Instant::now());
            note(&format!("making refused: the game has {} people and {} vehicles half made (from {}:{})", l[1].0, l[2].0, caller.file(), caller.line()));
        }
    }
    if full { Err(Refused::Full) } else { Ok(()) }
}

/// The cells of the hook's wrapper, which hands them on as they are: the first twelve are one piece of memory
/// to the game (0x4A80260). A preset stands where the model would, and the 1 at +46h says so; the game finds
/// the model by it (0x4AB91F0). FasterMP sets the same two (world.rs, GPL-3.0-or-later).
#[track_caller]
fn vehicle_cells(model: u64, at: [f32; 3], heading: f32, preset: Option<u32>) -> [u64; 13] {
    let mut a = [0u64; 13];
    (a[0], a[3], a[4], a[5], a[6]) = (model, 0xFFFF_FFFF << 32, xy(at), f(at[2]), f(heading));
    (a[7], a[8], a[10]) = (1 << 16, 1 << 40, f(-1.0) << 32);
    if let Some(p) = preset {
        a[0] = p.into();
        a[8] |= 1 << 48;
    }
    a
}

#[track_caller]
pub fn create_vehicle(model: u64, at: [f32; 3], heading: f32, preset: Option<u32>) -> Option<Creating> {
    if room_to_make(std::panic::Location::caller(), Need::Street).is_err() || crate::world::drawables_left().is_some_and(|n| n <= 20) {
        return None;
    }
    ask_for(MAKES_CARS, model, vehicle_cells(model, at, heading, preset))
}

/// An object with nothing special about it, asked for as the game's scripts do; ScriptHook VI's trainer does it so too.
#[track_caller]
pub fn create_object(model: u64, at: [f32; 3]) -> Option<Creating> {
    if blind() || crate::world::unfinished().is_some_and(|l| l[0].0 >= MOST_UNFINISHED) {
        return None;
    }
    let mut a = [0u64; 13];
    (a[0], a[1], a[2]) = (model, xy(at), f(at[2]));
    ask_for(MAKES_OBJECTS, model, a)
}

/// A weapon for somebody, without rounds. It is theirs a little later.
#[track_caller]
pub fn give_weapon(e: Entity, weapon: u32) -> Option<Creating> {
    let mut a = [0u64; 13];
    (a[0], a[1], a[4]) = (e.lo, e.hi, weapon.into());
    ask_for(GIVES, 0, a)
}

/// The script hook's own wrapper for vehicles, and ours for weapons ([`crate::orders`]).
const MAKES_CARS: u32 = 0xFFFF_FF01;
pub(crate) const GIVES: u32 = 0xFFFF_FF02;
/// The function for objects that the game's scripts have.
pub(crate) const MAKES_OBJECTS: u32 = 0x1_BE38;

#[cfg(target_os = "linux")]
#[track_caller]
fn request(wrapper: u32, a: &[u64; 13]) -> Option<(u64, u64)> {
    let (task, pin) = watched(MAKE, || crate::linux::make(wrapper, a), |_| false)??;
    if matches!(look(task), Some((true, None))) {
        // SAFETY: the pin came from the line above and is released once.
        unsafe { (api().script_object_unpin)(pin) };
        return None;
    }
    Some((task, pin))
}
#[cfg(windows)]
#[track_caller]
fn request(wrapper: u32, a: &[u64; 13]) -> Option<(u64, u64)> {
    if wrapper == GIVES {
        // Its last cell says what kind of order that is; the function puts its own behind the cells it knows of.
        let mut a = *a;
        a[9] = crate::orders::KIND.into();
        return request_now(crate::orders::gives().ok()??, &a);
    }
    if wrapper == MAKES_CARS {
        let before = crate::room::before(api().script_function_call as *const () as usize);
        let made = request_now(wrapper, a);
        crate::room::after(before, made.is_some());
        return made;
    }
    request_now(wrapper, a)
}

#[cfg(windows)]
#[track_caller]
fn request_now(wrapper: u32, a: &[u64; 13]) -> Option<(u64, u64)> {
    let (mut task, mut pin) = (0, 0);
    let cells = if wrapper == MAKES_OBJECTS { 10 } else { 13 };
    // SAFETY: that is how many cells each wrapper takes in this build; the pin keeps the returned task alive.
    unsafe {
        let with = [crate::orders::SCRIPT.into(), wrapper.into(), a.as_ptr() as u64, cells, &raw mut task as u64, 1];
        if crate::safely::call(MAKE, api().script_function_call as usize, with)? as i32 != 0 || task == 0 {
            return None;
        }
        if (api().script_object_pin)(task, &mut pin) != 0 {
            return None;
        }
    }
    if matches!(look(task), Some((true, None))) {
        // SAFETY: the pin came from the hook and is released once.
        unsafe { (api().script_object_unpin)(pin) };
        return None;
    }
    Some((task, pin))
}

#[track_caller]
fn look(task: u64) -> Option<(bool, Option<Entity>)> {
    let (mut w, mut got) = ([0u64; 7], 0);
    // SAFETY: a checked copy of our own process's memory; a bad address fails.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), task as _, w.as_mut_ptr().cast(), 56, &mut got) };
    (ok != 0 && got == 56).then(|| ((w[2] >> 16) & 0xFF == 5, Entity { lo: w[5], hi: w[6] }.some()))
}

impl Creating {
    /// Whether that order came to an end, whatever the outcome.
    #[track_caller]
    pub fn over(&self) -> bool {
        match *self.0.lock().unwrap_or_else(|e| e.into_inner()) {
            #[cfg(test)]
            Asked::Waiting { .. } if pretend::exists().is_some() => true,
            Asked::Waiting { .. } => false,
            Asked::Refused => true,
            Asked::Running { task, .. } => look(task).is_none_or(|t| t.0),
        }
    }

    #[track_caller]
    pub fn poll(&self) -> Created {
        let task = match *self.0.lock().unwrap_or_else(|e| e.into_inner()) {
            #[cfg(test)]
            Asked::Waiting { wrapper, with } if pretend::exists().is_some() => {
                let car = !matches!(wrapper, 0x18247 | MAKES_OBJECTS);
                let (at, z, heading) = if car { (with[4], with[5], with[6]) } else { (with[1], with[2], with[3]) };
                let made = pretend::make(std::sync::Arc::as_ptr(&self.0) as usize, car, self.1, [unf(at), unf(at >> 32), unf(z)], unf(heading));
                return made.map_or(Created::Waiting, Created::Done);
            }
            Asked::Waiting { .. } => return Created::Waiting,
            Asked::Refused => return Created::Failed,
            Asked::Running { task, .. } => task,
        };
        match look(task) {
            Some((_, Some(e))) if alive(e) => Created::Done(e),
            Some((true, None)) => Created::Failed,
            _ => Created::Waiting,
        }
    }
}

/// Orders nobody waits for any more that the game isn't done with. It writes the outcome into them whenever that is,
/// also after a minute in a menu, so each stays held until then. That it wasn't is how games ended before version 12.
static UNDONE: std::sync::Mutex<Vec<(u64, u64)>> = std::sync::Mutex::new(Vec::new());

#[track_caller]
fn let_go_of(undone: &mut Vec<(u64, u64)>, over: impl Fn(u64) -> bool, mut unpin: impl FnMut(u64)) {
    undone.retain(|(task, pin)| {
        let done = over(*task);
        if done { unpin(*pin) }
        !done
    });
}

impl Drop for Asked {
    #[track_caller]
    fn drop(&mut self) {
        if let Asked::Running { task, pin } = *self {
            let mut undone = UNDONE.lock().unwrap_or_else(|e| e.into_inner());
            undone.push((task, pin));
        }
    }
}

/// Every character the game has right now; its own limit is 600.
#[track_caller]
pub fn peds() -> Vec<Entity> {
    #[cfg(test)]
    if let Some(all) = pretend::list(false) {
        return all;
    }
    let mut all = vec![Entity::default(); 768];
    // SAFETY: our buffer with its length.
    crate::measure::count(crate::measure::LIST, "world_get_all(peds)", std::panic::Location::caller(), 0);
    let n = unsafe { (api().world_get_all)(0, all.as_mut_ptr(), all.len() as i32) };
    all.truncate(n.clamp(0, 768) as usize);
    all.retain(|e| e.some().is_some());
    all
}
#[track_caller]
pub fn no_own_people() {
    people(0.0);
}
/// The same of the people in the street.
#[track_caller]
pub fn people(share: f32) {
    static HAVE: OnceLock<Vec<&str>> = OnceLock::new();
    let all = ["SET_PED_DENSITY_MULTIPLIER_THIS_FRAME", "SET_SCENARIO_PED_DENSITY_MULTIPLIER_THIS_FRAME",
        "_SET_AMBIENT_PED_DENSITY_MULTIPLIER_THIS_FRAME"];
    for n in HAVE.get_or_init(|| all.into_iter().filter(|n| exists(n)).collect()) {
        call(n, &[f(share)]);
    }
}
#[track_caller]
fn ask(name: &'static str, e: Entity, missing: bool) -> bool {
    if exists(name) { yes(call(name, &[e.lo, e.hi])) } else { missing }
}
#[track_caller]
fn maybe(name: &'static str, e: Entity) -> bool {
    ask(name, e, false) || is_broken(name)
}
#[track_caller]
fn tell(name: &'static str, args: &[u64]) {
    if exists(name) {
        call(name, args);
    }
}
#[track_caller]
pub fn collided(e: Entity) -> bool {
    ask("HAS_ENTITY_COLLIDED_WITH_ANYTHING", e, false)
}
#[track_caller]
pub fn is_player(e: Entity) -> bool {
    maybe("IS_PED_A_PLAYER", e)
}
#[track_caller]
pub fn human(e: Entity) -> bool {
    ask("IS_PED_HUMAN", e, true)
}
#[track_caller]
pub fn in_story(e: Entity) -> bool {
    ask("IS_ENTITY_A_MISSION_ENTITY", e, true) || is_broken("IS_ENTITY_A_MISSION_ENTITY") || partner(e)
}
/// The other one of the two the story is played with.
#[track_caller]
fn partner(e: Entity) -> bool {
    exists("VI_GET_SECONDARY_PLAYER_PED") && {
        let r = call("VI_GET_SECONDARY_PLAYER_PED", &[]);
        Entity { lo: r[0], hi: r[1] } == e
    }
}
/// Whether a friend's shots count for this one of the story's people: not for those on the player's own side.
#[track_caller]
pub fn no_friend(e: Entity, player: Entity) -> bool {
    const HOW: &str = "GET_RELATIONSHIP_BETWEEN_PEDS";
    // A companion, respected, or liked.
    !partner(e) && !is_player(e) && (!exists(HOW) || call(HOW, &[e.lo, e.hi, player.lo, player.hi])[0] as u32 > 2)
}
/// Whether `by` did them harm since this was asked last.
#[track_caller]
pub fn harmed(e: Entity, by: Entity) -> bool {
    const HARMED: &str = "HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY";
    let yes = exists(HARMED) && yes(call(HARMED, &[e.lo, e.hi, by.lo, by.hi, 1, 1]));
    if yes {
        tell("CLEAR_ENTITY_LAST_DAMAGE_ENTITY", &[e.lo, e.hi]);
    }
    yes
}
#[track_caller]
pub fn limp(e: Entity) -> bool {
    ask("IS_PED_RAGDOLL", e, false)
}
#[track_caller]
pub fn down(e: Entity) -> bool {
    limp(e) || maybe("IS_PED_GETTING_UP", e) || is_broken("IS_PED_RAGDOLL")
}
#[track_caller]
pub fn knocked_out(e: Entity) -> bool {
    ask("WAS_PED_KNOCKED_OUT", e, false)
}
#[track_caller]
pub fn max_health(e: Entity) -> u16 {
    if !exists("GET_ENTITY_MAX_HEALTH") {
        return 0;
    }
    (call("GET_ENTITY_MAX_HEALTH", &[e.lo, e.hi, 0])[0] as i32).clamp(0, 65535) as u16
}
#[track_caller]
pub fn passer_by(e: Entity) {
    call("SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", &[e.lo, e.hi, 1]);
    call("SET_PED_KEEP_TASK", &[e.lo, e.hi, 1]);
    lawless(e);
    only_mine_to_hurt(e, true);
}
#[track_caller]
pub fn only_mine_to_hurt(e: Entity, on: bool) {
    tell("SET_ENTITY_ONLY_DAMAGED_BY_PLAYER", &[e.lo, e.hi, on.into()]);
}
#[track_caller]
pub fn hurt(e: Entity, by: u16) {
    tell("APPLY_DAMAGE_TO_PED", &[e.lo, e.hi, by.into(), -1i64 as u64, 0, 0, 0, 0]);
}
/// The same from someone: they flee from whoever it was, or fight back (as FasterMP does it, world.rs, GPL-3.0-or-later).
#[track_caller]
pub fn hurt_by(e: Entity, by: u16, who: Entity) {
    tell("APPLY_DAMAGE_TO_PED", &[e.lo, e.hi, by.into(), -1i64 as u64, who.lo, who.hi, 0, 0]);
}
#[track_caller]
pub fn hurtable(e: Entity) -> bool {
    const NOT: [&str; 5] = ["IS_PED_RAGDOLL", "IS_PED_CLIMBING", "IS_PED_VAULTING", "IS_PED_JUMPING", "IS_PED_GETTING_UP"];
    !dead(e) && !NOT.into_iter().any(|n| ask(n, e, false)) && !blind() && !any_broken(&CALM)
}
#[track_caller]
pub fn kill(e: Entity) {
    let most = max_health(e);
    if most > 1 && (1..most).contains(&health(e)) {
        tell("SET_ENTITY_HEALTH", &[e.lo, e.hi, 0, 0, 0, 0, 0]);
    } else {
        hurt(e, 1000);
    }
}
#[track_caller]
pub fn knock_out(e: Entity, ms: u32) {
    tell("TASK_KNOCKED_OUT", &[e.lo, e.hi, ms.into(), 0]);
}
#[track_caller]
pub fn scene(e: Entity) -> u32 {
    const NONE: u32 = 0x6C85_55B7;
    if !in_scene(e) || !exists("_GET_SCENARIO_POINT_TYPE_PED_IS_USING") {
        return 0;
    }
    let kind = call("_GET_SCENARIO_POINT_TYPE_PED_IS_USING", &[e.lo, e.hi])[0] as u32;
    if kind == NONE { 0 } else { kind }
}
#[track_caller]
pub fn in_scene(e: Entity) -> bool {
    exists("IS_PED_ACTIVE_IN_SCENARIO") && yes(call("IS_PED_ACTIVE_IN_SCENARIO", &[e.lo, e.hi, 0]))
}
#[track_caller]
pub fn cowering(e: Entity) -> bool {
    exists("GET_IS_TASK_ACTIVE") && yes(call("GET_IS_TASK_ACTIVE", &[e.lo, e.hi, 130]))
}
#[track_caller]
pub fn surrendering(e: Entity) -> bool {
    ask("_IS_PED_INTIMIDATED", e, false)
}
#[track_caller]
pub fn fleeing(e: Entity) -> bool {
    ask("IS_PED_FLEEING", e, false)
}
#[track_caller]
pub fn fights(e: Entity, with: Entity) -> bool {
    ask2("IS_PED_IN_COMBAT", e, with)
}
#[track_caller]
pub fn shooting(e: Entity) -> bool {
    ask("IS_PED_SHOOTING", e, false)
}
#[track_caller]
pub fn brawling(e: Entity, with: Entity) -> bool {
    ask("IS_PED_IN_MELEE_COMBAT", e, false)
        && exists("IS_PED_IN_COMBAT")
        && yes(call("IS_PED_IN_COMBAT", &[e.lo, e.hi, with.lo, with.hi]))
}
static BEGUN: std::sync::Mutex<Vec<(Entity, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
const BEGUN_MS: u128 = 6000;

#[track_caller]
fn begins(e: Entity) {
    let mut all = BEGUN.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|b| b.0 != e && b.1.elapsed().as_millis() < BEGUN_MS);
    all.push((e, std::time::Instant::now()));
}
#[track_caller]
fn begun_lately(e: Entity) -> bool {
    BEGUN.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|b| b.0 == e && b.1.elapsed().as_millis() < BEGUN_MS)
}
#[track_caller]
pub fn in_or_leaving(e: Entity) -> bool {
    in_scene(e) || exists("IS_PED_EXITING_SCENARIO") && yes(call("IS_PED_EXITING_SCENARIO", &[e.lo, e.hi, 0]))
        || any_broken(&["IS_PED_ACTIVE_IN_SCENARIO", "IS_PED_EXITING_SCENARIO"])
}
#[track_caller]
pub fn scene_has(e: Entity) -> bool {
    begun_lately(e) || in_or_leaving(e)
}
#[track_caller]
pub fn nothing_more(e: Entity) {
    forget(e, &[]);
}
/// Has them get up from a scene the game's own way: told so, it plays the end of the scene (Kerosene, which
/// ends all of its scenes like this, and FasterMP after it: animations.cpp, scenario.rs).
#[track_caller]
pub fn leave_scene(e: Entity) {
    nothing_more(e);
    when_still(e, "CLEAR_PED_TASKS", &[e.lo, e.hi, 1, 0]);
}
#[track_caller]
pub fn start_scene(e: Entity, kind: u32) {
    begins(e);
    tell("TASK_START_SCENARIO_IN_PLACE_HASH", &[e.lo, e.hi, kind.into(), -1i64 as u64, 1, 0, f(-1.0), 0]);
}
#[track_caller]
pub fn use_spot(e: Entity, kind: u32, at: [f32; 3]) {
    if !exists("FIND_SCENARIO_OF_TYPE_HASH") {
        return;
    }
    let r = call("FIND_SCENARIO_OF_TYPE_HASH", &[xy(at), f(at[2]), kind.into(), f(1.5), 0, 0]);
    if let Some(spot) = (Entity { lo: r[0], hi: r[1] }).some() {
        begins(e);
        tell("TASK_USE_SCENARIO_POINT", &[e.lo, e.hi, spot.lo, spot.hi, 0, -1i64 as u64, 1, 0, 0, 0, f(-1.0), 0, 0]);
    }
}
#[track_caller]
pub fn finish(e: Entity) {
    when_still(e, "CLEAR_PED_TASKS", &[e.lo, e.hi, 0, 0]);
}
#[track_caller]
pub fn cower(e: Entity, ms: u32) {
    tell("TASK_COWER", &[e.lo, e.hi, ms.into(), 0, 0, 0]);
}
#[track_caller]
pub fn surrender(e: Entity, to: Entity) {
    tell("_TASK_INTIMIDATED_2", &[e.lo, e.hi, to.lo, to.hi, 0, 0, 0, 0, 0, 0]);
}
#[track_caller]
pub fn brawl(e: Entity, with: Entity) {
    tell("TASK_COMBAT_PED", &[e.lo, e.hi, with.lo, with.hi, 0, 16, 0, 0]);
}
#[track_caller]
pub fn unhurt(e: Entity, on: bool) {
    call("SET_ENTITY_INVINCIBLE", &[e.lo, e.hi, on.into()]);
}
#[track_caller]
pub fn visible(e: Entity, on: bool) {
    call("SET_ENTITY_VISIBLE", &[e.lo, e.hi, on.into()]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_order_nobody_waits_for_is_held_until_the_game_is_done_with_it() {
        let mut undone = vec![(1, 11), (2, 22), (3, 33)];
        let mut let_go = Vec::new();
        let_go_of(&mut undone, |task| task == 2, |pin| let_go.push(pin));
        assert_eq!((&undone[..], &let_go[..]), (&[(1, 11), (3, 33)][..], &[22][..]));
        let_go_of(&mut undone, |_| false, |pin| let_go.push(pin));
        assert_eq!(let_go.len(), 1);
        let_go_of(&mut undone, |_| true, |pin| let_go.push(pin));
        assert!(undone.is_empty() && let_go == [22, 11, 33]);
    }

    #[test]
    fn what_a_function_is_is_the_same_the_first_time_and_ever_after() {
        const NAMES: [&str; 8] = ["TASK_LEAVE_VEHICLE", "_TASK_INTIMIDATED_2", "DELETE_PED", "SET_ENTITY_HEALTH", "GET_ENTITY_COORDS", "SET_PED_TO_LOAD_COVER", "CLEAR_AREA", "PLAYER_PED_ID"];
        let many: Vec<&'static str> = (0..3000).map(|i| &*Box::leak(format!("{}_{i}", NAMES[i % 8]).into_boxed_str())).collect();
        std::thread::scope(|s| (0..4).for_each(|t| {
            let many = &many;
            s.spawn(move || for round in 0..3 {
                for i in 0..many.len() {
                    let n = many[(i * (t * 2 + 1) + round) % many.len()];
                    let f = Fact::of(n);
                    assert_eq!((f.hash, f.is & 7), (hash(n), Fact::work_out(n).1), "{n}");
                }
                NAMES.iter().for_each(|n| assert_eq!((Fact::of(n).hash, Fact::of(n).is & 7), Fact::work_out(n)));
            });
        }));
        // The beginning of a longer one is another one.
        let long: &'static str = "GET_ENTITY_COORDS_AND_MORE";
        assert_eq!((Fact::of(long).hash, Fact::of(&long[..17]).hash), (hash(long), hash("GET_ENTITY_COORDS")));
        assert_eq!(Fact::work_out("TASK_LEAVE_VEHICLE").1, Fact::TASK | Fact::CHANGES | Fact::DELETES);
        assert_eq!([Fact::work_out("GET_ENTITY_COORDS").1, Fact::work_out("SET_PED_TO_LOAD_COVER").1], [0, Fact::DELETES]);
    }

    #[test]
    #[ignore]
    fn what_knowing_them_saves() {
        const NAMES: [&str; 6] = ["GET_ENTITY_COORDS", "IS_ENTITY_DEAD", "DOES_ENTITY_EXIST", "GET_PED_IN_VEHICLE_SEAT", "IS_PED_RAGDOLL", "SET_ENTITY_VELOCITY"];
        let time = |what: &str, f: &dyn Fn(&'static str) -> u64| {
            let t = std::time::Instant::now();
            let sum = (0..3_000_000).fold(0u64, |s, i| s.wrapping_add(f(std::hint::black_box(NAMES[i % 6]))));
            println!("{what}: {:.1} ns ({sum:x})", t.elapsed().as_nanos() as f64 / 3e6);
        };
        let set = std::sync::Mutex::new(std::collections::BTreeSet::from_iter((0..300).map(|i| &*Box::leak(format!("GET_{i}_ENTITY").into_boxed_str()))));
        time("each time", &|n| {
            let new = set.lock().unwrap().insert(n);
            Fact::work_out(n).0 + u64::from(new)
        });
        time("kept", &|n| Fact::of(n).hash);
    }

    #[test]
    fn a_look_goes_into_two_cells_and_changes_no_other() {
        let make = |look| person_cells(5, [1.0, 2.0, 3.0], 0.5, look);
        let (plain, dressed) = (make([0; 3]), make([0x1234_5678, 0xAABB_CCDD, 0xFF03_0414]));
        assert_eq!(plain, [5, xy([1.0, 2.0, 3.0]), f(3.0), f(0.5), 0, 0, 1, 0, 0, 0, 1, 0, 0]);
        assert_eq!((dressed[8], dressed[9]), (0xAABB_CCDD_1234_5678, 0xFF03_0414));
        assert!((0..13).filter(|i| ![8, 9].contains(i)).all(|i| plain[i] == dressed[i]));
    }

    #[test]
    fn a_stop_of_the_games_breaks_a_function_and_a_message_doesnt() {
        assert!(breaks(0x8000_0003) && breaks(0xC000_0005));
        assert!(![0xE06D_7363, 0x4001_0006, 0x406D_1388, 0x8000_0004].into_iter().any(breaks));
    }

    #[test]
    fn a_preset_goes_into_two_cells_and_changes_no_other() {
        let make = |preset| vehicle_cells(0xBF0A_70C5_2349_C98F, [1.0, 2.0, 3.0], 0.5, preset);
        let (plain, police) = (make(None), make(Some(0x8BDE_041C)));
        assert_eq!(plain, [0xBF0A_70C5_2349_C98F, 0, 0, 0xFFFF_FFFF << 32, xy([1.0, 2.0, 3.0]), f(3.0), f(0.5), 1 << 16, 1 << 40, 0, f(-1.0) << 32, 0, 0]);
        assert_eq!((police[0], police[8]), (0x8BDE_041C, 1 << 40 | 1 << 48));
        assert!((0..13).filter(|i| ![0, 8].contains(i)).all(|i| plain[i] == police[i]));
        let bytes: Vec<u8> = police.iter().flat_map(|c| c.to_le_bytes()).collect();
        assert_eq!((&bytes[..4], bytes[0x45], bytes[0x46], bytes[0x47]), (&0x8BDE_041Cu32.to_le_bytes()[..], 1, 1, 0));
    }

    #[test]
    fn a_function_that_broke_is_known_from_then_on() {
        assert!(!is_broken("A_TEST_FUNCTION"));
        broke("A_TEST_FUNCTION", "for the test");
        broke("A_TEST_FUNCTION", "again");
        assert!(is_broken("A_TEST_FUNCTION") && !is_broken("ANOTHER"));
        assert!(any_broken(&["ANOTHER", "A_TEST_FUNCTION"]) && !any_broken(&["ANOTHER"]) && !any_broken(&[]));
        assert_eq!(BROKE.lock().unwrap().iter().filter(|n| **n == "A_TEST_FUNCTION").count(), 1);
    }

    #[test]
    fn what_was_switched_off_is_told_once_and_one_after_another() {
        let start = std::time::Instant::now();
        let at = |s: u64| start + std::time::Duration::from_secs(s);
        let mut all = (None, vec![TELEPORT_OFF]);
        assert_eq!((next_off(&mut all, at(0)), next_off(&mut all, at(20))), (Some(TELEPORT_OFF), None));
        all.1.extend([BOARD_OFF, "a third"]);
        assert_eq!([21, 22, 28, 29, 60].map(|s| next_off(&mut all, at(s))), [Some(BOARD_OFF), None, None, Some("a third"), None]);
        assert_eq!((missed(TELEPORT), missed(BOARD), missed("GET_CLOCK_HOURS")), (Some(TELEPORT_OFF), Some(BOARD_OFF), None));
        assert!(TRIP.iter().all(|n| missed(n) == Some(TELEPORT_OFF)));
        assert!(MUST_KNOW.iter().chain(&CALM).all(|n| missed(n).is_some()) && MUST_KNOW.iter().all(|n| missed(n) != missed(CALM[0])));
    }

    #[cfg(target_env = "msvc")]
    #[test]
    fn a_broken_function_is_run_once_and_what_it_held_is_given_back() {
        use crate::safely::tests::{Pretend, as_the_hook_does};
        use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS};
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
        static SETTLES: AtomicBool = AtomicBool::new(false);
        static HERE: AtomicU32 = AtomicU32::new(0);
        unsafe extern "system" fn others(info: *mut EXCEPTION_POINTERS) -> i32 {
            // SAFETY: the system hands a valid record; int3 is one byte long.
            unsafe {
                if (*(*info).ExceptionRecord).ExceptionCode as u32 != INT3 || !SETTLES.load(Relaxed) || !on_our_thread() {
                    return 0;
                }
                (*(*info).ContextRecord).Rip += 1;
            }
            -1
        }
        // SAFETY: only asks which thread this is.
        HERE.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, Relaxed);
        ROUNDS.store(HERE.load(Relaxed), Relaxed);
        watch_faults();
        // SAFETY: as it says there.
        unsafe { AddVectoredExceptionHandler(0, Some(others)) };

        const NAMES: [[&str; 3]; 3] = [["read 0", "read 1", "read 2"], ["int3 0", "int3 1", "int3 2"], ["divide 0", "divide 1", "divide 2"]];
        for (how, names) in NAMES.into_iter().enumerate() {
            for (depth, name) in names.into_iter().enumerate() {
                let p = Pretend::at(depth as u32);
                let runs = std::cell::Cell::new(0);
                let go = |more: u32| watch(&[p.lock()], name, || { runs.set(runs.get() + 1); as_the_hook_does(&p, more, how as u32) }, |r| *r != [0; 2]);
                let before = p.is();
                assert_eq!((go(2), p.is(), is_broken(name)), (None, before, true), "{name}");
                assert_eq!((go(2), p.is(), runs.get()), (None, before, 1), "{name}");
            }
        }
        SETTLES.store(true, Relaxed);
        let p = Pretend::at(1);
        let r = watch(&[p.lock()], "int3 settled", || as_the_hook_does(&p, 0, 1), |_| false);
        assert!(r == Some([1, 0]) && !is_broken("int3 settled") && p.is().1 == 1);
        SETTLES.store(false, Relaxed);
        let go = |name, more, answer| watch(&[p.lock()], name, || { as_the_hook_does(&p, more, 1); answer }, |r| *r != 0);
        assert_eq!((go("int3 went on", 0, 5), is_broken("int3 went on")), (Some(5), false));
        assert_eq!((go("int3 with the lock", 1, 5), is_broken("int3 with the lock"), p.is().1), (None, true, 1));
        assert_eq!((go("int3 without an answer", 0, 0), is_broken("int3 without an answer")), (None, true));
        assert_eq!((watch(&[], "no lock", || as_the_hook_does(&p, 0, 0), |_| true), p.is().1), (None, 1));
        ROUNDS.store(0, Relaxed);
        assert_eq!((watch(&[p.lock()], "unseen", || as_the_hook_does(&p, 2, 0), |_| true), p.is().1, is_broken("unseen")), (None, 1, true));
        ROUNDS.store(HERE.load(Relaxed), Relaxed);
        let looking = || {
            let (has, had) = std::sync::mpsc::channel();
            let (end, ends) = std::sync::mpsc::channel::<()>();
            let other = std::thread::spawn(move || {
                let _name = LAST.lock().unwrap_or_else(|e| e.into_inner());
                has.send(()).unwrap();
                ends.recv().unwrap();
            });
            had.recv().unwrap();
            let r = as_the_hook_does(&p, 0, 0);
            end.send(()).unwrap();
            other.join().unwrap();
            r
        };
        assert_eq!((watch(&[p.lock()], "looked at", looking, |_| true), is_broken("looked at")), (None, true));
        as_the_hook_does(&p, 0, 0);
        assert_eq!(FAULT.load(Relaxed), 0);
        ROUNDS.store(0, Relaxed);
    }

    #[test]
    fn what_has_to_be_known_may_fail_a_few_times_and_not_for_ever() {
        let t = std::time::Instant::now();
        let at = |s: u64| t + std::time::Duration::from_secs(s);
        let mut all = Vec::new();
        assert_eq!([0, 1, 2].map(|s| strikes(&mut all, MUST_KNOW[0], at(s))), [1, 2, 3]);
        assert_eq!(strikes(&mut all, MUST_KNOW[1], at(3)), 1, "each for itself");
        assert_eq!(strikes(&mut all, MUST_KNOW[0], at(4)), STRIKES);
        assert_eq!((strikes(&mut all, MUST_KNOW[0], at(400)), all.len()), (1, 2), "hours of play don't add up");
        assert_eq!(strike("SOMETHING_ELSE"), None);
    }

    #[test]
    fn what_is_read_once_a_frame_is_read_anew_in_the_next_and_after_a_change() {
        let _one = pretend::start();
        let e = |n: u64| Entity { lo: 0xABC_0000 + n, hi: 77 };
        ONCE_ON.set(true);
        let asked = std::cell::Cell::new(0);
        let read = |n| once("a test", e(n), || { asked.set(asked.get() + 1); asked.get() });
        let same = (0..50).any(|_| { let a = read(1); (0..4).all(|_| read(1) == a) });
        assert!(same);
        assert!(read(2) != read(1));
        let before = read(1);
        once_more(e(1));
        assert!(read(1) > before);
        let before = read(1);
        FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert!(read(1) > before);
        assert_eq!(once("another", e(1), || "text"), "text");
        ONCE_ON.set(false);
    }

    #[test]
    fn people_walk_the_other_way_when_one_broke() {
        let broken = |all: &'static [&'static str]| move |n: &str| all.contains(&n);
        assert!(!other_way(ANY_MEANS, STRAIGHT, broken(&[])));
        assert!(other_way(ANY_MEANS, STRAIGHT, broken(&[ANY_MEANS])) && other_way(STRAIGHT, ANY_MEANS, broken(&[STRAIGHT])));
        assert!(!other_way(ANY_MEANS, STRAIGHT, broken(&[ANY_MEANS, STRAIGHT])));
        assert!([ANY_MEANS, STRAIGHT, "TASK_STAND_STILL", "_TASK_INTIMIDATED_2"].into_iter().all(gives_a_task));
        assert!(!["GET_IS_TASK_ACTIVE", "SET_PED_KEEP_TASK", "CLEAR_PED_TASKS"].into_iter().any(gives_a_task));
    }

    #[test]
    fn only_seats_a_car_has_and_only_standing_cars_are_climbed_out_of() {
        assert!(has_seat(DRIVER, Some(0)) && !has_seat(0, Some(0)) && has_seat(2, Some(3)) && !has_seat(3, Some(3)));
        assert!(has_seat(7, None) && !has_seat(8, None) && !has_seat(-2, None) && !has_seat(0, Some(-1)));
        assert!(!has_seat(DRIVER, Some(-1)), "a trailer");
        assert!(has_seat(14, Some(40)) && !has_seat(15, Some(40)), "the game has no more");
        assert!(can_climb_out(1.0, 0.0, false) && !can_climb_out(0.2, 0.0, false) && !can_climb_out(1.0, 3.5, false));
        assert!(!can_climb_out(1.0, 0.0, true), "a helicopter that hovers");
    }

    #[test]
    fn limits_are_set_again_and_put_back_once() {
        let mut was = None;
        assert_eq!(limit(&mut was, false, 0.0), None, "never touched, never put back");
        assert_eq!([0.0, 500.0, 2500.0].map(|t| limit(&mut was, true, t)), [Some(0.0), None, Some(0.0)]);
        assert_eq!([2600.0, 2700.0].map(|t| limit(&mut was, false, t)), [Some(1.0), None]);
        assert_eq!(limit(&mut was, true, 2800.0), Some(0.0));
    }

    #[test]
    fn models_are_let_go_once_nothing_is_made_of_them() {
        let now = std::time::Instant::now();
        let mut all = std::collections::BTreeMap::from([(1, (0, now)), (2, (1, now))]);
        assert!(unneeded(&mut all, std::time::Duration::from_secs(60)).is_empty());
        assert_eq!(unneeded(&mut all, std::time::Duration::ZERO), [1]);
        assert_eq!(all.len(), 1);
    }

    #[test]
    fn climbing_out_takes_back_a_seat_still_waited_for() {
        let who = |lo| Entity { lo, hi: 0 };
        let one = |of, name| Held { of, name, with: Vec::new(), since: std::time::Instant::now() };
        let all = || vec![one(who(1), "SET_PED_INTO_VEHICLE"), one(who(1), "SET_ENTITY_COORDS_NO_OFFSET"), one(who(2), "SET_PED_INTO_VEHICLE")];
        let left = |names: &[&str]| { let mut h = all(); take_back(&mut h, who(1), names); h.iter().map(|h| (h.of.lo, h.name)).collect::<Vec<_>>() };
        assert_eq!(left(INTO), [(1, "SET_ENTITY_COORDS_NO_OFFSET"), (2, "SET_PED_INTO_VEHICLE")]);
        assert_eq!(left(OUT).len(), 3);
        assert_eq!(left(&[]), [(2, "SET_PED_INTO_VEHICLE")]);
    }

    #[test]
    fn a_place_or_speed_that_is_no_number_never_reaches_the_game() {
        let _game = pretend::start();
        let car = pretend::add(pretend::Thing { car: true, ..Default::default() });
        for bad in [f32::NAN, f32::INFINITY] {
            place(car, [0.0, bad, 0.0]);
            rotate(car, [bad, 0.0, 0.0]);
            push(car, [0.0, 0.0, bad]);
            spin(car, [bad; 3]);
        }
        pretend::with(|w| assert!(w.odd.is_empty() && !w.calls.keys().any(|k| k.starts_with("SET_")), "{:?}", w.calls));
        push(car, [1.0; 3]);
        assert_eq!(pretend::with(|w| w.all[&car].vel), [1.0; 3]);
    }

    #[test]
    fn whoever_got_into_a_car_since_isnt_warped_out_of_it() {
        let _game = pretend::start();
        let who = pretend::add(pretend::Thing::default());
        assert!(!seated(who));
        let car = pretend::add(pretend::Thing { car: true, ..Default::default() });
        pretend::with(|w| w.all.get_mut(&car).unwrap().seats[2] = who);
        assert!(seated(who) && !seated(car));
    }

    #[test]
    fn names_and_the_table_match_the_hook() {
        assert_eq!(hash("ADDER"), 0x5649_0000_B779_A091);
        assert_eq!(std::mem::offset_of!(Api, native_call), 8 + 8 * 9);
        assert_eq!(std::mem::offset_of!(Api, tick_register), 8 + 8 * 12);
        assert_eq!(std::mem::offset_of!(Api, native_exists), 8 + 8 * 18);
        assert_eq!(std::mem::offset_of!(Api, script_object_unpin), 8 + 8 * 21);
    }

    #[test]
    fn a_checkpoint_is_laid_out_as_the_game_reads_it() {
        let table = [0u64, 0, 7];
        let b = beam(&table, [1.0, 2.0, 3.0], true);
        let at = &raw const b.table as usize;
        assert_eq!((at % 16, size_of::<Beam>() - 8 >= 0x70), (8, true));
        assert_eq!((&raw const b.at as usize - at, &raw const b.flags as usize - at), (8, 0x18));
        assert_eq!((b.table, b.flags, b.before, b.rest[0]), (table.as_ptr() as u64, [1, 1, 1, 0], 0, 0));
        assert_eq!(b.at, [1.0, 2.0, 3.0, 0.0]);
    }

    #[test]
    fn the_most_stars_go_back_to_what_they_were_before_the_police_were_off() {
        let mut before = None;
        assert_eq!(most_to_set(&mut before, true, 6), Some(0));
        assert_eq!(most_to_set(&mut before, true, 0), None);
        assert_eq!(most_to_set(&mut before, true, 3), Some(0));
        assert_eq!(most_to_set(&mut before, false, 0), Some(6));
        assert_eq!(most_to_set(&mut before, false, 6), None);
        assert_eq!(most_to_set(&mut before, true, 0), None);
        assert_eq!(most_to_set(&mut before, false, 0), Some(0));
    }
}

#[repr(C)]
pub(crate) struct ClothingCommands {
    init: unsafe extern "C" fn(u64),
    push: unsafe extern "C" fn(u64),
    call: unsafe extern "C" fn() -> *const u64,
    wear: u64,
    remove: u64,
}

pub(crate) fn clothing_commands() -> Option<ClothingCommands> {
    commands(0x33E8_0177_B03D_A5B6, 0xD91A_A37E_72B9_1618)
}

pub(crate) fn commands(wear: u64, remove: u64) -> Option<ClothingCommands> {
    let api = api();
    let find = |id: u64| {
        // SAFETY: the hook accepts arbitrary IDs for its presence check.
        [id, hash(&format!("_0x{id:016X}"))].into_iter().find(|&h| unsafe { (api.native_exists)(h) != 0 })
    };
    Some(ClothingCommands {
        init: api.native_init, push: api.native_push64, call: api.native_call,
        wear: find(wear)?,
        remove: find(remove)?,
    })
}
