use std::sync::OnceLock;

use crate::{game, world};

#[repr(C)]
#[derive(Default)]
pub(crate) struct Out {
    pub result: u64,
    pub at: u64,
    pub code: u32,
}

#[cfg(target_env = "msvc")]
unsafe extern "C" {
    fn safely_call(f: usize, with: *const u64, out: *mut Out) -> i32;
    fn safely_depth(lock: usize, me: usize) -> i32;
    fn safely_give_back(lock: usize, me: usize, give: usize, to: i32) -> i32;
    fn safely_place(at: u32);
}
#[cfg(target_os = "linux")]
use crate::linux::c::safely::*;
#[cfg(not(any(target_env = "msvc", target_os = "linux")))]
mod plain {
    use super::Out;
    pub unsafe fn safely_call(f: usize, a: *const u64, out: *mut Out) -> i32 {
        type Any = unsafe extern "win64" fn(f64, ...) -> u64;
        // SAFETY: by the caller.
        unsafe {
            let a = &*a.cast::<[f64; 6]>();
            (*out).result = std::mem::transmute::<usize, Any>(f)(a[0], a[1], a[2], a[3], a[4], a[5]);
        }
        1
    }
    pub unsafe fn safely_place(_: u32) {}
    pub unsafe fn safely_depth(_: usize, _: usize) -> i32 {
        0
    }
    pub unsafe fn safely_give_back(_: usize, _: usize, _: usize, _: i32) -> i32 {
        0
    }
}
#[cfg(not(any(target_env = "msvc", target_os = "linux")))]
use plain::*;

pub struct Lock {
    name: &'static str,
    at: usize,
    take: usize,
    give_back: usize,
    me: usize,
}

const SCRIPTS_LOCK: usize = 0xAAD_44E0;
const TAKE: usize = 0x4B40;
const GIVE_BACK: usize = 0x4D9_DAB0;
const TAKE_IS: [u8; 62] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x8B, 0x69, 0x1C, 0x48, 0x8B, 0x19, 0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0, 0, 0,
    0x48, 0x89, 0xCE, 0x48, 0x8B, 0x00, 0x8B, 0xB8, 0x54, 0x14, 0, 0, 0x83, 0xFF, 0xFF, 0x0F, 0x84, 0x83, 0, 0, 0, 0x48, 0x89, 0xD8, 0x48, 0xC1, 0xE8, 0x20,
    0x39, 0xC7, 0x75, 0x05, 0xFF, 0x46, 0x10,
];
const GIVE_BACK_IS: [u8; 51] = [
    0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10, 0x75, 0x2A, 0x49, 0xB8, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x44, 0x8D, 0x48, 0xFF, 0x48, 0x89, 0xC2, 0x4D, 0x09, 0xC1,
    0xF0, 0x4C, 0x0F, 0xB1, 0x09, 0x48, 0x39, 0xC2, 0x75, 0xEC, 0xF7, 0xC2, 0xFE, 0xFF, 0xFF, 0xFF, 0x0F, 0x85, 0x6E, 0xC1, 0x27, 0xFB, 0xC3,
];

const TASKS_LOCK: usize = 0x761_2D90;
const TASKS_LOCK_USED: [(usize, [u8; 12]); 2] = [
    (0x17E_A305, [0x48, 0x8D, 0x0D, 0x84, 0x8A, 0xE2, 0x05, 0xE8, 0x2F, 0xA8, 0x81, 0xFE]),
    (0x1EC_8503, [0x48, 0x8D, 0x0D, 0x86, 0xA8, 0x74, 0x05, 0xE8, 0x31, 0xC6, 0x13, 0xFE]),
];

/// Whether this is the function that takes a lock: the game's own, or one LARP builds (LARP More Better 0.8.1) put in its
/// place, with a jump over its first whole instructions (12 bytes) and the rest as it was. Theirs keeps the lock as the
/// game does: the thread's number, then how deep. The game's own code, which doesn't change, gives back what theirs took,
/// and [`Lock::hold`] looks how deep it is after the first time.
fn takes(now: &[u8]) -> bool {
    const OVER: usize = 12;
    now == TAKE_IS || now.len() == TAKE_IS.len() && now[0] == 0xE9 && now[5..OVER] == [0xCC; OVER - 5] && now[OVER..] == TAKE_IS[OVER..]
}

