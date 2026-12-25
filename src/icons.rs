//! Friends on the map: an icon for each of them, with their name. The minimap keeps it at its edge when they are far off.
//!
//! The two styles, the call for the name and how seldom an icon is moved are from FasterMP (playerblips.rs,
//! GPL-3.0-or-later). They are made as the race's are: only in a round on a script thread that may own things.
//!
//! An icon belongs to the script it was made in, and the rounds come inside many of them. To all others the game says
//! that it doesn't exist (DOES_BLIP_EXIST). Whether it is there is seen by where it is, which every script is told.
use std::collections::BTreeMap;
use std::ffi::{CString, c_char};

use crate::game;
use crate::link::Id;
use crate::motion::distance;

const EACH_MS: f64 = 250.0;
const AGAIN_MS: f64 = 5000.0;
const MOVED: f32 = 0.35;
/// More than this many made in five minutes: something is wrong, and the map is not to fill up.
const MOST: usize = 12;
const MOST_IN_MS: f64 = 300_000.0;
/// One the pause map also has in its list, so a friend can be picked there. By itself it is teal.
const STYLE: &str = "BLIP_STYLE_COMPANION";
/// On top of it: a blue dot.
const LOOK: &str = "BLIP_STYLE_FRIENDLY";
/// The table has no name for it: the words shown when an icon is pointed at.
const SET_LABEL: &str = "_0x6D506409F43F5177";

/// What the game reads the words from: a thing whose fourth method gives them. It copies them.
#[repr(C)]
struct Provider {
    methods: *const [usize; 4],
    text: *const c_char,
}
extern "win64" fn provided(this: *const Provider, _: u64) -> *const c_char {
    // SAFETY: the game calls it with the one `Game::name` gave it, while that waits.
    unsafe { (*this).text }
}

/// The game reads `~` and `<` as orders of its own.
fn label(name: &str) -> String {
    let t: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '~' | '<' | '>')).take(32).collect();
    if t.trim().is_empty() { "Friend".into() } else { t.trim().into() }
}

trait Maps {
    fn may(&mut self) -> bool;
    fn add(&mut self, at: [f32; 3]) -> Option<i32>;
    fn name(&mut self, icon: i32, name: &str);
    /// Where it is, if it is there.
    fn place(&mut self, icon: i32) -> Option<[f32; 3]>;
    fn put(&mut self, icon: i32, at: [f32; 3]);
    /// Whether it is gone.
    fn remove(&mut self, icon: i32) -> bool;
}

struct Game;
impl Maps for Game {
    fn may(&mut self) -> bool {
        ["BLIP_ADD_FOR_COORDS", "BLIP_ADD_MODIFIER", "SET_BLIP_COORDS", "GET_BLIP_COORDS", "REMOVE_BLIP", "DOES_BLIP_EXIST"].iter().all(|n| game::exists(n)) && game::owns_things()
    }
    fn add(&mut self, at: [f32; 3]) -> Option<i32> {
        let icon = game::call("BLIP_ADD_FOR_COORDS", &[game::hash(STYLE) & 0xFFFF_FFFF, game::xy(at), game::f(at[2])])[0] as i32;
        if matches!(icon, 0 | -1) {
            return None;
        }
        game::call("BLIP_ADD_MODIFIER", &[icon as u32 as u64, game::hash(LOOK) & 0xFFFF_FFFF]);
        Some(icon)
    }
    fn name(&mut self, icon: i32, name: &str) {
        let Ok(text) = CString::new(label(name)) else { return };
        if !game::exists(SET_LABEL) {
            return;
        }
        let methods = [0, 0, 0, provided as *const () as usize];
        let provider = Provider { methods: &methods, text: text.as_ptr() };
        let mut object = [0u64, 0, 0, &raw const provider as u64];
        game::call(SET_LABEL, &[icon as u32 as u64, object.as_mut_ptr() as u64]);
    }
    fn place(&mut self, icon: i32) -> Option<[f32; 3]> {
        game::blip_at(icon)
    }
    fn put(&mut self, icon: i32, at: [f32; 3]) {
        game::call("SET_BLIP_COORDS", &[icon as u32 as u64, game::xy(at), game::f(at[2])]);
    }
    fn remove(&mut self, icon: i32) -> bool {
        game::remove_blip(icon)
    }
}

