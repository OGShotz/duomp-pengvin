use super::{Code, DATA, Site, is_in, jump};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed, Ordering::SeqCst, fence};
use std::time::{Duration, Instant};

const STEP: usize = 82;
pub(super) const CHANGING: usize = 0x8C8;
const _: () = assert!(CHANGING >= super::tasks::GIVING + 4 && CHANGING % 4 == 0 && CHANGING + 4 <= super::LOCKS);
pub(super) const TICKS: u32 = 8_000_000;
const BUDGET: Duration = Duration::from_millis(8);

const STEP_IS: [u8; 16] = [0xC5, 0xF8, 0x28, 0xF1, 0xC5, 0xFA, 0x11, 0x81, 0x2C, 0x0C, 2, 0, 0x48, 0x83, 0xC1, 0x28];
fn wait(c: &mut Code, data: usize, n: usize) {
    c.put(&[0x48, 0xB9]).put(&(data + CHANGING).to_le_bytes()).put(&[0x0F, 0xAE, 0xF0]); // mov rcx, changing; mfence
    c.put(&[0x8B, 0x01, 0x85, 0xC0]); // mov eax, [rcx]; test eax, eax
    let nobody = c.hop(0x74);
    c.put(&[0x65, 0x3B, 0x04, 0x25, 0x48, 0, 0, 0]); // cmp eax, gs:[48h]: this very thread, which would wait for itself
    let me = c.hop(0x74);
    c.count(data, n);
    const NOW: [u8; 9] = [0x0F, 0x31, 0x48, 0xC1, 0xE2, 0x20, 0x48, 0x09, 0xD0]; // rdtsc; shl rdx, 20h; or rax, rdx
    c.put(&NOW).put(&[0x48, 0x8D, 0x98]).put(&TICKS.to_le_bytes()); // lea rbx, [rax+TICKS]
    let again = c.0.len();
    c.put(&[0xF3, 0x90, 0x83, 0x39, 0]); // pause; cmp dword [rcx], 0
    let done = c.hop(0x74);
    c.put(&NOW).put(&[0x48, 0x39, 0xD8]); // cmp rax, rbx
    let far = again as i64 - (c.0.len() as i64 + 2);
    c.put(&[0x72, far as i8 as u8]); // jb again
    [nobody, me, done].into_iter().for_each(|h| c.land(h));
}
fn step(data: usize, back: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&STEP_IS);
    c.put(&[0x9C, 0x50, 0x51, 0x52, 0x53]); // pushfq; push rax, rcx, rdx, rbx
    c.put(&[0xC6, 0x86]).put(&0x2_0C34u32.to_le_bytes()).put(&[1]); // mov byte [rsi+20C34h], 1: the game's own, a little early
    wait(&mut c, data, STEP);
    c.put(&[0x5B, 0x5A, 0x59, 0x58, 0x9D]).put(&jump(back)); // pop rbx, rdx, rcx, rax; popfq
    c.0
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let at = b + 0xAC_6A37;
    let site = Site { at, expect: &STEP_IS, code: step(data, at + STEP_IS.len()), out: Vec::new(), framed: 0 };
    vec![
        site.out(b + 0xAC_6A4C, &[0xC6, 0x86, 0x34, 0x0C, 2, 0, 1])
            .out(b + 0xAC_6AD5, &[0xC6, 0x86, 0x34, 0x0C, 2, 0, 0]),
    ]
}

pub fn changes(name: &str) -> bool {
    matches!(
        name,
        "SET_ENTITY_COORDS_NO_OFFSET" | "SET_PED_CAN_RAGDOLL" | "SET_PED_INTO_VEHICLE" | "RESURRECT_PED" | "GET_CLOSEST_OBJECT_OF_TYPE"
            | "SET_ENTITY_NO_COLLISION_ENTITY" | "SET_ENTITY_COLLISION" | "FREEZE_ENTITY_POSITION" | "ACTIVATE_PHYSICS" | "SET_BOAT_ANCHOR"
            | "SET_ENTITY_HEADING" | "SET_ENTITY_ROTATION" | "SET_ENTITY_VELOCITY" | "SET_ENTITY_ANGULAR_VELOCITY" | "SET_VEHICLE_FORWARD_SPEED"
            | "DELETE_PED" | "DELETE_VEHICLE" | "DELETE_OBJECT" | "CLEAR_AREA" | "VI_CREATE_OBJECT_ASYNC" | "VI_COOP_REQUEST_PED_REMOVAL_CONTEXT"
            | "TASK_WARP_PED_INTO_VEHICLE" | "TASK_LEAVE_VEHICLE" | "REVIVE_INJURED_PED"
            | "FORCE_ROOM_FOR_ENTITY" | "CLEAR_ROOM_FOR_ENTITY" | "SET_CURRENT_PED_WEAPON"
            | "APPLY_DAMAGE_TO_PED" | "ADD_EXPLOSION" | "SET_VEHICLE_FIXED" | "SET_VEHICLE_TYRE_BURST" | "SET_VEHICLE_DOOR_BROKEN" | "REMOVE_VEHICLE_WINDOW"
    )
}

