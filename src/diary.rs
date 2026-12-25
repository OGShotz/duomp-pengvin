//! What the mod did, written into `logs\duomp.txt` beside it, with the four before that as `duomp-1.txt` to
//! `duomp-4.txt`. The version for players wrote nothing down, so after an evening that ended with a crash nobody could
//! say what came before it.
//!
//! It must never be felt or do harm: a line is only handed over here, a thread of its own writes it, and what would be
//! too much is left out. It is written line by line, so the last ones are there when the game ends in the middle of
//! something. It stays on this PC, and holds no join code and no address.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Instant;

use crate::link::Log;

const BEFORE: usize = 4;
const LARGE: usize = 8 << 20;
const MOST_A_SECOND: u32 = 120;
const MOST_WAITING: usize = 400;
const LONGEST: usize = 4000;

pub fn open(dir: &Path) -> Log {
    let (to, lines) = sync_channel(MOST_WAITING);
    let folder = dir.join("logs");
    // Without a thread the lines go nowhere, as before.
    let _ = std::thread::Builder::new().name("duomp log".into()).spawn(move || write(&folder, &lines, LARGE));
    let (start, pace) = (Instant::now(), Mutex::new(Pace::default()));
    let log: Log = std::sync::Arc::new(move |line| {
        let t = start.elapsed().as_secs_f64();
        let Some(left_out) = pace.lock().unwrap_or_else(|e| e.into_inner()).may(t as u64) else { return };
        let more = if left_out > 0 { format!("({left_out} more were left out) ") } else { String::new() };
        let _ = to.try_send(format!("[{t:9.2}] {more}{}\r\n", without_secrets(line)));
    });
    // Each line has the seconds since then.
    let day = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() % 86_400);
    log(&format!("begun at {:02}:{:02}:{:02} UTC", day / 3600, day / 60 % 60, day % 60));
    log
}

#[derive(Default)]
struct Pace {
    second: u64,
    said: u32,
    left_out: u32,
}

impl Pace {
    /// None: too many in this second. Otherwise how many were left out before this one.
    fn may(&mut self, second: u64) -> Option<u32> {
        if second != self.second {
            (self.second, self.said) = (second, 0);
        }
        if self.said >= MOST_A_SECOND {
            self.left_out += 1;
            return None;
        }
        self.said += 1;
        Some(std::mem::take(&mut self.left_out))
    }
}

/// A join code or a key is one long word, and an error may name the address of a relay or of a friend.
fn without_secrets(line: &str) -> String {
    let secret = |w: &str| {
        let bare = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        bare.len() >= 40 && bare.bytes().all(|b| b.is_ascii_alphanumeric())
            || bare.parse::<std::net::Ipv4Addr>().is_ok() || bare.parse::<std::net::SocketAddrV4>().is_ok()
            || w.matches(':').count() >= 2 && {
                let six = w.trim_matches(|c: char| !c.is_ascii_hexdigit() && !matches!(c, '[' | ']' | ':'));
                w.contains(|c: char| c.is_ascii_digit()) && six.parse::<std::net::Ipv6Addr>().is_ok() || six.parse::<std::net::SocketAddrV6>().is_ok()
            }
    };
    let mut out: String = line.split_inclusive([' ', '\n', '\t', ',', '=']).map(|w| {
        let word = w.trim_end_matches([' ', '\n', '\t', ',', '=']);
        if secret(word) { format!("(left out){}", &w[word.len()..]) } else { w.to_owned() }
    }).collect();
    if out.len() > LONGEST {
        let end = (0..=LONGEST).rev().find(|i| out.is_char_boundary(*i)).unwrap_or(0);
        out.truncate(end);
    }
    out
}

fn name(folder: &Path, before: usize) -> PathBuf {
    folder.join(if before == 0 { "duomp.txt".into() } else { format!("duomp-{before}.txt") })
}

/// Each moves one on, and the oldest goes. One that can't be moved, as somebody has it open, is written over.
fn begin(folder: &Path) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(folder)?;
    for n in (0..BEFORE).rev() {
        let _ = std::fs::rename(name(folder, n), name(folder, n + 1));
    }
    std::fs::File::create(name(folder, 0))
}

