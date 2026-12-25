//! The finished program with the system's sound. Only where `DUOMP_SOUND` says so (`pengvin/voice/sound.sh`): the
//! microphone has to hear something, and what is played has to be recorded in the file it names.
#![cfg(target_os = "linux")]
#[path = "../../../src/linux/voice/pipe.rs"]
#[allow(dead_code)]
mod pipe;
#[path = "../../../src/voice/says.rs"]
mod says;
use says::{News, Talk, To};

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn what_is_said_into_one_comes_out_of_it_again() {
    let Some(heard) = std::env::var_os("DUOMP_SOUND") else { return };
    let mut p = Command::new(env!("CARGO_BIN_EXE_duomp-voice")).arg("voice").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (mut to, mut from) = (p.stdin.take().unwrap(), p.stdout.take().unwrap());
    pipe::write_to(&mut to, &To::Loud(2, [1.0, 1.0])).unwrap();
    pipe::write_to(&mut to, &To::Talk(Talk::Yes)).unwrap();
    let began = Instant::now();
    let (mut n, mut loudest) = (0, 0.0f32);
    while n < 100 {
        match pipe::read_news(&mut from).unwrap() {
            News::Frame(b) => {
                pipe::write_to(&mut to, &To::Frame(2, n, b)).unwrap();
                n += 1;
            }
            News::Level(l) => loudest = loudest.max(l),
            other => panic!("{other:?}"),
        }
    }
    let took = began.elapsed();
    pipe::write_to(&mut to, &To::Talk(Talk::No)).unwrap();
    to.flush().unwrap();
    std::thread::sleep(Duration::from_millis(1000));
    drop(to);
    drop(from);
    assert!(p.wait().unwrap().success(), "it ends with the game");
    let out = std::fs::read(&heard).unwrap();
    let most = out.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs()).max().unwrap_or(0);
    println!("100 frames, 2 s of sound, in {took:?}; {most} the loudest that was played");
    assert!((Duration::from_millis(1500)..Duration::from_secs(6)).contains(&took));
    assert!((0.01..=1.0).contains(&loudest), "the microphone is told to be {loudest} loud");
    assert!(most > 500, "nothing was played: {most} at most in {} bytes", out.len());
}
