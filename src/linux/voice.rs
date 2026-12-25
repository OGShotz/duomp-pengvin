//! The voice chat's sound on Linux is made by a program of its own, `duomp-voice` (`pengvin/voice`): it needs the
//! system's ALSA library, and a mod that asked for one that isn't there couldn't be loaded at all. This has the same
//! face as `voice/audio.rs`, which is in that program, and passes everything on.
use std::io::{BufReader, BufWriter, Read, Write};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

pub(crate) use crate::voice::{News, Talk, To};

mod pipe;

const PROGRAM: &str = "duomp-voice";

pub struct Audio {
    pub to: Sender<To>,
    pub from: Receiver<News>,
}

/// So often it is started anew when it ends by itself, and so long after.
const AGAIN: u32 = 5;
const REST: Duration = Duration::from_secs(3);

enum End {
    /// The mod wants no voices any more.
    Asked,
    /// It couldn't be started, or ended at once: without the library, for one.
    Never,
    /// It worked, and then it ended.
    Died,
}

/// What a new one has to know that the last one was told.
#[derive(Default)]
struct Told {
    talk: Option<Talk>,
    loud: HashMap<u8, [f32; 2]>,
}

impl Told {
    fn hear(&mut self, m: &To) {
        match m {
            To::Talk(t) => self.talk = Some(*t),
            To::Loud(who, loud) => drop(self.loud.insert(*who, *loud)),
            To::Frame(..) => {}
        }
    }
    fn again(&self) -> Vec<To> {
        self.talk.iter().map(|t| To::Talk(*t)).chain(self.loud.iter().map(|(who, loud)| To::Loud(*who, *loud))).collect()
    }
}

impl Audio {
    pub fn start() -> Option<Audio> {
        let ((to, orders), (news, from)) = (channel::<To>(), channel());
        // Starting it may take a moment, and this is the game's thread.
        std::thread::Builder::new().name("duomp-voice".into()).spawn(move || {
            let mut told = Told::default();
            for time in 0..=AGAIN {
                if time > 0 {
                    std::thread::sleep(REST);
                }
                match run(&orders, &news, &mut told) {
                    End::Asked => return,
                    End::Never => break,
                    End::Died => {}
                }
            }
            if news.send(News::NoMic).is_ok() {
                // Nobody plays them now, and they mustn't pile up.
                while orders.recv().is_ok() {}
            }
        }).ok()?;
        Some(Audio { to, from })
    }
}

/// One program, from its start to its end.
fn run(orders: &Receiver<To>, news: &Sender<News>, told: &mut Told) -> End {
    let began = || {
        let program = super::mod_dir()?.join(PROGRAM);
        super::remote::runnable(&program);
        let (from, to) = super::clip::pipe()?;
        let started = super::clip::start(&[&program.to_string_lossy(), "voice"], Some(&from), false).ok()?;
        Some((to, started))
    };
    let Some((to, started)) = began() else { return End::Never };
    let since = Instant::now();
    // ALSA says a lot there. It is read, or the program would end as it writes.
    let mut errors = started.errors;
    std::thread::spawn(move || {
        let mut some = [0; 1024];
        while errors.read(&mut some).is_ok_and(|n| n > 0) {}
    });
    let (output, theirs) = (started.output, news.clone());
    let reads = std::thread::spawn(move || {
        let mut from = BufReader::new(output);
        let mut any = false;
        while let Ok(n) = pipe::read_news(&mut from) {
            any = true;
            if theirs.send(n).is_err() {
                break;
            }
        }
        any
    });
    // The program ends when this does: its input is closed then.
    let mut to = BufWriter::new(to);
    let mut all = told.again();
    loop {
        let more = all.drain(..).try_for_each(|m| pipe::write_to(&mut to, &m)).and_then(|()| to.flush());
        if more.is_err() || reads.is_finished() {
            drop(to);
            // Without its library it ends at once. One that only played may have said nothing for hours.
            let worked = reads.join().unwrap_or(false) || since.elapsed() > Duration::from_secs(10);
            return if worked { End::Died } else { End::Never };
        }
        match orders.recv_timeout(Duration::from_millis(500)) {
            Ok(m) => all.extend([m].into_iter().chain(orders.try_iter())),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return End::Asked,
        }
        all.iter().for_each(|m| told.hear(m));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_program_is_told_the_last_of_everything_but_no_old_voices() {
        let mut t = Told::default();
        assert!(t.again().is_empty());
        for m in [To::Talk(Talk::Yes), To::Loud(1, [0.5; 2]), To::Frame(1, 7, vec![1, 2]), To::Loud(1, [0.2, 0.3]), To::Talk(Talk::No)] {
            t.hear(&m);
        }
        let again = t.again();
        assert!(again.len() == 2 && matches!(again[0], To::Talk(Talk::No)) && matches!(again[1], To::Loud(1, l) if l == [0.2, 0.3]));
    }
}
