//! The microphone and the speakers for the voice chat, on a thread of their own. Knows nothing of the game.
//!
//! How sound is cut into frames, cleaned, evened out, packed, and put in line again on the other side is from
//! FasterMP (voice.rs, GPL-3.0-or-later), made shorter and with a side for each voice.
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TrySendError, channel, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use nnnoiseless::DenoiseState;
use opus_pure::{Application, OpusDecoder, OpusEncoder};

use super::{News, Talk, To};

const RATE: u32 = 16_000;
const SAMPLES: usize = 320; // 20 ms
const MIC_RATE: u32 = 48_000;
const MIC_SAMPLES: usize = 960;
const MODEL: usize = DenoiseState::FRAME_SIZE;
const MOST_BYTES: usize = 200;
const MOST_TALKERS: usize = 6;
const STALE: Duration = Duration::from_millis(180);
/// The microphone stays open this long after the last word, so the next one isn't cut. Then nothing listens.
const KEPT_OPEN: Duration = Duration::from_secs(20);
/// What is said right after the key is let go still goes over, and a pause between words doesn't close it.
const HANG: Duration = Duration::from_millis(250);
const SPEECH: f32 = 0.6;

type Pcm = [f32; SAMPLES];
type MicPcm = [f32; MIC_SAMPLES];

pub struct Audio {
    pub to: Sender<To>,
    pub from: Receiver<News>,
}

impl Audio {
    pub fn start() -> Option<Audio> {
        // Bounded, so a game that doesn't read it for a long time (a loading screen with the key held) doesn't
        // pile up sound without end. Some 60 s of frames: the game reads it every frame, so it is never full then.
        let ((to, orders), (news, from)) = (channel(), sync_channel(MOST_NEWS));
        std::thread::Builder::new().name("duomp-voice".into()).spawn(move || work(&orders, &news)).ok()?;
        Some(Audio { to, from })
    }
}

const MOST_NEWS: usize = 3000;

/// Never waits for the game: what doesn't fit while it isn't reading is let go. False once the game is gone.
fn tell(news: &SyncSender<News>, n: News) -> bool {
    !matches!(news.try_send(n), Err(TrySendError::Disconnected(_)))
}

