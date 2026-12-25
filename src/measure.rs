//! LOCAL MEASUREMENT ONLY (never committed): counts natives, memory reads, game-function calls, world lists and
//! allocations per frame, by caller (via #[track_caller]) and by spent.rs part. Writes to $DUOMP_MEASURE/<role>-<pid>.txt.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashMap;
use std::io::Write;
use std::panic::Location;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static TICK: Cell<bool> = const { Cell::new(false) };
}
pub const PARTS: usize = 8;
pub const PART_NAMES: [&str; PARTS] = ["cars", "people", "others", "doors", "rest", "sim-host", "sim-friend", "sim"];
pub static PART: AtomicU8 = AtomicU8::new(4);
static ALLOCS: [AtomicU64; PARTS] = [const { AtomicU64::new(0) }; PARTS];
static ABYTES: [AtomicU64; PARTS] = [const { AtomicU64::new(0) }; PARTS];
static OTHER_ALLOCS: AtomicU64 = AtomicU64::new(0);
static OTHER_BYTES: AtomicU64 = AtomicU64::new(0);
static TICK_N: AtomicU64 = AtomicU64::new(0);
const SAMPLE_EVERY: u64 = 16;

pub const NATIVE: u8 = 0;
pub const READ: u8 = 1;
pub const GAMEFN: u8 = 2;
pub const LIST: u8 = 3;
const KINDS: [&str; 4] = ["native", "read", "gamefn", "list"];

