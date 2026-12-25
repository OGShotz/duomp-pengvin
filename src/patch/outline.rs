//! What someone's or a car's outline is, a box around each part, the game keeps for a second. Whoever asks after that
//! has it worked out anew, by any of its threads and without a lock: the old lists are freed and filled again. Two that
//! asked at once did that to one outline together, and one wrote into the list the other had just freed
//! (title+5243B02, 24 December 2026, 81 people and 46 cars around the player). One works it out now. The other waits for
//! it and takes what it made, which is as good as new.
use super::{Code, Site, jump, step};

const WORKS: usize = 131;
const DONE: usize = 132;
/// 32 places of two words: which outline is worked on, then by which thread and since when.
const PLACES: usize = 0x500;
const _: () = assert!(super::COUNTS + super::NAMES.len() * 4 <= PLACES && PLACES + 32 * 16 <= super::KEEP);

/// Time in parts of a million ticks. One held for 8000 of them, some 2.5 s, is never given back. A thread can stand
/// still for a third of a second when memory runs short, and what it had half made was read then.
const SINCE: u8 = 20;
const LOST: u32 = 8192;

/// r10 is the outline; leaves its place in rcx, and rdx changed.
fn place(c: &mut Code, data: usize) {
    c.put(&[0x48, 0xB9]).put(&(data + PLACES).to_le_bytes()); // mov rcx, places
    c.put(&[0x41, 0x69, 0xD2]).put(&0x9E37_79B1u32.to_le_bytes()); // imul edx, r10d, 9E3779B1h
    c.put(&[0xC1, 0xEA, 27, 0xC1, 0xE2, 4, 0x48, 0x01, 0xD1]); // shr edx, 27; shl edx, 4; add rcx, rdx
}

/// vmovups ymm0, [rdi+40h]; vmovups ymm1, [rdi+50h]; lea r8, [rsp+30h]: right before it is worked out.
const WORKS_IS: [u8; 15] = [0xC5, 0xFC, 0x10, 0x47, 0x40, 0xC5, 0xFC, 0x10, 0x4F, 0x50, 0x4C, 0x8D, 0x44, 0x24, 0x30];
fn works(data: usize, back: usize, made: usize) -> Vec<u8> {
    const NOW: [u8; 9] = [0x0F, 0x31, 0x48, 0xC1, 0xE2, 0x20, 0x48, 0x09, 0xD0]; // rdtsc; shl rdx, 20h; or rax, rdx
    let mut c = Code(Vec::new());
    c.put(&[0x50, 0x4C, 0x8D, 0x56, 0x70]); // push rax; lea r10, [rsi+70h]
    place(&mut c, data);
    c.put(&[0x45, 0x31, 0xDB]); // xor r11d, r11d: until when it waits
    let again = c.0.len();
    c.put(&[0x31, 0xC0, 0xF0, 0x4C, 0x0F, 0xB1, 0x11]); // xor eax, eax; lock cmpxchg [rcx], r10
    let mine = c.0.len() + 2;
    c.put(&[0x0F, 0x84, 0, 0, 0, 0]); // je mine
    // This very thread holds it, for the outline it was asked for in the middle of another: it would wait for itself.
    c.put(&[0x65, 0x8B, 0x14, 0x25, 0x48, 0, 0, 0, 0x39, 0x51, 8]); // mov edx, gs:[48h]; cmp [rcx+8], edx
    let own = c.0.len() + 2;
    c.put(&[0x0F, 0x84, 0, 0, 0, 0]); // je own
    c.put(&[0x49, 0x89, 0xC1, 0x4D, 0x85, 0xDB]); // mov r9, rax; test r11, r11
    let waited = c.hop(0x75);
    c.count(data, WORKS);
    c.put(&NOW).put(&[0x4C, 0x8D, 0x98]).put(&step::TICKS.to_le_bytes()); // lea r11, [rax+TICKS]
    c.land(waited);
    let still = c.0.len();
    c.put(&[0xF3, 0x90, 0x4C, 0x39, 0x09]); // pause; cmp [rcx], r9
    let free = c.hop(0x75);
    c.put(&NOW).put(&[0x4C, 0x39, 0xD8]); // cmp rax, r11
    // jb or jne, near: a short one doesn't reach that far.
    let back_to = |c: &mut Code, how: u8, to: usize| {
        let by = to as i32 - (c.0.len() as i32 + 6);
        c.put(&[0x0F, how]).put(&by.to_le_bytes());
    };
    back_to(&mut c, 0x82, still);
    c.put(&[0x48, 0x8B, 0x51, 8, 0x85, 0xD2]); // mov rdx, [rcx+8]; test edx, edx: somebody just took it, and hasn't said since when
    back_to(&mut c, 0x84, still);
    c.put(&[0x48, 0xC1, 0xE8, SINCE, 0x2B, 0x41, 12, 0x3D]).put(&LOST.to_le_bytes()); // shr rax, SINCE; sub eax, [rcx+12]; cmp eax, LOST
    // Its thread only stands still, with the lists half made: nothing to be read. A hitch is better than that. The
    // comparison knows less than none (jl): the next one may have taken it a moment after this one looked at the time.
    back_to(&mut c, 0x8C, still);
    // All who wait come here together: one of them frees it, or the last would free it under whoever took it since.
    c.put(&[0x48, 0x89, 0xD0, 0x31, 0xD2, 0xF0, 0x48, 0x0F, 0xB1, 0x51, 8]); // mov rax, rdx; xor edx, edx; lock cmpxchg [rcx+8], rdx
    back_to(&mut c, 0x85, still);
    c.put(&[0x48, 0xC7, 0x01, 0, 0, 0, 0]); // mov qword [rcx], 0
    c.land(free);
    c.put(&[0x4D, 0x39, 0xD1]); // cmp r9, r10
    back_to(&mut c, 0x85, again); // jne again: another outline that has the same place
    c.put(&[0x58]).put(&jump(made)); // pop rax
    let far = (c.0.len() - (mine + 4)) as u32;
    c.0[mine..mine + 4].copy_from_slice(&far.to_le_bytes());
    c.put(&NOW).put(&[0x48, 0xC1, 0xE8, SINCE, 0x89, 0x41, 12]); // shr rax, SINCE; mov [rcx+12], eax
    c.put(&[0x65, 0x8B, 0x04, 0x25, 0x48, 0, 0, 0, 0x89, 0x41, 8]); // mov eax, gs:[48h]; mov [rcx+8], eax
    let far = (c.0.len() - (own + 4)) as u32;
    c.0[own..own + 4].copy_from_slice(&far.to_le_bytes());
    c.put(&[0x58]); // pop rax
    c.put(&WORKS_IS).put(&jump(back));
    c.0
}