fn work(orders: &Receiver<To>, news: &SyncSender<News>) {
    let mixer = Arc::new(Mutex::new(Mixer::default()));
    let (send, mic_frames) = sync_channel::<MicPcm>(16);
    let (mut out, mut said_no, mut out_tried) = (None, false, None::<Instant>);
    // A headset pulled out, or the sound system started anew: what was open is dead then and is opened again.
    let (mic_broke, out_broke) = (Broke::default(), Broke::default());
    let (mut mic, mut mic_tried) = (None, None::<Instant>);
    let (mut talk, mut wanted_at) = (Talk::No, None::<Instant>);
    let (mut clean, mut level, mut coder) = (Clean::default(), Level::default(), None);
    let (mut spoke, mut before) = (None::<Instant>, VecDeque::<Pcm>::new());
    let mut decoders: HashMap<u8, (OpusDecoder, u32)> = HashMap::new();
    let (mut room, mut roomed) = (0.0f32, Instant::now());
    let (mut peak, mut peaks) = (0.0f32, 0);
    loop {
        let first = match orders.recv_timeout(Duration::from_millis(5)) {
            Ok(o) => Some(o),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(_) => return,
        };
        let now = Instant::now();
        if out_broke.swap(false, Relaxed) { out = None }
        if mic_broke.swap(false, Relaxed) { mic = None }
        for order in first.into_iter().chain(orders.try_iter().take(64)) {
            match order {
                To::Talk(t) => talk = t,
                To::Loud(who, loud) => held(&mixer).loud(who, loud),
                To::Frame(who, number, bytes) => {
                    if out.is_none() && out_tried.is_none_or(|t| now - t > AGAIN) {
                        out_tried = Some(now);
                        out = speakers(mixer.clone(), out_broke.clone());
                        if out.is_none() && !said_no {
                            // Told once: so only taken as told once it is in the line.
                            match news.try_send(News::NoSpeakers) {
                                Ok(()) => said_no = true,
                                Err(TrySendError::Full(_)) => {}
                                Err(TrySendError::Disconnected(_)) => return,
                            }
                        }
                    }
                    if let Some((pcm, lost)) = decode(&mut decoders, who, number, &bytes) {
                        held(&mixer).push(who, pcm, lost, now);
                    }
                }
            }
        }
        if talk != Talk::No { wanted_at = Some(now) }
        let open = wanted_at.is_some_and(|t| now - t < KEPT_OPEN);
        if !open {
            (mic, mic_tried, coder, spoke) = (None, None, None, None);
            before.clear();
        } else if mic.is_none() && mic_tried.is_none_or(|t| now - t > AGAIN) {
            mic_tried = Some(now);
            (clean, level) = (Clean::default(), Level::default());
            mic_frames.try_iter().for_each(drop);
            mic = microphone(send.clone(), mic_broke.clone());
            coder = OpusEncoder::new(RATE as i32, 1, Application::Voip).ok().map(|mut c| { c.bitrate_bps = 24_000; c });
            if mic.is_none() && !tell(news, News::NoMic) { return }
        }
        // 50 a second. A sound card gone wrong that gives more would fill the line.
        room = (room + (now - std::mem::replace(&mut roomed, now)).as_secs_f32() * 60.0).min(20.0);
        for frame in mic_frames.try_iter().take(16) {
            if room < 1.0 { continue }
            room -= 1.0;
            peak = frame.iter().fold(peak, |p, x| p.max(x.abs()));
            peaks += 1;
            if peaks >= 5 {
                if !tell(news, News::Level(std::mem::take(&mut peak))) { return }
                peaks = 0;
            }
            let (mut pcm, speech) = clean.frame(frame);
            level.even(&mut pcm);
            if talk == Talk::Yes || talk == Talk::Open && speech >= SPEECH { spoke = Some(now) }
            let hang = if talk == Talk::Open { HANG * 2 } else { HANG };
            if !spoke.is_some_and(|t| now - t < hang) {
                // The beginning of a word is over before it is known for one.
                if talk == Talk::Open {
                    before.push_back(pcm);
                    if before.len() > 5 { before.pop_front(); }
                }
                continue;
            }
            for pcm in before.drain(..).chain([pcm]) {
                let mut bytes = [0u8; MOST_BYTES];
                let Some(n) = coder.as_mut().and_then(|c| c.encode(&pcm, SAMPLES, &mut bytes).ok()).filter(|n| *n > 0) else { continue };
                if !tell(news, News::Frame(bytes[..n].to_vec())) { return }
            }
        }
    }
}

fn held(m: &Mutex<Mixer>) -> MutexGuard<'_, Mixer> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What was said, and how many frames before it never came. None for one that came too late.
fn decode(all: &mut HashMap<u8, (OpusDecoder, u32)>, who: u8, number: u32, bytes: &[u8]) -> Option<(Pcm, u32)> {
    if !all.contains_key(&who) {
        if all.len() >= MOST_TALKERS { return None }
        all.insert(who, (OpusDecoder::new(RATE as i32, 1).ok()?, number.wrapping_sub(1)));
    }
    let (codec, last) = all.get_mut(&who)?;
    let ahead = number.wrapping_sub(*last);
    if ahead == 0 || ahead >= 1 << 31 && last.wrapping_sub(number) < 100 {
        return None;
    }
    *last = number;
    if ahead > 5 { let _ = codec.reset_state(); }
    let mut pcm = [0.0; SAMPLES];
    if codec.decode(bytes, SAMPLES, &mut pcm).ok() != Some(SAMPLES) {
        let _ = codec.reset_state();
        return None;
    }
    Some((pcm.map(|x| if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 }), ahead - 1))
}

