use crate::game::{self, Align};
use crate::lobby::Answer;

pub const F6: u32 = 0x75;

/// The key that opens the menu, from F1 to F24: `menu_key` in online.ini, for whoever has F6 for something else.
static KEY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(F6);
pub fn use_key(name: Option<&str>) {
    KEY.store(function_key(name).unwrap_or(F6), std::sync::atomic::Ordering::Relaxed);
}
/// The key that opens the menu now.
pub fn key() -> u32 {
    KEY.load(std::sync::atomic::Ordering::Relaxed)
}
/// Its name, when it isn't F6.
pub fn other_key() -> Option<String> {
    let key = KEY.load(std::sync::atomic::Ordering::Relaxed);
    (key != F6).then(|| format!("F{}", key - F1 + 1))
}
/// What was pressed, as everything here knows it: the menu's key is F6, and F6 is nothing when another opens the menu.
pub fn meant(vk: u32) -> Option<u32> {
    meant_with(KEY.load(std::sync::atomic::Ordering::Relaxed), vk)
}
const F1: u32 = 0x70;
fn function_key(name: Option<&str>) -> Option<u32> {
    let n: u32 = name?.strip_prefix(['F', 'f'])?.parse().ok()?;
    (1..=24).contains(&n).then(|| F1 + n - 1)
}
fn meant_with(key: u32, vk: u32) -> Option<u32> {
    if vk == key { Some(F6) } else { (vk != F6).then_some(vk) }
}
const ENTER: u32 = 0x0D;
const UP: u32 = 0x26;
const DOWN: u32 = 0x28;

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)]
pub enum Act {
    Create,
    HostAtStart,
    JoinAtStart,
    Join,
    Rejoin,
    CopyCode,
    Leave,
    Teleport,
    GetIn,
    Bring,
    PasteName,
    Names,
    Voice,
    VoiceFar,
    VoiceKey,
    VoiceVolume,
    /// One of the switches in plugin/extra.rs.
    Switch(u8),
    HostCars,
    HostPeople,
    /// Another page of the menu, or the way back to the first.
    Open(Page),
    Emote,
    ShareTime,
    ShareTraffic,
    Lights,
    Blinkers,
    SharePeople,
    PeopleActs,
    Extras,
    Outfits,
    Paint,
    Exact,
    FreeRoam,
    Police,
    ShareStars,
    Keys,
    OfferSave,
    TakeSave,
    RefuseSave,
    OwnSaves,
    KeepSaves,
    ShareSave,
    NewestSave,
    JoinSave,
    CarCheck,
    ShareWeather,
    Pvp,
    Race,
    RaceReady,
    RaceNotNow,
    RaceGo,
    RaceClose,
    RaceCar,
    RaceUpgrades,
    RaceBeside,
    RaceNpcs,
    RaceSkill,
    /// The track to race on, its laps, and the making of one.
    TrackNext,
    TrackLaps,
    TrackName,
    TrackRemove,
    TrackBuild,
    TrackSave,
    TrackGiveUp,
    AllowBring,
    Test,
    Debug,
    Look,
    AutoUpdate,
    Log,
    NewCode,
    Kick(crate::link::Seat),
}

impl Act {
    pub fn twice(self) -> bool {
        matches!(self, Act::NewCode | Act::Kick(_))
    }
}

#[derive(Clone, Default)]
#[allow(dead_code)]
pub struct Facts {
    pub online: bool,
    pub hosting: bool,
    pub has_code: bool,
    pub can_rejoin: bool,
    pub friend: bool,
    pub friend_car: bool,
    pub test: bool,
    pub name: String,
    pub names: Names,
    pub voice: String,
    pub voice_far: bool,
    pub voice_key: String,
    pub voice_volume: u32,
    /// The switches of plugin/extra.rs, each with its page.
    pub extra: Vec<(Page, Act, String)>,
    /// How many cars and people there are while this player hosts.
    pub streets: [u8; 2],
    /// The page that is open.
    pub page: Page,
    pub emote: Option<&'static str>,
    pub share_time: bool,
    pub share_traffic: bool,
    pub lamps: Option<(&'static str, &'static str)>,
    pub share_people: bool,
    pub people_acts: bool,
    pub extras: bool,
    pub outfits: bool,
    pub paint: bool,
    pub paint_off: bool,
    pub exact: bool,
    pub no_police: bool,
    pub hosts: bool,
    pub share_stars: bool,
    pub stars_alone: bool,
    pub keys: bool,
    pub free_roam: bool,
    pub share_weather: bool,
    pub pvp: bool,
    pub pvp_on: bool,
    pub allow_bring: bool,
    pub debug: bool,
    pub racing: bool,
    /// The race that is open: whether this player opened it, and what they said.
    pub race: Option<(bool, crate::lobby::Answer)>,
    /// What this player races in, whether it is their own, and whether the others are upgraded.
    pub race_car: (String, bool, bool),
    pub beside: u8,
    /// The opponents nobody plays: how many, and how good.
    pub npcs: (u8, u8),
    /// The track that is chosen, whether the player made it, and its laps.
    pub track: (String, bool, u8),
    /// How many waypoints the track in the making has.
    pub making: Option<usize>,
    pub can_send_save: bool,
    pub save_doing: Option<String>,
    pub save_offer: Option<String>,
    pub save_planned: bool,
    pub friends_save: bool,
    pub share_save: bool,
    pub join_save: bool,
    /// Whether the host's save can be taken over here at all.
    pub save_choice: bool,
    pub look: u8,
    pub auto_update: Option<bool>,
    pub log: bool,
    /// Whether a game is created by itself when this game starts.
    pub host_at_start: bool,
    /// Or the last one joined again.
    pub join_at_start: bool,
    pub others: Vec<(crate::link::Seat, String)>,
    pub asked: Option<Act>,
}

