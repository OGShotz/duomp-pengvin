use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, GetKeyboardState, HKL, MAPVK_VK_TO_VSC_EX, MapVirtualKeyExW, ToUnicodeEx,
};

use crate::game::{self, Align};
use crate::state::clean_name;

pub const TAG: u8 = 3;
pub const MOST: usize = 120;

const BACK: u32 = 0x08;
const ENTER: u32 = 0x0D;
/// T opens the chat. Enter did, and chooses things on the phone.
pub const OPENS: u32 = 0x54;
const ESC: u32 = 0x1B;
const CTRL: usize = 0x11;
const ALT: usize = 0x12;
const F1: u32 = 0x70;
const F24: u32 = 0x87;

#[derive(Clone, Debug)]
pub struct Press {
    pub vk: u32,
    pub text: String,
    pub dead: bool,
    pub repeat: bool,
    pub alt: bool,
    pub at: Instant,
}

impl Press {
    pub fn read(vk: u32, down: bool) -> Option<Press> {
        static LAST: Mutex<Option<(u32, Instant)>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if !down {
            if last.is_some_and(|(k, _)| k == vk) {
                *last = None;
            }
            return None;
        }
        let at = Instant::now();
        let repeat = last.is_some_and(|(k, then)| k == vk && at - then < Duration::from_millis(1100));
        *last = Some((vk, at));
        let mut keys = [0u8; 256];
        // SAFETY: fills the 256 bytes. This thread's own key state is the one that goes with the
        // message being handled; the live state may already have moved on.
        let layout = unsafe {
            GetKeyboardState(keys.as_mut_ptr());
            GetKeyboardLayout(0)
        };
        let alt = keys[ALT] & 0x80 != 0 && keys[CTRL] & 0x80 == 0;
        let (text, dead) = if alt { Default::default() } else { characters(vk, &keys, layout) };
        Some(Press { vk, text, dead, repeat, alt, at })
    }
}

fn characters(vk: u32, keys: &[u8; 256], layout: HKL) -> (String, bool) {
    let mut out = [0u16; 8];
    // SAFETY: both buffers are passed with their own sizes. Flag 4 leaves the keyboard's own
    // memory of accents alone, so the game and other programs type as before.
    let n = unsafe {
        let scan = MapVirtualKeyExW(vk, MAPVK_VK_TO_VSC_EX, layout);
        ToUnicodeEx(vk, scan, keys.as_ptr(), out.as_mut_ptr(), out.len() as i32, 4, layout)
    };
    let text = String::from_utf16_lossy(&out[..(n.unsigned_abs() as usize).min(out.len())]);
    let doubled = n == 2 && out[0] == out[1];
    if n < 0 || doubled { (text.chars().take(1).collect(), true) } else { (text, false) }
}

fn accented(accent: char, letter: char) -> Option<char> {
    let (plain, with) = match accent {
        '´' | '\'' => ("AEIOUYCaeiouyc", "ÁÉÍÓÚÝÇáéíóúýç"),
        '`' => ("AEIOUaeiou", "ÀÈÌÒÙàèìòù"),
        '^' => ("AEIOUaeiou", "ÂÊÎÔÛâêîôû"),
        '¨' | '"' => ("AEIOUaeiouy", "ÄËÏÖÜäëïöüÿ"),
        '~' => ("ANOano", "ÃÑÕãñõ"),
        '°' => ("AUau", "ÅŮåů"),
        '¸' => ("CScs", "ÇŞçş"),
        'ˇ' => ("CDENRSTZcdenrstz", "ČĎĚŇŘŠŤŽčďěňřšťž"),
        _ => ("", ""),
    };
    if letter == ' ' {
        return Some(accent);
    }
    plain.chars().zip(with.chars()).find(|p| p.0 == letter).map(|p| p.1)
}

fn drawable(c: char) -> bool {
    matches!(c, ' '..='~' | '\u{A1}'..='\u{AC}' | '\u{AE}'..='\u{24F}' | '\u{370}'..='\u{482}' | '\u{48A}'..='\u{52F}'
        | '\u{2010}'..='\u{2026}' | '€')
}

fn clean(text: &str) -> impl Iterator<Item = char> {
    text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| drawable(*c))
}

const MOST_WAITING: usize = 32;
const RESEND_MS: f64 = 300.0;
const MOST_BYTES: usize = 1000;
const LATE_MS: f64 = 10_000.0;

#[derive(Debug, PartialEq)]
struct Packet {
    from: u64,
    to: u64,
    first: u32,
    ack: u32,
    name: String,
    lines: Vec<String>,
}

impl Packet {
    fn encode(&self) -> Vec<u8> {
        let mut b = vec![TAG];
        b.extend(self.from.to_le_bytes());
        b.extend(self.to.to_le_bytes());
        b.extend(self.first.to_le_bytes());
        b.extend(self.ack.to_le_bytes());
        let name = clean_name(&self.name);
        b.push(name.len() as u8);
        b.extend(name.bytes());
        for l in &self.lines {
            b.extend((l.len() as u16).to_le_bytes());
            b.extend(l.bytes());
        }
        b
    }

