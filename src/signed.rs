use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use windows_sys::Win32::Networking::WinHttp::*;

use crate::keys::{PublicKey, SecretKey, Signature};

pub const KEY: [u8; 32] = [196, 76, 202, 245, 174, 179, 168, 80, 145, 183, 137, 107, 118, 195, 63, 70, 85, 59, 94, 225, 52, 26, 189, 61, 99, 247, 194, 58, 140, 18, 5, 196];

pub const NOTE: &str = "duomp-update.txt";
pub const PACK: &str = "duomp-update.bin";
const HEAD: &str = "duomp update 1";
const MOST_PACK: usize = 64 << 20;
const MOST_FILES: usize = 128 << 20;
pub type Version = [u32; 3];

pub fn version(text: &str) -> Option<Version> {
    let all: Vec<u32> = text.split('.').map(|n| n.parse().ok().filter(|_| n.bytes().all(|b| b.is_ascii_digit()))).collect::<Option<_>>()?;
    all.try_into().ok()
}

pub fn dots(v: Version) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub version: Version,
    pub size: usize,
    pub hash: String,
}

impl Note {
    fn text(&self, edition: &str) -> String {
        format!("{HEAD}\nedition {edition}\nversion {}\nsize {}\nhash {}\n", dots(self.version), self.size, self.hash)
    }

    fn sign(&self, edition: &str, key: &SecretKey) -> String {
        let text = self.text(edition);
        let sig = key.sign(text.as_bytes()).to_bytes();
        text + &data_encoding::HEXLOWER.encode(&sig) + "\n"
    }

    pub fn read(raw: &[u8], edition: &str, key: &PublicKey) -> Result<Note> {
        let text = std::str::from_utf8(raw)?.replace('\r', "");
        let (said, sig) = text.trim_end().rsplit_once('\n').context("no signature")?;
        let said = format!("{said}\n");
        let sig: [u8; Signature::LENGTH] = data_encoding::HEXLOWER.decode(sig.as_bytes())?.try_into().ok().context("no signature")?;
        ensure!(key.verify(said.as_bytes(), &Signature::from_bytes(&sig)).is_ok(), "not signed by us");
        let get = |name: &str| said.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(' ')).with_context(|| format!("no {name}"));
        ensure!(said.lines().next() == Some(HEAD), "another kind of note");
        ensure!(get("edition")? == edition, "for the other edition");
        let note = Note { version: version(get("version")?).context("no version")?, size: get("size")?.parse()?, hash: get("hash")?.to_owned() };
        ensure!(note.size <= MOST_PACK, "too big");
        Ok(note)
    }

    pub fn fits(&self, pack: &[u8]) -> bool {
        pack.len() == self.size && blake3::hash(pack).to_hex().as_str() == self.hash
    }
}

pub type Files = Vec<(String, Vec<u8>)>;

pub fn ours(name: &str) -> bool {
    let plain = name.split('/').all(|p| !p.is_empty() && p.trim_matches('.') == p && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._- ".contains(&b)));
    plain && (name == "duomp.dll" || name.starts_with("duomp/shvi/") || name.starts_with("duomp/licenses/"))
}

pub fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut raw = vec![];
    for (name, body) in files {
        raw.extend((name.len() as u16).to_le_bytes());
        raw.extend(name.as_bytes());
        raw.extend((body.len() as u32).to_le_bytes());
        raw.extend(body);
    }
    miniz_oxide::deflate::compress_to_vec(&raw, 9)
}

pub fn unpack(pack: &[u8]) -> Result<Files> {
    let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(pack, MOST_FILES).map_err(|e| anyhow::anyhow!("damaged: {e:?}"))?;
    let (mut left, mut files) = (&raw[..], vec![]);
    while !left.is_empty() {
        let mut take = |n: usize| -> Result<&[u8]> {
            let (a, b) = left.split_at_checked(n).context("cut short")?;
            left = b;
            Ok(a)
        };
        let n = u16::from_le_bytes(take(2)?.try_into()?);
        let name = std::str::from_utf8(take(n.into())?)?.to_owned();
        let n = u32::from_le_bytes(take(4)?.try_into()?);
        let body = take(n as usize)?.to_vec();
        ensure!(ours(&name), "a file that isn't ours: {name}");
        files.push((name, body));
    }
    ensure!(files.iter().any(|f| f.0 == "duomp.dll"), "without the mod in it");
    Ok(files)
}

