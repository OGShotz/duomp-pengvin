use super::{COUNTS, Code, DATA, Site, is_in, jump};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

const WALK: usize = 72;
const EVENTS: usize = 73;
pub(super) const GIVING: usize = 0x8C0;
const WALKS: i32 = 64;
const _: () = assert!(GIVING >= super::GUN + super::SLOTS * 8 && GIVING + 4 <= super::LOCKS && COUNTS + (EVENTS + 1) * 4 <= super::KEEP);

const LOCK: usize = 0x761_2D90;
const LINES: usize = 0x761_2DC0;

const WALK_IS: [u8; 14] = [0x8B, 0x05, 0xAB, 0xA8, 0x74, 0x05, 0x85, 0xC0, 0x0F, 0x84, 0xC8, 8, 0, 0];
fn walk(data: usize, lines: usize, back: usize, none: usize, leave: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0xB8]).put(&(data + GIVING).to_le_bytes()).put(&[0x83, 0x38, 0]); // mov rax, giving; cmp dword [rax], 0
    let giving = c.hop(0x7F);
    c.put(&[0x48, 0xB8]).put(&lines.to_le_bytes()).put(&[0x8B, 0x00, 0x85, 0xC0]); // mov rax, lines; mov eax, [rax]; test eax, eax
    let empty = c.hop(0x74);
    c.put(&jump(back));
    c.land(empty);
    c.put(&jump(none));
    c.land(giving);
    c.put(&[0xF0, 0xFF, 0x08]); // lock dec dword [rax]
    c.count(data, WALK).put(&jump(leave));
    c.0
}

const EVENTS_IS: [u8; 15] = [0x4C, 0x89, 0xF9, 0xE8, 0x41, 0xC5, 0x13, 0xFE, 0x48, 0x63, 0xAB, 0xFC, 2, 0, 0];
fn events(data: usize, lock: usize, back: usize, next: usize) -> Vec<u8> {
    const NOBODY: [u8; 8] = [0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF];
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0xB8]).put(&(lock + 4).to_le_bytes()).put(&[0x8B, 0x10]); // mov rax, owner; mov edx, [rax]
    c.put(&[0x41, 0x39, 0x57, 0x04]); // cmp [r15+4], edx
    let not_mine = c.hop(0x75);
    c.put(&[0x41, 0xFF, 0x47, 0x10]); // inc dword [r15+10h]
    let mine = c.hop(0xEB);
    c.land(not_mine);
    c.put(&[0x48, 0xC1, 0xE2, 0x20, 0x48, 0xFF, 0xC2]); // shl rdx, 20h; inc rdx
    c.put(&[0x48, 0xB8]).put(&NOBODY).put(&[0xF0, 0x49, 0x0F, 0xB1, 0x17]); // mov rax, nobody; lock cmpxchg [r15], rdx
    let busy = c.hop(0x75);
    c.put(&[0x41, 0xC7, 0x47, 0x10, 1, 0, 0, 0]); // mov dword [r15+10h], 1
    c.land(mine);
    c.put(&EVENTS_IS[8..]).put(&jump(back));
    c.land(busy);
    c.count(data, EVENTS);
    c.put(&[0x49, 0xBC]).put(&NOBODY); // mov r12, 0FFFFFFFF00000000h; mov rbp, 100000000h: as the next line wants them
    c.put(&[0x48, 0xBD, 0, 0, 0, 0, 1, 0, 0, 0]).put(&jump(next));
    c.0
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let site = |at: usize, expect: &'static [u8], code: Vec<u8>| Site { at: b + at, expect, code, out: Vec::new(), framed: 0 };
    const TAKES: &[u8] = &[0x48, 0x8D, 0x0D, 0x86, 0xA8, 0x74, 0x05, 0xE8, 0x31, 0xC6, 0x13, 0xFE];
    const LEAVES: &[u8] = &[0x48, 0x8D, 0x0D, 0xF2, 0x9E, 0x74, 0x05, 0x48, 0x83, 0xC4, 0x38];
    vec![
        site(0x1EC_850F, &WALK_IS, walk(data, b + LINES, b + 0x1EC_851D, b + 0x1EC_8DE5, b + 0x1EC_8E97))
            .out(b + 0x1EC_8503, TAKES)
            .out(b + 0x1EC_8DE5, &[0x8B, 0x05, 0xD5, 0x9F, 0x74, 0x05, 0x85, 0xC0])
            .out(b + 0x1EC_8E97, LEAVES),
        site(0x1EC_85F7, &EVENTS_IS, events(data, b + LOCK, b + 0x1EC_8606, b + 0x1EC_8D53))
            .out(b + 0x1EC_8503, TAKES)
            .out(b + 0x1EC_85F0, &[0x4C, 0x8D, 0xBB, 0, 3, 0, 0])
            .out(b + 0x1EC_8D53, &[0x8B, 0x05, 0x67, 0xA0, 0x74, 0x05, 0x41, 0xFF, 0xC5]),
    ]
}