pub fn locks() -> &'static [Lock] {
    static LOCKS: OnceLock<Vec<Lock>> = OnceLock::new();
    LOCKS.get_or_init(|| {
        let Some(base) = world::base() else { return Vec::new() };
        let is = |at: usize, code: &[u8]| world::code(base + at, code.len()).is_some_and(|b| b == code);
        let place = world::thread_place(base + TAKE + 18);
        if !world::code(base + TAKE, TAKE_IS.len()).is_some_and(|b| takes(&b)) || !is(GIVE_BACK, &GIVE_BACK_IS) || place.is_none() {
            game::note("the scripts' lock isn't as expected: it can't be given back if the game fails while it is held");
            return Vec::new();
        }
        // SAFETY: only keeps the number, before anything asks how deep a lock is held in the game.
        unsafe { safely_place(place.unwrap_or(0)) };
        let lock = |name, at| Lock { name, at: base + at, take: base + TAKE, give_back: base + GIVE_BACK, me: 0 };
        let mut all = vec![lock("the scripts' lock", SCRIPTS_LOCK)];
        if TASKS_LOCK_USED.iter().all(|(at, code)| is(*at, code)) {
            all.push(lock("the tasks' lock", TASKS_LOCK));
        } else {
            game::note("the tasks' lock isn't as expected: it can't be given back if the game fails while it is held");
        }
        all
    })
}
pub fn scripts_lock() -> Option<&'static Lock> {
    locks().first()
}

pub type Depths = [i32; 2];
pub fn depths(locks: &[Lock]) -> Depths {
    std::array::from_fn(|i| locks.get(i).map_or(0, Lock::depth))
}
pub fn back_to(locks: &[Lock], before: Depths) -> Option<String> {
    let said: Vec<String> = locks.iter().enumerate().rev().filter_map(|(i, l)| l.back_to(*before.get(i)?)).collect();
    (!said.is_empty()).then(|| said.join(", "))
}

impl Lock {
    pub fn depth(&self) -> i32 {
        // SAFETY: only reads, and catches a fault; it is there for as long as the game is.
        unsafe { safely_depth(self.at, self.me) }
    }

    pub fn back_to(&self, before: i32) -> Option<String> {
        let deep = self.depth();
        if deep <= before {
            return None;
        }
        // SAFETY: the lock and what gives it back were checked where this was made. Only what this thread itself
        // holds is given back: the owner is compared before each time.
        let n = unsafe { safely_give_back(self.at, self.me, self.give_back, before) };
        let name = self.name;
        Some(if n < 0 { format!("{name} is stuck {deep} deep") } else { format!("{name} was given back, from {deep} deep to {before}") })
    }

    fn hold(&self) -> Option<Held<'_>> {
        let before = self.depth();
        // SAFETY: the game's own function for this lock; it takes the address and nothing else.
        unsafe { call_with(std::slice::from_ref(self), self.name, self.take, [self.at as u64]) }?;
        if self.depth() != before + 1 {
            // Then how deep it is can't be told, and later it couldn't be given back: so right now, and never again.
            // SAFETY: as above, for the one that gives back what was just taken.
            unsafe { call_with(std::slice::from_ref(self), self.name, self.give_back, [self.at as u64]) };
            game::broke(self.name, "it isn't counted as thought");
            return None;
        }
        Some(Held { lock: self, before })
    }
}

pub struct Held<'a> {
    lock: &'a Lock,
    before: i32,
}
impl Drop for Held<'_> {
    fn drop(&mut self) {
        let took = self.lock.depth();
        if took != self.before + 1 {
            game::note(&format!("{} is {took} deep, {} was expected", self.lock.name, self.before + 1));
        }
        self.lock.back_to(self.before);
    }
}

