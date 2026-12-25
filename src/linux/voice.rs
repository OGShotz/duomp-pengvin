//! The voice chat's sound on Linux is made by a program of its own, `duomp-voice` (`pengvin/voice`): it needs the
//! system's ALSA library, and a mod that asked for one that isn't there couldn't be loaded at all. This has the same
//! face as `voice/audio.rs`, which is in that program, and passes everything on.
use std::io::{BufReader, BufWriter, Read, Write};
use std::sync::mpsc::{Receiver, Sender, channel};

pub(crate) use crate::voice::{News, Talk, To};

mod pipe;

const PROGRAM: &str = "duomp-voice";

pub struct Audio {
    pub to: Sender<To>,
    pub from: Receiver<News>,
}

impl Audio {
    pub fn start() -> Option<Audio> {
        let ((to, orders), (news, from)) = (channel::<To>(), channel());
        // Starting it may take a moment, and this is the game's thread.
        std::thread::Builder::new().name("duomp-voice".into()).spawn(move || {
            let began = || {
                let program = super::mod_dir()?.join(PROGRAM);
                super::remote::runnable(&program);
                let (from, to) = super::clip::pipe()?;
                let started = super::clip::start(&[&program.to_string_lossy(), "voice"], Some(&from), false).ok()?;
                Some((to, started))
            };
            let Some((to, started)) = began() else {
                let _ = news.send(News::NoMic);
                return;
            };
            // ALSA says a lot there. It is read, or the program would end as it writes.
            let mut errors = started.errors;
            std::thread::spawn(move || {
                let mut some = [0; 1024];
                while errors.read(&mut some).is_ok_and(|n| n > 0) {}
            });
            let output = started.output;
            std::thread::spawn(move || {
                let mut from = BufReader::new(output);
                let mut any = false;
                while let Ok(n) = pipe::read_news(&mut from) {
                    any = true;
                    if news.send(n).is_err() {
                        return;
                    }
                }
                // It ended before it said a thing: without the library, for one.
                if !any {
                    let _ = news.send(News::NoMic);
                }
            });
            // The program ends when this does: its input is closed then.
            let mut to = BufWriter::new(to);
            while let Ok(m) = orders.recv() {
                let more = pipe::write_to(&mut to, &m).and_then(|()| {
                    while let Ok(m) = orders.try_recv() {
                        pipe::write_to(&mut to, &m)?;
                    }
                    to.flush()
                });
                if more.is_err() {
                    return;
                }
            }
        }).ok()?;
        Some(Audio { to, from })
    }
}
