//! A pretend Pengvin with a pretend game. It loads the finished mod as Pengvin does, twice in two processes, hosts a
//! game in one, joins it from the other by the code, and looks whether each makes a character for the other.
//!
//! It shows that the mod loads, that its menu, its files, its helper on the internet and the way it asks the game for
//! things work together. It can't show how any of it looks in the real game.
#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    linux::main();
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::{BTreeMap, HashMap};
    use std::ffi::{CStr, CString};
    use std::fs;
    use std::mem::MaybeUninit;
    use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::ptr::addr_of_mut;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::SeqCst};
    use std::time::{Duration, Instant};

    use pengvin_mod::overlay::Overlay;
    use pengvin_mod::programs::{ProgramRun, ProgramStarted};
    use pengvin_mod::{EntryFn, HostApi, ModCallbacks, Utf8};

    const SIZE: usize = 0x0B06_D000;
    const BUILD: u32 = 1_794_606_036;
    const PERSON: u64 = 0x84FA_C91E_D5FE_7B56;
    static BASE: AtomicUsize = AtomicUsize::new(0);
    static FRAME: AtomicU32 = AtomicU32::new(0);
    static IN_TICK: AtomicBool = AtomicBool::new(false);
    static THREAD: AtomicUsize = AtomicUsize::new(0);
    static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static DRAWN: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static CALLS: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());
    static COST: Mutex<Duration> = Mutex::new(Duration::ZERO);
    static MADE: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    static PLACES: Mutex<BTreeMap<u64, [f32; 3]>> = Mutex::new(BTreeMap::new());
    const LABEL: u64 = 0x6D50_6409_F43F_5177;
    static ICONS: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());
    static PHONE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
    static PHONES: Mutex<BTreeMap<u64, i32>> = Mutex::new(BTreeMap::new());
    static ICON_AT: Mutex<[f32; 3]> = Mutex::new([0.0; 3]);
    /// Who was deleted, and the phones the game was asked to take away, by whose they were.
    static DELETED: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    static DESTROYED: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    /// Piece 14: where the player is, once they move about; until then the fixed place of each.
    static OWN: Mutex<Option<[f32; 3]>> = Mutex::new(None);
    /// Piece 14: where each made person was sent to walk, and when the walkers were last moved.
    static GOALS: Mutex<BTreeMap<u64, [f32; 3]>> = Mutex::new(BTreeMap::new());
    static WALKED: Mutex<Option<Instant>> = Mutex::new(None);
    /// The pace each was given (the game's move blend ratio: 1 walks, 2 runs, 3 sprints) and the rate on top.
    static PACE: Mutex<BTreeMap<u64, (f32, f32)>> = Mutex::new(BTreeMap::new());
    static LOGGED_ERROR: AtomicBool = AtomicBool::new(false);
    static LOG_BYTES: AtomicUsize = AtomicUsize::new(0);
    static NATIVES: &[(u32, u64, u32)] = &include!("../../natives.in");

    fn joaat(name: &str) -> u32 {
        let mut h = 0u32;
        for b in name.bytes() {
            h = h.wrapping_add(b.to_ascii_lowercase().into());
            h = h.wrapping_add(h << 10);
            h ^= h >> 6;
        }
        h = h.wrapping_add(h << 3);
        h ^= h >> 11;
        h.wrapping_add(h << 15)
    }
    fn id(name: &str) -> u64 {
        NATIVES[NATIVES.binary_search_by_key(&joaat(name), |n| n.0).unwrap_or_else(|_| panic!("{name}"))].1
    }

    unsafe extern "C" fn log(_: usize, level: u8, msg: Utf8) {
        let line = unsafe { msg.text(1 << 16) }.unwrap_or("?").to_owned();
        println!("  [{}] {level} {line}", std::env::args().nth(1).unwrap_or_default());
        LOG_BYTES.fetch_add(line.len() + 1, SeqCst);
        if line.contains("stopped by an error") {
            LOGGED_ERROR.store(true, SeqCst);
        }
        LOG.lock().unwrap().push(line);
    }
    unsafe extern "C" fn toast(_: usize, msg: Utf8, _: u32) {
        println!("  toast: {}", unsafe { msg.text(4096) }.unwrap_or("?"));
    }
    extern "C" fn exists(hash: u64) -> bool {
        static ALL: std::sync::OnceLock<std::collections::HashSet<u64>> = std::sync::OnceLock::new();
        ALL.get_or_init(|| NATIVES.iter().map(|n| n.1).collect()).contains(&hash)
    }
    extern "C" fn script_thread() -> usize {
        THREAD.load(SeqCst)
    }
    unsafe extern "C" fn invoke(hash: u64, args: *const u64, n: usize, out: *mut u64, cap: usize) -> bool {
        if !IN_TICK.load(SeqCst) || !exists(hash) {
            return false;
        }
        let args = unsafe { std::slice::from_raw_parts(args, n) };
        let r = game(hash, args);
        unsafe { std::ptr::copy_nonoverlapping(r.as_ptr(), out, cap.min(16)) };
        true
    }

    /// The pretend game's answers. The player is thing 1, whoever is made comes after 100.
    fn game(hash: u64, a: &[u64]) -> [u64; 16] {
        static IDS: std::sync::OnceLock<HashMap<u64, &str>> = std::sync::OnceLock::new();
        let names = IDS.get_or_init(|| {
            ["PLAYER_PED_ID", "GET_FRAME_COUNT", "GET_ENTITY_COORDS", "DOES_ENTITY_EXIST", "GET_ENTITY_MODEL", "GET_ENTITY_HEALTH", "IS_SCREEN_FADED_IN", "HAS_MODEL_LOADED",
                "IS_MODEL_IN_CDIMAGE", "IS_MODEL_VALID", "IS_PED_HUMAN", "SET_ENTITY_COORDS_NO_OFFSET", "IS_ENTITY_VISIBLE", "GET_CLOCK_HOURS", "DOES_ENTITY_BELONG_TO_THIS_SCRIPT", "GET_ENTITY_MAX_HEALTH", "BLIP_ADD_FOR_COORDS"]
                .into_iter().filter(|n| NATIVES.binary_search_by_key(&joaat(n), |x| x.0).is_ok()).map(|n| (id(n), n)).collect()
        });
        *CALLS.lock().unwrap().entry(hash).or_default() += 1;
        let mut r = [0u64; 16];
        let bits = |p: [f32; 3]| [u64::from(p[0].to_bits()) | u64::from(p[1].to_bits()) << 32, u64::from(p[2].to_bits())];
        if hash == PERSON {
            let who = { let mut m = MADE.lock().unwrap(); let next = 100 + m.len() as u64; m.push(next); next };
            PLACES.lock().unwrap().insert(who, [f32::from_bits(a[1] as u32), f32::from_bits((a[1] >> 32) as u32), f32::from_bits(a[2] as u32)]);
            assert_eq!((a.len(), a[13]), (14, 41), "the cells for a person end with the script's own kind of task");
            // Done at once: the state is 5, and who it is comes after.
            let task = Box::leak(Box::new([0u64, 0, 5 << 16, 0, 0, who, 1, 0]));
            r[0] = task.as_ptr() as u64;
            return r;
        }
        // The phone: the player's own is out when PHONE says so, the others have what they were given.
        match hash {
            0xA056_7FFC_02A3_0D36 => {
                let state = if a[0] == 1 { PHONE.load(SeqCst) } else { PHONES.lock().unwrap().get(&a[0]).copied().unwrap_or(-1) };
                r[0] = state as u32 as u64;
                return r;
            }
            0x2EFD_EBB5_CEDC_5AA1 => {
                assert_eq!((a.len(), a[6] != 0), (8, true), "a phone of a kind the game has");
                PHONES.lock().unwrap().insert(a[0], a[3] as i32);
                return r;
            }
            0xC0E4_642E_6547_8112 => {
                PHONES.lock().unwrap().entry(a[0]).and_modify(|s| *s = a[2] as i32);
                return r;
            }
            0x90BB_F180_2913_0F9D => {
                DESTROYED.lock().unwrap().push(a[0]);
                PHONES.lock().unwrap().remove(&a[0]);
                return r;
            }
            _ => {}
        }
        // An icon on the map is there for the script that made it only, and the rounds are inside another each time.
        if hash == id("DOES_BLIP_EXIST") {
            r[0] = (a[0] == 77 && FRAME.load(SeqCst) % 5 == 0).into();
            return r;
        }
        if hash == id("GET_BLIP_COORDS") && !ICONS.lock().unwrap().is_empty() {
            [r[0], r[1]] = bits(*ICON_AT.lock().unwrap());
            return r;
        }
        if hash == id("SET_BLIP_COORDS") || hash == id("BLIP_ADD_FOR_COORDS") {
            *ICON_AT.lock().unwrap() = [f32::from_bits(a[1] as u32), f32::from_bits((a[1] >> 32) as u32), f32::from_bits(a[2] as u32)];
        }
        if hash == LABEL {
            // As the game does it: the fourth method of what is in the object's fourth word gives the words.
            let words = unsafe {
                let provider = *((a[1] + 0x18) as *const *const [usize; 2]);
                let give: extern "win64" fn(usize, u64) -> *const std::ffi::c_char = std::mem::transmute(*(((*provider)[0] + 0x18) as *const usize));
                CStr::from_ptr(give(provider as usize, 0)).to_string_lossy().into_owned()
            };
            ICONS.lock().unwrap().push((a[0], words));
            return r;
        }
        // Piece 14: those sent somewhere walk there, 9 m a second at most (see `walk`).
        if ["TASK_GO_TO_COORD_ANY_MEANS", "TASK_GO_STRAIGHT_TO_COORD"].iter().any(|n| NATIVES.binary_search_by_key(&joaat(n), |x| x.0).is_ok() && hash == id(n)) {
            GOALS.lock().unwrap().insert(a[0], [f32::from_bits(a[2] as u32), f32::from_bits((a[2] >> 32) as u32), f32::from_bits(a[3] as u32)]);
            return r;
        }
        for (n, which) in [("SET_PED_DESIRED_MOVE_BLEND_RATIO", 0), ("SET_PED_MOVE_RATE_OVERRIDE", 1)] {
            if NATIVES.binary_search_by_key(&joaat(n), |x| x.0).is_ok() && hash == id(n) {
                let v = f32::from_bits(a[2] as u32);
                let mut p = PACE.lock().unwrap();
                let e = p.entry(a[0]).or_insert((1.0, 1.0));
                if which == 0 { e.0 = v } else { e.1 = v }
                return r;
            }
        }
        if hash == id("DELETE_PED") {
            let who = unsafe { *(a[0] as *const u64) };
            DELETED.lock().unwrap().push(who);
            return r;
        }
        match names.get(&hash).copied() {
            Some("PLAYER_PED_ID") => (r[0], r[1]) = (1, 1),
            Some("GET_FRAME_COUNT") => r[0] = FRAME.load(SeqCst).into(),
            Some("GET_ENTITY_COORDS") => {
                let own = OWN.lock().unwrap().unwrap_or(if std::env::args().nth(1).as_deref() == Some("host") { [100.0, 200.0, 30.0] } else { [104.0, 203.0, 30.0] });
                let p = if a[0] == 1 { own } else { PLACES.lock().unwrap().get(&a[0]).copied().unwrap_or(own) };
                [r[0], r[1]] = bits(p);
            }
            Some("SET_ENTITY_COORDS_NO_OFFSET") => {
                PLACES.lock().unwrap().insert(a[0], [f32::from_bits(a[2] as u32), f32::from_bits((a[2] >> 32) as u32), f32::from_bits(a[3] as u32)]);
            }
            Some("DOES_ENTITY_EXIST") => r[0] = (a[0] != 0 && !DELETED.lock().unwrap().contains(&a[0])).into(),
            Some("GET_ENTITY_MODEL") => r[0] = 0x1234_5678_9ABC,
            Some("GET_ENTITY_HEALTH" | "GET_ENTITY_MAX_HEALTH") => r[0] = 200,
            Some("GET_CLOCK_HOURS") => r[0] = 12,
            Some("BLIP_ADD_FOR_COORDS") => r[0] = 77,
            Some(_) => r[0] = 1,
            None => {}
        }
        r
    }

    fn walk() {
        let now = Instant::now();
        let dt = WALKED.lock().unwrap().replace(now).map_or(0.0, |w| now.duration_since(w).as_secs_f32());
        let deleted = DELETED.lock().unwrap().clone();
        let mut goals = GOALS.lock().unwrap();
        goals.retain(|who, _| !deleted.contains(who));
        let mut places = PLACES.lock().unwrap();
        for (who, to) in goals.iter() {
            if let Some(p) = places.get_mut(who) {
                let d = [to[0] - p[0], to[1] - p[1], to[2] - p[2]];
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                let (blend, rate) = PACE.lock().unwrap().get(who).copied().unwrap_or((1.0, 1.0));
                let speed = if blend <= 1.0 { 1.5 * blend.max(0.0) } else if blend <= 2.0 { 1.5 + (blend - 1.0) * 3.5 } else { 5.0 + (blend.min(3.0) - 2.0) * 2.5 };
                let step = (speed * rate.clamp(0.5, 1.5) * dt).min(len);
                if len > 1e-3 {
                    (0..3).for_each(|i| p[i] += d[i] / len * step);
                }
            }
        }
    }

    fn checked(from: usize, to: &mut [u8]) -> bool {
        let l = libc::iovec { iov_base: to.as_mut_ptr().cast(), iov_len: to.len() };
        let r = libc::iovec { iov_base: from as *mut _, iov_len: to.len() };
        unsafe { libc::process_vm_readv(libc::getpid(), &l, 1, &r, 1, 0) == to.len() as isize }
    }
    unsafe extern "C" fn read(addr: usize, out: *mut u8, len: usize) -> bool {
        checked(addr, unsafe { std::slice::from_raw_parts_mut(out, len) })
    }
    unsafe extern "C" fn call_win64(func: usize, args: *const u64, n: usize, back: *mut u64, signal: *mut u32) -> bool {
        type F = unsafe extern "win64" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> u64;
        let mut a = [0u64; 8];
        unsafe {
            std::ptr::copy_nonoverlapping(args, a.as_mut_ptr(), n);
            *back = std::mem::transmute::<usize, F>(func)(a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7]);
            *signal = 0;
        }
        true
    }
    static BLOCK: [u64; 0x400] = [0; 0x400];
    extern "C" fn tls_block() -> usize {
        BLOCK.as_ptr() as usize
    }
    extern "C" fn tid() -> u32 {
        77
    }
    unsafe extern "C" fn patch_live(_: usize, at: usize, was: *const u8, new: *const u8, n: usize) -> bool {
        unsafe {
            if std::slice::from_raw_parts(at as *const u8, n) != std::slice::from_raw_parts(was, n) {
                return false;
            }
            std::ptr::copy_nonoverlapping(new, at as *mut u8, n);
        }
        true
    }
    type Observer = unsafe extern "C" fn(usize, usize, u32) -> bool;
    static OBSERVER: Mutex<Option<Observer>> = Mutex::new(None);
    unsafe extern "C" fn observe(_: usize, f: Observer, _: usize) -> u64 {
        *OBSERVER.lock().unwrap() = Some(f);
        1
    }
    // What Windows has for frames, as the game would find it.
    static FRAMES: Mutex<Vec<(usize, usize, usize)>> = Mutex::new(Vec::new());
    extern "win64" fn module(name: *const std::ffi::c_char) -> usize {
        if unsafe { CStr::from_ptr(name) } == c"ntdll.dll" { 0x7700 } else { 0 }
    }
    extern "win64" fn place(module: usize, name: *const std::ffi::c_char) -> usize {
        assert_eq!(module, 0x7700);
        match unsafe { CStr::from_ptr(name) }.to_str().unwrap() {
            "RtlAddFunctionTable" => add_frames as *const () as usize,
            "RtlLookupFunctionEntry" => find_frame as *const () as usize,
            "RtlVirtualUnwind" => leave_frame as *const () as usize,
            _ => 0,
        }
    }
    extern "win64" fn add_frames(list: usize, n: u32, base: usize) -> u8 {
        FRAMES.lock().unwrap().push((list, n as usize, base));
        1
    }
    extern "win64" fn find_frame(pc: usize, from: *mut usize, _: usize) -> usize {
        for (list, n, base) in FRAMES.lock().unwrap().iter() {
            for at in (0..*n).map(|i| list + i * 12) {
                let [a, b] = unsafe { (at as *const [u32; 2]).read() }.map(|x| x as usize + base);
                if (a..b).contains(&pc) {
                    unsafe { *from = *base };
                    return at;
                }
            }
        }
        0
    }
    /// By what the entry says: first what was pushed last. Only the two kinds that Duomp's frames have.
    extern "win64" fn leave_frame(_: u32, base: usize, _: usize, entry: usize, r: *mut u64, _: usize, _: usize, _: usize) -> usize {
        unsafe {
            let info = base + (entry as *const u32).add(2).read() as usize;
            let b = std::slice::from_raw_parts(info as *const u8, 4 + 2 * 2);
            assert_eq!((b[0] & 7, b[2]), (1, 2), "an entry with two codes");
            let mut sp = *r.add(0x98 / 8) as usize;
            for code in b[4..].chunks(2) {
                match code[1] & 15 {
                    2 => sp += usize::from(code[1] >> 4) * 8 + 8,
                    0 => {
                        assert_eq!(code[1] >> 4, 6, "rsi");
                        *r.add(0xA8 / 8) = (sp as *const u64).read();
                        sp += 8;
                    }
                    k => panic!("code {k}"),
                }
            }
            *r.add(0xF8 / 8) = (sp as *const u64).read();
            *r.add(0x98 / 8) = sp as u64 + 8;
        }
        0
    }

    // Letters, for whoever asks. On this keyboard the key of the O gives an ö, so it shows whose letters are used.
    static TYPED: Mutex<Option<Vec<u32>>> = Mutex::new(None);
    unsafe extern "C" fn want_text(_: usize, on: bool) {
        *TYPED.lock().unwrap() = on.then(Vec::new);
    }
    unsafe extern "C" fn drain(_: usize, out: *mut u32, cap: usize) -> usize {
        let mut t = TYPED.lock().unwrap();
        let Some(t) = t.as_mut() else { return 0 };
        let n = t.len().min(cap);
        t.drain(..n).enumerate().for_each(|(i, c)| unsafe { *out.add(i) = c });
        n
    }
    fn type_key(vk: u8) {
        let c = if vk == b'O' { 'ö' } else { char::from(vk).to_ascii_lowercase() };
        if let Some(t) = TYPED.lock().unwrap().as_mut() {
            t.push(c.into());
        }
    }

    static HELD: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn key_down(vk: u8) -> bool {
        HELD.load(SeqCst) == usize::from(vk)
    }
    unsafe extern "C" fn run(_: usize, run: *const ProgramRun, got: *mut ProgramStarted) -> i32 {
        let (r, got) = unsafe { (&*run, &mut *got) };
        let words: Vec<String> = unsafe { std::slice::from_raw_parts(r.argv, r.argc as usize) }.iter().map(|w| unsafe { CStr::from_ptr(*w) }.to_string_lossy().into_owned()).collect();
        let mut c = Command::new(&words[0]);
        c.args(&words[1..]).stdout(Stdio::piped()).stderr(Stdio::piped());
        c.stdin(if r.input >= 0 { unsafe { Stdio::from(OwnedFd::from_raw_fd(libc::dup(r.input))) } } else { Stdio::null() });
        match c.spawn() {
            Ok(mut p) => {
                (got.pid, got.output, got.errors) = (p.id(), OwnedFd::from(p.stdout.take().unwrap()).into_raw_fd(), OwnedFd::from(p.stderr.take().unwrap()).into_raw_fd());
                0
            }
            Err(e) => e.raw_os_error().unwrap_or(libc::EIO),
        }
    }

    unsafe extern "C" fn text(_: usize, x: f32, y: f32, t: Utf8, scale: f32, _: f32, _: f32, _: f32, _: f32, _: i32) {
        assert!(x.is_finite() && y.is_finite() && scale > 0.0);
        DRAWN.lock().unwrap().push(unsafe { t.text(4096) }.unwrap_or("?").to_owned());
    }
    unsafe extern "C" fn measure(_: usize, _: Utf8, scale: f32, w: *mut f32, h: *mut f32) {
        unsafe { (*w, *h) = (20.0 * scale, 16.0 * scale) }
    }
    unsafe extern "C" fn rect(_: usize, x: f32, y: f32, w: f32, h: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        assert!(x >= 0.0 && y >= 0.0 && w >= 0.0 && h > 0.0 && x + w <= 1920.5 && y + h <= 1080.5, "{x} {y} {w} {h}");
    }

    /// Memory where the game would be, with the few functions of it that are called by their place.
    fn build() -> usize {
        let base = unsafe { libc::mmap(std::ptr::null_mut(), SIZE, libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE, -1, 0) } as usize;
        let put = |at: usize, code: &[u8]| unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), (base + at) as *mut u8, code.len()) };
        put(0x0A5_4D90, &[0xB8, 1, 0, 0, 0, 0xC3]); // the script may own things
        // Where a thing is, and what moves a body: one thing, all zeros, that nothing moves. Without these the
        // processor would run on through the empty memory to the next function there is, 30 MB further on.
        let thing = vec![0u64; 0x800].leak().as_ptr() as u64;
        put(0x035_0170, &[&[0x48, 0xB8][..], &thing.to_le_bytes(), &[0xC3]].concat());
        put(0x4D9_FA40, &[0x31, 0xC0, 0xC3]);
        // Holding on to a task: its own beginning, then the number of the hold goes in the holder.
        put(0x381_A110, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x89, 0xD7, 0xC7, 0x01, 0x12, 0, 0, 0x80, 0x48, 0x83, 0xC4, 0x38, 0x5B, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5E, 0x41, 0x5F, 0xC3]);
        put(0x205_D410, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x83, 0x39, 0x00, 0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5E, 0x41, 0x5F, 0xC3]);
        // The game's list of what it uses of Windows.
        let four = |at: usize, n: u32| put(at, &n.to_le_bytes());
        let eight = |at: usize, n: usize| put(at, &n.to_le_bytes());
        (four(0x3C, 0x100), four(0x100, 0x4550), four(0x100 + 24 + 112 + 8, 0x400));
        (four(0x400, 0x500), four(0x40C, 0x600), four(0x410, 0x700));
        (eight(0x500, 1 << 63 | 5), eight(0x508, 0x800), eight(0x510, 0x840));
        (put(0x802, b"GetModuleHandleA\0"), put(0x842, b"GetProcAddress\0"));
        (eight(0x708, module as *const () as usize), eight(0x710, place as *const () as usize));
        // The running script, which knows the kind of task that ends with a person as number 41.
        let mut records = vec![0u8; 136 * 2];
        records[136 + 0x10..][..8].copy_from_slice(&0x50C4_00F3_3D4A_0D55u64.to_le_bytes());
        let mut module = vec![0u64; 8];
        module[6] = records.leak().as_ptr() as u64;
        let imports = vec![module.leak().as_ptr() as u64, 0, 40 | 42 << 32];
        let mut program = vec![0u64; 0x40];
        program[0x140 / 8] = 1 << 32;
        program[0x148 / 8] = imports.leak().as_ptr() as u64;
        let frame = vec![0u64, program.leak().as_ptr() as u64];
        let mut thread = vec![0u64; 0x20];
        thread[0x48 / 8] = frame.leak().as_ptr() as u64;
        THREAD.store(thread.leak().as_ptr() as usize, SeqCst);
        base
    }

    struct Loaded(ModCallbacks);

    impl Loaded {
        fn new(own: &Path, data: &Path) -> Loaded {
            let base = build();
            BASE.store(base, SeqCst);
            let utf = |p: &Path| Utf8::new(String::leak(p.to_str().unwrap().to_owned()));
            let host: &'static mut MaybeUninit<HostApi> = Box::leak(Box::new(MaybeUninit::zeroed()));
            let h = host.as_mut_ptr();
            unsafe {
                addr_of_mut!((*h).abi_version).write(1);
                addr_of_mut!((*h).size).write(size_of::<HostApi>() as u32);
                addr_of_mut!((*h).title_base).write(base);
                addr_of_mut!((*h).title_image_size).write(SIZE as u32);
                addr_of_mut!((*h).title_timestamp).write(BUILD);
                addr_of_mut!((*h).data_dir).write(utf(data));
                addr_of_mut!((*h).mod_dir).write(utf(own));
                addr_of_mut!((*h).log).write(log);
                addr_of_mut!((*h).toast).write(toast);
                addr_of_mut!((*h).natives.exists).write(exists);
                addr_of_mut!((*h).natives.invoke).write(invoke);
                addr_of_mut!((*h).natives.script_thread).write(script_thread);
                addr_of_mut!((*h).memory.read).write(read);
                addr_of_mut!((*h).memory.call_win64).write(call_win64);
                addr_of_mut!((*h).memory.title_tls_block).write(tls_block);
                addr_of_mut!((*h).memory.win32_tid).write(tid);
                addr_of_mut!((*h).memory_ext.patch_live).write(patch_live);
                addr_of_mut!((*h).memory_ext.register_script_observer).write(observe);
                addr_of_mut!((*h).input.is_key_down).write(key_down);
                addr_of_mut!((*h).programs.run).write(run);
                addr_of_mut!((*h).input_ext.set_want_text).write(want_text);
                addr_of_mut!((*h).input_ext.drain_typed).write(drain);
                let so = CString::new(own.join("libduomp.so").to_str().unwrap()).unwrap();
                let lib = libc::dlopen(so.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
                assert!(!lib.is_null(), "{}", CStr::from_ptr(libc::dlerror()).to_string_lossy());
                let entry = libc::dlsym(lib, c"pengvin_mod_entry".as_ptr());
                assert!(!entry.is_null());
                let mut back: ModCallbacks = std::mem::zeroed();
                back.size = size_of::<ModCallbacks>() as u32;
                assert!(std::mem::transmute::<*mut libc::c_void, EntryFn>(entry)(h, &mut back), "the mod refused");
                Loaded(back)
            }
        }
        fn frame(&self) {
            walk();
            let f = FRAME.fetch_add(1, SeqCst) + 1;
            let observer = *OBSERVER.lock().unwrap();
            unsafe {
                if let Some(o) = observer {
                    o(0, script_thread(), f);
                }
                IN_TICK.store(true, SeqCst);
                let began = Instant::now();
                self.0.tick.unwrap()(0, f, 0.016, true);
                *COST.lock().unwrap() = began.elapsed();
                IN_TICK.store(false, SeqCst);
                let mut on: MaybeUninit<Overlay> = MaybeUninit::zeroed();
                let o = on.as_mut_ptr();
                addr_of_mut!((*o).size).write(size_of::<Overlay>() as u32);
                addr_of_mut!((*o).width).write(1920.0);
                addr_of_mut!((*o).height).write(1080.0);
                addr_of_mut!((*o).rect).write(rect);
                addr_of_mut!((*o).text).write(text);
                addr_of_mut!((*o).measure).write(measure);
                DRAWN.lock().unwrap().clear();
                self.0.overlay.unwrap()(0, o);
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        fn frames(&self, n: u32) {
            (0..n).for_each(|_| self.frame());
        }
        fn key(&self, vk: u8) -> bool {
            let kept = unsafe {
                // The letter may come before the key or after it.
                let before = vk & 1 == 0;
                if before {
                    type_key(vk);
                }
                let kept = self.0.on_key.unwrap()(0, vk, true, 0, 0);
                if !before {
                    type_key(vk);
                }
                self.0.on_key.unwrap()(0, vk, false, 0, 0);
                kept
            };
            self.frames(3);
            kept
        }
        fn until(&self, what: &str, secs: u64, mut done: impl FnMut() -> bool) {
            let began = Instant::now();
            while !done() {
                assert!(began.elapsed() < Duration::from_secs(secs), "waited {secs} s for: {what}\nshown: {:?}", DRAWN.lock().unwrap());
                self.frame();
            }
            println!("TESTER {}: {what}, after {:.1} s", std::env::args().nth(1).unwrap(), began.elapsed().as_secs_f32());
        }
    }
    fn shown(what: &str) -> bool {
        DRAWN.lock().unwrap().iter().any(|d| d.contains(what))
    }
    fn logged(what: &str) -> bool {
        LOG.lock().unwrap().iter().any(|d| d.contains(what))
    }

    const HOSTS: &[u8] = b"the host's story";

    /// Where a player's own saves are, as Pengvin has them.
    fn slot(room: &Path, who: &str) -> PathBuf {
        let hash = "SARC0001".bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
        room.join(format!("{who}-home/PengVIn/saves/7952987A/saves/000900000000BEEF/00000000-0000-0000-0000-00007952987a/SARC0001~{hash:016x}"))
    }
    fn save(room: &Path, who: &str, text: &[u8]) {
        let v = slot(room, who).join("v1");
        fs::create_dir_all(&v).unwrap();
        fs::write(v.join("0"), text).unwrap();
        fs::write(v.join("blobs"), 1u32.to_le_bytes()).unwrap();
        let words = ["SARC0001", "SARC0001", "Save Game Data"];
        fs::write(v.join("manifest"), words.iter().flat_map(|w| [&(w.len() as u32).to_le_bytes()[..], w.as_bytes()].concat()).collect::<Vec<u8>>()).unwrap();
    }

    /// The friend starts their game again: the host's story is there, and their own is kept beside it.
    fn again(own: &Path, room: &Path) {
        let game = Loaded::new(own, &room.join("friend"));
        let at = slot(room, "friend");
        assert_eq!(fs::read(at.join("v2/0")).expect("the host's save is in"), HOSTS);
        assert_eq!(fs::read(at.join("v1/0")).unwrap(), b"the friend's story");
        assert!(!room.join("friend/saves-job.bin").exists());
        game.until("the mod runs again", 10, || logged("Duomp ready"));
        println!("TESTER again: the host's story is in place");
        // Alone, the key still shows a sign, and whether the microphone hears a thing.
        let sound = std::env::var_os("DUOMP_SOUND").is_some();
        HELD.store(0x4E, SeqCst);
        unsafe { game.0.on_key.unwrap()(0, 0x4E, true, 0, 0) };
        game.until("the key shows a sign", 15, || shown(if sound { "Microphone test" } else { "icrophone" }));
        HELD.store(0, SeqCst);
        unsafe { game.0.on_key.unwrap()(0, 0x4E, false, 0, 0) };
        game.until("and it goes with the key", 5, || !shown("icrophone"));
        unsafe { game.0.shutdown.unwrap()(0) };
    }

    fn play(who: &str, own: &Path, room: &Path) {
        let data = room.join(who);
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("online.ini"), format!("name={who}\nrun_in_menus=1\n")).unwrap();
        // With one of another system the rest is done by hand: only whether they meet is looked at.
        let alone = std::env::var_os("TESTER_ALONE").is_some();
        let code = room.join("host/my-code.txt");
        let game = Loaded::new(own, &data);
        game.until("the mod runs", 10, || logged("Duomp ready"));
        // A build that writes no log can't say so.
        assert!(std::env::var_os("TESTER_NO_LOG").is_some() || logged("the way out of framed code is found"), "guards with a frame can be put in");
        assert!(!game.key(0x75), "F6 itself goes to the game too: the menu was shut");
        game.until("the menu is there", 5, || shown("DUOMP") && shown("Create game"));
        if who == "host" {
            assert!(game.key(0x0D), "with the menu open the game gets no keys");
            game.until("there is a code to copy", 60, || shown("Copy join code"));
            game.key(0x0D);
            game.until("the code is in the file", 5, || code.exists());
        } else {
            let began = Instant::now();
            while !code.exists() || fs::read_to_string(&code).unwrap().len() < 64 {
                assert!(began.elapsed() < Duration::from_secs(90), "no code from the host");
                game.frame();
            }
            fs::copy(&code, data.join("friend-code.txt")).unwrap();
            game.key(0x28);
            game.key(0x0D);
        }
        game.until("connected", if alone { 1500 } else { 60 }, || shown("Connected") || logged("Connected"));
        game.key(0x75);
        game.until("the friend is made here", 40, || !MADE.lock().unwrap().is_empty());
        let made = MADE.lock().unwrap()[0];
        if alone {
            // Theirs walks in circles around whoever it hears of.
            let mine = if who == "host" { [100.0f32, 200.0] } else { [104.0, 203.0] };
            game.until("the friend walks around this player", 60, || PLACES.lock().unwrap().get(&made).is_some_and(|p| (p[0] - mine[0]).abs() < 8.0 && (p[1] - mine[1]).abs() < 8.0));
            game.frames(1200);
            assert!(!logged("stopped by an error") && !shown("stopped because of an error"), "the mod stopped itself");
            unsafe { game.0.shutdown.unwrap()(0) };
            println!("TESTER {who}: all good with the Windows version");
            return;
        }
        // The friend stands 5 m away and can't have been put anywhere else.
        let own = if who == "host" { [104.0f32, 203.0] } else { [100.0, 200.0] };
        game.until("the friend is where they are", 20, || PLACES.lock().unwrap().get(&made).is_some_and(|p| (p[0] - own[0]).abs() < 1.0 && (p[1] - own[1]).abs() < 1.0));
        if who == "friend" {
            game.until("the host's story came", 60, || data.join("saves-job.bin").exists());
            // Not before it says so: the box comes up anew for that.
            game.until("and that is told", 10, || shown("story is ready"));
            game.key(0x0D); // reads that and goes on
        }
        let other_name = if who == "host" { "friend" } else { "host" };
        game.until("the friend is on the map with their name", 20, || ICONS.lock().unwrap().iter().any(|i| i.0 == 77 && i.1 == other_name));
        // Chat: Enter, a word, Enter.
        game.key(0x0D);
        "HELLO".bytes().chain(who.to_uppercase().bytes()).for_each(|b| { game.key(b); });
        game.key(0x0D);
        let theirs = if who == "host" { "hellöfriend" } else { "hellöhöst" };
        game.until("the friend's words are there", 20, || shown(theirs));
        // Each takes the phone out, looks into the camera, and puts it away.
        let theirs = || PHONES.lock().unwrap().get(&made).copied();
        PHONE.store(9, SeqCst);
        game.until("the friend has their phone in the hand", 20, || theirs() == Some(9));
        game.frames(60);
        PHONE.store(13, SeqCst);
        game.until("and takes a picture with it", 20, || theirs() == Some(13));
        game.frames(60);
        PHONE.store(-1, SeqCst);
        game.until("and puts it away", 20, || theirs().is_none());
        // The voice: only where there is sound (`pengvin/voice/sound.sh`), which is recorded in the file of that name.
        if let Some(heard) = std::env::var_os("DUOMP_SOUND") {
            // One after the other, so that it is known whom one hears.
            let talks = |who: &str| {
                HELD.store(0x4E, SeqCst);
                unsafe { game.0.on_key.unwrap()(0, 0x4E, true, 0, 0) };
                game.until("the own voice goes out", 15, || shown("Talking"));
                game.frames(120);
                HELD.store(0, SeqCst);
                unsafe { game.0.on_key.unwrap()(0, 0x4E, false, 0, 0) };
                game.until("and no more after the key is let go", 5, || !shown("Talking"));
                fs::write(room.join(format!("{who}.talked")), "").unwrap();
            };
            let size = || fs::metadata(&heard).map_or(0, |m| m.len()) as usize;
            let hears = |other: &str| {
                let from = size();
                let done = room.join(format!("{other}.talked"));
                game.until("the other has talked", 30, || done.exists());
                game.frames(30);
                let all = fs::read(&heard).unwrap();
                let most = all[from.min(all.len()) & !1..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs()).max().unwrap_or(0);
                println!("TESTER {who}: hears the other, {most} at the loudest");
                assert!(most > 300, "the other's voice isn't heard");
            };
            if who == "host" { talks("host"); hears("friend") } else { hears("host"); talks("friend") }
        }
        // What a frame costs with a friend there, and how much is asked of the game.
        let calls = || CALLS.lock().unwrap().values().sum::<u64>();
        let before = calls();
        let mut costs: Vec<Duration> = (0..180).map(|_| { game.frame(); *COST.lock().unwrap() }).collect();
        costs.sort();
        println!("TESTER {who}: a frame costs {:?} in the middle, {:?} at most, with {} of the game's functions called", costs[90], costs[179], (calls() - before) / 180);
        assert!(costs[90] < Duration::from_millis(2), "that is too much for a frame");
        game.frames(60);
        assert!(!logged("stopped by an error") && !shown("stopped because of an error"), "the mod stopped itself");
        fs::write(room.join(format!("{who}.done")), "").unwrap();
        // The first could still have been without the name.
        let icons = ICONS.lock().unwrap().len();
        assert!(icons <= 2, "the friend is on the map {icons} times");
        let other = room.join(if who == "host" { "friend.done" } else { "host.done" });
        game.until("the other is done too", 60, || other.exists());
        // Piece 11, scenario 6: the friend leaves with the phone out on their character here.
        if std::env::var_os("TESTER_PHONE_LEAVE").is_some() {
            let sees = room.join("host.sees-phone");
            if who == "friend" {
                PHONE.store(9, SeqCst);
                game.until("the host shows this player's phone", 30, || sees.exists());
                unsafe { game.0.shutdown.unwrap()(0) };
                println!("TESTER friend: left with the phone out");
                return;
            }
            let theirs = || PHONES.lock().unwrap().get(&made).copied();
            game.until("the friend has their phone out again", 20, || theirs() == Some(9));
            fs::write(&sees, "").unwrap();
            let began = Instant::now();
            while began.elapsed() < Duration::from_secs(60) && !DELETED.lock().unwrap().contains(&made) {
                game.frame();
            }
            game.frames(300);
            let (deleted, destroyed, left) = (DELETED.lock().unwrap().contains(&made), DESTROYED.lock().unwrap().contains(&made), theirs());
            println!("TESTER host: after the friend left: their character deleted {deleted} after {:.1} s, the phone taken away first {destroyed}, the game still has a phone for it {left:?}", began.elapsed().as_secs_f32());
            println!("TESTER host: shown {:?}", DRAWN.lock().unwrap().iter().filter(|d| d.contains("left")).collect::<Vec<_>>());
            unsafe { game.0.shutdown.unwrap()(0) };
            assert!(deleted, "the friend's character stays after they left");
            assert!(left.is_none(), "a phone is left behind for a character that was deleted");
            println!("TESTER host: all good");
            return;
        }
        if let Some(secs) = std::env::var("TESTER_LONG_SECS").ok().and_then(|s| s.parse::<u64>().ok()) {
            long(&game, who, room, made, secs);
        }
        game.frames(60);
        println!("TESTER {who}: {} of the game's functions used, {} people made", CALLS.lock().unwrap().len(), MADE.lock().unwrap().len());
        unsafe { game.0.shutdown.unwrap()(0) };
        println!("TESTER {who}: all good");
    }

    /// Piece 14, a long evening: both move about for `secs`, take the phone out now and then and chat, and what the
    /// pretend game holds is written to `<who>.status` every 30 s.
    fn long(game: &Loaded, who: &str, room: &Path, made: u64, secs: u64) {
        let began = Instant::now();
        let start = if who == "host" { [100.0f32, 200.0] } else { [104.0, 203.0] };
        // Walk, run, then go fast on a wide loop, five minutes each, again and again.
        let (mut angle, mut last) = (0.0f32, Instant::now());
        let mut next_status = Duration::ZERO;
        let mut next_phone = Duration::from_secs(45);
        let mut next_chat = Duration::from_secs(150);
        let mut phone_out = false;
        let status = room.join(format!("{who}.status"));
        let mut chats = 0u32;
        LOG.lock().unwrap().clear();
        let stand = std::env::var("TESTER_STAND_SECS").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let mut phase = 99u64;
        while began.elapsed() < Duration::from_secs(secs + stand) {
            let t = began.elapsed();
            let ph = if t.as_secs() < stand { 9 } else { ((t.as_secs() - stand) / 300) % 3 };
            if ph != phase {
                phase = ph;
                println!("PHASE {ph} at unix {}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs());
            }
            if t.as_secs() < stand {
                game.frame();
                last = Instant::now();
                continue;
            }
            let t = t - Duration::from_secs(stand);
            let dt = last.elapsed().as_secs_f32();
            last = Instant::now();
            let (speed, radius) = match (t.as_secs() / 300) % 3 { 0 => (1.5f32, 30.0f32), 1 => (5.0, 40.0), _ => (7.5, 120.0) };
            angle += speed * dt / radius;
            let sign = if who == "host" { 1.0 } else { -1.0 };
            *OWN.lock().unwrap() = Some([start[0] + radius * (sign * angle).cos() - radius, start[1] + radius * (sign * angle).sin(), 30.0]);
            game.frame();
            if t >= next_phone {
                phone_out = !phone_out;
                PHONE.store(if phone_out { 9 } else { -1 }, SeqCst);
                next_phone = t + Duration::from_secs(if phone_out { 20 } else { 100 });
            }
            if t >= next_chat {
                game.key(0x0D);
                "HI".bytes().for_each(|b| { game.key(b); });
                game.key(0x0D);
                chats += 1;
                next_chat = t + Duration::from_secs(180);
            }
            if t >= next_status {
                next_status = t + Duration::from_secs(30);
                let (calls, kinds) = { let c = CALLS.lock().unwrap(); (c.values().sum::<u64>(), c.len()) };
                let newest = MADE.lock().unwrap().last().copied().unwrap_or(made);
                let (places, other_at) = { let p = PLACES.lock().unwrap(); (p.len(), p.get(&newest).copied()) };
                let line = format!(
                    "{:.0} s frames {} made {} deleted {} destroyed {} icons {} places {} phones {} calls {} kinds {} log_lines {} log_bytes {} chats {} drawn {} other_at {:?}\n",
                    t.as_secs_f32(), FRAME.load(SeqCst), MADE.lock().unwrap().len(), DELETED.lock().unwrap().len(), DESTROYED.lock().unwrap().len(), ICONS.lock().unwrap().len(),
                    places, PHONES.lock().unwrap().len(), calls, kinds, LOG.lock().unwrap().len(),
                    LOG_BYTES.load(SeqCst), chats, DRAWN.lock().unwrap().len(), other_at,
                ) + &format!("    goals {:?} own {:?}\n", GOALS.lock().unwrap(), OWN.lock().unwrap());
                use std::io::Write;
                let _ = fs::OpenOptions::new().create(true).append(true).open(&status).and_then(|mut f| f.write_all(line.as_bytes()));
                // The lines were printed already; only whether the mod stopped itself is kept.
                LOG.lock().unwrap().clear();
                assert!(!LOGGED_ERROR.load(SeqCst) && !shown("stopped because of an error"), "the mod stopped itself");
            }
        }
        PHONE.store(-1, SeqCst);
        *OWN.lock().unwrap() = None;
        println!("TESTER {who}: the long evening is over after {:.0} s", began.elapsed().as_secs_f32());
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().collect();
        if let [_, who, own, room] = &args[..] {
            if who == "again" {
                return again(Path::new(own), Path::new(room));
            }
            return play(who, Path::new(own), Path::new(room));
        }
        let own = fs::canonicalize(PathBuf::from(&args[1])).unwrap();
        let room = std::env::var_os("TESTER_ROOM").map_or_else(|| std::env::temp_dir().join(format!("duomp-try-{}", std::process::id())), PathBuf::from);
        fs::create_dir_all(&room).unwrap();
        save(&room, "host", HOSTS);
        save(&room, "friend", b"the friend's story");
        let start = |who: &str| {
            let home = room.join(format!("{}-home", if who == "host" { "host" } else { "friend" }));
            let mut c = Command::new("/proc/self/exe");
            c.arg(who).arg(&own).arg(&room).env("XDG_DATA_HOME", &home).env("XDG_CONFIG_HOME", &home);
            if std::env::var_os("TESTER_ROOM").is_some() {
                c.stdout(fs::File::create(room.join(format!("{who}.out"))).unwrap());
                c.stderr(fs::File::create(room.join(format!("{who}.err"))).unwrap());
                // The friend goes through the relay, if there is one; the host is found on its own port.
                if who == "host" { c.env_remove("DUOMP_JOIN_PORT"); }
            }
            c.spawn().unwrap()
        };
        let mut both = ["host", "friend"].map(start);
        let good = both.iter_mut().map(|p| p.wait().unwrap().success()).fold(true, |a, b| a && b);
        let good = good && start("again").wait().unwrap().success();
        if std::env::var_os("TESTER_ROOM").is_none() {
            let _ = fs::remove_dir_all(&room);
        }
        println!("TESTER both: {}", if good { "all good" } else { "FAILED" });
        std::process::exit((!good).into());
    }
}
