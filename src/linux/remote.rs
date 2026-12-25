//! Pengvin takes the internet away from the game, so [`crate::link`] runs in a program of its own, `duomp-net`. This
//! has the same face as the one there and passes everything on.
use std::fs;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::joinsave::Loading;
use crate::link::{Came, Id, Log, Order, Role, Status, game_token};
use crate::wire::{FromNet, Saves, ToNet};

pub const PROGRAM: &str = "duomp-net";
const MOST_OUT: usize = 1024;
const MOST_CAME: usize = 4096;

/// The same face as [`crate::handover::Desk`], which is in the program too: saves that go over.
/// Whoever has this keeps the program running, so what listens to the program has only the two others.
pub struct Desk {
    now: Arc<Mutex<Saves>>,
    news: Arc<Mutex<Vec<String>>>,
    out: SyncSender<ToNet>,
}

impl Desk {
    fn now(&self) -> std::sync::MutexGuard<'_, Saves> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// From the game's own thread, which waits for nothing.
    fn put(&self, m: ToNet) {
        let _ = self.out.try_send(m);
    }
    pub fn give(&self, packed: Vec<u8>, label: String) {
        self.now().doing = Some("waiting for your friend's yes".into());
        // Comes from a thread of its own, which may wait for room.
        let _ = self.out.send(ToNet::Give(label, packed));
    }
    pub fn share(&self, packed: Option<Vec<u8>>, host: &str) {
        match packed {
            Some(p) => {
                let _ = self.out.send(ToNet::Share(Some((host.into(), p))));
            }
            None => self.put(ToNet::Share(None)),
        }
    }
    pub fn cancel(&self) {
        self.now().doing = None;
        self.put(ToNet::Cancel);
    }
    pub fn answer(&self, yes: bool) {
        if self.now().offer.take().is_some() {
            self.put(ToNet::Answer(yes));
        }
    }
    pub fn offer(&self) -> Option<String> {
        self.now().offer.clone()
    }
    pub fn doing(&self) -> Option<String> {
        self.now().doing.clone()
    }
    pub fn loading(&self) -> Option<Loading> {
        self.now().loading.clone()
    }
    pub fn tell(&self, text: impl Into<String>) {
        self.news.lock().unwrap_or_else(|e| e.into_inner()).push(text.into());
    }
    pub fn news(&self) -> Option<String> {
        std::mem::take(&mut *self.news.lock().unwrap_or_else(|e| e.into_inner())).pop()
    }
    pub fn set_join_save(&self, on: bool) {
        self.put(ToNet::JoinSave(on));
    }
}

pub struct Link {
    pub desk: Arc<Desk>,
    status: Arc<Mutex<Status>>,
    out: SyncSender<ToNet>,
    inbox: mpsc::Receiver<Came>,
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

pub(super) fn runnable(program: &Path) {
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
        let (now, news) = (Arc::<Mutex<Saves>>::default(), Arc::<Mutex<Vec<String>>>::default());
        let desk = Arc::new(Desk { now: now.clone(), news: news.clone(), out: out.clone() });
        let link = Link { desk, status: status.clone(), out, inbox, lost: AtomicU64::new(0), log: log.clone() };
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
            if folder.is_some_and(|f| ToNet::Keep(f.to_string_lossy().into_owned()).write(&mut to).is_err()) {
                return;
            }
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
                    Ok(FromNet::Packet(who, p)) => match inlet.try_send((who, p, Instant::now())) {
                        Err(TrySendError::Disconnected(_)) => return,
                        Ok(()) | Err(TrySendError::Full(_)) => {}
                    },
                    Ok(FromNet::Log(line)) => log(&line),
                    Ok(FromNet::Saves(s)) => *now.lock().unwrap_or_else(|e| e.into_inner()) = *s,
                    Ok(FromNet::News(text)) => news.lock().unwrap_or_else(|e| e.into_inner()).push(text),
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
    /// And when it came in, from the program that has the internet. It is read only with the game's next picture.
    pub fn receive_at(&self) -> Option<Came> {
        self.inbox.try_recv().ok()
    }
}
