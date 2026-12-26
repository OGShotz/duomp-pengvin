//! The C files, each call inside [`super::guarded`]: when it fails, the answer their `__except` has on Windows.
use super::guarded;
use crate::game::{ClothingCommands, Entity};

mod plain {
    use super::{ClothingCommands, Entity};
    unsafe extern "C" {
        pub fn exact_check(base: usize) -> i32;
        pub fn exact_place(base: usize, who: &Entity, x: f32, y: f32, z: f32, warp: i32) -> i32;
        pub fn paint_check(base: usize) -> i32;
        pub fn paint_read(base: usize, who: &Entity, pairs: *mut u32, capacity: u32) -> i32;
        pub fn paint_options(base: usize, who: &Entity, place: u32, items: *mut u32, capacity: u32) -> i32;
        pub fn paint_busy(base: usize, who: &Entity) -> i32;
        pub fn paint_parts(base: usize, who: &Entity) -> usize;
        pub fn paint_kit(base: usize, who: &Entity, kit_and_preset: *mut u32) -> i32;
        pub fn paint_change(base: usize, who: &Entity, commands: &ClothingCommands, item: u32, remove: i32) -> i32;
        pub fn starts_on(base: usize) -> i32;
        pub fn starts_off(base: usize) -> i32;
        pub fn starts_block(hashes: *const u32, n: i32);
        pub fn starts_seen(from: i32, out: *mut u32, room: i32, got: *mut i32) -> i32;
        pub fn wardrobe_check(base: usize) -> i32;
        pub fn wardrobe_read(base: usize, who: &Entity, items: *mut u64, capacity: u32) -> i32;
        pub fn wardrobe_change(base: usize, who: &Entity, commands: &ClothingCommands, item: u32, pack: u32, donor: u64, remove: i32, request: i32, extras: i32) -> i32;
    }
}

macro_rules! kept {
    ($($name:ident($($a:ident: $t:ty),*) or $else:expr;)*) => {$(
        /// # Safety
        /// As for the C function of this name.
        pub unsafe fn $name($($a: $t),*) -> i32 {
            // SAFETY: by the caller.
            guarded(|| unsafe { plain::$name($($a),*) }).unwrap_or($else)
        }
    )*};
}
kept! {
    exact_check(base: usize) or 0;
    exact_place(base: usize, who: &Entity, x: f32, y: f32, z: f32, warp: i32) or -1;
    paint_check(base: usize) or 0;
    paint_read(base: usize, who: &Entity, pairs: *mut u32, capacity: u32) or -1;
    paint_options(base: usize, who: &Entity, place: u32, items: *mut u32, capacity: u32) or -1;
    paint_busy(base: usize, who: &Entity) or -1;
    paint_kit(base: usize, who: &Entity, kit_and_preset: *mut u32) or -1;
    paint_change(base: usize, who: &Entity, commands: &ClothingCommands, item: u32, remove: i32) or -1;
    starts_on(base: usize) or -1;
    starts_off(base: usize) or -1;
    wardrobe_check(base: usize) or 0;
    wardrobe_read(base: usize, who: &Entity, items: *mut u64, capacity: u32) or -1;
    wardrobe_change(base: usize, who: &Entity, commands: &ClothingCommands, item: u32, pack: u32, donor: u64, remove: i32, request: i32, extras: i32) or -1;
}
pub use plain::{starts_block, starts_seen};
/// # Safety
/// As for the C function of this name.
pub unsafe fn paint_parts(base: usize, who: &Entity) -> usize {
    // SAFETY: by the caller.
    guarded(|| unsafe { plain::paint_parts(base, who) }).unwrap_or(0)
}

/// The three of safely.c, which calls the game's code by its address.
pub mod safely {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    static PLACE: AtomicU32 = AtomicU32::new(0);
    pub unsafe fn safely_place(at: u32) {
        PLACE.store(at, Relaxed);
    }

    /// What Windows calls the same kind of failure.
    fn code(signal: u32) -> u32 {
        match signal as i32 {
            libc::SIGILL => 0xC000_001D,
            libc::SIGFPE => 0xC000_0094,
            libc::SIGBUS => 0xC000_0006,
            libc::SIGTRAP => 0x8000_0003,
            _ => 0xC000_0005,
        }
    }

    pub unsafe fn safely_call(f: usize, with: *const u64, out: *mut crate::safely::Out) -> i32 {
        // SAFETY: by the caller: six numbers, and room for the answer.
        unsafe {
            match super::super::call_game(f, &*with.cast::<[u64; 6]>()) {
                Ok(r) => {
                    (*out).result = r;
                    1
                }
                Err(signal) => {
                    (*out).code = code(signal);
                    0
                }
            }
        }
    }

    pub unsafe fn safely_depth(lock: usize, me: usize) -> i32 {
        let at = match me {
            0 => match super::super::thread_block() {
                0 => return 0,
                b => b + 0x1454,
            },
            me => me,
        };
        let (Some([who]), Some(l)) = (crate::world::read::<1>(at), crate::world::read::<5>(lock)) else { return 0 };
        if who != u32::MAX && l[1] == who { l[4] as i32 } else { 0 }
    }

    pub unsafe fn safely_give_back(lock: usize, me: usize, give: usize, to: i32) -> i32 {
        for n in 0..100 {
            // SAFETY: by the caller, as is all of this.
            let deep = unsafe { safely_depth(lock, me) };
            if deep <= to {
                return n;
            }
            // SAFETY: the game's own function for this lock, which the thread was just seen to hold.
            if unsafe { super::super::call_game(give, &[lock as u64, 0, 0, 0, 0, 0]) }.is_err() || unsafe { safely_depth(lock, me) } != deep - 1 {
                return -1;
            }
        }
        -1
    }
}