pub struct Giving(usize);
pub fn giving() -> Option<Giving> {
    let data = DATA.load(Ordering::Relaxed);
    if data == 0 || !is_in(WALK) {
        return None;
    }
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        crate::game::note("tasks: given out with the game's walk over its list of them kept away");
    }
    Some(give(data))
}
fn give(data: usize) -> Giving {
    walks(data).store(WALKS, Ordering::SeqCst);
    Giving(data)
}
fn walks(data: usize) -> &'static AtomicI32 {
    // SAFETY: our own page, there until the game ends, on a border of four.
    unsafe { &*((data + GIVING) as *const AtomicI32) }
}
impl Drop for Giving {
    fn drop(&mut self) {
        walks(self.0).store(0, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::super::more::tests::{RAX, RBP, RSP, Rig, WAY, mark};
    use super::super::tests::{counted, made};
    use super::super::NAMES;
    use super::*;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};
    use std::time::Duration;

    const RBX: usize = 3;
    const R12: usize = 12;
    const R15: usize = 15;
    const NOBODY: u64 = 0xFFFF_FFFF_0000_0000;

    #[repr(C, align(16))]
    struct Lock(AtomicU64, AtomicU64, AtomicU32);
    impl Lock {
        fn new() -> Lock {
            Lock(AtomicU64::new(NOBODY), AtomicU64::new(0), AtomicU32::new(0))
        }
        fn take(&self, me: u32) {
            while self.0.compare_exchange(NOBODY, u64::from(me) << 32 | 1, SeqCst, SeqCst).is_err() {
                std::thread::yield_now();
            }
            self.2.store(1, SeqCst);
        }
        fn give_back(&self) {
            if self.2.fetch_sub(1, SeqCst) == 1 {
                self.0.store(NOBODY, SeqCst);
            }
        }
        fn is(&self) -> (u64, u32) {
            (self.0.load(SeqCst), self.2.load(SeqCst))
        }
    }
    #[repr(C, align(16))]
    struct Events([u32; 0xBF], u32, Lock);
    impl Events {
        fn new(many: i32) -> Events {
            Events([0; 0xBF], many as u32, Lock::new())
        }
    }

    #[test]
    fn the_walk_goes_by_while_a_task_is_given_and_is_as_the_games_otherwise() {
        let rig = Rig::new();
        let lines = std::hint::black_box([5u32, 0]);
        let of = |i: usize| &raw const lines[i] as usize;
        for (i, way) in [(0, 1), (1, 2)] {
            let (code, data) = made(|d| walk(d, of(i), rig.way(1), rig.way(2), rig.way(3)));
            let go = || rig.run(code, &[]);
            let same = |out: [u64; 19], way: u64, rax: u64| {
                assert_eq!((out[WAY], out[RAX]), (way, rax));
                (0..16).filter(|r| ![RAX, RSP].contains(r)).for_each(|r| assert_eq!(out[r], mark(r), "register {r}"));
            };
            same(go(), way, lines[i].into());
            {
                let _giving = give(data);
                same(go(), 3, (data + GIVING) as u64);
                same(go(), 3, (data + GIVING) as u64);
                assert_eq!((walks(data).load(SeqCst), counted(data, WALK)), (WALKS - 2, 2));
            }
            same(go(), way, lines[i].into());
            std::mem::forget(give(data));
            (0..WALKS).for_each(|_| assert_eq!(go()[WAY], 3));
            same(go(), way, lines[i].into());
            assert_eq!((walks(data).load(SeqCst), counted(data, WALK)), (0, 2 + WALKS as u32));
        }
        assert!(giving().is_none(), "outside the game");
    }

    #[test]
    fn a_characters_events_are_taken_as_the_game_does_or_not_at_all() {
        let rig = Rig::new();
        let list = Lock::new();
        list.take(7);
        let (code, data) = made(|d| events(d, &raw const list as usize, rig.way(1), rig.way(2)));
        let run = |code: usize, e: &Events| rig.run(code, &[(RBX, &raw const *e as u64), (R15, &raw const e.2 as u64)]);
        let go = |e: &Events| run(code, e);
        let rest = |out: &[u64; 19], e: &Events| {
            assert_eq!((out[RBX], out[R15]), (&raw const *e as u64, &raw const e.2 as u64));
            [6, 7, 13, 14].into_iter().for_each(|r| assert_eq!(out[r], mark(r), "register {r}"));
        };
        for many in [3, 0, -1] {
            let e = Events::new(many);
            for deep in 1..4 {
                let out = go(&e);
                assert_eq!((out[WAY], out[RBP], out[R12], e.2.is()), (1, many as i64 as u64, mark(R12), (7 << 32 | 1, deep)));
                rest(&out, &e);
            }
            (0..3).for_each(|_| e.2.give_back());
            assert_eq!(e.2.is(), (NOBODY, 0));
        }
        assert_eq!(counted(data, EVENTS), 0);
        for (n, held) in [8 << 32 | 1, 8 << 32 | 3, NOBODY | 1].into_iter().enumerate() {
            let e = Events::new(3);
            (e.2.0.store(held, SeqCst), e.2.2.store(2, SeqCst));
            let out = go(&e);
            assert_eq!((out[WAY], out[R12], out[RBP], e.2.is()), (2, NOBODY, 1 << 32, (held, 2)));
            assert_eq!(counted(data, EVENTS), 2 * n as u32 + 1);
            rest(&out, &e);
            let [ours, straight] = [code, rig.way(2)].map(|c| run(c, &e)[RSP]);
            assert_eq!(ours, straight, "the stack is where it was");
        }
        assert_eq!(list.is(), (7 << 32 | 1, 1));
    }

    type Walk = extern "win64" fn() -> u32;
    type Take = extern "win64" fn(*const Events, *const Lock) -> u32;
    fn functions(lines: usize, list: &Lock) -> (Walk, Take, usize) {
        let says = |n: u8, before: &[u8]| made(|_| [before, &[0xB8, n, 0, 0, 0, 0xC3]].concat()).0;
        let (walk_at, data) = made(|d| walk(d, lines, says(1, &[]), says(2, &[]), says(3, &[])));
        const POPS: [u8; 6] = [0x41, 0x5F, 0x41, 0x5C, 0x5D, 0x5B];
        let take_at = made(|d| events(d, list as *const Lock as usize, says(1, &POPS), says(2, &POPS))).0;
        let go = made(|_| [&[0x53, 0x55, 0x41, 0x54, 0x41, 0x57, 0x48, 0x89, 0xCB, 0x49, 0x89, 0xD7][..], &jump(take_at)].concat()).0;
        // SAFETY: the code just made, called as it is written.
        unsafe { (std::mem::transmute::<usize, Walk>(walk_at), std::mem::transmute::<usize, Take>(go), data) }
    }

    fn all_three(kept_away: bool, rounds: u32) -> u32 {
        const EMPTIED: u32 = 9;
        struct All { list: Lock, one: Events, line: AtomicU32, lines: u32, done: AtomicBool }
        let all: &'static All = Box::leak(Box::new(All { list: Lock::new(), one: Events::new(0), line: AtomicU32::new(0), lines: 1, done: AtomicBool::new(false) }));
        let (walk, take, data) = functions(&raw const all.lines as usize, &all.list);
        let (say, ended) = std::sync::mpsc::channel();
        let flush = say.clone();
        std::thread::spawn(move || {
            while !all.done.load(SeqCst) {
                all.one.2.take(3);
                all.list.take(3);
                all.list.give_back();
                all.one.2.give_back();
            }
            flush.send(0).unwrap();
        });
        let walks = say.clone();
        std::thread::spawn(move || {
            while !all.done.load(SeqCst) {
                all.list.take(2);
                if walk() == 1 {
                    let _ = all.line.compare_exchange(1, EMPTIED, SeqCst, SeqCst);
                    if take(&all.one, &all.one.2) == 1 {
                        all.one.2.give_back();
                    }
                }
                all.list.give_back();
                std::thread::sleep(Duration::from_millis(1));
            }
            walks.send(0).unwrap();
        });
        std::thread::spawn(move || {
            let mut emptied = 0;
            for _ in 0..rounds {
                let _giving = kept_away.then(|| give(data));
                all.one.2.take(1);
                all.one.2.give_back();
                all.list.take(1);
                all.line.store(1, SeqCst);
                all.list.give_back();
                std::thread::sleep(Duration::from_micros(50));
                let was = all.line.swap(2, SeqCst);
                // A machine with too much to do may put this thread aside for longer than the walk is kept away for.
                emptied += u32::from(was == EMPTIED && (!kept_away || super::walks(data).load(SeqCst) > 0));
            }
            all.done.store(true, SeqCst);
            say.send(emptied).unwrap();
        });
        (0..3).map(|_| ended.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|e| {
            // Not left running into the tests after this one, which they would hold up.
            all.done.store(true, SeqCst);
            panic!("they wait for each other: {e:?}")
        })).sum()
    }

