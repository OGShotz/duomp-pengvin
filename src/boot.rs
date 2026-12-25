use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
    Thread32Next};
use windows_sys::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_PIN, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW, GetProcAddress, LoadLibraryExW};
use windows_sys::Win32::System::ProcessStatus::{EnumProcessModules, GetModuleBaseNameW, GetModuleInformation, MODULEINFO};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetThreadDescription, OpenThread,
    THREAD_QUERY_LIMITED_INFORMATION};

use crate::patch::{NO_MORE, NtGetNextThread};

#[repr(C)]
struct TitleInfo {
    struct_size: u32,
    version: u32,
    image_base: *mut c_void,
    image_size: u64,
    exe_path: *const u16,
}

/// Keeps this file loaded until the game ends.
pub fn stay() {
    let mut module = std::ptr::null_mut();
    // SAFETY: an address in this module; it only counts it as in use for good.
    unsafe { GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN, stay as *const u16, &mut module) };
}

pub fn this_file() -> Option<PathBuf> {
    let (mut module, mut buf) = (std::ptr::null_mut(), [0u16; 1024]);
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: an address in this module, and our buffer with its length.
    let n = unsafe {
        if GetModuleHandleExW(flags, this_file as *const u16, &mut module) == 0 {
            return None;
        }
        GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32)
    };
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])))
}

fn is_mod(file: &Path) -> bool {
    file.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll"))
        && file.with_file_name("duomp").join("shvi").join("shvi_core.dll").is_file()
}

fn other_copy(file: &Path) -> bool {
    let all = file.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|f| f.path());
    all.filter(|p| p.file_stem() != file.file_stem()).any(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")) && p.file_stem().is_some_and(|n| p.with_file_name(n).join("shvi").join("shvi_core.dll").is_file()))
}

pub(crate) fn game() -> Option<(HMODULE, u64)> {
    let mut all = vec![std::ptr::null_mut(); 2048];
    let mut needed = 0;
    // SAFETY: our buffers with their sizes, and modules that are never unloaded.
    unsafe {
        let me = GetCurrentProcess();
        if EnumProcessModules(me, all.as_mut_ptr(), (all.len() * 8) as u32, &mut needed) == 0 {
            return None;
        }
        all.truncate(needed as usize / 8);
        all.into_iter().find_map(|m| {
            let mut name = [0u16; 64];
            let n = GetModuleBaseNameW(me, m, name.as_mut_ptr(), 64) as usize;
            if !is_image(&String::from_utf16_lossy(&name[..n])) {
                return None;
            }
            let base = m as *const u8;
            let pe = base.add(base.add(0x3C).cast::<u32>().read_unaligned() as usize);
            let stamp = pe.add(8).cast::<u32>().read_unaligned();
            let mut info: MODULEINFO = std::mem::zeroed();
            let sized = GetModuleInformation(me, m, &mut info, size_of::<MODULEINFO>() as u32) != 0;
            (sized && stamp == crate::game::BUILD).then_some((m, u64::from(info.SizeOfImage)))
        })
    }
}

/// The names ports map the game under: LarpCity, larp-amd and VODKA as larp-image-, the others with a name
/// of their own before "-image-" (seen by FasterMP, Kerosene, vicerpf and ReVIved-MP: victory-, darner-,
/// foxhound-, leonida-), or as the game's own file. Which build it is, is checked in the image itself.
fn is_image(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains("-image-") || name == "game_scarlett_master.exe"
}

static MAPPED: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
extern "C" fn victory_on_title_mapped(_: *const TitleInfo) -> i32 {
    MAPPED.store(true, Relaxed);
    1
}

const NO_SIGN: Duration = Duration::from_secs(5);

fn may_start(named: bool, mapped: bool, larp: bool, since: Duration) -> bool {
    named || mapped || !larp && since >= NO_SIGN
}

fn is_larp(image: HMODULE) -> bool {
    let mut name = [0u16; 64];
    // SAFETY: a loaded module and our buffer with its length.
    let n = unsafe { GetModuleBaseNameW(GetCurrentProcess(), image, name.as_mut_ptr(), 64) } as usize;
    String::from_utf16_lossy(&name[..n]).to_lowercase().starts_with("larp-image-")
}

