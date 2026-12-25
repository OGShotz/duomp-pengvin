use std::{fs, path::{Path, PathBuf}, sync::{Arc, Mutex, PoisonError, atomic::{AtomicU64, Ordering::Relaxed}, mpsc as std_mpsc}, time::{Duration, Instant}};

use anyhow::{Context, Result, bail, ensure};
use data_encoding::BASE32_NOPAD;
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey, endpoint::{Connection, ConnectionError, QuicTransportConfig, SendDatagramError, VarInt, presets}};
use tokio::{sync::{Notify, mpsc}, time::{sleep, timeout}};

use crate::{handover::Desk, state::{VERSION, kind}};

const ALPN: &[u8] = b"duomp/1";
pub type Secret = [u8; 8];

const SILENT_DIRECT: u32 = 10;
const SILENT_RELAY: u32 = 20;
const ALIVE: Duration = Duration::from_secs(3);

fn patience() -> QuicTransportConfig {
    QuicTransportConfig::builder().datagram_send_buffer_size(crate::pace::WAITS).congestion_controller_factory(Arc::new(crate::pace::Evenly))
        // What overtakes another on the way isn't lost.
        .packet_threshold(24).time_threshold(1.5)
        .max_idle_timeout(Some(VarInt::from_u32(SILENT_RELAY * 1000).into()))
        // Only saves and the first words go by streams. Someone with a game of their own making can't fill this one's memory.
        .max_concurrent_uni_streams(0u32.into()).max_concurrent_bidi_streams(8u32.into()).receive_window((4u32 << 20).into())
        .keep_alive_interval(ALIVE).default_path_keep_alive_interval(ALIVE).build()
}

#[derive(Default)]
struct Quiet { seen: u64, looks: u32 }

impl Quiet {
    fn gone(&mut self, came: u64, direct: bool) -> bool {
        self.looks = if came == self.seen { self.looks + 1 } else { 0 };
        self.seen = came;
        self.looks >= if direct { SILENT_DIRECT } else { SILENT_RELAY }
    }
}

async fn silence(conn: &Connection) {
    let mut quiet = Quiet::default();
    loop {
        sleep(Duration::from_secs(1)).await;
        let direct = conn.paths().iter().any(|p| p.is_selected() && p.is_ip());
        if quiet.gone(conn.stats().udp_rx.datagrams, direct) { return }
    }
}

pub fn code(id: EndpointId, secret: &Secret) -> String {
    let mut raw = id.as_bytes().to_vec();
    raw.extend(secret);
    BASE32_NOPAD.encode(&raw)
}

pub fn parse_code(text: &str) -> Result<(EndpointId, Secret)> {
    let clean: String = text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase();
    let raw = BASE32_NOPAD.decode(clean.as_bytes()).ok().filter(|r| r.len() == 40)
        .context("that join code isn't complete: copy all of it")?;
    let id = EndpointId::from_bytes(raw[..32].try_into()?).context("that join code has a wrong letter in it")?;
    Ok((id, raw[32..].try_into()?))
}

fn keep(file: &Path, key: &SecretKey, secret: &Secret) -> Result<()> {
    Ok(crate::saves::write_whole(file, &[&key.to_bytes()[..], secret].concat())?)
}

fn fresh_secret() -> Secret {
    SecretKey::generate().to_bytes()[..8].try_into().expect("eight")
}

fn identity(file: &Path) -> Result<(SecretKey, Secret)> {
    if !file.exists() {
        let mut raw = SecretKey::generate().to_bytes().to_vec();
        raw.extend(&SecretKey::generate().to_bytes()[..8]);
        crate::saves::write_whole(file, &raw).context("can't save the join code")?;
    }
    let raw = fs::read(file)?;
    ensure!(raw.len() == 40, "{} is damaged: delete it to get a new code", file.display());
    Ok((SecretKey::from_bytes(raw[..32].try_into()?), raw[32..].try_into()?))
}

pub enum Role { Host { identity: PathBuf }, Join { code: String } }

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub text: String,
    pub code: Option<String>,
    pub connected: bool,
    pub route: &'static str,
    pub ping_ms: Option<u32>,
    /// How long each player's messages take to get here, in milliseconds.
    pub ways: [Option<f32>; MOST_PLAYERS],
    pub failed: bool,
    pub me: Id,
    pub players: Vec<Seat>,
    pub primary: Option<Id>,
    pub able: [bool; MOST_PLAYERS],
    pub relayed: u64,
    pub refused: u64,
    pub moved: Option<String>,
}

impl Status {
    pub fn pairs(&self, id: Id) -> bool {
        let can = |id: Id| self.able.get(usize::from(id)).is_some_and(|a| *a);
        self.connected && id != self.me && self.players.iter().any(|s| s.id == id) && can(id) && can(HOST_ID)
    }
}

pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
struct Lost { big: AtomicU64, out: AtomicU64, came: AtomicU64 }

#[derive(Clone)]
struct Shared { status: Arc<Mutex<Status>>, log: Log, lost: Arc<Lost> }

impl Shared {
    fn new(log: Log) -> Shared { Shared { status: Arc::default(), log, lost: Arc::default() } }

    fn count(&self, which: &AtomicU64, what: impl FnOnce() -> String) {
        let n = which.fetch_add(1, Relaxed) + 1;
        if n.is_power_of_two() { (self.log)(&format!("link: {n} packets {}", what())) }
    }
    fn no_room(&self) { self.count(&self.lost.out, || "had no room to go out".into()) }
    fn hand(&self, inlet: &std_mpsc::SyncSender<Came>, from: Id, p: &[u8]) {
        if let Err(std_mpsc::TrySendError::Full(_)) = inlet.try_send((from, p.to_vec(), Instant::now())) { self.count(&self.lost.came, || "came faster than the game reads them".into()) }
    }
    fn post(&self, to: &Connection, d: Vec<u8>) {
        let (size, first) = (d.len(), d.get(1).copied().unwrap_or(0));
        if d.len() > 1 && !crate::pace::goes(&d[1..], to.datagram_send_buffer_space()) { return self.no_room() }
        if let Err(SendDatagramError::TooLarge) = to.send_datagram(d.into()) {
            self.count(&self.lost.big, || format!("too big to go over: this one starts with {first} and has {size} bytes, {:?} would fit", to.max_datagram_size()));
        }
    }

    fn say(&self, text: &str) {
        (self.log)(&format!("link: {text}"));
        self.status.lock().unwrap_or_else(PoisonError::into_inner).text = text.into();
    }
}

pub const MOST_PLAYERS: usize = 6;
pub type Id = u8;
pub const HOST_ID: Id = 0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seat { pub id: Id, pub serial: u16 }

#[derive(Clone, Copy)]
struct Sitting { serial: u16, who: u64, turn: u32 }

const TURN_KEPT: Duration = Duration::from_secs(60);
const TURN_AGAIN: Duration = Duration::from_secs(300);
const CODE_KEPT: Duration = Duration::from_secs(180);
const MOST_AWAY: usize = 16;

#[derive(Default)]
pub struct Lobby {
    seats: [Option<Sitting>; MOST_PLAYERS],
    serial: u16,
    turn: u32,
    away: Vec<(Sitting, Instant)>,
    given: Vec<(u64, Instant)>,
    able: [Option<u16>; MOST_PLAYERS],
}

impl Lobby {
    pub fn take(&mut self, who: u64) -> Option<(Seat, Option<Seat>)> { self.take_at(who, Instant::now()) }

    fn take_at(&mut self, who: u64, now: Instant) -> Option<(Seat, Option<Seat>)> {
        let old = (1..MOST_PLAYERS).find(|&i| self.seats[i].is_some_and(|s| s.who == who));
        let was = old.map(|i| (i, self.seats[i].take().expect("found")));
        let Some(id) = (1..MOST_PLAYERS).find(|&i| self.seats[i].is_none()) else { return None };
        self.given.retain(|g| now - g.1 < TURN_AGAIN);
        let turn = was.map(|w| w.1.turn).or_else(|| {
            let turn = self.away.iter().find(|a| a.0.who == who && now - a.1 < TURN_KEPT)?.0.turn;
            if self.given.iter().any(|g| g.0 == who) { return None }
            if self.given.len() == MOST_AWAY { self.given.remove(0); }
            self.given.push((who, now));
            Some(turn)
        });
        self.away.retain(|a| a.0.who != who);
        let turn = turn.unwrap_or_else(|| { self.turn += 1; self.turn });
        self.serial = self.serial.wrapping_add(1).max(1);
        self.seats[id] = Some(Sitting { serial: self.serial, who, turn });
        Some((Seat { id: id as Id, serial: self.serial }, was.map(|(i, s)| Seat { id: i as Id, serial: s.serial })))
    }

    pub fn leave(&mut self, seat: Seat) -> bool { self.free(seat).is_some() }

    fn free(&mut self, seat: Seat) -> Option<Sitting> {
        self.seats.get_mut(usize::from(seat.id)).filter(|_| seat.id != HOST_ID)?.take_if(|s| s.serial == seat.serial)
    }

    fn lose(&mut self, seat: Seat, now: Instant) -> bool {
        let Some(s) = self.free(seat) else { return false };
        self.away.retain(|a| now - a.1 < CODE_KEPT);
        if self.away.len() == MOST_AWAY { self.away.remove(0); }
        self.away.push((s, now));
        true
    }

    fn throw_out(&mut self, seat: Seat) -> bool {
        let away = self.away.len();
        self.away.retain(|a| a.0.serial != seat.serial);
        self.leave(seat) || self.away.len() < away
    }

    fn forget_away(&mut self) { self.away.clear(); }

    fn knows(&self, who: u64, now: Instant) -> bool {
        self.seats.iter().flatten().any(|s| s.who == who) || self.away.iter().any(|a| a.0.who == who && now - a.1 < CODE_KEPT)
    }

    pub fn holds(&self, seat: Seat) -> bool {
        self.seats.get(usize::from(seat.id)).is_some_and(|s| s.is_some_and(|s| s.serial == seat.serial))
    }

    pub fn seats(&self) -> Vec<Seat> {
        let others = self.seats.iter().enumerate().filter_map(|(i, s)| s.map(|s| Seat { id: i as Id, serial: s.serial }));
        std::iter::once(Seat::default()).chain(others).collect()
    }

    pub fn primary(&self) -> Option<Id> {
        (1..MOST_PLAYERS).filter_map(|i| self.seats[i].map(|s| (s.turn, i as Id))).min().map(|s| s.1)
    }

    pub fn hello(&mut self, seat: Seat) {
        if self.holds(seat) { self.able[usize::from(seat.id)] = Some(seat.serial) }
    }

    pub fn able(&self, id: Id) -> bool {
        id == HOST_ID || self.able.get(usize::from(id)).copied().flatten().is_some_and(|serial| self.holds(Seat { id, serial }))
    }

    pub fn all_able(&self) -> [bool; MOST_PLAYERS] { std::array::from_fn(|i| self.able(i as Id)) }

    pub fn world_to(&self) -> Vec<Id> {
        let first = self.primary();
        self.seats().into_iter().map(|s| s.id).filter(|&id| id != HOST_ID && (Some(id) == first || self.able(id))).collect()
    }

    pub fn for_host<'a>(&self, from: Id, packet: &'a [u8]) -> Option<&'a [u8]> {
        if packet.first() == Some(&kind::TO) {
            return addressed(packet).filter(|(to, _)| *to == HOST_ID && self.able(from)).map(|a| a.1);
        }
        (packet != kind::HELLO && (self.primary() == Some(from) || kind::from_anyone(packet) || self.able(from))).then_some(packet)
    }

    pub fn relay_to(&self, from: Id, packet: &[u8]) -> Vec<Id> {
        if packet.first() == Some(&kind::TO) {
            return addressed(packet).map(|a| a.0).filter(|&to| to != from && to != HOST_ID && self.able(from) && self.able(to)).into_iter().collect();
        }
        if !kind::relayed(packet) { return Vec::new() }
        self.seats().into_iter().map(|s| s.id).filter(|&id| id != from && id != HOST_ID).collect()
    }

}

#[derive(Default)]
pub struct Apart([Option<Instant>; MOST_PLAYERS]);

impl Apart {
    const LASTS: Duration = Duration::from_secs(1);

    pub fn takes(&mut self, from: Id, addressed: bool, packet: &[u8], now: Instant) -> bool {
        let Some(last) = self.0.get_mut(usize::from(from)).filter(|_| kind::told_apart(packet)) else { return true };
        if addressed { *last = Some(now) }
        addressed || last.is_none_or(|t| now.saturating_duration_since(t) >= Self::LASTS)
    }
}

pub fn has_address(datagram: &[u8]) -> bool { datagram.get(1) == Some(&kind::TO) }

#[derive(Default)]
struct Known { heard: [Option<(u16, Instant)>; MOST_PLAYERS] }

const HELLO_LASTS: Duration = Duration::from_secs(12);
const HELLO_EACH: u32 = 2;

impl Known {
    fn hello(&mut self, from: Id, players: &[Seat], now: Instant) {
        if let Some(s) = players.iter().find(|s| s.id == from) { self.heard[usize::from(from)] = Some((s.serial, now)) }
    }
    fn able(&self, me: Id, players: &[Seat], now: Instant) -> [bool; MOST_PLAYERS] {
        std::array::from_fn(|i| i == usize::from(me) || self.heard[i].is_some_and(|(serial, at)|
            i == usize::from(HOST_ID) || now.saturating_duration_since(at) < HELLO_LASTS && players.contains(&Seat { id: i as Id, serial })))
    }
}

fn posted(whom: For, packet: Vec<u8>, first: bool, can: &[bool; MOST_PLAYERS]) -> Option<Vec<u8>> {
    let host = can[usize::from(HOST_ID)];
    match whom {
        For::One(id) => (host && can.get(usize::from(id)) == Some(&true)).then(|| address(id, &packet)),
        For::World => (first || host || kind::from_anyone(&packet)).then_some(packet),
    }
}

fn address(to: Id, packet: &[u8]) -> Vec<u8> { [&[kind::TO, to][..], packet].concat() }

