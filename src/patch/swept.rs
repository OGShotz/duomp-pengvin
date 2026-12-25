//! The memory of the game's C# scripts is swept now and then: whatever is still in use is marked, by going from thing
//! to thing. A thing starts with a pointer to its kind. When something still points to a thing that was given back
//! already, there is none, and the sweep read at 8 and ended the game: it did as the player was taken to a friend
//! (title+1C4C0E, 24 December 2026). Who left that pointer isn't known. Such a thing is passed over now, as one that
//! is marked already is. There are seven ways of going through a thing, by what is in it, in each of two sweeps.
use super::{Code, Site, jump};

const FIRST: usize = 134;

#[derive(Clone, Copy)]
struct Place {
    at: usize,
    /// Which register has the thing.
    holds: u8,
    is: &'static [u8],
    /// What comes for the next thing.
    next: usize,
    next_is: &'static [u8],
}

const R12: u8 = 12;
const R13: u8 = 13;
const R14: u8 = 14;
const R15: u8 = 15;

/// Looked at before the mark is set: mov rax, [thing]; test al, 1; jne moved; mov rcx, thing.
const LOOKED: [Place; 7] = [
    Place { at: 0x1C_38BE, holds: R15, is: &[0x49, 0x8B, 0x07, 0xA8, 1, 0x0F, 0x85, 0xBB, 0, 0, 0, 0x4C, 0x89, 0xF9], next: 0x1C_39F3, next_is: &[0x48, 0xFF, 0xC5, 0x4C, 0x39, 0xE5] },
    Place { at: 0x1C_3F3D, holds: R15, is: &[0x49, 0x8B, 0x07, 0xA8, 1, 0x0F, 0x85, 0xBB, 0, 0, 0, 0x4C, 0x89, 0xF9], next: 0x1C_4072, next_is: &[0x49, 0x83, 0xC4, 8, 0xFF, 0xC5] },
    Place { at: 0x1C_456A, holds: R14, is: &[0x49, 0x8B, 0x06, 0xA8, 1, 0x0F, 0x85, 0xB9, 0, 0, 0, 0x4C, 0x89, 0xF1], next: 0x1C_469B, next_is: &[0x4C, 0x89, 0xE0, 0x49, 0x83, 0xC7, 8] },
    Place { at: 0x1C_4BA0, holds: R12, is: &[0x49, 0x8B, 0x04, 0x24, 0xA8, 1, 0x0F, 0x85, 0xC4, 0, 0, 0, 0x4C, 0x89, 0xE1], next: 0x1C_4CDD, next_is: &[0x49, 0x8D, 0x45, 1, 0x49, 0x39, 0xED] },
    Place { at: 0x1C_5213, holds: R15, is: &[0x49, 0x8B, 0x07, 0xA8, 1, 0x0F, 0x85, 0xBB, 0, 0, 0, 0x4C, 0x89, 0xF9], next: 0x1C_5346, next_is: &[0x48, 0x83, 0xC3, 8, 0x4C, 0x39, 0xE3] },
    Place { at: 0x1C_5851, holds: R15, is: &[0x49, 0x8B, 0x07, 0xA8, 1, 0x0F, 0x85, 0xC2, 0, 0, 0, 0x4C, 0x89, 0xF9], next: 0x1C_5988, next_is: &[0x49, 0x83, 0xFD, 2, 0x0F, 0x82] },
    Place { at: 0x1C_5EEF, holds: R12, is: &[0x49, 0x8B, 0x04, 0x24, 0xA8, 1, 0x0F, 0x85, 0xC2, 0, 0, 0, 0x4C, 0x89, 0xE1], next: 0x1C_602C, next_is: &[0x49, 0x8D, 0x45, 1, 0x4D, 0x39, 0xFD] },
];
/// Looked at as the mark is set: mov [marks], rdx; mov rax, [thing]; mov rdi, [rax+8]; mov eax, edi.
const MARKED: [Place; 7] = [
    Place { at: 0x1C_73AE, holds: R12, is: &[0x49, 0x89, 0x54, 0xC5, 0x30, 0x49, 0x8B, 0x04, 0x24, 0x48, 0x8B, 0x78, 8, 0x89, 0xF8], next: 0x1C_747B, next_is: &[0x49, 0xFF, 0xC6, 0x49, 0x39, 0xEE] },
    Place { at: 0x1C_7B2E, holds: R12, is: &[0x49, 0x89, 0x54, 0xC5, 0x30, 0x49, 0x8B, 0x04, 0x24, 0x48, 0x8B, 0x78, 8, 0x89, 0xF8], next: 0x1C_7BFC, next_is: &[0x48, 0x83, 0xC5, 8, 0x41, 0xFF, 0xC6] },
    Place { at: 0x1C_823B, holds: R15, is: &[0x49, 0x89, 0x54, 0xC4, 0x30, 0x49, 0x8B, 0x07, 0x48, 0x8B, 0x78, 8, 0x89, 0xF8], next: 0x1C_8306, next_is: &[0x48, 0x89, 0xE8, 0x49, 0x83, 0xC5, 8] },
    Place { at: 0x1C_8974, holds: R13, is: &[0x48, 0x89, 0x54, 0xC5, 0x30, 0x49, 0x8B, 0x45, 0, 0x48, 0x8B, 0x78, 8, 0x89, 0xF8], next: 0x1C_8A3F, next_is: &[0x49, 0x8D, 0x47, 1, 0x4D, 0x39, 0xE7] },
    Place { at: 0x1C_90B2, holds: R12, is: &[0x49, 0x89, 0x54, 0xC5, 0x30, 0x49, 0x8B, 0x04, 0x24, 0x48, 0x8B, 0x78, 8, 0x89, 0xF8], next: 0x1C_917F, next_is: &[0x48, 0x83, 0xC3, 8, 0x48, 0x39, 0xEB] },
    Place { at: 0x1C_97FF, holds: R12, is: &[0x49, 0x89, 0x54, 0xC5, 0x30, 0x49, 0x8B, 0x04, 0x24, 0x48, 0x8B, 0x78, 8, 0x89, 0xF8], next: 0x1C_98C9, next_is: &[0x49, 0x83, 0xFF, 2, 0x0F, 0x82] },
    Place { at: 0x1C_9F86, holds: R13, is: &[0x48, 0x89, 0x54, 0xC5, 0x30, 0x49, 0x8B, 0x45, 0, 0x48, 0x8B, 0x78, 8, 0x89, 0xF8], next: 0x1C_A051, next_is: &[0x49, 0x8D, 0x44, 0x24, 1, 0x4D, 0x39, 0xFC] },
];