pub struct Friend {
    pub id: Id,
    pub at: [f32; 3],
    pub name: String,
}

struct Icon {
    number: i32,
    name: String,
}

#[derive(Default)]
pub struct Icons {
    all: BTreeMap<Id, Icon>,
    old: Vec<i32>,
    looked: f64,
    /// Not before this: the game made none.
    again: f64,
    lately: Vec<f64>,
    made: u32,
    refused: u32,
}

impl Icons {
    /// Once per frame, with nobody when they are switched off. With the map open none comes or goes: its list would
    /// jump.
    pub fn run(&mut self, now: f64, friends: &[Friend], map_open: bool) {
        self.step(now, friends, map_open, &mut Game);
    }

    fn step(&mut self, now: f64, friends: &[Friend], map_open: bool, game: &mut impl Maps) {
        if self.all.is_empty() && self.old.is_empty() && friends.is_empty() || now - self.looked < EACH_MS && now >= self.looked {
            return;
        }
        self.looked = now;
        self.all.retain(|id, i| {
            let there = game.place(i.number).is_some();
            let stays = there && (map_open || friends.iter().any(|f| f.id == *id && label(&f.name) == i.name));
            if there && !stays { self.old.push(i.number) }
            stays
        });
        for f in friends {
            if let Some(i) = self.all.get(&f.id)
                && game.place(i.number).is_some_and(|at| distance(at, f.at) >= MOVED)
            {
                game.put(i.number, f.at);
                // Not taken from this script: again in the next round, which is another's.
                if game.place(i.number).is_some_and(|at| distance(at, f.at) >= MOVED) { self.looked = f64::MIN }
            }
        }
        let new = friends.iter().find(|f| !self.all.contains_key(&f.id) && f.at.iter().all(|v| v.is_finite() && v.abs() < 50_000.0));
        if map_open || self.old.is_empty() && new.is_none() || !game.may() {
            return;
        }
        let there = self.old.len();
        self.old.retain(|i| !game.remove(*i));
        // What is really gone from the map doesn't fill it up.
        let left = self.lately.len().saturating_sub(there - self.old.len());
        self.lately.truncate(left);
        let Some(f) = new.filter(|_| now >= self.again) else { return };
        self.lately.retain(|t| now - t < MOST_IN_MS);
        if self.lately.len() >= MOST {
            return;
        }
        self.lately.push(now);
        // One at a time, and not over and over where the game takes none.
        match game.add(f.at) {
            Some(number) => {
                let name = label(&f.name);
                game.name(number, &name);
                self.all.insert(f.id, Icon { number, name });
                self.made += 1;
            }
            None => {
                self.refused += 1;
                self.again = now + AGAIN_MS;
            }
        }
    }