pub fn make(mods: &Path, edition: &str, number: &str, key: &SecretKey) -> Result<(String, Vec<u8>)> {
    fn walk(dir: &Path, top: &Path, all: &mut Files) -> Result<()> {
        for f in fs::read_dir(dir)? {
            let p = f?.path();
            if p.is_dir() {
                walk(&p, top, all)?;
            } else {
                let name = p.strip_prefix(top)?.to_string_lossy().replace('\\', "/");
                ensure!(ours(&name), "not a part of the mod: {name}");
                all.push((name, fs::read(&p)?));
            }
        }
        Ok(())
    }
    let mut files = vec![];
    walk(mods, mods, &mut files)?;
    files.sort();
    let twin = files.iter().find(|f| f.0 == "duomp.dll").context("no duomp.dll")?.1.clone();
    let asi = files.iter().position(|f| f.0 == PLUGIN).context("no plugin")?;
    ensure!(files.remove(asi).1 == twin, "the two copies of the mod differ");
    let body = pack(&files);
    let text = about(&body, edition, number, key)?;
    ensure!(unpack(&body)? == files, "it doesn't read back");
    Ok((text, body))
}

pub fn about(body: &[u8], edition: &str, number: &str, key: &SecretKey) -> Result<String> {
    let note = Note { version: version(number).context("not a release number")?, size: body.len(), hash: blake3::hash(body).to_hex().to_string() };
    let text = note.sign(edition, key);
    let back = Note::read(text.as_bytes(), edition, &key.public())?;
    ensure!(back == note && back.fits(body), "it doesn't read back");
    Ok(text)
}

pub const PLUGIN: &str = "duomp/shvi/plugins/duomp.asi";

pub fn install(file: &Path, mut files: Files) -> Result<usize> {
    let mods = file.parent().context("no folder")?;
    let work = mods.join("duomp").join("update");
    let (new, old) = (work.join("new"), work.join("old"));
    let twin = files.iter().find(|f| f.0 == "duomp.dll").context("no mod in it")?.1.clone();
    files.retain(|f| f.0 != PLUGIN);
    files.push((PLUGIN.into(), twin));
    files.sort_by_key(|f| f.0 == "duomp.dll");
    let _ = fs::remove_dir_all(&new);
    fs::create_dir_all(&new)?;
    fs::create_dir_all(&old)?;
    let mut moves: Vec<(PathBuf, PathBuf, PathBuf)> = vec![];
    for (i, (name, body)) in files.into_iter().enumerate() {
        let to = if name == "duomp.dll" { file.to_owned() } else { mods.join(&name) };
        if fs::read(&to).is_ok_and(|was| was == body) {
            continue;
        }
        let from = new.join(i.to_string());
        fs::write(&from, &body)?;
        fs::File::options().write(true).open(&from)?.sync_all()?;
        ensure!(fs::read(&from)? == body, "it didn't write right");
        let aside = (0..1000).map(|n| old.join(format!("{i}-{n}"))).find(|p| !p.exists()).context("no room for the old files")?;
        moves.push((from, to, aside));
    }
    let mut done: Vec<&(PathBuf, PathBuf, PathBuf)> = vec![];
    for m in &moves {
        let (from, to, aside) = m;
        let step = || -> Result<()> {
            fs::create_dir_all(to.parent().context("no folder")?)?;
            let had = to.exists();
            if had {
                fs::rename(to, aside)?;
            }
            if let Err(e) = fs::rename(from, to) {
                if had {
                    fs::rename(aside, to)?;
                }
                return Err(e.into());
            }
            Ok(())
        };
        if let Err(e) = step() {
            for (from, to, aside) in done.into_iter().rev() {
                let _ = fs::rename(to, from);
                let _ = fs::rename(aside, to);
            }
            return Err(e.context("the old version was put back"));
        }
        done.push(m);
    }
    let _ = fs::remove_dir_all(&new);
    Ok(moves.len())
}

