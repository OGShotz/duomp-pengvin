//! The few Windows functions Duomp uses, done with Linux's own, under the names and places `windows-sys` has
//! them. Pengvin's own functions take over where [`Host`] is given.
#![cfg(target_os = "linux")]
#![allow(non_snake_case, non_camel_case_types, clippy::missing_safety_doc, clippy::upper_case_acronyms)]

use std::sync::OnceLock;
use std::sync::atomic::AtomicU8;

/// What Pengvin does better than the system: it knows which memory the game really has, and the game's own
/// number for a thread.
pub struct Host {
    pub read: fn(usize, &mut [u8]) -> bool,
    pub thread: fn() -> u32,
    pub key_down: fn(u8) -> bool,
}
pub static HOST: OnceLock<Host> = OnceLock::new();
/// Shift, control and alt as they were with the last key: bits 1, 0 and 2, as Pengvin tells them.
pub static MODIFIERS: AtomicU8 = AtomicU8::new(0);
pub static CAPITALS: AtomicU8 = AtomicU8::new(0);

/// A checked copy of this process's own memory.
pub fn copy(from: usize, to: &mut [u8]) -> bool {
    if let Some(h) = HOST.get() {
        return (h.read)(from, to);
    }
    let local = libc::iovec { iov_base: to.as_mut_ptr().cast(), iov_len: to.len() };
    let remote = libc::iovec { iov_base: from as *mut _, iov_len: to.len() };
    // SAFETY: our own process; the system checks the address and fails the call.
    unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) == to.len() as isize }
}

/// The process's memory as the system lists it.
mod pieces {
    use std::cell::RefCell;
    use std::fs::File;
    use std::os::unix::fs::FileExt;
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use crate::Win32::System::ProcessStatus::PSAPI_WORKING_SET_EX_BLOCK;

    #[derive(Clone, Copy)]
    pub struct Piece {
        pub from: usize,
        pub to: usize,
        pub there: bool,
        pub readable: bool,
        pub writable: bool,
        /// Memory and nothing else: no file, no device.
        pub own: bool,
    }

    fn line(l: &str) -> Option<Piece> {
        let mut words = l.split_ascii_whitespace();
        let (from, to) = words.next()?.split_once('-')?;
        let may = words.next()?.as_bytes();
        let name = words.nth(3).unwrap_or("");
        Some(Piece {
            from: usize::from_str_radix(from, 16).ok()?, to: usize::from_str_radix(to, 16).ok()?, there: true, readable: may[0] == b'r', writable: may[..2] == *b"rw",
            own: name.is_empty() || name == "[heap]" || name.starts_with("[anon") || name.starts_with("/memfd:"),
        })
    }

    const FOR: Duration = Duration::from_millis(500);
    thread_local!(static LIST: RefCell<Option<(Instant, Vec<Piece>)>> = const { RefCell::new(None) });

    pub fn at(at: usize) -> Option<Piece> {
        LIST.with_borrow_mut(|list| {
            if list.as_ref().is_none_or(|l| l.0.elapsed() > FOR) {
                let all = std::fs::read_to_string("/proc/self/maps").ok()?.lines().filter_map(line).collect();
                *list = Some((Instant::now(), all));
            }
            let all = &list.as_ref()?.1;
            let i = all.partition_point(|p| p.to <= at);
            let next = *all.get(i)?;
            if next.from <= at {
                return Some(next);
            }
            let from = if i == 0 { 0 } else { all[i - 1].to };
            Some(Piece { from, to: next.from, there: false, readable: false, writable: false, own: false })
        })
    }

