//! The same song in both games: tells the guest which song of the station the host hears, and plays it there.
//!
//! Each game shuffles its stations by itself, so on the same station the two hear different songs, and moving about
//! within a song ([`crate::ambience`]) doesn't help. No function for scripts plays a given song. The game does it
//! itself when it loads a save (0x2460540): it looks the song up in the station's own lists, fills in a request and
//! puts it at the end of the station's queue. The same is done here, with the queue emptied first, as the game does
//! where it forces a song (0x2460C80). A song the station here doesn't have isn't found, and nothing happens then.
//!
//! After GotTwoApples (TideOPL, docs/research/radio) and FasterMP's radio.rs (https://github.com/traidy2222/FasterMP),
//! both GPL-3.0-or-later: the functions and what the request holds are their finds, compared here with the code of
//! this build of the game. Neither says it was heard to work in a running game, and nor has this been.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::arms::told;
use crate::world;

const TAG: [u8; 2] = [10, 3];
const LONG: usize = 2 + 4 * 4;
const TELL_MS: f64 = 1000.0;
const LEFT: f32 = 10.0;
const FRESH_MS: f64 = 3000.0;
const AGAIN_MS: f64 = 5000.0;
const TRIES: u32 = 3;
const ANY: u32 = 0xEBE2_3568;

const MANAGER: usize = 0xAB5_CDF8;
const STATION: usize = 0x9C_9040;
const TRACK: usize = 0x510_3000;
const CLOCK: usize = 0x51D_3C40;
const FIND: usize = 0x246_07A0;
const EMPTY: usize = 0x243_03A0;
const QUEUE: usize = 0x245_E150;
const REQUEST: usize = 0x9B_2EC0;
const SOUNDS: usize = 0x4DD_B100;
const LIST: usize = 0x4E7_E0F0;
const LIST_KIND: u64 = 0x1C;

const CODE: [(usize, &[u8]); 11] = [
    (0x4C0_8390, &[0x48, 0x8B, 0x05, 0x61, 0x4A, 0xF5, 0x05, 0x8B, 0x80, 0x64, 0x09, 0, 0, 0xC3]),
    (STATION, &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x81, 0xFA, 0x68, 0x35, 0xE2, 0xEB, 0x75, 0x30, 0x48, 0x8B, 0x05]),
    (TRACK, &[0xE9, 0x2B, 0, 0, 0, 0xCC, 0xCC, 0xCC]),
    (CLOCK, &[0xE9, 0x0B, 0, 0, 0, 0xCC, 0xCC, 0xCC]),
    (FIND, &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x4C, 0x89, 0xC6, 0xE8, 0xF3, 0, 0, 0, 0x48, 0x85, 0xC0]),
    (EMPTY, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8D, 0xB1, 0x58, 0x01, 0, 0, 0x48, 0x89]),
    (QUEUE, &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xD7, 0x48, 0x89, 0xCE]),
    (REQUEST, &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0xE8, 0x23, 0, 0, 0, 0xC5, 0xF8, 0x57]),
    (SOUNDS, &[0x48, 0x63, 0xC1, 0x48, 0x8D, 0x15, 0x96, 0x32, 0x87, 0x02, 0x48, 0x8B, 0x04, 0xC2, 0xC3, 0xCC]),
    (LIST, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x45, 0x31, 0xC9, 0x44, 0x89, 0xC7, 0x48, 0x89, 0xCB]),
    (0x246_05D7, &[0x49, 0x89, 0x5E, 0x18, 0xB9, 0x02, 0, 0, 0]),
];

const NUMBER: usize = 8;
const NAME: usize = 0x360;
const FROZEN: usize = 0x650;
const FROM: usize = 0x2F0;
const SONG: usize = 0x2F8;
const HASH: usize = 8;

static BROKE: AtomicBool = AtomicBool::new(false);

fn base() -> Option<usize> {
    static BASE: OnceLock<Option<usize>> = OnceLock::new();
    BASE.get_or_init(|| {
        let base = world::base()?;
        let other = CODE.iter().find(|(at, is)| world::code(base + at, is.len()).is_none_or(|b| b != *is));
        let Some((at, _)) = other else { return crate::safely::scripts_lock().map(|_| base) };
        told("radio: songs", &format!("not shared: the game's code at {at:X} isn't as expected"));
        None
    })
    .filter(|_| !BROKE.load(Relaxed))
}

#[repr(C, align(16))]
struct Request([u64; 10]);
const _: () = assert!(size_of::<Request>() == 0x50);

fn long(at: usize) -> Option<u64> {
    world::bytes(at, 8)?.try_into().ok().map(u64::from_le_bytes)
}
fn pointer(at: usize) -> Option<usize> {
    long(at).map(|p| p as usize).filter(|p| (0x1_0000..0x8000_0000_0000).contains(p))
}
fn hash_of(at: usize) -> Option<u32> {
    long(at + HASH).map(|h| h as u32).filter(|h| *h != 0)
}

