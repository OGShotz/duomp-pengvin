use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use anyhow::{Context, Result, ensure};

use crate::keys::PublicKey;
use crate::signed::{Note, Version, dots, get, install, unpack, version};
pub use crate::signed::{KEY, NOTE, PACK};

const HOME: Option<&str> = Some("https://github.com/Brody987/duomp/releases");
const EDITION: &str = "public";
pub const SAID: &str = "said.txt";

static GATE: Mutex<bool> = Mutex::new(true);

pub fn close_gate() {
    *GATE.lock().unwrap_or_else(|e| e.into_inner()) = false;
}

struct Start<'a> {
    file: &'a Path,
    home: &'a str,
    edition: &'a str,
    key: PublicKey,
    now: Version,
    gate: &'a Mutex<bool>,
}

impl Start<'_> {
    fn work(&self) -> PathBuf {
        self.file.with_file_name("duomp").join("update")
    }

    fn put(&self, note: &Note, body: &[u8]) -> Result<bool> {
        let files = unpack(body)?;
        let open = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        if !*open {
            self.say(&format!("Duomp {} is downloaded. Restart the game to use it", dots(note.version)));
            return Ok(false);
        }
        install(self.file, files)?;
        drop(open);
        self.say(&format!("Updated to Duomp {}", dots(note.version)));
        self.forget();
        Ok(true)
    }

    fn say(&self, text: &str) {
        let _ = fs::write(self.work().join(SAID), text);
    }

    fn forget(&self) {
        let _ = fs::remove_file(self.work().join(NOTE));
        let _ = fs::remove_file(self.work().join(PACK));
    }

    fn run(&self) -> Result<String> {
        let work = self.work();
        fs::create_dir_all(&work)?;
        let _ = fs::remove_dir_all(work.join("old"));
        let mut now = self.now;
        if let (Ok(note), Ok(body)) = (fs::read(work.join(NOTE)), fs::read(work.join(PACK))) {
            match Note::read(&note, self.edition, &self.key) {
                Ok(n) if n.version > now && n.fits(&body) => {
                    if self.put(&n, &body)? {
                        now = n.version;
                    }
                }
                _ => self.forget(),
            }
        }
        let raw = get(&format!("{}/latest/download/{NOTE}", self.home), 4096, &mut |_| ())?;
        let note = Note::read(&raw, self.edition, &self.key)?;
        if note.version <= now {
            return Ok(if now > self.now { format!("updated to {}", dots(now)) } else { format!("{} is the newest", dots(now)) });
        }
        if fs::read(work.join(PACK)).is_ok_and(|b| note.fits(&b)) {
            return Ok(format!("{} is ready for the next start", dots(note.version)));
        }
        let body = get(&format!("{}/download/v{}/{PACK}", self.home, dots(note.version)), note.size, &mut |_| ())?;
        ensure!(note.fits(&body), "the download is damaged");
        let _ = fs::remove_file(work.join(NOTE));
        fs::write(work.join(PACK), &body)?;
        fs::write(work.join(NOTE), &raw)?;
        Ok(format!("{} {}", dots(note.version), if self.put(&note, &body)? { "installed" } else { "is ready for the next start" }))
    }
}

pub fn at_start(file: &Path) -> String {
    let began = Instant::now();
    let ini = fs::read(file.with_file_name("duomp").join("online.ini")).unwrap_or_default();
    let Some(home) = HOME else { return "this edition is updated by hand".into() };
    if !can(&file.with_file_name("duomp")) || !wanted(&ini) {
        return "switched off".into();
    }
    let said = PublicKey::from_bytes(&KEY).map_err(anyhow::Error::from).and_then(|key| {
        Start { file, home, edition: EDITION, key, now: version(env!("CARGO_PKG_VERSION")).context("a test version")?, gate: &GATE }.run()
    });
    let took = began.elapsed().as_secs_f32();
    match said {
        Ok(s) => format!("{s}, after {took:.1} s"),
        Err(e) => format!("no update: {e:#}, after {took:.1} s"),
    }
}

