//! Voice chat: hold a key and speak. Who is near hears it from where the speaker is, those in the same car always.
//! The microphone is only opened for that, and closed again soon after; nothing of it is kept anywhere.
//! Speaking to those nearby, and how the sound is made and sent, are from FasterMP (voice.rs, GPL-3.0-or-later).
use std::collections::BTreeMap;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

use crate::link::Id;
use crate::motion::distance;

mod says;
pub use says::{News, Talk, To};
#[cfg(windows)]
mod audio;
#[cfg(windows)]
use audio::Audio;
#[cfg(target_os = "linux")]
use crate::linux::voice::Audio;

pub const TAG: u8 = 61;
const FRAME: u8 = 1;
const MOST_BYTES: usize = 200;

/// `voice` in online.ini.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    Off,
    #[default]
    Hold,
    Open,
}
impl Mode {
    const ALL: [(Mode, &str); 3] = [(Mode::Off, "off"), (Mode::Hold, "hold"), (Mode::Open, "open")];
    pub fn read(word: Option<&str>) -> Mode {
        Self::ALL.iter().find(|m| Some(m.1) == word).map_or(Mode::default(), |m| m.0)
    }
    pub fn word(self) -> &'static str {
        Self::ALL[self as usize].1
    }
    pub fn next(self) -> Mode {
        Self::ALL[(self as usize + 1) % Self::ALL.len()].0
    }
    pub fn label(self, key: u32) -> String {
        match self {
            Mode::Off => "Off".into(),
            Mode::Hold => format!("Hold {} to talk", key_name(key)),
            Mode::Open => "Open, whenever you speak".into(),
        }
    }
}

const N: u32 = 0x4E;
/// Already used: F for a friend's way, F2 and F3 the quick keys, T the chat. They come first, so a voice key on them never talks.
const TAKEN: [u32; 4] = [0x46, 0x71, 0x72, crate::chat::OPENS];
/// Whether holding `vk` to talk takes nothing from the menu's key or those above.
fn free(vk: u32, menu: u32) -> bool {
    vk != menu && !TAKEN.contains(&vk)
}
/// A letter, a digit, or F1 to F24: `voice_key` in online.ini. N if it is none, or a key already used: on the
/// menu's key, held to talk, the menu wouldn't open. Read after the menu's key.
pub fn key(name: Option<&str>) -> u32 {
    let vk = read_key(name);
    if free(vk, crate::menu::key()) {
        return vk;
    }
    if cfg!(not(test)) {
        crate::game::log(&format!("voice_key={}: that key is already used, so N talks", key_name(vk)));
    }
    N
}
fn read_key(name: Option<&str>) -> u32 {
    let name = name.unwrap_or("").trim().to_ascii_uppercase();
    match name.as_bytes() {
        [c] if c.is_ascii_uppercase() || c.is_ascii_digit() => u32::from(*c),
        [b'F', rest @ ..] if !rest.is_empty() => name[1..].parse().ok().filter(|n| (1..=24).contains(n)).map_or(N, |n: u32| 0x6F + n),
        _ => N,
    }
}
pub fn key_name(vk: u32) -> String {
    if vk >= 0x70 { format!("F{}", vk - 0x6F) } else { char::from(vk as u8).to_string() }
}

/// The keys the menu goes through. The camera's (I, J, K, L in some games) and those of walking aren't among them.
const KEYS: [u32; 8] = [N, 0x42, 0x48, 0x55, 0x59, 0x76, 0x77, 0x78];
/// The next of them, past the menu's key.
pub fn next_key(vk: u32) -> u32 {
    next_key_beside(vk, crate::menu::key())
}
fn next_key_beside(vk: u32, menu: u32) -> u32 {
    let mut i = KEYS.iter().position(|k| *k == vk).map_or(0, |i| (i + 1) % KEYS.len());
    // N, the first, is never a function key, so this ends.
    while !free(KEYS[i], menu) {
        i = (i + 1) % KEYS.len();
    }
    KEYS[i]
}
pub fn next_volume(now: u32) -> u32 {
    [50, 100, 150, 200].into_iter().find(|v| *v > now).unwrap_or(50)
}

