//! A wheel whose ground is taken away while the game works on it touches nothing.
//!
//! Each wheel holds by number which body it stands on. The game looks whether that is still there and then reads the
//! number a second time without looking. Moving or turning a car empties it for every wheel, in the game's own work and
//! by SET_ENTITY_COORDS_NO_OFFSET and SET_ENTITY_HEADING, which this mod uses on cars. The crash at 0x26EA7A is that,
//! twice in the log a player sent on 2026-12-22; whether it was one of our calls isn't known.
//!
//! FasterMP (https://github.com/traidy2222/FasterMP, GPL-3.0-or-later) and GotTwoApples guard the first place too.
//! Written anew here, with the look the game itself does a little earlier. Not seen at work in a running game yet.
use super::{Code, Site, jump};

const GROUND: usize = 109;
const GROUND_SPEED: usize = 110;

const GROUND_IS: [u8; 15] = [0x41, 0x0F, 0xB7, 0xC8, 0xC1, 0xE1, 0x04, 0x48, 0x8B, 0x14, 0x08, 0x8B, 0x4C, 0x24, 0x30];
fn ground(data: usize, back: usize, nothing: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x44, 0x89, 0xC2, 0xC1, 0xEA, 16]); // mov edx, r8d; shr edx, 16: how often the number was given out
    c.put(&GROUND_IS[..7]).put(&[0x66, 0x39, 0x54, 0x08, 0x08]); // cmp [rax+rcx+8], dx
    let other = c.hop(0x75);
    c.put(&GROUND_IS[7..11]).put(&[0x48, 0x85, 0xD2]); // test rdx, rdx
    let none = c.hop(0x74);
    c.put(&GROUND_IS[11..]).put(&jump(back));
    c.land(other);
    c.land(none);
    c.count(data, GROUND).put(&jump(nothing));
    c.0
}

const GROUND_SPEED_IS: [u8; 14] = [0x41, 0x0F, 0xB7, 0xD0, 0xC1, 0xE2, 0x04, 0x48, 0x8B, 0x14, 0x11, 0x48, 0x89, 0xF1];
fn ground_speed(data: usize, back: usize, nothing: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x44, 0x89, 0xC0, 0xC1, 0xE8, 16]); // mov eax, r8d; shr eax, 16
    c.put(&GROUND_SPEED_IS[..7]).put(&[0x66, 0x39, 0x44, 0x11, 0x08]); // cmp [rcx+rdx+8], ax
    let other = c.hop(0x75);
    c.put(&GROUND_SPEED_IS[7..11]).put(&[0x48, 0x85, 0xD2]); // test rdx, rdx
    let none = c.hop(0x74);
    c.put(&GROUND_SPEED_IS[11..]).put(&jump(back));
    c.land(other);
    c.land(none);
    c.count(data, GROUND_SPEED);
    c.put(&[0xC5, 0xF8, 0x57, 0xC0, 0x48, 0x89, 0xF9]).put(&jump(nothing)); // vxorps xmm0, xmm0, xmm0; mov rcx, rdi
    c.0
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let site = |at: usize, expect: &'static [u8], code: Vec<u8>| Site { at: b + at, expect, code, out: Vec::new(), framed: 0 };
    vec![
        site(0x2C_7B31, &GROUND_IS, ground(data, b + 0x2C_7B40, b + 0x2C_7812))
            .out(b + 0x2C_7812, &[0x4D, 0x8D, 0x8C, 0x3E, 0x10, 0x1C, 0, 0, 0x31, 0xC0]),
        site(0x518_DC35, &GROUND_SPEED_IS, ground_speed(data, b + 0x518_DC43, b + 0x518_DAF1))
            .out(b + 0x518_DAF1, &[0x48, 0x8B, 0xB1, 0x88, 0x11, 0, 0]),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::more::tests::{FLAGS, RAX, RCX, RDI, RDX, RSI, RSP, Rig, WAY, XMM0, alike, at};
    use super::super::tests::{counted, made, thing};
    use super::super::{COUNTS, NAMES};
    use super::*;

    const R8: usize = 8;

    const CASES: [(u64, u64, u64, bool); 5] = [
        (0x7_0003, 0x55, 7, true),
        (0xABCD_0000_0007_0003, 0x55, 7, true),
        (0x7_0003, 0, 7, false),
        (0x7_0003, 0x55, 8, false),
        (0xFFFF_FFFF_0000_0000, 0x55, 7, false),
    ];

    #[test]
    fn a_wheel_whose_ground_went_touches_nothing() {
        let rig = Rig::new();
        let code = made(|d| ground(d, rig.way(1), rig.way(2)));
        let mut gone = 0;
        for (number, body, times, holds) in CASES {
            let table = thing(&[(0x30, body), (0x38, times)]);
            let regs = [(RAX, at(&table)), (R8, number)];
            let way = if holds { 1 } else { 2 };
            let theirs = if holds { rig.games(&GROUND_IS) } else { rig.way(way) };
            let [ours, theirs] = [code.0, theirs].map(|c| rig.run(c, &regs));
            // rcx is read from the game's frame at the end, which here is whatever the test left there.
            alike(&ours, &theirs, if holds { &[FLAGS, RCX] } else { &[FLAGS, RCX, RDX] });
            gone += u32::from(!holds);
            assert_eq!((ours[WAY], ours[RSP], counted(code.1, GROUND)), (u64::from(way), theirs[RSP], gone));
            assert!(!holds || ours[RDX] == body);
        }
    }

    #[test]
    fn ground_that_went_stands_still() {
        let rig = Rig::new();
        let code = made(|d| ground_speed(d, rig.way(1), rig.way(2)));
        let mut gone = 0;
        for (number, body, times, holds) in CASES {
            let table = thing(&[(0x30, body), (0x38, times)]);
            let regs = [(RCX, at(&table)), (R8, number)];
            let way = if holds { 1 } else { 2 };
            let theirs = if holds { rig.games(&GROUND_SPEED_IS) } else { rig.way(way) };
            let [ours, theirs] = [code.0, theirs].map(|c| rig.run(c, &regs));
            alike(&ours, &theirs, if holds { &[FLAGS, RAX] } else { &[FLAGS, RAX, RCX, RDX, XMM0] });
            gone += u32::from(!holds);
            assert_eq!((ours[WAY], ours[RSP], counted(code.1, GROUND_SPEED)), (u64::from(way), theirs[RSP], gone));
            if holds {
                assert_eq!((ours[RDX], ours[RCX]), (body, ours[RSI]));
            } else {
                assert_eq!((ours[XMM0], ours[RCX]), (0, ours[RDI]));
            }
        }
    }

    #[test]
    fn the_places_are_in_the_order_of_their_names() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        for (n, at, name) in [(GROUND, 0x2C_7B31, "wheel's ground"), (GROUND_SPEED, 0x518_DC35, "speed of a wheel's ground")] {
            assert_eq!((all[n].at, NAMES[n]), (0x1_4000_0000 + at, name));
            let own = [&[0xF0, 0xFF, 0x81][..], &((COUNTS + n * 4) as u32).to_le_bytes()].concat();
            assert!(all[n].code.windows(7).any(|w| *w == own[..]));
        }
    }
}
