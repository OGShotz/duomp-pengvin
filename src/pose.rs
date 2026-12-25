//! The body as the other game draws it: how each bone is turned, put on the friend's character here.
//!
//! Every animation ends as pose data: how some 80 of a body's 560 bones are turned under the one before them. The game
//! works out the rest from those (muscles, joints, clothes) and then builds the skeleton. The turns of a player's body
//! are sent, and written into the pose data of their character before both steps, so its own game does the rest.
//!
//! All of it is from FasterMP (pose.rs, GPL-3.0-or-later): the places in the game, how the bones an animation moves are
//! told from those that are worked out, and that the latter are never written, as bodies and shirts tear then. Ours
//! only shows people on foot, goes in and out softly, and reads the player's own body by checked copies.
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use crate::game::{self, Entity};
use crate::link::Id;
use crate::state::{self, State};
use crate::world;

pub const TAG: u8 = 62;
const POSE: u8 = 1;
/// The same of someone in the street, with their number before it: the host tells it of those nearest to a friend.
const STREET: u8 = 2;
const HEAD: usize = 2 + 4 + 8 + 2 + 4;
/// All of one message; the line takes some 1200.
const MOST: usize = 1000;
/// Every picture for one friend, every other for two. The host passes on what goes to more, so then it is less.
const EACH_MS: [f64; 3] = [14.0, 30.0, 45.0];
/// A message is shown bit by bit until the next is there, so the body would always be one behind. It goes this much
/// further instead, as the bones moved last, but never by more than this turn.
const AHEAD_MS: f32 = 40.0;
const AHEAD_MOST: f32 = 0.8;
/// So long after the game last drew a body this way it still counts as drawn so.
const DRAWN_MS: f64 = 100.0;
const OLD_MS: u128 = 400;
/// So long after the last message a body is still shown as it was sent, then it fades out: a friend whose game takes
/// 200 ms for a picture keeps it.
const FRESH_MS: u128 = 300;
/// What a message says is shown bit by bit over the time since the one before, at most this long (s): over the whole
/// of a frame of 200 ms too, not done after 150 and then still.
const MOST_GAP: f32 = 0.25;
const SOFT_MS: f64 = 200.0;
const MOST_BONES: usize = 4095;
/// Moved this much (metres) under its parent, a bone's place is sent too.
const SHIFTED: f32 = 0.005;

/// Of the street only the bones that move most of the body: the back, the limbs and the head, not each finger.
const STREET_TURNS: usize = 64;
const STREET_MS: f64 = 66.0;
const STREET_AT_ONCE: usize = 3;
/// In a longer frame than at 30 a second, more, so that as many go each second; but never more than this.
const STREET_MOST_AT_ONCE: usize = 9;
const FRAME_AT_30: f64 = 1000.0 / 30.0;
/// So many people in the street are heard of at most, whatever the other game sends: the host tells each friend of
/// at most nine at a time (and a few who take their place), so this is room enough for four times as many. The
/// oldest go first; the players' own bodies are never dropped for them.
const STREET_HEARD: usize = 64;

/// A player, or somebody in the street.
pub type Who = u32;
pub fn person(id: u16) -> Who { 0x1_0000 | u32::from(id) }

type Turn = [f32; 4];

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Bone {
    q: Turn,
    t: [f32; 4],
    s: [f32; 4],
}

fn mul(a: Turn, b: Turn) -> Turn {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}
fn back(q: Turn) -> Turn { [-q[0], -q[1], -q[2], q[3]] }
fn turned(q: Turn, v: [f32; 3]) -> [f32; 3] {
    let r = mul(mul(q, [v[0], v[1], v[2], 0.0]), back(q));
    [r[0], r[1], r[2]]
}
fn whole(q: Turn) -> Option<Turn> {
    let n = q.iter().map(|v| v * v).sum::<f32>();
    (0.8..1.2).contains(&n).then(|| q.map(|v| v / n.sqrt()))
}
fn between(a: Turn, b: Turn, t: f32) -> Turn {
    let side = if (0..4).map(|k| a[k] * b[k]).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
    let mix: Turn = std::array::from_fn(|k| a[k] * side * (1.0 - t) + b[k] * t);
    let n = mix.iter().map(|v| v * v).sum::<f32>().sqrt();
    if n > 0.001 { mix.map(|v| v / n) } else { b }
}

/// `to`, and on by `share` of the way from `was`. As it is for a turn too large to say which way it goes.
fn beyond(was: Turn, to: Turn, share: f32) -> Turn {
    let dot = (0..4).map(|k| was[k] * to[k]).sum::<f32>().abs().min(1.0);
    let far = 2.0 * dot.acos();
    if share <= 0.0 || far > AHEAD_MOST { to } else { between(was, to, 1.0 + share.min(AHEAD_MOST / far.max(0.001))) }
}

/// Three of the four numbers in 15 bits each; the largest follows from them.
fn pack(q: Turn) -> [u8; 6] {
    let big = (0..4).max_by(|&a, &b| q[a].abs().total_cmp(&q[b].abs())).unwrap_or(3);
    let sign = if q[big] < 0.0 { -1.0 } else { 1.0 };
    let mut bits = big as u64;
    for (k, i) in (0..4).filter(|&i| i != big).enumerate() {
        let v = (q[i] * sign * std::f32::consts::SQRT_2).clamp(-1.0, 1.0);
        bits |= (((v + 1.0) * 16383.0).round() as u64) << (2 + 15 * k);
    }
    let b = bits.to_le_bytes();
    [b[0], b[1], b[2], b[3], b[4], b[5]]
}
fn unpack(p: [u8; 6]) -> Turn {
    let bits = u64::from_le_bytes([p[0], p[1], p[2], p[3], p[4], p[5], 0, 0]);
    let big = (bits & 3) as usize;
    let (mut q, mut sum) = ([0.0f32; 4], 0.0);
    for (k, i) in (0..4).filter(|&i| i != big).enumerate() {
        q[i] = (((bits >> (2 + 15 * k)) & 0x7FFF) as f32 / 16383.0 - 1.0) / std::f32::consts::SQRT_2;
        sum += q[i] * q[i];
    }
    q[big] = (1.0 - sum).max(0.0).sqrt();
    q
}

/// Which body it is for: the model, how many bones everyone with it has, and a print of what hangs on what.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Rig {
    model: u64,
    shared: u16,
    print: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Pose {
    turns: Vec<Option<Turn>>,
    places: Vec<(u16, [f32; 3])>,
}

impl Pose {
    fn encode(&self, time: u32, rig: Rig) -> Vec<u8> {
        let mut b = Vec::with_capacity(MOST);
        b.extend([TAG, POSE]);
        b.extend(time.to_le_bytes());
        b.extend(rig.model.to_le_bytes());
        b.extend(rig.shared.to_le_bytes());
        b.extend(rig.print.to_le_bytes());
        let mut mask = vec![0u8; self.turns.len().div_ceil(8)];
        self.turns.iter().enumerate().filter(|(_, q)| q.is_some()).for_each(|(i, _)| mask[i / 8] |= 1 << (i % 8));
        b.extend(mask);
        self.turns.iter().flatten().for_each(|q| b.extend(pack(*q)));
        b.push(self.places.len() as u8);
        for (i, p) in &self.places {
            b.extend(i.to_le_bytes());
            p.iter().for_each(|v| b.extend(((v * 1000.0).clamp(-32_000.0, 32_000.0).round() as i16).to_le_bytes()));
        }
        b
    }

    fn decode(b: &[u8]) -> Option<(u32, Rig, Pose)> {
        let (head, rest) = b.split_at_checked(HEAD).filter(|_| b.len() <= MOST)?;
        let long = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let rig = Rig { model: u64::from(long(6)) | u64::from(long(10)) << 32, shared: u16::from_le_bytes([head[14], head[15]]), print: long(16) };
        let shared = usize::from(rig.shared);
        if head[..2] != [TAG, POSE] || !(4..=MOST_BONES).contains(&shared) {
            return None;
        }
        let (mask, mut rest) = rest.split_at_checked(shared.div_ceil(8))?;
        if shared % 8 != 0 && mask.last()? >> (shared % 8) != 0 {
            return None;
        }
        let mut turns = vec![None; shared];
        for (i, slot) in turns.iter_mut().enumerate().filter(|(i, _)| mask[i / 8] >> (i % 8) & 1 != 0) {
            let (q, after) = rest.split_first_chunk::<6>()?;
            rest = after;
            let q6 = unpack(*q);
            let odd = q6.iter().any(|v| v.abs() > q6[usize::from(q[0] & 3)].abs() + 0.01);
            if odd && i < 4 { return None }
            *slot = Some(q6).filter(|_| !odd);
        }
        let (n, rest) = rest.split_first()?;
        if rest.len() != usize::from(*n) * 8 || *n > 6 {
            return None;
        }
        let short = |c: &[u8], at: usize| i16::from_le_bytes([c[at], c[at + 1]]);
        let places: Vec<(u16, [f32; 3])> = rest.chunks_exact(8)
            .map(|c| (short(c, 0) as u16, std::array::from_fn(|k| f32::from(short(c, 2 + 2 * k)) / 1000.0))).collect();
        places.iter().all(|p| p.0 < rig.shared).then_some((long(2), rig, Pose { turns, places }))
    }

