use std::sync::atomic::Ordering::Relaxed;

use super::{App, Settings};
use crate::link::{HOST_ID, Id};
use crate::menu::Act;
use crate::state::kind::RULES as TAG;
use crate::{game, looks, paint::Paint, presets};

pub(super) struct Rule {
    id: u8,
    pub key: &'static str,
    name: &'static str,
    pub on: fn(&Settings) -> bool,
    pub put: fn(&mut Settings, bool),
    pub after: fn(&mut App),
}

pub(super) const RULES: &[Rule] = &[
    Rule { id: 1, key: "no_police", name: "No police or attackers", on: |s| s.no_police, put: |s, v| s.no_police = v, after: |_| {} },
    Rule { id: 2, key: "pvp", name: "PvP", on: |s| s.pvp, put: |s, v| s.pvp = v, after: |_| {} },
    Rule { id: 3, key: "share_paint", name: "Same car paint and tuning", on: |s| s.share_paint, put: |s, v| s.share_paint = v, after: |a| a.paint = Paint::default() },
    Rule { id: 6, key: "share_scenes", name: "Sitting and emotes", on: |s| s.share_scenes, put: |s, v| s.share_scenes = v, after: |_| {} },
    Rule { id: 7, key: "same_clothes", name: "Same clothes on street people", on: |s| s.same_clothes, put: |s, v| s.same_clothes = v, after: |a| looks::ON.store(a.set.same_clothes, Relaxed) },
    Rule { id: 8, key: "run_in_menus", name: "World keeps going behind the map", on: |s| s.run_in_menus, put: |s, v| s.run_in_menus = v, after: |a| if a.set.run_in_menus { a.world_goes_on() } else { crate::unpaused::off() } },
    Rule { id: 9, key: "same_cars", name: "Police cars and taxis", on: |s| s.same_cars, put: |s, v| s.same_cars = v, after: |a| presets::ON.store(a.set.same_cars, Relaxed) },
    Rule { id: 10, key: "share_load", name: "Bodies over the shoulder", on: |s| s.share_load, put: |s, v| s.share_load = v, after: |a| a.load.stop() },
    Rule { id: 11, key: "share_songs", name: "Same song on the radio", on: |s| s.share_songs, put: |s, v| s.share_songs = v, after: |_| {} },
    Rule { id: 12, key: "share_doors", name: "Shared doors", on: |s| s.share_doors, put: |s, v| s.share_doors = v, after: |_| {} },
    Rule { id: 13, key: "share_things", name: "Phone, bags and food in hands", on: |s| s.share_things, put: |s, v| s.share_things = v, after: |a| a.things.stop() },
    Rule { id: 14, key: "big_trucks", name: "Big trucks and trailers", on: |s| s.big_trucks, put: |s, v| s.big_trucks = v, after: |_| {} },
];

const EVERY_MS: f64 = 1000.0;
const VERSION: u8 = 1;
const MOST: usize = 64;
pub(super) const HOSTS: &str = "The host decides this one";

#[derive(Default)]
pub(super) struct Own {
    kept: Option<Vec<bool>>,
    told: Option<f64>,
}

fn all(set: &Settings) -> Vec<bool> {
    RULES.iter().map(|r| (r.on)(set)).collect()
}

fn encode(set: &Settings) -> Vec<u8> {
    let mut b = vec![TAG, VERSION];
    b.extend(RULES.iter().flat_map(|r| [r.id, (r.on)(set).into()]));
    b
}

fn decode(p: &[u8]) -> Option<Vec<(u8, bool)>> {
    let rest = p.strip_prefix(&[TAG, VERSION])?;
    if rest.len() % 2 != 0 || rest.len() > MOST * 2 || rest.chunks_exact(2).any(|c| c[1] > 1) {
        return None;
    }
    Some(rest.chunks_exact(2).map(|c| (c[0], c[1] == 1)).collect())
}

impl Rule {
    pub(super) fn id(&self) -> u8 {
        self.id
    }
}

impl App {
    /// Puts it into the game when it isn't there yet: the host may turn it on for someone who began without it.
    /// From a thread of its own, as the game's others have to stand still for that moment, this one too.
    fn world_goes_on(&self) {
        if self.set.guards {
            let log = self.log.clone();
            std::thread::spawn(move || crate::unpaused::start(&log));
        }
    }

    pub(super) fn follows(&self) -> bool {
        self.own.kept.is_some()
    }

    pub(super) fn hosts_to_decide(&self, act: Act) -> bool {
        self.follows() && matches!(act, Act::Police | Act::Pvp | Act::Paint) || matches!(act, Act::Switch(i) if self.hosts_switch(i))
    }

    pub(super) fn rules(&mut self, now: f64, connected: bool) {
        if self.link.is_none() || self.hosting {
            self.own_again();
        }
        if self.hosting && connected && self.own.told.is_none_or(|t| now - t >= EVERY_MS)
            && let Some(link) = &self.link
        {
            self.own.told = Some(now);
            link.send(encode(&self.set));
        }
    }

    pub(super) fn tell_rules(&mut self) {
        self.own.told = None;
    }

    pub(super) fn own_again(&mut self) {
        if let Some(own) = self.own.kept.take() {
            let own: Vec<_> = RULES.iter().zip(own).map(|(r, on)| (r.id, on)).collect();
            self.put_rules(&own, "own again");
        }
    }

    pub(super) fn hear_rules(&mut self, from: Id, p: &[u8]) -> bool {
        if p.first() != Some(&TAG) {
            return false;
        }
        if from == HOST_ID && !self.hosting && self.link.is_some()
            && let Some(theirs) = decode(p)
        {
            let first = !self.follows();
            if first {
                self.own.kept = Some(all(&self.set));
            }
            let changed = self.put_rules(&theirs, "host's");
            match changed[..] {
                [] => {}
                _ if first => self.say("The host's settings count in this game"),
                [(name, on)] => self.say(&format!("The host turned {} {name}", if on { "on:" } else { "off:" })),
                _ => self.say("The host changed some settings"),
            }
        }
        true
    }

    fn put_rules(&mut self, to: &[(u8, bool)], whose: &str) -> Vec<(&'static str, bool)> {
        let mut changed = Vec::new();
        for (id, on) in to {
            let Some(r) = RULES.iter().find(|r| r.id == *id && (r.on)(&self.set) != *on) else { continue };
            game::note(&format!("settings, {whose}: {} {}", r.key, if *on { "on" } else { "off" }));
            (r.put)(&mut self.set, *on);
            (r.after)(self);
            changed.push((r.name, *on));
        }
        changed
    }

    pub(super) fn save_settings(&mut self) {
        let now = all(&self.set);
        let put = |set: &mut Settings, to: &[bool]| RULES.iter().zip(to).for_each(|(r, on)| (r.put)(set, *on));
        if let Some(own) = &self.own.kept {
            put(&mut self.set, own);
        }
        self.set.save(&self.dir);
        put(&mut self.set, &now);
    }
}