    fn decode(b: &[u8]) -> Option<Packet> {
        fn take<const N: usize>(b: &mut &[u8]) -> Option<[u8; N]> {
            let (head, rest) = b.split_first_chunk::<N>()?;
            *b = rest;
            Some(*head)
        }
        fn text(b: &mut &[u8], len: usize, most: usize) -> Option<String> {
            let (head, rest) = b.split_at_checked(len)?;
            *b = rest;
            let s = std::str::from_utf8(head).ok()?;
            (s.chars().count() <= most).then(|| s.into())
        }
        let b = &mut &b[..];
        if take(b)? != [TAG] {
            return None;
        }
        let (from, to) = (u64::from_le_bytes(take(b)?), u64::from_le_bytes(take(b)?));
        let (first, ack) = (u32::from_le_bytes(take(b)?), u32::from_le_bytes(take(b)?));
        let [len] = take(b)?;
        let name = clean_name(&text(b, len.into(), 20)?);
        let mut lines = Vec::new();
        while !b.is_empty() {
            let len = u16::from_le_bytes(take(b)?);
            lines.push(clean(&text(b, len.into(), MOST)?).collect());
        }
        let sound = from != 0 && first != 0 && first.checked_add(lines.len() as u32).is_some();
        sound.then_some(Packet { from, to, first, ack, name, lines })
    }
}

fn session() -> u64 {
    RandomState::new().hash_one(Instant::now()).max(1)
}

#[derive(Debug, PartialEq)]
struct Line {
    name: Option<String>,
    mine: bool,
    text: String,
}

pub struct Chat {
    name: String,
    paste: fn() -> Option<String>,
    draft: Option<String>,
    accent: Option<char>,
    lines: VecDeque<Line>,
    shown_at: f64,
    hold_until: f64,
    me: u64,
    waiting: VecDeque<String>,
    first: u32,
    sent_at: f64,
    peers: Vec<Peer>,
    expected: usize,
    fewer_at: Option<f64>,
}

struct Peer {
    from: u64,
    got: u32,
    acked: u32,
    owe: bool,
    heard_at: f64,
}

const MOST_PEERS: usize = 12;

impl Chat {
    pub fn new(name: &str, paste: fn() -> Option<String>) -> Chat {
        Chat {
            name: clean_name(name), paste, draft: None, accent: None, lines: VecDeque::new(), shown_at: f64::MIN,
            hold_until: f64::MIN, me: session(), waiting: VecDeque::new(), first: 1, sent_at: f64::MIN, peers: Vec::new(), expected: 1, fewer_at: None,
        }
    }

    pub fn rename(&mut self, name: &str) {
        self.name = clean_name(name);
    }

    pub fn start_over(&mut self) {
        (self.me, self.first) = (session(), 1);
        self.waiting.clear();
        self.peers.iter_mut().for_each(|q| (q.acked, q.owe, q.heard_at) = (0, false, f64::MIN));
        (self.expected, self.fewer_at) = (1, None);
    }

    pub fn expect(&mut self, others: usize, now: f64) {
        let others = others.max(1);
        if others >= self.expected || now - *self.fewer_at.get_or_insert(now) >= LATE_MS {
            (self.expected, self.fewer_at) = (others, None);
        }
    }

    pub fn typing(&self) -> bool {
        self.draft.is_some()
    }

    pub fn press(&mut self, p: &Press, may_open: bool, now: f64) -> bool {
        if !self.typing() {
            return !p.repeat && !p.alt && p.at.elapsed() < Duration::from_secs(1) && self.key(p.vk, may_open, now);
        }
        if (p.repeat || p.alt) && matches!(p.vk, ENTER | ESC) {
            return true;
        }
        // Still held from opening it: that is no letter.
        if p.repeat && p.vk == OPENS && self.draft.as_ref().is_some_and(String::is_empty) {
            return true;
        }
        let used = self.key(p.vk, may_open, now);
        if used {
            self.typed(&p.text, p.dead);
        }
        used
    }

    pub fn key(&mut self, vk: u32, may_open: bool, now: f64) -> bool {
        let Some(draft) = &mut self.draft else {
            let open = vk == OPENS && may_open;
            if open {
                (self.draft, self.accent) = (Some(String::new()), None);
            }
            return open;
        };
        match vk {
            ENTER => {
                let text = draft.trim().to_string();
                self.close(now);
                if !text.is_empty() {
                    self.send(text, now);
                }
            }
            ESC => self.close(now),
            BACK => {
                if self.accent.take().is_none() {
                    draft.pop();
                }
            }
            crate::menu::F6 => {
                self.close(now);
                return false;
            }
            F1..=F24 => return false,
            _ => {}
        }
        true
    }

    pub fn typed(&mut self, text: &str, dead: bool) {
        let Some(c) = text.chars().next().filter(|_| self.typing()) else { return };
        if c == '\u{16}' {
            if let Some(text) = (self.paste)() {
                self.insert(text.trim());
            }
            return;
        }
        if c.is_control() {
            return;
        }
        match (self.accent.take(), dead) {
            (Some(a), false) => match accented(a, c) {
                Some(both) => self.insert(&both.to_string()),
                None => self.insert(&format!("{a}{text}")),
            },
            (Some(a), true) => self.insert(&a.to_string()),
            (None, false) => self.insert(text),
            (None, true) => {}
        }
        self.accent = dead.then_some(c);
    }

    fn insert(&mut self, text: &str) {
        if let Some(draft) = &mut self.draft {
            let room = MOST - draft.chars().count();
            draft.extend(clean(text).take(room));
        }
    }

    fn close(&mut self, now: f64) {
        (self.draft, self.accent) = (None, None);
        self.shown_at = self.shown_at.max(now - STAY_MS);
    }

    fn send(&mut self, text: String, now: f64) {
        self.add(Line { name: Some(self.name.clone()), mine: true, text: text.clone() }, now);
        self.waiting.push_back(text);
        if self.waiting.len() > MOST_WAITING {
            self.waiting.pop_front();
            self.first += 1;
        }
        self.sent_at = f64::MIN;
    }

    pub fn say(&mut self, text: &str, now: f64) {
        self.add(Line { name: None, mine: false, text: clean(text).take(MOST).collect() }, now);
    }