fn write(folder: &Path, lines: &Receiver<String>, large: usize) {
    let mut file = None;
    let mut long = 0;
    let mut failed = 0;
    for line in lines {
        if file.is_none() || long + line.len() > large {
            drop(file.take());
            (file, long) = (begin(folder).ok(), 0);
        }
        let done = file.as_mut().is_some_and(|f| f.write_all(line.as_bytes()).is_ok());
        long += line.len();
        failed = if done { 0 } else { failed + 1 };
        // A full or locked disk: it isn't asked for ever.
        if failed >= 5 { return }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty(what: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("duomp-diary-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn what_is_said_is_in_the_file_at_once_and_the_time_before_is_kept() {
        let dir = empty("said");
        let read = |n| std::fs::read_to_string(name(&dir.join("logs"), n)).unwrap_or_default();
        for time in 1..=7 {
            let log = open(&dir);
            log(&format!("evening {time}"));
            log("and \u{e4} more");
            let end = Instant::now() + std::time::Duration::from_secs(10);
            // The log is still open: this is what is there when the game ends in the middle of something.
            while !(read(0).contains(&format!("evening {time}")) && read(0).ends_with("more\r\n")) {
                assert!(Instant::now() < end, "{:?}", read(0));
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(read(0).starts_with("[     0."), "{}", read(0));
        }
        for n in 0..=BEFORE {
            assert!(read(n).contains(&format!("evening {}", 7 - n)), "{n}: {}", read(n));
        }
        assert_eq!(std::fs::read_dir(dir.join("logs")).unwrap().count(), BEFORE + 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn it_never_grows_without_end() {
        let dir = empty("grows");
        let (to, lines) = sync_channel(10_000);
        (0..9000).for_each(|i| to.send(format!("line {i}\r\n")).unwrap());
        drop(to);
        write(&dir, &lines, 5000);
        let sizes: Vec<u64> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().metadata().unwrap().len()).collect();
        assert!(sizes.len() == BEFORE + 1 && sizes.iter().all(|s| *s <= 5000), "{sizes:?}");
        assert!(std::fs::read_to_string(name(&dir, 0)).unwrap().ends_with("line 8999\r\n"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_place_that_cant_be_written_to_is_given_up_on() {
        let file = std::env::temp_dir().join(format!("duomp-diary-file-{}", std::process::id()));
        std::fs::write(&file, "no folder").unwrap();
        let (to, lines) = sync_channel(100);
        (0..50).for_each(|_| to.send("x".into()).unwrap());
        write(&file, &lines, 5000);
        assert!(lines.try_recv().is_ok(), "gave up before the end");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "no folder");
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn a_flood_is_cut_and_said_so() {
        let mut p = Pace::default();
        assert_eq!((0..1000).filter(|_| p.may(7).is_some()).count(), MOST_A_SECOND as usize);
        assert_eq!((p.may(8), p.may(8)), (Some(1000 - MOST_A_SECOND), Some(0)));
    }

    #[test]
    fn no_join_code_and_no_address_is_written_down() {
        let code = data_encoding::BASE32_NOPAD.encode(&[0x5A; 48]);
        for (line, is) in [
            (format!("code={code}"), "code=(left out)".to_owned()),
            (format!("in \"{code}\", now"), "in (left out), now".into()),
            ("no way to 10.0.0.7:4433, tried 192.168.1.5 and".into(), "no way to (left out), tried (left out) and".into()),
            ("from [2001:db8::1]:443 or fe80::1".into(), "from (left out) or (left out)".into()),
            ("car 00000000B779A091 took 1500 ms, 3.5 m at 12:30:01 [1.5, -2.0]: ok".into(), "car 00000000B779A091 took 1500 ms, 3.5 m at 12:30:01 [1.5, -2.0]: ok".into()),
            ("seats: a, b::c and patch::line at 0.5.2".into(), "seats: a, b::c and patch::line at 0.5.2".into()),
        ] {
            assert_eq!(without_secrets(&line), is);
        }
        let long = "\u{e4}".repeat(5000);
        assert!(without_secrets(&long).len() <= LONGEST);
    }
}