/// When the others' names and health bars are drawn. It counts on this PC only.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Names {
    #[default]
    Always,
    Far,
    Off,
}
impl Names {
    const FAR: f32 = 100.0;
    const ALL: [(Names, &str, &str); 3] = [(Names::Always, "always", "Always"), (Names::Far, "far", "Only over 100 m away"), (Names::Off, "off", "Off")];
    pub fn read(word: Option<&str>) -> Names {
        Self::ALL.iter().find(|n| Some(n.1) == word).map_or(Names::Always, |n| n.0)
    }
    pub fn word(self) -> &'static str {
        Self::ALL[self as usize].1
    }
    pub fn next(self) -> Names {
        Self::ALL[(self as usize + 1) % Self::ALL.len()].0
    }
    pub fn shown(self, metres: f32) -> bool {
        match self {
            Names::Always => true,
            Names::Far => metres > Self::FAR,
            Names::Off => false,
        }
    }
}

pub const LOOKS: [(&str, u64); 3] = [("Myself", 0), ("Jason", game::JASON), ("Lucia", game::LUCIA)];

pub fn shown_model(look: u8, own: u64) -> u64 {
    match LOOKS.get(usize::from(look)) {
        Some((_, m)) if *m != 0 => *m,
        _ => own,
    }
}

/// The menu's pages. The first one leads to the others.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Page {
    #[default]
    Main,
    Host,
    Join,
    World,
    Vehicles,
    Players,
    Race,
    Experimental,
}
impl Page {
    const OTHERS: [Page; 7] = [Page::Host, Page::Join, Page::Race, Page::World, Page::Vehicles, Page::Players, Page::Experimental];
    fn title(self) -> &'static str {
        match self {
            Page::Main => "DUOMP",
            Page::Host => "DUOMP  Host",
            Page::Join => "DUOMP  Join",
            Page::World => "DUOMP  World",
            Page::Vehicles => "DUOMP  Vehicles",
            Page::Players => "DUOMP  Players",
            Page::Race => "DUOMP  Race",
            Page::Experimental => "DUOMP  Experimental",
        }
    }
    fn line(self) -> &'static str {
        match self {
            Page::Main => "Back",
            Page::Host => "Host a game  >",
            Page::Join => "Join a game  >",
            Page::World => "World settings  >",
            Page::Vehicles => "Vehicle settings  >",
            Page::Players => "Player settings  >",
            Page::Race => "Race  >",
            Page::Experimental => "Experimental settings  >",
        }
    }
}

fn on(b: bool) -> &'static str {
    if b { "On" } else { "Off" }
}

/// The lines of the page that is open.
pub fn items(s: &Facts) -> Vec<(Act, String)> {
    let mut v = match s.page {
        Page::Main => return main_page(s),
        Page::Host => host_page(s),
        Page::Join => join_page(s),
        Page::World => world_page(s),
        Page::Vehicles => vehicles_page(s),
        Page::Players => players_page(s),
        Page::Race => race_page(s),
        Page::Experimental => Vec::new(),
    };
    v.insert(0, (Act::Open(Page::Main), Page::Main.line().into()));
    v.extend(switches(s));
    v
}

fn switches(s: &Facts) -> impl Iterator<Item = (Act, String)> + '_ {
    s.extra.iter().filter(|x| x.0 == s.page).map(|x| (x.1, x.2.clone()))
}