    fn add(&mut self, line: Line, now: f64) {
        self.lines.push_back(line);
        if self.lines.len() > SHOWN {
            self.lines.pop_front();
        }
        self.shown_at = now;
    }

    pub fn hear(&mut self, packet: &[u8], now: f64) -> bool {
        let Some(p) = Packet::decode(packet) else { return false };
        let at = match self.peers.iter().position(|q| q.from == p.from) {
            Some(i) => i,
            None => {
                if self.peers.len() >= MOST_PEERS {
                    let oldest = (0..self.peers.len()).min_by(|&a, &b| self.peers[a].heard_at.total_cmp(&self.peers[b].heard_at)).expect("full");
                    self.peers.remove(oldest);
                }
                self.peers.push(Peer { from: p.from, got: 0, acked: 0, owe: false, heard_at: now });
                self.peers.len() - 1
            }
        };
        let peer = &mut self.peers[at];
        peer.heard_at = now;
        if p.to == self.me {
            peer.acked = peer.acked.max(p.ack);
        }
        peer.owe |= !p.lines.is_empty();
        peer.got = peer.got.max(p.first - 1);
        let mut new = Vec::new();
        for (text, number) in p.lines.into_iter().zip(p.first..) {
            if number == peer.got + 1 {
                peer.got = number;
                if !text.trim().is_empty() {
                    new.push(text);
                }
            }
        }
        for text in new {
            self.add(Line { name: Some(p.name.clone()), mine: false, text }, now);
        }
        let mut heard: Vec<u32> = self.peers.iter().filter(|q| now - q.heard_at < LATE_MS).map(|q| q.acked).collect();
        heard.sort_unstable_by(|a, b| b.cmp(a));
        if let Some(&all) = heard.get(self.expected - 1) {
            while self.first <= all && self.waiting.pop_front().is_some() {
                self.first += 1;
                self.sent_at = f64::MIN;
            }
        }
        true
    }

    pub fn outgoing(&mut self, now: f64) -> Vec<Vec<u8>> {
        let due = !self.waiting.is_empty() && now - self.sent_at >= RESEND_MS;
        if !due && !self.peers.iter().any(|q| q.owe) {
            return Vec::new();
        }
        self.sent_at = now;
        let mut size = 64;
        let fits = self.waiting.iter().take_while(|l| {
            size += l.len() + 2;
            size <= MOST_BYTES
        });
        let lines: Vec<String> = fits.cloned().collect();
        let (me, first, name) = (self.me, self.first, self.name.clone());
        let recent: Vec<&mut Peer> = self.peers.iter_mut().filter(|q| now - q.heard_at < LATE_MS || q.owe).collect();
        if recent.is_empty() {
            return vec![Packet { from: me, to: 0, first, ack: 0, name, lines }.encode()];
        }
        recent.into_iter().map(|q| {
            q.owe = false;
            Packet { from: me, to: q.from, first, ack: q.got, name: name.clone(), lines: lines.clone() }.encode()
        }).collect()
    }

    pub fn hold_controls(&mut self, now: f64) {
        // SAFETY: plain queries of the live keyboard.
        let down = [ENTER, ESC].iter().any(|vk| unsafe { GetAsyncKeyState(*vk as i32) } < 0);
        if self.holding(down, now) {
            block_controls();
        }
    }

    fn holding(&mut self, down: bool, now: f64) -> bool {
        if self.typing() || (down && now < self.hold_until) {
            self.hold_until = now + 200.0;
        }
        now < self.hold_until
    }

    pub fn draw(&self, now: f64) {
        let seen = self.seen(now);
        if seen <= 0.0 {
            return;
        }
        let most = row_width(aspect());
        let rows = self.rows(most);
        let height = ROW * rows.len() as f32;
        let top = BOTTOM - height;
        if !rows.is_empty() {
            game::rect(X, top - PAD, W, height + PAD * 2.0, faded(0x1210_18A0, seen));
        }
        for (i, (row, name, colour)) in rows.iter().enumerate() {
            let y = top + ROW * i as f32;
            game::text(row, X + PAD, y, SCALE, faded(*colour, seen), Align::Left);
            if let Some((name, tint)) = name.as_ref().filter(|n| row.starts_with(&n.0)) {
                game::text(name, X + PAD, y, SCALE, faded(*tint, seen), Align::Left);
            }
        }
        let Some(draft) = &self.draft else { return };
        let rows = wrap(&format!("Say: {draft}{}_", self.accent.map(String::from).unwrap_or_default()), most);
        let (y, height) = (BOTTOM + PAD * 2.0, ROW * rows.len() as f32);
        game::rect(X, y, W, height + PAD * 2.0, 0x1210_18E6);
        game::rect(X, y, 0.002, height + PAD * 2.0, 0xFF5F_A2FF);
        for (i, row) in rows.iter().enumerate() {
            let caret = i + 1 < rows.len() || now % 1000.0 < 600.0;
            let row = if caret { row } else { &row[..row.len() - 1] };
            game::text(row, X + PAD, y + PAD + ROW * i as f32, SCALE, 0xFFFF_FFFF, Align::Left);
        }
        let under = y + height + PAD * 2.0 + 0.004;
        game::text("Enter to send, Esc to cancel", X + W, under, 0.26, 0xC8C4_D0FF, Align::Right);
    }

    fn seen(&self, now: f64) -> f32 {
        if self.typing() { 1.0 } else { ((self.shown_at + STAY_MS + FADE_MS - now) / FADE_MS).clamp(0.0, 1.0) as f32 }
    }