/// Asked every few milliseconds while the game loads, so only this process's own threads are gone through where that
/// works: a list of every thread there is on the computer takes milliseconds to make.
fn has_thread(wanted: &str) -> bool {
    if !crate::wine::on() && let Some(found) = has_own_thread(wanted) {
        return found;
    }
    has_listed_thread(wanted)
}

/// None: it can't be told this way.
fn has_own_thread(wanted: &str) -> Option<bool> {
    let mut last: HANDLE = std::ptr::null_mut();
    loop {
        let mut next: HANDLE = std::ptr::null_mut();
        // SAFETY: plain calls; `last` is a handle we own or none, and is closed once the next one is there.
        let done = unsafe {
            let done = NtGetNextThread(GetCurrentProcess(), last, THREAD_QUERY_LIMITED_INFORMATION, 0, 0, &mut next);
            if !last.is_null() {
                CloseHandle(last);
            }
            done
        };
        if done != 0 {
            return (done == NO_MORE).then_some(false);
        }
        if is_named(next, wanted) {
            // SAFETY: ours, and not used any more.
            unsafe { CloseHandle(next) };
            return Some(true);
        }
        last = next;
    }
}

fn is_named(thread: HANDLE, wanted: &str) -> bool {
    let mut name = std::ptr::null_mut();
    // SAFETY: a handle we own; the description ends with a 0 and is freed after reading.
    unsafe {
        if GetThreadDescription(thread, &mut name) < 0 || name.is_null() {
            return false;
        }
        let len = (0..256).take_while(|i| *name.add(*i) != 0).count();
        let is = String::from_utf16_lossy(std::slice::from_raw_parts(name, len)) == wanted;
        LocalFree(name.cast());
        is
    }
}

fn has_listed_thread(wanted: &str) -> bool {
    // SAFETY: a snapshot and handles we own, closed here.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut t: THREADENTRY32 = std::mem::zeroed();
        t.dwSize = size_of::<THREADENTRY32>() as u32;
        let (mut more, mut found) = (Thread32First(snap, &mut t) != 0, false);
        while more && !found {
            if t.th32OwnerProcessID == GetCurrentProcessId() {
                let h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, t.th32ThreadID);
                if !h.is_null() {
                    found = is_named(h, wanted);
                    CloseHandle(h);
                }
            }
            more = Thread32Next(snap, &mut t) != 0;
        }
        CloseHandle(snap);
        found
    }
}