#[derive(Clone, Copy)]
pub struct Set {
    pub mode: Mode,
    pub key: u32,
    /// Heard however far off they are.
    pub far: bool,
    /// In hundredths.
    pub volume: u32,
}

pub struct Speaker {
    pub id: Id,
    pub at: [f32; 3],
    pub beside: bool,
}

#[derive(Default)]
pub struct Voice {
    audio: Option<Audio>,
    gone: bool,
    held: bool,
    number: u32,
    told: Talk,
    loud: BTreeMap<Id, [f32; 2]>,
    loud_at: f64,
    heard: BTreeMap<Id, f64>,
    sent_at: f64,
    said: [bool; 2],
    no_mic: bool,
    /// Since when the key is held, how loud the microphone was last and when that was told, and when it last heard a thing.
    since: Option<f64>,
    level: (f32, f64),
    sound_at: f64,
}

/// What the player sees while they speak, or try to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sign {
    pub text: &'static str,
    /// Whether somebody hears it.
    pub good: bool,
    /// 0 to 1, for a bar.
    pub level: Option<f32>,
}
/// Quieter than this is no microphone in a room, but one that is off or the wrong one.
const SILENT: f32 = 0.002;

const SPEAKS_MS: f64 = 300.0;

impl Voice {
    /// The key went down in the game: not while a menu or the chat has the keyboard.
    pub fn press(&mut self, vk: u32, set: &Set) -> bool {
        let ours = set.mode == Mode::Hold && vk == set.key;
        self.held |= ours;
        ours
    }

    fn to(&mut self, order: To) {
        if self.audio.is_none() && !self.gone {
            self.audio = Audio::start();
            self.gone = self.audio.is_none();
            (self.told, self.loud) = (Talk::No, BTreeMap::new());
        }
        if self.audio.as_ref().is_some_and(|a| a.to.send(order).is_err()) {
            (self.audio, self.gone) = (None, true);
        }
    }

    /// Once per frame. What was said goes to everyone in the game; whoever is too far off doesn't hear it.
    pub fn run(&mut self, now: f64, set: &Set, ears: ([f32; 3], Option<([f32; 3], [f32; 3])>), all: &[Speaker]) -> Vec<Vec<u8>> {
        // SAFETY: a plain query of the live keyboard. Only made while the key counts as held: it goes down by `press`.
        self.held = self.held && set.mode == Mode::Hold && unsafe { GetAsyncKeyState(set.key as i32) } < 0;
        self.since = self.held.then(|| self.since.unwrap_or(now));
        let talk = match set.mode {
            // Also with nobody there: so one can see that the microphone works. Nothing is sent then.
            Mode::Hold if self.held => Talk::Yes,
            Mode::Open if !all.is_empty() => Talk::Open,
            _ => Talk::No,
        };
        if talk != self.told {
            self.to(To::Talk(talk));
            self.told = talk;
        }
        if now - self.loud_at >= 50.0 && self.audio.is_some() {
            self.loud_at = now;
            for s in all {
                let loud = if set.mode == Mode::Off { [0.0; 2] } else { sides(ears.0, ears.1, s, set) };
                if self.loud.get(&s.id).is_none_or(|was| (0..2).any(|i| (was[i] - loud[i]).abs() > 0.01)) {
                    self.loud.insert(s.id, loud);
                    self.to(To::Loud(s.id, loud));
                }
            }
        }
        let news: Vec<News> = self.audio.iter().flat_map(|a| a.from.try_iter()).collect();
        let mut out = Vec::new();
        for n in newest(news) {
            match n {
                News::Frame(b) if !all.is_empty() && !b.is_empty() && b.len() <= MOST_BYTES => {
                    self.number = self.number.wrapping_add(1);
                    self.sent_at = now;
                    out.push([&[TAG, FRAME][..], &self.number.to_le_bytes(), &b].concat());
                }
                News::Frame(_) => {}
                News::Level(l) => self.measured(now, l),
                // It tries again now and then; that is told once.
                News::NoMic => self.said[0] |= !std::mem::replace(&mut self.no_mic, true),
                News::NoSpeakers => self.said[1] = true,
            }
        }
        out
    }

