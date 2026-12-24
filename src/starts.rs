pub const MISSIONS: [u32; 2] = [0x96AC_78CC, 0x4D27_C0B1];

#[cfg(target_os = "linux")]
use crate::linux::c::{starts_block, starts_off, starts_on, starts_seen};
#[cfg(target_env = "msvc")]
unsafe extern "C" {
    fn starts_on(base: usize) -> i32;
    fn starts_off(base: usize) -> i32;
    fn starts_block(hashes: *const u32, n: i32);
    fn starts_seen(from: i32, out: *mut u32, room: i32, got: *mut i32) -> i32;
}

#[derive(Default)]
pub struct Starts {
    on: bool,
    from: i32,
    broken: bool,
}

impl Starts {
    fn base() -> Option<usize> {
        crate::boot::game().filter(|g| g.1 == 0x0B06_D000).map(|g| g.0 as usize)
    }

    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    pub fn set(&mut self, block: &[u32]) -> bool {
        let Some(base) = Self::base().filter(|_| !self.broken) else { return false };
        // SAFETY: the C side checks the game's bytes and the pointer before it swaps it, and catches faults.
        unsafe {
            starts_block(block.as_ptr(), block.len().min(32) as i32);
        }
        if block.is_empty() {
            self.off();
            return false;
        }
        // SAFETY: as above.
        let r = unsafe { starts_on(base) };
        self.broken |= r < 0;
        self.on = r == 1;
        self.on
    }
    #[cfg(not(any(target_env = "msvc", target_os = "linux")))]
    pub fn set(&mut self, _: &[u32]) -> bool {
        false
    }

    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    pub fn off(&mut self) {
        if let Some(base) = Self::base().filter(|_| self.on) {
            // SAFETY: as in `set`.
            unsafe { starts_off(base) };
            self.on = false;
        }
    }
    #[cfg(not(any(target_env = "msvc", target_os = "linux")))]
    pub fn off(&mut self) {}

    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    pub fn seen(&mut self) -> Vec<(u32, bool)> {
        if !self.on {
            return Vec::new();
        }
        let (mut out, mut got) = ([0u32; 256], 0i32);
        // SAFETY: the C side writes at most `room` values and says how many pairs.
        self.from = unsafe { starts_seen(self.from, out.as_mut_ptr(), 256, &mut got) };
        out.chunks(2).take(got as usize).map(|p| (p[0], p[1] != 0)).collect()
    }
    #[cfg(not(any(target_env = "msvc", target_os = "linux")))]
    pub fn seen(&mut self) -> Vec<(u32, bool)> {
        Vec::new()
    }
}