#[allow(dead_code)] // What uses it isn't in every edition.
pub fn locked<T>(f: impl FnOnce() -> T) -> Option<T> {
    let _held = scripts_lock()?.hold()?;
    Some(f())
}

/// Calls the function at an address, for up to six whole numbers, addresses, or fractions as [`game::f`] makes them.
/// `None` when it failed, now or before: it isn't called again until the game is started again, and what it held of the
/// game's [`locks`] is given back. Costs some 15 ns over a plain call; the checked read that
/// follows each look-up costs 250 (measured 2026-12-22, in a release build).
///
/// # Safety
/// The function is there and takes these. Nothing it could free or change is held on to by the caller.
#[track_caller]
pub unsafe fn call<const N: usize>(name: &'static str, at: usize, with: [u64; N]) -> Option<u64> {
    crate::measure::count(crate::measure::GAMEFN, name, std::panic::Location::caller(), 0);
    // SAFETY: by the caller.
    unsafe { call_with(locks(), name, at, with) }
}

unsafe fn call_with<const N: usize>(locks: &[Lock], name: &'static str, at: usize, with: [u64; N]) -> Option<u64> {
    const { assert!(N <= 6) };
    if game::is_broken(name) {
        return None;
    }
    let mut all = [0u64; 6];
    all[..N].copy_from_slice(&with);
    let before = depths(locks);
    let mut out = Out::default();
    // SAFETY: by the caller; the C side keeps neither address.
    if unsafe { safely_call(at, all.as_ptr(), &mut out) } != 0 {
        return Some(out.result);
    }
    let freed = back_to(locks, before);
    let place = (out.at as usize).checked_sub(world::base().unwrap_or(0)).map_or("?".into(), |p| format!("{p:x}"));
    game::broke(name, &format!("{:08x} at game+{place}, {}", out.code, freed.as_deref().unwrap_or("no lock was left held")));
    None
}