    pub fn line(&self) -> String {
        format!("map icons {} made {} refused {} to go {}", self.all.len(), self.made, self.refused, self.old.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Pretend {
        /// Where, the name, and the script it belongs to.
        there: BTreeMap<i32, ([f32; 3], String, u32)>,
        /// The one running now: another one each time.
        script: u32,
        next: i32,
        closed: bool,
        full: bool,
        /// Never says where one is.
        blind: bool,
        calls: u32,
    }
    impl Maps for Pretend {
        fn may(&mut self) -> bool { !self.closed }
        fn add(&mut self, at: [f32; 3]) -> Option<i32> {
            self.calls += 1;
            self.next += 1;
            (!self.full).then(|| { self.there.insert(self.next, (at, String::new(), self.script)); self.next })
        }
        fn name(&mut self, icon: i32, name: &str) { self.there.get_mut(&icon).unwrap().1 = name.into() }
        fn place(&mut self, icon: i32) -> Option<[f32; 3]> { self.there.get(&icon).map(|t| t.0).filter(|_| !self.blind) }
        fn put(&mut self, icon: i32, at: [f32; 3]) {
            self.calls += 1;
            if let Some(t) = self.there.get_mut(&icon).filter(|t| t.2 == self.script) { t.0 = at }
        }
        fn remove(&mut self, icon: i32) -> bool {
            if self.there.get(&icon).is_some_and(|t| t.2 == self.script) { self.there.remove(&icon); }
            !self.there.contains_key(&icon)
        }
    }
    fn friend(id: Id, x: f32, name: &str) -> Friend {
        Friend { id, at: [x, 0.0, 5.0], name: name.into() }
    }

    #[test]
    fn the_styles_are_those_the_game_knows() {
        assert_eq!([STYLE, LOOK].map(|s| game::hash(s) & 0xFFFF_FFFF), [0x1936_5607, 0xFAAB_68A9]);
    }

    #[test]
    fn everyone_has_one_with_their_name_that_goes_along_and_goes_when_they_do() {
        let (mut i, mut g, mut now) = (Icons::default(), Pretend::default(), 1000.0);
        let mut go = |g: &mut Pretend, f: &[Friend], open: bool| for n in 0..400 { now += 16.0; g.script = n % 7 * 3 % 5; i.step(now, f, open, g) };
        let names = |g: &Pretend| g.there.values().map(|t| (t.0[0], t.1.clone())).collect::<Vec<_>>();
        go(&mut g, &[friend(1, 10.0, "An<na>"), friend(2, 20.0, " ~ ")], false);
        assert_eq!(names(&g), [(10.0, "Anna".into()), (20.0, "Friend".into())]);
        go(&mut g, &[friend(1, 90.0, "An<na>"), friend(2, 20.1, " ~ ")], false);
        assert_eq!(names(&g), [(90.0, "Anna".into()), (20.0, "Friend".into())]);
        // The game takes one away with the script it belonged to: a new one comes.
        g.there.remove(&1);
        go(&mut g, &[friend(1, 90.0, "Anna"), friend(2, 20.0, "Bo")], false);
        assert_eq!(names(&g).len(), 2);
        // With the map open they stay as they are.
        go(&mut g, &[friend(3, 5.0, "Cy")], true);
        assert_eq!(names(&g).len(), 2);
        g.closed = true;
        go(&mut g, &[], false);
        assert_eq!(names(&g).len(), 2, "only where it may be done");
        g.closed = false;
        go(&mut g, &[], false);
        assert!(g.there.is_empty());
    }

    #[test]
    fn whatever_the_game_says_the_map_never_fills_up() {
        let (mut i, mut g) = (Icons::default(), Pretend { blind: true, ..Pretend::default() });
        (0..15_000).for_each(|n| { g.script = n % 5; i.step(f64::from(n) * 16.0, &[friend(1, n as f32, "A")], false, &mut g) });
        assert!(g.there.len() <= MOST, "{}", g.there.len());
    }

    #[test]
    fn a_game_that_takes_none_is_not_asked_over_and_over_and_who_stands_still_costs_nothing() {
        let (mut i, mut g) = (Icons::default(), Pretend { full: true, ..Pretend::default() });
        (0..1000).for_each(|n| i.step(f64::from(n) * 16.0, &[friend(1, 1.0, "A")], false, &mut g));
        assert!((2..=5).contains(&g.calls) && i.made == 0, "{}", g.calls);
        g.full = false;
        (1000..2000).for_each(|n| i.step(f64::from(n) * 16.0, &[friend(1, 1.0, "A")], false, &mut g));
        let calls = g.calls;
        (2000..3000).for_each(|n| i.step(f64::from(n) * 16.0, &[friend(1, 1.0, "A")], false, &mut g));
        assert_eq!((g.calls, g.there.len()), (calls, 1));
    }
}
