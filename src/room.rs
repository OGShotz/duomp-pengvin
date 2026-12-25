//! ScriptHook VI puts its piece of script that makes a car on a free page within 4 GB after the game's scripts, or at
//! their unused end when there is none. It keeps the first in mind, but not that there was none: then it asks the
//! system about all of those 4 GB for every car, 30 to 70 ms in which the game stands still (measured live on
//! 2026-12-25: 450 cars in 200 s). Once that led to nothing twice, its first question gets no answer. It takes the
//! end of the scripts at once then, and looks at all else as before.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

/// Where it asks, in the one version of it that comes with this mod, and what stands there.
const ASKS: usize = 0x1_19FC;
const ASKS_IS: [u8; 18] = [0xFF, 0x15, 0x16, 0xA7, 0x09, 0, 0x48, 0x85, 0xC0, 0x74, 0x4A, 0x81, 0x7D, 0x07, 0, 0, 1, 0];
/// Where it keeps the way to the system's `VirtualQuery`.
const SYSTEMS: usize = 0xA_C118;

static REAL: AtomicUsize = AtomicUsize::new(0);
static FROM: AtomicUsize = AtomicUsize::new(0);
static ASKED: AtomicU32 = AtomicU32::new(0);
static NO_ANSWER: AtomicU32 = AtomicU32::new(0);

/// `VirtualQuery`, except for that one question.
#[unsafe(naked)]
unsafe extern "system" fn query(_at: *const c_void, _to: *mut c_void, _len: usize) -> usize {
    std::arch::naked_asm!(
        "mov rax, [rip + {from}]",
        "cmp [rsp], rax",
        "jne 2f",
        "lock inc dword ptr [rip + {asked}]",
        "cmp dword ptr [rip + {no_answer}], 0",
        "jne 3f",
        "2:",
        "jmp qword ptr [rip + {real}]",
        "3:",
        "xor eax, eax",
        "ret",
        from = sym FROM,
        asked = sym ASKED,
        no_answer = sym NO_ANSWER,
        real = sym REAL,
    )
}

fn put_in(base: usize) -> Result<(), &'static str> {
    if !crate::patch::holds(base + ASKS, &ASKS_IS) {
        return Err("another version of the script hook");
    }
    let (place, mut old) = ((base + SYSTEMS) as *const AtomicUsize, 0);
    // SAFETY: the file is the one looked at, so this is its list of the system's functions, which stays for as long
    // as the game runs. It is changed in one piece, and both functions take and give the same.
    unsafe {
        REAL.store((*place).load(Relaxed), Relaxed);
        FROM.store(base + ASKS + 6, Relaxed);
        if VirtualProtect(place.cast(), 8, PAGE_READWRITE, &mut old) == 0 {
            return Err("the list can't be changed");
        }
        (*place).store(query as *const () as usize, Relaxed);
        VirtualProtect(place.cast(), 8, old, &mut old);
    }
    Ok(())
}

/// Before a car is asked for from the function `hook` of the script hook.
pub fn before(hook: usize) -> u32 {
    static IN: std::sync::Once = std::sync::Once::new();
    IN.call_once(|| {
        let mut module = std::ptr::null_mut();
        // SAFETY: an address inside the hook; it only says which file that is.
        let found = unsafe { GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, hook as *const u16, &mut module) };
        let done = if found == 0 { Err("the script hook isn't found") } else { put_in(module as usize) };
        if let Err(why) = done {
            crate::game::log(&format!("cars: each is made with a long search ({why})"));
        }
    });
    ASKED.load(Relaxed)
}

