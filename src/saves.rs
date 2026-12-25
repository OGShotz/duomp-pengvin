use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail, ensure};

const TITLE: &str = "7952987A";
const MAGIC: &[u8; 8] = b"VOSAVE1\n";
pub const MOST: usize = 8 << 20;
const MOST_BLOBS: usize = 8;

const JOB: &str = "saves-job.bin";
const GO_BACK: &[u8] = b"put my own saves back";
const RESULT: &str = "saves-result.txt";
const MARK: &str = "duomp-friends-story.txt";
const OWN: &str = "saves-backup-duomp-own-";
const FRIENDS: &str = "saves-backup-duomp-friends-";
const STORY: &str = "-friends-story.txt";

fn taken(name: &str) -> Option<&str> {
    name.strip_prefix("saves-backup-")?.split_once("-own-").map(|n| n.1)
}

const STAGING: &str = "duomp-saves.new";
const HOST_PLANNED: &str = "host-save-planned.txt";
const HOST_IN: &str = "host-save.txt";
const REJOIN: &str = "rejoin-host.txt";

#[derive(Clone, Debug, PartialEq)]
pub struct Save {
    pub slot: String,
    pub display: String,
    pub blobs: Vec<(String, Vec<u8>)>,
}

fn slot_ok(name: &str) -> bool {
    name.strip_prefix("SARC").is_some_and(|n| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()))
}

fn blob_ok(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b" _-.".contains(&b))
}

fn field(out: &mut Vec<u8>, b: &[u8]) {
    out.extend((b.len() as u32).to_le_bytes());
    out.extend(b);
}

fn take<'a>(rest: &mut &'a [u8], most: usize) -> Option<&'a [u8]> {
    let (len, tail) = rest.split_first_chunk::<4>()?;
    let len = u32::from_le_bytes(*len) as usize;
    let got = tail.get(..len).filter(|_| len <= most)?;
    *rest = &tail[len..];
    Some(got)
}

fn word(rest: &mut &[u8], most: usize) -> Option<String> {
    String::from_utf8(take(rest, most)?.to_vec()).ok()
}

impl Save {
    fn check(&self) -> Result<()> {
        ensure!(slot_ok(&self.slot), "that isn't a story save");
        ensure!(self.display.len() <= 128 && !self.display.chars().any(char::is_control), "the save has a strange title");
        ensure!((1..=MOST_BLOBS).contains(&self.blobs.len()), "the save has the wrong number of parts");
        for (i, (name, data)) in self.blobs.iter().enumerate() {
            ensure!(blob_ok(name) && !self.blobs[..i].iter().any(|b| b.0 == *name), "a part of the save has a strange name");
            ensure!(!data.is_empty(), "a part of the save is empty");
        }
        ensure!(self.blobs.iter().map(|b| b.1.len()).sum::<usize>() <= MOST, "the save is too big");
        Ok(())
    }

    pub fn pack(&self) -> Result<Vec<u8>> {
        self.check()?;
        let mut out = MAGIC.to_vec();
        field(&mut out, self.slot.as_bytes());
        field(&mut out, self.display.as_bytes());
        out.extend((self.blobs.len() as u32).to_le_bytes());
        for (name, data) in &self.blobs {
            field(&mut out, name.as_bytes());
            field(&mut out, data);
        }
        let sum = blake3::hash(&out);
        out.extend(sum.as_bytes());
        ensure!(out.len() <= MOST, "the save is too big");
        Ok(out)
    }

    pub fn unpack(bytes: &[u8]) -> Result<Save> {
        ensure!(bytes.len() <= MOST, "the save is too big");
        let (body, sum) = bytes.split_last_chunk::<32>().context("the save is cut short")?;
        ensure!(blake3::hash(body) == *sum, "the save arrived damaged");
        let read = || {
            let mut rest = body.strip_prefix(MAGIC)?;
            let (slot, display) = (word(&mut rest, 8)?, word(&mut rest, 128)?);
            let (count, tail) = rest.split_first_chunk::<4>()?;
            rest = tail;
            let count = u32::from_le_bytes(*count) as usize;
            if count > MOST_BLOBS {
                return None;
            }
            let mut blobs = Vec::new();
            for _ in 0..count {
                blobs.push((word(&mut rest, 64)?, take(&mut rest, MOST)?.to_vec()));
            }
            rest.is_empty().then_some(Save { slot, display, blobs })
        };
        let save: Save = read().context("that isn't a save this version knows")?;
        save.check()?;
        Ok(save)
    }

    fn manifest(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for s in [&self.slot, &self.display].into_iter().chain(self.blobs.iter().map(|b| &b.0)) {
            field(&mut out, s.as_bytes());
        }
        out
    }

    fn write(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        for (i, (_, data)) in self.blobs.iter().enumerate() {
            flushed(&dir.join(i.to_string()), data)?;
        }
        flushed(&dir.join("blobs"), &(self.blobs.len() as u32).to_le_bytes())?;
        flushed(&dir.join("manifest"), &self.manifest())
    }