    fn turn(&self, from: &Pose, i: usize, t: f32) -> Option<Turn> {
        let to = (*self.turns.get(i)?)?;
        Some(from.turns.get(i).copied().flatten().map_or(to, |was| between(was, to, t)))
    }
    fn place(&self, from: &Pose, i: u16, t: f32) -> Option<[f32; 3]> {
        let find = |p: &Pose| p.places.iter().find(|p| p.0 == i).map(|p| p.1);
        let to = find(self)?;
        Some(find(from).map_or(to, |was| std::array::from_fn(|k| was[k] + (to[k] - was[k]) * t)))
    }
    /// Where it will be by `share` of the time that went by since `was`.
    fn ahead(&self, was: &Pose, share: f32) -> Pose {
        let turns = self.turns.iter().enumerate().map(|(i, q)| q.map(|q| was.turns.get(i).copied().flatten().map_or(q, |w| beyond(w, q, share)))).collect();
        Pose { turns, places: self.places.iter().filter_map(|p| Some((p.0, self.place(was, p.0, 1.0 + share)?))).collect() }
    }
    fn mixed(&self, from: &Pose, t: f32) -> Pose {
        Pose {
            turns: (0..self.turns.len()).map(|i| self.turn(from, i, t)).collect(),
            places: self.places.iter().filter_map(|p| Some((p.0, self.place(from, p.0, t)?))).collect(),
        }
    }
}

/// What the game's own steps have shown of a rig's bones.
struct Bones {
    /// Worked out by the game from the others: never sent, never written.
    driven: Vec<AtomicBool>,
    animated: Vec<AtomicBool>,
    seen: AtomicUsize,
}
/// A body has some six of these steps a frame, each for other bones.
const STEPS_TO_KNOW: usize = 60;

impl Bones {
    fn new(shared: usize) -> Bones {
        let none = || (0..shared).map(|_| AtomicBool::new(false)).collect();
        Bones { driven: none(), animated: none(), seen: AtomicUsize::new(0) }
    }
    // Acquire, with the Release in `learned`: what was learned before the count got there is seen with it.
    fn known(&self) -> bool { self.seen.load(Acquire) >= STEPS_TO_KNOW }
    fn is(all: &[AtomicBool], i: usize) -> bool { all.get(i).is_some_and(|b| b.load(Relaxed)) }
    fn moves(&self, i: usize) -> bool { !Self::is(&self.driven, i) && (i < 4 || Self::is(&self.animated, i)) }
}

static BONES: Mutex<Kept<Rig, Arc<Bones>>> = Mutex::new(Kept::new());
const MOST_RIGS: usize = 256;
fn bones_of(rig: Rig) -> Arc<Bones> {
    let mut all = BONES.lock().unwrap_or_else(|e| e.into_inner());
    all.get(rig, MOST_RIGS, || Arc::new(Bones::new(rig.shared.into())))
}

/// With people in the street in it as well, there are many: one's own is not to be among those forgotten. The first
/// to go is the one asked for longest ago, not the first ever learned: after an evening of other people one's own and
/// the friends', asked for each frame, would have gone again and again. Found by key and marked with when it was
/// asked for, as it is asked for a dozen times a frame: only one that is new looks through them all.
struct Kept<K, V> {
    all: BTreeMap<K, (u64, V)>,
    asked: u64,
}

impl<K: Ord + Copy, V: Clone> Kept<K, V> {
    const fn new() -> Self { Kept { all: BTreeMap::new(), asked: 0 } }

    fn get(&mut self, key: K, most: usize, new: impl FnOnce() -> V) -> V {
        self.asked += 1;
        if let Some(found) = self.all.get_mut(&key) {
            found.0 = self.asked;
            return found.1.clone();
        }
        if self.all.len() >= most
            && let Some(oldest) = self.all.iter().min_by_key(|(_, v)| v.0).map(|(k, _)| *k)
        {
            self.all.remove(&oldest);
        }
        let v = new();
        self.all.insert(key, (self.asked, v.clone()));
        v
    }
}

#[derive(Clone)]
struct Target {
    from: Arc<Pose>,
    to: Arc<Pose>,
    began: Instant,
    gap: f32,
    weight: f32,
    bones: Arc<Bones>,
    drawn: Arc<AtomicBool>,
}
impl Target {
    fn part(&self, now: Instant) -> f32 {
        (now.saturating_duration_since(self.began).as_secs_f32() / self.gap.max(0.001)).clamp(0.0, 1.0)
    }
}

type Known = HashMap<usize, (Arc<Bones>, Option<Target>)>;
/// By the address of a skeleton: whose bones are learned, and what they are to show. Made anew each frame.
static NOW: RwLock<Option<(Instant, Arc<Known>)>> = RwLock::new(None);
static ANY: AtomicBool = AtomicBool::new(false);
/// While the game's scripts stand still, bodies come and go without a word: nothing is written then.
const HELD_MS: u128 = 250;
static SHOWN: AtomicUsize = AtomicUsize::new(0);

fn known_of(skeleton: usize) -> Option<(Arc<Bones>, Option<Target>)> {
    if !ANY.load(Relaxed) {
        return None;
    }
    // One of the game's threads never waits here.
    let now = NOW.try_read().ok()?;
    let (at, known) = now.as_ref()?;
    known.get(&skeleton).filter(|_| at.elapsed().as_millis() < HELD_MS).cloned()
}

/// A skeleton's buffer, and how many bones it has in common with others of its model, and in all.
///
/// # Safety
/// It is one the game is working on.
unsafe fn shape(skeleton: usize) -> Option<(usize, usize, usize)> {
    // SAFETY: by the caller; laid out as title+4FB4F10 reads it.
    unsafe {
        let buffer = *(skeleton as *const usize);
        let shared = *((skeleton + 0x1D0) as *const u32) as usize;
        let n = *((skeleton + 0x1D8) as *const u32) as usize;
        (buffer != 0 && shared <= n && n < 4096).then_some((buffer, shared, n))
    }
}

/// Where a bone's turn and place are in the pose data, for those it has room for.
///
/// # Safety
/// `map` is the pose data's, and the skeleton has more than `i` bones.
unsafe fn slots(frame: usize, map: usize, i: usize) -> [Option<*mut Turn>; 2] {
    // SAFETY: by the caller; laid out as title+4DA5A80 reads it.
    let [t, q] = unsafe { ((map + 12 * i) as *const [u16; 2]).read_unaligned() };
    [q, t].map(|v| (v & 0x8000 == 0).then(|| (frame + 4 * usize::from(v)) as *mut Turn))
}

/// The first two carry the whole body and may be far off; of the others only a small shift is taken.
fn near_enough(i: usize, is: Turn, to: [f32; 3]) -> bool {
    if i < 2 {
        return to.iter().map(|v| v * v).sum::<f32>() <= 1.6 * 1.6;
    }
    let long = is[..3].iter().map(|v| v * v).sum::<f32>();
    let off = (0..3).map(|k| (to[k] - is[k]).powi(2)).sum::<f32>();
    long.is_finite() && off <= (0.15 * 0.15 * long).max(SHIFTED * SHIFTED)
}