#[cfg(all(test, target_env = "msvc"))]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    #[repr(C, align(16))]
    pub struct Pretend([AtomicU32; 5], AtomicU32);
    impl Pretend {
        fn new() -> Pretend {
            Pretend([0, u32::MAX, 0, 0, 0].map(AtomicU32::new), AtomicU32::new(7))
        }
        pub fn lock(&self) -> Lock {
            Lock { name: "test: a lock", at: self.0.as_ptr() as usize, take: take as *const () as usize, give_back: give_back as *const () as usize, me: self.1.as_ptr() as usize }
        }
        pub fn is(&self) -> (u32, u32) {
            (self.0[1].load(Relaxed), self.0[4].load(Relaxed))
        }
        pub fn at(depth: u32) -> Pretend {
            let p = Pretend::new();
            (0..depth).for_each(|_| take(&p.0));
            p
        }
    }
    extern "win64" fn take(l: &[AtomicU32; 5]) {
        l[1].store(7, Relaxed);
        l[4].fetch_add(1, Relaxed);
    }
    extern "win64" fn give_back(l: &[AtomicU32; 5]) {
        if l[4].fetch_sub(1, Relaxed) == 1 {
            l[1].store(u32::MAX, Relaxed);
        }
    }

    extern "win64" fn fails(l: &[AtomicU32; 5], more: u32, how: u32) -> u64 {
        (0..more).for_each(|_| take(l));
        // SAFETY: on purpose: each of these is a fault, caught by who called.
        unsafe {
            match how {
                0 => std::ptr::null::<u64>().read_volatile(),
                1 => {
                    std::arch::asm!("int3");
                    1
                }
                _ => {
                    std::arch::asm!("xor ecx, ecx", "mov eax, 1", "xor edx, edx", "div ecx", out("eax") _, out("ecx") _, out("edx") _);
                    1
                }
            }
        }
    }

    pub fn as_the_hook_does(p: &Pretend, more: u32, how: u32) -> [u64; 2] {
        let mut out = Out::default();
        let with = [p.0.as_ptr() as u64, more.into(), how.into(), 0, 0, 0];
        // SAFETY: made for these three.
        unsafe { safely_call(fails as *const () as usize, with.as_ptr(), &mut out) };
        [out.result, 0]
    }

    #[test]
    fn what_takes_a_lock_is_known_with_larps_jump_in_it_too() {
        assert!(takes(&TAKE_IS));
        let mut larp = TAKE_IS;
        larp[..12].copy_from_slice(&[0xE9, 0xFB, 0xBC, 0xED, 0xFF, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC]);
        assert!(takes(&larp), "as LARP More Better 0.8.1 has it");
        for i in (0..TAKE_IS.len()).filter(|i| !(1..5).contains(i)) {
            let mut other = larp;
            other[i] ^= 1;
            assert!(!takes(&other), "another at {i}");
        }
        assert!(!takes(&larp[..61]) && !takes(&[]));
    }

    #[test]
    fn what_a_function_that_fails_held_is_given_back_and_no_more() {
        let names = ["test: null read", "test: int3", "test: divide"];
        for (how, code) in [(0, 0xC000_0005), (1, 0x8000_0003), (2, 0xC000_0094u32)] {
            for before in 0..3 {
                for more in 0..3 {
                    let p = Pretend::at(before);
                    let l = p.lock();
                    // SAFETY: made for these three.
                    let mut out = Out::default();
                    let with = [l.at as u64, more, how, 0, 0, 0];
                    // SAFETY: as above.
                    assert_eq!(unsafe { safely_call(fails as *const () as usize, with.as_ptr(), &mut out) }, 0);
                    assert_eq!((out.code, l.depth()), (code, before as i32 + more as i32));
                    assert_eq!(l.back_to(before as i32).is_some(), more > 0);
                    assert_eq!(p.is(), (if before == 0 { u32::MAX } else { 7 }, before), "{how} {before} {more}");
                    assert_eq!(l.back_to(before as i32), None, "never twice");
                }
            }
            let p = Pretend::at(1);
            let go = || unsafe { call_with(&[p.lock()], names[how as usize], fails as *const () as usize, [p.0.as_ptr() as u64, 2, how]) };
            assert_eq!((go(), p.is()), (None, (7, 1)));
            assert!(game::is_broken(names[how as usize]));
            p.0[4].store(9, Relaxed);
            assert_eq!((go(), p.is()), (None, (7, 9)), "not called, nothing touched");
        }
    }

    #[test]
    fn a_lock_somebody_else_has_is_left_alone() {
        let p = Pretend::at(2);
        for other in [8, u32::MAX] {
            p.1.store(other, Relaxed);
            assert_eq!((p.lock().depth(), p.lock().back_to(0), p.is()), (0, None, (7, 2)));
        }
        extern "win64" fn nothing(_: usize) {}
        p.1.store(7, Relaxed);
        let l = Lock { give_back: nothing as *const () as usize, ..p.lock() };
        assert!(l.back_to(0).is_some_and(|s| s.contains("stuck")) && p.is() == (7, 2));
        assert_eq!(Lock { at: 16, ..p.lock() }.depth(), 0);
    }

    #[test]
    fn whole_numbers_and_fractions_arrive_where_they_are_looked_for() {
        extern "win64" fn six(a: u8, b: f32, c: u32, d: f32, e: u64, f: f32) -> u64 {
            assert!((b, d, f) == (-0.5, 1.25, 3.0));
            u64::from(a) + u64::from(c) + e
        }
        extern "win64" fn whole(a: u64, b: i32, c: usize, d: u64, e: u64, f: u64) -> u64 {
            assert_eq!((b, c, d, e, f), (-2, 3, u64::MAX, 0x7FF0_0000_0000_0001, 6));
            a
        }
        let p = Pretend::new();
        // SAFETY: each takes just these.
        unsafe {
            let with = [0xFFFF_FF01, game::f(-0.5), 20, game::f(1.25), 300, game::f(3.0)];
            assert_eq!(call_with(&[p.lock()], "test: six", six as *const () as usize, with), Some(321));
            let with = [u64::MAX, -2i64 as u64, 3, u64::MAX, 0x7FF0_0000_0000_0001, 6];
            assert_eq!(call_with(&[], "test: whole", whole as *const () as usize, with), Some(u64::MAX));
        }
    }

    #[test]
    fn the_lock_is_given_back_whatever_happens() {
        for before in 0..3 {
            let p = Pretend::at(before);
            let l = p.lock();
            let once = |panics: bool, more: u32| {
                let _held = l.hold().unwrap();
                assert_eq!(l.depth(), before as i32 + 1);
                (0..more).for_each(|_| take(&p.0));
                assert!(!panics, "on purpose");
            };
            once(false, 0);
            assert_eq!(l.depth(), before as i32);
            once(false, 2);
            assert_eq!(l.depth(), before as i32);
            assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| once(true, 0))).is_err());
            assert_eq!(l.depth(), before as i32);
        }
        assert!(scripts_lock().is_none() && locked(|| ()).is_none(), "outside the game there is none");
    }

    extern "win64" fn fails_in_both(first: &[AtomicU32; 5], second: &[AtomicU32; 5], more: u32) -> u64 {
        (0..more).for_each(|_| take(first));
        (0..more).for_each(|_| take(second));
        // SAFETY: on purpose, caught by who called.
        unsafe { std::ptr::null::<u64>().read_volatile() }
    }

    #[test]
    fn a_function_that_fails_leaves_both_locks_as_they_were_and_the_second_goes_first() {
        static ORDER: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
        extern "win64" fn noted(l: &[AtomicU32; 5]) {
            ORDER.lock().unwrap().push(l.as_ptr() as usize);
            give_back(l);
        }
        const NAMES: [[&str; 3]; 3] = [["test: 00", "test: 01", "test: 02"], ["test: 10", "test: 11", "test: 12"], ["test: 20", "test: 21", "test: 22"]];
        for before in 0..3u32 {
            for more in 0..3u32 {
                let (scripts, tasks) = (Pretend::at(before), Pretend::at(0));
                let two = [&scripts, &tasks].map(|p| Lock { give_back: noted as *const () as usize, ..p.lock() });
                let (s, t) = (two[0].at, two[1].at);
                // SAFETY: made for these three.
                let r = unsafe { call_with(&two, NAMES[before as usize][more as usize], fails_in_both as *const () as usize, [s as u64, t as u64, more.into()]) };
                assert!(r.is_none() && game::is_broken(NAMES[before as usize][more as usize]));
                assert_eq!((depths(&two), tasks.is()), ([before as i32, 0], (u32::MAX, 0)), "{before} {more}");
                let went = std::mem::take(&mut *ORDER.lock().unwrap());
                let want: Vec<usize> = [(t, more), (s, more)].into_iter().flat_map(|(l, n)| (0..n).map(move |_| l)).collect();
                assert_eq!(went, want, "{before} {more}");
            }
        }
        assert!(locks().is_empty(), "outside the game");
    }

    #[test]
    #[ignore]
    fn what_it_costs() {
        extern "win64" fn look(a: u64) -> u64 {
            std::hint::black_box(a)
        }
        let p = Pretend::new();
        let p2 = Pretend::new();
        let two = [p.lock(), p2.lock()];
        let time = |what: &str, f: &dyn Fn(u64) -> u64| {
            let t = std::time::Instant::now();
            let sum = (0..5_000_000u64).fold(0u64, |s, i| s.wrapping_add(f(i)));
            println!("{what}: {:.1} ns ({sum})", t.elapsed().as_nanos() as f64 / 5e6);
        };
        let plain: extern "win64" fn(u64) -> u64 = std::hint::black_box(look);
        time("plain", &|i| plain(i));
        // SAFETY: takes one number.
        let safe = |i: u64| unsafe { call_with(&two, "test: cost", look as *const () as usize, [i]) }.unwrap();
        time("through here", &safe);
        for n in ["test: a", "test: b", "test: c"] {
            game::broke(n, "for the test");
        }
        time("after three others broke", &safe);
        let word = 5u32;
        time("one checked read, to compare", &|_| world::read::<1>(&raw const word as usize).map_or(0, |v| v[0].into()));
    }
}