/// Calls one of the game's functions. 0 is nothing found, `None` too, but then it broke.
///
/// # Safety
/// As [`crate::safely::call`]. Only with the scripts' lock held.
unsafe fn ask<const N: usize>(name: &'static str, at: usize, with: [u64; N]) -> Option<usize> {
    // SAFETY: by the caller.
    let got = unsafe { crate::safely::call(name, at, with) };
    if got.is_none() {
        BROKE.store(true, Relaxed);
    }
    got.map(|g| g as usize).filter(|g| *g != 0)
}

fn station(base: usize, name: u32) -> Option<usize> {
    if name == 0 || name == ANY {
        return None;
    }
    let manager = pointer(base + MANAGER)?;
    // SAFETY: compared in [`base`]; the manager is the game's own.
    let s = unsafe { ask("the radio's stations", base + STATION, [manager as u64, name.into()]) }?;
    (hash_of(pointer(s + NAME)?)? == name).then_some(s)
}

fn list_of(name: u32, label: u32) -> Option<u32> {
    let base = base()?;
    crate::safely::locked(|| {
        let s = station(base, name)?;
        // SAFETY: as above, for the station it just gave.
        let track = unsafe { ask("the radio's track", base + TRACK, [s as u64]) }?;
        (hash_of(pointer(track + SONG)?)? == label).then_some(())?;
        hash_of(pointer(track + FROM)?)
    })?
}