/// What is wanted in the middle of a game, and the way to all the rest.
fn main_page(s: &Facts) -> Vec<(Act, String)> {
    let mut v = Vec::new();
    if s.online && s.has_code {
        v.push((Act::CopyCode, "Copy join code".to_string()));
    }
    if s.friend {
        v.push((Act::Teleport, "Teleport to friend".into()));
        if s.friend_car {
            v.push((Act::GetIn, "Get in friend's car".into()));
        }
        if s.online {
            v.push((Act::Bring, "Bring friend to me".into()));
        }
    }
    v.extend(Page::OTHERS.map(|p| (Act::Open(p), p.line().into())));
    if s.online {
        v.push((Act::Leave, "Leave game".into()));
    }
    v.extend(switches(s));
    if let Some(update) = s.auto_update {
        v.push((Act::AutoUpdate, format!("Update by itself when the game starts: {}", on(update))));
    }
    v.push((Act::Log, format!("Write down what happens, to find mistakes: {}", on(s.log))));
    let dev = cfg!(feature = "dev");
    if dev && !s.online {
        v.push((Act::Test, format!("Test friend (copies you): {}", on(s.test))));
    }
    if dev {
        v.push((Act::Debug, format!("Debug info: {}", on(s.debug))));
    }
    if dev && s.debug && !s.online {
        v.push((Act::CarCheck, "Car check: save your game first".into()));
    }
    // Last, so that no line moves under the player's finger as it comes.
    if let Some(offer) = &s.save_offer {
        v.push((Act::TakeSave, format!("Take friend's save: {offer}")));
        v.push((Act::RefuseSave, "Don't take friend's save".into()));
    }
    v
}

fn host_page(s: &Facts) -> Vec<(Act, String)> {
    let mut v = Vec::new();
    if !s.online && !s.test {
        v.push((Act::Create, "Create game".to_string()));
    }
    if s.hosting && s.has_code {
        v.push((Act::CopyCode, "Copy join code".into()));
        v.push((Act::NewCode, if s.asked == Some(Act::NewCode) { "New join code: Enter again to change it".into() } else { "New join code (the old one stops working)".into() }));
    }
    v.push((Act::HostAtStart, format!("Autohost: {}", on(s.host_at_start))));
    v.push((Act::HostPeople, format!("People in the streets when I host: {}%", s.streets[1])));
    if s.can_send_save {
        v.push((Act::OfferSave, match &s.save_doing {
            Some(doing) => format!("Sending my save: {doing} (Enter to stop)"),
            None => "Send my save to friend".into(),
        }));
    }
    if s.hosting && s.share_save {
        v.push((Act::NewestSave, "Share my newest save instead (friend restarts again)".into()));
    }
    for (seat, name) in s.others.iter().filter(|_| s.hosting) {
        let act = Act::Kick(*seat);
        v.push((act, if s.asked == Some(act) { format!("Kick {name}: Enter again to do it") } else { format!("Kick {name}") }));
    }
    v
}

fn join_page(s: &Facts) -> Vec<(Act, String)> {
    let mut v = Vec::new();
    if !s.online && !s.test {
        if s.can_rejoin {
            v.push((Act::Rejoin, "Rejoin last game".to_string()));
        }
        v.push((Act::Join, "Join with copied join code".into()));
    }
    v.push((Act::JoinAtStart, format!("Auto join last: {}", on(s.join_at_start))));
    if s.save_choice && !s.hosting {
        v.push((Act::JoinSave, format!("Join with: {}", if s.join_save { "the host's save" } else { "my own save (missions may not match)" })));
    }
    if let Some(doing) = s.save_doing.as_ref().filter(|_| !s.can_send_save) {
        v.push((Act::OfferSave, format!("Getting friend's save: {doing}")));
    }
    if s.save_planned {
        v.push((Act::KeepSaves, "Saves change at next start (Enter to stop that)".into()));
    } else if s.friends_save {
        v.push((Act::OwnSaves, "Put my own saves back".into()));
    }
    v
}

fn world_page(s: &Facts) -> Vec<(Act, String)> {
    let whose = if s.hosts { " (host decides)" } else { "" };
    vec![(Act::Police, format!("No police or attackers: {}{whose}", on(s.no_police)))]
}