/// Takes the noise out, and says how likely it is that somebody speaks.
struct Clean {
    model: Box<DenoiseState<'static>>,
    rest: f32,
    was: f32,
    high: f32,
}
impl Default for Clean {
    fn default() -> Self { Clean { model: DenoiseState::new(), rest: 1.0, was: 0.0, high: 0.0 } }
}
impl Clean {
    fn frame(&mut self, mut frame: MicPcm) -> (Pcm, f32) {
        let mut most = 0.0f32;
        for part in frame.chunks_exact_mut(MODEL) {
            let (mut from, mut to) = ([0.0; MODEL], [0.0; MODEL]);
            from.iter_mut().zip(part.iter()).for_each(|(o, s)| *o = s * 32767.0);
            let speech = self.model.process_frame(&mut to, &from);
            most = most.max(speech);
            // What is left between words is turned down, not cut off.
            let want = 0.24 + 0.76 * ((speech - 0.08) / 0.36).clamp(0.0, 1.0);
            self.rest += (want - self.rest) * if want > self.rest { 0.9 } else { 0.1 };
            part.iter_mut().zip(to).for_each(|(o, s)| *o = s * self.rest / 32767.0);
        }
        let each = MIC_SAMPLES / SAMPLES;
        let pcm = std::array::from_fn(|i| {
            let s = frame[i * each..(i + 1) * each].iter().sum::<f32>() / each as f32;
            self.high = s - self.was + 0.98 * self.high;
            self.was = s;
            self.high.clamp(-1.0, 1.0)
        });
        (pcm, most)
    }
}

/// Quiet voices are brought up, loud ones are left as they are.
struct Level(f32);
impl Default for Level {
    fn default() -> Self { Level(1.0) }
}
impl Level {
    fn even(&mut self, pcm: &mut Pcm) {
        let peak = pcm.iter().fold(0.0f32, |p, x| p.max(x.abs()));
        let mean = (pcm.iter().map(|x| x * x).sum::<f32>() / SAMPLES as f32).sqrt();
        if mean < 0.0015 || peak < 0.003 { return }
        let want = (0.11 / mean).clamp(1.0, (0.64 / peak).clamp(1.0, 16.0));
        let from = self.0.min(want);
        self.0 = from + (want - from) * 0.27;
        pcm.iter_mut().enumerate().for_each(|(i, x)| *x *= from + (self.0 - from) * (i + 1) as f32 / SAMPLES as f32);
    }
}

/// So many frames wait at most before a new one: a friend whose game takes 200 ms for a picture sends ten at once, and none of them is cut.
const MOST_WAITING: usize = 10;
/// More than so many waiting all the time is only late: then it goes a little quicker, until it is no more.
const KEPT_WAITING: usize = 4;
/// Over so many samples (half a second) the fewest that waited are counted: what was there all that time is too late.
const LOW_OVER: u32 = RATE / 2;
/// One sample in so many is let go while it is too late, put together with the next: so it goes a sixteenth quicker.
const QUICKER: u32 = 16;
const MOST_WAITED: Duration = Duration::from_millis(MOST_WAITING as u64 * 20);

struct Talker {
    last: Instant,
    waiting: VecDeque<f32>,
    plays: bool,
    loud: [f32; 2],
    is: [f32; 2],
    /// The fewest that waited since `counted` began, and how many samples of those were there before: so many may go.
    low: usize,
    counted: u32,
    late: usize,
}

#[derive(Default)]
struct Mixer {
    talkers: HashMap<u8, Talker>,
    loud: HashMap<u8, [f32; 2]>,
}

impl Mixer {
    fn loud(&mut self, who: u8, loud: [f32; 2]) {
        let loud = loud.map(|l| if l.is_finite() { l.clamp(0.0, 2.0) } else { 0.0 });
        self.loud.insert(who, loud);
        if let Some(t) = self.talkers.get_mut(&who) { t.loud = loud }
    }

