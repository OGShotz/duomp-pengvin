use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::{sync::Notify, time::{sleep, timeout}};

use crate::joinsave::{self, Assembly, Choice, Hash, Loading, PIECE, Step};
use crate::link::Log;
use crate::saves;

const MAGIC: &[u8; 8] = b"VOSEND1\n";
const JOIN: &[u8; 8] = b"VOJOIN1\n";
const NO: u8 = 0;
const YES: u8 = 1;
const KEPT: u8 = 2;
const SKIP: u8 = 3;
const WANT: u8 = 4;
const TRIES: usize = 3;
const SLOW: Duration = Duration::from_secs(30);
const MOST_LABEL: usize = 64;

// What each side is told as a save goes over, kept on this PC: shown under the menu's list, so each fits there.
const HAS_STORY: &str = "Your friend has your story save. They restart and join by themselves";
const HAS_SAVE: &str = "Your friend has your save. They restart, load it and join again";
const GOT_SAVE: &str = "Got the save. Restart, load the newest story save, then rejoin";
const ENDED: &str = "The connection ended before the save went over. Nothing changed";
fn waits(host: &str) -> String {
    format!("{host}'s story waits for you: Alt+F4, then start again")
}
fn got_story(host: &str) -> String {
    format!("Got {host}'s story. Alt+F4, then start again to play it")
}

#[derive(Default)]
struct State {
    parcel: Option<(Vec<u8>, String)>,
    cancelled: bool,
    offer: Option<String>,
    answer: Option<bool>,
    doing: Option<String>,
    news: Vec<String>,
    share: Option<Arc<(Vec<u8>, Hash, String)>>,
    assembly: Option<Assembly>,
    loading: Option<Loading>,
}

#[derive(Default)]
pub struct Desk {
    state: Mutex<State>,
    bell: Notify,
    shared: Notify,
    folder: Option<PathBuf>,
    join_save: AtomicBool,
}