    pub fn hear(&mut self, now: f64, from: Id, p: &[u8], set: &Set) -> bool {
        if p.first() != Some(&TAG) {
            return false;
        }
        if let Some((number, frame)) = p.strip_prefix(&[TAG, FRAME]).and_then(|r| r.split_first_chunk::<4>())
            && !frame.is_empty() && frame.len() <= MOST_BYTES && set.mode != Mode::Off
        {
            // Told from where they are first, or the first word would be lost.
            if !self.loud.contains_key(&from) { self.loud_at = f64::MIN }
            self.heard.insert(from, now);
            self.to(To::Frame(from, u32::from_le_bytes(*number), frame.to_vec()));
        }
        true
    }

    pub fn speaks(&self, now: f64, id: Id) -> bool {
        self.heard.get(&id).is_some_and(|t| now - t < SPEAKS_MS) && self.loud.get(&id).is_some_and(|l| l[0] + l[1] > 0.02)
    }
    /// Whether the player's own voice goes out right now.
    pub fn sends(&self, now: f64) -> bool {
        self.sent_at > 0.0 && now - self.sent_at < SPEAKS_MS
    }
    fn measured(&mut self, now: f64, level: f32) {
        self.no_mic = false;
        self.level = (level, now);
        if level > SILENT { self.sound_at = now }
    }

    /// From the moment the key goes down, whatever becomes of it. `alone`: nobody is there to hear it.
    pub fn sign(&self, now: f64, alone: bool) -> Option<Sign> {
        let since = match self.since {
            Some(t) => t,
            None if self.sends(now) && !alone => self.sent_at,
            None => return None,
        };
        let sign = |text, good, level| Some(Sign { text, good, level });
        if self.no_mic || self.gone {
            return sign("No microphone could be opened", false, None);
        }
        if self.level.1 <= 0.0 || now - self.level.1 > 600.0 {
            return sign("Opening your microphone", false, None);
        }
        // From 50 decibels below the loudest.
        let level = Some((1.0 + self.level.0.max(1e-6).log10() * 0.4).clamp(0.0, 1.0));
        if self.sound_at < since && now - since > 2500.0 {
            return sign("Nothing heard from your microphone yet", false, level);
        }
        if alone { sign("Microphone test: no friend is connected", false, level) } else { sign("Talking", true, level) }
    }

    pub fn news(&mut self) -> Option<&'static str> {
        match std::mem::take(&mut self.said) {
            [true, _] => Some("Voice chat: no microphone could be opened"),
            [_, true] => Some("Voice chat: the sound can't be played here"),
            _ => None,
        }
    }
}

/// A second of frames. Read every frame of the game there are only a few; more is what was said while it didn't
/// come here (a loading screen with the key held), and only the end of that still goes out, not one stale burst.
const MOST_FRAMES: usize = 50;
fn newest(news: Vec<News>) -> impl Iterator<Item = News> {
    let mut old = news.iter().filter(|n| matches!(n, News::Frame(_))).count().saturating_sub(MOST_FRAMES);
    news.into_iter().filter(move |n| {
        if !matches!(n, News::Frame(_)) || old == 0 { return true }
        old -= 1;
        false
    })
}

const CLOSE: f32 = 5.0;
const REACH: f32 = 45.0;
const FAR: f32 = 0.45;