fn play(name: u32, list: u32, label: u32, at: f32) -> bool {
    let Some(base) = base() else { return false };
    let done = crate::safely::locked(|| {
        let s = station(base, name)?;
        if world::bytes(s + FROZEN, 1)? != [0] {
            return None;
        }
        // SAFETY: all of them compared in [`base`], and called as the game does at 0x2460540 and 0x2460C80, with what
        // it just gave. The hash and the request live until the calls are over; the game copies what it needs.
        unsafe {
            let song = ask("the radio's songs", base + FIND, [s as u64, list.into(), &raw const label as u64])?;
            let sounds = ask("the radio's sounds", base + SOUNDS, [2])?;
            let from = ask("the radio's lists", base + LIST, [sounds as u64, list.into(), LIST_KIND])?;
            let number = long(s + NUMBER)? as u16;
            let clock = ask("the radio's clock", base + CLOCK, [number.into()])?;
            let clock = Some(long(clock)?).filter(|c| f64::from_bits(*c).is_finite())?;
            let mut request = Request([0; 10]);
            ask("a radio request", base + REQUEST, [&raw mut request as u64])?;
            request.0[0] = clock;
            request.0[2] = from as u64;
            request.0[3] = song as u64;
            request.0[7] = f64::from(at).to_bits();
            ask("emptying the radio", base + EMPTY, [s as u64]);
            if BROKE.load(Relaxed) {
                return None;
            }
            ask("queueing a song", base + QUEUE, [s as u64, &raw mut request as u64])
        }
    });
    let done = done.flatten().is_some();
    told(if done { "radio: the friend's song is played" } else { "radio: the friend's song can't be played" },
        &format!("station {name:08X} list {list:08X} song {label:08X} from {at:.1} s"));
    done
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Told {
    time: u32,
    station: u32,
    list: u32,
    song: u32,
}

impl Told {
    fn encode(&self) -> Vec<u8> {
        let mut b = TAG.to_vec();
        [self.time, self.station, self.list, self.song].iter().for_each(|n| b.extend(n.to_le_bytes()));
        b
    }

    fn decode(b: &[u8]) -> Option<Told> {
        if b.len() != LONG || b[..2] != TAG {
            return None;
        }
        let n = |i: usize| u32::from_le_bytes([b[2 + i * 4], b[3 + i * 4], b[4 + i * 4], b[5 + i * 4]]);
        let t = Told { time: n(0), station: n(1), list: n(2), song: n(3) };
        (t.station != 0 && t.station != ANY && t.list != 0 && t.song != 0).then_some(t)
    }
}

#[derive(Default)]
pub struct Same {
    sent_at: Option<f64>,
    mine: Option<(u32, u32, Option<u32>)>,
    heard: Option<(f64, Told)>,
    tried: Option<(u32, f64, u32)>,
}

impl Same {
    pub fn outgoing(&mut self, now: f64, host: bool, station: u32, song: u32, left: f32) -> Option<Vec<u8>> {
        if !host || station == 0 || song == 0 || left.is_nan() || left < LEFT || self.sent_at.is_some_and(|t| now - t < TELL_MS) {
            return None;
        }
        self.sent_at = Some(now);
        let known = self.mine.filter(|m| (m.0, m.1) == (station, song)).and_then(|m| m.2);
        let list = known.or_else(|| list_of(station, song));
        self.mine = Some((station, song, list));
        Some(Told { time: now as u32, station, list: list?, song }.encode())
    }

    pub fn hear(&mut self, now: f64, packet: &[u8]) {
        let Some(t) = Told::decode(packet) else { return };
        if self.heard.is_none_or(|(_, h)| t.time > h.time || h.time - t.time >= 5000) {
            self.heard = Some((now, t));
        }
    }

    fn wants(&self, now: f64, station: u32, here: u32, theirs: u32) -> Option<Told> {
        let (at, t) = self.heard?;
        let right = now - at < FRESH_MS && t.station == station && t.song == theirs && t.song != here;
        let may = self.tried.is_none_or(|(song, when, times)| song != t.song || (now - when >= AGAIN_MS && times < TRIES));
        let calm = self.tried.is_none_or(|(_, when, _)| now - when >= AGAIN_MS);
        (right && may && calm).then_some(t)
    }

    pub fn follow(&mut self, now: f64, station: u32, here: u32, theirs: u32, at: f32) -> bool {
        let Some(t) = self.wants(now, station, here, theirs).filter(|_| at.is_finite() && at >= 0.0) else { return false };
        let times = self.tried.filter(|p| p.0 == t.song).map_or(0, |p| p.2) + 1;
        self.tried = Some((t.song, now, times));
        play(station, t.list, t.song, at)
    }

    pub fn status(&self) -> String {
        match (self.heard, self.tried) {
            (_, Some((song, _, times))) => format!("song {song:08X} tried {times}"),
            (Some((_, t)), None) => format!("song {:08X} heard of", t.song),
            _ => "-".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEIRS: Told = Told { time: 9000, station: 0xC93A_6878, list: 5, song: 0xA315_3694 };

    fn heard() -> Same {
        let mut s = Same::default();
        s.hear(0.0, &THEIRS.encode());
        s
    }

    #[test]
    fn what_is_told_survives_the_trip_and_bad_ones_are_refused() {
        let b = THEIRS.encode();
        assert_eq!((b.len(), Told::decode(&b)), (LONG, Some(THEIRS)));
        assert_eq!((Told::decode(&b[..LONG - 1]), Told::decode(&[&b[..], &[0]].concat())), (None, None));
        for bad in [Told { station: ANY, ..THEIRS }, Told { station: 0, ..THEIRS }, Told { list: 0, ..THEIRS }, Told { song: 0, ..THEIRS }] {
            assert_eq!(Told::decode(&bad.encode()), None);
        }
    }

    #[test]
    fn only_another_song_of_the_same_station_is_changed() {
        let s = heard();
        assert_eq!(s.wants(100.0, THEIRS.station, 1, THEIRS.song), Some(THEIRS));
        assert_eq!(s.wants(100.0, THEIRS.station, 0, THEIRS.song), Some(THEIRS));
        assert_eq!(s.wants(100.0, THEIRS.station, THEIRS.song, THEIRS.song), None);
        assert_eq!(s.wants(100.0, 7, 1, THEIRS.song), None);
        assert_eq!(s.wants(100.0, THEIRS.station, 1, 8), None);
        assert_eq!(s.wants(FRESH_MS, THEIRS.station, 1, THEIRS.song), None);
    }

    #[test]
    fn it_is_given_up_after_a_few_tries_and_begins_anew_with_the_next_song() {
        let mut s = heard();
        let mut now = 0.0;
        for n in 1..=TRIES {
            s.heard = Some((now, THEIRS));
            assert!(s.wants(now, THEIRS.station, 1, THEIRS.song).is_some());
            assert!(!s.follow(now, THEIRS.station, 1, THEIRS.song, 3.0));
            assert_eq!(s.tried, Some((THEIRS.song, now, n)));
            assert_eq!(s.wants(now + 1.0, THEIRS.station, 1, THEIRS.song), None);
            now += AGAIN_MS;
        }
        s.heard = Some((now, THEIRS));
        assert_eq!(s.wants(now, THEIRS.station, 1, THEIRS.song), None);
        let next = Told { song: 77, ..THEIRS };
        s.heard = Some((now, next));
        assert_eq!(s.wants(now, THEIRS.station, 1, 77), Some(next));
    }

    #[test]
    fn a_late_word_is_dropped_and_a_host_who_began_again_is_heard() {
        let mut s = heard();
        s.hear(1.0, &Told { time: 8000, song: 1, ..THEIRS }.encode());
        assert_eq!(s.heard, Some((0.0, THEIRS)));
        let anew = Told { time: 10, song: 1, ..THEIRS };
        s.hear(2.0, &anew.encode());
        assert_eq!(s.heard, Some((2.0, anew)));
    }

    #[test]
    fn a_guest_and_a_song_nearly_over_tell_nothing() {
        let mut s = Same::default();
        assert_eq!(s.outgoing(0.0, false, 1, 2, 60.0), None);
        assert_eq!(s.outgoing(0.0, true, 1, 2, LEFT - 1.0), None);
        assert_eq!(s.outgoing(0.0, true, 1, 2, f32::NAN), None);
        assert_eq!(s.sent_at, None);
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let mut s = Same::default();
        crate::state::shaken(&[THEIRS.encode()], |b| s.hear(0.0, b));
        assert!(s.heard.is_none_or(|(_, t)| t.station != 0 && t.list != 0 && t.song != 0));
    }
}
