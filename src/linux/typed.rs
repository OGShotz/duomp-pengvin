//! What is typed into the chat, in the player's own keyboard layout. Pengvin hands a mod the letters it asks for;
//! the keys themselves come apart from them, some a moment before and some after.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use crate::chat::Press;

static ON: AtomicBool = AtomicBool::new(false);
/// Keys that should have given a letter since the last letter came.
static MISSED: AtomicU32 = AtomicU32::new(0);
const ENOUGH: u32 = 3;

/// The letters that came by now go to Duomp, as presses of no key.
pub fn pass_on() {
    if !ON.load(Relaxed) {
        return;
    }
    let Some(h) = super::host() else { return };
    let mut some = [0u32; 64];
    // SAFETY: Pengvin writes no more than there is room for.
    let n = unsafe { (h.input_ext.drain_typed)(h.input_ext.ctx, some.as_mut_ptr(), some.len()) }.min(some.len());
    for c in some[..n].iter().filter_map(|c| char::from_u32(*c)).filter(|c| !c.is_control()) {
        MISSED.store(0, Relaxed);
        crate::plugin::press(letter(c));
    }
}

fn letter(c: char) -> Press {
    Press { vk: 0, text: c.into(), dead: false, repeat: false, alt: false, at: std::time::Instant::now() }
}

/// Whether a key's own letter, which is that of a US keyboard, is left out because Pengvin gives the right one.
/// What was typed before a key such as Enter goes first.
pub fn instead_of(p: &Press) -> bool {
    if !ON.load(Relaxed) {
        return false;
    }
    pass_on();
    p.text.chars().next().is_some_and(|c| !c.is_control()) && MISSED.fetch_add(1, Relaxed) < ENOUGH
}

/// Asks for letters while the chat is open, and only then.
pub fn want(on: bool) {
    if ON.swap(on, Relaxed) == on {
        return;
    }
    MISSED.store(0, Relaxed);
    if let Some(h) = super::host() {
        // SAFETY: a plain switch.
        unsafe { (h.input_ext.set_want_text)(h.input_ext.ctx, on) };
    }
}