fn race_page(s: &Facts) -> Vec<(Act, String)> {
    let (name, own, laps) = &s.track;
    let mut v = Vec::new();
    match s.race {
        _ if s.racing => v.push((Act::Race, "Stop the race".to_string())),
        None => v.push((Act::Race, "Open a race for everybody".into())),
        Some((own, mine)) => {
            v.push((Act::RaceReady, if mine == Answer::Ready { "I'm not ready after all".into() } else { "I'm ready to race (tap the horn, or ; key)".into() }));
            if mine != Answer::NotNow {
                v.push((Act::RaceNotNow, "Not this time".into()));
            }
            if own {
                v.push((Act::RaceGo, "Go without those who aren't ready".into()));
                v.push((Act::RaceClose, "Call the race off".into()));
            }
        }
    }
    let (car, brings, upgraded) = &s.race_car;
    v.push((Act::RaceCar, format!("My race car: {car} (Enter for the next)")));
    if !brings {
        v.push((Act::RaceUpgrades, format!("Fully upgraded: {}", on(*upgraded))));
    }
    if s.race.is_some() {
        return v;
    }
    v.push((Act::RaceNpcs, format!("NPC opponents: {}", if s.npcs.0 == 0 { "none".into() } else { s.npcs.0.to_string() })));
    if s.npcs.0 > 0 {
        let skills = crate::rivals::SKILLS;
        v.push((Act::RaceSkill, format!("How good they are: {}", skills[usize::from(s.npcs.1) % skills.len()])));
    }
    v.push((Act::RaceBeside, format!("Side by side at the start: {}", s.beside)));
    v.push((Act::TrackNext, format!("Track: {name} (Enter for the next)")));
    v.push((Act::TrackLaps, format!("Laps: {laps}")));
    if *own {
        v.push((Act::TrackName, "Name this track with the copied text".into()));
        v.push((Act::TrackRemove, "Take this track off the list".into()));
    }
    match s.making {
        None => v.push((Act::TrackBuild, "Build a new track with waypoints".into())),
        Some(n) => {
            v.push((Act::TrackSave, format!("Save the new track: {n} waypoints")));
            v.push((Act::TrackGiveUp, "Throw the new track away".into()));
        }
    }
    v
}

fn vehicles_page(s: &Facts) -> Vec<(Act, String)> {
    let whose = if s.hosts { " (host decides)" } else { "" };
    let mut v = Vec::new();
    if let Some((lights, blinkers)) = s.lamps {
        v.push((Act::Lights, format!("Car lights: {lights}")));
        v.push((Act::Blinkers, format!("Indicators: {blinkers}")));
    }
    // Short enough for the panel with " (host decides)" after it: the longer words ran past its edge.
    v.push((Act::Paint, format!("Same car paint and tuning: {}{whose}", if s.paint_off { "on, not on this PC" } else { on(s.paint) })));
    v.push((Act::HostCars, format!("Cars in the streets when I host: {}%", s.streets[0])));
    v
}

fn players_page(s: &Facts) -> Vec<(Act, String)> {
    let whose = if s.hosts { " (host decides)" } else { "" };
    let pvp = match (s.pvp, s.pvp_on) {
        (true, true) => "on",
        (true, false) => "waiting for your friend",
        _ => "off",
    };
    let mut v = vec![
        (Act::PasteName, format!("My name: {} (paste a new one)", s.name)),
        (Act::Look, format!("My friend sees me as: {}", LOOKS[usize::from(s.look) % LOOKS.len()].0)),
        (Act::Names, format!("Names and health bars: {}", Names::ALL[s.names as usize].2)),
        (Act::Pvp, format!("PvP: {pvp}{whose}")),
    ];
    if let Some(emote) = s.emote {
        v.push((Act::Emote, format!("Emote: {emote} (Enter for the next)")));
    }
    v.push((Act::Voice, format!("Voice chat: {}", s.voice)));
    v.push((Act::VoiceKey, format!("Key to talk: {}", s.voice_key)));
    v.push((Act::VoiceVolume, format!("How loud voices are: {}%", s.voice_volume)));
    v.push((Act::VoiceFar, format!("Voices are heard: {}", if s.voice_far { "Everywhere" } else { "Nearby" })));
    v
}

#[derive(Default)]
pub struct Menu {
    pub open: bool,
    pub page: Page,
    at: usize,
    /// Where the first page was left.
    left: usize,
}

impl Menu {
    pub fn key(&mut self, vk: u32, items: &[(Act, String)]) -> Option<Act> {
        if vk == F6 {
            self.open = !self.open;
            if std::mem::take(&mut self.page) != Page::Main { self.at = self.left }
            return None;
        }
        if !self.open || items.is_empty() {
            return None;
        }
        self.at = self.at.min(items.len() - 1);
        match vk {
            UP => self.at = (self.at + items.len() - 1) % items.len(),
            DOWN => self.at = (self.at + 1) % items.len(),
            ENTER => match items[self.at].0 {
                Act::Open(Page::Main) => (self.page, self.at) = (Page::Main, self.left),
                Act::Open(page) => (self.page, self.left, self.at) = (page, self.at, 0),
                act => return Some(act),
            },
            _ => {}
        }
        None
    }

