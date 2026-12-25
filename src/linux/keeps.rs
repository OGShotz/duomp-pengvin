//! Where Pengvin keeps this game's saves. Inside they are laid out as VODKA and LARP do it, so a save goes from one
//! to the other as it is.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A file beside online.ini that names the folder, for whoever keeps them where this doesn't look.
const SAID: &str = "saves-folder.txt";

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}
fn of(variable: &str, otherwise: &str) -> Option<PathBuf> {
    let set = std::env::var_os(variable).map(PathBuf::from).filter(|p| p.is_absolute());
    Some(set.or_else(|| Some(home()?.join(otherwise)))?.join("PengVIn"))
}
fn whole(text: &str) -> Option<PathBuf> {
    let path = match text.strip_prefix("~/") {
        Some(rest) => home()?.join(rest),
        None => PathBuf::from(text),
    };
    path.is_absolute().then_some(path)
}

/// Every folder for saves that Pengvin's settings name, those of its profiles too.
fn named(settings: &str) -> Vec<PathBuf> {
    settings.lines().filter_map(|line| {
        let (key, value) = line.split_once('=')?;
        let key = key.trim();
        if key != "saves" && !key.ends_with("paths.saves") {
            return None;
        }
        let value = value.trim();
        let mark = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        whole(value[1..].split(mark).next()?)
    }).collect()
}

/// When something was last saved for this game there.
fn last(title: &Path) -> Option<SystemTime> {
    let mut newest = None;
    let mut look = vec![(title.join("saves"), 0)];
    while let Some((dir, deep)) = look.pop() {
        for e in fs::read_dir(&dir).ok().into_iter().flatten().flatten() {
            if e.file_name() == "manifest" {
                newest = newest.max(e.metadata().and_then(|m| m.modified()).ok());
            } else if deep < 4 && e.file_type().is_ok_and(|t| t.is_dir()) {
                look.push((e.path(), deep + 1));
            }
        }
    }
    newest
}

/// The one played with last is the one in use: Pengvin doesn't tell a mod which it is.
fn choose(all: Vec<PathBuf>, title: &str) -> Option<PathBuf> {
    let mut best: Option<(Option<SystemTime>, PathBuf)> = None;
    for at in all.into_iter().map(|p| p.join(title)).filter(|p| p.is_dir()) {
        let when = last(&at);
        if best.as_ref().is_none_or(|b| when > b.0) {
            best = Some((when, at));
        }
    }
    best.map(|b| b.1)
}

pub fn title_dir(title: &str) -> Option<PathBuf> {
    let said = super::PLACES.get().and_then(|p| fs::read_to_string(p[0].join(SAID)).ok()).and_then(|t| whole(t.trim()));
    if let Some(said) = said {
        return Some(said.join(title));
    }
    let data = of("XDG_DATA_HOME", ".local/share")?;
    let mut all = vec![data.join("saves")];
    all.extend(fs::read_dir(data.join("profiles")).ok().into_iter().flatten().flatten().map(|p| p.path().join("saves")));
    if let Some(text) = of("XDG_CONFIG_HOME", ".config").and_then(|c| fs::read_to_string(c.join("config.toml")).ok()) {
        all.extend(named(&text));
    }
    choose(all, title)
}

/// Before the game runs: puts in the save that was asked for last time. Only one game at a time may do that.
pub fn at_start(dir: &Path) {
    use std::os::fd::AsRawFd;
    let planned = crate::saves::planned(dir);
    // Every game holds it, not only one that changes the saves: another that is still closing may write to them.
    let lock = fs::OpenOptions::new().write(true).create(true).truncate(false).open(dir.join("saves.lock"));
    // SAFETY: a file of ours, open.
    match lock.ok().filter(|l| unsafe { libc::flock(l.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0) {
        Some(lock) => {
            if planned {
                crate::saves::at_start(dir, crate::saves::title_dir(), &|| false);
            }
            // Held until this game is closed.
            std::mem::forget(lock);
        }
        None if !planned => {}
        None => crate::saves::tell(dir, "Saves not changed: the last game was still closing. Close it fully and start it again"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_in_the_settings_are_found() {
        let text = "game = '/games/vi'\n[paths]\nsaves = \"/a/b\"\ncache = '/c'\n[profile.x]\npaths.saves = '/d e'\nsavestate = '/no'\nsaves = relative\n";
        assert_eq!(named(text), [PathBuf::from("/a/b"), PathBuf::from("/d e")]);
    }

    #[test]
    fn the_saves_in_use_are_those_saved_last() {
        let dir = std::env::temp_dir().join(format!("duomp-keeps-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let put = |who: &str, ago: u64| {
            let v = dir.join(who).join("7952987A/saves/user/config/SARC0000~0000000000000000/v1");
            fs::create_dir_all(&v).unwrap();
            fs::write(v.join("manifest"), "").unwrap();
            let when = SystemTime::now() - std::time::Duration::from_secs(ago);
            fs::File::options().write(true).open(v.join("manifest")).unwrap().set_modified(when).unwrap();
        };
        put("old", 900);
        put("new", 10);
        fs::create_dir_all(dir.join("empty/7952987A")).unwrap();
        let all = ["empty", "old", "new", "none"].map(|n| dir.join(n)).to_vec();
        assert_eq!(choose(all, "7952987A"), Some(dir.join("new/7952987A")));
        assert_eq!(choose(vec![dir.join("none")], "7952987A"), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