    /// For pages that follow each other.
    pub fn present<'a>(list: impl Iterator<Item = (usize, &'a mut PSAPI_WORKING_SET_EX_BLOCK)>) -> bool {
        static MAP: OnceLock<Option<File>> = OnceLock::new();
        let map = MAP.get_or_init(|| File::open("/proc/self/pagemap").ok()).as_ref();
        let mut list: Vec<_> = list.collect();
        let Some(first) = list.first().map(|l| l.0 >> 12) else { return true };
        let mut said = vec![0u8; list.len() * 8];
        let known = map.is_some_and(|m| m.read_exact_at(&mut said, first as u64 * 8).is_ok());
        for (i, (at, to)) in list.iter_mut().enumerate() {
            debug_assert_eq!(*at >> 12, first + i);
            // The highest bit: in memory. Where the system doesn't say, it is looked at: every read is checked.
            to.Flags = usize::from(!known || said[i * 8 + 7] & 0x80 != 0);
        }
        true
    }
}

pub mod Win32 {
    pub mod Foundation {
        pub type HANDLE = *mut core::ffi::c_void;
        pub type HMODULE = *mut core::ffi::c_void;
    }
    pub mod System {
        pub mod Diagnostics {
            pub mod Debug {
                use super::super::super::Foundation::HANDLE;
                use core::ffi::c_void;
                pub static READ_HOOK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                #[track_caller]
                pub unsafe fn ReadProcessMemory(_: HANDLE, from: *const c_void, to: *mut c_void, n: usize, got: *mut usize) -> i32 {
                    let h = READ_HOOK.load(std::sync::atomic::Ordering::Relaxed);
                    if h != 0 {
                        let f: fn(usize, &'static std::panic::Location<'static>) = unsafe { std::mem::transmute(h) };
                        f(n, std::panic::Location::caller());
                    }
                    // SAFETY: the caller's buffer of this size.
                    let ok = n == 0 || crate::copy(from as usize, unsafe { std::slice::from_raw_parts_mut(to.cast(), n) });
                    if !got.is_null() {
                        // SAFETY: the caller's number.
                        unsafe { *got = if ok { n } else { 0 } };
                    }
                    ok.into()
                }
                /// The system checks the place and fails the call when it is gone or may not be written.
                pub unsafe fn WriteProcessMemory(_: HANDLE, at: *const c_void, from: *const c_void, n: usize, put: *mut usize) -> i32 {
                    let local = libc::iovec { iov_base: from.cast_mut(), iov_len: n };
                    let remote = libc::iovec { iov_base: at.cast_mut(), iov_len: n };
                    // SAFETY: our own process, and the caller's bytes.
                    let did = unsafe { libc::process_vm_writev(libc::getpid(), &local, 1, &remote, 1, 0) };
                    if !put.is_null() {
                        // SAFETY: the caller's number.
                        unsafe { *put = did.max(0) as usize };
                    }
                    (did == n as isize).into()
                }
                /// Nothing to do: this kind of processor sees changed code by itself.
                pub unsafe fn FlushInstructionCache(_: HANDLE, _: *const c_void, _: usize) -> i32 {
                    1
                }
            }
        }
        pub mod Memory {
            use core::ffi::c_void;
            pub const MEM_COMMIT: u32 = 0x1000;
            pub const MEM_RESERVE: u32 = 0x2000;
            pub const MEM_FREE: u32 = 0x10000;
            pub const MEM_PRIVATE: u32 = 0x20000;
            pub const MEM_MAPPED: u32 = 0x40000;
            pub const PAGE_NOACCESS: u32 = 1;
            pub const PAGE_READONLY: u32 = 2;
            pub const PAGE_READWRITE: u32 = 4;
            pub const PAGE_EXECUTE_READ: u32 = 0x20;
            pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
            fn allowed(kind: u32) -> i32 {
                match kind {
                    PAGE_READONLY => libc::PROT_READ,
                    PAGE_READWRITE => libc::PROT_READ | libc::PROT_WRITE,
                    PAGE_EXECUTE_READ => libc::PROT_READ | libc::PROT_EXEC,
                    PAGE_EXECUTE_READWRITE => libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
                    _ => libc::PROT_NONE,
                }
            }
            #[repr(C)]
            #[derive(Clone, Copy)]
            pub struct MEMORY_BASIC_INFORMATION {
                pub BaseAddress: *mut c_void,
                pub AllocationBase: *mut c_void,
                pub AllocationProtect: u32,
                pub PartitionId: u16,
                pub RegionSize: usize,
                pub State: u32,
                pub Protect: u32,
                pub Type: u32,
            }
            /// The piece of memory an address is in, as the system lists them now, or was a moment ago: whoever goes
            /// through all of them asks thousands of times. What is read there has to be checked in any case.
            pub unsafe fn VirtualQuery(at: *const c_void, out: *mut MEMORY_BASIC_INFORMATION, _: usize) -> usize {
                let Some(p) = crate::pieces::at(at as usize) else { return 0 };
                let (state, kind) = match (p.there, p.own) {
                    (false, _) => (MEM_FREE, 0),
                    (true, true) => (MEM_COMMIT, MEM_PRIVATE),
                    (true, false) => (MEM_COMMIT, MEM_MAPPED),
                };
                let may = if p.writable { PAGE_READWRITE } else if p.readable { PAGE_READONLY } else { PAGE_NOACCESS };
                // SAFETY: the caller's room for one.
                unsafe {
                    out.write(MEMORY_BASIC_INFORMATION {
                        BaseAddress: p.from as _, AllocationBase: p.from as _, AllocationProtect: may, PartitionId: 0, RegionSize: p.to - p.from, State: state, Protect: may, Type: kind,
                    });
                }
                size_of::<MEMORY_BASIC_INFORMATION>()
            }
            /// New memory anywhere: that is all Duomp asks for. Only set aside, it can't be touched.
            pub unsafe fn VirtualAlloc(_: *const c_void, n: usize, how: u32, kind: u32) -> *mut c_void {
                let may = if how & MEM_COMMIT != 0 { allowed(kind) } else { libc::PROT_NONE };
                // SAFETY: new memory of nobody's.
                let at = unsafe { libc::mmap(std::ptr::null_mut(), n, may, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0) };
                if at == libc::MAP_FAILED { std::ptr::null_mut() } else { at }
            }
            pub unsafe fn VirtualProtect(at: *const c_void, n: usize, kind: u32, was: *mut u32) -> i32 {
                let first = at as usize & !0xFFF;
                let all = (at as usize + n).next_multiple_of(0x1000) - first;
                // SAFETY: by the caller, for the pages it names.
                unsafe {
                    if !was.is_null() {
                        *was = PAGE_READWRITE;
                    }
                    (libc::mprotect(first as *mut _, all, allowed(kind)) == 0).into()
                }
            }
        }
        pub mod ProcessStatus {
            use super::super::Foundation::HANDLE;
            use core::ffi::c_void;
            #[repr(C)]
            #[derive(Clone, Copy)]
            pub union PSAPI_WORKING_SET_EX_BLOCK {
                pub Flags: usize,
            }
            #[repr(C)]
            #[derive(Clone, Copy)]
            pub struct PSAPI_WORKING_SET_EX_INFORMATION {
                pub VirtualAddress: *mut c_void,
                pub VirtualAttributes: PSAPI_WORKING_SET_EX_BLOCK,
            }
            /// Only the lowest bit is told: whether the page is there, and not on the disk or never touched.
            pub unsafe fn K32QueryWorkingSetEx(_: HANDLE, list: *mut c_void, bytes: u32) -> i32 {
                let n = bytes as usize / size_of::<PSAPI_WORKING_SET_EX_INFORMATION>();
                // SAFETY: the caller's list of this size.
                let list = unsafe { std::slice::from_raw_parts_mut(list.cast::<PSAPI_WORKING_SET_EX_INFORMATION>(), n) };
                crate::pieces::present(list.iter_mut().map(|one| (one.VirtualAddress as usize, &mut one.VirtualAttributes))).into()
            }
        }
        pub mod Threading {
            use super::super::Foundation::HANDLE;
            pub const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
            pub unsafe fn GetCurrentThread() -> HANDLE {
                -2isize as HANDLE
            }
            /// Only for the thread that asks, and only down.
            pub unsafe fn SetThreadPriority(_: HANDLE, to: i32) -> i32 {
                // SAFETY: plain calls.
                unsafe { (to < 0 && libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 10) == 0).into() }
            }
            pub unsafe fn GetCurrentProcess() -> HANDLE {
                -1isize as HANDLE
            }
            pub unsafe fn GetCurrentThreadId() -> u32 {
                // SAFETY: a plain question.
                crate::HOST.get().map_or_else(|| unsafe { libc::gettid() } as u32, |h| (h.thread)())
            }
            /// The game's code is given this one to call, so it is called as the game calls.
            pub unsafe extern "win64" fn Sleep(ms: u32) {
                // SAFETY: plain calls.
                unsafe {
                    if ms == 0 {
                        libc::sched_yield();
                    } else {
                        libc::usleep(ms.saturating_mul(1000));
                    }
                }
            }
        }
    }
    pub mod UI {
        pub mod Input {
            pub mod KeyboardAndMouse {
                use std::sync::atomic::Ordering::Relaxed;
                pub type HKL = *mut core::ffi::c_void;
                pub const MAPVK_VK_TO_VSC_EX: u32 = 4;
                pub unsafe fn GetAsyncKeyState(vk: i32) -> i16 {
                    let down = u8::try_from(vk).is_ok_and(|vk| crate::HOST.get().is_some_and(|h| (h.key_down)(vk)));
                    if down { i16::MIN } else { 0 }
                }
                pub unsafe fn GetKeyboardLayout(_: u32) -> HKL {
                    std::ptr::null_mut()
                }
                pub unsafe fn MapVirtualKeyExW(vk: u32, _: u32, _: HKL) -> u32 {
                    vk
                }
                pub unsafe fn GetKeyboardState(keys: *mut u8) -> i32 {
                    let m = crate::MODIFIERS.load(Relaxed);
                    // SAFETY: the caller's 256 bytes.
                    let keys = unsafe { std::slice::from_raw_parts_mut(keys, 256) };
                    for (bit, vk) in [(0, 0x11), (1, 0x10), (2, 0x12)] {
                        keys[vk] = if m >> bit & 1 != 0 { 0x80 } else { 0 };
                    }
                    keys[0x14] = crate::CAPITALS.load(Relaxed);
                    1
                }
                /// The letters of a US keyboard: Pengvin tells keys, and what a player's own layout makes of
                /// them only while it has the keyboard to itself.
                pub unsafe fn ToUnicodeEx(vk: u32, _: u32, keys: *const u8, out: *mut u16, _: i32, _: u32, _: HKL) -> i32 {
                    // SAFETY: the caller's 256 bytes.
                    let keys = unsafe { std::slice::from_raw_parts(keys, 256) };
                    let held = |vk: usize| keys[vk] & 0x80 != 0;
                    // Control with a letter is a sign of its own, as Ctrl+V for what is on the clipboard.
                    if held(0x11) && !held(0x12) && (0x41..=0x5A).contains(&vk) {
                        // SAFETY: the caller's buffer has room for one.
                        unsafe { *out = (vk - 0x40) as u16 };
                        return 1;
                    }
                    if held(0x11) || held(0x12) {
                        return 0;
                    }
                    let Some(c) = super::super::super::super::letter(vk, held(0x10), keys[0x14] & 1 != 0) else { return 0 };
                    // SAFETY: the caller's buffer has room for one.
                    unsafe { *out = c as u16 };
                    1
                }
            }
        }
    }
}