fn addressed(p: &[u8]) -> Option<(Id, &[u8])> {
    let &[kind::TO, to, ref rest @ ..] = p else { return None };
    let ours = matches!(rest.first(), None | Some(&(kind::TO | kind::LOBBY | kind::SECRET))) || *rest == kind::HELLO;
    (usize::from(to) < MOST_PLAYERS && !ours).then_some((to, rest))
}

pub fn stamp(from: Id, packet: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(packet.len() + 1);
    b.push(from);
    b.extend_from_slice(packet);
    b
}

pub fn from_client(seat: Id, datagram: &[u8]) -> Option<&[u8]> {
    let (&from, rest) = datagram.split_first()?;
    (from == seat && !rest.is_empty()).then_some(rest)
}

pub fn from_host(me: Id, datagram: &[u8]) -> Option<(Id, &[u8])> {
    let (&from, rest) = datagram.split_first()?;
    if usize::from(from) >= MOST_PLAYERS || from == me || rest.is_empty() { return None }
    if rest[0] == kind::TO {
        return addressed(rest).filter(|(to, _)| from != HOST_ID && *to == me).map(|(_, p)| (from, p));
    }
    (from == HOST_ID || kind::relayed(rest)).then_some((from, rest))
}

pub fn roster(seats: &[Seat], primary: Option<Id>) -> Vec<u8> {
    let mut b = vec![kind::LOBBY, primary.unwrap_or(HOST_ID)];
    for s in seats {
        b.push(s.id);
        b.extend(s.serial.to_le_bytes());
    }
    b
}

pub fn read_roster(p: &[u8]) -> Option<(Vec<Seat>, Option<Id>)> {
    let (&[tag, primary], rest) = p.split_first_chunk::<2>()?;
    if tag != kind::LOBBY || rest.len() % 3 != 0 || rest.len() / 3 > MOST_PLAYERS || usize::from(primary) >= MOST_PLAYERS {
        return None;
    }
    let seats: Vec<Seat> = rest.chunks(3).map(|c| Seat { id: c[0], serial: u16::from_le_bytes([c[1], c[2]]) }).collect();
    let fine = seats.iter().all(|s| usize::from(s.id) < MOST_PLAYERS) && seats.iter().enumerate().all(|(i, s)| seats[..i].iter().all(|o| o.id != s.id));
    fine.then(|| (seats, Some(primary).filter(|&p| p != HOST_ID)))
}

#[derive(Clone, Copy, Debug)]
pub enum Order {
    NewCode,
    Kick(Seat),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum For { One(Id), World }

const MOST_OUT: usize = 512;
const MOST_CAME: usize = 4096;

/// Who sent it, what they said, and when it came in.
pub type Came = (Id, Vec<u8>, Instant);

pub struct Link { orders: mpsc::UnboundedSender<Order>, pub desk: Arc<Desk>, shared: Shared, out: mpsc::Sender<Vec<u8>>, posts: mpsc::Sender<(For, Vec<u8>)>, inbox: std_mpsc::Receiver<Came>, stop: Arc<Notify> }

impl Link {
    pub fn start(role: Role, log: Log) -> Link { Link::start_with(role, log, None) }

    pub fn start_with(role: Role, log: Log, folder: Option<PathBuf>) -> Link {
        let shared = Shared::new(log);
        let (out, outbox) = mpsc::channel(MOST_OUT);
        let (posts, postbox) = mpsc::channel(MOST_OUT);
        let (orders, told) = mpsc::unbounded_channel();
        let (inlet, inbox) = std_mpsc::sync_channel(MOST_CAME);
        let stop = Arc::new(Notify::new());
        let desk = Arc::new(Desk::new(folder));
        let parcels = desk.clone();
        let (s, halt) = (shared.clone(), stop.clone());
        std::thread::spawn(move || {
            let run = async {
                let pipe = Pipe { orders: told, outbox, postbox, inlet, shared: s.clone(), desk: parcels, token: game_token() };
                go(role, pipe, &halt).await
            };
            let done = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()
                .context("no network thread").and_then(|rt| {
                    // A mistake in the network code mustn't leave the menu saying connected for ever: it ends like an error.
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.block_on(run))).unwrap_or_else(|p| Err(crashed(&*p)));
                    rt.shutdown_timeout(Duration::from_secs(1));
                    r
                });
            let mut status = s.status.lock().unwrap_or_else(PoisonError::into_inner);
            status.connected = false;
            if let Err(e) = done {
                status.failed = true;
                status.text = format!("{e:#}");
                (s.log)(&format!("link: stopped: {e:#}"));
            }
        });
        Link { orders, desk, shared, out, posts, inbox, stop }
    }

    pub fn status(&self) -> Status { self.shared.status.lock().unwrap_or_else(PoisonError::into_inner).clone() }
    pub fn order(&self, what: Order) { let _ = self.orders.send(what); }
    pub fn send(&self, packet: Vec<u8>) {
        if let Err(mpsc::error::TrySendError::Full(_)) = self.out.try_send(packet) { self.shared.no_room() }
    }
    pub fn send_to(&self, id: Id, packet: Vec<u8>) {
        if self.shared.status.lock().unwrap_or_else(PoisonError::into_inner).pairs(id) { self.put(For::One(id), packet) }
    }
    pub fn send_world(&self, packet: Vec<u8>) { self.put(For::World, packet) }
    fn put(&self, whom: For, packet: Vec<u8>) {
        if let Err(mpsc::error::TrySendError::Full(_)) = self.posts.try_send((whom, packet)) { self.shared.no_room() }
    }
    pub fn receive(&self) -> Option<Vec<u8>> { self.receive_from().map(|p| p.1) }
    pub fn receive_from(&self) -> Option<(Id, Vec<u8>)> { self.receive_at().map(|p| (p.0, p.1)) }
    /// And when it came in. It is read only with the game's next picture.
    pub fn receive_at(&self) -> Option<Came> { self.inbox.try_recv().ok() }
}

impl Drop for Link { fn drop(&mut self) { self.stop.notify_one() } }

fn crashed(p: &(dyn std::any::Any + Send)) -> anyhow::Error {
    let why = p.downcast_ref::<&str>().copied().or_else(|| p.downcast_ref::<String>().map(String::as_str)).unwrap_or("no reason given");
    anyhow::anyhow!("the connection stopped by a mistake in Duomp: {why}")
}

struct Pipe { orders: mpsc::UnboundedReceiver<Order>, outbox: mpsc::Receiver<Vec<u8>>, postbox: mpsc::Receiver<(For, Vec<u8>)>, inlet: std_mpsc::SyncSender<Came>, shared: Shared, desk: Arc<Desk>, token: u64 }

fn route(conn: &Connection, shared: &Shared) {
    let paths = conn.paths();
    let path = paths.iter().find(|p| p.is_selected());
    let mut s = shared.status.lock().unwrap_or_else(PoisonError::into_inner);
    let route = path.as_ref().map_or("", |p| if p.is_ip() { "direct" } else { "through a relay" });
    if route != s.route { (shared.log)(&format!("link: route {route}")); s.route = route; }
    s.ping_ms = path.as_ref().map(|p| p.rtt().as_millis() as u32);
    let Some(p) = path else { return };
    let (n, ping) = (p.stats(), p.rtt().as_millis() as u32);
    let line = WENT.lock().unwrap_or_else(PoisonError::into_inner).look(ping, [n.sent_packets, n.lost_packets, n.udp_tx.bytes, n.udp_rx.datagrams, n.udp_rx.bytes]);
    drop(s);
    if let Some(line) = line { (shared.log)(&line) }
}

/// What went over the line since the last time, for the log. The counters belong to a path, and begin anew with another.
struct Went { looks: u32, least: u32, most: u32, was: [u64; 5] }
static WENT: Mutex<Went> = Mutex::new(Went { looks: 0, least: u32::MAX, most: 0, was: [0; 5] });

impl Went {
    const EACH: u32 = 5;
    /// Asked once a second. `is`: packets out, lost of them, bytes out, packets in, bytes in.
    fn look(&mut self, ping: u32, is: [u64; 5]) -> Option<String> {
        (self.looks, self.least, self.most) = (self.looks + 1, self.least.min(ping), self.most.max(ping));
        if self.looks < Self::EACH { return None }
        let [out, lost, sent, came, got] = std::array::from_fn(|i| is[i].checked_sub(self.was[i]).unwrap_or(is[i]));
        let line = format!("line: ping {} to {} ms, out {out} packets, {lost} lost ({:.1}%), {} KB a second, in {came} packets, {} KB a second",
            self.least, self.most, lost as f64 * 100.0 / out.max(1) as f64, sent / 1024 / u64::from(Self::EACH), got / 1024 / u64::from(Self::EACH));
        *self = Went { looks: 0, least: u32::MAX, most: 0, was: is };
        Some(line)
    }
}

fn one_way(conn: &Connection) -> Option<f32> {
    conn.paths().iter().find(|p| p.is_selected()).map(|p| p.rtt().as_secs_f32() * 500.0)
}

impl Pipe {
    async fn carry(&mut self, conn: &Connection, me: Id, code: &mut (EndpointId, Secret)) -> bool {
        let _bye = Bye(conn.clone());
        while self.outbox.try_recv().is_ok() {}
        while self.postbox.try_recv().is_ok() {}
        {
            let mut s = self.shared.status.lock().unwrap_or_else(PoisonError::into_inner);
            (s.connected, s.me, s.players, s.primary) = (true, me, vec![Seat::default()], None);
            s.able = std::array::from_fn(|i| i == usize::from(me));
        }
        self.shared.say("Connected");
        (self.shared.log)(&format!("lobby: in as player {me}"));
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let saves = self.desk.clone().serve(conn.clone(), false, self.shared.log.clone());
        tokio::pin!(saves);
        let quiet = silence(conn);
        tokio::pin!(quiet);
        let (mut primary, mut dropped) = (false, 0u32);
        let (mut known, mut players, mut looks) = (Known::default(), vec![Seat::default()], 0u32);
        let mut can = [false; MOST_PLAYERS];
        let mut apart = Apart::default();
        loop {
            tokio::select! {
                () = &mut quiet => {
                    conn.close(0u32.into(), SILENT);
                    break;
                }
                () = &mut saves => {}
                Some(packet) = self.outbox.recv() => {
                    if primary || can[usize::from(HOST_ID)] || kind::from_anyone(&packet) {
                        self.shared.post(conn, stamp(me, &packet));
                    }
                }
                Some((whom, packet)) = self.postbox.recv() => {
                    if let Some(p) = posted(whom, packet, primary, &can) { self.shared.post(conn, stamp(me, &p)) }
                }
                got = conn.read_datagram() => match got {
                    Ok(d) => match from_host(me, &d) {
                        Some((HOST_ID, p)) if p.first() == Some(&kind::LOBBY) => {
                            if let Some((all, first)) = read_roster(p) {
                                primary = first == Some(me);
                                let news = players != all;
                                players = all;
                                {
                                    let mut s = self.shared.status.lock().unwrap_or_else(PoisonError::into_inner);
                                    if s.players != players || s.primary != first {
                                        (self.shared.log)(&format!("lobby: {} in, first friend {:?}, me {me}", players.len(), first));
                                    }
                                    (s.players, s.primary) = (players.clone(), first);
                                }
                                self.who_can(&known, me, &players, &mut can);
                                if news { self.shared.post(conn, stamp(me, &kind::HELLO)) }
                            }
                        }
                        Some((from, p)) if p == kind::HELLO => {
                            known.hello(from, &players, Instant::now());
                            self.who_can(&known, me, &players, &mut can);
                        }
                        Some((HOST_ID, p)) if p.first() == Some(&kind::SECRET) => {
                            if let Ok(new) = Secret::try_from(&p[1..]) && new != code.1 {
                                code.1 = new;
                                (self.shared.log)("lobby: the host has another join code now");
                                self.shared.status.lock().unwrap_or_else(PoisonError::into_inner).moved = Some(self::code(code.0, &new));
                            }
                        }
                        Some((from, p)) => if apart.takes(from, has_address(&d), p, Instant::now()) { self.shared.hand(&self.inlet, from, p) },
                        None => {
                            dropped += 1;
                            if dropped.is_power_of_two() { (self.shared.log)(&format!("lobby: refused {dropped} packets with a wrong number")) }
                        }
                    },
                    Err(_) => break,
                },
                _ = tick.tick() => {
                    route(conn, &self.shared);
                    // The others' come through the host. How long they take to the host isn't told here, so that part stays.
                    self.shared.status.lock().unwrap_or_else(PoisonError::into_inner).ways = [one_way(conn); MOST_PLAYERS];
                    if looks % HELLO_EACH == 0 { self.shared.post(conn, stamp(me, &kind::HELLO)) }
                    looks = looks.wrapping_add(1);
                    self.who_can(&known, me, &players, &mut can);
                }
            }
        }
        let why = conn.closed().await;
        (self.shared.log)(&format!("link: ended: {why}"));
        let mut s = self.shared.status.lock().unwrap_or_else(PoisonError::into_inner);
        (s.connected, s.ping_ms, s.ways, s.route, s.players, s.primary, s.able) = (false, None, [None; MOST_PLAYERS], "", Vec::new(), None, Default::default());
        matches!(why, ConnectionError::ApplicationClosed(c) if c.error_code == KICKED.into())
    }

    fn who_can(&self, known: &Known, me: Id, players: &[Seat], can: &mut [bool; MOST_PLAYERS]) {
        let now = known.able(me, players, Instant::now());
        if now != *can {
            (self.shared.log)(&format!("lobby: straight to each other: {:?}", (0..MOST_PLAYERS).filter(|&i| now[i]).collect::<Vec<_>>()));
            (*can, self.shared.status.lock().unwrap_or_else(PoisonError::into_inner).able) = (now, now);
        }
    }
}

pub fn game_token() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    static TOKEN: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *TOKEN.get_or_init(|| RandomState::new().hash_one(std::time::Instant::now()))
}

const SILENT: &[u8] = b"silent";

