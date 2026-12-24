//! What Duomp draws, for another mod to put on the screen: `draw_with=vise` in online.ini. For whoever has mods that
//! take the picture before ScriptHook VI's overlay gets it (seen with DriveHUD and VISE together: the menu opened and
//! was never seen). The list of each frame is kept at a fixed place in memory, and the VISE script duomp_screen.luau
//! reads it from there.
//!
//! At [`PLACES`]: the mark, a version, which of the two lists is whole, and at [`LIST`] and `LIST + EACH` the lists:
//! a number that goes up, how many bytes, and those. A box is 1, x, y, w, h, colour; text is 2, x, y, size, colour,
//! align, length, bytes. Numbers are little-endian, places and sizes are parts of the screen.
use std::ffi::CString;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

const PLACES: [usize; 3] = [0x5D_1000_0000, 0x6D_1000_0000, 0x7D_1000_0000];
const MARK: &[u8; 8] = b"DUOMPDRW";
const VERSION: u32 = 1;
const LIST: usize = 64;
const EACH: usize = 16 << 10;
const WHICH: usize = 12;

static AT: AtomicUsize = AtomicUsize::new(0);

pub fn on() -> bool {
    AT.load(Relaxed) != 0
}

pub fn start() -> bool {
    if on() {
        return true;
    }
    let at = PLACES.iter().find_map(|p| {
        // SAFETY: asks for new memory at a place; none is given where there is something already.
        let at = unsafe { VirtualAlloc(*p as _, LIST + 2 * EACH, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        (at == *p).then_some(at)
    });
    let Some(at) = at else { return false };
    // SAFETY: just made, all zero, and nobody writes there but this.
    unsafe {
        std::ptr::copy_nonoverlapping(VERSION.to_le_bytes().as_ptr(), (at + MARK.len()) as *mut u8, 4);
        std::ptr::copy_nonoverlapping(MARK.as_ptr(), at as *mut u8, MARK.len());
    }
    AT.store(at, Relaxed);
    true
}

/// Puts a box on the list, if it still fits.
pub fn rect(list: &mut Vec<u8>, [x, y, w, h]: [u32; 4], rgba: u32) {
    if list.len() + 21 <= EACH - 8 {
        list.push(1);
        [x, y, w, h, rgba].iter().for_each(|v| list.extend(v.to_le_bytes()));
    }
}
/// Puts text on the list, if it still fits; 255 bytes of it at most.
pub fn text(list: &mut Vec<u8>, s: &CString, [x, y, size]: [u32; 3], rgba: u32, align: u8) {
    let mut s = s.to_str().unwrap_or("");
    while s.len() > 255 {
        s = &s[..s.char_indices().next_back().map_or(0, |c| c.0)];
    }
    if !s.is_empty() && list.len() + 19 + s.len() <= EACH - 8 {
        list.push(2);
        [x, y, size, rgba].iter().for_each(|v| list.extend(v.to_le_bytes()));
        list.extend([align, s.len() as u8]);
        list.extend(s.as_bytes());
    }
}

/// Shows a frame's list. Only ever from the game's script thread.
pub fn show(list: &[u8]) {
    use std::sync::atomic::{AtomicU32, Ordering::Release};
    let at = AT.load(Relaxed);
    if at == 0 || list.len() > EACH - 8 {
        return;
    }
    // SAFETY: inside the memory made in `start`, which stays; the other side only reads it.
    unsafe {
        let which = &*((at + WHICH) as *const AtomicU32);
        let next = 1 - (which.load(Relaxed) & 1);
        let to = at + LIST + next as usize * EACH;
        let n = &*(to as *const AtomicU32);
        n.store(n.load(Relaxed).wrapping_add(1), Release);
        (*((to + 4) as *const AtomicU32)).store(list.len() as u32, Relaxed);
        std::ptr::copy_nonoverlapping(list.as_ptr(), (to + 8) as *mut u8, list.len());
        which.store(next, Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_there_to_read_and_the_one_before_it_stays_whole() {
        assert!(start() && start() && on());
        let at = AT.load(Relaxed);
        // SAFETY: inside the memory just made.
        let read = |from: usize, n: usize| unsafe { std::slice::from_raw_parts((at + from) as *const u8, n) }.to_vec();
        let number = |from: usize| u32::from_le_bytes(read(from, 4).try_into().unwrap());
        assert_eq!((read(0, 8), number(8)), (MARK.to_vec(), VERSION));
        let mut one = Vec::new();
        rect(&mut one, [0.25f32, 0.5, 0.1, 0.2].map(f32::to_bits), 0x1210_18E6);
        text(&mut one, &CString::new("Größe").unwrap(), [0.1f32, 0.2, 0.34].map(f32::to_bits), 0xFFFF_FFFF, 1);
        assert_eq!((one.len(), one[0], one[21], one[21 + 17], one[21 + 18]), (21 + 19 + 7, 1, 2, 1, 7));
        show(&one);
        let first = LIST + number(WHICH) as usize * EACH;
        assert_eq!((number(first + 4) as usize, read(first + 8, one.len())), (one.len(), one.clone()));
        show(&[]);
        let second = LIST + number(WHICH) as usize * EACH;
        assert!(second != first && number(second + 4) == 0 && read(first + 8, one.len()) == one);
        let before = number(first);
        show(&one[..21]);
        assert_eq!((number(first), number(first + 4)), (before + 1, 21));
    }

    #[test]
    fn too_much_is_left_out_whole() {
        let mut list = Vec::new();
        let long = CString::new("ä".repeat(300)).unwrap();
        (0..200).for_each(|_| text(&mut list, &long, [0; 3], 0, 0));
        assert!(list.len() <= EACH - 8 && list.len().is_multiple_of(19 + 254));
        (0..2000).for_each(|_| rect(&mut list, [0; 4], 0));
        assert!(list.len() <= EACH - 8 && list.len() > EACH - 8 - 21);
    }
}