/// cmp qword [thing], 0; je: a thing without a kind.
fn none(c: &mut Code, holds: u8) -> usize {
    c.put(match holds {
        R12 => &[0x49, 0x83, 0x3C, 0x24, 0],
        R13 => &[0x49, 0x83, 0x7D, 0, 0],
        R14 => &[0x49, 0x83, 0x3E, 0],
        _ => &[0x49, 0x83, 0x3F, 0],
    });
    c.hop(0x74)
}
fn over(c: &mut Code, none: usize, data: usize, n: usize, next: usize) {
    c.land(none);
    c.count(data, n);
    c.put(&jump(next));
}

fn looked(data: usize, n: usize, p: &Place, back: usize, moved: usize, next: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    let gone = none(&mut c, p.holds);
    let (load, mov) = (p.is.len() - 11, p.is.len() - 3);
    c.put(&p.is[..load + 2]); // mov rax, [thing]; test al, 1
    let stays = c.hop(0x74);
    c.put(&jump(moved));
    c.land(stays);
    c.put(&p.is[mov..]).put(&jump(back));
    over(&mut c, gone, data, n, next);
    c.0
}
fn marked(data: usize, n: usize, p: &Place, back: usize, next: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    let gone = none(&mut c, p.holds);
    c.put(p.is).put(&jump(back));
    over(&mut c, gone, data, n, next);
    c.0
}