/// After it: whether it is being made, and what [`before`] said.
pub fn after(before: u32, made: bool) {
    static IN_VAIN: AtomicU32 = AtomicU32::new(0);
    let asked = ASKED.load(Relaxed).wrapping_sub(before);
    match next(asked != 0, made, NO_ANSWER.load(Relaxed) != 0, IN_VAIN.load(Relaxed)) {
        Next::Search(n) => {
            NO_ANSWER.store(0, Relaxed);
            IN_VAIN.store(n, Relaxed);
        }
        Next::Leave if NO_ANSWER.swap(1, Relaxed) == 0 => {
            crate::game::log(&format!("cars: no free page near the scripts, found out with {asked} questions; from now on it isn't searched for"));
        }
        Next::Leave => {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    /// It is searched for, after so many times in vain.
    Search(u32),
    Leave,
}

fn next(asked: bool, made: bool, left_out: bool, in_vain: u32) -> Next {
    match (asked, made) {
        // Without the search there is no other way: maybe the scripts were loaded anew.
        (_, false) => Next::Search(0),
        _ if left_out => Next::Leave,
        // A page it found is kept in mind, so a second search says that there was none.
        (true, true) if in_vain >= 1 => Next::Leave,
        (true, true) => Next::Search(in_vain + 1),
        (false, true) => Next::Search(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_READONLY, VirtualAlloc, VirtualQuery};

    #[test]
    fn the_search_is_left_out_once_it_led_to_nothing_twice() {
        use Next::*;
        // A page was found and is kept in mind; the scripts are loaded anew later.
        assert_eq!([next(true, true, false, 0), next(false, true, false, 1), next(false, true, false, 0), next(true, true, false, 0)], [Search(1), Search(0), Search(0), Search(1)]);
        // There is none.
        assert_eq!([next(true, true, false, 0), next(true, true, false, 1), next(true, true, true, 1)], [Search(1), Leave, Leave]);
        // It can't do without: it searches again.
        assert_eq!([next(true, false, true, 1), next(true, false, false, 1), next(false, false, false, 0)], [Search(0); 3]);
    }

    #[test]
    fn only_the_one_question_gets_no_answer() {
        // A file with the hook's own bytes where they stand, in a function that asks and gives the answer back.
        let size = (SYSTEMS + 8).next_multiple_of(4096);
        // SAFETY: fresh pages of our own, kept; what runs in them is written right here.
        unsafe {
            let base = VirtualAlloc(std::ptr::null(), size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            assert_ne!(base, 0);
            assert_eq!(put_in(base), Err("another version of the script hook"));
            let put = |at: usize, code: &[u8]| std::ptr::copy_nonoverlapping(code.as_ptr(), (base + at) as *mut u8, code.len());
            let (begin, end) = ([0x55, 0x48, 0x89, 0xD5, 0x48, 0x83, 0xEC, 0x20], [0x48, 0x83, 0xC4, 0x20, 0x5D, 0xC3]); // push rbp; mov rbp, rdx; sub rsp, 20h
            put(ASKS - begin.len(), &begin);
            put(ASKS, &ASKS_IS);
            put(ASKS + ASKS_IS.len(), &end);
            put(ASKS + 11 + 0x4A, &end);
            // The same from another place of the file.
            const OTHER: usize = 0x2_0000;
            put(OTHER, &begin);
            put(OTHER + begin.len(), &[0xFF, 0x15]);
            put(OTHER + begin.len() + 2, &((SYSTEMS - (OTHER + begin.len() + 6)) as i32).to_le_bytes());
            put(OTHER + begin.len() + 6, &end);
            put(SYSTEMS, &(VirtualQuery as *const () as usize).to_le_bytes());
            let mut old = 0;
            assert!(VirtualProtect(base as _, SYSTEMS & !4095, PAGE_EXECUTE_READ, &mut old) != 0 && VirtualProtect((base + (SYSTEMS & !4095)) as _, 4096, PAGE_READONLY, &mut old) != 0);
            type Ask = unsafe extern "system" fn(*const c_void, *mut MEMORY_BASIC_INFORMATION, usize) -> usize;
            let [search, other] = [ASKS - begin.len(), OTHER].map(|at| std::mem::transmute::<usize, Ask>(base + at));
            let ask = |f: Ask| {
                let mut is: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                let n = f(base as _, &mut is, size_of::<MEMORY_BASIC_INFORMATION>());
                (n, is.AllocationBase as usize)
            };
            let real = (size_of::<MEMORY_BASIC_INFORMATION>(), base);
            assert_eq!([ask(search), ask(other)], [real; 2]);
            put_in(base).unwrap();
            let was = ASKED.load(Relaxed);
            assert_eq!([ask(search), ask(other)], [real; 2]);
            assert_eq!(ASKED.load(Relaxed) - was, 1, "only the search is counted");
            NO_ANSWER.store(1, Relaxed);
            assert_eq!([ask(search), ask(other)], [(0, 0), real]);
            NO_ANSWER.store(0, Relaxed);
            assert_eq!(ask(search), real);
            let mut is: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            VirtualQuery((base + SYSTEMS) as _, &mut is, size_of::<MEMORY_BASIC_INFORMATION>());
            assert_eq!(is.Protect, PAGE_READONLY, "as it was before");
        }
    }
}
