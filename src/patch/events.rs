use super::{Code, DATA, INSIDE, Site, is_in, jump, step};
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};

const BEGINS: usize = 97;
const ENDS: usize = 98;
pub(super) const AT_THEM: usize = 0x8CC;
const _: () = assert!(AT_THEM >= step::CHANGING + 4 && AT_THEM + 4 <= super::LOCKS);

#[derive(Clone, Copy)]
pub(super) struct Turns {
    pub begins: usize,
    pub ends: usize,
    pub at: usize,
    pub whole: bool,
}
const TURNS: Turns = Turns { begins: BEGINS, ends: ENDS, at: AT_THEM, whole: false };
pub(super) const GAVE_UP: usize = 0x8DC;
const _: () = assert!(GAVE_UP + 4 <= super::LOCKS);
const ALL: [Turns; 6] = [super::rounds::TURNS[0], super::rounds::TURNS[1], super::rounds::TURNS[2], TURNS, super::trees::TURNS, super::contacts::TURNS];

pub(super) fn with(n: usize) -> &'static [usize] {
    const fn pair(i: usize) -> [usize; 2] {
        [ALL[i].begins, ALL[i].ends]
    }
    const PAIRS: [[usize; 2]; 6] = [pair(0), pair(1), pair(2), pair(3), pair(4), pair(5)];
    PAIRS.iter().find(|p| p.contains(&n)).map_or(&[], |p| p)
}

const BEGINS_IS: [u8; 19] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD8, 0, 0, 0];
/// Which of the 64 places is this thread's: mov eax, gs:[48h]; mov edx, eax; shr edx, 2; and edx, 3Fh.
#[cfg(not(target_os = "linux"))]
const SLOT: [u8; 16] = [0x65, 0x8B, 0x04, 0x25, 0x48, 0, 0, 0, 0x89, 0xC2, 0xC1, 0xEA, 2, 0x83, 0xE2, 0x3F];
/// Linux: threads are numbered one after the other, not in fours, so nothing is shifted out (a nop instead): those
/// made together would have one place among them.
#[cfg(target_os = "linux")]
const SLOT: [u8; 16] = [0x65, 0x8B, 0x04, 0x25, 0x48, 0, 0, 0, 0x89, 0xC2, 0x0F, 0x1F, 0, 0x83, 0xE2, 0x3F];
pub(super) fn begins(data: usize, turns: Turns, is: &[u8], back: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x9C, 0x50, 0x51, 0x52, 0x53]); // pushfq; push rax, rcx, rdx, rbx
    c.put(&[0x48, 0xB9]).put(&data.to_le_bytes()); // mov rcx, data
    let disp = |at: usize| (at as u32).to_le_bytes();
    const POPS: [u8; 5] = [0x5B, 0x5A, 0x59, 0x58, 0x9D]; // pop rbx, rdx, rcx, rax; popfq
    c.put(&SLOT).put(&[0x39, 0x84, 0x91]).put(&disp(INSIDE)); // cmp [rcx+rdx*4+inside], eax
    let other = c.hop(0x75);
    c.put(&[0xF0, 0xFF, 0x81]).put(&disp(turns.at)); // lock inc dword [rcx+at]
    c.put(&POPS).put(is).put(&jump(back));
    c.land(other);
    let again = c.0.len();
    c.put(&[0x31, 0xDB]); // xor ebx, ebx: each of our calls is waited for by itself
    c.put(&[0xF0, 0xFF, 0x81]).put(&disp(turns.at)); // lock inc dword [rcx+at]
    c.put(&[0x8B, 0x81]).put(&disp(step::CHANGING)).put(&[0x85, 0xC0]); // mov eax, [rcx+changing]; test eax, eax
    let nobody = c.hop(0x74);
    c.put(&[0x65, 0x3B, 0x04, 0x25, 0x48, 0, 0, 0]); // cmp eax, gs:[48h]: this very thread, which would wait for itself
    let me = c.hop(0x74);
    c.put(&[0xF0, 0xFF, 0x89]).put(&disp(turns.at)); // lock dec dword [rcx+at]
    const NOW: [u8; 9] = [0x0F, 0x31, 0x48, 0xC1, 0xE2, 0x20, 0x48, 0x09, 0xD0]; // rdtsc; shl rdx, 20h; or rax, rdx
    c.put(&[0x48, 0x85, 0xDB]); // test rbx, rbx
    let waited = c.hop(0x75);
    c.counted(turns.begins);
    c.put(&NOW).put(&[0x48, 0x8D, 0x98]).put(&step::TICKS.to_le_bytes()); // lea rbx, [rax+TICKS]
    c.land(waited);
    let still = c.0.len();
    c.put(&[0xF3, 0x90, 0x83, 0xB9]).put(&disp(GAVE_UP)).put(&[0]); // pause; cmp dword [rcx+gave up], 0
    let others = c.hop(0x75);
    c.put(&NOW).put(&[0x48, 0x39, 0xD8]); // cmp rax, rbx
    let enough = c.hop(0x73);
    c.put(&[0x83, 0xB9]).put(&disp(step::CHANGING)).put(&[0]); // cmp dword [rcx+changing], 0
    let far = |c: &Code, to: usize| (to as i64 - (c.0.len() as i64 + 2)) as i8 as u8;
    let back_to = far(&c, still);
    c.put(&[0x75, back_to]); // jne still
    let back_to = far(&c, again);
    c.put(&[0xEB, back_to]);
    c.land(enough);
    c.put(&[0xC7, 0x81]).put(&disp(GAVE_UP)).put(&1u32.to_le_bytes()); // mov dword [rcx+gave up], 1
    c.land(others);
    c.put(&[0xF0, 0xFF, 0x81]).put(&disp(turns.at)); // lock inc dword [rcx+at]: it goes ahead
    c.land(nobody);
    c.land(me);
    if turns.whole {
        c.put(&SLOT).put(&[0x89, 0x84, 0x91]).put(&disp(INSIDE)); // mov [rcx+rdx*4+inside], eax
    }
    c.put(&POPS).put(is).put(&jump(back));
    c.0
}