    fn push(&mut self, who: u8, pcm: Pcm, lost: u32, now: Instant) {
        // Nobody is heard before it is known from where.
        let Some(loud) = self.loud.get(&who).copied() else { return };
        let t = self.talkers.entry(who).or_insert_with(|| Talker {
            last: now, waiting: VecDeque::with_capacity((MOST_WAITING + 2) * SAMPLES), plays: false, loud, is: loud, low: 0, counted: 0, late: 0,
        });
        // One lost now and then is a short silence, or the rest would come too early.
        if t.plays && (1..=2).contains(&lost) && t.waiting.len() < SAMPLES {
            t.waiting.extend(std::iter::repeat_n(0.0, SAMPLES * lost as usize));
        }
        while t.waiting.len() > MOST_WAITING * SAMPLES { t.waiting.pop_front(); }
        t.waiting.extend(pcm);
        t.last = now;
    }

    fn next(&mut self, now: Instant) -> [f32; 2] {
        let mut out = [0.0f32; 2];
        for t in self.talkers.values_mut() {
            let quiet = now.saturating_duration_since(t.last);
            // What still waits is played to the end: with a slow game on the other side the next comes only then. But
            // not what is left from long ago, when the sound card had stopped asking.
            if quiet > STALE && (t.waiting.is_empty() || quiet > STALE + MOST_WAITED) {
                t.waiting.clear();
                (t.plays, t.is, t.low, t.counted, t.late) = (false, t.loud, 0, 0, 0);
                continue;
            }
            t.low = if t.counted == 0 { t.waiting.len() } else { t.low.min(t.waiting.len()) };
            t.counted += 1;
            if t.counted >= LOW_OVER {
                (t.late, t.counted) = (t.low.saturating_sub(KEPT_WAITING * SAMPLES), 0);
            }
            // 40 ms in hand before it begins, or it would stutter.
            t.plays |= t.waiting.len() >= 2 * SAMPLES || quiet >= Duration::from_millis(45) && !t.waiting.is_empty();
            if !t.plays { continue }
            let Some(mut x) = t.waiting.pop_front() else {
                t.plays = false;
                continue;
            };
            if t.late > 0 && t.counted % QUICKER == 0 && t.waiting.len() > KEPT_WAITING * SAMPLES
                && let Some(y) = t.waiting.pop_front()
            {
                (x, t.late) = ((x + y) * 0.5, t.late - 1);
            }
            for i in 0..2 {
                t.is[i] += (t.loud[i] - t.is[i]) * 0.002;
                out[i] += x * t.is[i];
            }
        }
        // Several at once are pressed together and never cut off.
        out.map(|x| if x.abs() <= 0.8 { x } else { x.signum() * (0.8 + 0.2 * ((x.abs() - 0.8) / 0.2).tanh()) })
    }
}

/// Whether what was open doesn't work any more.
type Broke = Arc<AtomicBool>;
/// So long after the last try, at the earliest.
const AGAIN: Duration = Duration::from_secs(10);

fn watch(broke: Broke) -> impl FnMut(cpal::StreamError) + Send + 'static {
    broke.store(false, Relaxed);
    // Too late once with some sound is only a crackle.
    move |e| if !matches!(e, cpal::StreamError::BufferUnderrun) { broke.store(true, Relaxed) }
}

fn microphone(send: SyncSender<MicPcm>, broke: Broke) -> Option<cpal::Stream> {
    let device = cpal::default_host().default_input_device()?;
    let supported = device.default_input_config().ok()?;
    let config = supported.config();
    if config.channels == 0 || config.sample_rate < 8000 { return None }
    fn build<T: SizedSample>(device: &cpal::Device, config: &cpal::StreamConfig, send: SyncSender<MicPcm>, broke: Broke) -> Option<cpal::Stream>
    where f32: FromSample<T> {
        let (n, rate, mut cut) = (usize::from(config.channels), config.sample_rate, Cut::default());
        device.build_input_stream(config, move |all: &[T], _| {
            for one in all.chunks_exact(n) {
                // The loudest channel: a headset often fills only one of two.
                let s = one.iter().map(|x| f32::from_sample(*x)).fold(0.0f32, |a, b| if b.abs() > a.abs() { b } else { a });
                if let Some(frame) = cut.push(s, rate) { let _ = send.try_send(frame); }
            }
        }, watch(broke), None).ok()
    }
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &config, send, broke),
        SampleFormat::I16 => build::<i16>(&device, &config, send, broke),
        SampleFormat::U16 => build::<u16>(&device, &config, send, broke),
        SampleFormat::I32 => build::<i32>(&device, &config, send, broke),
        _ => None,
    }?;
    stream.play().ok()?;
    Some(stream)
}