static WAITED: AtomicU32 = AtomicU32::new(0);
static AHEAD: AtomicU32 = AtomicU32::new(0);
static LONGEST: AtomicU32 = AtomicU32::new(0);
static SPENT: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

pub fn line() -> String {
    format!("{} calls waited for it (most {:.1} ms), {} went ahead", WAITED.load(Relaxed), LONGEST.load(Relaxed) as f32 / 1000.0, AHEAD.load(Relaxed))
}

/// In which frame it was last waited for in vain, and in how many without one that went well between them.
static STUCK: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
const FOR_GOOD: u32 = 30;
/// Whether somebody counted as busy never comes out again: their thread broke off in there. In a crowd some are busy
/// for longer than one waits, and to forget those would let things be moved under their hands.
fn stuck(was: &[AtomicU32; 2], frame: u32, clear: bool, in_vain: bool) -> bool {
    if clear {
        was[1].store(0, Relaxed);
    } else if in_vain && was[0].swap(frame, Relaxed) != frame && was[1].fetch_add(1, Relaxed) + 1 >= FOR_GOOD {
        was[1].store(0, Relaxed);
        return true;
    }
    false
}

pub struct Turn {
    word: Option<&'static AtomicU32>,
    pub clear: bool,
}
impl Drop for Turn {
    fn drop(&mut self) {
        if let Some(word) = self.word {
            word.store(0, SeqCst);
        }
    }
}

pub fn turn() -> Turn {
    turn_with(true)
}
pub fn turn_events() -> Turn {
    turn_with(false)
}
fn turn_with(steps: bool) -> Turn {
    let data = DATA.load(Relaxed);
    // SAFETY: our own page, there until the game ends, on a border of four.
    let word = (data != 0 && (is_in(STEP) || super::events::heeded())).then(|| unsafe { &*((data + CHANGING) as *const AtomicU32) });
    let frame = crate::game::FRAME.load(Relaxed);
    if SPENT[0].swap(frame, Relaxed) != frame {
        SPENT[1].store(0, Relaxed);
    }
    let left = BUDGET.saturating_sub(Duration::from_micros(SPENT[1].load(Relaxed).into()));
    let at_it = || {
        if word.is_some() {
            // SAFETY: as above.
            unsafe { &*((data + super::events::GAVE_UP) as *const AtomicU32) }.store(0, SeqCst);
        }
        super::events::at_work(steps)
    };
    // SAFETY: a plain question.
    let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let (turn, waited) = take(word, me, left, at_it, || steps && crate::world::physics_at_work());
    // A turn for events doesn't look at everyone, so that it went well says nothing of those it left out.
    let clear = turn.clear && (steps || !super::events::at_work(true));
    if stuck(&STUCK, frame, clear, waited.is_some_and(|w| w >= BUDGET / 2) && super::events::at_work(true)) {
        super::events::forget();
    }
    if let Some(waited) = waited {
        let us = waited.as_micros().min(1_000_000) as u32;
        SPENT[1].fetch_add(us, Relaxed);
        LONGEST.fetch_max(us, Relaxed);
        WAITED.fetch_add(1, Relaxed);
        AHEAD.fetch_add((!turn.clear).into(), Relaxed);
    }
    turn
}