    #[allow(clippy::type_complexity)]
    fn rows(&self, most: f32) -> Vec<(String, Option<(String, u32)>, u32)> {
        let mut rows = Vec::new();
        for l in &self.lines {
            let name = l.name.as_ref().map(|n| (format!("{n}:"), if l.mine { 0x8FD3_FFFF } else { 0xFFB3_D1FF }));
            let colour = if name.is_some() { 0xFFFF_FFFF } else { 0xFFE0_8AFF };
            let whole = name.as_ref().map_or(l.text.clone(), |n| format!("{} {}", n.0, l.text));
            for (i, row) in wrap(&whole, most).into_iter().enumerate() {
                rows.push((row, name.clone().filter(|_| i == 0), colour));
            }
        }
        rows.split_off(rows.len().saturating_sub(MOST_ROWS))
    }
}

const SHOWN: usize = 5;
const STAY_MS: f64 = 8000.0;
const FADE_MS: f64 = 1000.0;
const X: f32 = 0.715;
const W: f32 = 0.27;
const BOTTOM: f32 = 0.72;
const MOST_ROWS: usize = 12;
const ROW: f32 = 0.023;
const PAD: f32 = 0.006;
const SCALE: f32 = 0.32;

fn faded(rgba: u32, seen: f32) -> u32 {
    rgba & !0xFF | ((rgba & 0xFF) as f32 * seen) as u32
}

fn aspect() -> f32 {
    let told = if game::exists("_GET_ASPECT_RATIO") { game::unf(game::call("_GET_ASPECT_RATIO", &[])[0]) } else { 0.0 };
    if (1.2..4.0).contains(&told) { told } else { 1.6 }
}

fn row_width(aspect: f32) -> f32 {
    (W - PAD * 2.0) * aspect / (SCALE * 0.06) * 0.95
}

#[rustfmt::skip]
const WIDTHS: [u8; 95] = [
    21, 22, 30, 45, 41, 62, 61, 18, 23, 23, 32, 52, 17, 31, 17, 30, 41, 41, 41, 41, 41, 41, 41, 41, 41, 41, 17, 17, 52, 52, 52, 34,
    72, 49, 44, 47, 53, 39, 37, 52, 54, 20, 27, 44, 36, 68, 57, 57, 43, 57, 45, 40, 40, 52, 47, 71, 45, 42, 43, 23, 29, 23, 52, 32,
    21, 39, 45, 35, 45, 40, 24, 45, 43, 19, 19, 38, 19, 65, 43, 45, 45, 45, 27, 32, 26, 43, 36, 55, 35, 37, 34, 23, 18, 23, 52,
];

/// How much of the screen's width `text` takes at `scale`, measured as the rows above are: for tests of other panels.
#[cfg(test)]
pub(crate) fn wide(text: &str, scale: f32, aspect: f32) -> f32 {
    text.chars().map(width).sum::<f32>() * scale * 0.06 / aspect / 0.95
}

fn width(c: char) -> f32 {
    (c as usize).checked_sub(32).and_then(|i| WIDTHS.get(i)).map_or(0.75, |w| f32::from(*w) / 100.0)
}

fn wrap(text: &str, most: f32) -> Vec<String> {
    let mut rows = vec![String::new()];
    let mut used = 0.0;
    for word in text.split_inclusive(' ') {
        let whole: f32 = word.trim_end().chars().map(width).sum();
        if used > 0.0 && used + whole > most {
            rows.push(String::new());
            used = 0.0;
        }
        for c in word.chars() {
            if used > 0.0 && c != ' ' && used + width(c) > most {
                rows.push(String::new());
                used = 0.0;
            }
            rows.last_mut().unwrap().push(c);
            used += width(c);
        }
    }
    rows
}

