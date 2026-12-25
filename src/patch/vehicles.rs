//! Crashes others met on the same game build, most of them while driving or while cars came and went. In each the
//! game looks at once at something that isn't there any more (or not yet), and each guard takes the way the game's
//! own code has for nothing there. None of them has been seen at work in a running game yet.
//!
//! The places are from the crash reports and fixes of FasterMP's contributors
//! (https://github.com/traidy2222/FasterMP, GPL-3.0-or-later: issues 1074 and 1507, pull requests 945, 1568 and
//! 1597) and from the crash catalogue of AmericasM's contributors (https://github.com/Vonsek/AmericasM,
//! AGPL-3.0: issues 380, 396, 398, 414 and 417). Read there, looked up in the game's file and written anew for
//! this mod: no source of either was copied.
use super::{Code, Site, jump};

const RECORD: usize = 83;
const BODY: usize = 84;
const TARGET: usize = 85;
const SCENE: usize = 86;
const OWN: usize = 87;
const FLAG: usize = 88;
const PULL: usize = 89;
const HUNG: usize = 90;
const CHAIN: usize = 91;
const SHARED: usize = 92;
const SHARED_ON: usize = 93;
const GONE: usize = 94;
const SLOT: usize = 95;
const COMMAND: usize = 96;

/// cmp dword [r14+258h], 0; je: a car's record, asked while it is worked on. FasterMP had this one most often on
/// servers where people race.
const RECORD_IS: [u8; 14] = [0x41, 0x83, 0xBE, 0x58, 2, 0, 0, 0, 0x0F, 0x84, 0x8A, 0, 0, 0];
fn record(data: usize, back: usize, out: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x4D, 0x85, 0xF6]); // test r14, r14
    let none = c.hop(0x74);
    c.put(&RECORD_IS[..8]);
    let empty = c.hop(0x74);
    c.put(&jump(back));
    c.land(none);
    c.count(data, RECORD);
    c.land(empty);
    c.put(&jump(out));
    c.0
}

const BODY_IS: [u8; 16] = [0x48, 0x8B, 0x49, 0x20, 0x0F, 0xB6, 0x90, 0x8C, 3, 0, 0, 0xC4, 0x41, 0x30, 0x57, 0xC9];
fn body(data: usize, back: usize, without: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&BODY_IS[..4]).put(&[0x48, 0x85, 0xC9]); // test rcx, rcx
    let none = c.hop(0x74);
    c.put(&BODY_IS[4..]).put(&jump(back));
    c.land(none);
    c.count(data, BODY).put(&[0x48, 0x8B, 0x0F]).put(&jump(without)); // mov rcx, [rdi]
    c.0
}

const TARGET_IS: [u8; 15] = [0x48, 0x89, 0xCE, 0x48, 0x8B, 0x89, 0x88, 6, 0, 0, 0xE8, 0x16, 0xD4, 0xA8, 0x04];
fn target(data: usize, look: usize, back: usize, end: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&TARGET_IS[..10]).call(look).put(&[0x48, 0x85, 0xC0]); // test rax, rax
    let none = c.hop(0x74);
    c.put(&jump(back));
    c.land(none);
    c.count(data, TARGET).put(&[0xB0, 1]).put(&jump(end)); // mov al, 1
    c.0
}

/// mov rcx, [rsi+18h]; lea rdx, [rsp+20h]; mov r8, rdi; mov rax, [rcx]: who is asked about each thing in a scene's
/// list. With nobody to ask, it is a thing without a record. Seen by FasterMP after a player's copy was taken away.
const SCENE_IS: [u8; 15] = [0x48, 0x8B, 0x4E, 0x18, 0x48, 0x8D, 0x54, 0x24, 0x20, 0x49, 0x89, 0xF8, 0x48, 0x8B, 0x01];
fn scene(data: usize, back: usize, without: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&SCENE_IS[..4]).put(&[0x48, 0x85, 0xC9]); // test rcx, rcx
    let none = c.hop(0x74);
    c.put(&SCENE_IS[4..]).put(&jump(back));
    c.land(none);
    c.count(data, SCENE).put(&jump(without));
    c.0
}