    #[test]
    fn no_line_is_emptied_before_it_is_filled_in_and_nobody_waits_for_ever() {
        assert_eq!(all_three(true, 300), 0);
        assert!(all_three(false, 300) > 0, "without it the walk does");
    }

    #[test]
    fn the_walk_goes_on_while_someone_who_wants_its_list_is_at_the_events() {
        let (list, one, lines) = (Lock::new(), Events::new(0), 1u32);
        let (_, take, _) = functions(&raw const lines as usize, &list);
        (list.take(2), one.2.take(3));
        std::thread::scope(|s| {
            let other = s.spawn(|| (list.take(3), list.give_back(), one.2.give_back()));
            assert_eq!(take(&one, &one.2), 2, "it doesn't wait");
            assert!(!other.is_finished());
            list.give_back();
        });
        list.take(2);
        assert_eq!((take(&one, &one.2), one.2.is()), (1, (2 << 32 | 1, 1)), "the next time it is had");
    }

    #[test]
    fn the_tasks_places_are_in_the_order_of_their_names() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        for (n, at, name) in [(WALK, 0x1EC_850F, "tasks being given"), (EVENTS, 0x1EC_85F7, "events in use")] {
            assert_eq!((all[n].at, NAMES[n]), (0x1_4000_0000 + at, name));
            let counts: Vec<&[u8]> = all[n].code.windows(7).filter(|w| w[..3] == [0xF0, 0xFF, 0x81]).map(|w| &w[3..]).collect();
            assert_eq!(counts, [((COUNTS + n * 4) as u32).to_le_bytes()], "{name}");
        }
    }
}