const ENDS_IS: [u8; 15] = [0x48, 0x8D, 0x88, 0xB0, 1, 0, 0, 0x31, 0xD2, 0x41, 0xB0, 1, 0x48, 0x89, 0xC7];
pub(super) fn ends(data: usize, turns: Turns, is: &[u8], back: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    if turns.whole {
        let inside = (INSIDE as u32).to_le_bytes();
        c.put(&[0x50, 0x52, 0x48, 0xB9]).put(&data.to_le_bytes()); // push rax, rdx; mov rcx, data
        c.put(&SLOT).put(&[0x39, 0x84, 0x91]).put(&inside); // cmp [rcx+rdx*4+inside], eax
        let other = c.hop(0x75);
        c.put(&[0xC7, 0x84, 0x91]).put(&inside).put(&[0; 4]); // mov dword [rcx+rdx*4+inside], 0
        c.land(other);
        c.put(&[0x5A, 0x58]); // pop rdx, rax
    }
    c.put(&[0x50, 0x52, 0x48, 0xB9]).put(&(data + turns.at).to_le_bytes()).put(&[0x8B, 0x01]); // push rax, rdx; mov rcx, at them; mov eax, [rcx]
    let again = c.0.len();
    c.put(&[0x85, 0xC0]); // test eax, eax
    let none = c.hop(0x7E);
    c.put(&[0x8D, 0x50, 0xFF, 0xF0, 0x0F, 0xB1, 0x11]); // lea edx, [rax-1]; lock cmpxchg [rcx], edx: never below none, whoever sets it to none meanwhile
    c.put(&[0x75, (again as i64 - (c.0.len() as i64 + 2)) as i8 as u8]); // jne again
    c.land(none);
    c.put(&[0x5A, 0x58]).put(is).put(&jump(back)); // pop rdx, rax
    c.0
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let site = |at: usize, expect: &'static [u8], code: Vec<u8>| Site { at: b + at, expect, code, out: Vec::new(), framed: 0 };
    const CALLS: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0xE8, 0x02, 0x04, 0, 0];
    vec![
        site(0xA7_6B40, &BEGINS_IS, begins(data, TURNS, &BEGINS_IS, b + 0xA7_6B53)).out(b + 0xA7_6730, CALLS),
        site(0xA7_674D, &ENDS_IS, ends(data, TURNS, &ENDS_IS, b + 0xA7_675C)).out(b + 0xA7_6730, CALLS),
    ]
}