    fn read(dir: &Path, slot: &str) -> io::Result<Option<Save>> {
        let part = |name: &str, most: usize| -> io::Result<Option<Vec<u8>>> {
            let path = dir.join(name);
            match fs::symlink_metadata(&path) {
                Ok(m) if m.is_file() && !linked(&m) && m.len() <= most as u64 => fs::read(&path).map(Some),
                Ok(_) => Ok(None),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            }
        };
        let Some(manifest) = part("manifest", 4096)? else { return Ok(None) };
        let mut rest = &manifest[..];
        let mut words = Vec::new();
        while !rest.is_empty() {
            let Some(w) = word(&mut rest, 4096) else { return Ok(None) };
            words.push(w);
        }
        if words.len() < 3 || words[0] != slot {
            return Ok(None);
        }
        let names = words.split_off(2);
        let count = part("blobs", 4)?;
        if names.len() > MOST_BLOBS || count.is_some_and(|c| c != (names.len() as u32).to_le_bytes()) {
            return Ok(None);
        }
        let mut blobs = Vec::new();
        for (i, name) in names.into_iter().enumerate() {
            let Some(data) = part(&i.to_string(), MOST)? else { return Ok(None) };
            blobs.push((name, data));
        }
        let save = Save { slot: words.remove(0), display: words.remove(0), blobs };
        Ok(save.check().is_ok().then_some(save))
    }
}

fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    m.is_symlink()
}

fn plain_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !linked(&m))
}

fn flushed(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut f = File::create(path)?;
    f.write_all(data)?;
    f.sync_all()
}

/// The whole of it or what was there before, also when the power goes in the middle.
pub fn write_whole(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    flushed(Path::new(&new), data).and_then(|()| rename(Path::new(&new), path))
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(e) if tries < 20 && e.kind() == ErrorKind::PermissionDenied => tries += 1,
            done => return done,
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn slot_dir(slot: &str) -> String {
    let hash = slot.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("{slot}~{hash:016x}")
}

fn is_slot_dir(name: &str) -> bool {
    name.rsplit_once('~').is_some_and(|(_, h)| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn version(name: &str) -> Option<u64> {
    let n = name.strip_prefix('v').filter(|n| !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()))?;
    n.parse().ok()
}

fn names(dir: &Path) -> io::Result<Vec<String>> {
    fs::read_dir(dir)?.map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned())).collect()
}

fn versions(slot: &Path) -> io::Result<Vec<u64>> {
    let mut all: Vec<u64> = names(slot)?.iter().filter_map(|n| version(n)).collect();
    all.sort_unstable_by(|a, b| b.cmp(a));
    Ok(all)
}

