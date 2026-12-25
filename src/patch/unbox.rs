//! The game's scripts put values into boxes and take them out again. The step that takes one out doesn't look whether
//! there is a box: without one it reads at 8 and the game ends. It did as a street event took its interaction options
//! away, right as a friend got out of one car and into the player's (title+3DE94DB, 24 December 2026). Now it gives
//! nothing, as an empty box would, and the script goes on.
use super::{Code, Site, jump};

const EMPTY: usize = 133;

/// mov rcx, [rax-8]; shl r8d, 7; lea rdx, [r8+rdx*8]; movzx r8d, word [r9+rdx+70h]: the box, and what kind is in it.
const UNBOX_IS: [u8; 18] = [0x48, 0x8B, 0x48, 0xF8, 0x41, 0xC1, 0xE0, 7, 0x49, 0x8D, 0x14, 0xD0, 0x45, 0x0F, 0xB7, 0x44, 0x11, 0x70];
fn unbox(data: usize, back: usize, one: usize, two: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&UNBOX_IS);
    c.put(&[0x48, 0x81, 0xF9, 0, 0, 1, 0]); // cmp rcx, 10000h
    let none = c.hop(0x72);
    c.put(&[0x48, 0x89, 0xCA, 0x48, 0xC1, 0xEA, 47]); // mov rdx, rcx; shr rdx, 47: no address a program can have
    let nowhere = c.hop(0x75);
    c.put(&jump(back));
    c.land(none);
    c.land(nowhere);
    c.count(data, EMPTY);
    c.put(&[0x48, 0xC7, 0x40, 0xF8, 0, 0, 0, 0]); // mov qword [rax-8], 0
    c.put(&[0x41, 0x83, 0xF8, 0x10]); // cmp r8d, 10h: this kind takes two places
    let wide = c.hop(0x74);
    c.put(&jump(one));
    c.land(wide);
    c.put(&[0x48, 0xC7, 0, 0, 0, 0, 0]).put(&jump(two)); // mov qword [rax], 0
    c.0
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let code = unbox(data, b + 0x3DE_94C2, b + 0x3DE_263C, b + 0x3DE_543C);
    let site = Site { at: b + 0x3DE_94B0, expect: &UNBOX_IS, code, out: Vec::new(), framed: 0 };
    vec![site.out(b + 0x3DE_94C2, &[0x41, 0x8D, 0x50, 0xFF, 0x83, 0xFA, 7]).out(b + 0x3DE_263C, &[0xC5, 0xFB, 0x10, 0x46, 3]).out(b + 0x3DE_543C, &[0x49, 0x83, 0x45, 0, 8, 0xE9])]
}

#[cfg(test)]
mod tests {
    use super::super::more::tests::{FLAGS, RAX, RCX, RDX, RSP, Rig, WAY, alike, at};
    use super::super::tests::{counted, made, thing};
    use super::super::{COUNTS, NAMES};
    use super::*;
    const R8: usize = 8;
    const R9: usize = 9;

    #[test]
    fn a_box_is_opened_as_before_and_none_gives_nothing() {
        let rig = Rig::new();
        let code = made(|d| unbox(d, rig.way(1), rig.way(2), rig.way(3)));
        let full = thing(&[(8, 0x1234)]);
        let mut empty = 0;
        for (kind, places) in [(1u64, 2), (2, 2), (8, 2), (0x10, 3)] {
            let kinds = thing(&[(0x70, kind)]);
            for holds in [at(&full), 0, 0x7E, 0xFFFF, 1 << 47, u64::MAX] {
                let good = holds == at(&full);
                let stack = [7u64, holds, 0x99, 5];
                let regs = [(RAX, at(&stack) + 16), (R8, 0), (RDX, 0), (R9, at(&kinds))];
                let to = if good { 1 } else { places };
                let theirs = if good { rig.games(&UNBOX_IS) } else { rig.way(to) };
                let [ours, theirs] = [code.0, theirs].map(|c| {
                    let r = rig.run(c, &regs);
                    if good { assert_eq!(std::hint::black_box(&stack)[1], holds) }
                    r
                });
                alike(&ours, &theirs, if good { &[RDX, FLAGS] } else { &[RCX, RDX, R8, FLAGS] });
                empty += u32::from(!good);
                assert_eq!((ours[WAY], ours[RSP], ours[RAX], counted(code.1, EMPTY)), (u64::from(to), theirs[RSP], at(&stack) + 16, empty));
                // SAFETY: ours, changed by the code above.
                let now: [u64; 4] = unsafe { std::ptr::read_volatile(&stack) };
                let next = if !good && kind == 0x10 { 0 } else { 0x99 };
                assert_eq!(now, [7, if good { holds } else { 0 }, next, 5], "kind {kind:X} holds {holds:X}");
                if good { assert_eq!((ours[RCX], ours[R8]), (holds, kind)) }
            }
        }
    }

    #[test]
    fn the_place_is_in_the_order_of_its_name() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        assert_eq!((all.len(), all[EMPTY].at, NAMES[EMPTY]), (NAMES.len(), 0x1_43DE_94B0, "empty box opened"));
        let own = [&[0xF0, 0xFF, 0x81][..], &((COUNTS + EMPTY * 4) as u32).to_le_bytes()].concat();
        assert!(all[EMPTY].code.windows(7).any(|w| *w == own[..]));
    }
}