/// # Safety
/// The skeleton, its pose data and its map are those the game is about to build it from.
unsafe fn write(skeleton: usize, frame: usize, map: usize, t: &Target) {
    let now = Instant::now();
    let (part, weight) = (t.part(now), t.weight);
    // SAFETY: by the caller.
    unsafe {
        let Some((_, shared, _)) = shape(skeleton).filter(|_| frame != 0 && map != 0) else { return };
        // One that is worked out, written before it is known as such, would never be known.
        if shared != t.to.turns.len() || shared != t.bones.driven.len() || !t.bones.known() || !(weight > 0.0) {
            return;
        }
        for i in (0..shared).filter(|i| t.bones.moves(*i)) {
            let (Some(q), Some(slot)) = (t.to.turn(&t.from, i, part), slots(frame, map, i)[0]) else { continue };
            let is = slot.read_unaligned();
            match whole(is) {
                Some(is) if weight < 1.0 => slot.write_unaligned(between(is, q, weight)),
                None if weight < 1.0 => {}
                _ => slot.write_unaligned(q),
            }
        }
        for (i, _) in &t.to.places {
            let n = usize::from(*i);
            let (true, Some(p), Some(slot)) = (t.bones.moves(n), t.to.place(&t.from, *i, part), slots(frame, map, n)[1]) else { continue };
            let is = slot.read_unaligned();
            if is[..3].iter().all(|v| v.is_finite()) && near_enough(n, is, p) {
                let [x, y, z] = std::array::from_fn(|k| is[k] + (p[k] - is[k]) * weight.min(1.0));
                slot.write_unaligned([x, y, z, 0.0]);
            }
        }
    }
    SHOWN.fetch_add(1, Relaxed);
    t.drawn.store(true, Relaxed);
}

const ENTRY: usize = 19;
/// Builds a skeleton from its pose data: `(skeleton, pose data, map, ..)`.
const BUILDS: usize = 0x4DA_5740;
const BUILDS_IS: [u8; ENTRY] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x28, 1, 0, 0];
/// Works out muscles, joints and clothes: `(job)`, with the pose data at +28h, the skeleton at [[+40h]+40h] and each
/// bone's places at [[+48h]]+20h.
const DRIVES: usize = 0x48B_3530;
const DRIVES_IS: [u8; ENTRY] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xC8, 0, 0, 0];
const SKELETON: usize = 0x4E2_58A0;
const SKELETON_IS: [u8; 8] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE];
static BUILD_ON: AtomicUsize = AtomicUsize::new(0);
static DRIVE_ON: AtomicUsize = AtomicUsize::new(0);

extern "win64" fn builds(skeleton: usize, frame: usize, map: usize, more: usize) -> usize {
    if let Some((_, Some(t))) = known_of(skeleton) {
        // Once more: for a body far off the step before is left out.
        // SAFETY: what the game builds it from in a moment.
        unsafe { write(skeleton, frame, map, &t) };
    }
    // SAFETY: the game's own function by way of its first bytes, set before this could be called.
    let on: extern "win64" fn(usize, usize, usize, usize) -> usize = unsafe { std::mem::transmute(BUILD_ON.load(Acquire)) };
    on(skeleton, frame, map, more)
}

extern "win64" fn drives(job: usize) -> usize {
    // SAFETY: as above.
    let on: extern "win64" fn(usize) -> usize = unsafe { std::mem::transmute(DRIVE_ON.load(Acquire)) };
    if !ANY.load(Relaxed) {
        return on(job);
    }
    // SAFETY: a job the game is running, read as it does itself.
    let parts = unsafe {
        let word = |at: usize| *(at as *const usize);
        let (frame, who, map) = (word(job + 0x28), word(job + 0x40), word(job + 0x48));
        if frame == 0 || who == 0 || map == 0 || word(map) == 0 { None } else { Some((word(who + 0x40), frame, word(map) + 0x20)) }
    };
    let Some((skeleton, frame, map)) = parts.filter(|p| p.0 != 0) else { return on(job) };
    let Some((bones, target)) = known_of(skeleton) else { return on(job) };
    if let Some(t) = &target {
        // SAFETY: the job's own.
        unsafe { write(skeleton, frame, map, t) };
    }
    // SAFETY: the job's own.
    unsafe { learned(skeleton, frame, map, &bones, || on(job)) }
}

/// Lets the game work the others out and sees which those are: empty before, and not after.
///
/// # Safety
/// As [`write`].
unsafe fn learned(skeleton: usize, frame: usize, map: usize, bones: &Bones, run: impl FnOnce() -> usize) -> usize {
    // SAFETY: by the caller.
    let Some((_, shared, _)) = (unsafe { shape(skeleton) }).filter(|s| s.1 == bones.driven.len()) else { return run() };
    // SAFETY: by the caller.
    let set = |i: usize| unsafe { slots(frame, map, i)[0].map(|p| p.cast::<u32>().read_unaligned() != u32::MAX) };
    // On the stack: this is one of the game's threads, which has nothing of ours.
    let mut before = [0u64; MOST_BONES / 64 + 1];
    (0..shared).filter(|i| set(*i) == Some(true)).for_each(|i| before[i / 64] |= 1 << (i % 64));
    let result = run();
    for i in (0..shared).filter(|i| set(*i) == Some(true)) {
        let was = before[i / 64] >> (i % 64) & 1 != 0;
        (if was { &bones.animated } else { &bones.driven })[i].store(true, Relaxed);
    }
    // Release: another thread that sees the count also sees the bones marked above (see `known`).
    bones.seen.fetch_add(1, Release);
    result
}

/// Puts the two hooks in, once. Whatever keeps them out is told, and poses stay as they were.
fn hooked() -> bool {
    static DONE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DONE.get_or_init(|| {
        let put = || -> Result<(), &'static str> {
            let base = world::base().ok_or("another build of the game")?;
            if world::bytes(base + SKELETON, 8).is_none_or(|b| b != SKELETON_IS) { return Err("other code at the look-up of a skeleton") }
            for (at, is, on, to) in [(DRIVES, &DRIVES_IS, &DRIVE_ON, drives as *const () as usize), (BUILDS, &BUILDS_IS, &BUILD_ON, builds as *const () as usize)] {
                if world::bytes(base + at, ENTRY).is_none_or(|b| b != is) { return Err("other code where bodies are built") }
                on.store(crate::patch::beginning(is, base + at + ENTRY).ok_or("no memory")?, Release);
                crate::patch::hook(base + at, is, to)?;
            }
            Ok(())
        };
        let done = put();
        crate::arms::told("body movements", done.err().unwrap_or("ready"));
        done.is_ok()
    })
}

fn skeleton_of(e: Entity) -> Option<usize> {
    let base = world::base()?;
    // Both in one: whoever is taken away in between would be looked up where nobody is any more.
    crate::safely::locked(|| {
        let object = world::place_of(e)?;
        // SAFETY: the game's own look-up, checked in `hooked`, for something it just gave; it only reads.
        unsafe { crate::safely::call("the look-up of a skeleton", base + SKELETON, [object as u64]) }
    })?.map(|s| s as usize).filter(|s| *s != 0)
}

/// A body as it is drawn, by checked copies: how each bone hangs on its parent, and how far each reaches.
struct Seen {
    hang: Arc<Hang>,
    parts: Vec<(Option<Turn>, [f32; 3])>,
}
/// What stays the same from picture to picture, and takes longest to find out.
struct Hang {
    table: usize,
    parents: Vec<Option<usize>>,
    print: u32,
    reach: Vec<f32>,
}

fn word(b: &[u8], at: usize) -> usize {
    b[at..at + 8].iter().rev().fold(0, |n, v| n << 8 | usize::from(*v))
}

/// `skeleton`: the body's, as [`skeleton_of`] found it this frame. It is looked up once a frame and used for both this
/// and the pose data's key, as each look-up takes the scripts' lock. `known`: the same body a moment ago.
fn look(skeleton: usize, known: Option<&Arc<Hang>>) -> Option<Seen> {
    let head = world::bytes(skeleton, 0x1DC)?;
    let half = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]) as usize;
    let (buffer, shared, n) = (word(&head, 0), half(0x1D0), half(0x1D8));
    if buffer == 0 || !(4..=n).contains(&shared) || n >= 4096 {
        return None;
    }
    let table = world::bytes(word(&head, 0x18).checked_add(0x40)?, 8).map(|b| word(&b, 0))?;
    let bones: Vec<Bone> = world::bytes(buffer + 48 * (n + 1), 48 * shared)?.chunks_exact(48).map(|c| {
        let f: [f32; 12] = std::array::from_fn(|i| f32::from_le_bytes([c[i * 4], c[i * 4 + 1], c[i * 4 + 2], c[i * 4 + 3]]));
        Bone { q: [f[0], f[1], f[2], f[3]], t: [f[4], f[5], f[6], f[7]], s: [f[8], f[9], f[10], f[11]] }
    }).collect();
    let hang = match known.filter(|h| h.table == table && h.parents.len() == shared) {
        Some(h) => h.clone(),
        None => {
            let parents: Vec<Option<usize>> = world::bytes(table, shared * 2)?.chunks_exact(2).enumerate()
                .map(|(i, c)| usize::try_from(i16::from_le_bytes([c[0], c[1]])).ok().filter(|p| *p < i)).collect();
            Arc::new(Hang { table, print: print(&parents), reach: reaches(&parents, &bones), parents })
        }
    };
    let parts = hangs(&hang.parents, &bones);
    parts[..4].iter().all(|p| p.0.is_some()).then_some(Seen { hang, parts })
}