    pub fn draw(&self, items: &[(Act, String)], status: &str, hint: &str) {
        const X: f32 = 0.03;
        const W: f32 = 0.27;
        const ROW: f32 = 0.034;
        const MOST: usize = 16;
        let at = self.at.min(items.len().saturating_sub(1));
        let first = at.saturating_sub(MOST / 2).min(items.len().saturating_sub(MOST));
        let shown = items.len().min(MOST);
        let mut y = 0.12;
        let height = 0.16 + ROW * (shown + 2) as f32;
        game::rect(X, y, W, height, 0x1210_18E6);
        game::rect(X, y, W, 0.004, 0xFF5F_A2FF);
        game::text(self.page.title(), X + 0.012, y + 0.014, 0.5, 0xFFFF_FFFF, Align::Left);
        y += 0.056;
        game::text(status, X + 0.012, y, 0.32, 0xFFB3_D1FF, Align::Left);
        y += 0.038;
        let more = |n: usize, y: f32, what: &str| {
            if n > 0 {
                game::text(&format!("{n} more {what}"), X + 0.014, y + 0.007, 0.28, 0x9A96_A2FF, Align::Left);
            }
        };
        more(first, y, "above");
        y += ROW;
        for (i, (_, label)) in items.iter().enumerate().skip(first).take(shown) {
            if i == at {
                game::rect(X + 0.006, y, W - 0.012, ROW, 0xFF5F_A2B0);
            }
            game::text(label, X + 0.014, y + 0.005, 0.34, 0xFFFF_FFFF, Align::Left);
            y += ROW;
        }
        more(items.len() - first - shown, y, "below");
        y += ROW;
        game::text(hint, X + 0.012, y + 0.014, 0.28, 0xC8C4_D0FF, Align::Left);
        let close = other_key().unwrap_or_else(|| "F6".into());
        game::text(&format!("Arrows, Enter, {close} to close"), X + 0.012, y + 0.038, 0.26, 0x9A96_A2FF, Align::Left);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The lines of all pages, the first page's first.
    fn all(s: &Facts) -> Vec<(Act, String)> {
        std::iter::once(Page::Main).chain(Page::OTHERS).flat_map(|page| items(&Facts { page, ..s.clone() })).collect()
    }
    fn on_page(page: Page, s: &Facts) -> Vec<Act> {
        items(&Facts { page, ..s.clone() }).into_iter().map(|i| i.0).collect()
    }

    #[test]
    fn every_page_opens_and_the_way_back_leads_where_it_was() {
        let facts = |m: &Menu| Facts { page: m.page, extra: Page::OTHERS.iter().enumerate().map(|(i, p)| (*p, Act::Switch(i as u8), "Body: On".into())).collect(), ..Facts::default() };
        for (i, page) in Page::OTHERS.into_iter().enumerate() {
            let mut m = Menu::default();
            let press = |m: &mut Menu, vk: u32| { let list = items(&facts(m)); m.key(vk, &list) };
            press(&mut m, F6);
            let line = items(&facts(&m)).iter().position(|i| i.0 == Act::Open(page)).unwrap();
            (0..line).for_each(|_| assert_eq!(press(&mut m, DOWN), None));
            assert_eq!((press(&mut m, ENTER), m.page, m.at), (None, page, 0));
            // The page's own switches come last, and nobody else's.
            press(&mut m, UP);
            assert_eq!((press(&mut m, ENTER), m.page), (Some(Act::Switch(i as u8)), page));
            assert_eq!(items(&facts(&m)).iter().filter(|i| matches!(i.0, Act::Switch(_))).count(), 1);
            press(&mut m, DOWN);
            assert_eq!((press(&mut m, ENTER), m.page, m.at), (None, Page::Main, line));
            // Closed on it, it opens on the first page.
            press(&mut m, ENTER);
            press(&mut m, F6);
            press(&mut m, F6);
            assert_eq!((m.open, m.page, m.at), (true, Page::Main, line));
        }
    }

    #[test]
    fn every_line_is_on_the_page_where_it_belongs() {
        let alone = Facts { can_rejoin: true, save_choice: true, ..Facts::default() };
        assert_eq!(on_page(Page::Host, &alone)[1..], [Act::Create, Act::HostAtStart, Act::HostPeople]);
        assert_eq!(on_page(Page::Join, &alone)[1..], [Act::Rejoin, Act::Join, Act::JoinAtStart, Act::JoinSave]);
        assert_eq!(on_page(Page::World, &alone)[1..], [Act::Police]);
        assert_eq!(on_page(Page::Race, &alone)[1..], [Act::Race, Act::RaceCar, Act::RaceUpgrades, Act::RaceNpcs, Act::RaceBeside, Act::TrackNext, Act::TrackLaps, Act::TrackBuild]);
        let open = |own, mine| on_page(Page::Race, &Facts { race: Some((own, mine)), race_car: ("Mine".into(), true, true), ..alone.clone() })[1..].to_vec();
        assert_eq!(open(false, Answer::None), [Act::RaceReady, Act::RaceNotNow, Act::RaceCar]);
        assert_eq!(open(true, Answer::Ready), [Act::RaceReady, Act::RaceNotNow, Act::RaceGo, Act::RaceClose, Act::RaceCar]);
        let making = Facts { track: ("Mine".into(), true, 3), making: Some(4), npcs: (2, 1), ..alone.clone() };
        assert_eq!(on_page(Page::Race, &making)[9..], [Act::TrackName, Act::TrackRemove, Act::TrackSave, Act::TrackGiveUp]);
        assert_eq!(on_page(Page::Vehicles, &alone)[1..], [Act::Paint, Act::HostCars]);
        assert_eq!(on_page(Page::Vehicles, &Facts { lamps: Some(("on", "off")), ..alone.clone() })[1..], [Act::Lights, Act::Blinkers, Act::Paint, Act::HostCars]);
        let players = on_page(Page::Players, &alone);
        assert!([Act::PasteName, Act::Look, Act::Names, Act::Pvp, Act::Voice, Act::VoiceKey].iter().all(|a| players.contains(a)));
        // Only the join code is there twice, and the way back on every page.
        let hosting = Facts { online: true, hosting: true, has_code: true, friend: true, friend_car: true, share_save: true, can_send_save: true, ..alone };
        let list = acts(&hosting);
        let twice: Vec<_> = list.iter().enumerate().filter(|(i, a)| list[..*i].contains(a) && **a != Act::Open(Page::Main)).map(|a| *a.1).collect();
        assert_eq!(twice, [Act::CopyCode]);
    }

    #[test]
    fn names_are_drawn_always_or_far_off_or_never() {
        let mut n = Names::read(None);
        for (word, near, far) in [("always", true, true), ("far", false, true), ("off", false, false)] {
            assert_eq!((n.word(), n.shown(0.0), n.shown(100.0), n.shown(100.1), Names::read(Some(word))), (word, near, near, far, n));
            n = n.next();
        }
        assert_eq!((n, Names::read(Some("1"))), (Names::Always, Names::Always));
        let label = |names| all(&Facts { names, ..Facts::default() }).into_iter().find(|i| i.0 == Act::Names).unwrap().1;
        assert_eq!([Names::Always, Names::Far, Names::Off].map(label), ["Always", "Only over 100 m away", "Off"].map(|w| format!("Names and health bars: {w}")));
    }

    #[test]
    fn whoever_joins_chooses_the_save_where_there_is_a_choice() {
        let label = |f: Facts| all(&f).into_iter().find(|i| i.0 == Act::JoinSave).map(|i| i.1);
        assert_eq!(label(Facts { save_choice: true, join_save: true, ..Facts::default() }).as_deref(), Some("Join with: the host's save"));
        assert!(label(Facts { save_choice: true, online: true, ..Facts::default() }).is_some_and(|l| l.contains("my own save")));
        assert_eq!(label(Facts { save_choice: true, online: true, hosting: true, ..Facts::default() }), None);
        assert_eq!(label(Facts::default()), None);
    }

    #[test]
    fn another_key_opens_the_menu_and_f6_is_then_left_to_others() {
        assert_eq!(["F6", "f1", "F16", "F24"].map(|n| function_key(Some(n))), [F6, 0x70, 0x7F, 0x87].map(Some));
        assert!([None, Some(""), Some("F0"), Some("F25"), Some("K"), Some("F-1"), Some("F")].iter().all(|n| function_key(*n).is_none()));
        assert_eq!([F6, ENTER, 0x7F].map(|vk| meant_with(F6, vk)), [Some(F6), Some(ENTER), Some(0x7F)]);
        assert_eq!([F6, ENTER, 0x7F].map(|vk| meant_with(0x7F, vk)), [None, Some(ENTER), Some(F6)]);
    }

    #[test]
    fn only_the_host_can_kick_and_everything_final_is_asked_twice() {
        use crate::link::Seat;
        let (sam, kim) = (Seat { id: 1, serial: 4 }, Seat { id: 2, serial: 5 });
        let host = Facts { online: true, hosting: true, has_code: true, others: vec![(sam, "Sam".into()), (kim, "Kim".into())], ..Facts::default() };
        let label = |f: &Facts, a| all(f).into_iter().find(|i| i.0 == a).map(|i| i.1);
        assert_eq!(label(&host, Act::Kick(kim)).as_deref(), Some("Kick Kim"));
        let asked = Facts { asked: Some(Act::Kick(kim)), ..host.clone() };
        assert!(label(&asked, Act::Kick(kim)).unwrap().contains("again") && label(&asked, Act::Kick(sam)).unwrap() == "Kick Sam");
        assert!(asked.asked != Some(Act::Kick(Seat { id: 2, serial: 6 })));
        assert!(label(&host, Act::NewCode).is_some());
        let guest = Facts { hosting: false, has_code: false, ..host };
        assert!(all(&guest).iter().all(|i| !i.0.twice()));
        assert!(!Act::CopyCode.twice() && Act::NewCode.twice() && Act::Kick(sam).twice());
    }

    #[test]
    fn updating_is_offered_only_where_it_works() {
        let label = |auto_update| items(&Facts { auto_update, ..Facts::default() }).into_iter().find(|i| i.0 == Act::AutoUpdate).map(|i| i.1);
        assert_eq!(label(None), None);
        assert!(label(Some(true)).unwrap().ends_with("On") && label(Some(false)).unwrap().ends_with("Off"));
    }

    #[test]
    fn the_friend_sees_the_look_chosen_and_nothing_odd() {
        let label = |look| all(&Facts { look, ..Facts::default() }).into_iter().find(|i| i.0 == Act::Look).map(|i| i.1);
        assert_eq!([0, 1, 2].map(label), ["Myself", "Jason", "Lucia"].map(|n| Some(format!("My friend sees me as: {n}"))));
        assert_eq!([0, 1, 2, 3, 200].map(|l| shown_model(l, 7)), [7, 0xFBF1_DAE4_1545_B75D, 0x6B13_B6B4_3F95_9856, 7, 7]);
    }

    #[test]
    fn emotes_are_listed_where_they_work() {
        assert!(!acts(&Facts::default()).contains(&Act::Emote));
        let list = all(&Facts { emote: Some("sit"), ..Facts::default() });
        assert!(list.contains(&(Act::Emote, "Emote: sit (Enter for the next)".into())));
    }

    #[test]
    fn the_car_check_is_only_for_debugging_alone() {
        let has = |debug, online| acts(&Facts { debug, online, ..Facts::default() }).contains(&Act::CarCheck);
        assert_eq!([has(true, false), has(true, true), has(false, false)], [cfg!(feature = "dev"), false, false]);
    }

    #[test]
    fn switches_that_are_always_on_or_off_are_not_offered() {
        let list = acts(&Facts { online: true, hosting: true, friend: true, ..Facts::default() });
        for a in [Act::Outfits, Act::Exact, Act::ShareTraffic, Act::ShareWeather, Act::FreeRoam, Act::Extras, Act::ShareSave, Act::JoinSave, Act::ShareStars, Act::AllowBring, Act::Keys] {
            assert!(!list.contains(&a), "{a:?}");
        }
        assert!(list.contains(&Act::Pvp) && list.contains(&Act::Police));
        let alone = acts(&Facts { debug: true, test: true, ..Facts::default() });
        assert!([Act::Test, Act::Debug, Act::CarCheck].iter().all(|a| alone.contains(a) == cfg!(feature = "dev")));
    }

    #[test]
    fn every_line_fits_the_panel_even_with_the_longest_words() {
        let name = "Christopher_Johnson1".to_string();
        let mut lines = Vec::new();
        for (paint_off, hosts, asked, doing) in [(false, false, None, None), (true, true, Some(Act::NewCode), Some("waiting for your friend's yes"))] {
            let seats = [crate::link::Seat { id: 1, serial: 1 }, crate::link::Seat { id: 2, serial: 2 }];
            let asked = asked.or(Some(Act::Kick(seats[0])));
            for (online, hosting, can_send_save, save_planned, racing) in [(true, true, true, true, false), (false, false, false, false, true), (true, false, false, false, false)] {
                let f = Facts { online, hosting, has_code: true, can_rejoin: true, friend: true, friend_car: true, name: name.clone(), names: Names::Far,
                    voice: "Open, whenever you speak".into(), voice_key: "F24".into(), voice_volume: 200, streets: [100, 100], emote: Some("smoke"),
                    lamps: Some(("high beams", "hazards")), paint: true, paint_off, hosts, pvp: true, racing, can_send_save, save_planned,
                    save_doing: doing.map(String::from), save_offer: Some("SARC0015, 23 hours old".into()), friends_save: true, share_save: true,
                    save_choice: true, race_car: ("Gauntlet Hellfire".into(), false, true), beside: 6, npcs: (5, 1), track: ("W".repeat(24), true, 9), making: Some(32), look: 2, auto_update: Some(false), others: seats.iter().map(|s| (*s, name.clone())).collect(), asked, ..Facts::default() };
                lines.extend(all(&f));
            }
        }
        // 62 letters of the game's font at this size are about 0.235 of the screen's width at 16:9, the panel has 0.256 for them.
        for (act, label) in lines {
            assert!(label.chars().count() <= 62, "{act:?}: {label}");
        }
    }

    /// Whether a line drawn small under the list (the note at 0.28) stays inside the panel: it starts 0.012 in and is
    /// not wrapped, so it has some 0.256 of the screen's width, at 16:10 as well as at 16:9.
    pub(crate) fn fits_under_the_list(text: &str, scale: f32) -> bool {
        [1.6, 1.778].iter().all(|aspect| crate::chat::wide(text, scale, *aspect) <= 0.256)
    }

    #[test]
    fn the_small_lines_under_the_list_fit_the_panel() {
        for text in ["99 more above", "99 more below"] {
            assert!(fits_under_the_list(text, 0.28), "{text}");
        }
        assert!(fits_under_the_list("Arrows, Enter, F24 to close", 0.26));
        // The measure tells one that runs past the edge.
        assert!(!fits_under_the_list("Close the game and start it again: then your own saves are back as they were", 0.28));
    }

    #[test]
    fn the_race_is_started_and_stopped_on_one_line() {
        let label = |racing| all(&Facts { racing, ..Facts::default() }).into_iter().find(|i| i.0 == Act::Race).unwrap().1;
        assert!(label(false).starts_with("Open a race") && label(true) == "Stop the race");
    }

    fn acts(s: &Facts) -> Vec<Act> {
        all(s).into_iter().map(|i| i.0).collect()
    }

    #[test]
    fn saves_are_offered_taken_and_put_back_only_when_that_can_be_done() {
        let save = |a: &Act| matches!(a, Act::OfferSave | Act::TakeSave | Act::RefuseSave | Act::OwnSaves | Act::KeepSaves);
        let only = |f: Facts| acts(&f).into_iter().filter(save).collect::<Vec<_>>();
        assert!(only(Facts { online: true, ..Facts::default() }).is_empty());
        assert_eq!(only(Facts { online: true, can_send_save: true, ..Facts::default() }), [Act::OfferSave]);
        let offered = Facts { online: true, save_offer: Some("SARC0015".into()), ..Facts::default() };
        let without = items(&Facts { save_offer: None, ..offered.clone() });
        assert!(items(&offered).starts_with(&without) && only(offered) == [Act::TakeSave, Act::RefuseSave]);
        assert_eq!(only(Facts { friends_save: true, ..Facts::default() }), [Act::OwnSaves]);
        assert_eq!(only(Facts { friends_save: true, save_planned: true, ..Facts::default() }), [Act::KeepSaves]);
    }

    #[test]
    fn the_host_shares_its_save_and_the_friend_joins_in_it() {
        let newest = |f: Facts| acts(&f).contains(&Act::NewestSave);
        assert!(newest(Facts { online: true, hosting: true, share_save: true, ..Facts::default() }));
        assert!(!newest(Facts { online: true, ..Facts::default() }));
    }

    #[test]
    fn rejoining_comes_first_and_only_while_alone() {
        assert_eq!(on_page(Page::Join, &Facts { can_rejoin: true, ..Facts::default() })[1], Act::Rejoin);
        assert!(!acts(&Facts { can_rejoin: true, online: true, ..Facts::default() }).contains(&Act::Rejoin));
        assert!(!acts(&Facts::default()).contains(&Act::Rejoin));
    }

    #[test]
    fn the_menu_offers_only_what_makes_sense() {
        let alone = acts(&Facts::default());
        let pages = Page::OTHERS.map(Act::Open);
        assert!(alone.starts_with(&pages) && alone.contains(&Act::Create) && alone.contains(&Act::Join));
        assert!(!alone.contains(&Act::Teleport) && !alone.contains(&Act::Leave));
        let hosting = acts(&Facts { online: true, has_code: true, friend: true, ..Facts::default() });
        assert!(hosting.starts_with(&[Act::CopyCode, Act::Teleport, Act::Bring]) && hosting[3..].starts_with(&pages) && hosting[3 + pages.len()] == Act::Leave);
        assert!(!hosting.contains(&Act::Create) && !hosting.contains(&Act::Test));
        let driving = acts(&Facts { online: true, friend: true, friend_car: true, ..Facts::default() });
        assert!(driving.contains(&Act::GetIn) && !hosting.contains(&Act::GetIn));
        let test = acts(&Facts { test: true, friend: true, ..Facts::default() });
        assert!(test.contains(&Act::Teleport) && !test.contains(&Act::Bring) && !test.contains(&Act::Create));
    }

    #[test]
    fn keys_do_nothing_until_f6_opens_it_and_the_cursor_wraps() {
        let list = items(&Facts { page: Page::Host, ..Facts::default() });
        let mut m = Menu::default();
        assert_eq!(m.key(ENTER, &list), None);
        m.key(F6, &list);
        m.key(DOWN, &list);
        assert_eq!(m.key(ENTER, &list), Some(Act::Create));
        [UP, UP].into_iter().for_each(|vk| assert_eq!(m.key(vk, &list), None));
        assert_eq!(m.key(ENTER, &list), Some(Act::HostPeople));
        assert_eq!(m.key(ENTER, &list[..2]), Some(Act::Create));
        m.key(F6, &list);
        assert!(!m.open);
        // An empty list is no crash: keys do nothing then.
        m.key(F6, &list);
        assert_eq!([UP, DOWN, ENTER].map(|vk| m.key(vk, &[])), [None; 3]);
        assert!(m.open);
    }
}