fn sides(me: [f32; 3], view: Option<([f32; 3], [f32; 3])>, s: &Speaker, set: &Set) -> [f32; 2] {
    let volume = set.volume.min(200) as f32 / 100.0;
    if s.beside {
        return [volume; 2];
    }
    let off = distance(me, s.at);
    let near = ((REACH - off) / (REACH - CLOSE)).clamp(0.0, 1.0).powf(1.5);
    let loud = volume * if set.far { near.max(FAR) } else { near };
    let right = view.map_or(0.0, |(eye, to)| {
        let (d, p) = ([to[0] - eye[0], to[1] - eye[1]], [s.at[0] - me[0], s.at[1] - me[1]]);
        let l = d[0].hypot(d[1]) * p[0].hypot(p[1]);
        if l > 0.01 { (p[0] * d[1] - p[1] * d[0]) / l * (off / 3.0).min(1.0) } else { 0.0 }
    });
    [loud * (1.0 - 0.6 * right.max(0.0)), loud * (1.0 - 0.6 * (-right).max(0.0))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_comes_from_where_they_are_and_fades_with_the_way() {
        let set = Set { mode: Mode::Hold, key: N, far: false, volume: 100 };
        let north = Some(([0.0; 3], [0.0, 60.0, 0.0]));
        let at = |x: f32, y: f32, set: &Set| sides([0.0; 3], north, &Speaker { id: 1, at: [x, y, 0.0], beside: false }, set);
        let [l, r] = at(4.0, 0.0, &set);
        assert!(r == 1.0 && (l - 0.4).abs() < 0.01, "{l} {r}");
        let [l, r] = at(-20.0, 0.0, &set);
        assert!(l > r * 2.0 && l < 0.6, "{l} {r}");
        assert_eq!((at(0.0, 3.0, &set), at(0.0, 50.0, &set)), ([1.0; 2], [0.0; 2]));
        let far = Set { far: true, volume: 200, ..set };
        assert_eq!(at(0.0, 900.0, &far), [0.9; 2]);
        assert_eq!(sides([0.0; 3], north, &Speaker { id: 1, at: [700.0; 3], beside: true }, &set), [1.0; 2]);
    }

    #[test]
    fn the_key_and_the_choice_survive_the_file() {
        // As read: `key` also checks it against the menu's key, which is kept for the whole game, not for a test.
        assert_eq!([None, Some("n"), Some("B"), Some("7"), Some("F5"), Some("f24"), Some("F25"), Some("F"), Some("tab")].map(read_key),
            [N, N, 0x42, 0x37, 0x74, 0x87, N, 0x46, N]);
        assert!([0x42, 0x37, 0x74, 0x87, N].iter().all(|k| read_key(Some(&key_name(*k))) == *k));
        let round = (0..KEYS.len()).fold(N, |k, _| next_key_beside(k, crate::menu::F6));
        assert_eq!((round, next_key_beside(0x39, crate::menu::F6), KEYS.map(key_name).join(" ").as_str()), (N, N, "N B H U Y F7 F8 F9"));
        assert_eq!([0, 50, 100, 170, 200].map(next_volume), [50, 100, 150, 200, 50]);
        // Kept as it was when nothing else has the key.
        assert!([0x42, 0x37, 0x74, 0x87, N].iter().all(|k| free(*k, crate::menu::F6)));
        let all = [Mode::Off, Mode::Hold, Mode::Open];
        assert!(all.iter().all(|m| Mode::read(Some(m.word())) == *m) && Mode::read(None) == Mode::Hold);
        assert_eq!(all.map(Mode::next), [Mode::Hold, Mode::Open, Mode::Off]);
    }

    #[test]
    fn what_the_voice_chat_tells_fits_the_menu() {
        for said in [[true, false], [false, true]] {
            let mut v = Voice { said, ..Voice::default() };
            let text = v.news().unwrap();
            assert!(crate::menu::tests::fits_under_the_list(text, 0.28), "{text}");
        }
    }

    #[test]
    fn a_voice_key_never_takes_one_already_used() {
        // F7 opening the menu: neither read from the file nor chosen in the menu.
        let f7 = 0x76;
        assert!(!free(f7, f7) && free(f7, crate::menu::F6));
        assert!(TAKEN.iter().all(|k| !free(*k, crate::menu::F6)));
        assert_eq!((next_key_beside(0x59, f7), next_key_beside(0x59, crate::menu::F6)), (0x77, f7));
        let round: Vec<u32> = (0..KEYS.len()).scan(N, |k, _| { *k = next_key_beside(*k, f7); Some(*k) }).collect();
        assert!(!round.contains(&f7) && round.contains(&N) && round.contains(&0x78), "{round:?}");
        // One not in the list, from the file, goes back to the first.
        assert_eq!(next_key_beside(0x39, f7), N);
    }

    #[test]
    fn only_the_newest_second_of_frames_goes_out_after_a_long_wait() {
        let few: Vec<News> = (0..5u8).map(|i| News::Frame(vec![i])).chain([News::NoMic]).collect();
        assert_eq!(newest(few.clone()).collect::<Vec<_>>(), few);
        let mut many: Vec<News> = (0..120u8).map(|i| News::Frame(vec![i])).collect();
        many.insert(3, News::Level(0.5));
        let kept: Vec<News> = newest(many).collect();
        assert_eq!(kept.len(), MOST_FRAMES + 1);
        assert_eq!((&kept[0], &kept[1], kept.last()), (&News::Level(0.5), &News::Frame(vec![70]), Some(&News::Frame(vec![119]))));
    }

    #[test]
    fn the_key_always_shows_a_sign_and_what_is_wrong() {
        let mut v = Voice::default();
        assert_eq!(v.sign(5000.0, true), None);
        v.since = Some(5000.0);
        let text = |v: &Voice, now: f64, alone: bool| v.sign(now, alone).unwrap().text.split(' ').next().unwrap();
        assert_eq!((text(&v, 5000.0, false), text(&v, 5000.0, true)), ("Opening", "Opening"));
        v.measured(5100.0, 0.0);
        assert_eq!((text(&v, 5200.0, false), text(&v, 5200.0, true)), ("Talking", "Microphone"));
        v.measured(7600.0, 0.0);
        assert_eq!((text(&v, 7600.0, false), text(&v, 7600.0, true)), ("Nothing", "Nothing"));
        v.measured(7700.0, 0.1);
        let s = v.sign(7700.0, false).unwrap();
        assert!(s.good && (s.level.unwrap() - 0.6).abs() < 0.01, "{s:?}");
        // A pause between words isn't told as a fault.
        v.measured(11_000.0, 0.0);
        assert_eq!((text(&v, 11_000.0, false), text(&v, 11_700.0, false)), ("Talking", "Opening"));
        v.no_mic = true;
        assert_eq!(text(&v, 11_000.0, false), "No");
        v.measured(11_100.0, 0.1);
        assert_eq!(text(&v, 11_100.0, false), "Talking");
        // Open to all that is said: a sign only while something goes out.
        (v.since, v.sent_at) = (None, 11_100.0);
        assert_eq!((v.sign(11_200.0, false).map(|s| s.good), v.sign(11_200.0, true), v.sign(11_500.0, false)), (Some(true), None, None));
    }

    #[test]
    fn who_is_alone_never_opens_a_microphone_and_odd_messages_do_nothing() {
        let set = Set { mode: Mode::Open, key: N, far: false, volume: 100 };
        let mut v = Voice::default();
        assert!(v.run(1.0, &set, ([0.0; 3], None), &[]).is_empty() && v.audio.is_none());
        for p in [&[TAG][..], &[TAG, 2, 0, 0, 0, 0, 1], &[TAG, FRAME, 0, 0, 0, 0], &[&[TAG, FRAME, 0, 0, 0, 0][..], &[1; 201]].concat()] {
            assert!(v.hear(1.0, 1, p, &set) && v.audio.is_none() && !v.speaks(1.0, 1), "{p:?}");
        }
        assert!(!v.hear(1.0, 1, &[1, 1], &set));
        assert!(v.hear(1.0, 1, &[TAG, FRAME, 0, 0, 0, 0, 9], &Set { mode: Mode::Off, ..set }) && v.audio.is_none());
        assert!(!v.press(N, &set) && v.press(N, &Set { mode: Mode::Hold, ..set }) && v.held);
    }
}
