//! The menu's switches that are nothing but on or off, each with the page it is on.
use super::rules::RULES;
use super::{App, Settings};
use crate::menu::{Act, Page};

struct Switch {
    page: Page,
    name: &'static str,
    /// The number of the host's rule it is, when the host decides.
    rule: Option<u8>,
    /// Only looked at as the game starts.
    later: bool,
    is: fn(&mut Settings) -> &mut bool,
}

const fn own(page: Page, name: &'static str, is: fn(&mut Settings) -> &mut bool) -> Switch {
    Switch { page, name, rule: None, later: false, is }
}
const fn host(page: Page, name: &'static str, rule: u8, is: fn(&mut Settings) -> &mut bool) -> Switch {
    Switch { page, name, rule: Some(rule), later: false, is }
}

const SWITCHES: &[Switch] = &[
    own(Page::Experimental, "Friends move their whole body", |s| &mut s.poses),
    own(Page::Experimental, "And in cars and on bikes", |s| &mut s.poses_in_cars),
    own(Page::Experimental, "And people in the street", |s| &mut s.poses_of_people),
    own(Page::Vehicles, "Passengers in street cars", |s| &mut s.riders),
    host(Page::Experimental, "Phone, bags and food in hands", 13, |s| &mut s.share_things),
    own(Page::Experimental, "Weapons and things in their hands", |s| &mut s.hands),
    own(Page::Players, "Friends on the map", |s| &mut s.map_icons),
    own(Page::Vehicles, "Real steering, gas and brake", |s| &mut s.pedals),
    own(Page::Experimental, "Make up for the ping", |s| &mut s.make_up_ping),
    host(Page::Experimental, "Old sitting and dancing scenes", 6, |s| &mut s.share_scenes),
    host(Page::Experimental, "Bodies over the shoulder", 10, |s| &mut s.share_load),
    host(Page::Vehicles, "Same song on the radio", 11, |s| &mut s.share_songs),
    host(Page::World, "Shared doors", 12, |s| &mut s.share_doors),
    host(Page::World, "Same clothes on street people", 7, |s| &mut s.same_clothes),
    host(Page::Vehicles, "Police cars and taxis look the same", 9, |s| &mut s.same_cars),
    host(Page::World, "World goes on behind the map", 8, |s| &mut s.run_in_menus),
    host(Page::Vehicles, "Big trucks and trailers", 14, |s| &mut s.big_trucks),
    own(Page::World, "Story missions stay off", |s| &mut s.free_roam),
    own(Page::Players, "Notices: connection", |s| &mut s.tell_line),
    own(Page::Players, "Notices: a friend is paused", |s| &mut s.tell_paused),
    own(Page::Players, "Notices: wanted level", |s| &mut s.tell_wanted),
    own(Page::Players, "Friends can knock me over", |s| &mut s.flinch),
    own(Page::Main, "F2 and F3 keys", |s| &mut s.keys),
    Switch { later: true, ..own(Page::Experimental, "Crash guards", |s| &mut s.guards) },
];

impl App {
    /// Their lines, as the menu shows them.
    pub(super) fn switches(&self) -> Vec<(Page, Act, String)> {
        let (mut set, follows) = (self.set.clone(), self.follows());
        SWITCHES.iter().enumerate().map(|(i, s)| {
            let on = if *(s.is)(&mut set) { "On" } else { "Off" };
            let more = if s.rule.is_some() && follows { " (host decides)" } else if s.later { " (after a restart)" } else { "" };
            (s.page, Act::Switch(i as u8), format!("{}: {on}{more}", s.name))
        }).collect()
    }

    pub(super) fn hosts_switch(&self, i: u8) -> bool {
        self.follows() && SWITCHES.get(usize::from(i)).is_some_and(|s| s.rule.is_some())
    }

    pub(super) fn switch(&mut self, i: u8) {
        let Some(s) = SWITCHES.get(usize::from(i)) else { return };
        let roams = self.set.free_roam;
        let is = (s.is)(&mut self.set);
        *is ^= true;
        let on = *is;
        if let Some(r) = RULES.iter().find(|r| Some(r.id()) == s.rule) {
            (r.after)(self);
        }
        if self.set.free_roam != roams {
            self.free_roam();
        }
        if s.later {
            self.say(&later(s.name, on));
        }
        self.tell_rules();
    }
}

/// What is said of a switch that is only looked at as the game starts: shown under the menu's list, so it fits there.
fn later(name: &str, on: bool) -> String {
    format!("{name}: {} after a restart", if on { "on" } else { "off" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_switch_changes_its_own_setting_and_the_hosts_are_the_rules() {
        let mut set = Settings::load(std::path::Path::new("nowhere"));
        for s in SWITCHES {
            let all = |set: &mut Settings| SWITCHES.iter().map(|o| *(o.is)(set)).collect::<Vec<_>>();
            let before = all(&mut set);
            *(s.is)(&mut set) ^= true;
            let changed = all(&mut set).iter().zip(&before).filter(|(a, b)| a != b).count();
            assert_eq!(changed, 1, "{}", s.name);
            if let Some(rule) = s.rule {
                let r = RULES.iter().find(|r| r.id() == rule).unwrap();
                assert_eq!((r.on)(&set), *(s.is)(&mut set), "{}", s.name);
            }
            *(s.is)(&mut set) ^= true;
        }
        // No rule is without a switch: three have theirs on the first page.
        let here: Vec<u8> = SWITCHES.iter().filter_map(|s| s.rule).collect();
        assert!(RULES.iter().all(|r| here.contains(&r.id()) || ["no_police", "pvp", "share_paint"].contains(&r.key)));
        assert!(!super::super::rules::HOSTS.is_empty() && SWITCHES.iter().all(|s| s.name.len() <= 36));
    }

    #[test]
    fn what_a_switch_for_the_next_start_says_fits_the_menu() {
        // Any switch could be one of these one day, so all of them are tried.
        for s in SWITCHES {
            for on in [true, false] {
                let text = later(s.name, on);
                assert!(crate::menu::tests::fits_under_the_list(&text, 0.28), "{text}");
            }
        }
    }
}