const CONTROLS: &str = "
    ACCURATE_AIM AIM ATTACK CINEMATIC_CAM_LR CINEMATIC_CAM_UD CONTEXT CONTEXT_A CONTEXT_B CONTEXT_LT CONTEXT_RT
    CONTEXT_SECONDARY CONTEXT_X CONTEXT_Y COVER DETONATE DIVE DUCK ENTER FRONTEND_CANCEL FRONTEND_LEFT FRONTEND_NAV_DOWN
    FRONTEND_NAV_UP FRONTEND_PAUSE FRONTEND_PAUSE_ALTERNATE FRONTEND_RIGHT FRONTEND_RIGHT_AXIS_X FRONTEND_RIGHT_AXIS_Y
    FRONTEND_RT GAME_MENU_ACCEPT GAME_MENU_CANCEL GAME_MENU_DECREASE_AMOUNT GAME_MENU_DOWN GAME_MENU_EXTRA_OPTION
    GAME_MENU_INCREASE_AMOUNT GAME_MENU_LEFT GAME_MENU_LEFT_AXIS_X GAME_MENU_LEFT_AXIS_Y GAME_MENU_LS GAME_MENU_OPTION
    GAME_MENU_RIGHT GAME_MENU_RIGHT_AXIS_X GAME_MENU_RIGHT_AXIS_Y GAME_MENU_RS GAME_MENU_STICK_DOWN GAME_MENU_STICK_LEFT
    GAME_MENU_STICK_RIGHT GAME_MENU_STICK_UP GAME_MENU_TAB_LEFT GAME_MENU_TAB_LEFT_SECONDARY GAME_MENU_TAB_RIGHT
    GAME_MENU_TAB_RIGHT_SECONDARY GAME_MENU_UP HUD_QUICK_SELECT_ENTER_MODIFY_MODE HUD_QUICK_SELECT_NEXT_ITEM
    HUD_QUICK_SELECT_PREV_ITEM HUD_QUICK_SELECT_QUICK_USE_PRIMARY HUD_QUICK_SELECT_QUICK_USE_SECONDARY INSPECT_LR INSPECT_UD
    INSPECT_ZOOM INTERACT_LOCKON INTERACT_LOCKON_NEG INTERACT_LOCKON_STUDY_BINOCULARS JUMP LOOK_BEHIND LOOK_DOWN_ONLY
    LOOK_LEFT_ONLY LOOK_LR LOOK_RIGHT_ONLY LOOK_UD LOOK_UP_ONLY MAP MELEE_ATTACK MELEE_ATTACK_LIGHT MELEE_BLOCK MELEE_GRAPPLE
    MELEE_GRAPPLE_ATTACK MINIGAME_ARCADE_PAUSE MINIGAME_ARCADE_SURVIVOR_SPRINT MINIGAME_FISHING_LEFT_AXIS_X
    MINIGAME_FISHING_RELEASE_FISH MINIGAME_FISHING_RIGHT_AXIS_X MINIGAME_FISHING_RIGHT_AXIS_Y MINIGAME_QUIT MOVE_DOWN_ONLY
    MOVE_LEFT_ONLY MOVE_LR MOVE_RIGHT_ONLY MOVE_UD MOVE_UP_ONLY NEXT_WEAPON OPEN_WHEEL_MENU PARACHUTE_DEPLOY PARACHUTE_DETACH
    PARACHUTE_PITCH_DOWN_ONLY PARACHUTE_PITCH_UD PARACHUTE_PITCH_UP_ONLY PARACHUTE_TURN_LEFT_ONLY PARACHUTE_TURN_LR
    PARACHUTE_TURN_RIGHT_ONLY PHONE PICKUP PREV_WEAPON QUICK_THROW_AIM RELOAD REVEAL_HUD SCOPED_DETONATE SCRIPT_LB
    SCRIPT_LEFT_AXIS_X SCRIPT_LEFT_AXIS_Y SCRIPT_LT SCRIPT_PAD_DOWN SCRIPT_PAD_LEFT SCRIPT_PAD_RIGHT SCRIPT_RB SCRIPT_RDOWN
    SCRIPT_RIGHT_AXIS_X SCRIPT_RIGHT_AXIS_Y SCRIPT_RRIGHT SCRIPT_RS SCRIPT_RT SCRIPT_RUP SELECT_RADAR_MODE SKIP_CUTSCENE
    SNIPER_ZOOM SNIPER_ZOOM_IN_ONLY SNIPER_ZOOM_IN_SECONDARY SNIPER_ZOOM_OUT_ONLY SNIPER_ZOOM_OUT_SECONDARY SPECIAL_ABILITY
    SPRINT SWITCH_SHOULDER VEH_ACCELERATE VEH_AIM VEH_ATTACK VEH_BOAT_ACCELERATE VEH_BOAT_AIM VEH_BOAT_ATTACK VEH_BOAT_BRAKE
    VEH_BOAT_TURN_LR VEH_BRAKE VEH_CAR_ACCELERATE VEH_CAR_AIM VEH_CAR_ATTACK VEH_CAR_BRAKE VEH_CAR_TURN_LR VEH_EXIT
    VEH_FLY_PITCH_UD VEH_FLY_ROLL_LR VEH_FLY_SELECT_TARGET_LEFT VEH_FLY_SELECT_TARGET_RIGHT VEH_FLY_THROTTLE_DOWN
    VEH_FLY_THROTTLE_UP VEH_FLY_YAW_LEFT VEH_FLY_YAW_RIGHT VEH_HANDBRAKE VEH_HEADLIGHT_NEXT VEH_HORN VEH_JUMP
    VEH_MOVE_LEFT_ONLY VEH_MOVE_LR VEH_MOVE_RIGHT_ONLY VEH_MOVE_UD VEH_MOVE_UP_ONLY VEH_PASSENGER_AIM VEH_PASSENGER_ATTACK
    VEH_PLANE_PITCH_UD VEH_PLANE_PITCH_UP_ONLY VEH_PLANE_ROLL_LR VEH_PUSHBIKE_FRONT_BRAKE VEH_PUSHBIKE_PEDAL
    VEH_PUSHBIKE_REAR_BRAKE VEH_PUSHBIKE_SPRINT VIEWFINDER_TAKE_PHOTO";

fn controls() -> &'static [u32] {
    static HASHES: OnceLock<Vec<u32>> = OnceLock::new();
    HASHES.get_or_init(|| CONTROLS.split_whitespace().map(|n| game::hash(&format!("INPUT_{n}")) as u32).collect())
}