struct Bye(Connection);
impl Drop for Bye { fn drop(&mut self) { self.0.close(0u32.into(), b"bye") } }

async fn stay(ep: Endpoint, halt: &Notify, work: impl Future<Output = Result<()>>) -> Result<()> {
    let r = tokio::select! { r = work => r, () = halt.notified() => Ok(()) };
    let _ = timeout(Duration::from_secs(1), ep.close()).await;
    r
}

async fn go(role: Role, pipe: Pipe, halt: &Notify) -> Result<()> {
    pipe.shared.say("Going online...");
    match role {
        Role::Host { identity: file } => {
            let (key, secret) = identity(&file)?;
            let ep = Endpoint::builder(presets::N0).secret_key(key.clone()).alpns(vec![ALPN.to_vec()]).transport_config(patience()).bind().await?;
            stay(ep.clone(), halt, async move {
                pipe.shared.status.lock().unwrap_or_else(PoisonError::into_inner).code = Some(code(ep.id(), &secret));
                if timeout(Duration::from_secs(20), ep.online()).await.is_err() {
                    pipe.shared.say("No relay answered: check this PC's internet");
                }
                host_kept(ep, secret, Some((file, key)), pipe).await
            }).await
        }
        Role::Join { code } => {
            let (id, secret) = parse_code(&code)?;
            let ep = Endpoint::builder(presets::N0).transport_config(patience()).bind().await?;
            stay(ep.clone(), halt, join(ep, id.into(), secret, pipe)).await
        }
    }
}

const OK: u8 = 1;
const WRONG_CODE: u8 = 0;
const WRONG_VERSION: u8 = 2;
const FULL: u8 = 3;
const KICKED: u32 = 2;

async fn let_in(conn: &Connection, hub: &Mutex<Hub>) -> Result<Seat> {
    let (mut send, mut recv) = conn.accept_bi().await?;
    let mut got = [0; 10];
    recv.read_exact(&mut got).await?;
    let is = |secret: &Secret| got[2..10].iter().zip(secret).fold(0, |d, (a, b)| d | (a ^ b)) == 0;
    let same = |h: &Hub| is(&h.secret);
    let old = |h: &Hub| h.old.iter().any(is);
    let right_version = got[..2] == VERSION.to_le_bytes();
    let mut answer = {
        let h = hub.lock().unwrap_or_else(PoisonError::into_inner);
        if same(&h) { if right_version { OK } else { WRONG_VERSION } } else if right_version && old(&h) { OK } else { WRONG_CODE }
    };
    let mut token = [0; 8];
    if answer == OK {
        recv.read_exact(&mut token).await?;
    }
    let mut seat = None;
    if answer == OK {
        let mut h = hub.lock().unwrap_or_else(PoisonError::into_inner);
        let token = u64::from_le_bytes(token);
        match if same(&h) || (old(&h) && h.lobby.knows(token, Instant::now())) { h.lobby.take(token) } else { answer = WRONG_CODE; None } {
            Some((s, old)) => {
                if let Some(old) = old.and_then(|o| h.players.remove(&o.id)) {
                    old.1.close(1u32.into(), b"joined again");
                }
                seat = Some(s);
            }
            None if answer == OK => answer = FULL,
            None => {}
        }
    }
    send.write_all(&[answer, seat.map_or(0, |s| s.id)]).await?;
    send.finish()?;
    if let Some(s) = seat { return Ok(s) }
    let _ = timeout(Duration::from_secs(2), conn.closed()).await;
    bail!(match answer { WRONG_CODE => "wrong code", FULL => "the lobby is full (6 players)", _ => "a different Duomp version" })
}

const MOST_OLD: usize = 8;

#[derive(Default)]
struct Hub {
    secret: Secret,
    old: Vec<Secret>,
    moved: bool,
    lobby: Lobby,
    players: std::collections::BTreeMap<Id, (u16, Connection)>,
    desk: Option<Seat>,
    relayed: u64,
    refused: u64,
}

impl Hub {
    fn publish(&self, shared: &Shared) {
        let mut s = shared.status.lock().unwrap_or_else(PoisonError::into_inner);
        (s.connected, s.me, s.players, s.primary) = (!self.players.is_empty(), HOST_ID, self.lobby.seats(), self.lobby.primary());
        (s.relayed, s.refused, s.able) = (self.relayed, self.refused, self.lobby.all_able());
        s.ways = std::array::from_fn(|i| one_way(&self.players.get(&(i as Id))?.1));
    }
    fn send(&self, to: &[Id], packet: &[u8], shared: &Shared) {
        let d = stamp(HOST_ID, packet);
        for id in to {
            if let Some((_, c)) = self.players.get(id) { shared.post(c, d.clone()) }
        }
    }
    fn hello(&self) {
        for (_, c) in self.players.values() { let _ = c.send_datagram(stamp(HOST_ID, &kind::HELLO).into()); }
    }
    fn tell_all(&self) {
        let r = roster(&self.lobby.seats(), self.lobby.primary());
        let new = [&[kind::SECRET][..], &self.secret].concat();
        for (_, c) in self.players.values() {
            let _ = c.send_datagram(stamp(HOST_ID, &r).into());
            if self.moved { let _ = c.send_datagram(stamp(HOST_ID, &new).into()); }
        }
    }
}

#[cfg(test)]
async fn host(ep: Endpoint, secret: Secret, pipe: Pipe) -> Result<()> {
    host_kept(ep, secret, None, pipe).await
}

async fn host_kept(ep: Endpoint, secret: Secret, kept: Option<(PathBuf, SecretKey)>, mut pipe: Pipe) -> Result<()> {
    // Not from the same number each time: by it the others know that this isn't the game they were in before.
    // Nor the second time one is begun without a restart.
    static BEGUN: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    let serial = (game_token() as u16).wrapping_add(BEGUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed).wrapping_mul(1009));
    let lobby = Lobby { serial, ..Lobby::default() };
    let hub = Arc::new(Mutex::new(Hub { secret, lobby, ..Hub::default() }));
    let mut orders = std::mem::replace(&mut pipe.orders, mpsc::unbounded_channel().1);
    let id = ep.id();
    let Pipe { mut outbox, mut postbox, inlet, shared, desk, .. } = pipe;
    shared.say("Waiting for your friends");
    let door = ep.clone();
    let (h, s) = (hub.clone(), shared.clone());
    let accepting = async move {
        while let Some(incoming) = door.accept().await {
            let (hub, shared, inlet, desk) = (h.clone(), s.clone(), inlet.clone(), desk.clone());
            tokio::spawn(async move {
                let log = shared.log.clone();
                let joined = timeout(Duration::from_secs(15), async {
                    let conn = incoming.await?;
                    let seat = let_in(&conn, &hub).await?;
                    anyhow::Ok((conn, seat))
                }).await;
                match joined {
                    Ok(Ok((conn, seat))) => serve(conn, seat, hub, shared, inlet, desk).await,
                    Ok(Err(e)) => log(&format!("lobby: turned someone away: {e:#}")),
                    Err(_) => log("lobby: turned someone away: too slow"),
                }
            });
        }
    };
    let sending = async {
        let mut told = [None; MOST_PLAYERS];
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let mut looks = 0u32;
        loop {
            tokio::select! {
                Some(packet) = outbox.recv() => {
                    let h = hub.lock().unwrap_or_else(PoisonError::into_inner);
                    let to: Vec<Id> = if kind::for_everyone(&packet) { h.players.iter().filter(|(id, p)| !kind::told_apart(&packet) || told[usize::from(**id)] != Some(p.0)).map(|p| *p.0).collect() } else { h.lobby.primary().into_iter().collect() };
                    h.send(&to, &packet, &shared);
                }
                Some((whom, packet)) = postbox.recv() => {
                    let h = hub.lock().unwrap_or_else(PoisonError::into_inner);
                    let to = match whom {
                        For::World => h.lobby.world_to(),
                        For::One(id) if id != HOST_ID && h.lobby.able(id) => {
                            if kind::told_apart(&packet) { told[usize::from(id)] = h.players.get(&id).map(|p| p.0) }
                            vec![id]
                        }
                        For::One(_) => Vec::new(),
                    };
                    h.send(&to, &packet, &shared);
                }
                Some(order) = orders.recv() => {
                    // Writing the file can wait on the disk for a second: the joiners and readers mustn't wait for the hub
                    // that long. Only this loop changes the code, so it is still this one when the hub is taken again.
                    let secret = {
                        let mut h = hub.lock().unwrap_or_else(PoisonError::into_inner);
                        if let Order::Kick(seat) = order {
                            if !h.lobby.throw_out(seat) { continue }
                            if h.players.get(&seat.id).is_some_and(|p| p.0 == seat.serial) && let Some((_, c)) = h.players.remove(&seat.id) { c.close(KICKED.into(), b"kicked") }
                            if h.desk == Some(seat) { h.desk = None }
                            (shared.log)(&format!("lobby: player {} was thrown out", seat.id));
                        } else {
                            h.lobby.forget_away();
                            h.old.clear();
                        }
                        let was = std::mem::replace(&mut h.secret, fresh_secret());
                        if h.old.len() == MOST_OLD { h.old.remove(0); }
                        h.old.push(was);
                        h.moved = true;
                        h.secret
                    };
                    let saved = match kept.clone() {
                        Some((file, key)) => tokio::task::spawn_blocking(move || keep(&file, &key, &secret)).await.unwrap_or_else(|e| Err(e.into())),
                        None => Ok(()),
                    };
                    (shared.log)(&format!("lobby: another join code from now on, written down {}", saved.is_ok()));
                    let h = hub.lock().unwrap_or_else(PoisonError::into_inner);
                    shared.status.lock().unwrap_or_else(PoisonError::into_inner).code = Some(code(id, &secret));
                    h.tell_all();
                    h.publish(&shared);
                    drop(h);
                    if saved.is_err() { shared.say("The new join code works only while you host: it couldn't be saved") }
                }
                _ = tick.tick() => {
                    let h = hub.lock().unwrap_or_else(PoisonError::into_inner);
                    h.tell_all();
                    if looks % HELLO_EACH == 0 { h.hello() }
                    looks = looks.wrapping_add(1);
                    h.publish(&shared);
                    if let Some((_, c)) = h.lobby.primary().and_then(|p| h.players.get(&p)) { route(c, &shared) }
                }
            }
        }
    };
    tokio::select! { _ = accepting => {}, _ = sending => {} }
    Ok(())
}

async fn serve(conn: Connection, seat: Seat, hub: Arc<Mutex<Hub>>, shared: Shared, inlet: std_mpsc::SyncSender<Came>, desk: Arc<Desk>) {
    let log = shared.log.clone();
    let has_desk = {
        let mut h = hub.lock().unwrap_or_else(PoisonError::into_inner);
        if !h.lobby.holds(seat) { return conn.close(1u32.into(), b"not in") }
        h.players.insert(seat.id, (seat.serial, conn.clone()));
        let free = h.desk.is_none_or(|d| !h.lobby.holds(d));
        if free { h.desk = Some(seat) }
        log(&format!("lobby: player {} joined (serial {}), {} in now, first friend {:?}{}", seat.id, seat.serial, h.players.len() + 1,
            h.lobby.primary(), if free { ", saves and logs go to them" } else { "" }));
        h.tell_all();
        h.hello();
        h.publish(&shared);
        free
    };
    if has_desk {
        shared.say("Connected");
    }
    // Everyone gets the host's story as they join. What is sent by hand goes to one of them: when that one leaves, the
    // next takes over.
    let extras = async {
        let parcels = async {
            loop {
                let mine = {
                    let mut h = hub.lock().unwrap_or_else(PoisonError::into_inner);
                    if h.desk.is_none_or(|d| !h.lobby.holds(d)) && h.lobby.holds(seat) { h.desk = Some(seat) }
                    h.desk == Some(seat)
                };
                if mine { desk.clone().serve(conn.clone(), true, log.clone()).await }
                sleep(Duration::from_secs(1)).await;
            }
        };
        tokio::join!(desk.share_on_join(&conn, &log), parcels);
    };
    tokio::pin!(extras);
    let reading = async {
        let mut apart = Apart::default();
        while let Ok(d) = conn.read_datagram().await {
            let mut h = hub.lock().unwrap_or_else(PoisonError::into_inner);
            if !h.lobby.holds(seat) { break }
            let Some(p) = from_client(seat.id, &d) else {
                h.refused += 1;
                if h.refused.is_power_of_two() { log(&format!("lobby: refused {} packets with a wrong number (last from player {})", h.refused, seat.id)) }
                continue;
            };
            if p == kind::HELLO && !h.lobby.able(seat.id) {
                h.lobby.hello(seat);
                log(&format!("lobby: player {} can be sent to straight", seat.id));
                h.publish(&shared);
            }
            if let Some(ours) = h.lobby.for_host(seat.id, p) && apart.takes(seat.id, has_address(&d), ours, Instant::now()) { shared.hand(&inlet, seat.id, ours) }
            let to = h.lobby.relay_to(seat.id, p);
            if !to.is_empty() {
                for id in to {
                    if let Some((_, c)) = h.players.get(&id) { shared.post(c, d.to_vec()); h.relayed += 1; }
                }
                if h.relayed % 10_000 < 5 { log(&format!("lobby: {} packets passed on so far", h.relayed)) }
            }
        }
    };
    tokio::select! { () = reading => {}, () = &mut extras => {}, () = silence(&conn) => {} }
    let goodbye = matches!(conn.close_reason(), Some(ConnectionError::ApplicationClosed(c)) if c.reason[..] != *SILENT);
    conn.close(0u32.into(), SILENT);
    let why = conn.closed().await;
    let mut h = hub.lock().unwrap_or_else(PoisonError::into_inner);
    if if goodbye { h.lobby.leave(seat) } else { h.lobby.lose(seat, Instant::now()) } {
        h.players.remove(&seat.id);
    }
    if h.desk == Some(seat) { h.desk = None }
    log(&format!("lobby: player {} left ({why}), {} in now, first friend {:?}", seat.id, h.players.len() + 1, h.lobby.primary()));
    h.tell_all();
    h.publish(&shared);
    if h.players.is_empty() { shared.say("Waiting for your friends") }
}