pub(super) fn take(word: Option<&'static AtomicU32>, me: u32, most: Duration, at_it: impl Fn() -> bool, at_work: impl Fn() -> bool) -> (Turn, Option<Duration>) {
    let mut since: Option<Instant> = None;
    loop {
        if let Some(word) = word {
            word.store(me, SeqCst);
        }
        fence(SeqCst);
        while at_it() {
            if since.get_or_insert_with(Instant::now).elapsed() >= most {
                drop(Turn { word, clear: false });
                return (Turn { word: None, clear: false }, since.map(|s| s.elapsed()));
            }
            std::thread::yield_now();
        }
        if !at_work() {
            return (Turn { word, clear: true }, since.map(|s| s.elapsed()));
        }
        if let Some(word) = word {
            word.store(0, SeqCst);
        }
        let since = *since.get_or_insert_with(Instant::now);
        while at_work() {
            if since.elapsed() >= most {
                return (Turn { word: None, clear: false }, Some(since.elapsed()));
            }
            std::thread::yield_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::more::tests::{RCX, RSI, RSP, Rig, WAY, alike, at};
    use super::super::tests::{counted, made};
    use super::super::NAMES;
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    fn word(data: usize) -> &'static AtomicU32 {
        // SAFETY: a page `made` handed over, kept.
        unsafe { &*((data + CHANGING) as *const AtomicU32) }
    }
    #[test]
    fn only_who_never_comes_out_again_is_forgotten() {
        let was = [const { AtomicU32::new(0) }; 2];
        // A crowd: waited for in vain in most frames, but now and then nobody is in there.
        assert!(!(1..500).any(|f| stuck(&was, f, f % 20 == 0, true)));
        // Several calls in one frame are one, and one that goes ahead without waiting says nothing.
        assert!(!(0..100).any(|_| stuck(&was, 500, false, true)) && !(600..700).any(|f| stuck(&was, f, false, false)));
        assert!(!stuck(&was, 699, true, true));
        let all: Vec<u32> = (700..740).filter(|f| stuck(&was, *f, false, true)).collect();
        assert_eq!(all.len(), 1, "{all:?}");
    }

    fn physics() -> Vec<u64> {
        std::hint::black_box(vec![0u64; 0x2_0C40 / 8])
    }
    fn on(p: &[u64]) -> u8 {
        // SAFETY: inside it.
        unsafe { (at(p) as *const u8).add(0x2_0C34).read_volatile() }
    }

    #[test]
    fn a_step_begins_at_once_when_nobody_changes_the_world() {
        let rig = Rig::new();
        let (code, data) = made(|d| step(d, rig.way(1)));
        // SAFETY: a plain question.
        let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        for who in [0, me] {
            word(data).store(who, SeqCst);
            let p = physics();
            let regs = [(RCX, at(&p)), (RSI, at(&p))];
            let theirs = rig.run(rig.games(&STEP_IS), &regs);
            assert_eq!(on(&p), 0);
            let ours = rig.run(code, &regs);
            alike(&ours, &theirs, &[]);
            assert_eq!((ours[WAY], ours[RSP], ours[RCX], ours[RSI]), (1, theirs[RSP], at(&p) + 0x28, at(&p)));
            assert_eq!((on(&p), counted(data, STEP), word(data).load(SeqCst)), (1, 0, who));
        }
    }

    #[test]
    fn a_step_waits_for_a_change_but_not_for_ever() {
        let rig = Rig::new();
        let (code, data) = made(|d| step(d, rig.way(1)));
        let p = physics();
        let regs = [(RCX, at(&p)), (RSI, at(&p))];
        word(data).store(u32::MAX, SeqCst);
        let began = Instant::now();
        let ours = rig.run(code, &regs);
        let took = began.elapsed();
        assert!(took >= Duration::from_micros(500) && took < Duration::from_secs(2), "{took:?}");
        assert_eq!((ours[WAY], on(&p), counted(data, STEP)), (1, 1, 1));
        alike(&ours, &rig.run(rig.games(&STEP_IS), &regs), &[]);
        let quick = (0..20).map(|_| {
            word(data).store(u32::MAX, SeqCst);
            let (before, ready) = (counted(data, STEP), AtomicBool::new(false));
            std::thread::scope(|s| {
                // The change ends while the step waits for it, and a thread that begins late, as on a small and
                // busy machine, does not make it end only after the step has stopped waiting.
                s.spawn(|| {
                    ready.store(true, SeqCst);
                    while counted(data, STEP) == before {
                        std::hint::spin_loop();
                    }
                    word(data).store(0, SeqCst);
                });
                while !ready.load(SeqCst) {
                    std::thread::yield_now();
                }
                let began = Instant::now();
                rig.run(code, &regs);
                began.elapsed()
            })
        });
        assert!(quick.min().unwrap() < took);
    }

    #[test]
    fn a_change_and_a_step_are_never_on_at_once() {
        static WORD: AtomicU32 = AtomicU32::new(0);
        static ON: AtomicBool = AtomicBool::new(false);
        static IN: AtomicBool = AtomicBool::new(false);
        static BOTH: AtomicU32 = AtomicU32::new(0);
        static STEPS: AtomicU32 = AtomicU32::new(0);
        let end = Arc::new(AtomicBool::new(false));
        let stop = end.clone();
        let steps = std::thread::spawn(move || {
            while !stop.load(SeqCst) {
                ON.store(true, SeqCst);
                fence(SeqCst);
                while WORD.load(SeqCst) != 0 {
                    std::hint::spin_loop();
                }
                (0..50).for_each(|_| {
                    BOTH.fetch_add(IN.load(SeqCst).into(), SeqCst);
                });
                ON.store(false, SeqCst);
                STEPS.fetch_add(1, SeqCst);
                std::thread::yield_now();
            }
        });
        let mut waited = 0;
        let began = Instant::now();
        // On a small and busy machine the other thread may begin long after this one.
        while began.elapsed() < Duration::from_millis(200) || STEPS.load(SeqCst) == 0 && began.elapsed() < Duration::from_secs(20) {
            let (turn, w) = take(Some(&WORD), 7, Duration::from_secs(20), || false, || ON.load(SeqCst));
            assert!(turn.clear);
            IN.store(true, SeqCst);
            BOTH.fetch_add(ON.load(SeqCst) as u32 * u32::from(WORD.load(SeqCst) == 0), SeqCst);
            IN.store(false, SeqCst);
            waited += u32::from(w.is_some());
        }
        end.store(true, SeqCst);
        steps.join().unwrap();
        assert!(STEPS.load(SeqCst) > 0);
        assert_eq!((BOTH.load(SeqCst), WORD.load(SeqCst)), (0, 0), "{waited} waited");
    }

    #[test]
    fn a_change_goes_ahead_when_the_step_does_not_end() {
        static WORD: AtomicU32 = AtomicU32::new(0);
        let (turn, waited) = take(Some(&WORD), 7, Duration::from_millis(5), || false, || true);
        assert!(!turn.clear && waited.unwrap() >= Duration::from_millis(5));
        assert_eq!(WORD.load(SeqCst), 0);
        let (turn, waited) = take(Some(&WORD), 7, Duration::from_millis(5), || true, || false);
        assert!(!turn.clear && waited.unwrap() >= Duration::from_millis(5) && WORD.load(SeqCst) == 0);
        assert!(take(None, 7, Duration::ZERO, || false, || true).1.unwrap() < Duration::from_millis(5));
        let (turn, waited) = take(Some(&WORD), 7, Duration::ZERO, || false, || false);
        assert_eq!((turn.clear, waited, WORD.load(SeqCst)), (true, None, 7));
        drop(turn);
        assert_eq!(WORD.load(SeqCst), 0);
        let r = std::panic::catch_unwind(|| {
            let _turn = take(Some(&WORD), 7, Duration::ZERO, || false, || false);
            panic!("on purpose");
        });
        assert!(r.is_err() && WORD.load(SeqCst) == 0);
    }

    #[test]
    fn what_gives_pairs_back_is_kept_out_and_questions_are_not() {
        for name in ["SET_ENTITY_COORDS_NO_OFFSET", "SET_PED_CAN_RAGDOLL", "SET_PED_INTO_VEHICLE", "RESURRECT_PED", "DELETE_VEHICLE", "DELETE_PED"] {
            assert!(changes(name), "{name}");
        }
        for name in ["DOES_ENTITY_EXIST", "GET_ENTITY_COORDS", "UI_DRAW_TEXT", "GET_FRAME_COUNT"] {
            assert!(!changes(name), "{name}");
        }
    }

    #[test]
    fn the_steps_place_is_in_the_order_of_its_name() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        assert_eq!((all[STEP].at, NAMES[STEP]), (0x1_40AC_6A37, "step held back"));
    }
}