fn counts(moves: bool) -> impl Iterator<Item = &'static AtomicI32> {
    let data = DATA.load(SeqCst);
    // SAFETY: our own page, there until the game ends, on a border of four.
    ALL.into_iter().take(ALL.len() - usize::from(!moves)).filter(move |t| data != 0 && is_in(t.begins) && is_in(t.ends)).map(move |t| unsafe { &*((data + t.at) as *const AtomicI32) })
}
pub fn heeded() -> bool {
    counts(true).next().is_some()
}
pub fn at_work(moves: bool) -> bool {
    counts(moves).any(|n| n.load(SeqCst) > 0)
}
pub fn forget() {
    counts(true).for_each(|n| n.store(0, SeqCst));
}

pub fn deletes(name: &str) -> bool {
    ["TASK_", "_TASK_", "CLEAR_PED_", "FORCE_PED_", "SET_PED_TO_"].iter().any(|s| name.starts_with(s))
        || matches!(name, "SET_BLOCKING_OF_NON_TEMPORARY_EVENTS" | "SET_PED_KEEP_TASK" | "MAKE_PED_RELOAD"
            | "SET_ENTITY_HEALTH" | "SHOOT_SINGLE_BULLET_BETWEEN_COORDS_IGNORE_ENTITY")
        || step::changes(name)
}

#[cfg(test)]
mod tests {
    use super::super::NAMES;
    use super::super::more::tests::{RAX, RCX, RSP, Rig, WAY, alike, at};
    use super::super::tests::{as_a_thread_of_the_game, counted, made, thing};
    use super::*;
    use std::sync::atomic::AtomicU32;

