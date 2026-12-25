//! Someone has a part that says how fast they turn and what they lean on. It is updated on another thread, and it
//! points to the one it is of. When that one is taken away in the meantime the pointer is cleared first: the update
//! read at 8 and the game ended (title+5429EC, 25 December 2026, while playing with a friend). Each step of the
//! update takes the pointer anew, so each one looks now, and a part that is nobody's any more is left as it is.
use super::{Code, Site, jump};

const FIRST: usize = 148;

struct Step {
    at: usize,
    is: &'static [u8],
    /// test r, r: the register the pointer went into, by the first four bytes of `is`.
    test: [u8; 3],
    /// Where the step ends by itself, or the bytes that end it when it goes on from there.
    end: End,
}
enum End {
    At(usize, &'static [u8]),
    Here(&'static [u8]),
}
use End::{At, Here};

const STEPS: [Step; 5] = [
    // mov r15, [rcx+38h]; mov rsi, rcx; mov cl, [r15+62BEh]
    Step { at: 0x52F_7288, is: &[0x4C, 0x8B, 0x79, 0x38, 0x48, 0x89, 0xCE, 0x41, 0x8A, 0x8F, 0xBE, 0x62, 0, 0], test: [0x4D, 0x85, 0xFF], end: At(0x52F_7311, &[0xC5, 0xF8, 0x28, 0x74, 0x24, 0x20, 0xC5, 0xF8, 0x28, 0x7C, 0x24, 0x30]) },
    // mov r15, [rcx+38h]; vmovss xmm6, [rcx+40h]; mov rsi, rcx; mov bl, [rcx+52h]
    Step { at: 0x6F_6C17, is: &[0x4C, 0x8B, 0x79, 0x38, 0xC5, 0xFA, 0x10, 0x71, 0x40, 0x48, 0x89, 0xCE, 0x8A, 0x59, 0x52], test: [0x4D, 0x85, 0xFF], end: Here(&[0xC5, 0xF8, 0x28, 0x74, 0x24, 0x20, 0xC5, 0xF8, 0x28, 0x7C, 0x24, 0x30, 0x48, 0x83, 0xC4, 0x40, 0x5B, 0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xC3]) },
    // mov r14, [rcx+38h]; mov rsi, rcx; vmovaps xmm6, xmm1; mov r15, [r14+8]
    Step { at: 0x54_29E1, is: &[0x4C, 0x8B, 0x71, 0x38, 0x48, 0x89, 0xCE, 0xC5, 0xF8, 0x28, 0xF1, 0x4D, 0x8B, 0x7E, 8], test: [0x4D, 0x85, 0xF6], end: Here(&[0xC5, 0xF8, 0x28, 0x74, 0x24, 0x20, 0x48, 0x83, 0xC4, 0x30, 0x5B, 0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xC3]) },
    // mov rbx, [rcx+38h]; mov rdi, rcx; lea rdx, [rsp+2Ch]; mov cl, [rbx+62BEh]
    Step { at: 0x54_2897, is: &[0x48, 0x8B, 0x59, 0x38, 0x48, 0x89, 0xCF, 0x48, 0x8D, 0x54, 0x24, 0x2C, 0x8A, 0x8B, 0xBE, 0x62, 0, 0], test: [0x48, 0x85, 0xDB], end: At(0x54_28D1, &[0x48, 0x83, 0xC4, 0x30, 0x5B, 0x5F, 0x5E, 0xC3]) },
    // mov rax, [rcx+38h]; mov bpl, 1; mov r13, [rax+8]; and r13, -16
    Step { at: 0x54_2D68, is: &[0x48, 0x8B, 0x41, 0x38, 0x40, 0xB5, 1, 0x4C, 0x8B, 0x68, 8, 0x49, 0x83, 0xE5, 0xF0], test: [0x48, 0x85, 0xC0], end: At(0x54_2D42, &[0xC5, 0xF8, 0x28, 0xB4, 0x24, 0, 1, 0, 0, 0x8B, 5, 0xEF, 0xC1, 0x67, 0x0A]) },
];

fn step(data: usize, n: usize, s: &Step, back: usize, end: &[u8]) -> Vec<u8> {
    let mut c = Code(Vec::new());
    c.put(&s.is[..4]).put(&s.test);
    let nobodys = c.hop(0x74);
    c.put(&s.is[4..]).put(&jump(back));
    c.land(nobodys);
    c.count(data, n);
    c.put(end);
    c.0
}

pub(super) fn sites(b: usize, data: usize) -> Vec<Site> {
    let one = |(i, s): (usize, &Step)| {
        let end = match &s.end {
            At(to, _) => jump(b + to).to_vec(),
            Here(bytes) => bytes.to_vec(),
        };
        let site = Site { at: b + s.at, expect: s.is, code: step(data, FIRST + i, s, b + s.at + s.is.len(), &end), out: Vec::new(), framed: 0 };
        if let At(to, is) = s.end { site.out(b + to, is) } else { site }
    };
    STEPS.iter().enumerate().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::super::more::tests::{FLAGS, RCX, RSP, Rig, WAY, alike, at};
    use super::super::tests::{counted, made, thing};
    use super::super::{COUNTS, NAMES};
    use super::*;

    const WITH: [usize; 5] = [15, 15, 14, 3, 0];

    #[test]
    fn a_part_that_is_nobodys_is_left_and_all_others_as_before() {
        let rig = Rig::new();
        let who = vec![0x4141_4141_4141_4148u64; 0x6300 / 8];
        for (i, s) in STEPS.iter().enumerate() {
            let code = made(|d| step(d, FIRST + i, s, rig.way(1), &jump(rig.way(2))));
            let [of, nobodys] = [at(&who), 0].map(|w| thing(&[(0x38, w), (0x40, 0x3F80_0000), (0x50, 0x0077_0000)]));
            let ours = rig.run(code.0, &[(RCX, at(&of))]);
            alike(&ours, &rig.run(rig.games(s.is), &[(RCX, at(&of))]), &[FLAGS]);
            assert_eq!((ours[WAY], ours[WITH[i]], counted(code.1, FIRST + i)), (1, at(&who), 0), "{i}");
            let (ours, plain) = (rig.run(code.0, &[(RCX, at(&nobodys))]), rig.run(rig.way(2), &[(RCX, at(&nobodys))]));
            alike(&ours, &plain, &[WITH[i], FLAGS]);
            assert_eq!((ours[WAY], ours[RSP], ours[WITH[i]], counted(code.1, FIRST + i)), (2, plain[RSP], 0, 1), "{i}");
        }
    }

    #[test]
    fn each_place_is_in_the_order_of_its_name() {
        let all = super::super::sites(0x1_4000_0000, 0x5000);
        assert_eq!(all.len(), NAMES.len());
        for (i, s) in STEPS.iter().enumerate() {
            assert_eq!((all[FIRST + i].at, NAMES[FIRST + i].starts_with("nobody's part")), (0x1_4000_0000 + s.at, true));
            assert!(s.is.len() >= 14 && COUNTS + (FIRST + i) * 4 < super::super::PAGE);
        }
    }
}
