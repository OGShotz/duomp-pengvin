//! Parts that come off a car wait in a list. The game takes them out of it when it makes the car's parts anew, on any of
//! its threads, and looks at each without asking whether it is one: a host's game ended there while a friend's car got
//! its paint and parts (title+3D430D4, 26 December 2026). Every part lies in the game's one book of them, within
//! 4 GB of where that begins. What lies elsewhere is passed over now.
use super::{Code, Site, jump};

const NO_PART: usize = 153;

/// mov r13, [r12]; mov eax, [rsi+2ACh]; test rax, rax; je (none stay on)
const TAKEN_IS: [u8; 19] = [0x4D, 0x8B, 0x2C, 0x24, 0x8B, 0x86, 0xAC, 2, 0, 0, 0x48, 0x85, 0xC0, 0x0F, 0x84, 0x25, 2, 0, 0];

/// r12 is the place in the list, r14 the last one. `book` holds the address of the book.
fn taken(data: usize, book: usize, again: usize, back: usize, none: usize, end: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&TAKEN_IS[..4]);
    c.put(&[0x48, 0xB9]).put(&book.to_le_bytes()).put(&[0x48, 0x8B, 0x09]); // mov rcx, book; mov rcx, [rcx]
    c.put(&[0x4C, 0x89, 0xEA, 0x48, 0x29, 0xCA, 0x48, 0xC1, 0xEA, 32]); // mov rdx, r13; sub rdx, rcx; shr rdx, 32
    let no_part = c.hop(0x75);
    c.put(&TAKEN_IS[4..13]);
    let nothing = c.hop(0x74);
    c.put(&jump(back));
    c.land(nothing);
    c.put(&jump(none));
    c.land(no_part);
    c.count(data, NO_PART);
    c.put(&[0x4D, 0x39, 0xF4, 0x4D, 0x8D, 0x64, 0x24, 8]); // cmp r12, r14; lea r12, [r12+8]
    let last = c.hop(0x74);
    c.put(&jump(again));
    c.land(last);
    c.put(&jump(end));
    c.0
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let at = b + 0x3D4_30BA;
    let code = taken(data, b + 0xAB8_3EC0, at, b + 0x3D4_30CD, b + 0x3D4_32F2, b + 0x3D4_33EC);
    vec![Site { at, expect: &TAKEN_IS, code, out: Vec::new(), framed: 0 }
        .out(b + 0x3D4_30CD, &[0x48, 0x8B, 0xAE, 0xB0, 2, 0, 0, 0x41, 0x8B, 0x5D, 0x20])
        .out(b + 0x3D4_32F2, &[0x48, 0x8B, 0x4E, 8])
        .out(b + 0x3D4_33EC, &[0x48, 0x8B, 0xBE, 0x90, 2, 0, 0])]
}

#[cfg(test)]
mod tests {
    use super::super::more::tests::{FLAGS, RCX, RDX, RSI, Rig, WAY, alike, at, mark};
    use super::super::tests::{counted, made, thing};
    use super::super::{COUNTS, NAMES};
    use super::*;
    const R12: usize = 12;
    const R13: usize = 13;
    const R14: usize = 14;

    #[test]
    fn a_part_is_taken_off_as_before_and_what_is_none_is_passed_over() {
        let rig = Rig::new();
        let begin = 0x1_2345_0000u64;
        let book = [begin];
        let (code, data) = made(|d| taken(d, at(&book) as usize, rig.way(4), rig.way(1), rig.way(2), rig.way(3)));
        let mut passed = 0;
        for stay in [0u64, 7] {
            let car = thing(&[(0x2A8, stay << 32)]);
            for part in [begin + 0x40, begin + 0xFFFF_FFF8, 0, 8, begin - 8, begin + (1 << 32), 1 << 47, u64::MAX] {
                let list = [part, 0x55];
                for last in [0, 8] {
                    let good = part >= begin && part - begin < 1 << 32;
                    let r = rig.run(code, &[(RSI, at(&car)), (R12, at(&list)), (R14, at(&list) + last)]);
                    let way = if !good { if last == 0 { 3 } else { 4 } } else if stay == 0 { 2 } else { 1 };
                    passed += u32::from(!good);
                    assert_eq!((r[WAY], r[R13], r[R12], counted(data, NO_PART)), (way, part, at(&list) + if good { 0 } else { 8 }, passed), "{part:X} {last}");
                    if good {
                        assert_eq!(r[0], stay);
                        // As the game's own code leaves it, but for two registers it fills anew before it reads them.
                        const OWN: [u8; 13] = [0x4D, 0x8B, 0x2C, 0x24, 0x8B, 0x86, 0xAC, 2, 0, 0, 0x48, 0x85, 0xC0];
                        let own = rig.run(rig.games(&OWN), &[(RSI, at(&car)), (R12, at(&list)), (R14, at(&list) + last)]);
                        alike(&r, &own, &[RCX, RDX, FLAGS, WAY]);
                    } else {
                        assert_eq!((r[0], r[RSI]), (mark(0), at(&car)));
                    }
                }
            }
        }
    }

    #[test]
    fn the_place_is_in_the_order_of_its_name() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        assert_eq!((all.len(), all[NO_PART].at, NAMES[NO_PART]), (NAMES.len(), 0x1_43D4_30BA, "no part to take off"));
        let own = [&[0xF0, 0xFF, 0x81][..], &((COUNTS + NO_PART * 4) as u32).to_le_bytes()].concat();
        assert!(all[NO_PART].code.windows(7).any(|w| *w == own[..]));
    }
}
