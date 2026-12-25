use crate::motion::distance;

pub const TAG: u8 = 24;
const SHOWN_MS: f64 = 12_000.0;
const TIMES: u8 = 4;
const EVERY_MS: f64 = 150.0;
const APART_MS: f64 = 700.0;
const AGAIN_MS: f64 = 5000.0;
const FARTHEST: f32 = 150.0;

pub struct Shown {
    pub at: [f32; 3],
    pub mine: bool,
    until: f64,
}

#[derive(Default)]
pub struct Marks {
    count: u8,
    set_at: Option<f64>,
    said: (u8, f64),
    heard: Option<(u8, f64)>,
    pub mine: Option<Shown>,
    pub theirs: Option<Shown>,
}

impl Marks {
    pub fn set(&mut self, now: f64, at: [f32; 3]) -> bool {
        if self.set_at.is_some_and(|t| now - t < APART_MS) {
            return false;
        }
        (self.set_at, self.said, self.count) = (Some(now), (0, f64::MIN), self.count.wrapping_add(1));
        self.mine = Some(Shown { at, mine: true, until: now + SHOWN_MS });
        true
    }

    pub fn outgoing(&mut self, now: f64) -> Option<Vec<u8>> {
        let m = self.mine.as_ref()?;
        if self.said.0 >= TIMES || now - self.said.1 < EVERY_MS {
            return None;
        }
        self.said = (self.said.0 + 1, now);
        let mut b = vec![TAG, self.count];
        m.at.iter().for_each(|v| b.extend(v.to_le_bytes()));
        Some(b)
    }

    pub fn hear(&mut self, now: f64, p: &[u8]) -> Option<bool> {
        let rest = p.strip_prefix(&[TAG])?;
        let [count, spot @ ..] = rest else { return Some(false) };
        let Ok(b) = <[u8; 12]>::try_from(spot) else { return Some(false) };
        let at: [f32; 3] = std::array::from_fn(|i| f32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]));
        if self.heard.is_some_and(|h| h.0 == *count && now - h.1 < AGAIN_MS) || !at.iter().all(|v| v.abs() <= 50_000.0) {
            return Some(false);
        }
        self.heard = Some((*count, now));
        self.theirs = Some(Shown { at, mine: false, until: now + SHOWN_MS });
        Some(true)
    }

    pub fn shown(&mut self, now: f64) -> impl Iterator<Item = &Shown> {
        for m in [&mut self.mine, &mut self.theirs] {
            *m = m.take().filter(|m| now < m.until);
        }
        self.mine.iter().chain(&self.theirs)
    }
}

pub fn spot(eye: [f32; 3], way: [f32; 3], ground: f32) -> [f32; 3] {
    let far = if way[2] < -0.01 { ((ground - eye[2]) / way[2]).clamp(0.0, FARTHEST) } else { FARTHEST };
    let at = std::array::from_fn(|i| eye[i] + way[i] * far);
    debug_assert!(distance(eye, at) <= FARTHEST + 1.0);
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_arrives_once_though_messages_are_lost() {
        let (mut a, mut b) = (Marks::default(), Marks::default());
        let mut new = 0;
        assert!(a.set(0.0, [1.0, 2.0, 3.0]));
        assert!(!a.set(100.0, [9.0; 3]), "not twice at once");
        for i in 0..200 {
            let now = f64::from(i) * 16.0;
            if let Some(p) = a.outgoing(now).filter(|_| i > 3) {
                new += u32::from(b.hear(now, &p) == Some(true));
            }
        }
        assert_eq!(new, 1);
        assert_eq!(b.shown(4000.0).map(|m| (m.at, m.mine)).collect::<Vec<_>>(), [([1.0, 2.0, 3.0], false)]);
        assert_eq!(b.shown(60_000.0).count(), 0, "gone after a while");
        assert!(a.set(5000.0, [4.0; 3]));
        assert_eq!(b.hear(5000.0, &a.outgoing(5000.0).unwrap()), Some(true));
    }

    #[test]
    fn the_first_mark_of_a_friend_who_started_again_is_seen() {
        let mut b = Marks::default();
        for now in [0.0, 60_000.0] {
            let mut a = Marks::default();
            a.set(now, [1.0; 3]);
            let p = a.outgoing(now).unwrap();
            assert_eq!([0.0, 150.0, 450.0].map(|t| b.hear(now + t, &p)), [Some(true), Some(false), Some(false)]);
        }
    }

    #[test]
    fn bad_ones_are_refused() {
        let mut m = Marks::default();
        assert_eq!(m.hear(0.0, &[7, 1]), None, "not ours");
        for p in [vec![TAG], vec![TAG, 1, 2], [vec![TAG, 1], f32::NAN.to_le_bytes().repeat(3)].concat(), [vec![TAG, 1], 9e9f32.to_le_bytes().repeat(3)].concat()] {
            assert_eq!(m.hear(0.0, &p), Some(false));
        }
        assert!(m.theirs.is_none());
    }

    #[test]
    fn looking_down_meets_the_ground_and_looking_up_stops_somewhere() {
        let down = spot([0.0, 0.0, 2.0], [0.0, 0.8, -0.6], 0.0);
        assert!((down[1] - 2.666).abs() < 0.01 && down[2].abs() < 0.01);
        assert_eq!(spot([0.0; 3], [0.0, 1.0, 0.0], -1.0)[1], FARTHEST);
        assert_eq!(spot([0.0; 3], [0.0, 0.0, -1.0], 5.0), [0.0; 3], "under the ground already");
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let mut a = Marks::default();
        a.set(0.0, [1.0, 2.0, 3.0]);
        let mut b = Marks::default();
        crate::state::shaken(&[a.outgoing(0.0).unwrap()], |p| {
            b.hear(0.0, p);
        });
        assert!(b.shown(1.0).all(|m| m.at.iter().all(|v| v.abs() <= 50_000.0)));
    }
}