fn letter(vk: u32, shift: bool, capitals: bool) -> Option<char> {
    let vk = u8::try_from(vk).ok()?;
    let one_of = |plain: char, with: char| Some(if shift { with } else { plain });
    match vk {
        0x08 | 0x09 | 0x0D | 0x1B => Some(vk as char),
        0x20 => Some(' '),
        0x30..=0x39 if shift => Some(b")!@#$%^&*("[usize::from(vk - 0x30)] as char),
        0x30..=0x39 => Some(vk as char),
        0x41..=0x5A => Some(if shift != capitals { vk as char } else { vk.to_ascii_lowercase() as char }),
        0x60..=0x69 => Some((vk - 0x60 + b'0') as char),
        0x6A => Some('*'),
        0x6B => Some('+'),
        0x6D => Some('-'),
        0x6E => Some('.'),
        0x6F => Some('/'),
        0xBA => one_of(';', ':'),
        0xBB => one_of('=', '+'),
        0xBC => one_of(',', '<'),
        0xBD => one_of('-', '_'),
        0xBE => one_of('.', '>'),
        0xBF => one_of('/', '?'),
        0xC0 => one_of('`', '~'),
        0xDB => one_of('[', '{'),
        0xDC => one_of('\\', '|'),
        0xDD => one_of(']', '}'),
        0xDE => one_of('\'', '"'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn memory_is_listed_as_it_is() {
        use super::Win32::System::{Memory::*, ProcessStatus::*, Threading::GetCurrentProcess};
        let page = 0x1000usize;
        // SAFETY: our own memory and questions about it.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), 8 * page, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            (at as *mut u8).add(3 * page).write_volatile(1);
            let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            assert_ne!(VirtualQuery((at + page) as _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()), 0);
            assert!(m.BaseAddress as usize <= at && m.BaseAddress as usize + m.RegionSize >= at + 8 * page);
            assert_eq!((m.State, m.Protect, m.Type), (MEM_COMMIT, PAGE_READWRITE, MEM_PRIVATE));
            let mut list: [PSAPI_WORKING_SET_EX_INFORMATION; 8] = std::mem::zeroed();
            list.iter_mut().enumerate().for_each(|(i, l)| l.VirtualAddress = (at + i * page) as _);
            assert_eq!(K32QueryWorkingSetEx(GetCurrentProcess(), list.as_mut_ptr().cast(), size_of_val(&list) as u32), 1);
            assert_eq!(list.map(|l| l.VirtualAttributes.Flags & 1), [0, 0, 0, 1, 0, 0, 0, 0]);
            assert_ne!(VirtualQuery(8 as _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()), 0);
            assert_eq!(m.State, MEM_FREE);
        }
    }

    use super::Win32::System::{Diagnostics::Debug::*, Memory::*, Threading::*};
    use super::*;

    #[test]
    fn a_checked_read_copies_what_is_there_and_fails_for_the_rest() {
        let (there, mut here, mut got) = ([1u32, 2, 3], [0u32; 3], 0);
        // SAFETY: our own memory, and addresses that aren't.
        unsafe {
            assert_eq!(ReadProcessMemory(GetCurrentProcess(), there.as_ptr().cast(), here.as_mut_ptr().cast(), 12, &mut got), 1);
            assert_eq!((here, got), (there, 12));
            assert_eq!(ReadProcessMemory(GetCurrentProcess(), 16 as _, here.as_mut_ptr().cast(), 12, &mut got), 0);
            let shut = VirtualAlloc(std::ptr::null(), 0x1000, MEM_RESERVE, PAGE_READWRITE);
            assert!(!shut.is_null());
            assert_eq!(ReadProcessMemory(GetCurrentProcess(), shut, here.as_mut_ptr().cast(), 12, &mut got), 0);
        }
        assert_eq!(got, 0);
    }

    #[test]
    fn code_can_be_made_and_run() {
        let code = [0xB8u8, 7, 0, 0, 0, 0xC3];
        // SAFETY: new memory of our own, and the code just written there.
        unsafe {
            let (at, mut was) = (VirtualAlloc(std::ptr::null(), 0x2000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE), 0);
            std::ptr::copy_nonoverlapping(code.as_ptr(), at.cast(), code.len());
            assert_eq!(VirtualProtect(at, 0x1000, PAGE_EXECUTE_READ, &mut was), 1);
            assert_eq!(std::mem::transmute::<_, extern "win64" fn() -> u32>(at)(), 7);
        }
    }

    #[test]
    fn keys_give_their_letters() {
        assert_eq!((letter(0x41, false, false), letter(0x41, true, false), letter(0x41, true, true)), (Some('a'), Some('A'), Some('a')));
        assert_eq!((letter(0x31, true, false), letter(0xBF, true, false), letter(0x75, false, false)), (Some('!'), Some('?'), None));
    }
}