/// mov al, [rsi+28h]; and al, F9h; or al, 2; mov [rsi+28h], al; add rsp, A0h: it is good for a second from now.
const DONE_IS: [u8; 17] = [0x8A, 0x46, 0x28, 0x24, 0xF9, 0x0C, 2, 0x88, 0x46, 0x28, 0x48, 0x81, 0xC4, 0xA0, 0, 0, 0];
fn done(data: usize, back: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&DONE_IS[..10]).put(&[0x49, 0x89, 0xF2]); // mov r10, rsi
    place(&mut c, data);
    c.put(&[0x4C, 0x39, 0x11]); // cmp [rcx], r10
    let other = c.hop(0x75);
    c.put(&[0x65, 0x44, 0x8B, 0x1C, 0x25, 0x48, 0, 0, 0, 0x44, 0x39, 0x59, 8]); // mov r11d, gs:[48h]; cmp [rcx+8], r11d
    let not_mine = c.hop(0x75);
    c.put(&[0xC7, 0x41, 8, 0, 0, 0, 0, 0x48, 0xC7, 0x01, 0, 0, 0, 0]);
    c.land(other);
    c.land(not_mine);
    c.put(&DONE_IS[10..]).put(&jump(back));
    c.0
}

pub(super) fn with(n: usize) -> &'static [usize] {
    if matches!(n, WORKS | DONE) { &[WORKS, DONE] } else { &[] }
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let site = |at: usize, expect: &'static [u8], code: Vec<u8>| Site { at: b + at, expect, code, out: Vec::new(), framed: 0 };
    vec![
        site(0x533_6D62, &WORKS_IS, works(data, b + 0x533_6D71, b + 0x533_6CED))
            .out(b + 0x533_6D71, &[0x48, 0x8D, 0x4E, 0x70])
            .out(b + 0x533_6CED, &[0x48, 0x83, 0xC6, 0x70, 0x48, 0x89, 0xF0]),
        site(0x60_867C, &DONE_IS, done(data, b + 0x60_868D)).out(b + 0x60_868D, &[0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C]),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::more::tests::{RSI, Rig, WAY, alike, at, mark};
    use super::super::tests::{as_a_thread_of_the_game, counted, made, thing};
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst};
    use std::time::{Duration, Instant};
    const RDI: usize = 7;

    fn places(data: usize) -> &'static [[AtomicU64; 2]; 32] {
        // SAFETY: a page `made` handed over, kept.
        unsafe { &*((data + PLACES) as *const [[AtomicU64; 2]; 32]) }
    }
    fn free(data: usize) -> bool {
        // Since when it was held is left there.
        places(data).iter().all(|p| p[0].load(SeqCst) == 0 && p[1].load(SeqCst) as u32 == 0)
    }

    /// The game's way with both guards in it: `ask(a car, its shape)` is 1 when it was worked out here, 0 when not.
    fn asks(job: extern "win64" fn(u64)) -> (extern "win64" fn(u64, u64) -> u32, usize) {
        const OUT: [u8; 6] = [0x48, 0x83, 0xC4, 0x78, 0x5F, 0x5E]; // add rsp, 78h; pop rdi; pop rsi
        let told = |n: u8| made(|_| [&OUT[..], &[0xB8, n, 0, 0, 0, 0xC3]].concat()).0;
        let (end, data) = made(|d| done(d, told(1)));
        let mut c = Code(vec![0x48, 0x8D, 0x4E, 0x70]); // lea rcx, [rsi+70h]
        c.call(job as *const () as usize).put(&[0x48, 0x83, 0xC6, 0x70, 0x48, 0x81, 0xEC, 0xA0, 0, 0, 0]).put(&jump(end));
        let work = made(|_| c.0.clone()).0;
        let begin = made(|_| works(data, work, told(0))).0;
        let mut c = Code(vec![0x56, 0x57, 0x48, 0x83, 0xEC, 0x78, 0x48, 0x89, 0xCE, 0x48, 0x89, 0xD7]); // push rsi, rdi; sub rsp, 78h; mov rsi, rcx; mov rdi, rdx
        c.put(&jump(begin));
        // SAFETY: the code just made, called as it is written.
        (unsafe { std::mem::transmute::<usize, extern "win64" fn(u64, u64) -> u32>(made(|_| c.0.clone()).0) }, data)
    }

    #[test]
    fn by_itself_it_changes_nothing() {
        let rig = Rig::new();
        let shape = thing(&[]);
        let with = [(RSI, 0x7_1234_5600), (RDI, at(&shape))];
        let (code, data) = made(|d| works(d, rig.way(1), rig.way(2)));
        const VOLATILE: [usize; 7] = [1, 2, 9, 10, 11, 16, 0];
        let ours = rig.run(code, &with);
        // Nor the flags, which nothing after it looks at.
        alike(&ours, &rig.run(rig.games(&WORKS_IS), &with), &[1, 2, 9, 10, 11, 16, 17]);
        assert_eq!((ours[WAY], ours[0], counted(data, WORKS)), (1, mark(0), 0));
        let all: Vec<u64> = places(data).iter().map(|p| p[0].load(SeqCst)).filter(|p| *p != 0).collect();
        assert_eq!(all, [0x7_1234_5670]);

        let outline = thing(&[(0x28, 0xF4)]);
        let (code, data) = made(|d| done(d, rig.way(1)));
        // Room on the stack for what it gives back.
        let roomy = |to: usize| made(|_| [&[0x48, 0x81, 0xEC, 0xA0, 0, 0, 0][..], &jump(to)].concat()).0;
        let ours = rig.run(roomy(code), &[(RSI, at(&outline))]);
        assert_eq!((ours[WAY], outline_byte(&outline)), (1, 0xF2));
        alike(&ours, &rig.run(roomy(rig.games(&DONE_IS)), &[(RSI, at(&outline))]), &VOLATILE);
        assert!(free(data));
    }
    fn outline_byte(o: &[u64]) -> u8 {
        // SAFETY: ours, changed by the code above.
        unsafe { ((at(o) + 0x28) as *const u8).read_volatile() }
    }

    #[test]
    fn two_never_work_out_one_outline_at_once_and_other_outlines_go_on() {
        static AT_IT: [AtomicU32; 40] = [const { AtomicU32::new(0) }; 40];
        static MADE: AtomicU32 = AtomicU32::new(0);
        extern "win64" fn job(outline: u64) {
            // SAFETY: a number the test wrote into its own outline.
            let n = unsafe { (outline as *const u64).read() } as usize;
            assert_eq!(AT_IT[n].fetch_add(1, SeqCst), 0, "two at once");
            std::thread::yield_now();
            MADE.fetch_add(1, SeqCst);
            AT_IT[n].fetch_sub(1, SeqCst);
        }
        let (ask, data) = asks(job);
        let cars: Vec<Vec<u64>> = (0..40).map(|n| thing(&[(0x70, n)])).collect();
        let shape = thing(&[]);
        let (cars, shape) = (cars.iter().map(|c| at(c)).collect::<Vec<_>>(), at(&shape));
        let worked: u32 = std::thread::scope(|s| {
            let all: Vec<_> = (0..6).map(|t| { let cars = &cars; s.spawn(move || { as_a_thread_of_the_game(); (0..3000).map(|i| ask(cars[if t < 4 { i / 50 % 3 } else { i % 40 }], shape)).sum::<u32>() }) }).collect();
            all.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert_eq!(MADE.load(SeqCst), worked);
        assert!(worked < 18_000 && counted(data, WORKS) > 0, "{worked}, {} waited", counted(data, WORKS));
        assert!(free(data));
    }

    #[test]
    fn nobody_reads_an_outline_whose_thread_stands_still_for_some_milliseconds() {
        static BEGUN: AtomicBool = AtomicBool::new(false);
        static HALF: AtomicBool = AtomicBool::new(false);
        static GO_ON: AtomicBool = AtomicBool::new(false);
        extern "win64" fn job(_: u64) {
            HALF.store(true, SeqCst);
            BEGUN.store(true, SeqCst);
            while !GO_ON.load(SeqCst) { std::thread::yield_now() }
            HALF.store(false, SeqCst);
        }
        let (ask, data) = asks(job);
        let (car, shape) = (thing(&[]), thing(&[]));
        let (car, shape) = (at(&car), at(&shape));
        // All three have to be there while it is half made. On a machine with too much to do some come after that, and
        // work it out themselves: that says nothing, so it is tried again.
        let judged = (0..20).any(|_| {
            [&BEGUN, &GO_ON].into_iter().for_each(|b| b.store(false, SeqCst));
            let before = counted(data, WORKS);
            std::thread::scope(|s| {
                let first = s.spawn(move || { as_a_thread_of_the_game(); ask(car, shape) });
                while !BEGUN.load(SeqCst) { std::thread::yield_now() }
                let all: Vec<_> = (0..3).map(|_| s.spawn(move || { as_a_thread_of_the_game(); let made = ask(car, shape); (made, HALF.load(SeqCst)) })).collect();
                let began = Instant::now();
                while counted(data, WORKS) < before + 3 && began.elapsed() < Duration::from_secs(1) { std::thread::yield_now() }
                let there = counted(data, WORKS) == before + 3;
                std::thread::sleep(Duration::from_millis(20));
                GO_ON.store(true, SeqCst);
                let got: Vec<_> = all.into_iter().map(|t| t.join().unwrap()).collect();
                assert_eq!(first.join().unwrap(), 1);
                assert!(!there || got.iter().all(|g| *g == (0, false)), "{got:?}");
                there
            })
        });
        assert!(judged, "never all three in time");
    }

    #[test]
    fn one_asked_for_in_the_middle_of_another_doesnt_wait_for_itself() {
        type Asks = extern "win64" fn(u64, u64) -> u32;
        static ASK: std::sync::OnceLock<(Asks, u64, u64, u64)> = std::sync::OnceLock::new();
        static INNER: AtomicU32 = AtomicU32::new(0);
        extern "win64" fn job(outline: u64) {
            let (ask, outer, inner, shape) = *ASK.get().unwrap();
            if outline == outer + 0x70 { INNER.store(ask(inner, shape) + 1, SeqCst) }
        }
        let (ask, data) = asks(job);
        let cars: Vec<Vec<u64>> = (0..400).map(|_| thing(&[])).collect();
        let place = |car: u64| (car as u32).wrapping_add(0x70).wrapping_mul(0x9E37_79B1) >> 27;
        let outer = at(&cars[0]);
        let inner = cars[1..].iter().map(|c| at(c)).find(|c| place(*c) == place(outer)).expect("one with the same place");
        let shape = thing(&[]);
        assert!(ASK.set((ask, outer, inner, at(&shape))).is_ok());
        let began = Instant::now();
        assert_eq!(ask(outer, at(&shape)), 1);
        assert_eq!(INNER.load(SeqCst), 2, "worked out as well");
        assert!(began.elapsed() < Duration::from_millis(100), "{:?}", began.elapsed());
        assert!(free(data));
    }

    #[test]
    fn of_all_who_wait_for_one_that_never_ends_one_frees_its_place() {
        static GO_ON: AtomicBool = AtomicBool::new(false);
        static BEGUN: AtomicBool = AtomicBool::new(false);
        static LOST_ONE: AtomicU64 = AtomicU64::new(0);
        static AT_IT: AtomicU32 = AtomicU32::new(0);
        static TWO: AtomicBool = AtomicBool::new(false);
        extern "win64" fn job(outline: u64) {
            if outline == LOST_ONE.load(SeqCst) {
                BEGUN.store(true, SeqCst);
                while !GO_ON.load(SeqCst) { std::thread::yield_now() }
            } else {
                TWO.fetch_or(AT_IT.fetch_add(1, SeqCst) != 0, SeqCst);
                std::thread::sleep(Duration::from_micros(300));
                AT_IT.fetch_sub(1, SeqCst);
            }
        }
        let (ask, data) = asks(job);
        let cars: Vec<Vec<u64>> = (0..400).map(|_| thing(&[])).collect();
        let place = |car: u64| (car as u32).wrapping_add(0x70).wrapping_mul(0x9E37_79B1) >> 27;
        let lost = at(&cars[0]);
        let other = cars[1..].iter().map(|c| at(c)).find(|c| place(*c) == place(lost)).expect("one with the same place");
        let shape = thing(&[]);
        let shape = at(&shape);
        LOST_ONE.store(lost + 0x70, SeqCst);
        std::thread::scope(|s| {
            let first = s.spawn(move || { as_a_thread_of_the_game(); ask(lost, shape) });
            while !BEGUN.load(SeqCst) { std::thread::yield_now() }
            let all: Vec<_> = (0..6).map(|_| s.spawn(move || { as_a_thread_of_the_game(); (0..40).map(|_| ask(other, shape)).sum::<u32>() })).collect();
            assert!(all.into_iter().map(|t| t.join().unwrap()).sum::<u32>() > 0);
            GO_ON.store(true, SeqCst);
            first.join().unwrap();
        });
        assert!(!TWO.load(SeqCst), "two at once");
        assert!(free(data));
    }

    #[test]
    fn who_waited_takes_what_was_made_and_one_that_never_ends_holds_nobody_up() {
        static GO_ON: AtomicBool = AtomicBool::new(false);
        static BEGUN: AtomicBool = AtomicBool::new(false);
        extern "win64" fn job(_: u64) {
            BEGUN.store(true, SeqCst);
            while !GO_ON.load(SeqCst) { std::thread::yield_now() }
        }
        let (ask, data) = asks(job);
        let (car, shape) = (thing(&[]), thing(&[]));
        let (car, shape) = (at(&car), at(&shape));
        std::thread::scope(|s| {
            let first = s.spawn(move || { as_a_thread_of_the_game(); ask(car, shape) });
            while !BEGUN.load(SeqCst) { std::thread::yield_now() }
            let began = Instant::now();
            // Not before it is known for lost: what is there until then is half made.
            assert_eq!(ask(car, shape), 0);
            assert!(began.elapsed() > Duration::from_secs(1) && began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
            assert!(free(data) && counted(data, WORKS) == 1);
            // The place is another's by now: the first one doesn't give that back.
            let theirs = places(data).iter().map(|p| p[0].store(car + 0x70, SeqCst)).count();
            GO_ON.store(true, SeqCst);
            assert_eq!((first.join().unwrap(), theirs), (1, 32));
            assert!(places(data).iter().all(|p| p[0].load(SeqCst) == car + 0x70));
        });
    }
}