impl Desk {
    pub fn new(folder: Option<PathBuf>) -> Desk {
        Desk { folder, ..Desk::default() }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn give(&self, packed: Vec<u8>, label: String) {
        let mut s = self.lock();
        (s.parcel, s.cancelled) = (Some((packed, label)), false);
        s.doing = Some("waiting for your friend's yes".into());
        drop(s);
        self.bell.notify_one();
    }

    pub fn share(&self, packed: Option<Vec<u8>>, host: &str) {
        self.lock().share = packed.map(|p| {
            let hash = joinsave::hash(&p);
            Arc::new((p, hash, host.to_string()))
        });
        self.shared.notify_waiters();
    }

    pub fn cancel(&self) {
        let mut s = self.lock();
        (s.parcel, s.cancelled, s.doing) = (None, true, None);
        drop(s);
        self.bell.notify_one();
    }

    pub fn answer(&self, yes: bool) {
        let mut s = self.lock();
        if s.offer.take().is_some() {
            s.answer = Some(yes);
        }
        drop(s);
        self.bell.notify_one();
    }

    pub fn offer(&self) -> Option<String> {
        self.lock().offer.clone()
    }
    pub fn doing(&self) -> Option<String> {
        self.lock().doing.clone()
    }
    pub fn tell(&self, text: impl Into<String>) {
        self.lock().news.push(text.into());
    }
    pub fn news(&self) -> Option<String> {
        let all = std::mem::take(&mut self.lock().news);
        all.into_iter().next_back()
    }

    async fn wait<T>(&self, ready: impl FnMut(&mut State) -> Option<T>) -> T {
        self.wait_on(&self.bell, ready).await
    }

    async fn wait_on<T>(&self, bell: &Notify, mut ready: impl FnMut(&mut State) -> Option<T>) -> T {
        loop {
            let found = ready(&mut self.lock());
            match found {
                Some(t) => return t,
                // Several may wait for the same, and one that is just about to would miss it.
                None => drop(timeout(Duration::from_secs(1), bell.notified()).await),
            }
        }
    }

    pub fn set_join_save(&self, on: bool) {
        self.join_save.store(on, Relaxed);
    }

    pub fn loading(&self) -> Option<Loading> {
        self.lock().loading.clone()
    }

    pub async fn serve(self: Arc<Self>, conn: Connection, hosting: bool, log: Log) {
        let _end = End(&self);
        self.offers(&conn, hosting, &log).await;
    }

    async fn offers(&self, conn: &Connection, hosting: bool, log: &Log) {
        loop {
            let done = if hosting { self.send_one(conn).await } else { self.take_one(conn).await };
            let text = match done {
                Ok(text) => text,
                Err(_) if conn.close_reason().is_some() => std::future::pending().await,
                Err(e) => Some(format!("The save didn't go over: {e:#}")),
            };
            let mut s = self.lock();
            (s.offer, s.answer) = (None, None);
            if s.parcel.is_none() {
                s.doing = None;
            }
            if let Some(text) = text {
                log(&format!("save: {text}"));
                s.news.push(text);
            }
        }
    }

    /// The host's story, for one who just joined.
    pub async fn share_on_join(&self, conn: &Connection, log: &Log) {
        for _ in 0..TRIES {
            let share = self.wait_on(&self.shared, |s| s.share.clone()).await;
            let (text, done) = match self.send_join(conn, &share).await {
                Ok(text) => (text, true),
                Err(_) if conn.close_reason().is_some() => return,
                Err(e) => (Some(format!("Your save didn't go over to your friend: {e:#}")), false),
            };
            if let Some(text) = text {
                log(&format!("save: {text}"));
                self.tell(text);
            }
            if done {
                return;
            }
        }
    }

    async fn send_join(&self, conn: &Connection, share: &(Vec<u8>, Hash, String)) -> Result<Option<String>> {
        let (packed, hash, host) = share;
        let (mut to, mut from) = conn.open_bi().await?;
        let name = host.as_bytes();
        let name = &name[..name.len().min(MOST_LABEL)];
        let mut head = JOIN.to_vec();
        head.extend(hash);
        head.extend((packed.len() as u32).to_le_bytes());
        head.push(name.len() as u8);
        head.extend(name);
        to.write_all(&head).await?;
        let mut said = [0];
        timeout(SLOW, from.read_exact(&mut said)).await.context("no answer")??;
        match said[0] {
            SKIP => {
                let _ = to.finish();
                return Ok(None);
            }
            WANT => {}
            _ => bail!("a strange answer"),
        }
        let mut bits = vec![0; packed.len().div_ceil(PIECE).div_ceil(8)];
        timeout(SLOW, from.read_exact(&mut bits)).await.context("no answer")??;
        let wanted = joinsave::wanted(packed.len(), &bits)?;
        for n in wanted {
            let piece = &packed[n * PIECE..packed.len().min((n + 1) * PIECE)];
            let frame = [&(n as u32).to_le_bytes()[..], piece].concat();
            timeout(SLOW, to.write_all(&frame)).await.context("too slow")??;
            sleep(Duration::from_millis(4)).await;
        }
        to.finish()?;
        timeout(SLOW * 2, from.read_exact(&mut said)).await.context("no answer")??;
        ensure!(said[0] == KEPT, "your friend's game couldn't keep it");
        Ok(Some(HAS_STORY.into()))
    }

    async fn send_one(&self, conn: &Connection) -> Result<Option<String>> {
        let (packed, label) = self.wait(|s| s.parcel.take()).await;
        tokio::select! {
            done = self.send(conn, &packed, &label) => done.map(Some),
            () = self.wait(|s| std::mem::take(&mut s.cancelled).then_some(())) => Ok(None),
        }
    }

    async fn send(&self, conn: &Connection, packed: &[u8], label: &str) -> Result<String> {
        let (mut to, mut from) = conn.open_bi().await?;
        let label = &label.as_bytes()[..label.len().min(MOST_LABEL)];
        let mut head = MAGIC.to_vec();
        head.extend((packed.len() as u32).to_le_bytes());
        head.push(label.len() as u8);
        head.extend(label);
        to.write_all(&head).await?;
        let mut said = [0];
        from.read_exact(&mut said).await?;
        if said[0] != YES {
            return Ok("Your friend didn't take the save".into());
        }
        let mut sent = 0;
        for part in packed.chunks(16 << 10) {
            timeout(SLOW, to.write_all(part)).await.context("too slow")??;
            sent += part.len();
            self.lock().doing = Some(format!("{} %", sent * 100 / packed.len()));
        }
        to.finish()?;
        timeout(SLOW * 2, from.read_exact(&mut said)).await.context("no answer")??;
        ensure!(said[0] == KEPT, "your friend's game couldn't keep it");
        Ok(HAS_SAVE.into())
    }

    async fn take_one(&self, conn: &Connection) -> Result<Option<String>> {
        let (mut to, mut from) = conn.accept_bi().await?;
        let mut magic = [0; 8];
        timeout(SLOW, from.read_exact(&mut magic)).await.context("too slow")??;
        if magic == *JOIN {
            let done = self.take_join(&mut to, &mut from).await;
            if let (Err(e), Some(l)) = (&done, self.lock().loading.as_mut()) {
                l.step = Step::Failed(format!("{e:#}"));
            }
            return done;
        }
        ensure!(magic == *MAGIC, "not a save this version knows");
        let (size, label) = timeout(SLOW, read_head(&mut from)).await.context("too slow")??;
        {
            let mut s = self.lock();
            (s.offer, s.answer) = (Some(label.clone()), None);
            s.news.push("Your friend offers you their save. Press F6 to take it or not".into());
        }
        let mut early = [0];
        let yes = tokio::select! {
            yes = self.wait(|s| s.answer.take()) => yes,
            _ = from.read(&mut early) => {
                ensure!(conn.close_reason().is_none(), "the connection ended");
                return Ok(Some("Your friend took the offer of their save back".into()));
            }
        };
        to.write_all(&[if yes { YES } else { NO }]).await?;
        if !yes {
            to.finish()?;
            return Ok(Some("You didn't take the save".into()));
        }
        let kept = self.receive(&mut from, size).await;
        let _ = to.write_all(&[if kept.is_ok() { KEPT } else { NO }]).await;
        let _ = to.finish();
        kept.map(Some)
    }

    async fn receive(&self, from: &mut RecvStream, size: usize) -> Result<String> {
        let mut packed = vec![0; size];
        let mut got = 0;
        while got < size {
            got += timeout(SLOW, from.read(&mut packed[got..])).await.context("too slow")??.context("it ended early")?;
            self.lock().doing = Some(format!("{} %", got * 100 / size));
        }
        let folder = self.folder.clone().context("nowhere to keep it")?;
        tokio::task::spawn_blocking(move || saves::plan_friends(&folder, &packed)).await??;
        Ok(GOT_SAVE.into())
    }

    async fn take_join(&self, to: &mut SendStream, from: &mut RecvStream) -> Result<Option<String>> {
        let (hash, size, host) = timeout(SLOW, read_join_head(from)).await.context("too slow")??;
        let folder = self.folder.clone().context("nowhere to keep it")?;
        let known = {
            let folder = folder.clone();
            tokio::task::spawn_blocking(move || saves::known(&folder)).await?
        };
        // Someone who has just asked for their own saves back doesn't want this one.
        let back = { let folder = folder.clone(); tokio::task::spawn_blocking(move || saves::going_back(&folder)).await? };
        let choice = joinsave::choose(self.join_save.load(Relaxed) && !back, &known, &hash);
        if choice != Choice::Get {
            to.write_all(&[SKIP]).await?;
            let _ = to.finish();
            return Ok(match choice {
                Choice::Have => Some(format!("You play in {host}'s story already")),
                Choice::Waiting => {
                    self.lock().loading = Some(Loading { host: host.clone(), got: size, size, step: Step::Ready });
                    Some(waits(&host))
                }
                _ => None,
            });
        }
        let kept = self.lock().assembly.take().filter(|a| a.hash == hash && a.size() == size);
        let mut asm = match kept {
            Some(a) => a,
            None => Assembly::new(hash, size)?,
        };
        self.lock().loading = Some(Loading { host: host.clone(), got: asm.got(), size, step: Step::Getting });
        if let Err(e) = self.fill(&mut asm, to, from).await {
            self.lock().assembly = Some(asm);
            return Err(e);
        }
        self.step(Step::Checking);
        let planned = match asm.finish() {
            Ok(packed) => {
                let host = host.clone();
                tokio::task::spawn_blocking(move || saves::plan_host(&folder, &packed, &host)).await?
            }
            Err(e) => Err(e),
        };
        let _ = to.write_all(&[if planned.is_ok() { KEPT } else { NO }]).await;
        let _ = to.finish();
        planned?;
        self.step(Step::Ready);
        Ok(Some(got_story(&host)))
    }

    async fn fill(&self, asm: &mut Assembly, to: &mut SendStream, from: &mut RecvStream) -> Result<()> {
        to.write_all(&[WANT]).await?;
        to.write_all(&asm.bits()).await?;
        while !asm.done() {
            let mut n = [0; 4];
            timeout(SLOW, from.read_exact(&mut n)).await.context("too slow")??;
            let n = u32::from_le_bytes(n) as usize;
            let mut piece = vec![0; asm.len_of(n).context("a piece of the save doesn't fit")?];
            timeout(SLOW, from.read_exact(&mut piece)).await.context("too slow")??;
            asm.put(n, &piece)?;
            if let Some(l) = self.lock().loading.as_mut() {
                l.got = asm.got();
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn keep(&self, asm: Assembly) {
        self.lock().assembly = Some(asm);
    }

    fn step(&self, step: Step) {
        if let Some(l) = self.lock().loading.as_mut() {
            l.step = step;
        }
    }
}

struct End<'a>(&'a Desk);
impl Drop for End<'_> {
    fn drop(&mut self) {
        let mut s = self.0.lock();
        if s.doing.take().is_some() || s.offer.is_some() {
            s.news.push(ENDED.into());
        }
        if let Some(l) = s.loading.as_mut().filter(|l| matches!(l.step, Step::Getting | Step::Checking)) {
            l.step = Step::Failed("the connection dropped. It goes on where it stopped once you're back".into());
        }
        (s.parcel, s.offer, s.answer, s.cancelled) = (None, None, None, false);
    }
}

async fn read_head(from: &mut RecvStream) -> Result<(usize, String)> {
    let mut head = [0; 5];
    from.read_exact(&mut head).await?;
    let size = u32::from_le_bytes(head[..4].try_into()?) as usize;
    ensure!((64..=saves::MOST).contains(&size), "the save has a strange size");
    let mut label = vec![0; usize::from(head[4])];
    ensure!(label.len() <= MOST_LABEL, "the save has a strange name");
    from.read_exact(&mut label).await?;
    let label = String::from_utf8_lossy(&label).chars().filter(|c| c.is_ascii_graphic() || *c == ' ').collect();
    Ok((size, label))
}

async fn read_join_head(from: &mut RecvStream) -> Result<(Hash, usize, String)> {
    let mut hash = [0; 32];
    from.read_exact(&mut hash).await?;
    let (size, host) = read_head(from).await?;
    let host = if host.trim().is_empty() { "your friend".to_string() } else { host.trim().to_string() };
    Ok((hash, size, host))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of what goes over for a save, only the heads come in through `read_head`, which needs a live stream. What the
    /// other game says of the pieces it has, and each piece it sends, are read with these, as `send_join` and `fill` do.
    #[test]
    fn nothing_sent_ends_the_game() {
        let size = PIECE * 3 + 100;
        let mut asm = Assembly::new([0; 32], size).unwrap();
        let valid = [asm.bits(), [&3u32.to_le_bytes()[..], &[7; 100]].concat(), [&0u32.to_le_bytes()[..], &[1; 200]].concat()];
        crate::state::shaken(&valid, |b| {
            if let Ok(wanted) = joinsave::wanted(size, b) {
                assert!(wanted.iter().all(|n| *n < 4));
            }
            if let Some((n, piece)) = b.split_first_chunk::<4>() {
                let n = u32::from_le_bytes(*n) as usize;
                assert_eq!(asm.put(n, piece).is_ok(), asm.len_of(n) == Some(piece.len()));
            }
        });
        assert!(asm.got() <= size && asm.size() == size);
    }

    #[test]
    fn what_each_side_is_told_fits_the_menu() {
        // The longest name a player can have.
        let host = "Christopher_Johnson1";
        assert_eq!(crate::state::clean_name(host), host);
        let told = [HAS_STORY.into(), HAS_SAVE.into(), GOT_SAVE.into(), ENDED.into(), waits(host), got_story(host)];
        for text in told {
            assert!(crate::menu::tests::fits_under_the_list(&text, 0.28), "{text}");
        }
    }
}
