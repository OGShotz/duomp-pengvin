use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    Gaps,
    Presets,
    Clothes,
    Mine,
    Outfit,
    Paint,
    Apart,
    Near,
    Sirens,
    Own,
}
const JOBS: usize = Job::Own as usize + 1;

const WHOSE: usize = 8;

const MOST_MS: f64 = 40.0;

#[derive(Default)]
struct Turns {
    frame: u64,
    now: f64,
    taken: bool,
    whose: usize,
    waits: [[Option<(f64, u64)>; JOBS]; WHOSE],
}

impl Turns {
    fn begin(&mut self, now: f64, taken: bool) {
        (self.frame, self.now, self.taken) = (self.frame + 1, now, taken);
    }

    fn may(&mut self, job: Job) -> bool {
        if self.frame == 0 {
            return true;
        }
        let frame = self.frame;
        let waits = |w: &Option<(f64, u64)>| w.filter(|w| w.1 + 1 >= frame).map(|w| w.0);
        let since = waits(&self.waits[self.whose][job as usize]).unwrap_or(self.now);
        self.waits[self.whose][job as usize] = Some((since, frame));
        let behind = self.waits.iter().flatten().filter_map(waits).any(|s| s < since);
        let go = self.now - since >= MOST_MS || !self.taken && !behind;
        if go {
            (self.taken, self.waits[self.whose][job as usize]) = (true, None);
        }
        go
    }
}

thread_local!(static TURNS: RefCell<Turns> = RefCell::new(Turns::default()));

pub fn whose(id: u8) {
    TURNS.with_borrow_mut(|t| t.whose = usize::from(id) % WHOSE);
}

pub fn begin(now: f64, taken: bool) {
    TURNS.with(|t| t.borrow_mut().begin(now, taken));
}

pub fn may(job: Job) -> bool {
    TURNS.with(|t| t.borrow_mut().may(job))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Job::*;

    const ALL: [Job; JOBS] = [Gaps, Presets, Clothes, Mine, Outfit, Paint, Apart, Near, Sirens, Own];

    fn run(ms: f64, often: f64) -> (Vec<usize>, [f64; JOBS]) {
        let (mut t, mut due, mut worst) = (Turns::default(), [0.0; JOBS], [0.0f64; JOBS]);
        let (mut street, mut ran) = (0.0, Vec::new());
        for i in 1..(10_000.0 / ms) as i32 {
            let now = f64::from(i) * ms;
            let taken = now >= street;
            if taken {
                street = now + 66.0;
            }
            t.begin(now, taken);
            let mut n = usize::from(taken);
            for j in ALL {
                let d = &mut due[j as usize];
                if now >= *d && t.may(j) {
                    worst[j as usize] = worst[j as usize].max(now - *d);
                    (*d, n) = (now + often, n + 1);
                }
            }
            ran.push(n);
        }
        (ran, worst)
    }

    #[test]
    fn at_200_frames_a_second_no_two_share_a_frame() {
        let (ran, worst) = run(5.0, 200.0);
        assert!(ran.iter().skip(20).all(|n| *n <= 1), "{:?}", ran.iter().max());
        assert!(worst.iter().skip(1).all(|w| *w <= MOST_MS + 15.0), "{worst:?}");
    }

    #[test]
    fn nobody_waits_for_long_however_much_there_is_to_do() {
        for (ms, often) in [(5.0, 25.0), (5.0, 0.0), (16.0, 25.0), (33.0, 50.0), (100.0, 100.0)] {
            let (_, worst) = run(ms, often);
            assert!(worst.iter().all(|w| *w <= MOST_MS + 2.0 * ms), "{ms} {often}: {worst:?}");
        }
    }

    #[test]
    fn one_that_no_longer_asks_holds_nobody_up_and_without_frames_nothing_waits() {
        let mut t = Turns::default();
        assert!(t.may(Gaps) && t.may(Paint) && t.may(Gaps));
        t.begin(0.0, true);
        assert!(!t.may(Gaps));
        t.begin(5.0, true);
        assert!(!t.may(Paint) && !t.may(Gaps));
        t.begin(10.0, false);
        assert!(!t.may(Paint));
        t.begin(15.0, false);
        assert!(t.may(Paint) && !t.may(Sirens));
    }
}
