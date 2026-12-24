//! A car keeps a list of what has damaged it (at +100h, how many at +FCh, some 6 KB each). Setting its health goes
//! through that list to take some out. The game stops only where the list ends to the byte: when it gets shorter in
//! the meantime, it is past the end and goes on through all memory there is. Seen in a game with a friend on
//! 24 December 2026, from SET_VEHICLE_BODY_HEALTH: 13 seconds of that, then a fault with the script lock held, and
//! the game stood still until it ended itself.
use super::{Code, Site, jump};

const PAST: usize = 129;
const SHORTER: usize = 130;

/// add rax, [rdi+100h]; cmp r14, rax; je: whether the list is through.
const PAST_IS: [u8; 16] = [0x48, 0x03, 0x87, 0, 1, 0, 0, 0x49, 0x39, 0xC6, 0x0F, 0x84, 0xAC, 0, 0, 0];
fn past(data: usize, back: usize, end: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&PAST_IS[..10]);
    let through = c.hop(0x74);
    let beyond = c.hop(0x77);
    c.put(&[0x4C, 0x3B, 0xB7, 0, 1, 0, 0]); // cmp r14, [rdi+100h]
    let moved = c.hop(0x72);
    c.put(&jump(back));
    [beyond, moved].into_iter().for_each(|h| c.land(h));
    c.count(data, PAST);
    c.land(through);
    c.put(&jump(end));
    c.0
}

/// mov rax, [rdi+100h]; mov ecx, [rdi+FCh]; lea r12, [r14+8]; lea r15, [rax+rcx*8]; cmp r12, r15; je: one is taken
/// out, and those after it move up. It has to be in the list still for that.
const SHORTER_IS: [u8; 26] = [
    0x48, 0x8B, 0x87, 0, 1, 0, 0, 0x8B, 0x8F, 0xFC, 0, 0, 0, 0x4D, 0x8D, 0x66, 8, 0x4C, 0x8D, 0x3C, 0xC8, 0x4D, 0x39, 0xFC, 0x74, 0x56,
];
fn shorter(data: usize, back: usize, last: usize, end: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&SHORTER_IS[..24]);
    let is_last = c.hop(0x74);
    let beyond = c.hop(0x77);
    c.put(&[0x49, 0x39, 0xC6]); // cmp r14, rax
    let moved = c.hop(0x72);
    c.put(&jump(back));
    [beyond, moved].into_iter().for_each(|h| c.land(h));
    c.count(data, SHORTER).put(&jump(end));
    c.land(is_last);
    c.put(&jump(last));
    c.0
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    const END_IS: [u8; 12] = [0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5E, 0x41];
    let site = |at: usize, expect: &'static [u8], code: Vec<u8>| Site { at: b + at, expect, code, out: Vec::new(), framed: 0 }.out(b + 0xFC_2825, &END_IS);
    vec![
        site(0xFC_2769, &PAST_IS, past(data, b + 0xFC_2779, b + 0xFC_2825)),
        site(0xFC_277B, &SHORTER_IS, shorter(data, b + 0xFC_2795, b + 0xFC_27EB, b + 0xFC_2825)).out(b + 0xFC_27EB, &[0xFF, 0xC9, 0x89, 0x8F, 0xFC, 0, 0, 0]),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::NAMES;
    use super::super::more::tests::{FLAGS, RAX, RCX, RSP, Rig, WAY, alike, at};
    use super::super::tests::{counted, made, thing};
    use super::*;
    const RDI: usize = 7;
    const R12: usize = 12;
    const R14: usize = 14;
    const R15: usize = 15;

    fn car(list: u64, n: u64) -> Vec<u64> {
        thing(&[(0xF8, n << 32), (0x100, list)])
    }

    #[test]
    fn the_walk_through_a_cars_damage_ends_with_the_list_or_past_it() {
        const LIST: u64 = 0x5_0000;
        let rig = Rig::new();
        let (code, data) = made(|d| past(d, rig.way(1), rig.way(2)));
        // Where it is now, in a list of four: in it, at its end, past it, and before it as the list has moved.
        for (i, way, count) in [(1, 1, 0), (3, 1, 0), (4, 2, 0), (5, 2, 1), (900, 2, 2), (-1, 2, 3)] {
            let c = car(LIST, 4);
            let regs = [(RAX, 32), (RDI, at(&c)), (R14, LIST.wrapping_add_signed(i * 8))];
            let [ours, straight] = [code, rig.way(way)].map(|to| rig.run(to, &regs));
            alike(&ours, &straight, &[RAX, FLAGS]);
            assert_eq!((ours[WAY], ours[RAX], ours[RSP], counted(data, PAST)), (u64::from(way), LIST + 32, straight[RSP], count), "{i}");
        }
    }

    #[test]
    fn one_is_taken_out_only_while_it_is_in_the_list() {
        const LIST: u64 = 0x5_0000;
        let rig = Rig::new();
        let (code, data) = made(|d| shorter(d, rig.way(1), rig.way(2), rig.way(3)));
        for (i, n, way, count) in [(0, 4, 1, 0), (2, 4, 1, 0), (3, 4, 2, 0), (0, 1, 2, 0), (4, 4, 3, 1), (0, 0, 3, 2), (7, 4, 3, 3), (-1, 4, 3, 4)] {
            let c = car(LIST, n);
            let here = LIST.wrapping_add_signed(i * 8);
            let regs = [(RDI, at(&c)), (R14, here)];
            let [ours, straight] = [code, rig.way(way)].map(|to| rig.run(to, &regs));
            alike(&ours, &straight, &[RAX, RCX, R12, R15, FLAGS]);
            assert_eq!([ours[WAY], ours[RAX], ours[RCX], ours[R12], ours[R15], ours[RSP]], [u64::from(way), LIST, n, here + 8, LIST + n * 8, straight[RSP]], "{i} of {n}");
            assert_eq!(counted(data, SHORTER), count);
        }
    }

    #[test]
    fn the_places_are_in_the_order_of_their_names() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        assert_eq!([PAST, SHORTER].map(|n| (all[n].at, NAMES[n])), [(0x1_40FC_2769, "damage list's end"), (0x1_40FC_277B, "damage list got shorter")]);
    }
}
