#[cfg(any(windows, test))]
mod diary;
pub mod handover;
pub mod joinsave;
pub mod lag;
pub mod link;
mod pace;
pub mod motion;
pub mod saves;
pub mod state;
#[cfg(windows)]
mod ambience;
#[cfg(windows)]
pub mod arms;
#[cfg(windows)]
mod body;
#[cfg(windows)]
mod map;
#[cfg(windows)]
mod mark;
#[cfg(windows)]
mod race;
#[cfg(windows)]
mod carry;
#[cfg(windows)]
mod radio;
#[cfg(windows)]
pub mod referee;
#[cfg(windows)]
mod lobby;
#[cfg(windows)]
mod rivals;
#[cfg(windows)]
#[cfg(windows)]
mod cars;
#[cfg(windows)]
mod damage;
#[cfg(windows)]
mod doors;
#[cfg(windows)]
mod boot;
#[cfg(windows)]
mod chat;
#[cfg(windows)]
#[cfg(all(windows, feature = "dev"))]
mod dev;
#[cfg(windows)]
mod emotes;
#[cfg(windows)]
mod exact;
#[cfg(windows)]
mod safely;
#[cfg(windows)]
mod starts;
#[cfg(windows)]
mod game;
#[cfg(windows)]
mod heat;
#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod outfits;
#[cfg(windows)]
mod menu;
#[cfg(windows)]
mod missions;
#[cfg(windows)]
pub mod looks;
#[cfg(windows)]
mod presets;
#[cfg(windows)]
pub mod people;
pub mod police;
#[cfg(windows)]
pub mod moves;
#[cfg(windows)]
mod others;
#[cfg(windows)]
mod pause;
#[cfg(windows)]
mod tracks;
#[cfg(windows)]
mod travel;
#[cfg(windows)]
mod plugin;
#[cfg(windows)]
mod story;
mod things;
#[cfg(windows)]
mod unpaused;
#[cfg(windows)]
pub mod update;
#[cfg(windows)]
pub mod signed;
mod keys {
    pub use iroh::{PublicKey, SecretKey, Signature};
}
#[cfg(windows)]
mod vitals;
#[cfg(windows)]
mod weather;
#[cfg(windows)]
mod wine;
#[cfg(windows)]
mod world;
#[cfg(windows)]
mod guns;
#[cfg(windows)]
mod drivers;
#[cfg(windows)]
mod orders;
#[cfg(windows)]
mod room;
#[cfg(windows)]
mod screen;
#[cfg(windows)]
mod seats;
#[cfg(windows)]
mod signals;
#[cfg(windows)]
mod swing;
#[cfg(windows)]
mod tags;
#[cfg(windows)]
mod voice;
#[cfg(windows)]
mod pose;
#[cfg(windows)]
mod phone;
#[cfg(windows)]
mod icons;
#[cfg(windows)]
mod spent;
#[cfg(windows)]
mod turns;
#[cfg(windows)]
mod patch;