type Key = (u8, &'static str, &'static Location<'static>, u8);
struct Store {
    counts: HashMap<Key, (u64, u64)>,
    frames: u64,
    parts_us: [f64; 5],
    began: Option<Instant>,
    samples: Vec<(u8, std::backtrace::Backtrace)>,
    shims: Vec<(&'static str, std::backtrace::Backtrace)>,
    shim_n: u64,
    sim_at: Option<Instant>,
    seen: (u64, std::collections::HashSet<(&'static str, Vec<u64>)>),
    dups: HashMap<&'static str, (u64, u64)>,
    allocs0: [(u64, u64); PARTS],
    other0: (u64, u64),
}
static STORE: Mutex<Option<Store>> = Mutex::new(None);

fn guarded<T>(f: impl FnOnce() -> T) -> Option<T> {
    let was = BUSY.try_with(|b| b.replace(true)).ok()?;
    if was {
        return None;
    }
    let r = f();
    let _ = BUSY.try_with(|b| b.set(false));
    Some(r)
}

fn with_store<T>(f: impl FnOnce(&mut Store) -> T) -> Option<T> {
    guarded(|| {
        let mut s = STORE.lock().unwrap_or_else(|e| e.into_inner());
        let s = s.get_or_insert_with(|| Store { counts: HashMap::new(), frames: 0, parts_us: [0.0; 5], began: None, samples: Vec::new(), shims: Vec::new(), shim_n: 0, sim_at: None, seen: (u64::MAX, Default::default()), dups: HashMap::new(), allocs0: [(0, 0); PARTS], other0: (0, 0) });
        f(s)
    })
}

static FLAGS: AtomicU8 = AtomicU8::new(0);
fn flags() -> u8 {
    let f = FLAGS.load(Relaxed);
    if f != 0 {
        return f;
    }
    let Some(f) = guarded(|| 1 | if std::env::var_os("DUOMP_MEASURE").is_some() { 2 } else { 0 } | if std::env::var_os("DUOMP_MEASURE_NOSAMPLE").is_none() { 4 } else { 0 }) else { return 0 };
    FLAGS.store(f, Relaxed);
    f
}
pub fn enabled() -> bool {
    flags() & 2 != 0
}
fn sampling() -> bool {
    flags() & 4 != 0
}

pub fn count(kind: u8, name: &'static str, loc: &'static Location<'static>, bytes: u64) {
    if !enabled() {
        return;
    }
    let part = PART.load(Relaxed);
    with_store(|s| {
        let e = s.counts.entry((kind, name, loc, part)).or_default();
        e.0 += 1;
        e.1 += bytes;
        if loc.file().starts_with("/rustc") {
            s.shim_n += 1;
            if s.shim_n % 4 == 0 && s.shims.len() < 3000 {
                s.shims.push((name, std::backtrace::Backtrace::force_capture()));
            }
        }
    });
}

/// Same question with the same arguments asked again in the same frame.
pub fn dup(name: &'static str, args: &[u64]) {
    if !enabled() {
        return;
    }
    let getter = ["GET_", "IS_", "DOES_", "HAS_", "WAS_", "_IS_", "_GET_", "ARE_", "PLAYER_PED_ID"].iter().any(|p| name.starts_with(p));
    if !getter {
        return;
    }
    with_store(|s| {
        if s.seen.0 != s.frames {
            s.seen.0 = s.frames;
            s.seen.1.clear();
        }
        let again = !s.seen.1.insert((name, args.to_vec()));
        let d = s.dups.entry(name).or_default();
        d.0 += 1;
        d.1 += u64::from(again);
    });
}

pub fn set_tick(on: bool) {
    let _ = TICK.try_with(|t| t.set(on));
}

/// One frame of the game ended; `parts` is spent.rs's time of it in us.
pub fn frame(parts: &[f32; 5]) {
    if !enabled() {
        return;
    }
    let due = with_store(|s| {
        let now = Instant::now();
        let began = *s.began.get_or_insert(now);
        s.frames += 1;
        s.parts_us.iter_mut().zip(parts).for_each(|(a, b)| *a += f64::from(*b));
        let every = std::env::var("DUOMP_MEASURE_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(30.0);
        now.duration_since(began).as_secs_f64() >= every
    });
    if due == Some(true) {
        dump(None);
    }
}

pub fn sim_frame() {
    with_store(|s| s.frames += 1);
}
pub fn sim_begin(part: u8) {
    PART.store(part, Relaxed);
    with_store(|s| s.sim_at = Some(Instant::now()));
    set_tick(true);
}
pub fn sim_end() {
    set_tick(false);
    with_store(|s| {
        if let Some(a) = s.sim_at.take() {
            s.parts_us[4] += a.elapsed().as_secs_f64() * 1e6;
        }
    });
}
/// Run without counting allocations (the pretend game's own).
pub fn quiet<T>(f: impl FnOnce() -> T) -> T {
    let was = BUSY.try_with(|b| b.replace(true)).unwrap_or(true);
    let r = f();
    let _ = BUSY.try_with(|b| b.set(was));
    r
}

fn role() -> String {
    std::env::args().nth(1).filter(|a| a == "host" || a == "friend").unwrap_or_else(|| "proc".into())
}

/// Write what was counted since the last dump and start again.
pub fn dump(label: Option<&str>) {
    let Some(text) = with_store(|s| {
        let secs = s.began.map_or(0.0, |b| b.elapsed().as_secs_f64());
        let frames = s.frames.max(1) as f64;
        let mut out = String::new();
        use std::fmt::Write;
        let _ = writeln!(out, "=== window {} unix {} : {} frames in {secs:.1} s ({:.1} fps) ===", label.unwrap_or(""), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()), s.frames, s.frames as f64 / secs.max(1e-9));
        let us: Vec<String> = ["cars", "people", "others", "doors", "rest"].iter().zip(s.parts_us).map(|(n, t)| format!("{n} {:.1}", t / frames)).collect();
        let _ = writeln!(out, "spent us/frame: total {:.1}: {}", s.parts_us.iter().sum::<f64>() / frames, us.join(", "));
        // allocations
        let mut al = String::new();
        let mut tot = (0u64, 0u64);
        for p in 0..PARTS {
            let (c, b) = (ALLOCS[p].load(Relaxed), ABYTES[p].load(Relaxed));
            let (dc, db) = (c - s.allocs0[p].0, b - s.allocs0[p].1);
            s.allocs0[p] = (c, b);
            tot.0 += dc;
            tot.1 += db;
            if dc > 0 {
                let _ = write!(al, " {}: {:.1} allocs {:.0} B;", PART_NAMES[p], dc as f64 / frames, db as f64 / frames);
            }
        }
        let (oc, ob) = (OTHER_ALLOCS.load(Relaxed), OTHER_BYTES.load(Relaxed));
        let (doc, dob) = (oc - s.other0.0, ob - s.other0.1);
        s.other0 = (oc, ob);
        let _ = writeln!(out, "tick allocs/frame: {:.1} ({:.0} B);{al} other threads {:.1} allocs/frame {:.0} B/frame", tot.0 as f64 / frames, tot.1 as f64 / frames, doc as f64 / frames, dob as f64 / frames);
        // per kind
        for (k, kname) in KINDS.iter().enumerate() {
            let mut by_name: HashMap<&str, (u64, u64, HashMap<String, u64>)> = HashMap::new();
            for (key, (n, b)) in &s.counts {
                if key.0 as usize != k {
                    continue;
                }
                let e = by_name.entry(key.1).or_default();
                e.0 += n;
                e.1 += b;
                *e.2.entry(format!("{}:{}[{}]", key.2.file().trim_start_matches("src/"), key.2.line(), PART_NAMES[key.3 as usize])).or_default() += n;
            }
            let total: u64 = by_name.values().map(|v| v.0).sum();
            let tbytes: u64 = by_name.values().map(|v| v.1).sum();
            let _ = writeln!(out, "-- {kname}: {:.1} calls/frame, {:.0} bytes/frame, {} names", total as f64 / frames, tbytes as f64 / frames, by_name.len());
            let mut v: Vec<_> = by_name.into_iter().collect();
            v.sort_by(|a, b| b.1.0.cmp(&a.1.0));
            for (name, (n, b, callers)) in v.iter().take(60) {
                let mut c: Vec<_> = callers.iter().collect();
                c.sort_by(|a, b| b.1.cmp(a.1));
                let cs: Vec<String> = c.iter().take(10).map(|(l, m)| format!("{l} {:.2}", **m as f64 / frames)).collect();
                let bs = if *b > 0 { format!(" {:.0}B", *b as f64 / frames) } else { String::new() };
                let _ = writeln!(out, "  {:8.2}{bs} {name}  <= {}", *n as f64 / frames, cs.join(", "));
            }
            // per caller (all names)
            if k == NATIVE as usize {
                let mut by_caller: HashMap<String, u64> = HashMap::new();
                for (key, (n, _)) in &s.counts {
                    if key.0 as usize == k {
                        *by_caller.entry(format!("{}:{}", key.2.file().trim_start_matches("src/"), key.2.line())).or_default() += n;
                    }
                }
                let mut v: Vec<_> = by_caller.into_iter().collect();
                v.sort_by(|a, b| b.1.cmp(&a.1));
                let _ = writeln!(out, "  top native call sites:");
                for (l, n) in v.iter().take(40) {
                    let _ = writeln!(out, "    {:8.2} {l}", *n as f64 / frames);
                }
                let mut by_file: HashMap<&str, u64> = HashMap::new();
                for (key, (n, _)) in &s.counts {
                    if key.0 as usize == k {
                        *by_file.entry(key.2.file()).or_default() += n;
                    }
                }
                let mut v: Vec<_> = by_file.into_iter().collect();
                v.sort_by(|a, b| b.1.cmp(&a.1));
                let fs: Vec<String> = v.iter().take(20).map(|(f, n)| format!("{} {:.1}", f.trim_start_matches("src/"), *n as f64 / frames)).collect();
                let _ = writeln!(out, "  natives by file: {}", fs.join(", "));
            }
        }
        {
            let mut v: Vec<_> = s.dups.iter().filter(|d| d.1.1 > 0).collect();
            v.sort_by(|a, b| b.1.1.cmp(&a.1.1));
            let all: u64 = s.dups.values().map(|d| d.1).sum();
            let _ = writeln!(out, "-- repeats (same getter, same args, same frame): {:.1}/frame", all as f64 / frames);
            for (n, (t, d)) in v.iter().take(25) {
                let _ = writeln!(out, "  {:8.2} of {:8.2} {n}", *d as f64 / frames, *t as f64 / frames);
            }
            s.dups.clear();
        }
        let samples = std::mem::take(&mut s.samples);
        let shims = std::mem::take(&mut s.shims);
        let shim_scale = s.shim_n as f64 / shims.len().max(1) as f64 / frames;
        s.shim_n = 0;
        let sample_frames = (frames, tot.0 as f64 / frames, shim_scale);
        s.counts.clear();
        s.frames = 0;
        s.parts_us = [0.0; 5];
        s.began = Some(Instant::now());
        (out, (samples, shims), sample_frames)
    }) else {
        return;
    };
    let (out, samples, frames) = text;
    let Some(dir) = std::env::var_os("DUOMP_MEASURE") else { return };
    let path = std::path::Path::new(&dir).join(format!("{}-{}.txt", role(), std::process::id()));
    let label = label.map(str::to_owned);
    let job = move || {
        guarded(|| {
            let alloc_text = resolve(samples.0, frames.0, frames.1) + &resolve_shims(samples.1, frames.2);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                let _ = f.write_all(out.as_bytes());
                let _ = f.write_all(alloc_text.as_bytes());
            }
        });
        let _ = label;
    };
    if std::env::var_os("DUOMP_MEASURE_SYNC").is_some() {
        job();
    } else {
        let _ = std::thread::Builder::new().name("measure".into()).spawn(job);
    }
}

fn our_site(text: &str) -> Option<(String, String)> {
    let lines: Vec<&str> = text.lines().collect();
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        if let Some(at) = t.strip_prefix("at ") {
            let ours = (at.starts_with("./src/") || at.contains("/wm/src/")) && !at.contains("measure.rs") && !at.contains("src/game.rs") && !at.contains("src/world.rs") && !at.contains("pretend.rs");
            if ours {
                let func = lines[..i].iter().rev().find(|x| !x.trim().starts_with("at ")).map(|x| x.trim().split_once(": ").map_or(x.trim(), |s| s.1)).unwrap_or("?");
                let func = func.rsplit_once("::h").filter(|(_, h)| h.len() == 16).map_or(func, |s| s.0);
                let at = at.split("/wm/").last().unwrap_or(at).trim_start_matches("./");
                return Some((at.rsplit_once(':').map_or(at, |s| s.0).to_owned(), func.to_owned()));
            }
        }
    }
    None
}

fn resolve_shims(shims: Vec<(&'static str, std::backtrace::Backtrace)>, scale: f64) -> String {
    use std::fmt::Write;
    let mut by: HashMap<String, u64> = HashMap::new();
    for (name, bt) in shims {
        let (s, f) = our_site(&format!("{bt}")).unwrap_or_else(|| ("?".into(), "?".into()));
        *by.entry(format!("{name} <= {s} {f}")).or_default() += 1;
    }
    let mut out = String::new();
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    let _ = writeln!(out, "-- calls through fn-pointer shims, resolved (est. per frame):");
    for (k, c) in v.iter().take(30) {
        let _ = writeln!(out, "  {:7.2} {k}", *c as f64 * scale);
    }
    out
}

fn resolve(samples: Vec<(u8, std::backtrace::Backtrace)>, frames: f64, per_frame: f64) -> String {
    use std::fmt::Write;
    let n = samples.len();
    let mut by_site: HashMap<String, u64> = HashMap::new();
    let mut by_fn: HashMap<String, u64> = HashMap::new();
    for (part, bt) in samples {
        let text = format!("{bt}");
        let lines: Vec<&str> = text.lines().collect();
        let mut site = None;
        for (i, l) in lines.iter().enumerate() {
            let t = l.trim();
            if let Some(at) = t.strip_prefix("at ") {
                let ours = (at.starts_with("./src/") || at.contains("/wm/src/")) && !at.contains("measure.rs");
                if ours {
                    let func = lines[..i].iter().rev().find(|x| !x.trim().starts_with("at ")).map(|x| x.trim().split_once(": ").map_or(x.trim(), |s| s.1)).unwrap_or("?");
                    let func = func.rsplit_once("::h").filter(|(_, h)| h.len() == 16).map_or(func, |s| s.0);
                    site = Some((at.trim_start_matches("./").rsplit_once(':').map_or(at, |s| s.0).to_owned(), func.to_owned()));
                    break;
                }
            }
        }
        let (s, f) = site.unwrap_or_else(|| ("?".into(), "?".into()));
        *by_site.entry(format!("{s} [{}] {f}", PART_NAMES[part as usize])).or_default() += 1;
        *by_fn.entry(f).or_default() += 1;
    }
    let mut out = String::new();
    let scale = per_frame / n.max(1) as f64;
    let _ = frames;
    let _ = writeln!(out, "-- alloc samples ({n}, 1 in {SAMPLE_EVERY}; numbers are est. allocs/frame):");
    let mut v: Vec<_> = by_site.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, c) in v.iter().take(40) {
        let _ = writeln!(out, "  {:7.2} {k}", *c as f64 * scale);
    }
    let mut v: Vec<_> = by_fn.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    let _ = writeln!(out, "  by function:");
    for (k, c) in v.iter().take(30) {
        let _ = writeln!(out, "  {:7.2} {k}", *c as f64 * scale);
    }
    out
}

pub struct Counting;
fn note_alloc(size: usize) {
    if BUSY.try_with(|b| b.get()).unwrap_or(true) {
        return;
    }
    if TICK.try_with(|t| t.get()).unwrap_or(false) {
        let p = PART.load(Relaxed) as usize % PARTS;
        ALLOCS[p].fetch_add(1, Relaxed);
        ABYTES[p].fetch_add(size as u64, Relaxed);
        if enabled() && sampling() && TICK_N.fetch_add(1, Relaxed) % SAMPLE_EVERY == 0 {
            guarded(|| {
                let bt = std::backtrace::Backtrace::force_capture();
                let mut s = STORE.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(s) = s.as_mut()
                    && s.samples.len() < 20000
                {
                    s.samples.push((p as u8, bt));
                }
            });
        }
    } else {
        OTHER_ALLOCS.fetch_add(1, Relaxed);
        OTHER_BYTES.fetch_add(size as u64, Relaxed);
    }
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note_alloc(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note_alloc(l.size());
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        note_alloc(n);
        unsafe { System.realloc(p, l, n) }
    }
}
#[global_allocator]
static GLOBAL: Counting = Counting;

fn on_read(n: usize, loc: &'static Location<'static>) {
    count(READ, "ReadProcessMemory", loc, n as u64);
}
pub fn hook() {
    #[cfg(target_os = "linux")]
    if enabled() {
        let f: fn(usize, &'static Location<'static>) = on_read;
        windows_sys::Win32::System::Diagnostics::Debug::READ_HOOK.store(f as usize, Relaxed);
    }
}