fn homes(saves: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for user in names(saves)?.iter().map(|n| saves.join(n)).filter(|p| plain_dir(p)) {
        for home in names(&user)?.iter().map(|n| user.join(n)).filter(|p| plain_dir(p)) {
            if names(&home)?.iter().any(|n| is_slot_dir(n) && plain_dir(&home.join(n))) {
                out.push(home);
            }
        }
    }
    Ok(out)
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn keeps_saves_like_vodka(program: &str) -> bool {
    let name = program.to_lowercase();
    name.starts_with("larp") || name.starts_with("vodka")
}

pub fn known_here() -> bool {
    #[cfg(target_os = "linux")]
    return true;
    #[cfg(not(target_os = "linux"))]
    std::env::current_exe().ok().and_then(|p| Some(keeps_saves_like_vodka(p.file_stem()?.to_str()?))).unwrap_or(false)
}

#[cfg(target_os = "linux")]
pub fn title_dir() -> Result<PathBuf> {
    crate::linux::title_dir(TITLE).context("can't find the saves folder")
}

#[cfg(not(target_os = "linux"))]
pub fn title_dir() -> Result<PathBuf> {
    ensure!(known_here(), "sharing saves only works on VODKA and LARP ports so far");
    let env = |k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let beside = || std::env::current_exe().ok()?.parent().map(|d| d.join("data")).filter(|d| d.is_dir());
    let data = env("LARP_DATA_DIR").or_else(beside).or_else(|| env("LOCALAPPDATA").map(|d| d.join("larp").join("data")));
    Ok(data.context("can't find the saves folder")?.join(TITLE))
}

pub fn newest(title: &Path) -> Result<(Save, SystemTime)> {
    let mut last = None;
    for _ in 0..5 {
        match look(title) {
            Ok(found) => return found.context("no story save yet: save your game first"),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(last.unwrap()).context("can't read the saves")
}

fn look(title: &Path) -> io::Result<Option<(Save, SystemTime)>> {
    let mut best: Option<(Save, SystemTime)> = None;
    for home in homes(&title.join("saves"))? {
        for name in names(&home)? {
            let Some(slot) = name.split_once('~').map(|n| n.0).filter(|s| slot_ok(s) && slot_dir(s) == name) else { continue };
            let dir = home.join(&name);
            if !plain_dir(&dir) {
                continue;
            }
            for v in versions(&dir)?.iter().map(|v| dir.join(format!("v{v}"))).filter(|v| plain_dir(v)) {
                if let Some(save) = Save::read(&v, slot)? {
                    let made = fs::metadata(v.join("manifest"))?.modified()?;
                    if best.as_ref().is_none_or(|b| made > b.1) {
                        best = Some((save, made));
                    }
                    break;
                }
            }
        }
    }
    Ok(best)
}

fn put_job(folder: &Path, job: &[u8]) -> Result<()> {
    let new = folder.join("saves-job.new");
    flushed(&new, job).and_then(|()| rename(&new, &folder.join(JOB))).context("can't write the save down")
}

pub fn plan_friends(folder: &Path, packed: &[u8]) -> Result<()> {
    Save::unpack(packed)?;
    let _ = fs::remove_file(folder.join(HOST_PLANNED));
    put_job(folder, packed)
}

pub fn plan_host(folder: &Path, packed: &[u8], host: &str) -> Result<()> {
    Save::unpack(packed)?;
    // Whose it is comes first: without the save itself it means nothing, and a save without it would be asked for again.
    let text = format!("{}\n{host}\n", blake3::hash(packed).to_hex());
    write_whole(&folder.join(HOST_PLANNED), text.as_bytes()).context("can't write the save down")?;
    put_job(folder, packed)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub installed: Option<[u8; 32]>,
    pub planned: Option<[u8; 32]>,
}

fn host_file(path: &Path) -> Option<([u8; 32], String)> {
    let text = fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let hash = blake3::Hash::from_hex(lines.next()?.trim()).ok()?;
    Some((*hash.as_bytes(), lines.next().unwrap_or_default().to_string()))
}

pub fn known(folder: &Path) -> Known {
    Known {
        installed: host_file(&folder.join(HOST_IN)).map(|h| h.0),
        planned: host_file(&folder.join(HOST_PLANNED)).filter(|_| planned(folder)).map(|h| h.0),
    }
}

pub fn rejoin(folder: &Path) -> Option<String> {
    let name = fs::read_to_string(folder.join(REJOIN)).ok()?;
    let _ = fs::remove_file(folder.join(REJOIN));
    Some(name.trim().to_string())
}

pub fn plan_own(folder: &Path) -> Result<()> {
    put_job(folder, GO_BACK)
}

pub fn planned(folder: &Path) -> bool {
    folder.join(JOB).exists()
}

/// Whether the next start is to put the player's own saves back.
pub fn going_back(folder: &Path) -> bool {
    fs::read(folder.join(JOB)).is_ok_and(|job| job == GO_BACK)
}

/// Of which day the saves are that would be put back.
pub fn own_from(title: &Path) -> Option<String> {
    let newest = names(title).ok()?.iter().filter_map(|n| taken(n).map(str::to_owned)).max()?;
    newest.get(..10).map(str::to_owned)
}

pub fn forget_plan(folder: &Path) {
    let _ = fs::remove_file(folder.join(JOB));
    let _ = fs::remove_file(folder.join(HOST_PLANNED));
}

pub fn result(folder: &Path) -> Option<String> {
    let text = fs::read_to_string(folder.join(RESULT)).ok()?;
    let _ = fs::remove_file(folder.join(RESULT));
    Some(text)
}

pub fn friends_in_use(title: &Path) -> bool {
    fs::read_dir(title.join("saves")).is_ok_and(|d| d.flatten().any(|f| f.file_name().to_string_lossy().ends_with(STORY)))
}

pub fn at_start(folder: &Path, title: Result<PathBuf>, started: &dyn Fn() -> bool) {
    let Ok(job) = fs::read(folder.join(JOB)) else { return };
    let back = job == GO_BACK;
    let done = title.and_then(|t| if back { put_back(&t, started) } else { add(&t, &Save::unpack(&job)?, started) });
    let (text, changed) = match done {
        Ok(Some(text)) => (text, true),
        Ok(None) => return tell(folder, "Saves not changed: the game was too quick. Close it fully and start it again"),
        Err(e) => (format!("Saves not changed: {e:#}"), false),
    };
    match host_file(&folder.join(HOST_PLANNED)).filter(|_| !back) {
        Some((_, host)) if changed => {
            let _ = rename(&folder.join(HOST_PLANNED), &folder.join(HOST_IN));
            let _ = fs::write(folder.join(REJOIN), host);
        }
        _ if changed => {
            // One the host sent by hand is theirs as well: joining again, it isn't to be asked for once more.
            let _ = if back { fs::remove_file(folder.join(HOST_IN)) } else { write_whole(&folder.join(HOST_IN), format!("{}\n\n", blake3::hash(&job).to_hex()).as_bytes()) };
            let _ = fs::remove_file(folder.join(REJOIN));
        }
        _ => {}
    }
    forget_plan(folder);
    tell(folder, &text);
}

pub fn tell(folder: &Path, text: &str) {
    let _ = fs::write(folder.join(RESULT), text);
}

fn tree(dir: &Path) -> Result<BTreeMap<PathBuf, bool>> {
    let (mut out, mut todo) = (BTreeMap::new(), vec![PathBuf::new()]);
    while let Some(at) = todo.pop() {
        for e in fs::read_dir(dir.join(&at))? {
            let e = e?;
            let (m, path) = (e.metadata()?, at.join(e.file_name()));
            ensure!(!linked(&m) && (m.is_dir() || m.is_file()), "the saves folder has a link in it");
            if m.is_dir() {
                todo.push(path.clone());
            }
            out.insert(path, m.is_dir());
        }
    }
    Ok(out)
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    let all = tree(from)?;
    fs::create_dir(to)?;
    for (path, is_dir) in &all {
        let (a, b) = (from.join(path), to.join(path));
        if *is_dir {
            fs::create_dir(&b)?;
            continue;
        }
        let mut out = File::create_new(&b)?;
        io::copy(&mut File::open(&a)?, &mut out)?;
        out.set_modified(fs::metadata(&a)?.modified()?)?;
        out.sync_all()?;
    }
    ensure!(tree(from)? == all && tree(to)? == all, "the copy isn't complete");
    for path in all.iter().filter(|p| !p.1).map(|p| p.0) {
        ensure!(fs::read(from.join(path))? == fs::read(to.join(path))?, "the copy isn't the same");
    }
    Ok(())
}

fn stamp(t: SystemTime) -> String {
    let s = t.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
    let z = s / 86400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + u64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}-{:02}{:02}{:02}", s / 3600 % 24, s / 60 % 60, s % 60)
}

fn backup_name(title: &Path) -> Result<PathBuf> {
    let kind = if friends_in_use(title) { FRIENDS } else { OWN };
    let path = title.join(format!("{kind}{}", stamp(SystemTime::now())));
    ensure!(!path.try_exists()?, "a backup was made this very second: try again");
    Ok(path)
}

fn clear(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e).context("can't clear the mod's own work folder"),
        _ => Ok(()),
    }
}