/// Where the jump goes that is taken for a thing that was moved.
fn moved(p: &Place) -> usize {
    let far = p.is.len() - 7;
    p.at + p.is.len() - 3 + u32::from_le_bytes([p.is[far], p.is[far + 1], p.is[far + 2], p.is[far + 3]]) as usize
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let site = |p: &Place, code| Site { at: b + p.at, expect: p.is, code, out: Vec::new(), framed: 0 }.out(b + p.next, p.next_is);
    let one = LOOKED.iter().enumerate().map(|(i, p)| site(p, looked(data, FIRST + i, p, b + p.at + p.is.len(), b + moved(p), b + p.next)));
    let two = MARKED.iter().enumerate().map(|(i, p)| site(p, marked(data, FIRST + 7 + i, p, b + p.at + p.is.len(), b + p.next)));
    one.chain(two).collect()
}

#[cfg(test)]
mod tests {
    use super::super::more::tests::{FLAGS, RAX, RCX, RDX, RSP, Rig, WAY, alike, at};
    use super::super::tests::{counted, made, thing};
    use super::super::{COUNTS, NAMES};
    use super::*;

    #[test]
    fn a_thing_without_a_kind_is_passed_over_and_all_others_as_before() {
        let rig = Rig::new();
        let kind = thing(&[(8, 0x55)]);
        for (i, p) in LOOKED.iter().enumerate() {
            let n = FIRST + i;
            let code = made(|d| looked(d, n, p, rig.way(1), rig.way(2), rig.way(3)));
            let holds = usize::from(p.holds);
            let [good, gone, away] = [at(&kind), 0, at(&kind) | 1].map(|w| thing(&[(0, w), (0x10, 7)]));
            let ours = rig.run(code.0, &[(holds, at(&good))]);
            alike(&ours, &rig.run(rig.games(p.is), &[(holds, at(&good))]), &[]);
            assert_eq!((ours[WAY], ours[RAX], ours[RCX]), (1, at(&kind), at(&good)), "{i}");
            let ours = rig.run(code.0, &[(holds, at(&away))]);
            assert_eq!((ours[WAY], ours[RAX], counted(code.1, n)), (2, at(&kind) | 1, 0));
            let (ours, plain) = (rig.run(code.0, &[(holds, at(&gone))]), rig.run(rig.way(3), &[(holds, at(&gone))]));
            alike(&ours, &plain, &[FLAGS]);
            assert_eq!((ours[WAY], ours[RSP], counted(code.1, n)), (3, plain[RSP], 1));
        }
        for (i, p) in MARKED.iter().enumerate() {
            let n = FIRST + 7 + i;
            let code = made(|d| marked(d, n, p, rig.way(1), rig.way(3)));
            let holds = usize::from(p.holds);
            // The marks are found by another register: what the first step writes to.
            let marks = usize::from(p.is[3] & 7) | usize::from(p.is[0] & 1) << 3;
            assert_ne!(marks, holds);
            let (good, gone) = (thing(&[(0, at(&kind))]), thing(&[(8, 7)]));
            let page = thing(&[]);
            let regs = |o: &Vec<u64>| [(holds, at(o)), (marks, at(&page)), (RAX, 2), (RDX, 0xABC)];
            // SAFETY: ours, written by the code under test.
            let mark = || unsafe { std::ptr::read_volatile(&page[8]) };
            let ours = rig.run(code.0, &regs(&gone));
            assert_eq!((ours[WAY], mark(), ours[RAX], counted(code.1, n)), (3, 0, 2, 1), "{i}");
            let ours = rig.run(code.0, &regs(&good));
            assert_eq!((ours[WAY], mark(), ours[RAX], ours[7], counted(code.1, n)), (1, 0xABC, 0x55, 0x55, 1), "{i}");
            alike(&ours, &rig.run(rig.games(p.is), &regs(&good)), &[FLAGS]);
        }
    }

    #[test]
    fn the_places_are_in_the_order_of_their_names() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        assert_eq!(all.len(), NAMES.len());
        for (i, p) in LOOKED.iter().chain(&MARKED).enumerate() {
            let n = FIRST + i;
            assert!(all[n].at == 0x1_4000_0000 + p.at && p.is.len() >= 14 && NAMES[n].starts_with("swept thing"), "{n}");
            let own = [&[0xF0, 0xFF, 0x81][..], &((COUNTS + n * 4) as u32).to_le_bytes()].concat();
            assert!(all[n].code.windows(7).any(|w| *w == own[..]));
        }
        assert_eq!([moved(&LOOKED[0]), moved(&LOOKED[3])], [0x1C_3984, 0x1C_4C70]);
    }
}