fn hangs(parents: &[Option<usize>], bones: &[Bone]) -> Vec<(Option<Turn>, [f32; 3])> {
    parents.iter().zip(bones).map(|(p, b)| {
        let Some(up) = p.map(|p| &bones[p]) else { return (whole(b.q), [b.t[0], b.t[1], b.t[2]]) };
        let Some(q) = whole(up.q).map(back) else { return (None, [0.0; 3]) };
        let at = turned(q, std::array::from_fn(|k| b.t[k] - up.t[k]));
        (whole(mul(q, b.q)).filter(|_| at.iter().all(|v| v.is_finite())), at)
    }).collect()
}

fn reaches(parents: &[Option<usize>], bones: &[Bone]) -> Vec<f32> {
    let mut reach = vec![0.0f32; bones.len()];
    for (i, b) in bones.iter().enumerate() {
        let mut up = parents[i];
        for _ in 0..64 {
            let Some(p) = up else { break };
            let off = (0..3).map(|k| (b.t[k] - bones[p].t[k]).powi(2)).sum::<f32>().sqrt();
            if off.is_finite() { reach[p] = reach[p].max(off) }
            up = parents[p];
        }
    }
    reach
}

fn print(parents: &[Option<usize>]) -> u32 {
    let all = (parents.len() as u32).to_le_bytes().into_iter().chain(parents.iter().flat_map(|p| p.map_or(u16::MAX, |p| p as u16).to_le_bytes()));
    all.fold(0x811C_9DC5, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// What to send of a body: the turn of every bone an animation moves, as many as fit, those that move most of it
/// first; and the places of the first two and of a few that shift.
fn chosen(parts: &[(Option<Turn>, [f32; 3])], reach: &[f32], shifts: &[bool], bones: &Bones, most: usize) -> Pose {
    let mut places: Vec<usize> = (0..parts.len()).filter(|i| *i < 2 || shifts.get(*i) == Some(&true) && bones.moves(*i)).collect();
    let first = places.len().min(2);
    places[first..].sort_by(|a, b| reach[*b].total_cmp(&reach[*a]));
    places.truncate(6);
    let room = ((MOST - HEAD - parts.len().div_ceil(8) - 1 - 8 * places.len()) / 6).min(most);
    let mut turns: Vec<usize> = (0..parts.len()).filter(|i| parts[*i].0.is_some() && bones.moves(*i)).collect();
    if turns.len() > room {
        turns.sort_by(|a, b| (*b < 4).cmp(&(*a < 4)).then(reach[*b].total_cmp(&reach[*a])));
        turns.truncate(room);
    }
    let mut all = vec![None; parts.len()];
    turns.into_iter().for_each(|i| all[i] = parts[i].0);
    Pose { turns: all, places: places.into_iter().map(|i| (i as u16, parts[i].1)).collect() }
}

struct Theirs {
    time: u32,
    rig: Rig,
    from: Arc<Pose>,
    to: Arc<Pose>,
    /// As it was told, where `to` is a guess of what comes next.
    told: Arc<Pose>,
    at: Instant,
    gap: f32,
}

impl Theirs {
    /// Whether the body is still shown as sent: after that it fades out.
    fn fresh(&self) -> bool { self.at.elapsed().as_millis() < FRESH_MS }
}

/// Whose body this is here, and whether it may show what was sent for it now.
pub struct Shown {
    pub id: Who,
    pub body: Entity,
    pub may: bool,
}

/// Whether they live, and are both on foot or both in a vehicle: what is sent of one who sits is nothing for one who stands.
pub fn alike(f: &State, body: Entity, in_cars: bool) -> bool {
    fits(f, in_cars).is_some_and(|rides| rides == game::in_vehicle(body))
}
fn fits(f: &State, in_cars: bool) -> Option<bool> {
    let rides = f.flags & state::IN_VEHICLE != 0;
    (f.flags & state::DEAD == 0 && rides == f.ride.is_some() && (in_cars || !rides)).then_some(rides)
}

struct Soft {
    body: Entity,
    weight: f32,
    drawn: Arc<AtomicBool>,
    drawn_at: f64,
}

/// Somebody in this game's street whose body is told.
struct Walker {
    rig: Rig,
    hang: Arc<Hang>,
    sent_at: f64,
}

/// What to send: the player's own body, and those of people in the street by their number.
#[derive(Default)]
pub struct Told {
    pub own: Option<Vec<u8>>,
    pub street: Vec<(u16, Vec<u8>)>,
}

#[derive(Default)]
pub struct Poses {
    sent_at: f64,
    own: Option<(Entity, Rig, Arc<Hang>)>,
    rig_at: f64,
    before: Vec<[f32; 3]>,
    shifts: Vec<bool>,
    theirs: HashMap<Who, Theirs>,
    soft: HashMap<Who, Soft>,
    street: HashMap<Entity, Walker>,
    ran: f64,
    /// Of people in the street, what more is owed after the last longer frames than went in them.
    street_owed: f64,
    /// Kept a while, so that nothing is ever freed on one of the game's threads that still had it.
    old: VecDeque<(Instant, Arc<Known>)>,
    known_were: usize,
}

impl Poses {
    pub fn hear(&mut self, from: Id, p: &[u8]) -> bool {
        if p.first() != Some(&TAG) {
            return false;
        }
        let (who, told) = match p {
            [_, STREET, a, b, rest @ ..] => {
                let id = u16::from_le_bytes([*a, *b]);
                // Each game only speaks for the people it numbered itself.
                if !crate::cars::sides::is_from(id, from) { return true }
                (person(id), Pose::decode(&[&[TAG, POSE], rest].concat()))
            }
            _ => (Who::from(from), Pose::decode(p)),
        };
        let Some((time, rig, pose)) = told else { return true };
        // The clock read once, not once for each who is heard of.
        let (now, to) = (Instant::now(), Arc::new(pose));
        if self.theirs.len() > 24 { self.theirs.retain(|_, t| now.saturating_duration_since(t.at).as_millis() < OLD_MS) }
        let new = match self.theirs.get(&who).filter(|t| t.rig == rig && now.duration_since(t.at).as_millis() < OLD_MS) {
            Some(t) if time.wrapping_sub(t.time) as i32 <= 0 => return true,
            // It goes on from what is shown right now, not from what was to be shown in the end.
            Some(t) => {
                let gap = now.duration_since(t.at).as_secs_f32();
                let part = (gap / t.gap).clamp(0.0, 1.0);
                let shown = if part >= 1.0 { t.to.clone() } else { Arc::new(t.to.mixed(&t.from, part)) };
                let (gap, since) = (gap.clamp(0.014, MOST_GAP), time.wrapping_sub(t.time) as f32);
                let share = if since < 120.0 { (gap * 1000.0).min(AHEAD_MS) / since } else { 0.0 };
                Theirs { time, rig, from: shown, to: Arc::new(to.ahead(&t.told, share.min(2.0))), told: to, at: now, gap }
            }
            None => Theirs { time, rig, from: to.clone(), to: to.clone(), told: to, at: now, gap: 0.05 },
        };
        if who >= person(0) && !self.theirs.contains_key(&who) {
            while self.theirs.keys().filter(|w| **w >= person(0)).count() >= STREET_HEARD {
                let Some(oldest) = self.theirs.iter().filter(|(w, _)| **w >= person(0)).min_by_key(|(_, t)| t.at).map(|(w, _)| *w) else { break };
                self.theirs.remove(&oldest);
            }
        }
        self.theirs.insert(who, new);
        true
    }

    /// Whether the other game tells how this one moves.
    pub fn told_of(&self, who: Who) -> bool {
        self.theirs.get(&who).is_some_and(|t| t.at.elapsed().as_millis() < OLD_MS)
    }

    /// The bodies of `street`, those who waited longest first.
    fn street(&mut self, now: f64, gone: f64, time: u32, street: &[(u16, Entity)], known: &mut Known) -> Vec<(u16, Vec<u8>)> {
        self.street.retain(|e, _| street.iter().any(|s| s.1 == *e));
        let mut learned = false;
        let mut due: Vec<(f64, u16, Entity, Option<usize>, Arc<Bones>)> = Vec::new();
        for (id, e) in street {
            let new = !self.street.contains_key(e);
            // The first look takes longest: one in a frame.
            if new && std::mem::replace(&mut learned, true) { continue }
            let skeleton = skeleton_of(*e);
            if new {
                let Some(s) = skeleton.and_then(|k| look(k, None)) else { continue };
                let rig = Rig { model: game::model(*e), shared: s.parts.len() as u16, print: s.hang.print };
                self.street.insert(*e, Walker { rig, hang: s.hang, sent_at: f64::MIN });
            }
            let w = &self.street[e];
            let bones = bones_of(w.rig);
            if bones.known() && street_due(now - w.sent_at, gone) { due.push((w.sent_at, *id, *e, skeleton, bones.clone())) }
            if let Some(s) = skeleton { known.insert(s, (bones, None)); }
        }
        due.sort_by(|a, b| a.0.total_cmp(&b.0));
        due.truncate(street_at_once(&mut self.street_owed, gone, due.len()));
        due.into_iter().filter_map(|(_, id, e, skeleton, bones)| {
            let w = self.street.get_mut(&e)?;
            w.sent_at = now;
            let Some(s) = skeleton.and_then(|k| look(k, Some(&w.hang))).filter(|s| (s.parts.len() as u16, s.hang.print) == (w.rig.shared, w.rig.print)) else {
                self.street.remove(&e);
                return None;
            };
            let p = chosen(&s.parts, &s.hang.reach, &[], &bones, STREET_TURNS).encode(time, w.rig);
            Some((id, [&[TAG, STREET], &id.to_le_bytes()[..], &p[2..]].concat()))
        }).collect()
    }

    /// Once per frame. `own`: the player's body, if somebody is near enough to see it. `street`: whose bodies to tell.
    pub fn run(&mut self, now: f64, time: u32, own: Option<Entity>, all: &[Shown], street: &[(u16, Entity)]) -> Told {
        if own.is_none() && all.is_empty() && street.is_empty() || !hooked() {
            self.clear();
            return Told::default();
        }
        let gone = (now - std::mem::replace(&mut self.ran, now)).clamp(0.0, 100.0);
        let players = all.iter().filter(|a| a.id < person(0)).count();
        let each = EACH_MS[players.clamp(1, 3) - 1];
        // As many as the last frame had: made anew each frame, it is then made at once and not grown bit by bit.
        let mut known = Known::with_capacity(self.known_were);
        let mut out = Told { own: None, street: self.street(now, gone, time, street, &mut known) };
        if let Some(me) = own {
            let skeleton = skeleton_of(me);
            if self.own.as_ref().is_none_or(|o| o.0 != me) || now - self.rig_at > 2000.0 {
                self.rig_at = now;
                self.own = skeleton.and_then(|k| look(k, None)).map(|s| (me, Rig { model: game::model(me), shared: s.parts.len() as u16, print: s.hang.print }, s.hang));
            }
            if let Some((_, rig, hang)) = self.own.clone() {
                let bones = bones_of(rig);
                if now - self.sent_at >= each && bones.known() && let Some(s) = skeleton.and_then(|k| look(k, Some(&hang))).filter(|s| (s.parts.len() as u16, s.hang.print) == (rig.shared, rig.print)) {
                    self.sent_at = now;
                    self.watch(&s);
                    out.own = Some(chosen(&s.parts, &s.hang.reach, &self.shifts, &bones, usize::MAX).encode(time, rig));
                }
                if let Some(s) = skeleton { known.insert(s, (bones, None)); }
            }
        }
        self.soft.retain(|id, s| all.iter().any(|a| a.id == *id && a.body == s.body));
        for a in all {
            let Some(t) = self.theirs.get(&a.id).filter(|t| t.at.elapsed().as_millis() < OLD_MS) else {
                self.soft.remove(&a.id);
                continue;
            };
            let step = (gone / SOFT_MS) as f32;
            let soft = self.soft.entry(a.id).or_insert_with(|| Soft { body: a.body, weight: 0.0, drawn: Arc::default(), drawn_at: f64::MIN });
            if soft.drawn.swap(false, Relaxed) { soft.drawn_at = now }
            let weight = &mut soft.weight;
            *weight = (*weight + if a.may && t.fresh() { step } else { -step }).clamp(0.0, 1.0);
            if game::model(a.body) != t.rig.model { continue }
            let Some(s) = skeleton_of(a.body) else { continue };
            // The same model with other bones isn't written to.
            if world::read::<1>(s + 0x1D0).is_none_or(|n| n[0] != u32::from(t.rig.shared)) { continue }
            let bones = bones_of(t.rig);
            let target = (*weight > 0.0).then(|| Target { from: t.from.clone(), to: t.to.clone(), began: t.at, gap: t.gap, weight: *weight, bones: bones.clone(), drawn: soft.drawn.clone() });
            known.insert(s, (bones, target));
        }
        ANY.store(!known.is_empty(), Relaxed);
        self.known_were = known.len();
        self.now(Some((Instant::now(), Arc::new(known))));
        out
    }

    fn now(&mut self, known: Option<(Instant, Arc<Known>)>) {
        while self.old.front().is_some_and(|o| o.0.elapsed().as_secs() >= 2) { self.old.pop_front(); }
        let was = std::mem::replace(&mut *NOW.write().unwrap_or_else(|e| e.into_inner()), known);
        self.old.extend(was.map(|w| (Instant::now(), w.1)));
    }

    fn watch(&mut self, s: &Seen) {
        if self.before.len() != s.parts.len() {
            self.shifts = vec![false; s.parts.len()];
        } else {
            for (i, (was, is)) in self.before.iter().zip(&s.parts).enumerate() {
                self.shifts[i] |= crate::motion::distance(*was, is.1) > SHIFTED;
            }
        }
        self.before = s.parts.iter().map(|p| p.1).collect();
    }

    /// Whether the game draws them wholly as they are over there: then their legs go with the way they really went.
    pub fn whole(&self, now: f64, id: Who) -> bool {
        self.soft.get(&id).is_some_and(|s| s.weight >= 1.0 && now - s.drawn_at < DRAWN_MS)
    }

    pub fn clear(&mut self) {
        if ANY.swap(false, Relaxed) {
            self.now(None);
        }
        self.soft.clear();
        self.street.clear();
    }

    pub fn line(&self) -> String {
        let bones = self.own.as_ref().map(|o| bones_of(o.1));
        let count = |f: fn(&Bones) -> &Vec<AtomicBool>| bones.as_ref().map_or(0, |b| f(b).iter().filter(|b| b.load(Relaxed)).count());
        format!("poses: own bones {} moved {} worked out {}, heard of {}, shown {}", self.own.as_ref().map_or(0, |o| o.1.shared), count(|b| &b.animated), count(|b| &b.driven),
            self.theirs.len(), SHOWN.load(Relaxed))
    }
}

/// How many of the `due` people in the street are told of in a frame of `gone` ms: three at 30 frames a second and
/// quicker, and in longer frames as many a second as then. What isn't told is owed to the next longer frame, up to as
/// many as a frame at 30 a second tells of.
fn street_at_once(owed: &mut f64, gone: f64, due: usize) -> usize {
    if gone <= FRAME_AT_30 {
        *owed = 0.0;
        return STREET_AT_ONCE.min(due);
    }
    let want = *owed + STREET_AT_ONCE as f64 * gone / FRAME_AT_30;
    let n = (want.floor() as usize).clamp(STREET_AT_ONCE, STREET_MOST_AT_ONCE).min(due);
    *owed = (want - n as f64).max(0.0).min(STREET_AT_ONCE as f64);
    n
}

/// Whether one in the street told of `since` ms ago is told of again in a frame of `gone` ms. In a longer frame than at
/// 30 a second it may be twice as much sooner, or in frames of some 60 ms, a little longer and shorter, each would be
/// told of only every other frame. How many go then is still kept by `street_at_once`.
fn street_due(since: f64, gone: f64) -> bool {
    since >= STREET_MS - 2.0 * (gone - FRAME_AT_30).max(0.0)
}

/// Twice in a row the game ended soon after the first body was shown: then they are switched off. Kept in a small file
/// that is there only for the first minutes.
/// The same for the icons on the map, and for what is put into hands.
pub struct Trial(std::path::PathBuf, bool, Option<f64>, f64);
impl Trial {
    const LONG_MS: f64 = 120_000.0;
    pub fn new(dir: &std::path::Path, what: &str) -> Trial { Trial(dir.join(format!("{what}-tried.txt")), false, None, Self::LONG_MS) }
    pub fn for_ms(self, ms: f64) -> Trial { Trial(self.0, self.1, self.2, ms) }
    fn times(&self) -> u32 { std::fs::read_to_string(&self.0).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0) }
    /// At the start: whether they went wrong twice. It is forgotten then, so they can be switched on again.
    pub fn failed(&self) -> bool {
        let failed = self.times() >= 2;
        if failed { let _ = std::fs::remove_file(&self.0); }
        failed
    }
    /// `begins`: it is done for the first time right after this, so the file is there before anything can go wrong.
    pub fn watch(&mut self, now: f64, begins: bool) {
        if begins { self.2.get_or_insert(now); }
        match self.2 {
            Some(t) if !self.1 && now - t < self.3 => {
                let _ = std::fs::write(&self.0, (self.times() + 1).to_string());
                self.1 = true;
            }
            Some(t) if self.1 && now - t >= self.3 => self.fine(),
            _ => {}
        }
    }
    pub fn fine(&mut self) {
        if std::mem::take(&mut self.1) { let _ = std::fs::remove_file(&self.0); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(axis: usize, angle: f32) -> Turn {
        let mut q = [0.0, 0.0, 0.0, (angle / 2.0).cos()];
        q[axis] = (angle / 2.0).sin();
        q
    }
    fn alike(a: Turn, b: Turn) -> bool { (0..4).map(|k| a[k] * b[k]).sum::<f32>().abs() > 0.99999 }

    #[test]
    fn a_pose_survives_the_trip_and_bad_ones_are_refused() {
        let rig = Rig { model: 0x0D7B_1140_0000_0001, shared: 563, print: 0xABCD_EF01 };
        let turns: Vec<Option<Turn>> = (0..563).map(|i| (i < 4 || i % 7 == 0).then(|| about(i % 3, i as f32 * 0.37 - 3.0))).collect();
        let pose = Pose { turns, places: vec![(0, [0.0, 0.1, -0.95]), (1, [0.0; 3]), (77, [0.034, -0.2, 0.001])] };
        let b = pose.encode(9, rig);
        assert!(b.len() < 700, "{}", b.len());
        let (time, r, got) = Pose::decode(&b).unwrap();
        assert_eq!((time, r, got.places.len()), (9, rig, 3));
        assert!(pose.turns.iter().zip(&got.turns).all(|(a, b)| match (a, b) { (Some(a), Some(b)) => alike(*a, *b), (None, None) => true, _ => false }));
        assert!(pose.places.iter().zip(&got.places).all(|(a, b)| a.0 == b.0 && crate::motion::distance(a.1, b.1) < 0.001));
        assert!((0..b.len()).all(|n| Pose::decode(&b[..n]).is_none()) && Pose::decode(&[&b[..], &[0]].concat()).is_none());
        let mut seed = 5u32;
        for _ in 0..3000 {
            let mut c = b.clone();
            for _ in 0..3 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = seed as usize / 7 % c.len();
                c[at] = (seed >> 24) as u8;
            }
            if let Some((_, r, p)) = Pose::decode(&c) {
                assert!(p.turns.len() == usize::from(r.shared) && p.turns.iter().flatten().all(|q| whole(*q).is_some()) && p.places.iter().all(|p| p.0 < r.shared));
            }
        }
    }

    #[test]
    fn how_bones_hang_puts_them_together_again() {
        let parents = [None, Some(0), Some(1), Some(1), Some(3)];
        let own = [(about(2, 0.4), [0.0, 0.0, 1.0]), (about(0, 0.2), [0.0, 0.1, 0.0]), (about(1, -0.7), [0.2, 0.0, 0.3]), (about(1, 0.9), [-0.2, 0.0, 0.3]), (about(0, 1.5), [0.0, 0.0, -0.4])];
        let mut bones: Vec<Bone> = Vec::new();
        for (p, (q, t)) in parents.iter().zip(own) {
            let (uq, ut) = p.map_or(([0.0, 0.0, 0.0, 1.0], [0.0; 4]), |p: usize| (bones[p].q, bones[p].t));
            let at = turned(uq, t);
            bones.push(Bone { q: mul(uq, q), t: [ut[0] + at[0], ut[1] + at[1], ut[2] + at[2], 0.0], s: [1.0; 4] });
        }
        let (parts, reach) = (hangs(&parents, &bones), reaches(&parents, &bones));
        for (p, (q, t)) in parts.iter().zip(own) {
            assert!(alike(p.0.unwrap(), q) && crate::motion::distance(p.1, t) < 1e-5, "{p:?} {t:?}");
        }
        assert!(reach[0] > reach[3] && reach[3] > 0.39 && reach[4] == 0.0);
        assert_ne!(print(&parents), print(&[None, Some(0), Some(1), Some(2), Some(3)]));
    }

    #[test]
    fn a_body_is_read_from_the_skeleton_it_was_looked_up_by() {
        let parents = [None, Some(0), Some(1), Some(1), Some(3)];
        let at = |q: Turn, t: [f32; 3]| Bone { q, t: [t[0], t[1], t[2], 0.0], s: [1.0; 4] };
        let bones = [at(about(2, 0.4), [0.0, 0.0, 1.0]), at(about(0, 0.2), [0.0, 0.1, 1.0]), at(about(1, -0.7), [0.2, 0.1, 1.3]), at(about(1, 0.9), [-0.2, 0.1, 1.3]), at(about(0, 1.5), [-0.2, 0.1, 0.9])];
        // Laid out as `look` reads it: the bones after n + 1 others in the buffer, what hangs on what in a table.
        let mut buffer = vec![at([0.0; 4], [0.0; 3]); 6];
        buffer.extend(bones);
        let table: Vec<i16> = parents.map(|p| p.map_or(-1, |p: usize| p as i16)).to_vec();
        let mut holds = vec![0u64; 9];
        holds[8] = table.as_ptr() as u64;
        let mut skeleton = vec![0u64; 0x1E0 / 8];
        (skeleton[0], skeleton[0x18 / 8], skeleton[0x1D0 / 8], skeleton[0x1D8 / 8]) = (buffer.as_ptr() as u64, holds.as_ptr() as u64, 5, 5);
        let s = look(skeleton.as_ptr() as usize, None).expect("a body");
        assert_eq!((&s.hang.parents[..], s.hang.print), (&parents[..], print(&parents)));
        assert!(s.parts.iter().zip(hangs(&parents, &bones)).all(|(a, b)| a.0.zip(b.0).is_some_and(|(a, b)| alike(a, b)) && crate::motion::distance(a.1, b.1) < 1e-5));
        // The same body a moment later keeps what hangs on what; another table is another body.
        assert!(Arc::ptr_eq(&look(skeleton.as_ptr() as usize, Some(&s.hang)).unwrap().hang, &s.hang));
        let other = table.clone();
        holds[8] = other.as_ptr() as u64;
        assert!(!Arc::ptr_eq(&look(skeleton.as_ptr() as usize, Some(&s.hang)).unwrap().hang, &s.hang));
        skeleton[0] = 0;
        assert!(look(skeleton.as_ptr() as usize, Some(&s.hang)).is_none(), "no buffer");
    }

    /// A body as the game has it while it builds one: five bones in its pose data, the last worked out by it.
    struct Pretend {
        skeleton: Vec<u64>,
        frame: Vec<Turn>,
        map: Vec<u16>,
        _buffer: Vec<u64>,
    }
    fn pretend() -> Pretend {
        let buffer = vec![0u64; 8];
        let mut skeleton = vec![0u64; 0x200 / 8];
        skeleton[0] = buffer.as_ptr() as u64;
        (skeleton[0x1D0 / 8], skeleton[0x1D8 / 8]) = (5, 5);
        // Turns in the even places, places in the odd ones; the third bone has room for none.
        let map = (0..5u16).flat_map(|i| [(i * 2 + 1) * 4, i * 2 * 4, 0, 0, 0, 0].map(|v| if i == 2 { 0x8000 } else { v })).collect();
        let mut frame = vec![[0.0, 0.0, 0.0, 1.0]; 10];
        frame[8] = [f32::from_bits(u32::MAX); 4];
        (0..5).for_each(|i| frame[i * 2 + 1] = [0.1, 0.0, 0.0, 0.0]);
        Pretend { skeleton, frame, map, _buffer: buffer }
    }

    #[test]
    fn only_what_an_animation_moves_is_written_and_only_once_that_is_known() {
        let mut p = pretend();
        let bones = Arc::new(Bones::new(5));
        let (s, f, m) = (p.skeleton.as_ptr() as usize, p.frame.as_mut_ptr() as usize, p.map.as_ptr() as usize);
        let to = Arc::new(Pose { turns: vec![Some(about(0, 1.0)); 5], places: vec![(0, [0.0, 0.2, -1.0]), (3, [9.0, 0.0, 0.0])] });
        let t = |weight: f32| Target { from: to.clone(), to: to.clone(), began: Instant::now(), gap: 0.05, weight, bones: bones.clone(), drawn: Arc::default() };
        let none = [0.0, 0.0, 0.0, 1.0];
        let frame = |i: usize| unsafe { ((f + i * 16) as *const Turn).read_volatile() };
        let reset = || unsafe { ((f + 8 * 16) as *mut Turn).write_volatile([f32::from_bits(u32::MAX); 4]) };
        // SAFETY: the pretend body above.
        unsafe {
            write(s, f, m, &t(1.0));
            assert_eq!(frame(0), none, "nothing before it is known");
            for _ in 0..STEPS_TO_KNOW {
                reset();
                assert_eq!(learned(s, f, m, &bones, || { ((f + 8 * 16) as *mut Turn).write_volatile(none); 7 }), 7);
            }
            assert!(bones.known() && !bones.moves(4) && bones.moves(3));
            write(s, f, m, &t(0.5));
            assert!(alike(frame(0), about(0, 0.5)), "half way: {:?}", frame(0));
            write(s, f, m, &t(1.0));
        }
        assert!(alike(frame(0), about(0, 1.0)) && alike(frame(6), about(0, 1.0)) && frame(8) == none, "the last is worked out");
        assert_eq!((frame(1), frame(7)), ([0.0, 0.2, -1.0, 0.0], [0.1, 0.0, 0.0, 0.0]), "nine metres off is no place for a bone");
        assert_eq!(frame(4), none, "one without room");
        // Another body at the same address.
        p.skeleton[0x1D0 / 8] = 4;
        unsafe { write(p.skeleton.as_ptr() as usize, f, m, &Target { to: Arc::new(Pose { turns: vec![Some(none); 5], places: vec![] }), ..t(1.0) }) };
        assert!(alike(frame(0), about(0, 1.0)));
    }

    #[test]
    fn a_body_goes_on_as_it_moved_but_no_large_turn_is_guessed() {
        let pose = |angle: f32| Pose { turns: vec![Some(about(2, angle)), None], places: vec![(0, [angle, 0.0, 0.0])] };
        let next = pose(0.3).ahead(&pose(0.2), 1.0);
        assert!(alike(next.turns[0].unwrap(), about(2, 0.4)) && next.turns[1].is_none() && (next.places[0].1[0] - 0.4).abs() < 1e-5, "{next:?}");
        assert!(alike(pose(1.5).ahead(&pose(0.2), 1.0).turns[0].unwrap(), about(2, 1.5)));
        assert!(alike(pose(0.3).ahead(&pose(0.3), 2.0).turns[0].unwrap(), about(2, 0.3)));
        // One leg of a runner, told of 60 times a second: how far off it is as the next message comes.
        let leg = |ms: f32| 0.7 * (ms * 0.01).sin();
        let off = |share: f32| (0..60).map(|i| i as f32 * 16.0).map(|t| {
            let shown = pose(leg(t + 16.0)).ahead(&pose(leg(t)), share).turns[0].unwrap();
            (2.0 * shown[2].atan2(shown[3]) - leg(t + 32.0)).abs()
        }).fold(0.0, f32::max);
        assert!(off(1.0) < off(0.0) * 0.3, "{} then {}", off(0.0), off(1.0));
    }

    #[test]
    fn people_in_the_street_are_only_heard_of_from_whoever_numbered_them() {
        let rig = Rig { model: 1, shared: 4, print: 2 };
        let told = Pose { turns: vec![Some(about(2, 1.0)); 4], places: vec![(0, [0.0; 3])] }.encode(100, rig);
        let mut n = 0;
        let id = crate::cars::sides::next_number(0, &mut n, |_| false);
        let p = [&[TAG, STREET], &id.to_le_bytes()[..], &told[2..]].concat();
        let mut all = Poses::default();
        assert!(all.hear(1, &p) && !all.told_of(person(id)), "not theirs");
        assert!(all.hear(0, &p) && all.told_of(person(id)) && !all.told_of(0));
        assert!(all.hear(0, &told) && all.told_of(0));
        for cut in 1..p.len() { assert!(all.hear(0, &p[..cut])) }
        assert_eq!(all.theirs.len(), 2);
    }

    #[test]
    fn however_many_in_the_street_are_told_of_only_the_newest_are_kept_and_a_friend_always() {
        let rig = Rig { model: 1, shared: 4, print: 2 };
        let say = |time: u32| Pose { turns: vec![Some(about(2, 1.0)); 4], places: vec![(0, [0.0; 3])] }.encode(time, rig);
        let street = |id: u16, time: u32| [&[TAG, STREET], &id.to_le_bytes()[..], &say(time)[2..]].concat();
        let mut p = Poses::default();
        assert!(p.hear(1, &say(100)) && p.told_of(1));
        // Numbered by the host, each a little later than the one before, so which is oldest is never a tie.
        let base = Instant::now();
        for id in 1..=200u16 {
            assert!(p.hear(0, &street(id, 100)));
            p.theirs.get_mut(&person(id)).unwrap().at = base.checked_sub(std::time::Duration::from_micros(u64::from(1000 - id))).unwrap();
            assert!(p.theirs.len() <= STREET_HEARD + 1);
        }
        let kept = |p: &Poses| { let mut k: Vec<Who> = p.theirs.keys().copied().collect(); k.sort(); k };
        let newest: Vec<Who> = std::iter::once(1).chain((137..=200).map(person)).collect();
        assert_eq!(kept(&p), newest, "the oldest in the street went, the friend stayed");
        // One already heard of goes on without anyone else going.
        assert!(p.hear(0, &street(137, 101)));
        assert_eq!((kept(&p), p.theirs[&person(137)].time), (newest, 101));
    }

    #[test]
    fn who_sits_is_only_shown_so_on_one_who_sits() {
        let f = |flags: u8, rides: bool| State { flags, ride: rides.then(crate::state::Ride::default), ..State::default() };
        let all = [f(0, false), f(state::IN_VEHICLE, true), f(state::IN_VEHICLE, false), f(0, true), f(state::DEAD, false)];
        assert_eq!(all.each_ref().map(|f| fits(f, true)), [Some(false), Some(true), None, None, None]);
        assert_eq!(all.each_ref().map(|f| fits(f, false)), [Some(false), None, None, None, None]);
    }

    #[test]
    fn it_goes_on_from_what_is_shown_and_old_ones_are_dropped() {
        let rig = Rig { model: 1, shared: 4, print: 2 };
        let say = |time: u32, angle: f32| Pose { turns: vec![Some(about(2, angle)); 4], places: vec![(0, [0.0; 3])] }.encode(time, rig);
        let mut p = Poses::default();
        assert!(p.hear(1, &say(100, 0.0)) && p.hear(1, &say(90, 3.0)) && p.hear(1, &say(100, 3.0)) && !p.hear(1, &[1, 2]));
        assert!(alike(p.theirs[&1].to.turns[0].unwrap(), about(2, 0.0)));
        std::thread::sleep(std::time::Duration::from_millis(30));
        p.hear(1, &say(130, 1.0));
        p.hear(1, &say(135, 2.0));
        let t = &p.theirs[&1];
        assert!(alike(t.told.turns[0].unwrap(), about(2, 2.0)) && !alike(t.from.turns[0].unwrap(), about(2, 1.0)), "{:?}", t.from);
        // After a restart of their game the clock begins anew.
        p.theirs.get_mut(&1).unwrap().at = Instant::now().checked_sub(std::time::Duration::from_secs(1)).unwrap();
        p.hear(1, &say(5, 0.5));
        assert_eq!(p.theirs[&1].time, 5);
    }

    #[test]
    fn a_friend_whose_game_takes_a_fifth_of_a_second_for_a_picture_is_shown_over_all_of_it_and_never_fades() {
        let rig = Rig { model: 1, shared: 4, print: 2 };
        let say = |time: u32, angle: f32| Pose { turns: vec![Some(about(2, angle)); 4], places: vec![(0, [0.0; 3])] }.encode(time, rig);
        let mut p = Poses::default();
        let back = |p: &mut Poses, ms: u64| p.theirs.get_mut(&1).unwrap().at = Instant::now().checked_sub(std::time::Duration::from_millis(ms)).unwrap();
        p.hear(1, &say(1000, 0.0));
        for n in 1..5u32 {
            back(&mut p, 210);
            assert!(p.theirs[&1].fresh() && p.told_of(1));
            p.hear(1, &say(1000 + n * 210, n as f32 * 0.1));
            // Shown bit by bit over the whole 210 ms till the next.
            assert!((0.205..=MOST_GAP).contains(&p.theirs[&1].gap), "{}", p.theirs[&1].gap);
        }
        // Once nothing came for longer than a slow frame, it fades out; a while later it is forgotten.
        back(&mut p, 320);
        assert!(!p.theirs[&1].fresh() && p.told_of(1));
        back(&mut p, 450);
        assert!(!p.told_of(1));
        // At 30 frames a second and quicker nothing changed: a message after 33 ms is shown over those 33 ms.
        p.hear(1, &say(5000, 0.0));
        back(&mut p, 33);
        p.hear(1, &say(5033, 0.1));
        assert!((0.033..0.06).contains(&p.theirs[&1].gap), "{}", p.theirs[&1].gap);
    }

    #[test]
    fn a_host_with_a_slow_game_tells_of_as_many_in_the_street_each_second() {
        // Six people near, each told of every 66 ms at most (a little sooner in a long frame), those who waited longest
        // first: as in `Poses::street`.
        let sent = |frame_ms: f64, jitter: f64| {
            let (mut at, mut owed, mut count, mut now) = ([f64::MIN; 6], 0.0, 0, 0.0);
            for i in 0..600 {
                let gone = frame_ms + if i % 2 == 0 { jitter } else { -jitter };
                now += gone;
                let mut due: Vec<usize> = (0..6).filter(|k| street_due(now - at[*k], gone)).collect();
                due.sort_by(|a, b| at[*a].total_cmp(&at[*b]));
                due.truncate(street_at_once(&mut owed, gone.clamp(0.0, 100.0), due.len()));
                due.iter().for_each(|k| at[*k] = now);
                count += due.len();
            }
            count as f64 / (now / 1000.0)
        };
        let at_30 = sent(FRAME_AT_30, 0.0);
        assert!((85.0..=91.0).contains(&at_30), "{at_30}");
        for (ms, jitter) in [(1000.0 / 15.0, 0.0), (1000.0 / 15.0, 4.0), (1000.0 / 15.0, 12.0), (50.0, 3.0), (1000.0 / 20.0, 0.0), (45.0, 0.0), (100.0, 10.0)] {
            let slow = sent(ms, jitter);
            // At ten frames a second each of the six is told of in each frame, and that is all there is.
            let most = at_30.min(6000.0 / ms);
            assert!((slow - most).abs() <= most * 0.05, "{slow} a second at {ms} ms, {at_30} at 30 frames a second");
        }
        // Between 30 and 22 frames a second each is told of every other frame, three at most in one, as before.
        for ms in [35.0, 1000.0 / 25.0, 43.0] {
            let slow = sent(ms, 1.0);
            assert!(slow >= 3000.0 / ms * 0.97 && slow <= at_30 * 1.05, "{slow} a second at {ms} ms");
        }
        // At 30 frames a second and quicker, three in each frame as ever, and never more than nine.
        let mut owed = 0.0;
        assert!([33.3, 16.0, 1000.0 / 30.0, 5.0, 0.0].iter().all(|ms| street_at_once(&mut owed, *ms, 20) == STREET_AT_ONCE));
        assert_eq!((street_at_once(&mut owed, 70.0, 20), street_at_once(&mut owed, 30.0, 2)), (6, 2));
        assert!((0..20).all(|_| street_at_once(&mut owed, 100.0, 20) == STREET_MOST_AT_ONCE));
        assert_eq!(street_at_once(&mut owed, f64::NAN, 20), STREET_AT_ONCE);
        assert!(!street_due(50.0, 33.3) && street_due(66.0, 16.0) && !street_due(65.9, 1000.0 / 30.0) && street_due(47.0, 1000.0 / 20.0));
    }

    #[test]
    fn what_is_asked_for_each_frame_is_never_forgotten_however_many_others_come() {
        let mut all: Kept<u32, u32> = Kept::new();
        let made = std::cell::Cell::new(0);
        let get = |all: &mut Kept<u32, u32>, key: u32| all.get(key, 4, || { made.set(made.get() + 1); key * 10 });
        assert_eq!(get(&mut all, 1), 10);
        // Many in the street, one after the other, and one's own asked for in between.
        for other in 100..1000 {
            assert_eq!(get(&mut all, other), other * 10);
            assert_eq!(get(&mut all, 1), 10);
            assert!(all.all.len() <= 4);
        }
        assert_eq!(made.get(), 901, "one's own was learned once");
        assert_eq!(all.all.keys().copied().collect::<Vec<_>>(), [1, 997, 998, 999], "the oldest went");
        // What was asked for again stays, whatever came after it; the one asked for longest ago goes.
        for key in [997, 1, 999, 5] { get(&mut all, key); }
        assert_eq!(all.all.keys().copied().collect::<Vec<_>>(), [1, 5, 997, 999]);
        assert_eq!(made.get(), 902);
    }

    #[test]
    fn a_body_counts_as_whole_only_while_the_game_draws_it_so() {
        let (mut p, drawn) = (Poses::default(), Arc::new(AtomicBool::new(true)));
        let mut soft = |weight: f32, drawn_at: f64| p.soft.insert(1, Soft { body: Entity::default(), weight, drawn: drawn.clone(), drawn_at });
        soft(1.0, 1000.0);
        assert!(p.whole(1050.0, 1) && !p.whole(1200.0, 1) && !p.whole(1050.0, 2));
        let mut soft = |weight: f32, drawn_at: f64| p.soft.insert(1, Soft { body: Entity::default(), weight, drawn: drawn.clone(), drawn_at });
        soft(0.9, 1000.0);
        assert!(!p.whole(1050.0, 1));
    }

    #[test]
    fn what_goes_over_fits_whatever_a_body_has() {
        let bones = Bones::new(600);
        bones.animated.iter().for_each(|b| b.store(true, Relaxed));
        let parts = vec![(Some(about(1, 0.3)), [0.0, 0.0, 0.1]); 600];
        let reach: Vec<f32> = (0..600).map(|i| if i % 50 == 0 { 1.0 } else { 0.01 }).collect();
        let p = chosen(&parts, &reach, &[true; 600], &bones, usize::MAX);
        assert!(p.encode(0, Rig { model: 1, shared: 600, print: 1 }).len() <= MOST && p.places.len() == 6);
        assert!((0..4).chain((0..600).step_by(50)).all(|i| p.turns[i].is_some()));
        (100..600).for_each(|i| bones.driven[i].store(true, Relaxed));
        assert_eq!(chosen(&parts, &reach, &[false; 600], &bones, usize::MAX).turns.iter().flatten().count(), 100);
        // Of somebody in the street the back, the limbs and the head, in less than half a message.
        let p = chosen(&parts, &reach, &[], &bones, STREET_TURNS);
        assert_eq!((p.turns.iter().flatten().count(), p.places.len()), (STREET_TURNS, 2));
        assert!(p.encode(0, Rig { model: 1, shared: 600, print: 1 }).len() < 520 && (0..100).step_by(50).all(|i| p.turns[i].is_some()));
    }

    #[test]
    fn after_two_bad_ends_they_are_off_and_a_good_run_forgets_the_first() {
        let dir = std::env::temp_dir().join(format!("duomp-poses-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ends = |good: bool| {
            let mut t = Trial::new(&dir, "poses");
            let failed = t.failed();
            let noted = |t: &Trial| t.0.exists();
            let before = noted(&t);
            t.watch(1000.0, false);
            assert_eq!(noted(&t), before, "nothing was tried yet");
            t.watch(2000.0, true);
            assert!(noted(&t), "it is down before the first one is shown");
            t.watch(3000.0, true);
            if good { t.watch(200_000.0, false) }
            failed
        };
        assert_eq!([ends(false), ends(true), ends(false), ends(false), ends(true), ends(false)], [false, false, false, false, true, false]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let rig = Rig { model: 7, shared: 20, print: 9 };
        let turns = (0..20).map(|i| (i % 3 != 1 || i < 4).then(|| about(i % 3, i as f32 * 0.3))).collect();
        let pose = Pose { turns, places: vec![(0, [0.0, 0.1, -0.9]), (5, [0.3; 3])] };
        crate::state::shaken(&[pose.encode(4, rig)], |b| {
            if let Some((_, r, p)) = Pose::decode(b) {
                assert!(p.turns.len() == usize::from(r.shared) && usize::from(r.shared) <= MOST_BONES && p.places.len() <= 6);
            }
        });
    }
}
