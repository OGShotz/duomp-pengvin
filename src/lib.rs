#[cfg(target_os = "linux")]
extern crate duomp_win as windows_sys;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub mod wire;
pub mod handover;
pub mod joinsave;
pub mod lag;
pub mod link;
mod pace;
pub mod motion;
pub mod saves;
pub mod state;
#[cfg(any(windows, target_os = "linux"))]
mod ambience;
#[cfg(any(windows, target_os = "linux"))]
pub mod arms;
#[cfg(any(windows, target_os = "linux"))]
mod body;
#[cfg(any(windows, target_os = "linux"))]
mod map;
#[cfg(any(windows, target_os = "linux"))]
mod mark;
#[cfg(any(windows, target_os = "linux"))]
mod race;
#[cfg(any(windows, target_os = "linux"))]
mod carry;
#[cfg(any(windows, target_os = "linux"))]
mod radio;
#[cfg(any(windows, target_os = "linux"))]
pub mod referee;
#[cfg(any(windows, target_os = "linux"))]
mod lobby;
#[cfg(any(windows, target_os = "linux"))]
mod rivals;
#[cfg(any(windows, target_os = "linux"))]
#[cfg(any(windows, target_os = "linux"))]
mod cars;
#[cfg(any(windows, target_os = "linux"))]
mod damage;
#[cfg(any(windows, target_os = "linux"))]
mod doors;
#[cfg(windows)]
mod boot;
#[cfg(target_os = "linux")]
use linux::boot;
#[cfg(any(windows, target_os = "linux"))]
mod chat;
#[cfg(any(windows, target_os = "linux"))]
#[cfg(all(windows, feature = "dev"))]
mod dev;
#[cfg(any(windows, target_os = "linux"))]
mod emotes;
#[cfg(any(windows, target_os = "linux"))]
mod exact;
#[cfg(any(windows, target_os = "linux"))]
mod safely;
#[cfg(any(windows, target_os = "linux"))]
mod starts;
#[cfg(any(windows, target_os = "linux"))]
mod game;
#[cfg(any(windows, target_os = "linux"))]
mod heat;
#[cfg(any(windows, target_os = "linux"))]
mod paint;
#[cfg(any(windows, target_os = "linux"))]
mod outfits;
#[cfg(any(windows, target_os = "linux"))]
mod menu;
#[cfg(any(windows, target_os = "linux"))]
mod missions;
#[cfg(any(windows, target_os = "linux"))]
pub mod looks;
#[cfg(any(windows, target_os = "linux"))]
mod presets;
#[cfg(any(windows, target_os = "linux"))]
pub mod people;
pub mod police;
#[cfg(any(windows, target_os = "linux"))]
pub mod moves;
#[cfg(any(windows, target_os = "linux"))]
mod others;
#[cfg(any(windows, target_os = "linux"))]
mod pause;
#[cfg(any(windows, target_os = "linux"))]
mod travel;
#[cfg(any(windows, target_os = "linux"))]
mod tracks;
#[cfg(any(windows, target_os = "linux"))]
mod plugin;
#[cfg(any(windows, target_os = "linux"))]
mod story;
mod things;
#[cfg(any(windows, target_os = "linux"))]
mod unpaused;
#[cfg(windows)]
pub mod update;
#[cfg(target_os = "linux")]
use linux::update;
#[cfg(windows)]
pub mod signed;
#[cfg(windows)]
mod keys {
    pub use iroh::{PublicKey, SecretKey, Signature};
}
#[cfg(any(windows, target_os = "linux"))]
mod vitals;
#[cfg(any(windows, target_os = "linux"))]
mod weather;
#[cfg(windows)]
mod wine;
#[cfg(target_os = "linux")]
use linux::wine;
#[cfg(any(windows, target_os = "linux"))]
mod world;
#[cfg(any(windows, target_os = "linux"))]
mod guns;
#[cfg(any(windows, target_os = "linux"))]
mod drivers;
#[cfg(windows)]
mod orders;
#[cfg(windows)]
mod room;
#[cfg(any(windows, target_os = "linux"))]
mod seats;
#[cfg(any(windows, target_os = "linux"))]
mod signals;
#[cfg(any(windows, target_os = "linux"))]
mod swing;
#[cfg(any(windows, target_os = "linux"))]
mod tags;
#[cfg(any(windows, target_os = "linux"))]
mod voice;
#[cfg(any(windows, target_os = "linux"))]
mod pose;
#[cfg(any(windows, target_os = "linux"))]
mod phone;
#[cfg(any(windows, target_os = "linux"))]
mod icons;
#[cfg(any(windows, target_os = "linux"))]
mod spent;
#[cfg(any(windows, target_os = "linux"))]
mod turns;
#[cfg(any(windows, target_os = "linux"))]
mod patch;