fn add(title: &Path, save: &Save, started: &dyn Fn() -> bool) -> Result<Option<String>> {
    let saves = title.join("saves");
    ensure!(plain_dir(&saves), "no saves folder: play your own story once first");
    let home = match &homes(&saves)?[..] {
        [one] => one.clone(),
        [] => bail!("no saves of your own yet: play your own story once first"),
        _ => bail!("there are saves for more than one user here"),
    };
    if started() {
        return Ok(None);
    }
    let staging = title.join(STAGING);
    clear(&staging)?;
    let backup = backup_name(title)?;
    fs::create_dir(&staging)?;
    copy(&saves, &staging.join("backup")).context("the backup of your saves failed")?;
    rename(&staging.join("backup"), &backup).context("the backup of your saves failed")?;

    let slot = home.join(slot_dir(&save.slot));
    let there = fs::symlink_metadata(&slot).is_ok();
    ensure!(!there || plain_dir(&slot), "something else is in the save's place");
    let number = if there { versions(&slot)?.first().map_or(Some(1), |n| n.checked_add(1)).context("too many versions")? } else { 1 };
    let new = staging.join("slot").join(format!("v{number}"));
    save.write(&new).context("can't write the save")?;
    ensure!(Save::read(&new, &save.slot)?.as_ref() == Some(save), "the save wasn't written right");
    let (from, to) = if there { (new, slot.join(format!("v{number}"))) } else { (staging.join("slot"), slot) };
    ensure!(!to.try_exists()?, "something else is in the save's place");
    if started() {
        clear(&staging)?;
        return Ok(None);
    }
    let marked = friends_in_use(title);
    flushed(&saves.join(MARK), b"The newest story here came from a friend through Duomp.\r\n").context("can't write to the saves folder")?;
    if let Err(e) = rename(&from, &to) {
        if !marked {
            let _ = fs::remove_file(saves.join(MARK));
        }
        return Err(e).context("can't put the save in place");
    }
    let _ = clear(&staging);
    Ok(Some(format!("Your friend's save is in: load the newest story save ({}). Your own saves are kept", save.slot)))
}