/// Any rate into frames of 20 ms at 48 kHz.
struct Cut {
    phase: u32,
    sum: f32,
    n: u32,
    frame: MicPcm,
    at: usize,
}
impl Default for Cut {
    fn default() -> Self { Cut { phase: 0, sum: 0.0, n: 0, frame: [0.0; MIC_SAMPLES], at: 0 } }
}
impl Cut {
    fn push(&mut self, s: f32, rate: u32) -> Option<MicPcm> {
        self.sum += if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
        self.n += 1;
        self.phase += MIC_RATE;
        if self.phase < rate { return None }
        let s = self.sum / self.n as f32;
        (self.sum, self.n) = (0.0, 0);
        let mut whole = None;
        while self.phase >= rate {
            self.phase -= rate;
            self.frame[self.at] = s;
            self.at += 1;
            if self.at == MIC_SAMPLES { (self.at, whole) = (0, Some(self.frame)) }
        }
        whole
    }
}

fn speakers(mixer: Arc<Mutex<Mixer>>, broke: Broke) -> Option<cpal::Stream> {
    let device = cpal::default_host().default_output_device()?;
    let supported = device.default_output_config().ok()?;
    let config = supported.config();
    if config.channels == 0 || config.sample_rate < 8000 { return None }
    fn build<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: &cpal::StreamConfig, mixer: Arc<Mutex<Mixer>>, broke: Broke) -> Option<cpal::Stream> {
        let (n, rate) = (usize::from(config.channels), config.sample_rate);
        let (mut phase, mut was, mut is) = (0u32, [0.0f32; 2], [0.0f32; 2]);
        device.build_output_stream(config, move |all: &mut [T], _| {
            // The sound card's thread never waits.
            let mut mix = match mixer.try_lock() {
                Ok(m) => Some(m),
                Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
                Err(TryLockError::WouldBlock) => None,
            };
            let now = Instant::now();
            for one in all.chunks_mut(n) {
                phase += RATE;
                while phase >= rate {
                    phase -= rate;
                    (was, is) = (is, mix.as_mut().map_or([0.0; 2], |m| m.next(now)));
                }
                let part = phase as f32 / rate as f32;
                let out: [f32; 2] = std::array::from_fn(|i| was[i] + (is[i] - was[i]) * part);
                match one {
                    [mono] => *mono = T::from_sample((out[0] + out[1]) * 0.5),
                    [left, right, rest @ ..] => {
                        (*left, *right) = (T::from_sample(out[0]), T::from_sample(out[1]));
                        rest.fill(T::from_sample(0.0f32));
                    }
                    [] => {}
                }
            }
        }, watch(broke), None).ok()
    }
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &config, mixer, broke),
        SampleFormat::I16 => build::<i16>(&device, &config, mixer, broke),
        SampleFormat::U16 => build::<u16>(&device, &config, mixer, broke),
        SampleFormat::I32 => build::<i32>(&device, &config, mixer, broke),
        _ => None,
    }?;
    stream.play().ok()?;
    Some(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: u32) -> Pcm {
        std::array::from_fn(|i| ((n * SAMPLES as u32 + i as u32) as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.3)
    }
    fn loudness(all: &[f32]) -> f32 {
        (all.iter().map(|x| x * x).sum::<f32>() / all.len() as f32).sqrt()
    }

    #[test]
    fn a_voice_comes_over_on_its_side_with_some_frames_lost() {
        let mut coder = OpusEncoder::new(RATE as i32, 1, Application::Voip).unwrap();
        coder.bitrate_bps = 24_000;
        let (mut decoders, mut mixer, start) = (HashMap::new(), Mixer::default(), Instant::now());
        mixer.loud(3, [0.2, 1.0]);
        let (mut heard, mut most) = ([Vec::new(), Vec::new()], 0);
        for n in 0..150u32 {
            let mut bytes = [0; MOST_BYTES];
            let size = coder.encode(&tone(n), SAMPLES, &mut bytes).unwrap();
            most = most.max(size);
            let now = start + Duration::from_millis(u64::from(n) * 20);
            if n % 20 != 7 {
                let (pcm, lost) = decode(&mut decoders, 3, n, &bytes[..size]).unwrap();
                assert_eq!(lost, u32::from(n % 20 == 8));
                mixer.push(3, pcm, lost, now);
            }
            for _ in 0..SAMPLES {
                let [l, r] = mixer.next(now);
                heard[0].push(l);
                heard[1].push(r);
            }
        }
        let [l, r] = heard.map(|h| loudness(&h[SAMPLES * 50..]));
        assert!((0.12..0.25).contains(&r) && (l / r - 0.2).abs() < 0.03, "{l} {r}");
        assert!(most <= 120, "{most} bytes");
        assert!(decode(&mut decoders, 3, 100, &[1, 2, 3]).is_none(), "an old one");
    }

    #[test]
    fn nobody_is_heard_before_it_is_known_from_where_nor_long_after() {
        let (mut m, now) = (Mixer::default(), Instant::now());
        m.push(1, tone(0), 0, now);
        assert!(m.talkers.is_empty());
        m.loud(1, [f32::NAN, 9.0]);
        assert_eq!(m.loud[&1], [0.0, 2.0]);
        (0..3).for_each(|n| m.push(1, tone(n), 0, now));
        assert!((0..400).map(|_| m.next(now)[1].abs()).fold(0.0, f32::max) > 0.2);
        assert_eq!(m.next(now + Duration::from_millis(400)), [0.0; 2]);
        // Six who shout at once stay within what a sound card takes.
        for who in 0..6 { m.loud(who, [2.0; 2]); (0..3).for_each(|_| m.push(who, [1.0; SAMPLES], 0, now)) }
        assert!((0..300).all(|_| m.next(now).iter().all(|x| x.abs() <= 1.0)));
    }

    /// Frame `n` comes in at the sample `at(n)`, `frames` of them, and the sound card asks for `samples`: what is heard,
    /// each sample by its number from 1 (between two where two were put together, 0 for silence), and how many waited
    /// just before each frame came.
    fn heard_of(frames: usize, at: impl Fn(usize) -> usize, samples: usize) -> (Vec<f32>, Vec<(usize, usize)>) {
        const STEP: f32 = 1e-6;
        let numbered = |n: usize| -> Pcm { std::array::from_fn(|i| (n * SAMPLES + i + 1) as f32 * STEP) };
        let (mut m, start) = (Mixer::default(), Instant::now());
        m.loud(2, [1.0; 2]);
        let (mut heard, mut waited, mut n) = (Vec::with_capacity(samples), Vec::new(), 0);
        for k in 0..samples {
            let now = start + Duration::from_nanos(k as u64 * 1_000_000_000 / u64::from(RATE));
            while n < frames && at(n) <= k {
                waited.push((k, m.talkers.get(&2).map_or(0, |t| t.waiting.len())));
                m.push(2, numbered(n), 0, now);
                n += 1;
            }
            heard.push(m.next(now)[0] / STEP);
        }
        (heard, waited)
    }

    /// Whether what was heard goes on one by one, with one put together with the next now and then but none cut out.
    fn none_cut(heard: &[f32]) -> (bool, usize) {
        let said: Vec<f32> = heard.iter().copied().filter(|x| *x != 0.0).collect();
        let together = said.iter().filter(|x| (*x - x.round()).abs() > 0.25).count();
        (said.first().is_some_and(|x| (x - 1.0).abs() < 0.01) && said.windows(2).all(|w| (0.9..1.6).contains(&(w[1] - w[0]))), together)
    }

    #[test]
    fn a_voice_that_comes_evenly_is_played_as_before() {
        let frame = SAMPLES;
        let (heard, waited) = heard_of(250, |n| n * frame, 250 * frame);
        assert_eq!(none_cut(&heard), (true, 0));
        // Nothing waits longer: what plays is what came 40 ms before, as ever.
        assert!(waited.iter().all(|w| w.1 <= 2 * SAMPLES), "{:?}", waited.iter().max_by_key(|w| w.1));
        let last = heard.iter().fold(0.0f32, |a, b| a.max(*b));
        assert!((250.0 * SAMPLES as f32 - last).abs() <= 2.0 * SAMPLES as f32, "{last}");
    }

    #[test]
    fn a_friend_whose_game_stops_for_a_moment_is_heard_whole_and_soon_on_time_again() {
        // A fifth of a second after one second, nothing comes: then those ten and the next together.
        let at = |n: usize| if (50..60).contains(&n) { 60 * SAMPLES } else { n * SAMPLES };
        let (heard, waited) = heard_of(350, at, 350 * SAMPLES);
        let (whole, together) = none_cut(&heard);
        // What is let go is what was late, some six frames, one sample at a time.
        assert!(whole && together <= 7 * SAMPLES, "{together}");
        // Late by ten frames after it, and within three seconds no more than four again, from then on.
        assert!(waited.iter().any(|w| w.1 >= 9 * SAMPLES));
        let back = waited.iter().rposition(|w| w.1 > KEPT_WAITING * SAMPLES).map(|i| waited[i].0).unwrap();
        assert!(back < 60 * SAMPLES + 3 * RATE as usize, "{} s", back as f32 / RATE as f32);
    }

    #[test]
    fn a_friend_whose_game_takes_a_fifth_of_a_second_for_each_picture_is_heard_whole() {
        let (heard, waited) = heard_of(250, |n| n / 10 * 10 * SAMPLES, 250 * SAMPLES);
        assert_eq!(none_cut(&heard), (true, 0));
        // Played as it comes: nothing put together, and nothing left over when the next ten come.
        assert!(waited.iter().all(|w| w.1 <= 10 * SAMPLES));
        assert!(heard[10 * SAMPLES..].iter().all(|x| *x != 0.0), "{:?}", heard.iter().rposition(|x| *x == 0.0));
    }

    #[test]
    fn any_rate_makes_whole_frames_of_a_fiftieth_of_a_second() {
        for rate in [8000u32, 16_000, 44_100, 48_000, 96_000] {
            let mut c = Cut::default();
            let n = (0..rate).filter(|i| c.push((*i as f32 * 0.01).sin(), rate).is_some()).count();
            assert!((49..=50).contains(&n), "{n} at {rate}");
        }
    }

    #[test]
    fn a_quiet_voice_is_brought_up_and_silence_is_not() {
        let (mut l, mut last) = (Level::default(), [0.0; SAMPLES]);
        for n in 0..40 { last = tone(n).map(|x| x * 0.05); l.even(&mut last); }
        assert!(loudness(&last) > 0.08, "{}", loudness(&last));
        let mut none = [0.0005; SAMPLES];
        Level::default().even(&mut none);
        assert_eq!(none, [0.0005; SAMPLES]);
    }

    // The program for the voices on Linux has this file too, but not the rest of the mod.
    #[cfg(windows)]
    #[test]
    fn nothing_sent_ends_the_game() {
        let mut coder = OpusEncoder::new(RATE as i32, 1, Application::Voip).unwrap();
        coder.bitrate_bps = 24_000;
        let mut bytes = [0; MOST_BYTES];
        let size = coder.encode(&tone(0), SAMPLES, &mut bytes).unwrap();
        let (mut decoders, mut n) = (HashMap::new(), 0u32);
        // As the game's side lets them through: at most MOST_BYTES, from anyone, numbered anyhow.
        crate::state::shaken(&[bytes[..size].to_vec()], |b| {
            n = n.wrapping_add(if n % 7 == 0 { 0x8000_0000 } else { 1 });
            if let Some((pcm, _)) = decode(&mut decoders, (n % 9) as u8, n, &b[..b.len().min(MOST_BYTES)]) {
                assert!(pcm.iter().all(|x| x.abs() <= 1.0));
            }
            assert!(decoders.len() <= MOST_TALKERS);
        });
    }
}
