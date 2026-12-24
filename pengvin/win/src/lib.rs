//! The few Windows functions Duomp uses, done with Linux's own, under the names and places `windows-sys` has
//! them. Pengvin's own functions take over where [`Host`] is given.
#![cfg(target_os = "linux")]
#![allow(non_snake_case, non_camel_case_types, clippy::missing_safety_doc, clippy::upper_case_acronyms)]

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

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

fn copy(from: usize, to: &mut [u8]) -> bool {
    if let Some(h) = HOST.get() {
        return (h.read)(from, to);
    }
    let local = libc::iovec { iov_base: to.as_mut_ptr().cast(), iov_len: to.len() };
    let remote = libc::iovec { iov_base: from as *mut _, iov_len: to.len() };
    // SAFETY: our own process; the system checks the address and fails the call.
    unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) == to.len() as isize }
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
                pub unsafe fn ReadProcessMemory(_: HANDLE, from: *const c_void, to: *mut c_void, n: usize, got: *mut usize) -> i32 {
                    // SAFETY: the caller's buffer of this size.
                    let ok = n == 0 || crate::copy(from as usize, unsafe { std::slice::from_raw_parts_mut(to.cast(), n) });
                    if !got.is_null() {
                        // SAFETY: the caller's number.
                        unsafe { *got = if ok { n } else { 0 } };
                    }
                    ok.into()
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
        pub mod Threading {
            use super::super::Foundation::HANDLE;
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