    fn at_them(data: usize, turns: Turns) -> &'static AtomicI32 {
        // SAFETY: a page `made` handed over, kept.
        unsafe { &*((data + turns.at) as *const AtomicI32) }
    }
    fn changing(data: usize) -> &'static AtomicU32 {
        // SAFETY: as above.
        unsafe { &*((data + step::CHANGING) as *const AtomicU32) }
    }

    #[test]
    fn it_says_when_it_is_at_them_and_changes_nothing_else() {
        says_when_it_begins(TURNS, &BEGINS_IS);
        for turns in &ALL {
            says_when_it_begins(*turns, super::super::sites(0x1_4000_0000, 0x5000)[turns.begins].expect);
        }
    }
    fn says_when_it_begins(turns: Turns, is: &[u8]) {
        let rig = Rig::new();
        let (code, data) = made(|d| begins(d, turns, is, rig.way(1)));
        let who = thing(&[]);
        let with = thing(&[(0, at(&who))]);
        let with = [(RCX, at(&with))];
        let theirs = rig.run(rig.games(is), &with);
        let ours = rig.run(code, &with);
        alike(&ours, &theirs, &[]);
        assert_eq!((ours[WAY], ours[RSP]), (1, theirs[RSP]));
        assert_eq!((at_them(data, turns).load(SeqCst), counted(data, turns.begins)), (1, 0));
        leave(data);
        changing(data).store(u32::MAX, SeqCst);
        let began = std::time::Instant::now();
        alike(&rig.run(code, &with), &theirs, &[]);
        assert!(began.elapsed().as_micros() >= 500 && began.elapsed().as_secs() < 2);
        assert_eq!((at_them(data, turns).load(SeqCst), counted(data, turns.begins)), (2, 1));
        leave(data);
        assert_eq!(gave_up(data).load(SeqCst), 1);
        let quickest = (0..8).map(|_| {
            leave(data);
            let began = std::time::Instant::now();
            rig.run(code, &with);
            began.elapsed()
        }).min().unwrap();
        assert!(quickest.as_micros() < 500, "{quickest:?}");
        leave(data);
        gave_up(data).store(0, SeqCst);
        counts_from(data, turns.begins);
        // By itself it isn't kept waiting.
        // SAFETY: a plain question.
        changing(data).store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, SeqCst);
        rig.run(code, &with);
        assert_eq!(counted(data, turns.begins), 0);
    }
    fn gave_up(data: usize) -> &'static AtomicU32 {
        // SAFETY: as above.
        unsafe { &*((data + GAVE_UP) as *const AtomicU32) }
    }
    fn counts_from(data: usize, n: usize) {
        // SAFETY: as above.
        unsafe { ((data + super::super::COUNTS + n * 4) as *mut u32).write_volatile(0) }
    }
    fn inside(data: usize) -> &'static [AtomicU32; 64] {
        // SAFETY: as above.
        unsafe { &*((data + INSIDE) as *const [AtomicU32; 64]) }
    }
    fn leave(data: usize) {
        inside(data).iter().for_each(|i| i.store(0, SeqCst));
    }

    #[test]
    fn whoever_is_in_a_round_does_not_wait_at_what_is_inside_of_it() {
        const RET: &[u8] = &[0xC3];
        let round = super::super::rounds::TURNS[0];
        let parts = |d: usize| [begins(d, round, RET, 0), ends(d, round, RET, 0), begins(d, TURNS, RET, 0), ends(d, TURNS, RET, 0)];
        let sizes = parts(0).map(|p| p.len());
        let (code, data) = made(|d| parts(d).concat());
        // SAFETY: the code just made, which keeps every register but rcx and comes back with `ret`.
        let f: [extern "win64" fn(); 4] = std::array::from_fn(|i| unsafe { std::mem::transmute::<usize, extern "win64" fn()>(code + sizes[..i].iter().sum::<usize>()) });
        let took = |f: extern "win64" fn()| {
            let began = std::time::Instant::now();
            f();
            began.elapsed().as_micros()
        };
        f[0]();
        assert_eq!(inside(data).iter().filter(|i| i.load(SeqCst) != 0).count(), 1);
        changing(data).store(u32::MAX, SeqCst);
        f[2](); // counted below, had it waited
        assert_eq!((at_them(data, round).load(SeqCst), at_them(data, TURNS).load(SeqCst), counted(data, BEGINS)), (1, 1, 0));
        f[3]();
        assert!(std::thread::spawn(move || { as_a_thread_of_the_game(); let t = took(f[2]); f[3](); t }).join().unwrap() >= 500);
        gave_up(data).store(0, SeqCst);
        f[1]();
        assert!(inside(data).iter().all(|i| i.load(SeqCst) == 0));
        assert_eq!((at_them(data, round).load(SeqCst), at_them(data, TURNS).load(SeqCst)), (0, 0));
        assert!(took(f[2]) >= 500);
    }

    #[test]
    fn it_says_when_it_is_done_and_never_goes_under_none() {
        let rig = Rig::new();
        let (code, data) = made(|d| ends(d, TURNS, &ENDS_IS, rig.way(1)));
        let theirs = rig.run(rig.games(&ENDS_IS), &[]);
        at_them(data, TURNS).store(2, SeqCst);
        for left in [1, 0, 0] {
            let ours = rig.run(code, &[]);
            alike(&ours, &theirs, &[]);
            assert_eq!((ours[WAY], ours[RCX], at_them(data, TURNS).load(SeqCst)), (1, ours[RAX] + 0x1B0, left));
        }
    }

    #[test]
    fn a_change_gets_its_turn_while_many_are_at_work_and_never_together_with_them() {
        static IN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        static END: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        static TOGETHER: AtomicU32 = AtomicU32::new(0);
        const RET: &[u8] = &[0xC3];
        let ends_at = begins(0, TURNS, RET, 0).len();
        let (code, data) = made(|d| [begins(d, TURNS, RET, 0), ends(d, TURNS, RET, 0)].concat());
        // SAFETY: the code just made, which keeps every register but rcx and comes back with `ret`.
        let [begin, end] = [code, code + ends_at].map(|c| unsafe { std::mem::transmute::<usize, extern "win64" fn()>(c) });
        // However it ends, the workers stop: left running after a failed assert they kept every core of a small
        // machine busy, and each test after this one that waits for a thread of its own failed with it (CI).
        struct Stop;
        impl Drop for Stop {
            fn drop(&mut self) {
                END.store(true, SeqCst);
            }
        }
        let stop = Stop;
        // One core each beside this thread's. With more workers than that, as on CI's four, one that is inside is
        // put off by others that spin while they wait, and the change finds nobody at work only by chance.
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1)).clamp(1, 6);
        let threads: Vec<_> = (0..workers).map(|_| std::thread::spawn(move || {
            as_a_thread_of_the_game();
            let mut n = 0u32;
            while !END.load(SeqCst) {
                begin();
                (0..200).for_each(|_| {
                    TOGETHER.fetch_add(IN.load(SeqCst).into(), SeqCst);
                });
                end();
                n += 1;
            }
            n
        })).collect();
        let (mut most, mut changes) = (std::time::Duration::ZERO, 0);
        let began = std::time::Instant::now();
        // The shortest sleep of Windows is 16 ms while nothing asks for a finer clock.
        while began.elapsed().as_millis() < 300 || changes <= 20 && began.elapsed().as_secs() < 10 {
            let (turn, waited) = step::take(Some(changing(data)), 7, std::time::Duration::from_secs(5), || {
                gave_up(data).store(0, SeqCst);
                at_them(data, TURNS).load(SeqCst) > 0
            }, || false);
            assert!(turn.clear);
            IN.store(true, SeqCst);
            std::hint::spin_loop();
            IN.store(false, SeqCst);
            drop(turn);
            most = most.max(waited.unwrap_or_default());
            changes += 1;
            std::thread::sleep(std::time::Duration::from_micros(100));
        }
        drop(stop);
        let done: u32 = threads.into_iter().map(|t| t.join().unwrap()).sum();
        println!("{changes} changes, the longest wait {most:?}, {done} pieces of work, {} waited", counted(data, BEGINS));
        assert_eq!((TOGETHER.load(SeqCst), at_them(data, TURNS).load(SeqCst)), (0, 0));
        assert!(changes > 20 && done > 0, "{changes} changes, {done} pieces of work");
    }

    #[test]
    fn what_deletes_events_is_kept_out_and_questions_are_not() {
        for name in ["SET_PED_INTO_VEHICLE", "SET_ENTITY_COORDS_NO_OFFSET", "RESURRECT_PED", "TASK_LEAVE_VEHICLE", "_TASK_INTIMIDATED_2", "CLEAR_PED_TASKS", "DELETE_PED", "SET_ENTITY_HEALTH"] {
            assert!(deletes(name), "{name}");
        }
        for name in ["GET_IS_TASK_ACTIVE", "IS_PED_IN_ANY_VEHICLE", "GET_ENTITY_COORDS", "PLAYER_PED_ID", "SET_ENTITY_VELOCITY_X"] {
            assert!(!deletes(name), "{name}");
        }
    }

    #[test]
    fn the_places_are_in_the_order_of_their_names_and_go_in_together() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        assert_eq!((all[BEGINS].at, NAMES[BEGINS]), (0x1_40A7_6B40, "events begun"));
        assert_eq!((all[ENDS].at, NAMES[ENDS]), (0x1_40A7_674D, "events done"));
        assert_eq!((with(BEGINS), with(ENDS), with(ENDS - 2).len()), (&[BEGINS, ENDS][..], &[BEGINS, ENDS][..], 0));
    }
}
