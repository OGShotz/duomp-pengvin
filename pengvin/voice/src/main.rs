//! Linux: the microphone and the speakers of the voice chat. The mod starts it when somebody speaks for the first time,
//! tells it what to do on its input and hears from it on its output (see `src/linux/voice/pipe.rs`). It ends when the
//! mod closes the input, so also when the game ends.
#[cfg(target_os = "linux")]
#[path = "../../../src/voice/audio.rs"]
mod audio;
#[cfg(target_os = "linux")]
#[path = "../../../src/linux/voice/pipe.rs"]
#[allow(dead_code)]
mod pipe;
#[path = "../../../src/voice/says.rs"]
#[allow(dead_code)]
mod says;
#[cfg(target_os = "linux")]
use says::{News, Talk, To};

#[cfg(target_os = "linux")]
fn main() {
    use std::io::{BufReader, Write};

    if std::env::args().nth(1).as_deref() != Some("voice") {
        eprintln!("Duomp starts this by itself. There is nothing to do with it by hand");
        std::process::exit(2);
    }
    let Some(audio) = audio::Audio::start() else { std::process::exit(1) };
    let (to, from) = (audio.to, audio.from);
    std::thread::spawn(move || {
        let mut input = BufReader::new(std::io::stdin());
        while let Ok(m) = pipe::read_to(&mut input) {
            if to.send(m).is_err() {
                break;
            }
        }
        std::process::exit(0);
    });
    let mut out = std::io::stdout().lock();
    for news in from {
        if pipe::write_news(&mut out, &news).and_then(|()| out.flush()).is_err() {
            return;
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {}