async fn join(ep: Endpoint, to: EndpointAddr, secret: Secret, mut pipe: Pipe) -> Result<()> {
    let mut code = (to.id, secret);
    loop {
        pipe.shared.say("Looking for the host...");
        let linked = timeout(Duration::from_secs(20), async {
            let conn = ep.connect(to.clone(), ALPN).await?;
            let (mut send, mut recv) = conn.open_bi().await?;
            send.write_all(&VERSION.to_le_bytes()).await?;
            send.write_all(&code.1).await?;
            send.write_all(&pipe.token.to_le_bytes()).await?;
            send.finish()?;
            let mut answer = [0];
            recv.read_exact(&mut answer).await?;
            let mut id = [0];
            if answer[0] == OK { recv.read_exact(&mut id).await?; }
            anyhow::Ok((conn, answer[0], id[0]))
        }).await;
        match linked {
            Ok(Ok((conn, OK, me))) if (1..MOST_PLAYERS as u8).contains(&me) => {
                if pipe.carry(&conn, me, &mut code).await { bail!("The host removed you from the game") }
            }
            Ok(Ok((conn, answer, _))) => {
                conn.close(0u32.into(), b"refused");
                (pipe.shared.log)(&format!("lobby: the host said no ({answer})"));
                bail!(match answer {
                    WRONG_CODE => "That code is wrong: ask for it again",
                    FULL => "That game is full: six are playing",
                    _ => "You have different Duomp versions",
                });
            }
            Ok(Err(e)) => pipe.shared.say(&format!("Can't reach the host yet ({e:#})")),
            Err(_) => pipe.shared.say("Can't reach the host yet (no answer)"),
        }
        sleep(Duration::from_secs(2)).await;
    }
}

// Kept apart from `tests` below, which others add to.
#[cfg(test)]
mod locks {
    use super::*;

    fn quiet() -> Log { Arc::new(|_: &str| {}) }

    #[test]
    fn a_crash_while_the_status_is_held_stops_nothing_else() {
        let link = Link::start(Role::Join { code: "not a code".into() }, quiet());
        let gone = Instant::now() + Duration::from_secs(20);
        while !link.status().failed { assert!(Instant::now() < gone, "never stopped"); std::thread::sleep(Duration::from_millis(5)) }
        let status = link.shared.status.clone();
        assert!(std::thread::spawn(move || { let _held = status.lock(); panic!("on purpose") }).join().is_err());
        assert!(link.shared.status.is_poisoned());
        let s = link.status();
        assert!(s.failed && !s.connected && s.text.contains("join code"), "{}", s.text);
        link.send_to(2, vec![1]);
        link.shared.say("still here");
        assert_eq!(link.status().text, "still here");
    }