/// `auto_update` in online.ini, read as the settings read it: whatever the bytes are, past a BOM, spaces around
/// either side, the first line for it. Only a plain no turns it off: on when it can't be told.
fn wanted(ini: &[u8]) -> bool {
    let text = String::from_utf8_lossy(ini);
    let said = text.trim_start_matches('\u{FEFF}').lines()
        .find_map(|l| l.split_once('=').filter(|(n, _)| n.trim() == "auto_update").map(|(_, v)| v.trim()));
    !said.is_some_and(|v| ["0", "off", "false", "no"].iter().any(|w| v.eq_ignore_ascii_case(w)))
}

const NEVER: &str = "no-auto-update.txt";

pub fn can(root: &Path) -> bool {
    HOME.is_some() && !root.join(NEVER).exists()
}

pub fn said(root: &Path) -> Option<String> {
    let at = root.join("update").join(SAID);
    let text = fs::read_to_string(&at).ok()?;
    let _ = fs::remove_file(at);
    Some(text.chars().filter(|c| !c.is_control()).take(120).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::SecretKey;
    use crate::signed::{PLUGIN, make, ours, pack};
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    struct Place(PathBuf);
    impl Place {
        fn new() -> Place {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = Place(std::env::temp_dir().join(format!("duomp-update-{}-{}", std::process::id(), N.fetch_add(1, Relaxed))));
            p.fill("old", &["duomp/online.ini", "duomp/host-identity.bin"]);
            p
        }
        fn fill(&self, what: &str, more: &[&str]) {
            for n in ["duomp.dll", PLUGIN, "duomp/shvi/shvi_core.dll", "duomp/shvi/natives/1.json"].iter().chain(more) {
                let at = self.0.join(n);
                fs::create_dir_all(at.parent().unwrap()).unwrap();
                fs::write(at, if n.contains("natives") { "same".into() } else if n.contains("duomp.") { format!("{what} mod") } else { format!("{what} {n}") }).unwrap();
            }
        }
        fn has(&self, n: &str) -> String {
            fs::read_to_string(self.0.join(n)).unwrap_or_default()
        }
        fn all_are(&self, what: &str) -> bool {
            self.has("duomp.dll") == format!("{what} mod") && self.has(PLUGIN) == format!("{what} mod")
                && self.has("duomp/shvi/shvi_core.dll") == format!("{what} duomp/shvi/shvi_core.dll")
                && self.has("duomp/online.ini") == "old duomp/online.ini" && self.has("duomp/host-identity.bin") == "old duomp/host-identity.bin"
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn release(number: &str, edition: &str, key: &SecretKey) -> (String, Vec<u8>) {
        let from = Place(std::env::temp_dir().join(format!("duomp-kit-{}-{number}-{edition}-{:?}", std::process::id(), std::thread::current().id())));
        from.fill("new", &[]);
        make(&from.0, edition, number, key).unwrap()
    }

    fn page(note: String, body: Vec<u8>) -> (String, std::sync::Arc<AtomicU32>) {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (home, asked) = (format!("http://{}/r", door.local_addr().unwrap()), std::sync::Arc::new(AtomicU32::new(0)));
        let count = asked.clone();
        std::thread::spawn(move || {
            for mut c in door.incoming().flatten() {
                let mut line = [0; 2048];
                let n = c.read(&mut line).unwrap_or(0);
                let line = String::from_utf8_lossy(&line[..n]).to_string();
                let way = line.split(' ').nth(1).unwrap_or("").to_owned();
                let (head, sent) = if way == format!("/r/latest/download/{NOTE}") {
                    ("200 OK", note.as_bytes().to_vec())
                } else if way.starts_with("/r/download/v") {
                    ("302 Found\r\nLocation: /elsewhere", vec![])
                } else if way == "/elsewhere" {
                    count.fetch_add(1, Relaxed);
                    ("200 OK", body.clone())
                } else {
                    ("404 Not Found", vec![])
                };
                let _ = write!(c, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", sent.len());
                let _ = c.write_all(&sent);
            }
        });
        (home, asked)
    }

    fn start(p: &Place, home: &str, key: &SecretKey, now: Version, open: bool) -> Result<String> {
        Start { file: &p.0.join("duomp.dll"), home, edition: "public", key: key.public(), now, gate: &Mutex::new(open) }.run()
    }

    #[test]
    fn the_download_for_those_who_want_none_never_asks() {
        let p = Place::new();
        fs::write(p.0.join("duomp").join(NEVER), "").unwrap();
        assert!(!can(&p.0.join("duomp")));
        let said = at_start(&p.0.join("duomp.dll"));
        assert!(said == "switched off" || HOME.is_none(), "{said}");
        assert!(p.all_are("old") && !p.0.join("duomp/update").exists());
    }

    #[test]
    fn a_newer_release_is_installed_before_the_start_and_only_once() {
        let (key, p) = (SecretKey::generate(), Place::new());
        let (note, body) = release("0.4.0", "public", &key);
        let (home, asked) = page(note, body);
        assert_eq!(start(&p, &home, &key, [0, 3, 9], true).unwrap(), "0.4.0 installed");
        assert!(p.all_are("new"));
        assert_eq!(said(&p.0.join("duomp")).as_deref(), Some("Updated to Duomp 0.4.0"));
        assert_eq!(said(&p.0.join("duomp")), None);
        assert_eq!(start(&p, &home, &key, [0, 4, 0], true).unwrap(), "0.4.0 is the newest");
        assert!(!p.0.join("duomp/update/old").exists() && !p.0.join("duomp/update").join(PACK).exists());
        assert_eq!(asked.load(Relaxed), 1);
    }

    #[test]
    fn too_late_for_this_start_it_is_there_for_the_next_even_without_internet() {
        let (key, p) = (SecretKey::generate(), Place::new());
        let (note, body) = release("0.4.0", "public", &key);
        let (home, asked) = page(note, body);
        assert_eq!(start(&p, &home, &key, [0, 3, 9], false).unwrap(), "0.4.0 is ready for the next start");
        assert!(p.all_are("old"));
        assert!(said(&p.0.join("duomp")).unwrap().contains("Restart"));
        assert!(start(&p, "http://127.0.0.1:1/r", &key, [0, 3, 9], true).is_err());
        assert!(p.all_are("new"));
        assert_eq!(asked.load(Relaxed), 1);
    }

    #[test]
    fn a_fake_an_old_a_damaged_and_the_other_editions_are_all_refused() {
        let (key, thief) = (SecretKey::generate(), SecretKey::generate());
        let good = release("0.4.0", "public", &key);
        let swapped = (good.0.clone(), release("0.4.0", "public", &thief).1.iter().map(|b| b ^ 1).collect());
        let renamed = (good.0.replace("0.4.0", "0.9.0"), good.1.clone());
        let mut cut = good.clone();
        cut.1.truncate(good.1.len() / 2);
        for (what, (note, body)) in [("fake", release("0.4.0", "public", &thief)), ("swapped", swapped), ("renamed", renamed), ("cut", cut),
            ("private", release("0.4.0", "private", &key)), ("empty", (String::new(), vec![])), ("page", ("<html>\nno\n</html>".into(), vec![]))] {
            let p = Place::new();
            let (home, _) = page(note, body);
            assert!(start(&p, &home, &key, [0, 3, 9], true).is_err(), "{what}");
            assert!(p.all_are("old") && !p.0.join("duomp/update").join(PACK).exists(), "{what}");
        }
        let p = Place::new();
        let (home, asked) = page(release("0.2.0", "public", &key).0, vec![]);
        assert_eq!(start(&p, &home, &key, [0, 3, 9], true).unwrap(), "0.3.9 is the newest");
        assert!(p.all_are("old") && asked.load(Relaxed) == 0);
        let (note, _) = release("0.4.0", "public", &thief);
        fs::write(p.0.join("duomp/update").join(NOTE), note).unwrap();
        fs::write(p.0.join("duomp/update").join(PACK), b"x").unwrap();
        start(&p, &home, &key, [0, 3, 9], true).unwrap();
        assert!(p.all_are("old") && !p.0.join("duomp/update").join(PACK).exists());
    }

    #[test]
    fn if_one_file_cant_be_changed_none_are() {
        use std::os::windows::fs::OpenOptionsExt;
        let p = Place::new();
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(p.0.join("duomp.dll")).unwrap();
        let new = |n: &str| (n.to_owned(), if n.contains("duomp.") { b"new mod".to_vec() } else { format!("new {n}").into_bytes() });
        let files = vec![new("duomp.dll"), new("duomp/shvi/shvi_core.dll"), new("duomp/shvi/added.json")];
        assert!(install(&p.0.join("duomp.dll"), files.clone()).is_err());
        assert!(p.all_are("old") && !p.0.join("duomp/shvi/added.json").exists());
        drop(held);
        assert_eq!(install(&p.0.join("duomp.dll"), files).unwrap(), 4);
        assert!(p.all_are("new"));
    }

    #[test]
    fn a_running_file_is_replaced_and_keeps_its_name() {
        let p = Place::new();
        let exe = p.0.join("duomp.dll");
        let cmd = std::env::var("ComSpec").unwrap();
        fs::copy(cmd, &exe).unwrap();
        let mut run = std::process::Command::new(&exe).args(["/c", "ping -n 4 127.0.0.1 >nul"]).spawn().unwrap();
        assert!(fs::write(&exe, b"x").is_err());
        let done = install(&exe, vec![("duomp.dll".into(), b"new mod".to_vec())]);
        let _ = run.kill();
        let _ = run.wait();
        done.unwrap();
        assert_eq!(p.has("duomp.dll"), "new mod");
    }

    #[test]
    fn only_the_mods_own_files_can_come_with_an_update() {
        for good in ["duomp.dll", PLUGIN, "duomp/shvi/shvi_core.dll", "duomp/licenses/ScriptHook-VI-GPL-3.0.txt"] {
            assert!(ours(good), "{good}");
        }
        for bad in ["", "other.dll", "duomp/online.ini", "duomp/join-code.txt", "duomp/shvi/../../x.dll", "../duomp.dll", "duomp/shvi/", "duomp/shvi//x",
            "C:/duomp.dll", "duomp/shvi/x:y", "duomp\\shvi\\x", "/duomp/shvi/x", "duomp/shvi/x.", "duomp/shvi/.."] {
            assert!(!ours(bad), "{bad}");
        }
        let evil = pack(&[("duomp.dll".into(), vec![1]), ("duomp/shvi/../../../x.dll".into(), vec![2])]);
        assert!(unpack(&evil).is_err());
        let body = pack(&[("duomp.dll".into(), vec![7; 5000])]);
        for n in 0..body.len() {
            assert!(unpack(&body[..n]).is_err(), "{n}");
        }
    }

    #[test]
    fn auto_update_is_read_as_the_settings_read_it() {
        for off in ["auto_update=0", "name=a\r\n auto_update = Off \r\n", "\u{FEFF}auto_update=false", "auto_update=NO\nauto_update=1"] {
            assert!(!wanted(off.as_bytes()), "{off:?}");
        }
        for on in ["", "auto_update=1", "auto_update=yes", "auto_update=", "auto_update=maybe", "auto_update_x=0", "# auto_update=0"] {
            assert!(wanted(on.as_bytes()), "{on:?}");
        }
        // A letter that isn't UTF-8 elsewhere in the file doesn't make it read as empty.
        assert!(!wanted(b"name=\xe9t\xe9\nauto_update=0\n"));
    }

    #[test]
    fn versions_are_numbers() {
        assert!(version("0.10.0") > version("0.9.9") && version("1.0.0") > version("0.99.99"));
        for bad in ["", "1", "0.3", "0.3.0-test6", "0.3.0.1", "+1.0.0", "a.b.c", "0.3."] {
            assert_eq!(version(bad), None, "{bad}");
        }
        assert_eq!(dots(version(env!("CARGO_PKG_VERSION")).unwrap()), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    #[ignore = "asks the internet"]
    fn a_page_on_the_internet_is_read() {
        assert!(get("https://github.com/Brody987/duomp/releases/latest/download/Duomp.zip", 64 << 20, &mut |_| ()).unwrap().starts_with(b"PK"));
        assert!(get("https://github.com/Brody987/duomp/releases/latest/download/none.txt", 4096, &mut |_| ()).is_err());
    }
}