pub fn block_controls() {
    if game::exists("UI_DISABLE_MENU_CONTROLS") {
        game::hold_controls();
    }
    if game::exists("DISABLE_CONTROL_ACTION") {
        for c in controls() {
            game::call("DISABLE_CONTROL_ACTION", &[0, (*c).into(), 1]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(name: &str) -> Chat {
        Chat::new(name, || Some(" pasted\r\n\u{7}text\u{200B} ".into()))
    }

    fn press(vk: u32, text: &str) -> Press {
        Press { vk, text: text.into(), dead: false, repeat: false, alt: false, at: Instant::now() }
    }

    fn write(c: &mut Chat, text: &str, now: f64) {
        assert!(c.press(&press(OPENS, "t"), true, now));
        c.typed(text, false);
        assert!(c.press(&press(ENTER, "\r"), true, now));
    }

    fn heard(c: &Chat) -> Vec<&str> {
        c.lines.iter().filter(|l| !l.mine).map(|l| l.text.as_str()).collect()
    }

    fn settle(a: &mut Chat, b: &mut Chat, now: &mut f64) {
        for _ in 0..20 {
            *now += 400.0;
            a.outgoing(*now).iter().for_each(|p| assert!(b.hear(p, *now)));
            b.outgoing(*now).iter().for_each(|p| assert!(a.hear(p, *now)));
        }
    }

    #[test]
    fn t_opens_enter_sends_and_escape_cancels() {
        let mut c = chat("Me");
        assert!(!c.press(&press(OPENS, "t"), false, 0.0) && !c.typing());
        assert!(!c.press(&press(ENTER, "\r"), true, 0.0) && !c.typing(), "the phone's");
        assert!(!c.press(&press(0x57, "w"), true, 0.0));
        assert!(c.press(&press(OPENS, "t"), true, 0.0) && c.typing());
        assert!(c.press(&Press { repeat: true, ..press(OPENS, "t") }, true, 0.0) && c.draft.as_deref() == Some(""));
        assert!(c.press(&Press { repeat: true, ..press(ENTER, "\r") }, true, 0.0) && c.typing());
        for k in ["H", "i", "", "x"] {
            assert!(c.press(&press(0x48, k), true, 0.0));
        }
        assert!(c.press(&press(OPENS, "t"), true, 0.0) && c.draft.as_deref() == Some("Hixt"), "a letter like any other");
        c.press(&press(BACK, "\u{8}"), true, 0.0);
        assert!(c.press(&press(BACK, "\u{8}"), true, 0.0));
        assert_eq!(c.draft.as_deref(), Some("Hi"));
        assert!(c.press(&press(ENTER, "\r"), true, 0.0) && !c.typing());
        assert_eq!(c.waiting, ["Hi"]);
        write(&mut c, "  ", 0.0);
        c.press(&press(OPENS, "t"), true, 0.0);
        c.typed("no", false);
        assert!(c.press(&press(ESC, "\u{1B}"), true, 0.0) && !c.typing());
        assert_eq!((c.waiting.len(), c.lines.len()), (1, 1));
    }

    #[test]
    fn shortcuts_old_keys_and_f6_are_left_alone() {
        let mut c = chat("Me");
        assert!(!c.press(&Press { alt: true, ..press(OPENS, "") }, true, 0.0));
        assert!(!c.press(&Press { repeat: true, ..press(OPENS, "t") }, true, 0.0));
        if let Some(at) = Instant::now().checked_sub(Duration::from_secs(5)) {
            assert!(!c.press(&Press { at, ..press(OPENS, "t") }, true, 0.0));
        }
        c.press(&press(OPENS, "t"), true, 0.0);
        assert!(!c.press(&press(0x74, ""), true, 0.0) && c.typing());
        assert!(!c.press(&press(crate::menu::F6, ""), true, 0.0) && !c.typing());
    }

    #[test]
    fn pasting_and_long_lines_are_cleaned_and_cut() {
        let mut c = chat("Me");
        c.key(OPENS, true, 0.0);
        c.typed("\u{16}", false);
        assert_eq!(c.draft.as_deref(), Some("pasted  text"));
        c.typed(&"é".repeat(300), false);
        assert_eq!(c.draft.as_ref().unwrap().chars().count(), MOST);
        c.typed("\u{16}", false);
        assert_eq!(c.draft.as_ref().unwrap().chars().count(), MOST);
    }

    #[test]
    fn accents_join_their_letter() {
        let mut c = chat("Me");
        c.key(OPENS, true, 0.0);
        for (text, dead) in
            [("´", true), ("", false), ("e", false), ("^", true), (" ", false), ("~", true), ("x", false), ("'", true), ("'", true)]
        {
            c.typed(text, dead);
        }
        assert_eq!(c.draft.as_deref(), Some("é^~x'"));
        c.key(BACK, true, 0.0);
        c.typed("e", false);
        assert_eq!(c.draft.as_deref(), Some("é^~x'e"));
    }

    #[test]
    fn this_keyboard_makes_characters() {
        // SAFETY: a plain query.
        let layout = unsafe { GetKeyboardLayout(0) };
        let mut keys = [0u8; 256];
        let plain = characters(0x41, &keys, layout);
        assert_eq!(characters(0x10, &keys, layout), (String::new(), false));
        keys[0x10] = 0x80;
        let shifted = characters(0x41, &keys, layout);
        assert!(plain.0 != shifted.0 && plain.0.to_uppercase() == shifted.0);
        keys = [0; 256];
        keys[0x14] = 1; // Caps Lock on.
        assert_eq!(characters(0x41, &keys, layout), shifted);
        keys = [0; 256];
        keys[CTRL] = 0x80;
        assert_eq!(characters(0x56, &keys, layout).0, "\u{16}");
    }

    #[test]
    fn held_keys_count_as_repeats_until_let_go() {
        assert!(!Press::read(0xE8, true).unwrap().repeat);
        assert!(Press::read(0xE8, true).unwrap().repeat);
        assert!(Press::read(0xE8, false).is_none());
        assert!(!Press::read(0xE8, true).unwrap().repeat);
    }

    #[test]
    fn every_line_arrives_once_and_in_order_over_a_bad_line() {
        let mut seed = 1u32;
        let mut dice = move |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % n
        };
        let mut c = [chat("A"), chat("B")];
        let mut air: Vec<(f64, usize, Vec<u8>)> = Vec::new();
        let (mut seen, mut now) = ([Vec::new(), Vec::new()], 0.0);
        let mut lost = 0;
        for step in 0..20_000 {
            now += 16.0;
            if step % 100 == 0 && step < 5000 {
                for c in &mut c {
                    write(c, &format!("line {}", step / 100), now);
                }
            }
            for (from, side) in c.iter_mut().enumerate() {
                for p in side.outgoing(now) {
                    let copies = dice(3);
                    lost += u32::from(copies == 0);
                    for _ in 0..copies {
                        air.push((now + f64::from(dice(1000)), 1 - from, p.clone()));
                    }
                }
            }
            let due: Vec<_>;
            (due, air) = air.into_iter().partition(|p| p.0 <= now);
            for (_, to, p) in due {
                c[to].lines.clear();
                assert!(c[to].hear(&p, now));
                seen[to].extend(heard(&c[to]).into_iter().map(String::from));
            }
        }
        let all: Vec<String> = (0..50).map(|i| format!("line {i}")).collect();
        assert_eq!(seen[0], all);
        assert_eq!(seen[1], all);
        assert!(lost > 50, "{lost}");
        assert!(c.iter_mut().all(|c| c.waiting.is_empty() && c.outgoing(now + 1e6).is_empty()));
    }

    #[test]
    fn either_side_may_restart() {
        let (mut a, mut b, mut now) = (chat("A"), chat("B"), 0.0);
        write(&mut a, "one", now);
        write(&mut b, "two", now);
        let late = b.outgoing(now).remove(0);
        a.hear(&late, now);
        settle(&mut a, &mut b, &mut now);
        assert_eq!((heard(&a), heard(&b)), (vec!["two"], vec!["one"]));
        b = chat("B");
        write(&mut b, "back", now);
        let p = b.outgoing(now).remove(0);
        a.hear(&p, now);
        a.hear(&late, now);
        write(&mut a, "welcome", now);
        settle(&mut a, &mut b, &mut now);
        assert_eq!((heard(&a), heard(&b)), (vec!["two", "back"], vec!["welcome"]));
        a.start_over();
        write(&mut a, "me too", now);
        settle(&mut a, &mut b, &mut now);
        write(&mut b, "good", now);
        settle(&mut a, &mut b, &mut now);
        assert_eq!((heard(&a), heard(&b)), (vec!["two", "back", "good"], vec!["welcome", "me too"]));
    }

    #[test]
    fn a_friend_who_takes_turns_with_another_is_heard_again() {
        let (mut host, mut a, mut b, mut now) = (chat("H"), chat("A"), chat("B"), 0.0);
        for (first, text) in [(true, "a1"), (false, "b1"), (true, "a2")] {
            let friend = if first { &mut a } else { &mut b };
            write(friend, text, now);
            for _ in 0..3 {
                settle(&mut host, friend, &mut now);
            }
        }
        assert_eq!(heard(&host), ["a1", "b1", "a2"]);
    }

    #[test]
    fn in_a_lobby_everyone_hears_everyone_once_and_lines_wait_for_all() {
        let mut c: Vec<Chat> = ["H", "A", "B", "C"].map(chat).into_iter().collect();
        c.iter_mut().for_each(|c| c.expect(3, 0.0));
        let mut now = 0.0;
        let round = |c: &mut Vec<Chat>, now: &mut f64, deaf: Option<usize>| {
            *now += 400.0;
            for from in 0..c.len() {
                for p in c[from].outgoing(*now) {
                    for to in (0..c.len()).filter(|&t| t != from && Some(t) != deaf) {
                        assert!(c[to].hear(&p, *now));
                    }
                }
            }
        };
        for (i, who) in [(0, "h1"), (1, "a1"), (2, "b1"), (3, "c1")] {
            write(&mut c[i], who, now);
        }
        round(&mut c, &mut now, Some(3));
        for _ in 0..10 {
            round(&mut c, &mut now, None);
        }
        let mut got: Vec<Vec<&str>> = c.iter().map(|c| { let mut h = heard(c); h.sort(); h }).collect();
        got.iter_mut().for_each(|h| h.dedup());
        assert_eq!(got[0], ["a1", "b1", "c1"]);
        assert_eq!(got[1], ["b1", "c1", "h1"]);
        assert_eq!(got[3], ["a1", "b1", "h1"]);
        assert!(c.iter().all(|c| heard(c).len() == 3), "each line once");
        assert!(c.iter().all(|c| c.waiting.is_empty()), "everyone said they have them");
    }

    #[test]
    fn a_line_waits_for_who_stays_when_another_leaves() {
        let (mut host, mut a, mut b, mut now) = (chat("H"), chat("A"), chat("B"), 0.0);
        host.expect(2, now);
        write(&mut host, "one", now);
        for _ in 0..3 {
            settle(&mut host, &mut a, &mut now);
            settle(&mut host, &mut b, &mut now);
        }
        write(&mut host, "two", now);
        let p = host.outgoing(now);
        p.iter().for_each(|p| assert!(a.hear(p, now)));
        host.expect(1, now);
        a.outgoing(now).iter().for_each(|p| assert!(host.hear(p, now)));
        for _ in 0..3 {
            settle(&mut host, &mut b, &mut now);
        }
        assert_eq!(heard(&b), ["one", "two"]);
        assert!(host.waiting.is_empty());
        host.expect(1, now + LATE_MS);
        assert_eq!(host.expected, 1);
    }

    #[test]
    fn who_leaves_and_comes_back_at_once_sees_no_line_twice() {
        let (mut host, mut a, mut b, mut now) = (chat("H"), chat("A"), chat("B"), 0.0);
        host.expect(2, now);
        write(&mut host, "one", now);
        settle(&mut host, &mut a, &mut now);
        a.start_over();
        write(&mut a, "back", now);
        settle(&mut host, &mut a, &mut now);
        settle(&mut host, &mut b, &mut now);
        assert_eq!((heard(&a), heard(&host)), (vec!["one"], vec!["back"]));
    }

    #[test]
    fn lines_for_nobody_are_kept_within_bounds_and_fit_a_packet() {
        let (mut a, mut b, mut now) = (chat(&"A".repeat(20)), chat("B"), 0.0);
        for i in 0..MOST_WAITING + 8 {
            write(&mut a, &format!("{i:03}{}", "Щ".repeat(200)), now);
        }
        assert_eq!((a.waiting.len(), a.first), (MOST_WAITING, 9));
        assert!(a.outgoing(now)[0].len() <= MOST_BYTES);
        settle(&mut a, &mut b, &mut now);
        assert!(a.waiting.is_empty());
        assert_eq!(b.peers[0].got as usize, MOST_WAITING + 8);
        assert!(heard(&b)[SHOWN - 1].starts_with("039"));
    }

    #[test]
    fn malformed_packets_are_refused() {
        let good = Packet { from: 5, to: 6, first: 1, ack: 2, name: "Bro".into(), lines: vec!["hé".into(), "there".into()] };
        let whole = good.encode();
        assert_eq!(Packet::decode(&whole), Some(good));
        for cut in 0..whole.len() {
            assert_eq!(Packet::decode(&whole[..cut]).is_some(), cut == 29 || cut == 34, "{cut}");
        }
        let make = |from, first, text: &str| Packet { from, to: 0, first, ack: 0, name: "B".into(), lines: vec![text.into()] };
        for bad in [make(0, 1, "x"), make(1, 0, "x"), make(1, u32::MAX, "x"), make(1, 1, &"x".repeat(MOST + 1))] {
            assert!(Packet::decode(&bad.encode()).is_none());
        }
        let mut c = chat("Me");
        assert!(c.hear(&make(1, 1, "a\u{1b}[0m\n\u{202E}b").encode(), 0.0));
        assert_eq!(heard(&c), ["a[0m b"]);
        for i in 0..whole.len() {
            for v in 0..=255 {
                let mut p = whole.clone();
                p[i] = v;
                c.hear(&p, 0.0);
                c.outgoing(0.0);
            }
        }
        write(&mut c, "hi", 0.0);
        let wild = Packet { to: c.me, ack: u32::MAX, ..make(0xABCD_EF01, u32::MAX - 1, "x") };
        assert!(c.hear(&wild.encode(), 0.0));
        assert_eq!((c.first, c.waiting.len()), (2, 0));
    }

    #[test]
    fn long_lines_wrap_inside_the_box() {
        let wide = |r: &String| r.trim_end().chars().map(width).sum::<f32>();
        for aspect in [1.333, 1.778, 2.389] {
            let most = row_width(aspect);
            for text in ["W".repeat(MOST), "the quick brown fox ".repeat(6), "Ж".repeat(MOST), "ab ".repeat(60)] {
                let rows = wrap(&text, most);
                assert!(rows.len() > 1 && rows.iter().all(|r| wide(r) <= most + 0.001), "{rows:?}");
                assert_eq!(rows.concat(), text);
            }
        }
        assert_eq!(wrap("hello there friend", width('h') * 11.0), ["hello there ", "friend"]);
        assert_eq!(wrap("", 5.0), [""]);
        let mut c = chat("Me");
        for _ in 0..9 {
            write(&mut c, &"W".repeat(MOST), 0.0);
        }
        assert_eq!((c.lines.len(), c.rows(row_width(1.333)).len()), (SHOWN, MOST_ROWS));
        assert!(BOTTOM - ROW * MOST_ROWS as f32 - PAD > 0.43);
    }

    #[test]
    fn it_fades_and_comes_back() {
        let mut c = chat("Me");
        assert_eq!(c.seen(0.0), 0.0);
        c.say("Friend joined", 1000.0);
        assert_eq!((c.seen(1000.0), c.seen(8999.0), c.seen(10_000.0)), (1.0, 1.0, 0.0));
        assert!((c.seen(9500.0) - 0.5).abs() < 0.01);
        c.key(OPENS, true, 60_000.0);
        assert_eq!(c.seen(90_000.0), 1.0);
        c.key(ESC, true, 90_000.0);
        assert!(c.seen(90_500.0) > 0.0 && c.seen(91_001.0) == 0.0);
        assert_eq!(faded(0x1122_3380, 0.5), 0x1122_3340);
    }

    #[test]
    fn controls_stay_off_until_the_closing_key_is_up() {
        let mut c = chat("Me");
        assert!(!c.holding(true, 0.0));
        c.key(OPENS, true, 0.0);
        assert!(c.holding(false, 10.0));
        c.key(ESC, true, 20.0);
        assert!(c.holding(true, 150.0) && c.holding(true, 300.0) && c.holding(false, 450.0));
        assert!(!c.holding(false, 600.0) && !c.holding(true, 700.0));
    }

    #[test]
    fn control_names_hash_as_the_games_scripts_do() {
        let has = |h: u32| controls().contains(&h);
        assert!([0x4D8F_B4C1, 0xD82E_0BD2, 0xFEFA_B9B4, 0x8FFC_75D6, 0xDE54_E22B].into_iter().all(has));
        assert!(controls().len() > 150);
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let good = Packet { from: 5, to: 6, first: 1, ack: 2, name: "Bro".into(), lines: vec!["hé".into(), "there".into()] };
        let mut c = chat("Me");
        write(&mut c, "hi", 0.0);
        crate::state::shaken(&[good.encode()], |b| {
            c.hear(b, 0.0);
            c.outgoing(0.0);
        });
        assert!(c.lines.len() <= SHOWN && c.peers.len() <= MOST_PEERS);
    }
}
