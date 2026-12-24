//! Pengvin takes the internet away from the game, so [`crate::link`] runs in a program of its own, `duomp-net`. This
//! has the same face as the one there and passes everything on.
use std::fs;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

use crate::handover::Desk;
use crate::link::{Id, Log, Order, Role, Status, game_token};
use crate::wire::{FromNet, ToNet};

pub const PROGRAM: &str = "duomp-net";
const MOST_OUT: usize = 1024;
const MOST_CAME: usize = 4096;

pub struct Link {
    /// Saves go between VODKA and LARP ports only, so nothing ever comes of this one.
    pub desk: Arc<Desk>,
    status: Arc<Mutex<Status>>,
    out: SyncSender<ToNet>,
    inbox: mpsc::Receiver<(Id, Vec<u8>)>,
    lost: AtomicU64,
    log: Log,
}

fn why(number: i32) -> String {
    match number {
        libc::EACCES => "Pengvin doesn't let Duomp on the internet: mod.toml has to say network = true".into(),
        libc::ENETUNREACH => "Pengvin has no internet to give: is this PC online?".into(),
        libc::ENOSYS => "This Pengvin can't start duomp-net: it has to be 0.3.0 or newer".into(),
        libc::ENOENT => format!("{PROGRAM} isn't in the mod's folder: unpack all of Duomp again"),
        n => format!("{PROGRAM} didn't start: {}", std::io::Error::from_raw_os_error(n)),
    }
}

fn runnable(program: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(m) = fs::metadata(program)
        && m.permissions().mode() & 0o100 == 0
    {
        let _ = fs::set_permissions(program, fs::Permissions::from_mode(m.permissions().mode() | 0o755));
    }
}

impl Link {
    pub fn start_with(role: Role, log: Log, folder: Option<PathBuf>) -> Link {
        let status = Arc::new(Mutex::new(Status { text: "Starting...".into(), ..Status::default() }));
        let (out, outbox) = mpsc::sync_channel::<ToNet>(MOST_OUT);
        let (inlet, inbox) = mpsc::sync_channel(MOST_CAME);
        let first = match role {
            Role::Host { identity } => ToNet::Host(identity.to_string_lossy().into_owned()),
            Role::Join { code } => ToNet::Join(code),
        };
        let begun = || -> Result<_, String> {
            let program = super::mod_dir().ok_or("the mod's folder isn't known")?.join(PROGRAM);
            runnable(&program);
            let (from, to) = super::clip::pipe().ok_or("no pipe to duomp-net")?;
            let token = format!("{:x}", game_token());
            let started = super::clip::start(&[&program.to_string_lossy(), &token], Some(&from), true).map_err(why)?;
            Ok((to, started))
        };
        let link = Link { desk: Arc::new(Desk::new(folder)), status: status.clone(), out, inbox, lost: AtomicU64::new(0), log: log.clone() };
        let failed = {
            let (status, log) = (status, log.clone());
            move |text: String| {
                log(&format!("link: stopped: {text}"));
                let mut s = status.lock().unwrap_or_else(|e| e.into_inner());
                (s.connected, s.failed) = (false, true);
                s.text = text;
            }
        };
        let (to, started) = match begun() {
            Ok(b) => b,
            Err(text) => {
                failed(text);
                return link;
            }
        };
        // Both of them end by themselves: the first when the link is dropped, which closes the program's input and so
        // ends the program, and the second when the program ends.
        std::thread::spawn(move || {
            let mut to = BufWriter::new(to);
            let mut next = Some(first);
            while let Some(m) = next.take().or_else(|| outbox.recv().ok()) {
                let more = m.write(&mut to).and_then(|()| {
                    while let Ok(m) = outbox.try_recv() {
                        m.write(&mut to)?;
                    }
                    to.flush()
                });
                if more.is_err() {
                    return;
                }
            }
        });
        let status = link.status.clone();
        std::thread::spawn(move || {
            let mut from = BufReader::new(started.output);
            let mut errors = started.errors;
            loop {
                match FromNet::read(&mut from) {
                    Ok(FromNet::Status(s)) => *status.lock().unwrap_or_else(|e| e.into_inner()) = *s,
                    Ok(FromNet::Packet(who, p)) => match inlet.try_send((who, p)) {
                        Err(TrySendError::Disconnected(_)) => return,
                        Ok(()) | Err(TrySendError::Full(_)) => {}
                    },
                    Ok(FromNet::Log(line)) => log(&line),
                    Err(_) => break,
                }
            }
            if !status.lock().unwrap_or_else(|e| e.into_inner()).failed {
                let mut said = String::new();
                let _ = std::io::Read::read_to_string(&mut std::io::Read::take(&mut errors, 2000), &mut said);
                failed(match said.lines().rfind(|l| !l.trim().is_empty()) {
                    Some(l) => format!("{PROGRAM} stopped: {l}"),
                    None => format!("{PROGRAM} stopped. Create or join again"),
                });
            }
        });
        link
    }

    fn put(&self, m: ToNet) {
        if let Err(TrySendError::Full(_)) = self.out.try_send(m) {
            let n = self.lost.fetch_add(1, Relaxed) + 1;
            if n.is_power_of_two() {
                (self.log)(&format!("link: {n} packets had no room to go out"));
            }
        }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn order(&self, what: Order) {
        self.put(match what {
            Order::NewCode => ToNet::NewCode,
            Order::Kick(seat) => ToNet::Kick(seat),
        });
    }
    pub fn send(&self, packet: Vec<u8>) {
        self.put(ToNet::Out(packet));
    }
    pub fn send_to(&self, id: Id, packet: Vec<u8>) {
        let pairs = self.status.lock().unwrap_or_else(|e| e.into_inner()).pairs(id);
        if pairs {
            self.put(ToNet::One(id, packet));
        }
    }
    pub fn send_world(&self, packet: Vec<u8>) {
        self.put(ToNet::World(packet));
    }
    pub fn receive_from(&self) -> Option<(Id, Vec<u8>)> {
        self.inbox.try_recv().ok()
    }
}
