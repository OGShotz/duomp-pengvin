use crate::joinsave::Hash;

pub const TAG: u8 = 22;
const EVERY_MS: f64 = 3000.0;
const TIMES: u8 = 10;

pub const DIFFERENT: &str = "You two are in different stories: missions and some places won't match";

#[derive(Default)]
pub struct Story {
    pub mine: Option<Hash>,
    theirs: Option<Hash>,
    said: (u8, f64),
    told: bool,
}

impl Story {
    pub fn anew(&mut self) {
        *self = Story { mine: self.mine, ..Story::default() };
    }

    pub fn hear(&mut self, p: &[u8]) -> bool {
        let Some((&TAG, rest)) = p.split_first() else { return false };
        if let Ok(h) = rest.try_into() {
            self.theirs = Some(h);
        }
        true
    }

    pub fn run(&mut self, now: f64) -> (Option<Vec<u8>>, Option<&'static str>) {
        let Some(mine) = self.mine else { return (None, None) };
        let send = self.said.0 < TIMES && (self.said.0 == 0 || now - self.said.1 >= EVERY_MS);
        if send {
            self.said = (self.said.0 + 1, now);
        }
        let differ = self.theirs.is_some_and(|t| t != mine || t == [0; 32]) && !self.told;
        self.told |= differ;
        (send.then(|| [&[TAG][..], &mine].concat()), differ.then_some(DIFFERENT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(a: Option<Hash>, b: Option<Hash>) -> [u32; 2] {
        let mut g = [a, b].map(|mine| Story { mine, ..Story::default() });
        let mut said = [0; 2];
        for i in 0..2000 {
            for me in 0..2 {
                let (p, s) = g[me].run(f64::from(i) * 50.0);
                said[me] += u32::from(s.is_some());
                if let Some(p) = p.filter(|_| g[me].said.0 % 2 == 0) {
                    assert!(g[1 - me].hear(&p));
                }
            }
        }
        assert!(g.iter().all(|g| g.said.0 <= TIMES));
        said
    }

    #[test]
    fn different_stories_are_told_once_on_both_sides() {
        assert_eq!(talk(Some([1; 32]), Some([1; 32])), [0, 0]);
        assert_eq!(talk(Some([1; 32]), Some([2; 32])), [1, 1]);
        assert_eq!(talk(Some([1; 32]), Some([0; 32])), [1, 1]);
        assert_eq!(talk(Some([1; 32]), None), [0, 0]);
    }

    #[test]
    fn the_next_friend_is_told_too() {
        let mut s = Story { mine: Some([1; 32]), ..Story::default() };
        for theirs in [2, 3] {
            s.anew();
            assert_eq!((0..100).filter(|i| s.run(f64::from(*i) * 1000.0).0.is_some()).count(), usize::from(TIMES));
            s.anew();
            s.hear(&[&[TAG][..], &[theirs; 32]].concat());
            let (said, different) = s.run(200_000.0);
            assert!(said.is_some() && different == Some(DIFFERENT));
        }
    }

    #[test]
    fn bad_messages_change_nothing() {
        let mut s = Story { mine: Some([1; 32]), ..Story::default() };
        assert!(s.hear(&[TAG, 1, 2]) && !s.hear(&[21, 0]) && !s.hear(&[]));
        assert_eq!(s.run(0.0).1, None);
        s.hear(&[&[TAG][..], &[2; 32]].concat());
        assert_eq!((s.run(1.0).1, s.run(2.0).1), (Some(DIFFERENT), None));
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let mut s = Story { mine: Some([1; 32]), ..Story::default() };
        crate::state::shaken(&[[&[TAG][..], &[2; 32]].concat()], |b| {
            s.hear(b);
        });
        s.run(0.0);
    }
}