const OWN_IS: [u8; 14] = [0x8B, 0x89, 0x9C, 0, 0, 0, 0xE8, 0x90, 0x56, 0x29, 0x04, 0x48, 0x85, 0xC0];
fn own(data: usize, look: usize, back: usize, without: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x85, 0xC9]); // test rcx, rcx
    let none = c.hop(0x74);
    c.put(&OWN_IS[..6]).call(look).put(&OWN_IS[11..]).put(&jump(back));
    c.land(none);
    c.count(data, OWN).put(&[0x31, 0xC0]).put(&jump(without)); // xor eax, eax
    c.0
}

const FLAG_IS: [u8; 15] = [0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x41, 8, 0x48, 0x89, 0xCF, 0x89, 0xD6];

const PULL_IS: [u8; 18] = [0x48, 0x8B, 0x14, 0x08, 0x48, 0x89, 0xD9, 0xC5, 0xF9, 0xC5, 0xE8, 0, 0x81, 0xCD, 0, 0, 1, 0];
fn pull(data: usize, back: usize, end: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&PULL_IS[..4]).put(&[0x48, 0x85, 0xD2]); // test rdx, rdx
    let none = c.hop(0x74);
    c.put(&PULL_IS[4..]).put(&jump(back));
    c.land(none);
    c.count(data, PULL);
    c.put(&[0xC5, 0xF8, 0x10, 0xB4, 0x24, 0x80, 0, 0, 0]); // vmovups xmm6, [rsp+80h]
    c.put(&[0xC5, 0xF8, 0x57, 0xC0]).put(&jump(end)); // vxorps xmm0, xmm0, xmm0
    c.0
}

const HUNG_IS: [u8; 16] = [0x48, 0x8B, 0x94, 0x0E, 0x78, 1, 0, 0, 0x66, 0xF0, 0xFF, 0x8A, 0xFE, 1, 0, 0];
const TURNS: u32 = 0x1_0000;
fn hung(data: usize, back: usize, next: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&HUNG_IS[..8]).put(&[0x48, 0x85, 0xD2]); // test rdx, rdx
    let there = c.hop(0x75);
    c.count(data, HUNG).put(&[0x41, 0xB8]).put(&TURNS.to_le_bytes()); // mov r8d, turns
    let again = c.0.len();
    c.put(&[0xF3, 0x90]).put(&HUNG_IS[..8]).put(&[0x48, 0x85, 0xD2]); // pause
    let now = c.hop(0x75);
    c.put(&[0x41, 0xFF, 0xC8]); // dec r8d
    let far = again as isize - (c.0.len() as isize + 2);
    c.put(&[0x75, far as i8 as u8]).put(&jump(next));
    [there, now].into_iter().for_each(|t| c.land(t));
    c.put(&HUNG_IS[8..]).put(&jump(back));
    c.0
}

const CHAIN_IS: [u8; 23] = [0x8B, 0x68, 4, 0x49, 0xBC, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x49, 0xBD, 0, 0, 0, 0, 1, 0, 0, 0];
fn chain(data: usize, back: usize, end: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x85, 0xC0]); // test rax, rax
    let none = c.hop(0x74);
    c.put(&CHAIN_IS).put(&jump(back));
    c.land(none);
    c.count(data, CHAIN).put(&[0xC7, 2, 0xFF, 0xFF, 0, 0]).put(&jump(end)); // mov dword [rdx], 0FFFFh
    c.0
}

const SHARED_IS: [u8; 18] = [0xE8, 0x4A, 0xDF, 0x67, 1, 0x48, 0x8B, 0x1E, 0x66, 0xF0, 0xFF, 0x43, 0x3A, 0xE9, 0x7B, 6, 0, 0];
fn shared(data: usize, look: usize, end: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.call(look).put(&SHARED_IS[5..8]).put(&[0x48, 0x85, 0xDB]); // test rbx, rbx
    let none = c.hop(0x74);
    c.put(&SHARED_IS[8..13]).put(&jump(end));
    c.land(none);
    c.count(data, SHARED).put(&jump(end));
    c.0
}

const SHARED_ON_IS: [u8; 15] = [0x48, 0x89, 0xF1, 0x48, 0x89, 0xC2, 0xE8, 0x37, 0x43, 0x14, 0xFB, 0x48, 0x8B, 0x4E, 8];
fn shared_on(data: usize, hang: usize, back: usize, end: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x85, 0xC0]); // test rax, rax
    let none = c.hop(0x74);
    c.put(&SHARED_ON_IS[..6]).call(hang).put(&SHARED_ON_IS[11..]).put(&jump(back));
    c.land(none);
    c.count(data, SHARED_ON).put(&jump(end));
    c.0
}