    #[test]
    fn a_crash_on_the_network_thread_is_told_as_a_reason() {
        let said = |p: Box<dyn std::any::Any + Send>| format!("{:#}", crashed(&*p));
        let p = std::panic::catch_unwind(|| panic!("plain")).unwrap_err();
        assert!(said(p).ends_with(": plain"));
        let p = std::panic::catch_unwind(|| panic!("with {}", 2)).unwrap_err();
        assert!(said(p).ends_with(": with 2"));
        assert!(said(Box::new(7u8)).ends_with(": no reason given"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lobby_hands_out_numbers_up_to_six_and_frees_them() {
        let who = |n: u8| u64::from(n);
        let mut l = Lobby::default();
        assert_eq!((l.seats(), l.primary()), (vec![Seat::default()], None));
        let seats: Vec<Seat> = (1..=5).map(|n| l.take(who(n)).unwrap().0).collect();
        assert_eq!(seats.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
        assert!(seats.windows(2).all(|w| w[0].serial != w[1].serial));
        assert_eq!(l.primary(), Some(1));
        assert!(l.take(who(6)).is_none());
        assert_eq!(l.seats().len(), MOST_PLAYERS);
        assert!(l.leave(seats[2]));
        assert!(!l.leave(seats[2]), "only once");
        let (s, old) = l.take(who(6)).unwrap();
        assert_eq!((s.id, old), (3, None));
        assert_ne!(s.serial, seats[2].serial);
        assert!(!l.leave(seats[2]) && l.holds(s));
        let (again, old) = l.take(who(2)).unwrap();
        assert_eq!(old, Some(seats[1]));
        assert_eq!(again.id, 2);
        assert_ne!(again.serial, seats[1].serial);
        assert!(!l.holds(seats[1]) && l.holds(again));
        assert!(l.leave(seats[0]));
        assert_eq!(l.primary(), Some(2));
        assert!(l.leave(again));
        assert_eq!(l.primary(), Some(4), "the one longest in, not the lowest number");
        let (back, _) = l.take(who(1)).unwrap();
        assert_eq!((back.id, l.primary()), (1, Some(4)));
        assert!(l.leave(back));
        assert!(!l.leave(Seat::default()) && !l.leave(Seat { id: 9, serial: 1 }));
    }

    #[test]
    fn whose_line_broke_has_their_turn_back_but_not_who_left_or_was_thrown_out() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut l = Lobby::default();
        let seats: Vec<Seat> = (1..=3).map(|n| l.take_at(n, t).unwrap().0).collect();
        assert!(l.lose(seats[0], at(0)) && !l.lose(seats[0], at(0)));
        assert_eq!(l.primary(), Some(2));
        assert_eq!(l.take_at(4, at(5)).unwrap().0.id, 1);
        assert!(l.knows(1, at(20)) && !l.knows(9, at(20)));
        let (back, old) = l.take_at(1, at(20)).unwrap();
        assert_eq!((back.id, old, l.primary()), (4, None, Some(4)));
        assert_ne!(back.serial, seats[0].serial);
        assert!(l.lose(back, at(30)));
        assert!(l.knows(1, at(200)) && !l.knows(1, at(211)));
        let (back, _) = l.take_at(1, at(100)).unwrap();
        assert_eq!((back.id, l.primary()), (4, Some(2)));
        assert!(l.leave(back) && !l.knows(1, at(101)));
        assert!(l.throw_out(seats[1]) && !l.knows(2, at(101)));
        assert!(l.lose(seats[2], at(101)) && l.knows(3, at(102)));
        assert!(l.throw_out(seats[2]) && !l.knows(3, at(102)));
        assert!(!l.throw_out(seats[2]) && !l.throw_out(Seat::default()));
        let (six, _) = l.take_at(6, at(103)).unwrap();
        let (seven, _) = l.take_at(7, at(103)).unwrap();
        assert!(l.lose(six, at(104)));
        l.forget_away();
        assert!(!l.knows(6, at(104)) && l.knows(7, at(104)) && l.leave(seven));
        let (five, _) = l.take_at(5, at(110)).unwrap();
        assert!(!l.throw_out(Seat { id: five.id, serial: seats[1].serial }) && l.holds(five));
        for n in 100..200 {
            let s = l.take_at(n, at(120)).unwrap().0;
            assert!(l.lose(s, at(120)));
        }
        assert_eq!(l.away.len(), MOST_AWAY);
    }

    /// Of three, the second's line breaks and somebody new gets their number before they are back. What the host knew
    /// of the one who left (that they can be sent to straight) is not given to the newcomer, nothing addressed to that
    /// number goes anywhere until the newcomer says hello, and the one who comes back has another number.
    #[test]
    fn a_number_taken_by_somebody_new_carries_nothing_of_who_had_it() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut l = Lobby::default();
        let seats: Vec<Seat> = (1..=3).map(|n| l.take_at(n, t).unwrap().0).collect();
        seats.iter().for_each(|s| l.hello(*s));
        let to_two = address(2, &[kind::PLAYER, 5]);
        assert_eq!((l.relay_to(1, &to_two), l.world_to()), (vec![2], vec![1, 2, 3]));
        assert!(l.lose(seats[1], at(1)));
        let (new, old) = l.take_at(9, at(2)).unwrap();
        assert_eq!((new.id, old, l.primary()), (2, None, Some(1)));
        assert!(!l.able(2) && l.relay_to(1, &to_two).is_empty() && l.world_to() == [1, 3], "no hello from the newcomer yet");
        l.hello(seats[1]);
        assert!(!l.able(2), "a late hello of the one who left counts for nothing");
        let (back, old) = l.take_at(2, at(5)).unwrap();
        assert_eq!((back.id, old, l.primary()), (4, None, Some(1)), "another number, and the first friend stays first");
        assert!(!l.able(4) && l.relay_to(4, &address(2, &[kind::PLAYER, 5])).is_empty());
        l.hello(new);
        assert!(l.able(2) && l.relay_to(1, &to_two) == [2] && !l.able(4));
        assert!(l.lose(seats[0], at(6)) && l.primary() == Some(4), "the one whose line broke has their second turn back");
    }

    #[test]
    fn a_bad_line_gives_the_first_place_back_once_and_not_to_and_fro() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut l = Lobby::default();
        let mut one = l.take_at(1, t).unwrap().0;
        let two = l.take_at(2, t).unwrap().0;
        let mut first = vec![l.primary()];
        for n in 0..9 {
            assert!(l.lose(one, at(n * 30)));
            first.push(l.primary());
            one = l.take_at(1, at(n * 30 + 10)).unwrap().0;
            first.push(l.primary());
        }
        first.dedup();
        assert_eq!(first, [Some(1), Some(2), Some(1), Some(2)], "back once, and then it stays");
        assert!(l.lose(two, at(1000)) && l.primary() == Some(1));
        l.take_at(2, at(1010)).unwrap();
        assert_eq!(l.primary(), Some(2));
        assert_eq!(l.given.len(), 1, "old ones are forgotten");
    }

    #[test]
    fn a_relay_has_twice_the_time_of_a_direct_line() {
        let run = |direct: bool, came: &dyn Fn(u64) -> u64| {
            let mut q = Quiet::default();
            (1..100).find(|&second| q.gone(came(second), direct))
        };
        assert_eq!((run(true, &|s| s.min(30)), run(false, &|s| s.min(30))), (Some(40), Some(50)));
        let gap = |long: u64| move |s: u64| if s < 30 { s } else { s.max(30 + long) - long };
        assert_eq!((run(false, &gap(12)), run(true, &gap(8))), (None, None));
        assert!(run(true, &gap(12)).is_some());
    }

    #[test]
    fn nothing_is_passed_back_to_its_sender_and_wrong_numbers_are_refused() {
        let mut l = Lobby::default();
        for n in 1..=4 { l.take(n); }
        let player = [crate::state::kind::PLAYER, 1, 2, 3];
        assert_eq!(l.relay_to(2, &player), [1, 3, 4]);
        assert_eq!(l.relay_to(1, &player), [2, 3, 4]);
        assert!(l.relay_to(2, &[2, 0, 0]).is_empty());
        assert_eq!(l.relay_to(2, &[crate::state::kind::DOORS, 1]), [1, 3, 4]);
        assert_eq!(from_client(2, &stamp(2, &player)), Some(&player[..]));
        for forged in [stamp(1, &player), stamp(0, &player), stamp(9, &player), vec![2], vec![]] {
            assert_eq!(from_client(2, &forged), None, "{forged:?}");
        }
        assert_eq!(from_host(3, &stamp(0, &[2, 5])), Some((0, &[2u8, 5][..])));
        assert_eq!(from_host(3, &stamp(1, &player)), Some((1, &player[..])));
        for wrong in [stamp(3, &player), stamp(6, &player), stamp(200, &player), stamp(1, &[2, 5]), vec![0], vec![]] {
            assert_eq!(from_host(3, &wrong), None, "{wrong:?}");
        }
        let r = roster(&l.seats(), l.primary());
        assert_eq!(read_roster(&r), Some((l.seats(), Some(1))));
        assert_eq!(read_roster(&roster(&[Seat::default()], None)), Some((vec![Seat::default()], None)));
        let mut twice = r.clone();
        twice.extend([1, 0, 0]);
        let mut far = r.clone();
        far[2] = 7;
        for bad in [r[..r.len() - 1].to_vec(), twice, far, vec![crate::state::kind::LOBBY, 8], vec![]] {
            assert!(read_roster(&bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn what_has_an_address_goes_to_that_one_alone_and_only_between_those_who_know_how() {
        let mut l = Lobby::default();
        let seats: Vec<Seat> = (1..=4).map(|n| l.take(n).unwrap().0).collect();
        let player = [kind::PLAYER, 1, 2, 3];
        let to = |id: Id| address(id, &player);
        assert!(l.relay_to(2, &to(3)).is_empty() && l.for_host(2, &to(HOST_ID)).is_none());
        assert_eq!((l.world_to(), l.all_able()), (vec![1], [true, false, false, false, false, false]));
        l.hello(seats[1]);
        assert!(l.relay_to(2, &to(3)).is_empty(), "the third doesn't know how");
        assert!(l.for_host(3, &to(HOST_ID)).is_none() && l.relay_to(3, &to(2)).is_empty());
        l.hello(seats[2]);
        assert_eq!((l.relay_to(2, &to(3)), l.relay_to(3, &to(2)), l.world_to()), (vec![3], vec![2], vec![1, 2, 3]));
        assert_eq!((l.for_host(2, &to(HOST_ID)), l.relay_to(2, &to(HOST_ID))), (Some(&player[..]), vec![]));
        assert_eq!((l.for_host(2, &player), l.relay_to(2, &player)), (Some(&player[..]), vec![1, 3, 4]));
        assert!(l.for_host(2, &to(3)).is_none() && l.for_host(2, &kind::HELLO).is_none());
        assert_eq!(l.relay_to(2, &kind::HELLO), [1, 3, 4]);
        assert!(l.for_host(2, &[2, 0]).is_some() && l.for_host(1, &[2, 0]).is_some() && l.for_host(4, &[2, 0]).is_none());
        for bad in [to(2), to(5), to(6), to(255), vec![kind::TO], vec![kind::TO, 3], address(3, &to(1)), address(3, &kind::HELLO), address(3, &[kind::LOBBY, 0]), address(3, &[kind::SECRET, 1])] {
            assert!(l.relay_to(2, &bad).is_empty() && l.for_host(2, &bad).is_none(), "{bad:?}");
        }
        assert!(l.leave(seats[2]) && !l.able(3));
        let (new, _) = l.take(9).unwrap();
        l.hello(seats[2]);
        assert!(new.id == 3 && !l.able(3) && l.relay_to(2, &to(3)).is_empty());
        l.hello(new);
        assert!(l.able(3));

        assert_eq!(from_host(3, &stamp(2, &to(3))), Some((2, &player[..])));
        assert_eq!(from_host(3, &stamp(2, &address(3, &[2, 5]))), Some((2, &[2u8, 5][..])), "any kind");
        for wrong in [stamp(2, &to(1)), stamp(3, &to(3)), stamp(0, &to(3)), stamp(7, &to(3)), stamp(2, &address(3, &to(3))), stamp(2, &[kind::TO, 3])] {
            assert_eq!(from_host(3, &wrong), None, "{wrong:?}");
        }
        assert_eq!(from_client(2, &stamp(4, &to(3))), None, "under another's number");
    }

    #[test]
    fn who_can_be_sent_to_is_known_by_their_hello_and_forgotten_with_their_place() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let seat = |id: Id, serial: u16| Seat { id, serial };
        let mut players = vec![Seat::default(), seat(1, 1), seat(2, 2)];
        let mut k = Known::default();
        let who = |k: &Known, p: &[Seat], s: u64| k.able(1, p, at(s)).map(u8::from);
        assert_eq!(who(&k, &players, 0), [0, 1, 0, 0, 0, 0]);
        k.hello(2, &players, at(0));
        k.hello(5, &players, at(0));
        assert_eq!(who(&k, &players, 1), [0, 1, 1, 0, 0, 0]);
        k.hello(HOST_ID, &players, at(1));
        assert_eq!(who(&k, &players, 11), [1, 1, 1, 0, 0, 0], "five in a row were lost");
        assert_eq!(who(&k, &players, 13), [1, 1, 0, 0, 0, 0], "the host's holds as long as the line");
        k.hello(2, &players, at(20));
        players[2].serial = 7;
        assert_eq!(who(&k, &players, 20), [1, 1, 0, 0, 0, 0], "someone else has that place");
        players.pop();
        assert_eq!(who(&k, &players, 20), [1, 1, 0, 0, 0, 0]);
        let (none, both) = ([false; MOST_PLAYERS], [true, true, true, false, false, false]);
        let p = vec![kind::PLAYER, 5];
        for id in 0..8 {
            assert_eq!(posted(For::One(id), p.clone(), true, &none), None);
            assert_eq!(posted(For::One(id), p.clone(), false, &both), (id < 3).then(|| vec![kind::TO, id, kind::PLAYER, 5]));
        }
        let world = |first, can| posted(For::World, vec![2, 5], first, can).is_some();
        assert_eq!((world(false, &none), world(true, &none), world(false, &both)), (false, true, true));
        let s = Status { connected: true, me: 1, players: vec![Seat::default(), seat(1, 1), seat(2, 2)], able: both, ..Status::default() };
        assert_eq!([0, 1, 2, 3, 200].map(|id| s.pairs(id)), [true, false, true, false, false]);
        assert!(!Status { able: [false, true, true, false, false, false], ..s.clone() }.pairs(2) && !Status { connected: false, ..s }.pairs(2));
    }

    #[test]
    fn who_is_told_something_apart_does_not_take_what_is_said_to_all() {
        let (mut a, base) = (Apart::default(), Instant::now());
        let at = |ms: u64| base + Duration::from_millis(ms);
        for tag in [kind::PLAYER, kind::MOVES] {
            let p = [tag, 9];
            let mut a = Apart::default();
            assert!(a.takes(2, false, &p, at(0)), "nothing apart yet: nobody is missing meanwhile");
            assert!(a.takes(2, true, &p, at(100)) && !a.takes(2, false, &p, at(100)) && !a.takes(2, false, &p, at(1000)));
            assert!(a.takes(3, false, &p, at(200)), "another one, who tells nobody apart");
            assert!(a.takes(2, false, &p, at(1100)), "and nobody goes missing if that stops");
        }
        assert!(a.takes(2, true, &[kind::CHAT, 1], at(0)) && a.takes(2, false, &[kind::CHAT, 1], at(0)), "all else is taken as it comes");
        assert!(a.takes(200, true, &[kind::PLAYER, 1], at(0)));
        assert!(has_address(&stamp(2, &address(1, &[1, 1]))) && !has_address(&stamp(2, &[1, 1])) && !has_address(&[2]));
    }

    #[test]
    fn codes_survive_spaces_and_case_and_reject_mistakes() {
        let id = SecretKey::generate().public();
        let text = code(id, &[7; 8]);
        assert_eq!(parse_code(&format!(" {}\n", text.to_lowercase())).unwrap(), (id, [7; 8]));
        assert!(parse_code(&text[1..]).is_err());
        assert!(parse_code("").is_err());
    }

    /// A line with a game that sends in every frame of 16 ms: whether what is sent now arrives, with `loss` of it lost.
    /// What is late still arrives, so 250 ms each way changes nothing here. Made-up time, the same on every PC.
    struct Line { seed: u32, loss: f64 }

    impl Line {
        fn arrives(&mut self, dark: bool) -> bool {
            self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            !dark && f64::from(self.seed >> 8) / f64::from(1u32 << 24) >= self.loss
        }
    }

    /// Half a second of nothing every 8 s.
    fn dark(ms: u64) -> bool { (3000..3500).contains(&(ms % 8000)) }

    #[test]
    fn a_line_that_comes_and_goes_keeps_its_place_and_one_that_ends_is_let_go_in_its_time() {
        // Ten minutes with a tenth lost and the dark half seconds, then the relay ends: when each end gives up on the
        // other. Till then the status still says connected, with the last ping.
        let ended = 600_000;
        for (direct, after) in [(false, SILENT_RELAY), (true, SILENT_DIRECT)] {
            let (mut line, mut q, mut came, mut gone) = (Line { seed: 9, loss: 0.10 }, Quiet::default(), 0u64, None);
            for ms in (16..ended + 60_000).step_by(16) {
                if ms < ended && line.arrives(dark(ms)) { came += 1 }
                if ms % 1000 < 16 && gone.is_none() && q.gone(came, direct) { gone = Some(ms) }
            }
            let gone = gone.expect("a line that ended is given up on");
            assert!(gone > ended + u64::from(after - 1) * 1000 && gone <= ended + u64::from(after + 1) * 1000, "direct {direct}: {gone}");
        }
        // The relay ends and the line comes back before the time is over, through another relay and then straight: the
        // place is kept.
        let (mut line, mut q, mut came) = (Line { seed: 3, loss: 0.10 }, Quiet::default(), 0u64);
        for ms in (16..200_000).step_by(16) {
            let direct = ms >= 116_000;
            if !(100_000..115_000).contains(&ms) && line.arrives(dark(ms)) { came += 1 }
            assert!(ms % 1000 >= 16 || !q.gone(came, direct), "{ms}");
        }
    }

    #[test]
    fn hellos_on_a_line_that_comes_and_goes_keep_who_can_be_sent_to_until_it_ends() {
        let t = Instant::now();
        let players = [Seat::default(), Seat { id: 1, serial: 1 }, Seat { id: 2, serial: 2 }];
        // The other friend's come through the host: two lines that each lose a tenth, and the dark half seconds. Now and
        // then all hellos of 12 s are lost and that friend can't be told anything apart for a moment, till the next one.
        let dark = |ms: u64| (3000..3500).contains(&(ms % 8300));
        let ended = 600_000;
        for seed in 0..20 {
            let (mut line, mut k, mut out, mut longest, mut forgotten) = (Line { seed, loss: 0.19 }, Known::default(), 0, 0, None);
            let mut away = 0;
            for ms in (0..ended + 30_000).step_by(100) {
                let at = t + Duration::from_millis(ms);
                if ms < ended && ms % 2000 == 0 && line.arrives(dark(ms)) { k.hello(HOST_ID, &players, at) }
                if ms < ended && ms % 2000 == 1000 && line.arrives(dark(ms)) { k.hello(2, &players, at) }
                let able = k.able(1, &players, at);
                if ms >= 12_000 { assert!(able[0], "seed {seed}, {ms}: the host's lasts as long as the line") }
                if (12_000..ended).contains(&ms) {
                    out = if able[2] { 0 } else { out + 100 };
                    (longest, away) = (longest.max(out), away + u64::from(!able[2]) * 100);
                }
                if ms >= ended && !able[2] && forgotten.is_none() { forgotten = Some(ms) }
            }
            assert!(longest <= 10_000 && away * 100 <= ended, "seed {seed}: {longest} ms at most, {away} ms in all");
            assert!(forgotten.is_some_and(|ms| ms <= ended + HELLO_LASTS.as_millis() as u64), "seed {seed}: {forgotten:?}");
        }
        // With the next line all starts again, and the host is known at its first hello.
        let mut k = Known::default();
        let at = t + Duration::from_secs(700);
        assert_eq!(k.able(1, &players, at).map(u8::from), [0, 1, 0, 0, 0, 0]);
        k.hello(HOST_ID, &players, at);
        assert_eq!(k.able(1, &players, at).map(u8::from), [1, 1, 0, 0, 0, 0]);
    }

    #[test]
    fn a_burst_after_a_gap_is_taken_as_it_comes_and_nothing_stays_shut() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let (mut a, p) = (Apart::default(), [kind::PLAYER, 1]);
        for ms in (0..1000).step_by(50) {
            assert!(a.takes(2, true, &p, at(ms)) && !a.takes(2, false, &p, at(ms)));
        }
        // Half a second of nothing, then all that waited comes at once, both kinds mixed.
        for n in 0..20 {
            assert_eq!(a.takes(2, n % 2 == 0, &p, at(1500)), n % 2 == 0);
        }
        // If nothing comes told apart any more after that, what is said to all is taken a second after the last, not later.
        assert!(!a.takes(2, false, &p, at(2499)) && a.takes(2, false, &p, at(2500)));
        // And the next line starts with nothing shut.
        assert!(Apart::default().takes(2, false, &p, at(2500)));
    }

    #[test]
    fn whose_relay_ended_gets_back_in_whoever_notices_first_even_in_a_full_game() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut l = Lobby::default();
        let seats: Vec<Seat> = (1..=5).map(|n| l.take_at(n, t).unwrap().0).collect();
        seats.iter().for_each(|s| l.hello(*s));
        // The first friend's game finds out first and is back before the host knows: all six places are taken, but the
        // old one is theirs, and it is handed back to be shut.
        let (back, old) = l.take_at(1, at(21)).expect("not full");
        assert_eq!((back.id, old, l.primary()), (1, Some(seats[0]), Some(1)));
        assert!(!l.able(1) && l.world_to().contains(&1), "a hello under the new number first, and the first friend has the world anyway");
        // When the host finds out about the old line, nothing of the new one goes.
        assert!(!l.lose(seats[0], at(25)) && l.holds(back) && l.primary() == Some(1));
        l.hello(back);
        assert!(l.able(1));
        // The other way round: the host finds out first, and they are back within the minute, first friend again.
        assert!(l.lose(back, at(100)) && l.primary() == Some(2));
        let (again, old) = l.take_at(1, at(130)).expect("their place");
        assert_eq!((again.id, old, l.primary()), (1, None, Some(1)));
        assert!(l.seats().len() == MOST_PLAYERS && seats[1..].iter().all(|s| l.holds(*s)));
    }

    #[test]
    fn the_log_says_every_five_seconds_what_went_over_the_line() {
        let mut w = Went { looks: 0, least: u32::MAX, most: 0, was: [0; 5] };
        let lines: Vec<_> = (1..=10u64).filter_map(|s| w.look(200 + s as u32, [s * 100, s * 2, s * 10_240, s * 60, s * 5120])).collect();
        assert_eq!(lines, [
            "line: ping 201 to 205 ms, out 500 packets, 10 lost (2.0%), 10 KB a second, in 300 packets, 5 KB a second",
            "line: ping 206 to 210 ms, out 500 packets, 10 lost (2.0%), 10 KB a second, in 300 packets, 5 KB a second",
        ]);
        // Another path counts from the beginning.
        let new = (1..=5u64).filter_map(|s| w.look(40, [s * 10, 0, 0, s, 0])).last().unwrap();
        assert!(new.contains("out 50 packets, 0 lost (0.0%)") && new.contains("in 5 packets"), "{new}");
    }

    /// Shows a bug: the host presses Kick on a friend in the menu just as that friend's game joined again (a broken line,
    /// or Join pressed once more). The menu still holds the old place; `throw_out` knows nothing of it any more, so the
    /// order is dropped without a word (`host_kept` goes on with `continue`): the friend stays in, the code isn't
    /// changed, and the host's "Kicked ..." never comes. Fix: remember for a while which token each place that was handed
    /// back belonged to, and put out the token's place of now.
    #[test]
    #[ignore = "shows a bug: a kick of who just joined again is lost"]
    fn a_kick_of_who_just_joined_again_still_puts_them_out() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut l = Lobby::default();
        let shown = l.take_at(1, t).unwrap().0;
        l.hello(shown);
        let (now_in, old) = l.take_at(1, at(5)).unwrap();
        assert_eq!(old, Some(shown));
        assert!(l.throw_out(shown), "the place the host saw in the menu");
        assert!(!l.holds(now_in) && !l.knows(1, at(6)), "and the one they have now goes too, with no way back");
    }

    /// Shows a bug: a friend joins, or joins again under the same number, and their first hello, passed on by the host,
    /// overtakes the roster that names them (both go as datagrams, 300 ms each way, in any order). The hello is matched
    /// against the old roster and counts for nothing, so for up to two seconds (`HELLO_EACH`) nothing addressed goes to
    /// them: their phone, trips and whatever else is said to one alone. Fix: keep the time of a hello that names no place
    /// of now, and count it for the place that the next roster gives that number, if it came within the last second.
    #[test]
    #[ignore = "shows a bug: a hello that overtakes the roster is lost until the next one"]
    fn a_hello_that_overtakes_the_roster_counts_once_the_roster_comes() {
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let seat = |id: Id, serial: u16| Seat { id, serial };
        let before = vec![Seat::default(), seat(1, 1), seat(2, 2)];
        let after = vec![Seat::default(), seat(1, 1), seat(2, 5), seat(3, 6)];
        let mut k = Known::default();
        k.hello(HOST_ID, &before, ms(0));
        k.hello(2, &before, ms(100));
        k.hello(3, &before, ms(100));
        assert_eq!(k.able(1, &after, ms(400)).map(u8::from), [1, 1, 1, 1, 0, 0], "both said hello just before the roster came");
    }

    async fn local() -> Endpoint {
        Endpoint::builder(presets::Minimal).alpns(vec![ALPN.to_vec()]).transport_config(patience()).bind().await.unwrap()
    }

    async fn released() -> Endpoint {
        Endpoint::builder(presets::Minimal).alpns(vec![ALPN.to_vec()]).bind().await.unwrap()
    }

    struct Freezer { say: mpsc::UnboundedSender<Duration>, out: mpsc::Sender<Vec<u8>>, state: Shared }

    impl Freezer {
        fn start(to: EndpointAddr, old: bool) -> Freezer {
            let (say, mut told) = mpsc::unbounded_channel::<Duration>();
            let (p, out, inbox, state) = pipe();
            std::thread::spawn(move || {
                let _inbox = inbox;
                let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
                rt.block_on(async {
                    let ep = if old { released().await } else { local().await };
                    tokio::spawn(join(ep, to, [3; 8], p));
                    while let Some(time) = told.recv().await { std::thread::sleep(time) }
                });
            });
            Freezer { say, out, state }
        }
        fn freeze(&self, seconds: u64) { self.say.send(Duration::from_secs(seconds)).unwrap() }
        async fn seat(&self) -> Seat {
            until(|| {
                let s = self.state.status.lock().unwrap();
                s.players.iter().copied().find(|p| s.connected && p.id == s.me && p.id != HOST_ID)
            }).await
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_short_freeze_keeps_the_place_and_one_gone_without_a_word_is_out_in_twelve_seconds() {
        let h = local().await;
        let to = loopback(&h);
        let (p, _h_out, h_in, h_state) = pipe();
        tokio::spawn(host(h, [3; 8], p));
        let first = Freezer::start(to.clone(), false);
        let one = first.seat().await;
        let second = Freezer::start(to.clone(), true);
        let two = second.seat().await;
        let (p, _out, _in, third) = pipe();
        tokio::spawn(join(local().await, to.clone(), [3; 8], p));
        until(|| (third.status.lock().unwrap().me == 3).then_some(())).await;
        let seats = || h_state.status.lock().unwrap().players.clone();
        until(|| (seats().len() == 4).then_some(())).await;
        assert_eq!((one.id, two.id, h_state.status.lock().unwrap().primary), (1, 2, Some(1)));

        first.freeze(3);
        second.freeze(3);
        for _ in 0..60 {
            sleep(Duration::from_millis(100)).await;
            assert!(seats().contains(&one) && seats().contains(&two));
        }
        until_heard(&first.out, &h_in, b"back").await;
        assert!((seats().contains(&one), first.seat().await == one, second.seat().await == two) == (true, true, true));

        first.freeze(40);
        second.freeze(40);
        let began = std::time::Instant::now();
        until(|| (!seats().contains(&one) && !seats().contains(&two)).then_some(())).await;
        let took = began.elapsed();
        assert!(took > Duration::from_secs(8) && took < Duration::from_secs(13), "{took:?}");
        until(|| (third.status.lock().unwrap().primary == Some(3)).then_some(())).await;
        assert!(third.status.lock().unwrap().connected);
        let (p, _o, _i, new) = pipe();
        tokio::spawn(join(local().await, to, [3; 8], p));
        until(|| (new.status.lock().unwrap().me == 1).then_some(())).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_old_code_lets_back_in_whose_line_broke_and_never_who_was_thrown_out() {
        let h = local().await;
        let to = loopback(&h);
        let (mut p, _h_out, _h_in, h_state) = pipe();
        let (tell, orders) = mpsc::unbounded_channel();
        p.orders = orders;
        tokio::spawn(host(h, [3; 8], p));
        let first = Freezer::start(to.clone(), false);
        let one = first.seat().await;
        let second = Freezer::start(to.clone(), false);
        let two = second.seat().await;
        let kicked = async |token: u64| {
            let mut p = pipe().0;
            p.token = token;
            timeout(Duration::from_secs(15), join(local().await, to.clone(), [3; 8], p)).await.unwrap().unwrap_err().to_string()
        };
        let (mut p, _out, _in, third) = pipe();
        p.token = 33;
        tokio::spawn(join(local().await, to.clone(), [3; 8], p));
        until(|| (third.status.lock().unwrap().me == 3).then_some(())).await;
        let seats = || h_state.status.lock().unwrap().players.clone();
        let three = until(|| seats().into_iter().find(|s| s.id == 3)).await;

        first.freeze(14);
        second.freeze(14);
        sleep(Duration::from_secs(1)).await;
        tell.send(Order::Kick(three)).unwrap();
        until(|| (!seats().contains(&three)).then_some(())).await;
        assert!(kicked(33).await.contains("code is wrong"), "the one thrown out, with the old code");
        assert!(kicked(44).await.contains("code is wrong"), "a new game, with the old code");
        until(|| (seats().len() == 1).then_some(())).await;
        tell.send(Order::Kick(two)).unwrap();

        let back = until(|| seats().into_iter().find(|s| s.id != HOST_ID)).await;
        until(|| { let s = first.state.status.lock().unwrap(); (s.connected && s.moved == h_state.status.lock().unwrap().code).then_some(()) }).await;
        assert!(back.serial != one.serial && h_state.status.lock().unwrap().primary == Some(back.id));
        sleep(Duration::from_secs(4)).await;
        assert_eq!(seats(), [Seat::default(), back], "the second stays out");
        assert!(kicked(33).await.contains("code is wrong"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_new_code_shuts_out_who_is_away_and_keeps_who_is_in() {
        let h = local().await;
        let to = loopback(&h);
        let (mut p, _h_out, _h_in, h_state) = pipe();
        let (tell, orders) = mpsc::unbounded_channel();
        p.orders = orders;
        tokio::spawn(host(h, [3; 8], p));
        let (away, short) = (Freezer::start(to.clone(), false), Freezer::start(to.clone(), false));
        let (gone, stays) = (away.seat().await, short.seat().await);
        let (p, _out, _in, third) = pipe();
        tokio::spawn(join(local().await, to.clone(), [3; 8], p));
        until(|| (third.status.lock().unwrap().me == 3).then_some(())).await;
        let seats = || h_state.status.lock().unwrap().players.clone();
        until(|| (seats().len() == 4).then_some(())).await;
        away.freeze(14);
        until(|| (!seats().contains(&gone)).then_some(())).await;
        short.freeze(13);
        sleep(Duration::from_secs(1)).await;
        assert!(seats().contains(&stays));
        tell.send(Order::NewCode).unwrap();
        until(|| (third.status.lock().unwrap().moved.is_some() && third.status.lock().unwrap().moved == h_state.status.lock().unwrap().code).then_some(())).await;
        assert!(third.status.lock().unwrap().connected && seats().contains(&stays));
        until(|| (!seats().contains(&stays)).then_some(())).await;
        until(|| (seats().len() == 3).then_some(())).await;
        until(|| { let s = short.state.status.lock().unwrap(); (s.connected && s.moved == h_state.status.lock().unwrap().code).then_some(()) }).await;
        assert!(!away.state.status.lock().unwrap().connected && third.status.lock().unwrap().connected);
        sleep(Duration::from_secs(3)).await;
        assert_eq!(seats().len(), 3);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_released_game_at_either_end_stays_in_and_leaving_is_known_at_once() {
        let one = async |h: Endpoint, f: Endpoint| {
            let to = loopback(&h);
            let (p, h_out, h_in, h_state) = pipe();
            tokio::spawn(host(h, [3; 8], p));
            let (p, f_out, f_in, f_state) = pipe();
            let halt = Arc::new(Notify::new());
            let stop = halt.clone();
            tokio::spawn(async move { stay(f.clone(), &stop, join(f, to, [3; 8], p)).await });
            until_heard(&f_out, &h_in, b"hello").await;
            let seats = || h_state.status.lock().unwrap().players.clone();
            let was = seats();
            sleep(Duration::from_secs(15)).await;
            assert!(was.len() == 2 && seats() == was && f_state.status.lock().unwrap().connected);
            until_heard(&h_out, &f_in, b"still here").await;
            halt.notify_one();
            let began = std::time::Instant::now();
            until(|| (seats().len() == 1).then_some(())).await;
            assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
        };
        tokio::join!(one(local().await, released().await), one(released().await, local().await), one(local().await, local().await));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn signs_of_life_keep_a_silent_line() {
        let one = async |a: Endpoint, b: Endpoint| {
            let to = loopback(&a);
            let door = tokio::spawn(async move { (a.accept().await.unwrap().await.unwrap(), a) });
            let there = b.connect(to, ALPN).await.unwrap();
            let (here, _a) = door.await.unwrap();
            sleep(Duration::from_secs(u64::from(SILENT_RELAY) + 3)).await;
            assert!(there.close_reason().is_none() && here.close_reason().is_none());
        };
        tokio::join!(one(local().await, local().await), one(local().await, released().await), one(released().await, local().await));
    }

    type Inbox = std_mpsc::Receiver<Came>;

    fn pipe() -> (Pipe, mpsc::Sender<Vec<u8>>, Inbox, Shared) { pipe_for(false, None) }

    fn pipe_for(_hosting: bool, folder: Option<PathBuf>) -> (Pipe, mpsc::Sender<Vec<u8>>, Inbox, Shared) {
        let shared = Shared::new(Arc::new(|_| {}));
        let (out, outbox) = mpsc::channel(4);
        let (tell, orders) = mpsc::unbounded_channel();
        std::mem::forget(tell);
        let (inlet, inbox) = std_mpsc::sync_channel(512);
        let token = std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), 1);
        (Pipe { orders, outbox, postbox: mpsc::channel(4).1, inlet, shared: shared.clone(), desk: Arc::new(Desk::new(folder)), token }, out, inbox, shared)
    }

    async fn until_heard(out: &mpsc::Sender<Vec<u8>>, inbox: &Inbox, what: &[u8]) {
        for _ in 0..200 {
            let _ = out.try_send(what.to_vec());
            sleep(Duration::from_millis(50)).await;
            if inbox.try_iter().any(|p| p.1 == what) { return }
        }
        panic!("{what:?} never arrived");
    }

    fn loopback(endpoint: &Endpoint) -> EndpointAddr {
        let port = endpoint.bound_sockets().into_iter().find(|a| a.is_ipv4()).unwrap().port();
        EndpointAddr::new(endpoint.id()).with_ip_addr(([127, 0, 0, 1], port).into())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_right_code_gets_in_the_wrong_one_does_not_and_rejoining_works() {
        let h = local().await;
        let to = loopback(&h);
        let (p, h_out, h_in, h_state) = pipe();
        tokio::spawn(host(h, [3; 8], p));
        let wrong = timeout(Duration::from_secs(15), join(local().await, to.clone(), [4; 8], pipe().0)).await.unwrap();
        assert!(wrong.unwrap_err().to_string().contains("code is wrong"));
        assert!(!h_state.status.lock().unwrap().connected);
        for round in [b"one", b"two"] {
            let (p, f_out, f_in, _) = pipe();
            let friend = tokio::spawn(join(local().await, to.clone(), [3; 8], p));
            until_heard(&f_out, &h_in, round).await;
            until_heard(&h_out, &f_in, round).await;
            #[cfg(windows)]
            {
                let outfit = crate::outfits::test_packet();
                until_heard(&f_out, &h_in, &outfit).await;
                until_heard(&h_out, &f_in, &outfit).await;
            }
            friend.abort();
            until(|| (!h_state.status.lock().unwrap().connected).then_some(())).await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn six_play_together_and_a_seventh_is_turned_away() {
        use crate::state::kind;
        let h = local().await;
        let to = loopback(&h);
        let (p, h_out, h_in, h_state) = pipe();
        tokio::spawn(host(h, [3; 8], p));
        let mut players = Vec::new();
        for n in 1..=5u8 {
            let (p, out, inbox, state) = pipe();
            let task = tokio::spawn(join(local().await, to.clone(), [3; 8], p));
            until(|| { let s = state.status.lock().unwrap(); (s.connected && s.me == n).then_some(()) }).await;
            players.push((out, inbox, state, task));
        }
        until(|| (h_state.status.lock().unwrap().players.len() == 6).then_some(())).await;
        until(|| players.iter().all(|p| p.2.status.lock().unwrap().players.len() == 6).then_some(())).await;
        assert!(players.iter().all(|p| p.2.status.lock().unwrap().primary == Some(1)));
        let known = |s: &Shared| s.status.lock().unwrap().ways.map(|w| w.is_some_and(|w| (0.0..500.0).contains(&w)));
        until(|| (known(&h_state) == [false, true, true, true, true, true]).then_some(())).await;
        until(|| players.iter().all(|p| known(&p.2) == [true; MOST_PLAYERS]).then_some(())).await;
        let full = timeout(Duration::from_secs(15), join(local().await, to.clone(), [3; 8], pipe().0)).await.unwrap();
        assert!(full.unwrap_err().to_string().contains("full"));
        assert_eq!(h_state.status.lock().unwrap().players.len(), 6);

        let walk = [kind::PLAYER, 33, 33];
        for _ in 0..40 {
            let _ = players[2].0.try_send(walk.to_vec());
            sleep(Duration::from_millis(50)).await;
        }
        let heard = |inbox: &Inbox| inbox.try_iter().filter(|p| p.1 == walk).map(|p| p.0).collect::<Vec<_>>();
        let host_heard = heard(&h_in);
        assert!(!host_heard.is_empty() && host_heard.iter().all(|&f| f == 3), "{host_heard:?}");
        for (i, p) in players.iter().enumerate() {
            let got = heard(&p.1);
            if i == 2 { assert!(got.is_empty(), "never back to the sender") } else { assert!(!got.is_empty() && got.iter().all(|&f| f == 3), "player {}: {got:?}", i + 1) }
        }
        let cars = [2u8, 7, 7];
        for _ in 0..20 {
            let _ = players[2].0.try_send(cars.to_vec());
            sleep(Duration::from_millis(20)).await;
        }
        assert!(h_in.try_iter().any(|p| (p.0, &p.1[..]) == (3, &cars[..])));
        assert!(players.iter().all(|p| p.1.try_iter().all(|p| p.1 != cars)));
        until_heard(&players[0].0, &h_in, &cars).await;
        until_heard(&h_out, &players[0].1, &cars).await;
        assert!(players[1].1.try_iter().all(|p| p.1 != cars));
        until_heard(&h_out, &players[4].1, &walk).await;

        let gone = players.remove(1);
        gone.3.abort();
        until(|| (h_state.status.lock().unwrap().players.len() == 5).then_some(())).await;
        until(|| players.iter().all(|p| p.2.status.lock().unwrap().players.iter().all(|s| s.id != 2)).then_some(())).await;
        let (p, _, _, state) = pipe();
        let _again = tokio::spawn(join(local().await, to.clone(), [3; 8], p));
        until(|| { let s = state.status.lock().unwrap(); (s.connected && s.me == 2).then_some(()) }).await;
        players.remove(0).3.abort();
        until(|| (h_state.status.lock().unwrap().primary == Some(3)).then_some(())).await;
        until(|| (state.status.lock().unwrap().primary == Some(3)).then_some(())).await;
        assert!(h_state.status.lock().unwrap().refused == 0);
    }

    struct Game { link: Link, task: tokio::task::JoinHandle<Result<()>>, lost: Arc<Lost>, tell: mpsc::UnboundedSender<Order> }

    impl Game {
        async fn start(to: Option<EndpointAddr>, ep: Endpoint, token: u64) -> Game {
            let shared = Shared::new(Arc::new(|_| {}));
            let (out, outbox) = mpsc::channel(MOST_OUT);
            let (posts, postbox) = mpsc::channel(MOST_OUT);
            let (inlet, inbox) = std_mpsc::sync_channel(MOST_CAME);
            let (tell, orders) = mpsc::unbounded_channel();
            let desk = Arc::new(Desk::new(None));
            let pipe = Pipe { orders, outbox, postbox, inlet, shared: shared.clone(), desk: desk.clone(), token };
            let lost = shared.lost.clone();
            let task = match to {
                None => tokio::spawn(host(ep, [3; 8], pipe)),
                Some(to) => tokio::spawn(join(ep, to, [3; 8], pipe)),
            };
            Game { link: Link { orders: tell.clone(), desk, shared, out, posts, inbox, stop: Arc::new(Notify::new()) }, task, lost, tell }
        }
        fn got(&self) -> Vec<(Id, Vec<u8>)> { std::iter::from_fn(|| self.link.receive_from()).collect() }
        fn able(&self) -> [u8; MOST_PLAYERS] { self.link.status().able.map(u8::from) }
        async fn is(&self, id: Id) { until(|| { let s = self.link.status(); (s.connected && s.me == id).then_some(()) }).await }
    }

    async fn often(mut say: impl FnMut()) {
        for _ in 0..10 {
            say();
            sleep(Duration::from_millis(30)).await;
        }
        sleep(Duration::from_millis(400)).await;
    }
    fn only(got: &[(Id, Vec<u8>)], from: Id, what: &[u8]) -> bool { !got.is_empty() && got.iter().all(|(f, p)| *f == from && p == what) }

    #[tokio::test(flavor = "multi_thread")]
    async fn each_friend_gets_the_hosts_story_and_the_next_one_takes_over_what_is_sent_by_hand() {
        use crate::joinsave::Step;
        use crate::saves::{self, tests::{Temp, save}};
        let packed = save("SARC0015", &"the host's story ".repeat(9000)).pack().unwrap();
        let h = local().await;
        let to = loopback(&h);
        let (p, _out, _in, _) = pipe_for(true, None);
        let host_desk = p.desk.clone();
        tokio::spawn(host(h, [3; 8], p));
        let mut all = Vec::new();
        for token in [71, 72] {
            let folder = Temp::new();
            let (mut p, out, inbox, state) = pipe_for(false, Some(folder.0.clone()));
            p.token = token;
            p.desk.set_join_save(true);
            let desk = p.desk.clone();
            let task = tokio::spawn(join(local().await, to.clone(), [3; 8], p));
            until(|| state.status.lock().unwrap().connected.then_some(())).await;
            all.push((folder, desk, task, out, inbox));
        }
        // Only ready once both are in already.
        host_desk.share(Some(packed.clone()), "Sam");
        for (folder, desk, ..) in &all {
            until(|| desk.loading().filter(|l| l.step == Step::Ready)).await;
            assert_eq!(saves::known(&folder.0).planned, Some(crate::joinsave::hash(&packed)));
        }
        host_desk.give(packed.clone(), "by hand".into());
        until(|| all[0].1.offer()).await;
        assert!(all[1].1.offer().is_none(), "one at a time");
        all[0].2.abort();
        until(|| host_desk.doing().is_none().then_some(())).await;
        // The next one has the desk within a moment.
        until(|| {
            if host_desk.doing().is_none() { host_desk.give(packed.clone(), "again".into()) }
            all[1].1.offer().filter(|o| o == "again")
        }).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn any_two_of_three_speak_alone_and_the_hosts_world_goes_to_all() {
        let ep = local().await;
        let to = loopback(&ep);
        let h = Game::start(None, ep, 1).await;
        let one = Game::start(Some(to.clone()), local().await, 2).await;
        one.is(1).await;
        let two = Game::start(Some(to.clone()), local().await, 3).await;
        two.is(2).await;
        let all = [&h, &one, &two];
        until(|| all.iter().all(|g| g.able() == [1, 1, 1, 0, 0, 0]).then_some(())).await;
        assert!((0..3u8).all(|a| (0..3u8).all(|b| all[usize::from(a)].link.status().pairs(b) == (a != b))));
        all.iter().for_each(|g| assert!(g.got().is_empty(), "the game never sees the hellos"));

        for (n, sort) in [kind::PLAYER, kind::MOVES, kind::CHAT, kind::DOORS, 2, 44].into_iter().enumerate() {
            for (from, whom) in [(0, 1), (0, 2), (1, 0), (2, 0), (1, 2), (2, 1)] {
                let what = [sort, n as u8, from, whom];
                often(|| all[usize::from(from)].link.send_to(whom, what.to_vec())).await;
                for (i, g) in all.iter().enumerate() {
                    let got = g.got();
                    assert!(if i == usize::from(whom) { only(&got, from, &what) } else { got.is_empty() }, "{sort} from {from} to {whom}: {i} has {got:?}");
                }
            }
        }
        often(|| [2, 3, 5, 6, 255].into_iter().for_each(|id| two.link.send_to(id, vec![1, 1]))).await;
        assert!(all.iter().all(|g| g.got().is_empty()));

        often(|| h.link.send_world(vec![2, 9])).await;
        assert!(only(&one.got(), 0, &[2, 9]) && only(&two.got(), 0, &[2, 9]) && h.got().is_empty());
        for (sort, passed) in [(2, false), (5, false), (kind::PLAYER, true)] {
            often(|| two.link.send(vec![sort, 8])).await;
            assert!(only(&h.got(), 2, &[sort, 8]) && one.got().is_empty() != passed, "{sort}");
        }
        often(|| two.link.send_world(vec![2, 7])).await;
        assert!(only(&h.got(), 2, &[2, 7]) && one.got().is_empty() && two.got().is_empty());
        often(|| h.link.send(vec![2, 6])).await;
        assert!(only(&one.got(), 0, &[2, 6]) && two.got().is_empty());
        assert_eq!(h.link.status().refused, 0);

        let was = h.link.status().players[2];
        two.task.abort();
        until(|| (h.able() == [1, 1, 0, 0, 0, 0] && one.able() == [1, 1, 0, 0, 0, 0]).then_some(())).await;
        assert!(!one.link.status().pairs(2));
        let again = Game::start(Some(to), local().await, 4).await;
        until(|| (again.able() == [1, 1, 1, 0, 0, 0] && one.able() == [1, 1, 1, 0, 0, 0]).then_some(())).await;
        assert!(h.link.status().players[2] != was);
        often(|| one.link.send_to(2, vec![1, 77])).await;
        assert!(only(&again.got(), 1, &[1, 77]) && h.got().is_empty());
        h.tell.send(Order::Kick(h.link.status().players[2])).unwrap();
        until(|| (h.able() == [1, 1, 0, 0, 0, 0] && one.able() == [1, 1, 0, 0, 0, 0]).then_some(())).await;
        often(|| { again.link.send_to(1, vec![1, 5]); again.link.send(vec![1, 5]) }).await;
        assert!(h.got().is_empty() && one.got().is_empty() && !again.link.status().pairs(1));
        assert_eq!([&h, &one, &again].map(|g| [&g.lost.big, &g.lost.out, &g.lost.came].map(|n| n.load(Relaxed))), [[0; 3]; 3]);
    }

    async fn old_guest(to: EndpointAddr, token: u64) -> (Endpoint, Connection, Id) {
        let ep = local().await;
        let conn = ep.connect(to, ALPN).await.unwrap();
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        send.write_all(&[&VERSION.to_le_bytes()[..], &[3; 8], &token.to_le_bytes()].concat()).await.unwrap();
        send.finish().unwrap();
        let mut answer = [0; 2];
        recv.read_exact(&mut answer).await.unwrap();
        assert_eq!(answer[0], OK);
        (ep, conn, answer[1])
    }
    async fn heard_by(conn: &Connection) -> Vec<Vec<u8>> {
        let mut all = Vec::new();
        while let Ok(Ok(d)) = timeout(Duration::from_millis(400), conn.read_datagram()).await {
            if !matches!(d.get(1), Some(&(kind::LOBBY | kind::SECRET))) { all.push(d.to_vec()) }
            if all.len() > 500 { break }
        }
        all
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_old_friend_among_new_ones_has_all_they_had_and_nothing_they_dont_know() {
        let ep = local().await;
        let to = loopback(&ep);
        let h = Game::start(None, ep, 1).await;
        let one = Game::start(Some(to.clone()), local().await, 2).await;
        one.is(1).await;
        let (_ep, old, id) = old_guest(to.clone(), 3).await;
        assert_eq!(id, 2);
        let three = Game::start(Some(to), local().await, 4).await;
        three.is(3).await;
        until(|| [&h, &one, &three].iter().all(|g| g.able() == [1, 1, 0, 1, 0, 0]).then_some(())).await;
        assert!([&h, &one, &three].iter().all(|g| !g.link.status().pairs(2)));
        for _ in 0..10 {
            [&h, &one, &three].iter().for_each(|g| g.link.send_to(2, vec![1, 11]));
            h.link.send_world(vec![2, 12]);
            one.link.send_to(3, vec![1, 13]);
            one.link.send(vec![1, 14]);
            h.link.send(vec![1, 15]);
            for p in [vec![1, 16], vec![2, 17], address(1, &[1, 18]), address(HOST_ID, &[1, 19])] {
                old.send_datagram(stamp(2, &p).into()).unwrap();
            }
            old.send_datagram(stamp(1, &[1, 20]).into()).unwrap();
            sleep(Duration::from_millis(30)).await;
        }
        let got = heard_by(&old).await;
        let sorts: std::collections::BTreeSet<Vec<u8>> = got.into_iter().collect();
        let hello = |from: u8| stamp(from, &kind::HELLO);
        let fine = [stamp(1, &[1, 14]), stamp(0, &[1, 15])];
        assert!(fine.iter().all(|f| sorts.contains(f)) && sorts.iter().all(|s| fine.contains(s) || [hello(0), hello(1), hello(3)].contains(s)), "{sorts:?}");
        for (g, from_host) in [(&h, false), (&one, true), (&three, true)] {
            let got = g.got();
            assert!(got.contains(&(2, vec![1, 16])), "{got:?}");
            assert!(!got.iter().any(|(f, p)| [17, 18, 19, 20].contains(&p[1]) || *f == 2 && p[1] != 16), "{got:?}");
            assert_eq!(got.contains(&(0, vec![2, 12])), from_host);
        }
        until(|| (h.link.status().refused > 0).then_some(())).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn with_an_old_host_new_friends_play_as_before() {
        let ep = local().await;
        let to = loopback(&ep);
        type Lines = Arc<Mutex<Vec<Connection>>>;
        let (lines, came): (Lines, Arc<Mutex<Vec<Vec<u8>>>>) = Default::default();
        let (l, c) = (lines.clone(), came.clone());
        tokio::spawn(async move {
            while let Some(incoming) = ep.accept().await {
                let conn = incoming.await.unwrap();
                let (mut send, mut recv) = conn.accept_bi().await.unwrap();
                recv.read_exact(&mut [0; 18]).await.unwrap();
                let id = { let mut l = l.lock().unwrap(); l.push(conn.clone()); l.len() as Id };
                send.write_all(&[OK, id]).await.unwrap();
                send.finish().unwrap();
                let (l, c) = (l.clone(), c.clone());
                tokio::spawn(async move {
                    while let Ok(d) = conn.read_datagram().await {
                        let Some(p) = from_client(id, &d) else { continue };
                        c.lock().unwrap().push(d.to_vec());
                        if matches!(p[0], 1 | 3 | 6 | 52) {
                            l.lock().unwrap().iter().enumerate().filter(|(i, _)| *i + 1 != usize::from(id)).for_each(|(_, o)| { let _ = o.send_datagram(d.clone()); });
                        }
                    }
                });
            }
        });
        let one = Game::start(Some(to.clone()), local().await, 2).await;
        one.is(1).await;
        let two = Game::start(Some(to), local().await, 3).await;
        two.is(2).await;
        let seats = [0, 1, 2].map(|id| Seat { id, serial: u16::from(id) });
        for _ in 0..50 {
            for c in lines.lock().unwrap().iter() { let _ = c.send_datagram(stamp(HOST_ID, &roster(&seats, Some(1))).into()); }
            [&one, &two].iter().for_each(|g| { g.link.send_to(0, vec![1, 21]); g.link.send_to(1, vec![1, 22]); g.link.send_to(2, vec![1, 23]) });
            two.link.send(vec![2, 24]);
            two.link.send_world(vec![2, 25]);
            one.link.send(vec![2, 26]);
            two.link.send(vec![1, 27]);
            sleep(Duration::from_millis(100)).await;
        }
        assert_eq!((one.able()[0], two.able()[0]), (0, 0));
        assert!((0..6).all(|id| !one.link.status().pairs(id) && !two.link.status().pairs(id)));
        assert!(only(&one.got(), 2, &[1, 27]) && two.got().is_empty());
        let came: std::collections::BTreeSet<Vec<u8>> = came.lock().unwrap().iter().cloned().collect();
        let want = [vec![1, 2, 26], stamp(1, &kind::HELLO), stamp(2, &kind::HELLO), vec![2, 1, 27]];
        assert_eq!(came, want.into_iter().collect());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn six_all_speak_to_each_other_at_full_speed_and_the_largest_packets_fit() {
        let ep = local().await;
        let to = loopback(&ep);
        let mut all = vec![Game::start(None, ep, 1).await];
        for id in 1..=5u8 {
            let g = Game::start(Some(to.clone()), local().await, 10 + u64::from(id)).await;
            g.is(id).await;
            all.push(g);
        }
        until(|| all.iter().all(|g| g.able() == [1; 6]).then_some(())).await;
        const LARGEST: usize = 970;
        const EACH: usize = 10;
        let (mut came, mut from) = ([[0usize; 6]; 6], [[0usize; 6]; 6]);
        for frame in 0..125u32 {
            for (a, g) in all.iter().enumerate() {
                for b in (0..6u8).filter(|b| usize::from(*b) != a) {
                    for n in 0..EACH {
                        let mut p = vec![if n % 2 == 0 { kind::PLAYER } else { 14 }, a as u8, b];
                        p.resize(if n == 0 && frame % 10 == 0 { LARGEST } else { 90 }, 7);
                        from[a][usize::from(b)] += 1;
                        g.link.send_to(b, p);
                    }
                }
            }
            (0..4).for_each(|_| all[0].link.send_world(vec![2; 900]));
            sleep(Duration::from_millis(40)).await;
            for (b, g) in all.iter().enumerate() {
                for (a, p) in g.got() {
                    if p[0] == 2 { assert!(a == 0 && b != 0); continue }
                    assert_eq!((a, b as u8), (p[1], p[2]), "to the wrong one, or under the wrong name");
                    came[usize::from(a)][b] += 1;
                }
            }
        }
        sleep(Duration::from_secs(1)).await;
        for (b, g) in all.iter().enumerate() {
            g.got().iter().filter(|p| p.1[0] != 2).for_each(|(a, _)| came[usize::from(*a)][b] += 1);
        }
        let lost: Vec<_> = all.iter().map(|g| [&g.lost.big, &g.lost.out, &g.lost.came].map(|n| n.load(Relaxed))).collect();
        println!("sent {from:?}\ncame {came:?}\nlost (big, out, unread) {lost:?}");
        assert!(lost.iter().all(|l| *l == [0; 3]), "{lost:?}");
        for a in 0..6 {
            for b in (0..6).filter(|b| *b != a) {
                assert!(came[a][b] * 100 >= from[a][b] * 97, "from {a} to {b}: {} of {}", came[a][b], from[a][b]);
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_new_code_keeps_who_is_in_and_a_kicked_one_out() {
        let dir = crate::saves::tests::Temp::new();
        let file = dir.0.join("host-identity.bin");
        let h = local().await;
        let (to, key) = (loopback(&h), h.secret_key().clone());
        keep(&file, &key, &[3; 8]).unwrap();
        let (mut p, _h_out, _h_in, h_state) = pipe();
        let (tell, orders) = mpsc::unbounded_channel();
        p.orders = orders;
        tokio::spawn(host_kept(h, [3; 8], Some((file.clone(), key)), p));
        let mut players = Vec::new();
        for n in 1..=3u8 {
            let (p, out, _inbox, state) = pipe();
            let task = tokio::spawn(join(local().await, to.clone(), [3; 8], p));
            until(|| { let s = state.status.lock().unwrap(); (s.connected && s.me == n).then_some(()) }).await;
            players.push((out, state, task));
        }
        let now = |file: &Path| identity(file).unwrap().1;
        let seat = |n: u8| h_state.status.lock().unwrap().players.iter().copied().find(|s| s.id == n);
        until(|| seat(3)).await;

        tell.send(Order::NewCode).unwrap();
        until(|| (now(&file) != [3; 8]).then_some(())).await;
        let second = now(&file);
        until(|| (h_state.status.lock().unwrap().code == Some(code(to.id, &second))).then_some(())).await;
        until(|| players.iter().all(|p| p.1.status.lock().unwrap().moved == Some(code(to.id, &second))).then_some(())).await;
        assert!(players.iter().all(|p| p.1.status.lock().unwrap().connected));
        let old = timeout(Duration::from_secs(15), join(local().await, to.clone(), [3; 8], pipe().0)).await.unwrap();
        assert!(old.unwrap_err().to_string().contains("code is wrong"));

        let gone = seat(2).unwrap();
        tell.send(Order::Kick(gone)).unwrap();
        let (_, state, task) = players.remove(1);
        assert!(timeout(Duration::from_secs(15), task).await.unwrap().unwrap().unwrap_err().to_string().contains("removed you"));
        until(|| (now(&file) != second).then_some(())).await;
        let third = now(&file);
        assert!(state.status.lock().unwrap().moved == Some(code(to.id, &second)), "never told the newest one");
        assert!(timeout(Duration::from_secs(15), join(local().await, to.clone(), second, pipe().0)).await.unwrap().is_err());
        until(|| players.iter().all(|p| { let s = p.1.status.lock().unwrap(); s.connected && s.moved == Some(code(to.id, &third)) && s.players.iter().all(|s| s.id != 2) }).then_some(())).await;

        let (p, _o, _i, state) = pipe();
        let _new = tokio::spawn(join(local().await, to.clone(), third, p));
        until(|| { let s = state.status.lock().unwrap(); (s.connected && s.me == 2).then_some(()) }).await;
        tell.send(Order::Kick(gone)).unwrap();
        tell.send(Order::Kick(Seat::default())).unwrap();
        sleep(Duration::from_millis(1500)).await;
        assert!(state.status.lock().unwrap().connected && now(&file) == third && players.iter().all(|p| p.1.status.lock().unwrap().connected));
    }

    #[track_caller]
    fn until<T>(mut what: impl FnMut() -> Option<T>) -> impl Future<Output = T> {
        let line = std::panic::Location::caller().line();
        async move {
            for _ in 0..2000 {
                if let Some(t) = what() { return t }
                sleep(Duration::from_millis(25)).await;
            }
            panic!("line {line}: it never happened");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_save_goes_over_only_after_the_friends_yes_and_beside_the_log() {
        use crate::saves::{self, tests::{Temp, put, save}};
        let (theirs, f_mod, h_mod) = (Temp::new(), Temp::new(), Temp::new());
        put(&theirs.0, 1, &save("SARC0015", "the friend's own"));
        let big = save("SARC0015", &"the host's story ".repeat(20_000));
        let packed = big.pack().unwrap();

        let h = local().await;
        let to = loopback(&h);
        let (p, _h_out, _h_in, _) = pipe_for(true, Some(h_mod.0.clone()));
        let host_desk = p.desk.clone();
        tokio::spawn(host(h, [3; 8], p));
        let (p, _f_out, _f_in, f_state) = pipe_for(false, Some(f_mod.0.clone()));
        let desk = p.desk.clone();
        let friend = tokio::spawn(join(local().await, to.clone(), [3; 8], p));
        until(|| f_state.status.lock().unwrap().connected.then_some(())).await;

        host_desk.give(packed.clone(), "one".into());
        until(|| desk.offer().filter(|o| o == "one")).await;
        host_desk.cancel();
        until(|| desk.news().filter(|n| n.contains("took back the offer"))).await;
        assert!(desk.offer().is_none() && host_desk.doing().is_none());
        host_desk.give(packed.clone(), "two".into());
        until(|| desk.offer().filter(|o| o == "two")).await;
        desk.answer(false);
        until(|| host_desk.news().filter(|n| n.contains("didn't take"))).await;
        let mut bad = packed.clone();
        bad[5000] ^= 1;
        host_desk.give(bad, "three".into());
        until(|| desk.offer().filter(|o| o == "three")).await;
        desk.answer(true);
        until(|| desk.news().filter(|n| n.contains("damaged"))).await;
        until(|| host_desk.news().filter(|n| n.contains("couldn't keep"))).await;
        assert!(!saves::planned(&f_mod.0));

        host_desk.give(packed.clone(), "SARC0015".into());
        until(|| desk.offer()).await;
        sleep(Duration::from_millis(300)).await;
        assert!(!saves::planned(&f_mod.0) && host_desk.doing().is_some());
        desk.answer(true);
        until(|| host_desk.news().filter(|n| n.contains("has your save"))).await;
        until(|| desk.news().filter(|n| n.contains("Got the save"))).await;
        assert!(saves::planned(&f_mod.0) && !saves::planned(&h_mod.0));
        saves::at_start(&f_mod.0, Ok(theirs.0.clone()), &|| false);
        assert_eq!(saves::newest(&theirs.0).unwrap().0, big);

        desk.give(packed.clone(), "mine".into());
        sleep(Duration::from_millis(300)).await;
        assert!(host_desk.offer().is_none());
        desk.cancel();
        host_desk.give(packed, "last".into());
        until(|| desk.offer().filter(|o| o == "last")).await;
        friend.abort();
        until(|| host_desk.news().filter(|n| n.contains("connection ended") || n.contains("didn't go over"))).await;
        assert!(host_desk.doing().is_none() && desk.offer().is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_hosts_save_comes_as_the_friend_joins_goes_on_where_it_stopped_and_only_once() {
        use crate::joinsave::{self, Assembly, PIECE, Step};
        use crate::saves::{self, tests::{Temp, put, save}};
        let (theirs, f_mod, h_mod) = (Temp::new(), Temp::new(), Temp::new());
        put(&theirs.0, 1, &save("SARC0015", "the friend's own"));
        let own = saves::newest(&theirs.0).unwrap().0;
        let story = save("SARC0015", &"the host's story ".repeat(20_000));
        let packed = story.pack().unwrap();
        let hash = joinsave::hash(&packed);

        let h = local().await;
        let to = loopback(&h);
        let (p, _h_out, _h_in, _) = pipe_for(true, Some(h_mod.0.clone()));
        let host_desk = p.desk.clone();
        host_desk.share(Some(packed.clone()), "Sam");
        tokio::spawn(host(h, [3; 8], p));
        let friend = |on: bool| {
            let (mut p, _, _, state) = pipe_for(false, Some(f_mod.0.clone()));
            p.token = 77;
            p.desk.set_join_save(on);
            (p, state)
        };

        let (p, state) = friend(false);
        let desk = p.desk.clone();
        let f = tokio::spawn(join(local().await, to.clone(), [3; 8], p));
        until(|| state.status.lock().unwrap().connected.then_some(())).await;
        sleep(Duration::from_millis(500)).await;
        assert!(desk.loading().is_none() && !saves::planned(&f_mod.0));
        f.abort();

        let (p, state) = friend(true);
        let desk = p.desk.clone();
        let mut half = Assembly::new(hash, packed.len()).unwrap();
        for n in (0..packed.len().div_ceil(PIECE)).step_by(2) {
            half.put(n, &packed[n * PIECE..packed.len().min((n + 1) * PIECE)]).unwrap();
        }
        let before = half.got();
        desk.keep(half);
        let f = tokio::spawn(join(local().await, to.clone(), [3; 8], p));
        until(|| state.status.lock().unwrap().connected.then_some(())).await;
        let first = until(|| desk.loading()).await;
        assert!(first.host == "Sam" && first.got >= before && first.size == packed.len());
        until(|| desk.loading().filter(|l| l.step == Step::Ready)).await;
        until(|| host_desk.news().filter(|n| n.contains("has your story save"))).await;
        assert_eq!(saves::known(&f_mod.0).planned, Some(hash));
        assert!(saves::newest(&theirs.0).unwrap().0 == own, "nothing changes before the next start");
        f.abort();

        let (p, state) = friend(true);
        let desk = p.desk.clone();
        let f = tokio::spawn(join(local().await, to.clone(), [3; 8], p));
        until(|| state.status.lock().unwrap().connected.then_some(())).await;
        until(|| desk.loading().filter(|l| l.step == Step::Ready && l.got == l.size)).await;
        assert!(desk.news().is_some_and(|n| n.contains("waits for you")));
        f.abort();

        saves::at_start(&f_mod.0, Ok(theirs.0.clone()), &|| false);
        assert_eq!(saves::newest(&theirs.0).unwrap().0, story);
        assert_eq!(saves::rejoin(&f_mod.0).as_deref(), Some("Sam"));
        let (p, state) = friend(true);
        let desk = p.desk.clone();
        let f = tokio::spawn(join(local().await, to.clone(), [3; 8], p));
        until(|| state.status.lock().unwrap().connected.then_some(())).await;
        until(|| desk.news().filter(|n| n.contains("already"))).await;
        assert!(desk.loading().is_none() && !saves::planned(&f_mod.0));
        f.abort();
    }
}