fn put_back(title: &Path, started: &dyn Fn() -> bool) -> Result<Option<String>> {
    let saves = title.join("saves");
    let there = fs::symlink_metadata(&saves).is_ok();
    ensure!(!there || plain_dir(&saves), "the saves folder is a link");
    ensure!(!there || friends_in_use(title), "your own saves are already in use");
    let newest = names(title)?.into_iter().filter(|n| taken(n).is_some()).max_by_key(|n| taken(n).map(str::to_owned)).context("no backup of your own saves found")?;
    let own = title.join(newest);
    ensure!(plain_dir(&own) && !homes(&own)?.is_empty(), "the backup of your own saves is empty");
    if started() {
        return Ok(None);
    }
    let staging = title.join(STAGING);
    clear(&staging)?;
    fs::create_dir(&staging)?;
    copy(&own, &staging.join("saves")).context("can't copy the backup")?;
    let aside = if there { backup_name(title)? } else { PathBuf::new() };
    if started() {
        clear(&staging)?;
        return Ok(None);
    }
    if there {
        rename(&saves, &aside).context("can't put today's saves aside")?;
    }
    if let Err(e) = rename(&staging.join("saves"), &saves) {
        if there {
            let name = aside.file_name().unwrap_or_default().to_string_lossy().into_owned();
            rename(&aside, &saves).with_context(|| format!("your saves are now in the folder {name}: rename it to saves"))?;
        }
        return Err(e).context("can't put your own saves in place");
    }
    let _ = clear(&staging);
    let day = taken(&own.file_name().unwrap_or_default().to_string_lossy()).and_then(|t| t.get(..10)).unwrap_or("before").to_owned();
    Ok(Some(match aside.file_name().filter(|_| there) {
        Some(kept) => format!("Your own saves from {day} are back. All that was saved since then, also on your own, is in the folder {}", kept.to_string_lossy()),
        None => format!("Your own saves from {day} are back"),
    }))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    pub struct Temp(pub PathBuf);
    impl Temp {
        pub fn new() -> Temp {
            static N: AtomicU32 = AtomicU32::new(0);
            let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
            let dir = std::env::temp_dir().join(format!("duomp-saves-{}-{nanos}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
            fs::create_dir(&dir).unwrap();
            Temp(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const HOME: &str = "saves/some-user/some-game";
    const NO: &dyn Fn() -> bool = &|| false;

    pub fn save(slot: &str, text: &str) -> Save {
        let blobs = vec![("Save Game Data".into(), text.as_bytes().to_vec()), ("Save Game Header".into(), vec![7; 296])];
        Save { slot: slot.into(), display: slot.into(), blobs }
    }

    pub fn put(title: &Path, n: u64, s: &Save) {
        s.write(&title.join(HOME).join(slot_dir(&s.slot)).join(format!("v{n}"))).unwrap();
    }

    fn contents(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        tree(dir).unwrap().into_iter().map(|(p, d)| (p.clone(), if d { vec![] } else { fs::read(dir.join(p)).unwrap() })).collect()
    }

    fn backups(title: &Path, kind: &str) -> Vec<PathBuf> {
        names(title).unwrap().into_iter().filter(|n| n.starts_with(kind)).map(|n| title.join(n)).collect()
    }

    fn next_second() {
        std::thread::sleep(Duration::from_millis(1100));
    }

    #[test]
    fn saves_are_left_alone_on_ports_that_may_keep_them_elsewhere() {
        assert!(["vodka", "Vodka-rdna", "larp"].iter().all(|p| keeps_saves_like_vodka(p)));
        assert!(!["victory", "darner", "foxhound", "duomp"].iter().any(|p| keeps_saves_like_vodka(p)));
        assert!(title_dir().is_err());
    }

    #[test]
    fn backups_made_under_another_name_are_still_found() {
        assert_eq!(taken("saves-backup-duomp-own-2026-12-21-1"), Some("2026-12-21-1"));
        assert_eq!(taken("saves-backup-before-own-2026-12-20-9"), Some("2026-12-20-9"));
        assert_eq!((taken("saves-backup-duomp-friends-2026"), taken("saves"), MARK.ends_with(STORY)), (None, None, true));
    }

    #[test]
    fn folders_are_named_as_vodka_names_them() {
        assert_eq!(slot_dir("SARC0015"), "SARC0015~f3ad35e1a05a7da0");
        assert_eq!(stamp(SystemTime::UNIX_EPOCH + Duration::from_secs(1_709_210_096)), "2024-02-29-123456");
        assert_eq!(stamp(SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_761_599)), "2026-12-31-235959");
        assert_eq!(["v1", "v12", "v01", "v", "v2.new"].map(version), [Some(1), Some(12), None, None, None]);
    }

    #[test]
    fn a_save_survives_the_trip_and_anything_odd_is_refused() {
        let good = save("SARC0015", "story");
        let sent = good.pack().unwrap();
        assert_eq!(Save::unpack(&sent).unwrap(), good);
        for cut in 0..sent.len() {
            assert!(Save::unpack(&sent[..cut]).is_err());
            let mut bad = sent.clone();
            bad[cut] ^= 1;
            assert!(Save::unpack(&bad).is_err(), "{cut}");
        }
        for slot in ["", "Player", "SARC15", "SARC001/", "SARC00155", "../../..", r"SARC..\x", "SARC00\u{661}"] {
            assert!(save(slot, "story").pack().is_err(), "{slot}");
        }
        for name in ["", "a\0", "a/b", r"a\b", "C:x", &"x".repeat(65)] {
            let mut s = good.clone();
            s.blobs[0].0 = name.into();
            assert!(s.pack().is_err(), "{name}");
        }
        let twice = Save { blobs: vec![good.blobs[0].clone(), good.blobs[0].clone()], ..good.clone() };
        let odd = [twice, Save { blobs: vec![], ..good.clone() }, Save { display: "a\nb".into(), ..good.clone() }, save("SARC0015", ""),
            save("SARC0015", &"x".repeat(MOST))];
        assert!(odd.iter().all(|s| s.pack().is_err()));
        let sign = |mut b: Vec<u8>| {
            let sum = blake3::hash(&b);
            b.extend(sum.as_bytes());
            b
        };
        let body = &sent[..sent.len() - 32];
        assert!(Save::unpack(&sign(body.to_vec())).is_ok());
        let mut path = body.to_vec();
        path[12..20].copy_from_slice(br"..\..\xx");
        for bad in [[body, b"more"].concat(), body[..body.len() - 1].to_vec(), b"VOSAVE2\n".to_vec(), [&MAGIC[..], &[255; 40]].concat(), path] {
            assert!(Save::unpack(&sign(bad)).is_err());
        }
    }

    #[test]
    fn the_newest_whole_save_is_found_and_nothing_is_changed() {
        let t = Temp::new();
        assert!(newest(&t.0).is_err());
        fs::create_dir_all(t.0.join(HOME)).unwrap();
        assert!(newest(&t.0).unwrap_err().to_string().contains("no story save yet"));
        put(&t.0, 3, &save("SARC0002", "older"));
        std::thread::sleep(Duration::from_millis(30));
        put(&t.0, 8, &save("SARC0015", "newest"));
        let slot = t.0.join(HOME).join(slot_dir("SARC0015"));
        save("SARC0015", "torn").write(&slot.join("v9")).unwrap();
        fs::remove_file(slot.join("v9").join("1")).unwrap();
        save("SARC0015", "unfinished").write(&slot.join("v10.new")).unwrap();
        save("SARC0003", "another's").write(&slot.join("v11")).unwrap();
        fs::create_dir_all(t.0.join(HOME).join("Player~333dc56ddffd8ea0").join("v1")).unwrap();
        let before = contents(&t.0);
        assert_eq!(newest(&t.0).unwrap().0, save("SARC0015", "newest"));
        assert_eq!(contents(&t.0), before);
    }

    #[test]
    fn a_friends_save_goes_in_at_the_next_start_and_the_own_ones_come_back() {
        let (t, f) = (Temp::new(), Temp::new());
        put(&t.0, 4, &save("SARC0015", "my chapter 3"));
        put(&t.0, 1, &save("SARC0001", "my other slot"));
        let own = contents(&t.0.join("saves"));
        let start = || {
            at_start(&f.0, Ok(t.0.clone()), NO);
            assert!(!planned(&f.0));
            result(&f.0).unwrap()
        };

        plan_friends(&f.0, &save("SARC0015", "friend's chapter 1").pack().unwrap()).unwrap();
        assert_eq!(contents(&t.0.join("saves")), own);
        assert!(start().contains("load the newest"));
        assert_eq!(newest(&t.0).unwrap().0, save("SARC0015", "friend's chapter 1"));
        let now = contents(&t.0.join("saves"));
        assert!(own.iter().all(|(p, d)| now.get(p) == Some(d)), "nothing of one's own may go");
        assert!(now.contains_key(&Path::new("some-user/some-game").join(slot_dir("SARC0015")).join("v5")));
        assert_eq!(contents(&backups(&t.0, OWN)[0]), own);
        assert!(friends_in_use(&t.0) && !t.0.join(STAGING).exists());

        next_second();
        plan_friends(&f.0, &save("SARC0015", "friend's chapter 2").pack().unwrap()).unwrap();
        start();
        assert_eq!((backups(&t.0, OWN).len(), backups(&t.0, FRIENDS).len()), (1, 1));
        let with_friend = contents(&t.0.join("saves"));
        next_second();
        plan_own(&f.0).unwrap();
        assert!(start().contains("are back"));
        assert_eq!(contents(&t.0.join("saves")), own);
        assert!(!friends_in_use(&t.0));
        assert_eq!(contents(backups(&t.0, FRIENDS).iter().max().unwrap()), with_friend);
        plan_own(&f.0).unwrap();
        assert!(start().contains("already in use"));
        assert_eq!(contents(&t.0.join("saves")), own);
    }

    #[test]
    fn a_free_slot_is_made_whole() {
        let (t, s) = (Temp::new(), save("SARC0015", "theirs"));
        put(&t.0, 1, &save("SARC0001", "mine"));
        add(&t.0, &s, NO).unwrap().unwrap();
        let slot = t.0.join(HOME).join(slot_dir("SARC0015"));
        assert_eq!(names(&slot).unwrap(), ["v1"]);
        assert_eq!(Save::read(&slot.join("v1"), "SARC0015").unwrap(), Some(s));
    }

    #[test]
    fn once_the_game_runs_nothing_changes_and_the_plan_stays() {
        for going_back in [false, true] {
            for quick in 0..2 {
                let (t, f) = (Temp::new(), Temp::new());
                put(&t.0, 1, &save("SARC0015", "mine"));
                if going_back {
                    add(&t.0, &save("SARC0015", "theirs"), NO).unwrap().unwrap();
                    plan_own(&f.0).unwrap();
                } else {
                    plan_friends(&f.0, &save("SARC0015", "theirs").pack().unwrap()).unwrap();
                }
                let before = contents(&t.0.join("saves"));
                let asked = Cell::new(0);
                at_start(&f.0, Ok(t.0.clone()), &|| asked.replace(asked.get() + 1) >= quick);
                assert!(planned(&f.0) && result(&f.0).unwrap().contains("too quick"));
                assert_eq!(contents(&t.0.join("saves")), before);
                assert!(!t.0.join(STAGING).exists());
            }
        }
    }

    #[test]
    fn a_problem_leaves_the_saves_as_they_were() {
        let (t, f) = (Temp::new(), Temp::new());
        let theirs = save("SARC0015", "theirs").pack().unwrap();
        let now = || t.0.join("saves").exists().then(|| contents(&t.0.join("saves")));
        let attempt = |why: &str| {
            plan_friends(&f.0, &theirs).unwrap();
            let before = now();
            at_start(&f.0, Ok(t.0.clone()), NO);
            let said = result(&f.0).unwrap();
            assert!(said.starts_with("Saves not changed") && said.contains(why), "{said}");
            assert!(now() == before && !planned(&f.0));
        };
        attempt("no saves folder");
        fs::create_dir_all(t.0.join(HOME)).unwrap();
        attempt("play your own story once");
        fs::write(t.0.join(HOME).join(slot_dir("SARC0015")), b"a file in the way").unwrap();
        put(&t.0, 1, &save("SARC0001", "mine"));
        attempt("something else is in the save's place");
        save("SARC0001", "another user").write(&t.0.join("saves/second-user/some-game").join(slot_dir("SARC0001")).join("v1")).unwrap();
        attempt("more than one user");
        fs::write(f.0.join(JOB), &theirs[1..]).unwrap();
        at_start(&f.0, Ok(t.0.clone()), NO);
        assert!(result(&f.0).unwrap().contains("damaged") && !planned(&f.0));
    }

    #[cfg(windows)]
    #[test]
    fn a_save_sent_by_hand_is_known_when_the_host_offers_it_again() {
        let (t, f) = (Temp::new(), Temp::new());
        put(&t.0, 1, &save("SARC0001", "mine"));
        let theirs = save("SARC0015", "their chapter 5").pack().unwrap();
        plan_friends(&f.0, &theirs).unwrap();
        at_start(&f.0, Ok(t.0.clone()), NO);
        let k = known(&f.0);
        assert_eq!((k.installed, k.planned), (Some(*blake3::hash(&theirs).as_bytes()), None));
        assert_eq!(crate::joinsave::choose(true, &k, blake3::hash(&theirs).as_bytes()), crate::joinsave::Choice::Have);
        assert_eq!(rejoin(&f.0), None, "nobody asked to join by itself");
        next_second();
        plan_own(&f.0).unwrap();
        assert!(going_back(&f.0) && own_from(&t.0).is_some_and(|d| d.len() == 10 && d.starts_with("20")));
        at_start(&f.0, Ok(t.0.clone()), NO);
        let said = result(&f.0).unwrap();
        assert!(said.contains(&own_from(&t.0).unwrap()) && said.contains(FRIENDS), "{said}");
        assert!(!going_back(&f.0) && known(&f.0).installed.is_none());
    }

    #[test]
    fn a_file_is_written_whole_or_not_at_all() {
        let t = Temp::new();
        let at = t.0.join("online.ini");
        write_whole(&at, b"first").unwrap();
        write_whole(&at, b"second").unwrap();
        assert_eq!((fs::read(&at).unwrap(), fs::read_dir(&t.0).unwrap().count()), (b"second".to_vec(), 1));
        // Half of a new one, left from when the power went, is neither read nor in the way.
        fs::write(t.0.join("online.ini.new"), "hal").unwrap();
        assert_eq!(fs::read(&at).unwrap(), b"second");
        write_whole(&at, b"third").unwrap();
        assert_eq!((fs::read(&at).unwrap(), fs::read_dir(&t.0).unwrap().count()), (b"third".to_vec(), 1));
    }

    #[cfg(windows)]
    #[test]
    fn no_backup_no_change() {
        use std::os::windows::fs::OpenOptionsExt;
        let (t, s) = (Temp::new(), save("SARC0015", "mine"));
        put(&t.0, 1, &s);
        let file = t.0.join(HOME).join(slot_dir("SARC0015")).join("v1").join("0");
        let lock = fs::OpenOptions::new().read(true).share_mode(0).open(file).unwrap();
        assert!(add(&t.0, &save("SARC0015", "theirs"), NO).unwrap_err().to_string().contains("backup"));
        drop(lock);
        assert_eq!(newest(&t.0).unwrap().0, s);
        assert!(!friends_in_use(&t.0) && backups(&t.0, OWN).is_empty());
        add(&t.0, &save("SARC0015", "theirs"), NO).unwrap().unwrap();
    }

    #[test]
    fn going_back_finishes_after_the_power_went_off_halfway() {
        let t = Temp::new();
        put(&t.0, 1, &save("SARC0015", "mine"));
        add(&t.0, &save("SARC0015", "theirs"), NO).unwrap().unwrap();
        fs::rename(t.0.join("saves"), t.0.join(format!("{FRIENDS}2026-01-01-000000"))).unwrap();
        put_back(&t.0, NO).unwrap().unwrap();
        assert_eq!(newest(&t.0).unwrap().0, save("SARC0015", "mine"));
    }

    #[test]
    fn the_hosts_save_on_joining_keeps_the_friends_own_and_is_remembered() {
        let (t, f) = (Temp::new(), Temp::new());
        put(&t.0, 4, &save("SARC0015", "my chapter 3"));
        put(&t.0, 1, &save("SARC0001", "my other slot"));
        let own = contents(&t.0.join("saves"));
        let first = save("SARC0015", "host's chapter 5").pack().unwrap();
        let hash = |p: &[u8]| *blake3::hash(p).as_bytes();
        assert_eq!(known(&f.0), Known::default());

        plan_host(&f.0, &first, "Sam").unwrap();
        assert_eq!(known(&f.0), Known { installed: None, planned: Some(hash(&first)) });
        assert_eq!(contents(&t.0.join("saves")), own, "nothing changes before the next start");
        at_start(&f.0, Ok(t.0.clone()), NO);
        assert!(result(&f.0).unwrap().contains("load the newest"));
        assert_eq!(known(&f.0), Known { installed: Some(hash(&first)), planned: None });
        assert_eq!((rejoin(&f.0).as_deref(), rejoin(&f.0)), (Some("Sam"), None));
        assert_eq!(contents(&backups(&t.0, OWN)[0]), own);

        let slot = t.0.join(HOME).join(slot_dir("SARC0015"));
        put(&t.0, 6, &save("SARC0015", "host's chapter 5, played by the friend"));
        for v in ["v4", "v5"] {
            fs::remove_dir_all(slot.join(v)).unwrap();
        }
        next_second();
        let second = save("SARC0015", "host's chapter 6").pack().unwrap();
        plan_host(&f.0, &second, "Sam").unwrap();
        at_start(&f.0, Ok(t.0.clone()), NO);
        assert_eq!(known(&f.0).installed, Some(hash(&second)));
        assert_eq!((backups(&t.0, OWN).len(), backups(&t.0, FRIENDS).len()), (1, 1));
        assert_eq!(contents(&backups(&t.0, OWN)[0]), own);

        plan_host(&f.0, &first, "Sam").unwrap();
        forget_plan(&f.0);
        assert_eq!(known(&f.0), Known { installed: Some(hash(&second)), planned: None });

        next_second();
        plan_own(&f.0).unwrap();
        at_start(&f.0, Ok(t.0.clone()), NO);
        assert!(result(&f.0).unwrap().contains("are back"));
        assert_eq!(contents(&t.0.join("saves")), own);
        assert_eq!(known(&f.0), Known::default());
        assert!(rejoin(&f.0).is_none());
        assert_eq!((backups(&t.0, OWN).len(), backups(&t.0, FRIENDS).len()), (1, 2));
    }

    #[test]
    fn a_hosts_save_that_cant_go_in_isnt_remembered() {
        let (t, f) = (Temp::new(), Temp::new());
        let packed = save("SARC0015", "host's").pack().unwrap();
        plan_host(&f.0, &packed, "Sam").unwrap();
        at_start(&f.0, Ok(t.0.clone()), NO);
        assert!(result(&f.0).unwrap().contains("no saves folder"));
        assert_eq!(known(&f.0), Known::default());
        assert!(rejoin(&f.0).is_none());
        assert!(plan_host(&f.0, &packed[1..], "Sam").is_err() && !planned(&f.0));
    }
}