const GONE_IS: [u8; 17] = [0x44, 0x8B, 0xB8, 0xA0, 6, 0, 0, 0x41, 0xF6, 0xC7, 0x0A, 0x0F, 0x85, 0x4C, 1, 0, 0];
fn gone(data: usize, back: usize, end: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&[0x48, 0x85, 0xC0]); // test rax, rax
    let none = c.hop(0x74);
    c.put(&GONE_IS[..11]);
    let left = c.hop(0x75);
    c.put(&jump(back));
    c.land(none);
    c.count(data, GONE);
    c.land(left);
    c.put(&jump(end));
    c.0
}

const SLOT_IS: [u8; 15] = [0x85, 0xC0, 0x49, 0x0F, 0x45, 0xFF, 0x8B, 0xAF, 0xE8, 0, 0, 0, 0x48, 0x89, 0xF9];
fn slot(data: usize, back: usize, next: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&SLOT_IS[..6]).put(&[0x48, 0x85, 0xFF]); // test rdi, rdi
    let none = c.hop(0x74);
    c.put(&SLOT_IS[6..]).put(&jump(back));
    c.land(none);
    c.count(data, SLOT).put(&jump(next));
    c.0
}

const COMMAND_IS: [u8; 14] = [0x48, 0x8B, 0x11, 0x45, 0x31, 0xC0, 0x48, 0x8B, 0x42, 8, 0x48, 0x83, 0xC2, 0x74];
fn command(data: usize, back: usize) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&COMMAND_IS[..3]).put(&[0x48, 0x85, 0xD2]); // test rdx, rdx
    let none = c.hop(0x74);
    c.put(&COMMAND_IS[3..]).put(&[0x48, 0x85, 0xC0]); // test rax, rax
    let none2 = c.hop(0x74);
    c.put(&jump(back));
    [none, none2].into_iter().for_each(|n| c.land(n));
    c.count(data, COMMAND).put(&[0xC3]);
    c.0
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let site = |at: usize, expect: &'static [u8], code: Vec<u8>| Site { at: b + at, expect, code, out: Vec::new(), framed: 0 };
    vec![
        site(0x4FE_1A18, &RECORD_IS, record(data, b + 0x4FE_1A26, b + 0x4FE_1AB0))
            .out(b + 0x4FE_1AB0, &[0xC5, 0xF8, 0x57, 0xC0, 0xC5, 0xF8, 0x28, 0xB4, 0x24, 0x30, 2, 0, 0]),
        site(0x4E2_864F, &BODY_IS, body(data, b + 0x4E2_865F, b + 0x4E2_7FBC))
            .out(b + 0x4E2_7FBC, &[0x48, 0x8B, 0x59, 0x20, 0x48, 0x85, 0xDB, 0x0F, 0x85]),
        site(0x57_4D8B, &TARGET_IS, target(data, b + 0x500_21B0, b + 0x57_4D9A, b + 0x57_4DB2))
            .out(b + 0x57_4DB2, &[0xC5, 0xF8, 0x28, 0x74, 0x24, 0x40, 0x48, 0x83, 0xC4, 0x50, 0x5E, 0xC3]),
        site(0xC4_73D9, &SCENE_IS, scene(data, b + 0xC4_73E8, b + 0xC4_7409))
            .out(b + 0xC4_7409, &[0x4C, 0x89, 0x7C, 0x24, 0x20, 0xC7, 0x44, 0x24, 0x64, 0, 0, 0, 0]),
        site(0xF9_1725, &OWN_IS, own(data, b + 0x522_6DC0, b + 0xF9_1733, b + 0xF9_1735))
            .out(b + 0xF9_1733, &[0x75, 0x72, 0xC5, 0xF8, 0x28, 0x05, 0x13, 0xA2, 0x23, 8]),
        site(0x4ED_B730, &FLAG_IS, super::third::nothing(data, FLAG, &FLAG_IS, b + 0x4ED_B73F)),
        site(0x5CA_E9D9, &PULL_IS, pull(data, b + 0x5CA_E9EB, b + 0x5CA_EBE2))
            .out(b + 0x5CA_EBE2, &[0xC5, 0xF8, 0x29, 6, 0x48, 0x81, 0xC4, 0xD8, 0, 0, 0, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xC3]),
        site(0x395_D5B2, &HUNG_IS, hung(data, b + 0x395_D5C2, b + 0x395_D5CE)).out(b + 0x395_D5CE, &[0x48, 0x83, 0xC1, 8, 0x48, 0x39, 0xC8, 0x75, 0xDB]),
        site(0x4E7_F1A9, &CHAIN_IS, chain(data, b + 0x4E7_F1C0, b + 0x4E7_F2F1))
            .out(b + 0x4E7_F2F1, &[0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3]),
        site(0x33_8221, &SHARED_IS, shared(data, b + 0x19B_6170, b + 0x33_88AE)).out(b + 0x33_88AE, &[0xC5, 0xF8, 0x28, 0xB4, 0x24, 0x80, 0, 0, 0]),
        site(0x51F_372E, &SHARED_ON_IS, shared_on(data, b + 0x33_7A70, b + 0x51F_373D, b + 0x51F_36FB)).out(b + 0x51F_36FB, &[0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3]),
        site(0x236_3D4C, &GONE_IS, gone(data, b + 0x236_3D5D, b + 0x236_3EA9)).out(b + 0x236_3EA9, &[0x48, 0x85, 0xF6, 0x0F, 0x95, 0xC0, 0x48, 0x83, 0xC4, 0x60]),
        site(0x76_4424, &SLOT_IS, slot(data, b + 0x76_4433, b + 0x76_4453)).out(b + 0x76_4453, &[0x49, 0xFF, 0xC4, 0x4C, 0x39, 0xE3, 0x75, 0xAC]),
        site(0x286_6D00, &COMMAND_IS, command(data, b + 0x286_6D0E)),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::more::tests::{FLAGS, KEPT, R14, RAX, RBP, RCX, RDI, RDX, RSI, RSP, Rig, WAY, XMM0, alike, at, called, mark};
    use super::super::tests::{counted, made, thing};
    use super::super::{COUNTS, NAMES};
    use super::*;

    const RBX: usize = 3;
    const R8: usize = 8;
    const R15: usize = 15;

    fn says(n: u64) -> usize {
        made(|_| [&[0x48, 0xB8], &n.to_le_bytes()[..], &[0xC3]].concat()).0
    }
    fn as_the_game(rig: &Rig, (code, data): (usize, usize), n: usize, is: &[u8], regs: &[(usize, u64)], but: &[usize]) -> [u64; 19] {
        let [ours, theirs] = [code, rig.games(is)].map(|c| rig.run(c, regs));
        alike(&ours, &theirs, but);
        assert_eq!((ours[WAY], ours[RSP], counted(data, n)), (1, theirs[RSP], 0));
        ours
    }
    fn passed_over(rig: &Rig, (code, data): (usize, usize), n: usize, way: u8, regs: &[(usize, u64)], but: &[usize]) -> [u64; 19] {
        let before = counted(data, n);
        let [ours, straight] = [code, rig.way(way)].map(|c| rig.run(c, regs));
        alike(&ours, &straight, &[but, &[FLAGS]].concat());
        assert_eq!((ours[WAY], ours[RSP], counted(data, n)), (u64::from(way), straight[RSP], before + 1));
        ours
    }

    #[test]
    fn a_car_without_a_record_has_nothing_to_do() {
        let rig = Rig::new();
        let code = made(|d| record(d, rig.way(1), rig.way(2)));
        for (holds, way) in [(7, 1), (0, 2)] {
            let car = thing(&[(0x258, holds)]);
            let regs = [(R14, at(&car))];
            let [ours, straight] = [code.0, rig.way(way)].map(|c| rig.run(c, &regs));
            alike(&ours, &straight, &[FLAGS]);
            assert_eq!((ours[WAY], ours[RSP], counted(code.1, RECORD)), (u64::from(way), straight[RSP], 0));
        }
        passed_over(&rig, code, RECORD, 2, &[(R14, 0)], &[]);
    }

    #[test]
    fn a_body_that_hangs_on_nothing_takes_the_games_way_for_that() {
        let rig = Rig::new();
        let code = made(|d| body(d, rig.way(1), rig.way(2)));
        let kind = thing(&[(0x388, 5 << 32)]);
        let (hung, loose, own) = (thing(&[(0x20, 0x77)]), thing(&[]), thing(&[(0, 0x99)]));
        let regs = |link| [(RCX, link), (RAX, at(&kind)), (RDI, at(&own))];
        let out = as_the_game(&rig, code, BODY, &BODY_IS, &regs(at(&hung)), &[FLAGS]);
        assert_eq!((out[RCX], out[RDX]), (0x77, 5));
        assert_eq!(passed_over(&rig, code, BODY, 2, &regs(at(&loose)), &[RCX])[RCX], 0x99);
    }

    #[test]
    fn a_target_that_is_gone_is_nothing_to_go_by() {
        let rig = Rig::new();
        let someone = thing(&[(0x688, 0x55)]);
        let same = made(|_| vec![0x48, 0x89, 0xC8, 0xC3]).0; // mov rax, rcx; ret
        let (code, data) = made(|d| target(d, same, rig.way(1), rig.way(2)));
        let out = rig.run(code, &[(RCX, at(&someone))]);
        assert!(KEPT.iter().all(|r| *r == RSI || out[*r] == mark(*r)));
        assert_eq!((out[WAY], out[RAX], out[RSI], counted(data, TARGET)), (1, 0x55, at(&someone), 0));
        let code = made(|d| target(d, says(0), rig.way(1), rig.way(2)));
        let out = passed_over(&rig, code, TARGET, 2, &[(RCX, at(&someone))], &[RAX, RCX, RSI]);
        assert_eq!((out[RAX] & 0xFF, out[RSI]), (1, at(&someone)));
    }

    #[test]
    fn a_scene_with_nobody_to_ask_goes_on_as_without_a_record() {
        let rig = Rig::new();
        let code = made(|d| scene(d, rig.way(1), rig.way(2)));
        let who = thing(&[(0, 0x1234)]);
        let list = thing(&[(0x18, at(&who))]);
        let out = as_the_game(&rig, code, SCENE, &SCENE_IS, &[(RSI, at(&list))], &[FLAGS]);
        assert_eq!((out[RAX], out[RCX], out[R8]), (0x1234, at(&who), mark(RDI)));
        assert_eq!(passed_over(&rig, code, SCENE, 2, &[(RSI, at(&thing(&[])))], &[RCX])[RCX], 0);
    }

    #[test]
    fn without_an_own_character_nothing_of_theirs_is_found() {
        const ZERO: u64 = 0x40;
        let rig = Rig::new();
        let me = thing(&[(0x98, 0x42 << 32)]);
        for found in [0, 0x5000] {
            let (code, data) = made(|d| own(d, says(found), rig.way(1), rig.way(2)));
            let out = rig.run(code, &[(RCX, at(&me))]);
            assert!(KEPT.iter().all(|r| out[*r] == mark(*r)));
            assert_eq!((out[WAY], out[RAX], out[RCX], out[FLAGS] & ZERO != 0, counted(data, OWN)), (1, found, 0x42, found == 0, 0));
        }
        let code = made(|d| own(d, says(1), rig.way(1), rig.way(2)));
        assert_eq!(passed_over(&rig, code, OWN, 2, &[(RCX, 0)], &[RAX])[RAX], 0);
    }

    #[test]
    fn nobody_has_no_flag() {
        let rig = Rig::new();
        let rest = made(|_| vec![0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3]).0;
        let (code, data) = made(|d| super::super::third::nothing(d, FLAG, &FLAG_IS, rest));
        let go = called(&rig, code);
        let who = thing(&[(8, 0x66)]);
        for (asked, answer, count) in [(at(&who), 0x66, 0), (0, 0, 1)] {
            let out = rig.run(go, &[(RCX, asked)]);
            assert!(KEPT.iter().all(|r| out[*r] == mark(*r)));
            assert_eq!((out[WAY], out[RAX], counted(data, FLAG)), (1, answer, count));
        }
    }

    #[inline(never)]
    fn with_xmm6_kept<T>(f: impl FnOnce() -> T) -> T {
        let r = f();
        // SAFETY: no code at all; it only has this function keep the register.
        unsafe { std::arch::asm!("", out("xmm6") _) };
        r
    }

    #[test]
    fn a_part_without_an_owner_is_not_pulled() {
        let rig = Rig::new();
        let code = made(|d| pull(d, rig.way(1), rig.way(2)));
        let owners = thing(&[(0x30, 0x88)]);
        let regs = |place| [(RAX, at(&owners)), (RCX, place)];
        let out = as_the_game(&rig, code, PULL, &PULL_IS, &regs(0x30), &[]);
        assert_eq!((out[RDX], out[RCX], out[RBP]), (0x88, mark(RBX), 0x1_0000));
        let out = with_xmm6_kept(|| passed_over(&rig, code, PULL, 2, &regs(0x40), &[RDX]));
        assert_eq!((out[RDX], out[XMM0]), (0, 0));
    }

    #[test]
    fn what_is_being_hung_on_is_waited_for_but_not_for_ever() {
        use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
        let rig = Rig::new();
        let users = |n: u64| thing(&[(0x1F8, n << 48)]);
        for n in [1, 2] {
            let code = made(|d| hung(d, rig.way(1), rig.way(2)));
            let (ours, theirs) = (users(n), users(n));
            let [a, b] = [(code.0, &ours), (rig.games(&HUNG_IS), &theirs)].map(|(c, on)| {
                let first = thing(&[(0x180, at(on))]);
                rig.run(c, &[(RSI, at(&first)), (RCX, 8)])
            });
            // SAFETY: ours, and the code that wrote there is done.
            let left = unsafe { (at(&ours) as *const u64).add(0x1F8 / 8).read_volatile() } >> 48;
            alike(&a, &b, &[RSI, RDX]);
            assert_eq!((a[WAY], a[RDX], left, counted(code.1, HUNG)), (1, at(&ours), n - 1, 0));
        }
        let code = made(|d| hung(d, rig.way(1), rig.way(2)));
        passed_over(&rig, code, HUNG, 2, &[(RSI, at(&thing(&[]))), (RCX, 8)], &[RDX, R8]);
        let one = users(1000);
        let there = (0..50).any(|_| {
            let first: Vec<AtomicU64> = (0..0x100).map(|_| AtomicU64::new(0)).collect();
            let (before, ready) = (counted(code.1, HUNG), std::sync::atomic::AtomicBool::new(false));
            std::thread::scope(|s| {
                s.spawn(|| {
                    ready.store(true, SeqCst);
                    while counted(code.1, HUNG) == before {
                        std::hint::spin_loop();
                    }
                    first[0x180 / 8].store(at(&one), SeqCst);
                });
                // Only once it looks: a new thread may begin later than the code waits, on a small and busy machine.
                while !ready.load(SeqCst) {
                    std::thread::yield_now();
                }
                rig.run(code.0, &[(RSI, first.as_ptr() as u64), (RCX, 8)])[WAY] == 1
            })
        });
        assert!(there);
    }

    #[test]
    fn a_chain_given_back_already_is_no_chain() {
        let rig = Rig::new();
        let code = made(|d| chain(d, rig.way(1), rig.way(2)));
        let link = thing(&[(0, 9 << 32)]);
        assert_eq!(as_the_game(&rig, code, CHAIN, &CHAIN_IS, &[(RAX, at(&link))], &[FLAGS])[RBP], 9);
        let number = thing(&[(0, 0x5_1234_5678)]);
        passed_over(&rig, code, CHAIN, 2, &[(RAX, 0), (RDX, at(&number))], &[]);
        // SAFETY: ours, and the code that wrote there is done.
        assert_eq!(unsafe { number.as_ptr().read_volatile() }, 0x5_0000_FFFF);
    }

    #[test]
    fn what_is_shared_but_not_found_is_neither_counted_nor_hung_on() {
        let rig = Rig::new();
        let (code, data) = made(|d| shared(d, says(3), rig.way(1)));
        let users = thing(&[(0x38, 4 << 16)]);
        for (what, count) in [(at(&users), 0), (0, 1)] {
            let out = rig.run(code, &[(RSI, at(&thing(&[(0, what)])))]);
            assert!(KEPT.iter().all(|r| [RBX, RSI].contains(r) || out[*r] == mark(*r)));
            assert_eq!((out[WAY], out[RBX], counted(data, SHARED)), (1, what, count));
        }
        // SAFETY: ours, and the code that wrote there is done.
        assert_eq!(unsafe { users.as_ptr().add(0x38 / 8).read_volatile() }, 5 << 16);

        let hang = made(|_| vec![0x48, 0x89, 0x51, 8, 0xC3]).0;
        let code = made(|d| shared_on(d, hang, rig.way(1), rig.way(2)));
        let on = thing(&[(8, 0x11)]);
        let out = rig.run(code.0, &[(RSI, at(&on)), (RAX, 0x22)]);
        assert!(KEPT.iter().all(|r| *r == RSI || out[*r] == mark(*r)));
        assert_eq!((out[WAY], out[RCX], out[RDX], counted(code.1, SHARED_ON)), (1, 0x22, 0x22, 0));
        passed_over(&rig, code, SHARED_ON, 2, &[(RSI, at(&on)), (RAX, 0)], &[]);
        // SAFETY: as above.
        assert_eq!(unsafe { on.as_ptr().add(1).read_volatile() }, 0x22);
    }

    #[test]
    fn a_car_that_is_gone_already_is_not_taken_away_again() {
        let rig = Rig::new();
        let code = made(|d| gone(d, rig.way(1), rig.way(2)));
        for (flags, way) in [(0x105, 1), (0x102, 2), (8, 2)] {
            let car = thing(&[(0x6A0, flags)]);
            let out = rig.run(code.0, &[(RAX, at(&car))]);
            assert!(KEPT.iter().all(|r| *r == R15 || out[*r] == mark(*r)));
            assert_eq!((out[WAY], out[R15], counted(code.1, GONE)), (way, flags, 0));
        }
        passed_over(&rig, code, GONE, 2, &[(RAX, 0)], &[]);
    }

    #[test]
    fn a_free_place_in_the_list_is_passed_over() {
        let rig = Rig::new();
        let code = made(|d| slot(d, rig.way(1), rig.way(2)));
        let one = thing(&[(0xE8, 0x31)]);
        let out = as_the_game(&rig, code, SLOT, &SLOT_IS, &[(RAX, 0), (RDI, at(&one)), (R15, 0)], &[FLAGS]);
        assert_eq!((out[RBP], out[RCX]), (0x31, at(&one)));
        assert_eq!(passed_over(&rig, code, SLOT, 2, &[(RAX, 1), (RDI, at(&one)), (R15, 0)], &[RDI])[RDI], 0);
    }

    #[test]
    fn a_late_command_about_someone_gone_does_nothing() {
        let rig = Rig::new();
        let rest = made(|_| vec![0xC3]).0;
        let (code, data) = made(|d| command(d, rest));
        let go = called(&rig, code);
        let who = thing(&[]);
        let (part, left) = (thing(&[(8, at(&who))]), thing(&[]));
        for (n, (about, count)) in [(at(&part), 0), (at(&left), 1), (0, 2)].into_iter().enumerate() {
            let out = rig.run(go, &[(RCX, at(&thing(&[(0, about)])))]);
            assert!(KEPT.iter().all(|r| out[*r] == mark(*r)));
            assert_eq!((out[WAY], counted(data, COMMAND)), (1, count));
            if n == 0 {
                assert_eq!((out[RAX], out[RDX], out[R8]), (at(&who), at(&part) + 0x74, 0));
            }
        }
    }

    #[test]
    fn the_vehicles_places_are_in_the_order_of_their_names() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        for (n, at, name) in [
            (RECORD, 0x4FE_1A18, "car record"), (BODY, 0x4E2_864F, "body link"), (TARGET, 0x57_4D8B, "target gone"), (SCENE, 0xC4_73D9, "scene list"),
            (OWN, 0xF9_1725, "own character gone"), (FLAG, 0x4ED_B730, "nobody's flag"), (PULL, 0x5CA_E9D9, "part's owner"),
            (HUNG, 0x395_D5B2, "hung on"), (CHAIN, 0x4E7_F1A9, "chain given back"), (SHARED, 0x33_8221, "shared thing"),
            (SHARED_ON, 0x51F_372E, "shared thing hung on"), (GONE, 0x236_3D4C, "car gone already"), (SLOT, 0x76_4424, "free place"),
            (COMMAND, 0x286_6D00, "late command"),
        ] {
            assert_eq!((all[n].at, NAMES[n]), (0x1_4000_0000 + at, name));
            let counts: Vec<&[u8]> = all[n].code.windows(7).filter(|w| w[..3] == [0xF0, 0xFF, 0x81]).map(|w| &w[3..]).collect();
            assert_eq!(counts, [((COUNTS + n * 4) as u32).to_le_bytes()], "{name}");
        }
    }
}
