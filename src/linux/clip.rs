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

/// The game waits for this, so each has only so long. One that hangs takes nothing from the next: `wl-paste` does where the
/// desktop gives the clipboard only to the window in front.
const WAITS: Duration = Duration::from_millis(350);
/// What was copied is there a moment later, in a game that keeps the PC busy.
const TRIES: u32 = 5;

const KLIPPER: [&str; 6] = ["call", "--session", "--dest=org.kde.klipper", "--object-path=/klipper", "--timeout=1", "--method"];
const READS: [&[&str]; 3] = [&["wl-paste", "--no-newline"], &["xclip", "-selection", "clipboard", "-o"], &["xsel", "--clipboard", "--output"]];
const WRITES: [&[&str]; 3] = [&["wl-copy"], &["xclip", "-selection", "clipboard"], &["xsel", "--clipboard", "--input"]];

fn read(words: &[&str]) -> Option<String> {
    all_of(start(words, None, false).ok()?, Instant::now() + WAITS)
}

/// KDE's own clipboard, over the desktop's bus: `gdbus` is there where the two others aren't.
fn klipper(method: &str, text: Option<&str>) -> Option<String> {
    let mut words = vec!["gdbus"];
    words.extend(KLIPPER);
    words.push(method);
    words.extend(text);
    read(&words)
}

/// `gdbus` answers `('the text',)`, with double quotes when there is a single one in it.
fn unwrapped(answer: &str) -> Option<String> {
    let inner = answer.trim().strip_prefix('(')?.strip_suffix(",)")?;
    let quote = inner.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let inner = inner.strip_prefix(quote)?.strip_suffix(quote)?;
    let (mut out, mut from) = (String::new(), inner.chars());
    while let Some(c) = from.next() {
        out.push(match c {
            '\\' => match from.next()? { 'n' => '\n', 't' => '\t', 'r' => '\r', other => other },
            c => c,
        });
    }
    Some(out).filter(|t| !t.trim().is_empty())
}

pub fn get() -> Option<String> {
    READS.into_iter().find_map(read).or_else(|| unwrapped(&klipper("org.kde.klipper.klipper.getClipboardContents", None)?))
}

/// Whether one of the programs for the clipboard is on this PC, so that a message can say what is missing.
pub fn reachable() -> bool {
    READS.iter().any(|w| start(&[w[0], "--version"], None, false).is_ok_and(|s| all_of(s, Instant::now() + WAITS).is_some()))
        || klipper("org.kde.klipper.klipper.getClipboardContents", None).is_some()
}

pub fn set(text: &str) -> bool {
    let there = |read: &dyn Fn() -> Option<String>| (0..TRIES).any(|_| {
        // Starting says nothing of whether there is a desktop of that kind; what is on the clipboard then does.
        std::thread::sleep(Duration::from_millis(60));
        read().is_some_and(|now| now.trim() == text.trim())
    });
    let done = WRITES.into_iter().zip(READS).any(|(words, back)| {
        let Some((from, mut to)) = pipe() else { return false };
        let Ok(_program) = start(words, Some(&from), false) else { return false };
        drop(from);
        if to.write_all(text.as_bytes()).is_err() {
            return false;
        }
        drop(to);
        there(&|| read(back))
    });
    done || klipper("org.kde.klipper.klipper.setClipboardContents", Some(text)).is_some()
        && there(&|| unwrapped(&klipper("org.kde.klipper.klipper.getClipboardContents", None)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_of_kdes_clipboard_is_read() {
        assert_eq!(unwrapped("('ABCD-EFGH',)\n").as_deref(), Some("ABCD-EFGH"));
        assert_eq!(unwrapped("(\"it's\",)").as_deref(), Some("it's"));
        assert_eq!(unwrapped("('two\\nlines \\\\ and \\'more',)").as_deref(), Some("two\nlines \\ and 'more"));
        for no in ["", "()", "('',)", "('open", "Error: no such name", "(1,)"] {
            assert_eq!(unwrapped(no), None, "{no}");
        }
    }
}
