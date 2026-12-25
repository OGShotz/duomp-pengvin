//! The clipboard, through the programs a desktop has for it. Pengvin starts them for a mod.
use std::ffi::CString;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

use pengvin_mod::programs::{ProgramRun, ProgramStarted};

pub struct Started {
    pub output: File,
    pub errors: File,
    pid: i32,
}

/// Two ends of a pipe: to read from, and to write to.
pub fn pipe() -> Option<(File, File)> {
    let mut ends = [0; 2];
    // SAFETY: room for the two numbers, which are ours from here on.
    unsafe { (libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) == 0).then(|| (File::from_raw_fd(ends[0]), File::from_raw_fd(ends[1]))) }
}

/// Starts a program. The number is the system's own for what went wrong.
pub fn start(words: &[&str], input: Option<&File>, internet: bool) -> Result<Started, i32> {
    let h = super::host().ok_or(libc::ENOSYS)?;
    let words: Vec<CString> = words.iter().filter_map(|w| CString::new(*w).ok()).collect();
    let all: Vec<_> = words.iter().map(|w| w.as_ptr()).collect();
    let run = ProgramRun {
        size: size_of::<ProgramRun>() as u32, argc: all.len() as u32, argv: all.as_ptr(), input: input.map_or(-1, |i| i.as_raw_fd()), extra: 0,
        flags: if internet { ProgramRun::NETWORK } else { 0 },
    };
    let mut got = ProgramStarted { size: size_of::<ProgramStarted>() as u32, pid: 0, output: -1, errors: -1, extra: [-1; 8] };
    // SAFETY: both tables with their sizes; what is in the first is lent for the call.
    match unsafe { (h.programs.run)(h.programs.ctx, &run, &mut got) } {
        // SAFETY: Pengvin hands these over to the mod.
        0 => Ok(unsafe { Started { output: OwnedFd::from_raw_fd(got.output).into(), errors: OwnedFd::from_raw_fd(got.errors).into(), pid: got.pid as i32 } }),
        why => Err(why),
    }
}

fn all_of(run: Started, until: Instant) -> Option<String> {
    const MOST: usize = 16 * 1024;
    let (mut from, mut all) = (run.output, Vec::new());
    loop {
        let left = until.saturating_duration_since(Instant::now()).as_millis() as i32;
        let mut p = libc::pollfd { fd: from.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one of them.
        if left == 0 || unsafe { libc::poll(&mut p, 1, left) } <= 0 {
            // It hangs: closing its output alone doesn't end one that writes nothing.
            if run.pid > 1 {
                // SAFETY: a program started here, which hasn't closed its output yet.
                unsafe { libc::kill(run.pid, libc::SIGTERM) };
            }
            return None;
        }
        let mut some = [0u8; 4096];
        match from.read(&mut some).ok()? {
            0 => return String::from_utf8(all).ok().filter(|t| !t.trim().is_empty()),
            n => all.extend(&some[..n]),
        }
        if all.len() > MOST {
            return None;
        }
    }
}

/// The game waits for this, so all of them together have this long.
const WAITS: Duration = Duration::from_millis(400);

pub fn get() -> Option<String> {
    let until = Instant::now() + WAITS;
    [&["wl-paste", "--no-newline"][..], &["xclip", "-selection", "clipboard", "-o"], &["xsel", "--clipboard", "--output"]]
        .into_iter().find_map(|words| all_of(start(words, None, false).ok()?, until))
}

pub fn set(text: &str) -> bool {
    [&["wl-copy"][..], &["xclip", "-selection", "clipboard"], &["xsel", "--clipboard", "--input"]].into_iter().any(|words| {
        let Some((from, mut to)) = pipe() else { return false };
        let Ok(_program) = start(words, Some(&from), false) else { return false };
        drop(from);
        if to.write_all(text.as_bytes()).is_err() {
            return false;
        }
        drop(to);
        // Starting says nothing of whether there is a desktop of that kind; what is on the clipboard then does.
        std::thread::sleep(Duration::from_millis(60));
        get().is_some_and(|now| now.trim() == text.trim())
    })
}