struct Handle(*mut c_void);

impl Handle {
    fn new(h: *mut c_void, what: &str) -> Result<Handle> {
        ensure!(!h.is_null(), "{what}: {}", std::io::Error::last_os_error());
        Ok(Handle(h))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle of ours, closed once.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn get(url: &str, most: usize, so_far: &mut dyn FnMut(usize)) -> Result<Vec<u8>> {
    let (scheme, rest) = url.split_once("://").context("not an address")?;
    let (host, path) = rest.split_once('/').context("not an address")?;
    let safe = scheme == "https";
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h, p.parse()?),
        None => (host, if safe { 443 } else { 80 }),
    };
    ensure!(safe || cfg!(test), "only https");
    let (host, path, verb, agent) = (wide(host), wide(&format!("/{path}")), wide("GET"), wide("Duomp"));
    let none = std::ptr::null();
    let ok = |r: i32, what: &str| -> Result<()> {
        ensure!(r != 0, "{what}: {}", std::io::Error::last_os_error());
        Ok(())
    };
    // SAFETY: strings that end in a nought and buffers with their sizes, all alive over each call; the
    // handles are closed in the reverse order.
    unsafe {
        let all = Handle::new(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, none, none, 0), "no internet")?;
        ok(WinHttpSetTimeouts(all.0, 5000, 5000, 5000, 10_000), "times")?;
        let to = Handle::new(WinHttpConnect(all.0, host.as_ptr(), port, 0), "connect")?;
        let ask = Handle::new(WinHttpOpenRequest(to.0, verb.as_ptr(), path.as_ptr(), none, none, std::ptr::null(), if safe { WINHTTP_FLAG_SECURE } else { 0 }), "ask")?;
        ok(WinHttpSendRequest(ask.0, none, 0, std::ptr::null(), 0, 0, 0), "can't reach the page")?;
        ok(WinHttpReceiveResponse(ask.0, std::ptr::null_mut()), "no answer")?;
        let (mut code, mut size) = (0u32, 4u32);
        ok(WinHttpQueryHeaders(ask.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, none, (&raw mut code).cast(), &mut size, std::ptr::null_mut()), "answer")?;
        if code != 200 {
            bail!("the page answered {code}");
        }
        let (mut body, mut part, began) = (vec![], vec![0u8; 64 << 10], Instant::now());
        loop {
            let mut n = 0;
            ok(WinHttpReadData(ask.0, part.as_mut_ptr().cast(), part.len() as u32, &mut n), "cut off")?;
            if n == 0 {
                return Ok(body);
            }
            body.extend(&part[..n as usize]);
            ensure!(body.len() <= most, "more than it should be");
            so_far(body.len());
            ensure!(began.elapsed() < Duration::from_secs(600), "too slow");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_sent_ends_the_update() {
        let key = SecretKey::from_bytes(&[7; 32]);
        let note = Note { version: [1, 2, 3], size: 10, hash: "ab".into() }.sign("plain", &key);
        let files = vec![("duomp.dll".to_string(), vec![1, 2, 3]), ("duomp/shvi/a.txt".to_string(), vec![4; 40])];
        let packed = pack(&files);
        assert_eq!(unpack(&packed).unwrap(), files);
        crate::state::shaken(&[note.into_bytes(), packed], |b| {
            if let Ok(n) = Note::read(b, "plain", &key.public()) {
                assert!(n.size <= MOST_PACK);
            }
            if let Ok(all) = unpack(b) {
                assert!(all.iter().all(|f| ours(&f.0)));
            }
        });
    }
}