fn names_work() -> bool {
    let (done, wait) = std::sync::mpsc::channel::<()>();
    let Ok(t) = std::thread::Builder::new().name("duomp-named".into()).spawn(move || wait.recv()) else { return false };
    let seen = (0..200).any(|_| has_thread("duomp-named") || { std::thread::sleep(Duration::from_millis(5)); false });
    drop(done);
    let _ = t.join();
    seen
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn run(root: &Path) -> Result<&'static str, String> {
    if std::env::var_os("VICTORY_SCRIPTHOOK").is_some_and(|v| v == "1") {
        return Ok("another mod already runs the script hook: staying out of its way");
    }
    let began = Instant::now();
    let (base, size) = loop {
        if let Some(g) = game() {
            break g;
        }
        if began.elapsed() > Duration::from_secs(600) {
            return Err("the game never started, or it is a version this mod doesn't know".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let (larp, seen) = (is_larp(base), Instant::now());
    let pause = Duration::from_millis(if crate::wine::on() { 25 } else { 5 });
    if larp && crate::wine::on() && !names_work() {
        return Err("this Wine doesn't tell threads' names, so it can't be seen when the game runs. Try a newer GE-Proton".into());
    }
    while !may_start(has_thread("title-main"), MAPPED.load(Relaxed), larp, seen.elapsed()) {
        if began.elapsed() > Duration::from_secs(900) {
            return Err("the game was loaded but never ran".into());
        }
        std::thread::sleep(pause);
    }
    crate::update::close_gate();
    // SAFETY: the hook reads this once as it loads, below; nothing else uses the name.
    unsafe { std::env::set_var("SHVI_EXPERIMENTAL_VEHICLE", "1") };
    const DLL_DIR_AND_DEFAULT_DIRS: u32 = 0x1100;
    let dll = wide(&root.join("shvi").join("shvi_core.dll"));
    // SAFETY: a whole path; the module stays loaded for the run.
    let hook = unsafe { LoadLibraryExW(dll.as_ptr(), std::ptr::null_mut(), DLL_DIR_AND_DEFAULT_DIRS) };
    if hook.is_null() {
        return Err(format!("the script hook didn't load: {}", std::io::Error::last_os_error()));
    }
    // SAFETY: a loaded module and a C string.
    let entry = unsafe { GetProcAddress(hook, c"victory_on_title_mapped".as_ptr().cast()) }.ok_or("the script hook is too old")?;
    let path = Vec::leak(wide(&root.join("game_scarlett_master.exe")));
    let info = TitleInfo { struct_size: 32, version: 1, image_base: base, image_size: size, exe_path: path.as_ptr() };
    // SAFETY: the export's published signature, and the game's mapped image.
    let code = unsafe { std::mem::transmute::<_, unsafe extern "C" fn(*const TitleInfo) -> i32>(entry)(&info) };
    if code == 0 { Ok("script hook started") } else { Err(format!("the script hook refused to start ({code})")) }
}

fn saves(root: &Path) {
    use std::os::windows::fs::OpenOptionsExt;
    let started = || has_thread("title-main");
    let began = Instant::now();
    loop {
        let lock = std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(root.join("saves.lock"));
        if let Ok(lock) = lock {
            std::mem::forget(lock);
            return crate::saves::at_start(root, crate::saves::title_dir(), &started);
        }
        if !crate::saves::planned(root) {
            return;
        }
        if started() || began.elapsed() > Duration::from_secs(60) {
            return crate::saves::tell(root, "Saves not changed: the last game was still closing. Restart it fully");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn main(file: &Path) {
    let root = file.with_file_name("duomp");
    let other = other_copy(file);
    if !other {
        let file = file.to_owned();
        std::thread::spawn(move || crate::update::at_start(&file));
    }
    saves(&root);
    if !other {
        let _ = run(&root);
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllMain(_: HMODULE, reason: u32, _: *mut c_void) -> i32 {
    if reason == 1 {
        std::thread::spawn(|| {
            if let Some(file) = this_file().filter(|f| is_mod(f)) {
                main(&file);
            }
        });
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_is_known_under_every_ports_name() {
        for name in ["larp-image-b99f876b74d4a77f.dll", "victory-image-b99f876b74d4a77f.dll", "Darner-Image-1.dll", "foxhound-image-1.dll", "game_scarlett_master.exe"] {
            assert!(is_image(name), "{name}");
        }
        assert!(!is_image("vodka.exe") && !is_image("imagehlp.dll") && !is_image("duomp.dll"));
    }

    #[test]
    fn the_hook_waits_for_a_sign_and_only_unknown_ports_go_without_one() {
        let (soon, late) = (Duration::from_secs(1), Duration::from_secs(300));
        assert!(may_start(true, false, true, soon) && may_start(false, true, false, soon));
        assert!(!may_start(false, false, true, late), "VODKA may prepare for minutes");
        assert!(!may_start(false, false, false, soon) && may_start(false, false, false, late));
    }

    #[test]
    fn named_threads_are_found_and_no_game_is_seen_where_there_is_none() {
        assert!(!has_thread("title-main") && names_work());
        // The system clears one that has ended off its list a moment later.
        assert!((0..2000).any(|_| !has_thread("duomp-named") || { std::thread::sleep(Duration::from_millis(1)); false }));
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let t = std::thread::Builder::new().name("title-main".into()).spawn(move || rx.recv()).unwrap();
        let began = Instant::now();
        while !has_thread("title-main") {
            assert!(began.elapsed() < Duration::from_secs(5));
        }
        assert!(has_listed_thread("title-main") && has_own_thread("title-main") == Some(true) && has_own_thread("title-mai") == Some(false));
        drop(tx);
        let _ = t.join();
        assert!(game().is_none());
        assert_eq!(size_of::<TitleInfo>(), 32);
        assert!(!is_mod(Path::new(r"C:\nowhere\mods\duomp.dll")));
    }
}
