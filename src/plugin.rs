use std::collections::VecDeque;
use std::ffi::c_void;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[cfg(windows)]
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
#[cfg(windows)]
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};

use crate::ambience::Ambience;
use crate::body::Body;
use crate::cars::{self, Bin, Fleet, FriendCar, Sender, Wheels, aboard, drive};
use crate::emotes::{self, Emotes};
use crate::police::{self, Police, Stars};
use crate::game::{self, Align, Api, DRIVER, Entity};
use crate::chat::{self, Chat, Press};
use crate::damage::{self, Damage};
use crate::paint::{self, Paint};
use crate::map::Map;
use crate::moves::{self, Feed, Moves, Reader};
use crate::looks;
use crate::presets;
use crate::people::{self, Crowd, Hits, Walkers};
use crate::seats::{self, Contest, Pair, Way};
use crate::signals::{Chosen, Lights, Signals};
use crate::spent::{self, Part};
use crate::travel::{self, Trip};
use crate::swing::{self, At, Swings};
use crate::vitals::Vitals;
use crate::weather::Weather;
use crate::saves;
use crate::story::Story;
use crate::joinsave::{Loading, Step};
#[cfg(windows)]
use crate::link::Link;
use crate::link::{HOST_ID, Id, Log, Order, Role, Seat, Status, parse_code};
#[cfg(target_os = "linux")]
use crate::linux::remote::Link;
use crate::others::Others;
use crate::race::Ask;
use crate::tracks::{PLACE, TAKE_BACK};
use crate::menu::{Act, Facts, Menu, items};
use crate::motion::{Track, distance, wrap};
use crate::state::{self, Message, Ride, State, clean_name};
use mate::{Meant, line};

mod mate;
mod rules;
mod extra;
const SEND_MS: f64 = 16.0;
const SEEN_WELL: f32 = 150.0;
const CLIMB_MS: f64 = 400.0;
const GETS_IN: f32 = 6.0;
/// The player's own vehicle this close is what a tap of the button means, even if the friend's is closer.
const OWN_NEAR: f32 = 8.0;
const STOPS_MS: f64 = 500.0;
const SHARED_SAVE: &str = "shared-save.bin";
const TRAFFIC_MS: f64 = 66.0;
const CROWD_MS: f64 = 66.0;
const CHECK_CARS: u32 = 130;
#[cfg(windows)]
const UNICODE_TEXT: u32 = 13;

static KEYS: Mutex<VecDeque<Press>> = Mutex::new(VecDeque::new());
static ROUNDS: AtomicU32 = AtomicU32::new(0);
static FRAMES: AtomicU32 = AtomicU32::new(0);
static OVERLAPS: AtomicU32 = AtomicU32::new(0);
static APP: Mutex<Option<App>> = Mutex::new(None);

#[derive(Clone)]
struct Settings {
    name: String,
    names: crate::menu::Names,
    voice: crate::voice::Set,
    share_time: bool,
    share_traffic: bool,
    share_people: bool,
    people_acts: bool,
    extras: bool,
    no_police: bool,
    share_stars: bool,
    keys: bool,
    flinch: bool,
    share_scenes: bool,
    auto_update: bool,
    /// Whether a game is created by itself when this game starts.
    host_at_start: bool,
    /// What is said at the top of the screen: of the line, of a friend whose game waits, of the stars.
    tell_line: bool,
    tell_paused: bool,
    tell_wanted: bool,
    /// Whether lorries with trailers are in the traffic while connected: they bounce about in the other game.
    big_trucks: bool,
    /// Or the last game joined again. Never both.
    join_at_start: bool,
    free_roam: bool,
    guards: bool,
    share_doors: bool,
    same_clothes: bool,
    run_in_menus: bool,
    same_cars: bool,
    share_weather: bool,
    share_load: bool,
    share_things: bool,
    share_songs: bool,
    share_paint: bool,
    outfits: bool,
    /// Traffic needs no limit: the car check made 130 in this game build without a freeze.
    cars_proven: bool,
    make_up_ping: bool,
    pedals: bool,
    poses: bool,
    poses_in_cars: bool,
    poses_of_people: bool,
    riders: bool,
    map_icons: bool,
    /// Weapons, phones and bags are put into the hands of friends' characters and copies.
    hands: bool,
    /// How many cars and people the streets have while this player hosts, in hundredths of what the game would make.
    host_cars: u8,
    host_people: u8,
    pvp: bool,
    allow_bring: bool,
    debug: bool,
    share_save: bool,
    join_save: bool,
    look: u8,
}

/// Fewer by default: there is less to share then, and what is there comes over sooner.
const HOSTS_AMOUNT: u8 = 50;
fn amount(said: Option<&str>) -> u8 {
    said.and_then(|v| v.parse().ok()).filter(|n| *n <= 100).unwrap_or(HOSTS_AMOUNT)
}
fn next_amount(now: u8) -> u8 {
    [25, 50, 75, 100].into_iter().find(|n| *n > now).unwrap_or(0)
}

impl Settings {
    fn load(dir: &Path) -> Self {
        // Written by hand it may be of any kind: one letter that isn't UTF-8 isn't to put all of it back to how it came.
        let text = String::from_utf8_lossy(&fs::read(dir.join("online.ini")).unwrap_or_default()).into_owned();
        let text = text.trim_start_matches('\u{FEFF}');
        let get = |k: &str| text.lines().find_map(|l| l.split_once('=').filter(|(n, _)| n.trim() == k).map(|(_, v)| v.trim()));
        let on = |k, d| get(k).map_or(d, |v| ["1", "on", "true", "yes"].iter().any(|w| v.eq_ignore_ascii_case(w)));
        let always = |_: &str, _: bool| true;
        crate::menu::use_key(get("menu_key"));
        Settings {
            name: clean_name(get("name").unwrap_or_default()),
            names: crate::menu::Names::read(get("show_names")),
            voice: crate::voice::Set {
                mode: crate::voice::Mode::read(get("voice")),
                key: crate::voice::key(get("voice_key")),
                far: on("voice_far", false),
                volume: get("voice_volume").and_then(|v| v.parse().ok()).unwrap_or(100).min(200),
            },
            share_time: always("share_time", true),
            share_traffic: always("share_traffic", true),
            share_people: always("share_people", true),
            people_acts: always("people_acts", true),
            extras: always("extras_on", false),
            no_police: on("no_police", false),
            share_stars: always("share_stars", true),
            keys: on("quick_keys", true),
            flinch: on("flinch", true),
            share_scenes: on("share_scenes", false),
            auto_update: on("auto_update", true),
            host_at_start: on("host_at_start", false),
            tell_line: on("tell_connection", true),
            tell_paused: on("tell_paused", true),
            tell_wanted: on("tell_wanted", true),
            big_trucks: on("big_trucks", false),
            join_at_start: on("join_at_start", false) && !on("host_at_start", false),
            free_roam: on("free_roam", true),
            guards: on("crash_guards", true),
            share_doors: on("doors_shared", true),
            same_clothes: on("same_clothes", true),
            run_in_menus: on("run_in_menus", false),
            same_cars: on("same_cars", true),
            share_weather: always("share_weather", true),
            share_paint: on("share_paint", false),
            share_load: on("share_load", false),
            // Another word than before, when it was off for everybody and that was kept in the file.
            share_things: on("held_things", true),
            share_songs: on("share_songs", false),
            outfits: always("share_outfits", true),
            cars_proven: on("cars_proven", true),
            make_up_ping: on("make_up_ping", true),
            pedals: on("share_pedals", true),
            poses: on("share_poses", true),
            poses_in_cars: on("poses_in_cars", true),
            poses_of_people: on("poses_of_people", true),
            riders: on("share_riders", false),
            map_icons: on("map_icons", true),
            hands: on("fill_hands", true),
            host_cars: amount(get("host_cars")),
            host_people: amount(get("host_people")),
            pvp: on("pvp", false),
            allow_bring: always("allow_bring", true),
            debug: cfg!(feature = "dev") && on("debug", false),
            share_save: saves::known_here(),
            join_save: saves::known_here() && on("join_save", true),
            look: get("look").and_then(|v| v.parse().ok()).filter(|l: &u8| usize::from(*l) < crate::menu::LOOKS.len()).unwrap_or(0),
        }
    }

    fn save(&self, dir: &Path) {
        let mut text = format!("name={}\nlook={}\nshow_names={}\n", self.name, self.look, self.names.word());
        text += &format!("voice={}\nvoice_key={}\nvoice_far={}\nvoice_volume={}\n", self.voice.mode.word(), crate::voice::key_name(self.voice.key), self.voice.far as u8, self.voice.volume);
        text += &format!("host_cars={}\nhost_people={}\n", self.host_cars, self.host_people);
        if saves::known_here() {
            text += &format!("join_save={}\n", self.join_save as u8);
        }
        if let Some(key) = crate::menu::other_key() {
            text += &format!("menu_key={key}\n");
        }
        for (k, v) in [("share_time", self.share_time), ("share_traffic", self.share_traffic),
            ("make_up_ping", self.make_up_ping), ("share_pedals", self.pedals), ("share_poses", self.poses), ("poses_in_cars", self.poses_in_cars), ("poses_of_people", self.poses_of_people), ("share_riders", self.riders), ("map_icons", self.map_icons), ("fill_hands", self.hands), ("share_people", self.share_people), ("people_acts", self.people_acts), ("extras_on", self.extras), ("no_police", self.no_police), ("share_stars", self.share_stars), ("quick_keys", self.keys), ("flinch", self.flinch), ("share_scenes", self.share_scenes), ("auto_update", self.auto_update), ("free_roam", self.free_roam), ("crash_guards", self.guards), ("same_clothes", self.same_clothes), ("run_in_menus", self.run_in_menus), ("same_cars", self.same_cars), ("doors_shared", self.share_doors), ("share_weather", self.share_weather), ("share_outfits", self.outfits), ("cars_proven", self.cars_proven), ("pvp", self.pvp), ("share_paint", self.share_paint), ("share_load", self.share_load), ("held_things", self.share_things), ("share_songs", self.share_songs), ("allow_bring", self.allow_bring), ("host_at_start", self.host_at_start), ("join_at_start", self.join_at_start), ("tell_connection", self.tell_line), ("tell_paused", self.tell_paused), ("tell_wanted", self.tell_wanted), ("big_trucks", self.big_trucks), ("debug", self.debug)] {
            text += &format!("{k}={}\n", v as u8);
        }
        let _ = saves::write_whole(&dir.join("online.ini"), text.as_bytes());
    }
}

fn stage(age: f64) -> u8 {
    STAGES.iter().filter(|s| age >= s.0).count() as u8
}
const STAGES: [(f64, &str); 6] = [(500.0, "character"), (2000.0, "health"), (3500.0, "traffic"), (4500.0, "cars"), (6000.0, "weather"), (8000.0, "people")];
const HEALTH: u8 = 2;
const TRAFFIC: u8 = 3;
const CARS: u8 = 4;
const WEATHER: u8 = 5;
const PEOPLE: u8 = 6;

const LAST_CODE: &str = "join-code.txt";
pub(crate) const MENU_MS: f64 = 300_000.0;
const SLEPT_MS: f64 = 1000.0;
const MOST_USED: usize = 4;
/// So many guards made peaceful at once, as in FasterMP: a crowd can't grow the list without end.
const MOST_GUARDS: usize = 64;

/// The players with whom the line is another than the last time they were in the game, and whether their game is still the
/// one of before: only this player joined again, a few numbers later. A game that was begun anew counts from elsewhere.
fn new_lines(met: &mut std::collections::BTreeMap<Id, (u16, u16)>, seats: &[Seat], me: Id, mine: u16) -> Vec<(Id, bool)> {
    seats.iter().filter(|s| s.id != me).filter_map(|s| {
        let was = met.insert(s.id, (s.serial, mine));
        (was != Some((s.serial, mine))).then(|| (s.id, was.is_some_and(|w| w.0 == s.serial && (1..=32).contains(&mine.wrapping_sub(w.1)))))
    }).collect()
}

fn old_news(p: &[u8]) -> bool {
    match p.first() {
        // What somebody holds and how often they shot is old news as well: the next one says it again.
        Some(&people::TAG) if p.get(1) == Some(&cars::riders::KIND) => cars::riders::Told::is_news(p),
        Some(&people::TAG) => !matches!(p.get(1), Some(&(people::HITS | crate::carry::KIND | crate::things::KIND | crate::drivers::KIND))),
        Some(&police::TAG) => p.get(1) != Some(&police::HITS),
        Some(&crate::moves::TAG) => true,
        _ => Message::decode(p).is_some(),
    }
}

fn meeting(at: [f32; 3], vel: [f32; 3], far: f32) -> ([f32; 3], f32, f64) {
    let ahead = if far > 30.0 { 1.65 } else { 0.45 };
    let speed = vel[0].hypot(vel[1]);
    if speed < 1.0 {
        return ([at[0] + 2.5, at[1], at[2] + 0.6], 8.0, 800.0);
    }
    let side = [vel[1] / speed * 2.5, -vel[0] / speed * 2.5];
    ([at[0] + vel[0] * ahead + side[0], at[1] + vel[1] * ahead + side[1], at[2] + vel[2] * ahead + 0.6], (8.0 + speed * 0.6).min(25.0), 450.0)
}

struct Boarding {
    car: Entity,
    until: f64,
    next: f64,
    more: u8,
    asked: Option<f64>,
    /// Till then the game may still be letting go of another vehicle.
    lets_go: f64,
}

/// A friend's vehicle that the player sits in, when the friend's game takes it somewhere else at once, as missions do.
/// The copy can't be put there with the player in it wherever another car is near that spot, and was pushed across the
/// map towards it instead. So the player gets out first, goes there, and gets in again. The same when the player drives
/// and the friend's game takes them away as they sit beside: whoever wasn't moved goes after the one who was.
/// When it is this game that moved the player with the vehicle, nothing brings it back: that would end their mission.
#[derive(Default)]
struct Leap {
    /// Where the vehicle was when last looked at, and whether it went somewhere at once since it was with them.
    at: Option<(Entity, [f32; 3], f64)>,
    jumped: bool,
    /// The fastest it went since then.
    fast: f32,
    /// The one that this game moved.
    own: Option<Entity>,
    /// The vehicle, when it last was where the friend has it, and since when it is not.
    with: Option<(Entity, f64, Option<f64>)>,
    out: Option<Out>,
    barred: f64,
    /// The vehicle the player didn't get out of when they should have, and how often.
    kept_in: Option<(Entity, u8)>,
    /// Since when a race or a mission of this game keeps the player from going after them.
    bound: Option<f64>,
    /// The player's own vehicle that the friend was taken away in: it is fetched to them, empty, until then.
    fetch: Option<(Entity, f64)>,
}

/// So far from where their game has them, they are elsewhere.
const WITH_THEM: f32 = 60.0;
const LEAPT: f32 = 75.0;
/// So often the player is taken out of one to go after a friend. If they are still in it then, it is left to them.
const OUTS: u8 = 2;

/// The player is being taken out of the vehicle, to go after the friend.
#[derive(Clone, Copy)]
struct Out {
    car: Entity,
    /// It is the player's own, which they drove.
    own: bool,
    since: f64,
    /// When that is asked for again.
    next: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Moved {
    No,
    /// By the friend's game, and by this one.
    Theirs,
    Own,
    /// By the friend's, but it is too soon to go after them again: better to stand there than to be pushed across the map.
    Wait,
}

impl Leap {
    /// The player isn't out of `car` after all, or in another one, or the friend came back. One they couldn't get out
    /// of is still known to be far from its friend, or it would be pushed across the map to them.
    fn gave_up(&mut self, now: f64, car: Entity, still_in: bool) {
        if still_in {
            let before = self.kept_in.filter(|k| k.0 == car).map_or(0, |k| k.1);
            (self.out, self.kept_in, self.barred) = (None, Some((car, before + 1)), now + 3000.0);
        } else {
            *self = Leap { barred: now + 10_000.0, ..Leap::default() };
        }
    }

    /// The friend is on foot, not far from it, and has been for a moment: they got out. What they do next has nothing
    /// to do with it, as when they take another vehicle and drive off.
    fn on_foot(&mut self, now: f64, at: [f32; 3]) {
        self.with = self.with.filter(|(car, last, _)| now - last < 2000.0 || distance(game::position(*car), at) > 40.0);
    }

    fn holds(&self, car: Entity) -> bool {
        self.kept_in.is_some_and(|k| k.0 == car && k.1 >= OUTS)
    }

    /// Whether the player, who couldn't be got out of it, still sits in `car` far from the friend, who is `there`: it isn't
    /// the friend's vehicle meanwhile, also not by its number, or it would be put to them with the player in it.
    fn keeps(&self, car: Entity, mine: Option<(Entity, i32)>, there: [f32; 3]) -> bool {
        self.holds(car) && mine.is_some_and(|m| m.0 == car) && distance(game::position(car), there) > LEAPT
    }

    /// Whether one of them went where nobody could have driven, or the vehicle stays behind although it was put after
    /// them. `here`: the vehicle, `there`: where the friend has it, `drives`: whether the player here does.
    fn look(&mut self, now: f64, car: Entity, here: [f32; 3], there: [f32; 3], speed: f32, drives: bool) -> Moved {
        let off = distance(here, there);
        let near = off <= 30f32.max(speed);
        if let Some((_, was, at)) = self.at.replace((car, here, now)).filter(|a| a.0 == car) {
            self.jumped |= distance(was, here) > 40f32.max(speed * 2.0 * ((now - at) as f32 / 1000.0).min(1.0));
        } else {
            (self.jumped, self.own, self.fast) = (false, None, 0.0);
        }
        if near {
            (self.jumped, self.own, self.fast, self.kept_in) = (false, None, 0.0, None);
        }
        self.fast = self.fast.max(speed);
        let with = self.with.filter(|w| w.0 == car);
        self.with = match with {
            _ if near => Some((car, now, None)),
            Some((_, last, since)) => Some((car, last, since.or(Some(now)))),
            None => None,
        };
        if self.own.is_some() {
            return Moved::Own;
        }
        let Some((_, last, Some(since))) = self.with else { return Moved::No };
        // Nothing was heard for a while: they drove on meanwhile. Whoever sits beside the player here may be held up in
        // their own game for longer, and is no further behind than the player drove since.
        let (fast, ms) = if drives { (self.fast, now - last) } else { (speed, since - last) };
        let drove = fast.max(10.0) * (2.0 + 1.5 * ms as f32 / 1000.0);
        let far = off > LEAPT.max(drove);
        // A passenger's vehicle is only ever put where the friend has it: if it jumped elsewhere, this game did that,
        // however short the way.
        if self.jumped && (far || !drives) {
            self.own = Some(car);
            return Moved::Own;
        }
        match now >= self.barred {
            true if far || !drives && now - since > 1500.0 => Moved::Theirs,
            false if far => Moved::Wait,
            _ => Moved::No,
        }
    }
}

/// So long after a friend was last in the game, their character is taken away.
const GONE_MS: f64 = 30_000.0;

/// Hosting by itself, once after the game's start: when the player has stood in their story for a moment, unless they
/// went online themselves before.
#[derive(Default)]
struct FirstHost {
    since: Option<f64>,
    over: bool,
}

impl FirstHost {
    const AFTER_MS: f64 = 5000.0;

    /// `taken`: a game is on already or was, or the friend's story is loaded, which is joined again. Yes only once.
    fn now(&mut self, now: f64, there: bool, taken: bool) -> bool {
        self.over |= taken;
        if self.over || !there {
            self.since = None;
            return false;
        }
        self.over = now - *self.since.get_or_insert(now) >= Self::AFTER_MS;
        self.over
    }
}

struct App {
    dir: PathBuf,
    /// Since when no friend is in the game any more, while their character is still there.
    gone_since: Option<f64>,
    first_host: FirstHost,
    start: Instant,
    log: Log,
    menu: Menu,
    chat: Chat,
    tags: crate::tags::Tags,
    voice: crate::voice::Voice,
    poses: crate::pose::Poses,
    poses_tried: crate::pose::Trial,
    icons: crate::icons::Icons,
    icons_tried: crate::pose::Trial,
    hands_tried: crate::pose::Trial,
    was_dead: bool,
    set: Settings,
    link: Option<Link>,
    hosting: bool,
    together: bool,
    last_code: Option<String>,
    dead: [bool; 2],
    test: bool,
    track: Track,
    body: Body,
    friend_car: FriendCar,
    boarding: Option<Boarding>,
    wish: seats::Wish,
    barred: bool,
    barred_at: f64,
    their_seat: Option<(Entity, i32)>,
    has_mine: Option<Entity>,
    stop_at: f64,
    climbs: Option<((Entity, i32), f64, f64)>,
    they_climb: Option<(Ride, f64, f64)>,
    kept_out: Option<((Entity, i32), f64)>,
    nearest: (bool, f64),
    contest: Contest<Entity>,
    police_off: (bool, f64),
    stars: (u8, f64),
    wanted: crate::police::Wanted,
    shared: crate::police::Shared,
    heat: crate::heat::Heat,
    chased: bool,
    story: Story,
    offered: Arc<Mutex<Option<crate::joinsave::Hash>>>,
    their_stars: u8,
    marks: crate::mark::Marks,
    go_asked: f64,
    follow_in: Option<(Entity, f64)>,
    leap: Leap,
    trip: Option<Trip>,
    trip_to: Option<Id>,
    slow: Slow,
    census_at: f64,
    scripts: (f64, std::collections::BTreeMap<u32, (u32, String)>),
    starts: crate::starts::Starts,
    starts_set: bool,
    calmed: Vec<(u64, u32)>,
    guards: Vec<(Entity, u64, u64)>,
    pause: crate::pause::Pause,
    unpaused: crate::unpaused::Unpaused,
    theirs_only: Option<(Entity, Entity)>,
    carried: aboard::Carried,
    pilot: Option<Id>,
    nearest_wheel: Option<Entity>,
    /// The game went for the friend's vehicle and was stopped, as the button may be tapped for the player's own or held.
    undecided: bool,
    last_car: Option<Entity>,
    sender: Sender,
    fleet: Fleet,
    own_cars: cars::Own,
    bin: Bin,
    crowd: people::Sender,
    walkers: Walkers,
    crowd_at: f64,
    cops: (people::Sender, cars::Sender),
    cop_walkers: Walkers,
    swings: Swings,
    cop_fleet: Fleet,
    tow: cars::Tow,
    aboard: cars::Aboard,
    cops_at: f64,
    fighters_at: f64,
    real_drivers: crate::drivers::Real,
    real_riders: cars::riders::Teller,
    riders: cars::riders::Riders,
    check: Option<(Wheels, u64)>,
    ambience: Ambience,
    arms: crate::arms::Arms,
    paint: Paint,
    cant_told: [bool; 3],
    outfits: crate::outfits::Sync,
    share_outfits: bool,
    gaps: [crate::exact::Gap; 6],
    exact_tried: bool,
    gaps_at: f64,
    signals: Signals,
    doors: crate::doors::Doors,
    chosen: Chosen,
    driving: bool,
    reader: Reader,
    emotes: Emotes,
    feed: Feed,
    vitals: Vitals,
    damage: Damage,
    weather: Weather,
    map: Map,
    race: crate::race::Race,
    load: crate::carry::Carry,
    things: crate::things::Things,
    phone: crate::phone::Theirs,
    #[cfg(feature = "dev")]
    held_for_test: Option<Option<crate::things::Thing>>,
    #[cfg(feature = "dev")]
    holds_for_test: crate::things::Things,
    own: rules::Own,
    was_me: Option<Entity>,
    called: bool,
    called_by: Option<Id>,
    maybe_another: Option<String>,
    joined: Option<String>,
    traffic_at: f64,
    sent_at: f64,
    sends: u32,
    heard_at: f64,
    linked: bool,
    ticked: f64,
    used: Vec<Entity>,
    deck: aboard::Deck,
    said_police: bool,
    waited: bool,
    here_since: Option<f64>,
    stage: u8,
    unseen_at: f64,
    last: Option<(f64, [f32; 3])>,
    vel: [f32; 3],
    summon: u8,
    summoned: Option<u8>,
    clock_at: f64,
    hold: Option<(f64, [f32; 3])>,
    note: (f64, String),
    saves_said: Option<String>,
    update_said: Option<String>,
    update_at: f64,
    can_update: bool,
    asked: Option<(Act, f64)>,
    code_was: Option<(Option<String>, Option<String>)>,
    saves_planned: bool,
    friends_save: bool,
    rejoin: Option<String>,
    rejoin_at: Option<f64>,
    loading_hidden: bool,
    loading_step: Option<Step>,
    report_at: f64,
    others: Others,
    mates: std::collections::BTreeMap<Id, mate::Mate>,
    whose: Option<Id>,
    me_id: Id,
    cars_of: mate::Cars,
    my: mate::My,
    leaving: Vec<mate::Mate>,
    aside: Option<mate::Mate>,
    sides: cars::Sides,
    seats: Vec<Seat>,
    /// By whom each number was taken when it was last heard of, and the player's own number's serial then.
    met: std::collections::BTreeMap<Id, (u16, u16)>,
    partner: Option<Id>,
}

impl App {
    fn new(dir: PathBuf) -> App {
        let start = Instant::now();
        #[cfg(all(windows, not(feature = "dev")))]
        let log: Log = Arc::new(|_| {});
        // Linux: nobody has played this one much yet, so what happens is written down, in .pengvin/logs on this PC only.
        #[cfg(all(target_os = "linux", not(feature = "dev")))]
        let log: Log = Arc::new(crate::linux::write_down);
        #[cfg(feature = "dev")]
        let log: Log = {
            use std::io::Write;
            let file = Mutex::new(fs::File::create(dir.join("dev.log")).ok());
            Arc::new(move |line| {
                if let Some(f) = file.lock().unwrap().as_mut() {
                    let _ = writeln!(f, "[{:9.2}] {line}", start.elapsed().as_secs_f32());
                }
            })
        };
        let mut race = crate::race::Race::default();
        race.tracks = crate::tracks::Tracks::load(&dir);
        race.rivals.dir = dir.join("tracks");
        let mut set = Settings::load(&dir);
        let [poses_tried, icons_tried] = ["poses", "icons"].map(|what| crate::pose::Trial::new(&dir, what));
        // What is written into the scripts' memory shows only as that is swept, some minutes later.
        let hands_tried = crate::pose::Trial::new(&dir, "hands").for_ms(300_000.0);
        let off = [set.poses && poses_tried.failed(), set.map_icons && icons_tried.failed(), set.hands && hands_tried.failed()];
        (set.poses, set.map_icons, set.hands) = (set.poses && !off[0], set.map_icons && !off[1], set.hands && !off[2]);
        if off != [false; 3] {
            set.save(&dir);
        }
        let went: Vec<&str> = ["body moves", "map icons", "hands"].into_iter().zip(off).filter(|w| w.1).map(|w| w.0).collect();
        let went_off = (!went.is_empty()).then(|| went.join(", "));
        let share_outfits = set.outfits;
        looks::ON.store(set.same_clothes, Relaxed);
        presets::ON.store(set.same_cars, Relaxed);
        let chat = Chat::new(&set.name, clipboard);
        let reader = Reader::default();
        let last_code = fs::read_to_string(dir.join(LAST_CODE)).ok().filter(|c| parse_code(c).is_ok());
        App {
            last_code, dead: [false; 2],
            update_said: None, update_at: 0.0, can_update: crate::update::can(&dir), asked: None, code_was: None,
            saves_said: saves::result(&dir).or_else(|| went_off.map(|w| format!("Off after the game ended twice: {w}"))), saves_planned: saves::planned(&dir),
            friends_save: saves::title_dir().is_ok_and(|t| saves::friends_in_use(&t)),
            rejoin: saves::rejoin(&dir), rejoin_at: None, loading_hidden: false, loading_step: None,
            dir, gone_since: None, first_host: FirstHost::default(), start, log, set, chat, tags: Default::default(), voice: Default::default(), poses: Default::default(), poses_tried, icons: Default::default(), icons_tried, hands_tried, was_dead: false,
            menu: Menu::default(), link: None, hosting: false, together: false, test: false, track: Track::default(), body: Body::default(),
            exact_tried: false, boarding: None, undecided: false, wish: Default::default(), barred: false, barred_at: f64::MIN, their_seat: None, has_mine: None, stop_at: 0.0, climbs: None, they_climb: None, kept_out: None, nearest: (false, f64::MIN), contest: Contest::default(), police_off: (false, 0.0), stars: (0, 0.0), wanted: Default::default(), shared: Default::default(), heat: Default::default(), chased: false, story: Story::default(), marks: Default::default(), go_asked: f64::MIN, follow_in: None, leap: Leap::default(), slow: Default::default(), offered: Default::default(), their_stars: 0, census_at: 0.0, scripts: (0.0, Default::default()), starts: Default::default(), starts_set: false, calmed: Vec::new(), guards: Vec::new(), pause: Default::default(), unpaused: Default::default(), theirs_only: None, carried: Default::default(), pilot: None, nearest_wheel: None, friend_car: FriendCar::default(), last_car: None, sender: Sender::default(), fleet: Fleet::default(), own_cars: cars::Own::default(), bin: Bin::default(),
            crowd: people::Sender::default(), walkers: Walkers::default(), swings: Swings::default(), crowd_at: 0.0, trip: None, trip_to: None,
            cops: (people::Sender::default().police(), cars::Sender::default().police()),
            cop_walkers: Walkers::default().keeping_own(), cop_fleet: Fleet::of_police(), tow: Default::default(), aboard: Default::default(), cops_at: 0.0, fighters_at: 0.0, real_drivers: Default::default(), real_riders: Default::default(), riders: Default::default(), check: None,
            ambience: Ambience::default(), arms: Default::default(), signals: Signals::default(), doors: Default::default(), chosen: Chosen::default(), driving: false, reader, emotes: Emotes::default(), feed: Feed::default(), paint: Paint::default(), cant_told: Default::default(), outfits: Default::default(), share_outfits, gaps: Default::default(), gaps_at: 0.0, vitals: Vitals::default(), damage: Damage::default(), weather: Weather::default(), map: Map::default(), race, was_me: None, called: false, called_by: None, maybe_another: None, joined: None,
            load: Default::default(),
            things: Default::default(),
            phone: Default::default(),
            #[cfg(feature = "dev")]
            held_for_test: None,
            #[cfg(feature = "dev")]
            holds_for_test: Default::default(),
            own: Default::default(),
            traffic_at: 0.0,
            sent_at: 0.0, sends: 0, heard_at: f64::MIN, linked: false, ticked: 0.0, used: Vec::new(), deck: Default::default(), said_police: false, waited: false, here_since: None, stage: 0, unseen_at: f64::MIN, last: None, vel: [0.0; 3], summon: 0, summoned: None, clock_at: 0.0, hold: None,
            note: (0.0, String::new()), report_at: 0.0,
            others: Others::default(), mates: Default::default(), whose: None, me_id: 0, cars_of: Default::default(), my: Default::default(), leaving: Vec::new(), aside: None, sides: Default::default(), seats: Vec::new(), met: Default::default(), partner: None,
        }
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    /// Another car after they said that they are ready: that one counts then.
    fn unready(&mut self) {
        if self.race.open().is_some_and(|v| v.mine == crate::lobby::Answer::Ready) {
            self.race.asked.push(Ask::Ready);
        }
    }

    fn say(&mut self, text: &str) {
        self.say_for(6000.0, text);
    }

    fn say_for(&mut self, ms: f64, text: &str) {
        (self.log)(&format!("menu: {text}"));
        self.note = (self.now() + ms, text.into());
    }

    fn name_at(&self, seat: Seat) -> String {
        let name = if Some(seat.id) == self.partner { self.joined.clone() } else { self.mate_name(seat.id).or_else(|| self.others.name_of(seat.id)) };
        name.unwrap_or_else(|| format!("player {}", seat.id))
    }

    fn friend_here(&self) -> bool {
        self.heard_lately() || self.friend_waits()
    }

    fn heard_lately(&self) -> bool {
        self.now() - self.heard_at < 4000.0
    }

    fn friend_waits(&self) -> bool {
        !self.heard_lately() && self.linked && self.now() - self.heard_at < MENU_MS
            && self.track.latest().is_none_or(|f| f.ride.as_ref().is_none_or(|r| !cars::air::model_flies(r.model)))
    }

    fn slept(&mut self, ms: f64) {
        self.heard_at += ms;
        self.friend_car.slept(ms);
        self.fleet.slept(ms);
        self.cop_fleet.slept(ms);
        self.walkers.slept(ms);
        self.cop_walkers.slept(ms);
        self.riders.slept(ms);
        (self.log)(&format!("this game stood still for {:.1} s, all is kept", ms / 1000.0));
    }

    fn facts(&self, status: &Status) -> Facts {
        Facts {
            online: self.link.is_some(),
            hosting: self.hosting,
            share_save: self.set.share_save,
            join_save: self.set.join_save,
            save_choice: saves::known_here(),
            has_code: status.code.is_some(),
            can_rejoin: self.last_code.is_some(),
            friend: self.friend_here(),
            friend_car: self.friend_car.entity().is_some(),
            test: self.test,
            name: self.set.name.clone(),
            names: self.set.names,
            voice: self.set.voice.mode.label(self.set.voice.key),
            voice_far: self.set.voice.far,
            voice_key: crate::voice::key_name(self.set.voice.key),
            voice_volume: self.set.voice.volume,
            streets: [self.set.host_cars, self.set.host_people],
            extra: self.switches(),
            page: self.menu.page,
            emote: self.emotes.label(),
            share_time: self.set.share_time,
            share_traffic: self.set.share_traffic,
            share_people: self.set.share_people,
            people_acts: self.set.people_acts,
            extras: self.set.extras,
            outfits: self.share_outfits,
            paint: self.set.share_paint,
            paint_off: self.set.share_paint && paint::why_off().is_some(),
            hosts: self.follows(),
            exact: self.body.exact.is_some(),
            no_police: self.set.no_police,
            share_stars: self.set.share_stars,
            stars_alone: self.friend_here() && self.track.latest().is_some_and(|f| f.flags & state::OWN_STARS != 0),
            keys: self.set.keys,
            free_roam: self.set.free_roam,
            lamps: self.driving.then(|| {
                let lights = match self.chosen.lights {
                    Lights::Auto => "automatic",
                    Lights::Off => "off",
                    Lights::Low => "on",
                    Lights::High => "high beams",
                };
                let blinkers = match (self.chosen.left, self.chosen.right) {
                    (false, false) => "off",
                    (true, false) => "left",
                    (false, true) => "right",
                    (true, true) => "hazards",
                };
                (lights, blinkers)
            }),
            share_weather: self.set.share_weather,
            pvp: self.set.pvp,
            look: self.set.look,
            auto_update: self.can_update.then_some(self.set.auto_update),
            host_at_start: self.set.host_at_start,
            join_at_start: self.set.join_at_start,
            others: if self.hosting { status.players.iter().filter(|s| s.id != HOST_ID).map(|s| (*s, self.name_at(*s))).collect() } else { Vec::new() },
            asked: self.asked.filter(|a| self.now() - a.1 < 5000.0).map(|a| a.0),
            pvp_on: self.vitals.pvp_on(),
            allow_bring: self.set.allow_bring,
            debug: self.set.debug,
            racing: self.race.on(),
            race: self.race.open().map(|v| (v.own, v.mine)),
            race_car: (self.race.garage.name().into(), self.race.garage.own(), self.race.garage.upgraded),
            beside: self.race.garage.beside(),
            npcs: self.race.garage.npcs,
            track: { let t = &self.race.tracks; (t.chosen().name.clone(), t.chosen().own, t.laps) },
            making: self.race.tracks.making(),
            can_send_save: self.hosting && status.connected && self.set.share_save,
            save_doing: self.link.as_ref().and_then(|l| l.desk.doing()),
            save_offer: self.link.as_ref().and_then(|l| l.desk.offer()),
            save_planned: self.saves_planned,
            friends_save: self.friends_save,
        }
    }

    fn offer_save(&mut self, status: &Status) {
        let Some(link) = self.link.as_ref().filter(|_| self.hosting && status.connected) else { return };
        if link.desk.doing().is_some() {
            link.desk.cancel();
            return self.say("Your save is not offered any more");
        }
        let (desk, log, name, kept, offered) = (link.desk.clone(), self.log.clone(), self.set.name.clone(), self.dir.join(SHARED_SAVE), self.offered.clone());
        std::thread::spawn(move || {
            let packed = saves::title_dir().and_then(|t| saves::newest(&t)).and_then(|(s, made)| Ok((s.pack()?, s.slot, made)));
            match packed {
                Ok((bytes, slot, made)) => {
                    let mins = made.elapsed().unwrap_or_default().as_secs() / 60;
                    let age = if mins < 120 { format!("{mins} min") } else { format!("{} hours", mins / 60) };
                    log(&format!("save: offering {slot}, {} bytes, {age} old", bytes.len()));
                    desk.tell(format!("Offered your save, {age} old: your friend says yes in their menu"));
                    // From now on it is what everyone who joins gets, or the older one would come over it again.
                    let _ = saves::write_whole(&kept, &bytes);
                    *offered.lock().unwrap() = Some(crate::joinsave::hash(&bytes));
                    desk.share(Some(bytes.clone()), &name);
                    desk.give(bytes, format!("{slot}, {age} old"));
                }
                Err(e) => {
                    log(&format!("save: {e:#}"));
                    desk.tell(format!("Can't send a save: {e:#}"));
                }
            }
        });
    }

    fn share_save(&self, fresh: bool) {
        let Some(link) = self.link.as_ref().filter(|_| self.hosting && self.set.share_save) else { return };
        let (desk, log, name, kept, offered) = (link.desk.clone(), self.log.clone(), self.set.name.clone(), self.dir.join(SHARED_SAVE), self.offered.clone());
        std::thread::spawn(move || {
            let old = std::fs::read(&kept).ok().filter(|_| !fresh).and_then(|b| saves::Save::unpack(&b).ok().map(|s| (b, s.slot)));
            let got = old.map(Ok).unwrap_or_else(|| {
                let (bytes, slot) = saves::title_dir().and_then(|t| saves::newest(&t)).and_then(|(s, _)| Ok((s.pack()?, s.slot)))?;
                let _ = saves::write_whole(&kept, &bytes);
                Ok::<_, anyhow::Error>((bytes, slot))
            });
            match got {
                Ok((bytes, slot)) => {
                    log(&format!("save: shared on join: {slot}, {} bytes{}", bytes.len(), if fresh { ", the newest" } else { "" }));
                    *offered.lock().unwrap() = Some(crate::joinsave::hash(&bytes));
                    desk.share(Some(bytes), &name);
                }
                Err(e) => {
                    log(&format!("save: not shared on join: {e:#}"));
                    desk.tell(format!("Your friend plays in their own story: {e:#}"));
                }
            }
        });
    }

    fn plan_saves(&mut self, act: Act) {
        match act {
            Act::OwnSaves => match saves::plan_own(&self.dir) {
                Ok(()) => {
                    let day = saves::title_dir().ok().and_then(|t| saves::own_from(&t));
                    self.say_for(20_000.0, &day.map_or("Close the game and start it again: then your own saves are back".into(), |day| format!("Restart for your saves from {day}. Newer ones are kept")));
                }
                Err(e) => self.say(&format!("Can't do that: {e:#}")),
            },
            _ => {
                let hosts = saves::known(&self.dir).planned.is_some();
                saves::forget_plan(&self.dir);
                if hosts && self.set.join_save {
                    self.set.join_save = false;
                    if let Some(link) = &self.link {
                        link.desk.set_join_save(false);
                    }
                    self.say("Your saves stay as they are. Join in host's save is now Off");
                } else {
                    self.say("Your saves stay as they are");
                }
            }
        }
        self.saves_planned = saves::planned(&self.dir);
    }

    fn forget_friend(&mut self) {
        self.load.stop();
        self.things.stop();
        if let Some(id) = self.whose.or(self.partner) {
            looks::forget_friend(id);
        }
        self.body.unplaced();
        if self.trip_to == self.whose {
            self.safe_again();
            self.trip = None;
        }
        (self.track, self.heard_at, self.summoned, self.leap) = (Track::default(), f64::MIN, None, Leap::default());
        self.outfits = Default::default();
        self.arms.stop();
        self.marks = Default::default();
        if let Some(id) = self.whose.or(self.partner) {
            self.fleet.stop_from(id);
            self.cop_fleet.stop_from(id);
            self.riders.stop(Some(id));
            self.tow.stop_from(id);
            if self.called_by == Some(id) {
                self.called = false;
            }
        }
        self.friend_car.presets = Default::default();
        self.vitals.stop();
        self.damage.stop();
        self.swings.stop();
        self.paint = Paint::default();
        self.ambience.stop();
        self.signals.stop();
        self.feed = Feed::default();
        if self.whose.is_none() {
            self.shared = Default::default();
            if self.mates.is_empty() {
                self.tow.stop();
                self.fleet.stop();
                self.cop_fleet.stop();
                self.riders.stop(None);
                [&mut self.fleet.presets, &mut self.cop_fleet.presets].into_iter().for_each(|p| *p = Default::default());
            }
            self.weather.stop();
        }
    }

    fn go_online(&mut self, role: Role) {
        self.race.leave();
        // Whoever goes online by hand needs no joining by itself any more, now or after leaving.
        self.rejoin = None;
        self.drop_mates();
        self.forget_friend();
        self.chat.start_over();
        self.story = Story::default();
        *self.offered.lock().unwrap() = None;
        self.hosting = matches!(role, Role::Host { .. });
        let link = Link::start_with(role, self.log.clone(), Some(self.dir.clone()));
        link.desk.set_join_save(self.set.join_save);
        self.link = Some(link);
        (self.loading_hidden, self.loading_step) = (false, None);
        self.share_save(false);
    }

    fn act(&mut self, act: Act, me: Option<Entity>, status: &Status) {
        let now = self.now();
        if act.twice() && self.asked.take().is_none_or(|a| a.0 != act || now - a.1 >= 5000.0) {
            self.asked = Some((act, now));
            return;
        }
        if self.hosts_to_decide(act) {
            return self.say(rules::HOSTS);
        }
        if matches!(act, Act::Create | Act::Join | Act::Rejoin) {
            self.own_again();
        }
        match act {
            Act::Create => {
                self.go_online(Role::Host { identity: self.dir.join("host-identity.bin") });
                self.say("Game created. Copy the join code and send it");
            }
            Act::Join => match clipboard().filter(|c| parse_code(c).is_ok()).or_else(|| crate::wine::friends_code(&self.dir)) {
                Some(code) => {
                    let _ = fs::write(self.dir.join(LAST_CODE), code.trim());
                    self.last_code = Some(code.clone());
                    self.go_online(Role::Join { code });
                    self.say("Joining...");
                }
                #[cfg(target_os = "linux")]
                None if !crate::linux::clipboard::reachable() => self.say("Can't read the clipboard: install wl-clipboard (or xclip)"),
                None => self.say("Copy the whole join code first, then try again"),
            },
            Act::Rejoin => {
                if let Some(code) = self.last_code.clone() {
                    self.go_online(Role::Join { code });
                    self.say("Joining your last game...");
                }
            }
            Act::CopyCode => {
                let done = status.code.as_deref().is_some_and(set_clipboard);
                let kept = status.code.as_deref().is_some_and(|c| crate::wine::keep_code(&self.dir, c));
                self.say(match (done, kept) {
                    (true, false) => "Join code copied. Paste it to your friend",
                    #[cfg(target_os = "linux")]
                    (true, true) => "Join code copied. It is in my-code.txt too",
                    #[cfg(target_os = "linux")]
                    (false, true) => "Couldn't copy: the code is in your mods folder, .pengvin/data/duomp/my-code.txt",
                    #[cfg(windows)]
                    (true, true) => "Join code copied. It is in mods/duomp/my-code.txt too",
                    #[cfg(windows)]
                    (false, true) => "Couldn't copy: the join code is in mods/duomp/my-code.txt",
                    (false, false) => "Couldn't copy: try again",
                });
            }
            Act::NewCode | Act::Kick(_) => {
                let who = if let Act::Kick(seat) = act { Some((seat, self.name_at(seat))) } else { None };
                if let Some(link) = self.link.as_ref().filter(|_| self.hosting) {
                    link.order(who.as_ref().map_or(Order::NewCode, |w| Order::Kick(w.0)));
                    self.code_was = Some((status.code.clone(), who.map(|w| w.1)));
                }
            }
            Act::Leave => {
                self.code_was = None;
                (self.link, self.hosting) = (None, false);
                self.others.clear(&mut self.bin);
                self.drop_mates();
                self.chat.start_over();
                self.race.leave();
                self.forget_friend();
                self.away_with_the_body(self.now());
                self.say("You left the game");
            }
            Act::Teleport => self.go_to_friend(me),
            Act::GetIn => self.get_in(me),
            Act::Bring => {
                self.summon = self.summon.wrapping_add(1);
                self.say("Asked your friend's game to bring them");
            }
            Act::PasteName => match clipboard().filter(|c| (1..=20).contains(&c.trim().len())) {
                Some(name) => {
                    self.set.name = clean_name(&name);
                    self.chat.rename(&self.set.name);
                    self.say("Name changed");
                }
                None => self.say("Copy a name first (20 letters at most)"),
            },
            Act::Emote => {
                let now = self.now();
                if let Some(why) = me.and_then(|me| self.emotes.next(now, me, self.set.extras)) {
                    self.say(why);
                }
            }
            Act::Names => self.set.names = self.set.names.next(),
            Act::Voice => self.set.voice.mode = self.set.voice.mode.next(),
            Act::VoiceFar => self.set.voice.far ^= true,
            Act::VoiceKey => self.set.voice.key = crate::voice::next_key(self.set.voice.key),
            Act::VoiceVolume => self.set.voice.volume = crate::voice::next_volume(self.set.voice.volume),
            Act::Switch(i) => self.switch(i),
            Act::HostCars => self.set.host_cars = next_amount(self.set.host_cars),
            Act::HostPeople => self.set.host_people = next_amount(self.set.host_people),
            Act::Open(_) => {}
            Act::ShareTime => self.set.share_time ^= true,
            Act::ShareTraffic => {
                self.set.share_traffic ^= true;
                self.fleet.stop();
            }
            Act::Lights => {
                self.chosen.lights = match self.chosen.lights {
                    Lights::Auto => Lights::Low,
                    Lights::Low => Lights::High,
                    Lights::High => Lights::Off,
                    Lights::Off => Lights::Auto,
                }
            }
            Act::Blinkers => {
                (self.chosen.left, self.chosen.right) = match (self.chosen.left, self.chosen.right) {
                    (false, false) => (true, false),
                    (true, false) => (false, true),
                    (false, true) => (true, true),
                    (true, true) => (false, false),
                }
            }
            Act::OfferSave => self.offer_save(status),
            Act::TakeSave | Act::RefuseSave => {
                if let Some(link) = &self.link {
                    link.desk.answer(act == Act::TakeSave);
                }
            }
            Act::OwnSaves | Act::KeepSaves => self.plan_saves(act),
            Act::ShareSave => {
                self.set.share_save ^= true;
                match &self.link {
                    Some(link) if self.hosting && !self.set.share_save => link.desk.share(None, ""),
                    _ => self.share_save(false),
                }
            }
            Act::NewestSave => {
                self.share_save(true);
                self.say("Your friend gets your newest save at their next join, then restarts");
            }
            Act::JoinSave => {
                self.set.join_save ^= true;
                if let Some(link) = &self.link {
                    link.desk.set_join_save(self.set.join_save);
                }
                if self.set.join_save {
                    self.say("The host's save comes when you next join");
                } else {
                    if saves::known(&self.dir).planned.is_some() {
                        saves::forget_plan(&self.dir);
                        self.saves_planned = saves::planned(&self.dir);
                    }
                    self.say(if self.friends_save { "Own save from now on. A friend's story is in: Put my own saves back" } else { "You join with your own save from now on" });
                }
            }
            Act::Police => self.set.no_police ^= true,
            Act::Keys => self.set.keys ^= true,
            Act::ShareStars => {
                self.set.share_stars ^= true;
                self.say(if self.set.share_stars { "Shared stars on, once your friend has it on too" } else { "Shared stars off for both: each has their own again" });
            }
            Act::FreeRoam => {
                self.set.free_roam ^= true;
                self.free_roam();
            }
            Act::Exact => {
                crate::exact::unwant_all();
                let was = self.body.exact.take().is_some();
                if !was {
                    self.body.exact = crate::exact::Exact::open();
                    if self.body.exact.is_none() {
                        self.say("This game version doesn't allow it");
                    }
                }
                (self.log)(&format!("exact friend position: {}", self.body.exact.is_some()));
            }
            Act::Outfits => {
                self.share_outfits ^= true;
                self.set.outfits = self.share_outfits;
                self.say(if self.share_outfits { "Share clothes on. Both players must turn it on." } else { "Share clothes off" });
                self.outfits = Default::default();
            }
            Act::Paint => {
                self.set.share_paint ^= true;
                self.paint = Paint::default();
            }
            Act::Extras => {
                self.outfits.retry();
                self.set.extras ^= true;
                let stop = |a: &mut App| {
                    a.ambience.stop();
                    a.signals.stop();
                    a.signals.speaks_for(&a.my.signals);
                };
                stop(self);
                self.mate_ids().into_iter().for_each(|id| self.with(id, stop));
            }
            Act::SharePeople => self.set.share_people ^= true,
            Act::PeopleActs => self.set.people_acts ^= true,
            Act::CarCheck => {
                let near = me.and_then(|me| {
                    let here = game::position(me);
                    let far = |e: &Entity| distance(game::position(*e), here);
                    game::vehicles().into_iter().min_by(|a, b| far(a).total_cmp(&far(b)))
                });
                match near {
                    Some(e) => self.check = Some((Wheels::default(), game::model(e))),
                    None => self.say("Stand near a car first"),
                }
            }
            Act::ShareWeather => self.set.share_weather ^= true,
            Act::Pvp => self.set.pvp ^= true,
            Act::AutoUpdate => self.set.auto_update ^= true,
            Act::JoinAtStart => {
                self.set.join_at_start ^= true;
                self.set.host_at_start &= !self.set.join_at_start;
                self.say(match (self.set.join_at_start, self.last_code.is_some()) {
                    (false, _) => "Auto join is off",
                    (true, true) => "Auto join is on: from the next start on you join your last game by yourself",
                    (true, false) => "Auto join is on: join a game once, and the next start joins it again",
                });
            }
            Act::HostAtStart => {
                self.set.host_at_start ^= true;
                self.set.join_at_start &= !self.set.host_at_start;
                self.say(if self.set.host_at_start { "Autohost is on: from the next start on your game is created by itself" } else { "Autohost is off" });
            }
            Act::Look => {
                self.set.look = (self.set.look + 1) % crate::menu::LOOKS.len() as u8;
                game::note(&format!("look for the friend: {}", crate::menu::LOOKS[usize::from(self.set.look)].0));
            }
            Act::Race => {
                // An open race wants a car next, so the menu stays there.
                let ask = if self.race.on() { Ask::Stop } else { Ask::Open };
                self.race.asked.push(ask);
                self.menu.open &= ask == Ask::Open;
            }
            Act::RaceReady | Act::RaceNotNow | Act::RaceGo | Act::RaceClose => {
                self.race.asked.push(match act { Act::RaceReady => Ask::Turn, Act::RaceNotNow => Ask::NotNow, Act::RaceGo => Ask::Go, _ => Ask::Close });
                self.menu.open = false;
            }
            Act::RaceCar => {
                self.race.garage.next();
                self.unready();
            }
            Act::RaceUpgrades => {
                self.race.garage.upgraded ^= true;
                self.unready();
            }
            Act::RaceBeside => self.race.garage.next_beside(),
            Act::RaceNpcs => self.race.garage.next_npcs(),
            Act::RaceSkill => self.race.garage.next_skill(),
            Act::TrackNext => self.race.tracks.next(),
            Act::TrackLaps => self.race.tracks.next_laps(),
            Act::TrackName => {
                let named = self.race.tracks.rename(&clipboard().unwrap_or_default());
                self.say(&named.map_or_else(String::from, |n| format!("The track is called {n} now")));
            }
            Act::TrackRemove => {
                let gone = self.race.tracks.remove();
                self.say(&gone.map_or_else(String::from, |n| format!("{n} is off the list, its file is in tracks/removed")));
            }
            Act::TrackBuild => {
                self.race.tracks.begin();
                self.menu.open = false;
            }
            Act::TrackSave => {
                let kept = self.race.tracks.save();
                self.say(&kept.map_or_else(String::from, |n| format!("Saved as {n}, and chosen for the next race")));
            }
            Act::TrackGiveUp => {
                self.race.tracks.give_up();
                self.say("The new track is thrown away");
            }
            Act::AllowBring => self.set.allow_bring ^= true,
            Act::Debug => self.set.debug ^= true,
            Act::Test => {
                self.test ^= true;
                self.forget_friend();
                self.vitals.testing = self.test;
            }
        }
        self.save_settings();
        self.tell_rules();
    }

    fn go_to_friend(&mut self, me: Option<Entity>) {
        if self.race.placing() {
            return self.say("Not now: the race is about to start");
        }
        let (Some(me), Some(friend)) = (me, self.track.latest().cloned()) else { return };
        if game::in_vehicle(me) {
            return self.say("Get out of the vehicle first");
        }
        if self.pause.on(self.now()) {
            return self.say("Wait a moment, then try again");
        }
        let free = game::steady(me) && game::entering(me).is_none();
        if game::teleport_off() {
            return self.say(game::TELEPORT_OFF);
        }
        if !free {
            return self.say("Walk a few steps first, then try again");
        }
        if self.trip.is_some() || self.boarding.is_some() {
            return self.say("On the way already");
        }
        self.trip = Trip::new(self.now(), me, game::position(me), friend.pos, self.race.on());
        self.trip_to = self.whose;
        self.hold = None;
        self.say(if self.trip.is_some() { "Going to your friend..." } else { "Can't go there: your friend isn't in the world yet" });
    }

    fn travel(&mut self, now: f64, me: Option<Entity>) {
        travel::no_car();
        let Some(mut trip) = self.trip.take() else { return travel::let_go(false) };
        if self.boarding.is_some() {
            return travel::let_go(false);
        }
        let friend = self.track.latest().filter(|_| self.friend_here()).map(|f| (f.pos, f.flags & state::IN_VEHICLE != 0));
        let stop = self.race.on() && !trip.racing || self.race.placing() || trip.loading() && self.pause.on(now);
        let (Some(me), Some(friend), false) = (me.filter(|m| *m == trip.me), friend, stop) else {
            travel::let_go(false);
            return self.say("Didn't get to your friend: something else came up");
        };
        let seen = trip.look(now, friend);
        match trip.step(now, &seen) {
            travel::Step::Wait => self.trip = Some(trip),
            travel::Step::Go(to, land) => {
                self.emotes.stop(me);
                game::load_ground(to);
                game::place(me, to);
                travel::let_go(false);
                if game::teleport_off() {
                    return self.say(game::TELEPORT_OFF);
                }
                if trip.along {
                    travel::stay(me);
                }
                self.hold = land.then_some((now + 4000.0, to));
                if friend.1 {
                    self.safe_again();
                    game::unhurt(me, true);
                    self.follow_in = Some((me, now + if trip.along { 15_000.0 } else { 8000.0 }));
                }
                self.trip = Some(trip);
            }
            travel::Step::There(said) => self.say(said),
            travel::Step::Failed(said) => {
                travel::let_go(false);
                self.say(said);
            }
        }
    }

    fn their_car(&self) -> Option<Entity> {
        self.their_seat.map(|s| s.0).or(self.friend_car.entity()).filter(|c| game::alive(*c))
    }

    fn safe_again(&mut self) {
        if let Some((me, _)) = self.follow_in.take().filter(|f| game::can_undo(f.0)) {
            game::unhurt(me, false);
        }
    }

    fn follow_in(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>) {
        let Some((who, until)) = self.follow_in else { return };
        let on_foot = self.track.latest().is_some_and(|f| f.ride.is_none() && f.flags & state::IN_VEHICLE == 0);
        if now > until || who != me || mine.is_some() || !self.friend_here() || self.race.placing() || on_foot {
            return self.safe_again();
        }
        // Not into one that still stands where they were before.
        let there = |c: &Entity| self.track.latest().is_some_and(|f| distance(game::position(*c), f.pos) < WITH_THEM);
        if self.boarding.is_none()
            && let Some(car) = self.their_car().filter(|c| !aboard::airborne(*c) && there(c))
        {
            if seats::pick(self.their_seat.filter(|t| t.0 == car).map(|t| t.1), |s| game::seat_free(car, s)).is_some() {
                self.get_in(Some(me));
            } else {
                self.safe_again();
            }
        }
    }

    fn quick_way(&mut self, me: Entity) {
        let Some(friend) = self.track.latest().cloned().filter(|_| self.friend_here()) else {
            return self.say("F3 goes to your friend: nobody is here yet");
        };
        let (now, far) = (self.now(), distance(friend.pos, game::position(me)));
        if game::ride(me).is_none()
            && let Some(car) = self.their_car().filter(|c| distance(game::position(*c), game::position(me)) < 30.0)
            && friend.flags & state::IN_VEHICLE != 0
            && seats::pick(self.their_seat.filter(|t| t.0 == car).map(|t| t.1), |s| game::seat_free(car, s)).is_some()
        {
            return self.get_in(Some(me));
        }
        if far < 5.0 {
            return self.say(&format!("{} is right here", friend.name));
        }
        if game::in_vehicle(me) || now - self.go_asked < 4000.0 {
            self.go_asked = f64::MIN;
            return self.go_to_friend(Some(me));
        }
        self.go_asked = now;
        self.say_for(4000.0, &format!("Press F3 again to go to {} ({far:.0} m away)", friend.name));
    }

    fn mark(&mut self, me: Entity) {
        if !self.friend_here() {
            return self.say("F2 marks a spot for your friend: nobody is here yet");
        }
        let Some((eye, to)) = moves::view() else { return };
        let far = distance(eye, to).max(0.1);
        let way = std::array::from_fn(|i| (to[i] - eye[i]) / far);
        let at = crate::mark::spot(eye, way, game::position(me)[2] - 1.0);
        let now = self.now();
        if self.marks.set(now, at) {
            (self.log)(&format!("mark: {at:.1?}"));
        }
        for id in self.mate_ids() {
            self.with(id, |a| { a.marks.set(now, at); });
        }
    }

    fn get_in(&mut self, me: Option<Entity>) {
        if self.race.placing() {
            return self.say("Not now: the race is about to start");
        }
        let (Some(me), Some(car)) = (me, self.their_car()) else {
            return self.say("No car to get into");
        };
        if game::ride(me).is_some() {
            return self.say("Get out of your car first");
        }
        if game::board_off() {
            return self.say(game::BOARD_OFF);
        }
        self.boarding = Some(Boarding { car, until: self.now() + 8000.0, next: 0.0, more: 3, asked: None, lets_go: 0.0 });
        self.trip_to = self.whose;
        self.say("Getting in...");
    }

    fn asks_in(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, going: Option<(Entity, i32)>) {
        let Some(asked) = self.wish.since() else { return };
        let theirs = self.their_seat.filter(|t| t.1 == DRIVER && game::alive(t.0)).map(|t| t.0);
        let elsewhere = going.is_some_and(|g| Some(g.0) != theirs);
        if self.boarding.is_some() || elsewhere && !self.wish.down() {
            self.undecided = false;
            return self.wish.done();
        }
        let Some(car) = theirs.filter(|_| mine.is_none()) else { return };
        if self.nearest_wheel.is_some_and(|n| n != car) {
            return;
        }
        if self.stows(me) {
            return self.wish.done();
        }
        let here = game::position(me);
        let off = distance(game::position(car), here);
        if off >= GETS_IN {
            return;
        }
        // Something else is close by: a tap is the game's business, as without us, and holding the button means the friend's.
        let own = self.own_near(here, car);
        if (elsewhere || own.is_some() || !self.is_nearest(now, here, car, off)) && !self.wish.held(now) {
            if !self.wish.down() {
                self.wish.done();
                if std::mem::take(&mut self.undecided) && going.is_none() {
                    self.into_own(me, own);
                }
            }
            return;
        }
        self.undecided = false;
        self.wish.done();
        let wait = if elsewhere { 150.0 } else if now - self.barred_at < 200.0 { 100.0 } else { (asked + 300.0 - now).max(0.0) };
        if elsewhere {
            game::finish(me);
        }
        self.boarding = Some(Boarding { car, until: now + 6000.0, next: now + wait, more: 3, asked: Some(asked), lets_go: if elsewhere { now + 1000.0 } else { 0.0 } });
        self.trip_to = self.whose;
        (self.log)(&format!("seats: asked in {:.0} ms ago, {off:.1} m off, seated in {wait:.0} ms", now - asked));
    }

    /// The vehicle the player drove last that stands close by with nobody at its wheel.
    fn own_near(&self, here: [f32; 3], theirs: Entity) -> Option<Entity> {
        let off = |e: &Entity| distance(game::position(*e), here);
        self.used.iter().copied().filter(|e| *e != theirs && game::alive(*e) && !game::dead(*e) && off(e) < OWN_NEAR && game::in_seat(*e, DRIVER).is_none())
            .min_by(|a, b| off(a).total_cmp(&off(b)))
    }

    fn into_own(&mut self, me: Entity, own: Option<Entity>) {
        let Some(own) = own.filter(|e| game::seat_free(*e, DRIVER)) else { return };
        (self.log)("seats: a tap, so the player's own vehicle and not the friend's");
        game::board(me, own, DRIVER);
        self.say("Your own car. Hold the button to ride with your friend");
    }

    fn stars(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>) {
        if now - self.stars.1 < 250.0 {
            return;
        }
        self.stars = (game::wanted(me), now);
        self.heat.run(now, self.stars.0);
        let dead = game::dead(me);
        self.who_killed_me(now, dead);
        self.stars_with(now, me, mine, dead);
        for id in self.mate_ids() {
            self.with(id, |a| a.stars_with(now, me, mine, dead));
        }
    }

    fn who_killed_me(&mut self, now: f64, dead: bool) {
        if !dead || std::mem::replace(&mut self.was_dead, dead) {
            self.was_dead = dead;
            return;
        }
        let named = |a: &App| a.vitals.killed_me(now).zip(a.track.latest().map(|f| f.name.clone()).filter(|n| !n.is_empty()));
        let mut by: Vec<(f64, String)> = named(self).into_iter().collect();
        for id in self.mate_ids() {
            by.extend(self.with(id, |a| named(a)));
        }
        if let Some((_, name)) = by.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)) {
            self.chat.say(&format!("{name} killed you"), now);
        }
    }

    fn stars_with(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, dead: bool) {
        if dead {
            self.shared.died();
            self.wanted.died();
        }
        let Some(theirs) = self.track.latest().filter(|_| self.stage > 0 && now - self.heard_at < 2000.0).map(|f| f.wanted) else { return };
        if theirs != self.their_stars {
            let name = self.track.latest().map(|f| f.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Your friend".into());
            if self.set.tell_wanted { self.say(&match theirs { 0 => format!("{name} lost the police"), n => format!("{name} is wanted: {n} star{}", if n == 1 { "" } else { "s" }) }) }
            self.their_stars = theirs;
        }
        if !self.shares_streets() {
            return;
        }
        if theirs > 0 && self.set.no_police && !std::mem::replace(&mut self.said_police, true) {
            self.chat.say("Your stars aren't shared: No police or attackers is on in your F6 menu", now);
        }
        if !self.set.no_police && self.set.share_stars && self.track.latest().is_some_and(|f| f.flags & state::OWN_STARS == 0) {
            let both = !dead && self.track.latest().is_some_and(|f| f.flags & state::DEAD == 0);
            if both && self.stars.0 == 0 && theirs == 0 && std::mem::take(&mut self.chased) {
                self.heat.clear(now);
                self.say(if self.seats.len() > 2 { "You all lost the police" } else { "You both lost the police" });
            }
            self.chased |= self.stars.0 > 0 && theirs > 0;
            if let Some(o) = both.then(|| self.shared.step(now, self.hosting, self.stars.0, theirs, game::most_wanted())).flatten() {
                (self.log)(&format!("shared stars: {o:?}, mine {}, theirs {theirs}", self.stars.0));
                match o {
                    Stars::Raise(n) => game::raise_wanted(me, n),
                    Stars::Lower(n) => {
                        game::clear_wanted(me);
                        if n > 0 {
                            game::raise_wanted(me, n);
                        }
                    }
                }
            }
            return;
        }
        (self.shared, self.chased) = (Default::default(), false);
        if dead {
            return;
        }
        let theirs = police::within(theirs, self.stars.0, game::most_wanted());
        let near = self.track.latest().is_some_and(|f| distance(f.pos, game::position(me)) < police::TOGETHER_M);
        if let Some(n) = self.wanted.together(now, self.stars.0, theirs, near).filter(|_| !self.set.no_police) {
            (self.log)(&format!("crime together: friend at {n} stars, from {}", self.stars.0));
            game::raise_wanted(me, n);
            if self.set.tell_wanted { self.say("Wanted together: the police want you both") }
        }
        let same_car = mine.is_some_and(|m| self.their_seat.is_some_and(|s| s.0 == m.0));
        if let Some(n) = self.wanted.accomplice(now, self.stars.0, theirs, same_car && !self.set.no_police) {
            (self.log)(&format!("accomplice: in the car with a friend at {n} stars, from {}", self.stars.0));
            game::raise_wanted(me, n);
            self.say("You're their accomplice now: the police want you too");
        }
    }

    /// Who of this game's own story fights a player here, while somebody else's street is shown: only this game has
    /// them, so the friend saw this player fight nobody. They go the way of this player's police.
    fn own_fighters(&mut self, now: f64, me: Entity, connected: bool) {
        const AROUND: f32 = 80.0;
        const STAY_MS: f64 = 60_000.0;
        if self.hosting || !connected || !self.set.share_people || self.stage < PEOPLE {
            return self.cops.0.also.clear();
        }
        if now - self.fighters_at < 500.0 {
            return;
        }
        self.fighters_at = now;
        let here = game::position(me);
        self.cops.0.also.retain(|e, since| now - *since < STAY_MS && game::alive(*e));
        let not: Vec<Entity> = self.figures().into_iter().chain(self.walkers.made()).chain(self.cop_walkers.made()).chain(self.bin.people()).collect();
        for e in cars::places::people_near(here, AROUND) {
            if e != me && !not.contains(&e) && !game::dead(e) && game::fights(e, me) && game::in_story(e) && !game::is_player(e) && self.cops.0.also.len() < 40 {
                if self.cops.0.also.insert(e, now).is_none() {
                    crate::arms::told("a fight of this game's own story", "the friend is told of them");
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn police_copies(&mut self, now: f64, me: Entity, pos: [f32; 3], mine: Option<(Entity, i32)>, connected: bool, most: u32, ahead: [f32; 3]) {
        let on = !self.set.no_police && self.set.share_people;
        let sharing = on && connected && self.stars.0 > 0;
        self.own_fighters(now, me, connected);
        let fights = !self.cops.0.also.is_empty();
        self.cops.0.only_also = !sharing;
        self.crowd.skip_police = self.hosting && sharing;
        self.sender.skip_police = sharing;
        let near = self.sides.for_police();
        if (sharing || fights) && !near.is_empty() && self.link.is_some() && (self.set.extras || self.set.people_acts) {
            for (id, t) in self.cops.0.armed(now, me, &near) {
                self.tell(id, t.encode());
            }
        }
        if (sharing || fights) && now - self.cops_at >= 150.0 && !near.is_empty() && self.link.is_some() {
            self.cops_at = now;
            let not: Vec<Entity> = self.figures().into_iter().chain(self.walkers.made()).chain(self.cop_walkers.made()).chain(self.bin.people()).collect();
            for (id, crowd) in self.cops.0.look(now, me, &near, &not, self.set.extras || self.set.people_acts) {
                crowd.parts().into_iter().filter(|c| !c.people.is_empty()).for_each(|c| self.tell(id, Police::OnFoot(c).encode()));
            }
            if let Some(k) = self.cops.0.looks(now, looks::POLICE) {
                self.tell_all(k.encode());
            }
        }
        if sharing && self.cops_at == now && !near.is_empty() && self.link.is_some() {
            let copies = self.fleet.here().into_iter().chain(self.cop_fleet.here()).map(|c| c.1);
            let theirs = self.cars_in_use();
            let not: Vec<Entity> = mine.map(|m| m.0).into_iter().chain(copies).chain(self.bin.vehicles()).chain(theirs).collect();
            let people: Vec<Entity> = self.figures().into_iter().chain([me]).collect();
            for (id, told) in self.cops.1.look(now, pos, &near, &not, &people) {
                for t in told {
                    let (cars, craft) = cars::air::apart(t);
                    if !cars.cars.is_empty() {
                        self.tell(id, Police::Cars(cars).encode());
                    }
                    if let Some(t) = craft {
                        crate::arms::told("police aircraft told", &format!("{} of them", t.cars.len()));
                        self.tell(id, Police::Aircraft(t).encode());
                    }
                }
            }
            if let Some(p) = self.cops.1.presets(now, looks::POLICE) {
                self.tell_all(p);
            }
        }
        let wait = self.body.busy();
        self.cop_fleet.gone.clear();
        self.cop_fleet.trade(now, &mut self.fleet);
        self.fleet.trade(now, &mut self.cop_fleet);
        let none = std::collections::HashSet::new();
        spent::on(Part::Cars);
        let held: Vec<u16> = self.all_numbers().into_iter().filter(|n| cars::sides::of_police(*n)).collect();
        self.cop_fleet.run(now, me, ahead, mine.map(|m| m.0), &held, wait, most, &none, &mut self.bin, None);
        spent::on(Part::People);
        let not: Vec<Entity> = self.cop_fleet.drivers().into_iter().chain(self.fleet.drivers()).chain(self.riders.made()).chain(self.figures()).collect();
        let figures = self.cars_of.figures.clone();
        self.cop_walkers.run(now, me, ahead, &|id| figures.get(&id).copied(), &not, wait, &mut self.bin);
        self.leave_behind(now, me, mine);
    }

    fn police(&mut self, now: f64, me: Entity) {
        let want = self.set.no_police && (self.link.is_some() || self.test);
        if want && now - self.police_off.1 > 500.0 || want != self.police_off.0 {
            self.police_off = (want, now);
            game::no_police(me, want);
            if want {
                self.census(now, me);
                self.calm(me);
            } else {
                for (group, was) in std::mem::take(&mut self.calmed) {
                    game::peace(me, group, was, false);
                }
                for (e, model, group) in std::mem::take(&mut self.guards) {
                    if game::alive(e) && game::model(e) == model {
                        game::stand_down(e, group, false);
                    }
                }
            }
        }
    }

    fn script_list(&mut self, now: f64) {
        if now - self.scripts.0 < 5000.0 {
            return;
        }
        let first = self.scripts.0 == 0.0;
        self.scripts.0 = now;
        if !self.starts_set {
            self.starts_set = true;
            self.free_roam();
        }
        let seen = self.starts.seen();
        if !seen.is_empty() {
            let text: Vec<String> = seen.iter().map(|(h, no)| format!("{h:08X}{}", if *no { " refused" } else { "" })).collect();
            (self.log)(&format!("script starts: {}", text.join(", ")));
        }
        let all: std::collections::BTreeMap<u32, (u32, String)> = crate::world::threads().into_iter().map(|t| (t.hash, (t.id, t.text))).collect();
        let fmt = |(h, (id, text)): (&u32, &(u32, String))| if text.is_empty() { format!("{h:08X} #{id}") } else { format!("{h:08X} #{id} \"{text}\"") };
        let started: Vec<String> = all.iter().filter(|(h, _)| !self.scripts.1.contains_key(h)).map(fmt).collect();
        let ended: Vec<String> = self.scripts.1.iter().filter(|(h, _)| !all.contains_key(h)).map(fmt).collect();
        if !started.is_empty() || !ended.is_empty() {
            let what = if first { "running" } else { "started" };
            (self.log)(&format!("scripts ({} now): {what} {}; ended {}", all.len(), started.join(", "), ended.join(", ")));
        }
        self.scripts.1 = all;
    }

    fn free_roam(&mut self) {
        let block: &[u32] = if self.set.free_roam { &crate::starts::MISSIONS } else { &[] };
        let took = self.starts.set(block);
        (self.log)(&format!("free roam: {} (start filter {})", self.set.free_roam, if took { "in" } else { "out" }));
        if self.set.free_roam && !took {
            self.say("Free roam doesn't work on this game version");
        }
    }

    fn census(&mut self, now: f64, me: Entity) {
        if now < self.census_at {
            return;
        }
        self.census_at = now + 20_000.0;
        let here = game::position(me);
        let mut all: std::collections::BTreeMap<(u64, u64), [u32; 3]> = Default::default();
        for e in game::peds().into_iter().filter(|e| *e != me && Some(*e) != self.body.entity && distance(game::position(*e), here) < 70.0) {
            let n = all.entry((game::group(e), game::model(e))).or_default();
            let yes = [true, moves::held(e) != 0, game::in_story(e)];
            (0..3).for_each(|i| n[i] += u32::from(yes[i]));
        }
        let mut list: Vec<_> = all.into_iter().collect();
        list.sort_by_key(|l| std::cmp::Reverse((l.1[1], l.1[0])));
        let text: Vec<String> = list.iter().take(14).map(|((g, m), n)| format!("{g:08X}/{m:X} {} armed {} story {}", n[0], n[1], n[2])).collect();
        (self.log)(&format!("people near, group/model: {}", text.join(", ")));
    }

    fn calm(&mut self, me: Entity) {
        let (here, friend) = (game::position(me), self.body.entity.filter(|e| game::alive(*e)));
        let mut posts: std::collections::HashMap<u64, u32> = Default::default();
        self.guards.retain(|g| game::alive(g.0) && game::model(g.0) == g.1);
        let before = self.guards.len();
        for e in game::peds() {
            if e == me || Some(e) == friend || self.guards.iter().any(|g| g.0 == e) || distance(game::position(e), here) > 70.0 {
                continue;
            }
            let armed = !game::in_vehicle(e) && moves::held(e) != 0;
            if armed {
                *posts.entry(game::group(e)).or_insert(0) += 1;
            }
            let many = armed && posts[&game::group(e)] >= 4;
            let Some((group, was)) = game::attacker(e, me, friend).or_else(|| many.then(|| (game::group(e), 3))) else { continue };
            if group != game::group(me) && !self.calmed.iter().any(|c| c.0 == group) && self.calmed.len() < 32 {
                (self.log)(&format!("calmed group {group:08X}, was {was}, model {:X}", game::model(e)));
                self.calmed.push((group, was));
                game::peace(me, group, 1, true);
            }
            // Peace alone left some shooting. So a guard goes in with the street's people and minds
            // nothing any more, as in FasterMP; nobody is taken away. The story's own are left to it.
            if armed && group == game::group(e) && !game::in_story(e) && self.guards.len() < MOST_GUARDS && self.guards.len() < before + 8
                && game::stand_down(e, group, true)
            {
                (self.log)(&format!("guard put in with the street's people: group {group:08X}, model {:X}", game::model(e)));
                self.guards.push((e, game::model(e), group));
            }
        }
    }

    fn their_ride(&self, now: f64) -> Option<&Ride> {
        self.track.latest().filter(|_| self.stage >= CARS && now - self.heard_at < 1000.0)?.ride.as_ref()
    }

    fn one_car(&self, r: &Ride, car: Entity, known: bool) -> bool {
        let held = self.friend_car.entity().filter(|e| game::alive(*e));
        if r.yours && held == Some(car) && self.my_car_of(r) == Some(car) && distance(game::position(car), r.pos) < 40.0 {
            return true;
        }
        seats::same(&Pair {
            same_model: game::model(car) == r.model,
            apart: distance(game::position(car), r.pos),
            named: [self.meant(r) == Meant::Mine && self.my_car_of(r) == Some(car), !r.yours && held == Some(car) || self.meant(r) == Meant::Another(car)],
            ids: [r.id, if self.my_numbered(r.id) == Some(car) { r.id } else if self.hosting { self.own_number(car) } else { self.copy_number(car) }],
            elsewhere: r.yours || held.is_some_and(|e| e != car && game::model(e) == r.model && distance(game::position(e), r.pos) < 6.0),
            known,
        })
    }

    fn guard_seats(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, knows: bool) -> Option<(Entity, i32)> {
        let mut going = if mine.is_none() { game::entering(me) } else { None };
        self.climbs = going.map(|g| self.climbs.filter(|c| c.0 == g).unwrap_or((g, now, f64::MIN)));
        let Some(r) = self.their_ride(now).cloned() else {
            self.their_seat = self.they_climb_into(now);
            self.contest.step(now, None, true);
            let (since, heard) = (self.climbs.map_or(now, |c| c.1), self.they_climb.as_ref().map_or(now, |w| w.1));
            if let Some(g) = going.filter(|g| self.their_seat == Some(*g) && !seats::goes_on(self.leads(), since, heard)) {
                self.turn_away(now, me, g);
            } else if going.is_none() {
                self.asks_in(now, me, mine, going);
            }
            return going;
        };
        let seat = i32::from(r.seat);
        let known = mine.is_some_and(|m| self.contest.is(m));
        let held = match self.meant(&r) {
            Meant::Mine => self.my_car_of(&r),
            Meant::Another(e) => Some(e),
            _ => self.friend_car.entity(),
        };
        let cars = [mine.map(|m| m.0), going.map(|g| g.0), held];
        let near = |c: Entity| Some(c) == held && game::model(c) == r.model && distance(game::position(c), r.pos) < 40.0;
        let car = cars.into_iter().flatten().find(|c| game::alive(*c) && (self.one_car(&r, *c, known && mine.is_some_and(|m| m.0 == *c)) || mine.is_none() && near(*c)));
        self.their_seat = car.map(|c| (c, seat));
        self.asks_in(now, me, mine, going);
        if mine.is_none() && going.is_none() && self.their_seat.is_some() && self.body.entity.is_some_and(|b| game::pulls_out(me, b)) {
            going = self.their_seat;
        }
        if seats::way(going, self.their_seat, self.boarding.is_some()) == Way::Redirect
            && let Some(g) = going
        {
            self.turn_away(now, me, g);
        }
        let both = mine.filter(|m| self.their_seat == Some(*m) && now - self.heard_at < 200.0);
        let keep = both.is_none_or(|m| seats::keeps(self.leads(), self.named(m.0, self.whose.or(self.partner).unwrap_or(HOST_ID), knows).0, r.yours));
        if self.contest.step(now, both, keep)
            && let Some((car, _)) = both
            && game::steady(me)
        {
            let mut ours = false;
            for fleet in [&mut self.fleet, &mut self.cop_fleet] {
                ours |= fleet.has(car) && fleet.take(fleet.id_of(car), &mut self.bin).is_some();
            }
            if !self.others_cars().iter().any(|c| c.1.knows(car)) {
                self.friend_car.adopt(car, r.model, ours);
            }
            let free = seats::pick(Some(seat), |s| game::seat_free(car, s));
            (self.log)(&format!("seats: both in seat {seat}, moving to {free:?}"));
            match free {
                Some(s) => game::board(me, car, s),
                None => {
                    if !aboard::airborne(car) {
                        game::get_out(me, car);
                    }
                    self.contest.wait(now + 4000.0);
                }
            }
        }
        going
    }

    fn turn_away(&mut self, now: f64, me: Entity, (car, seat): (Entity, i32)) {
        if now < self.stop_at {
            return;
        }
        self.stop_at = now + 200.0;
        let late = self.climbs.is_some_and(|c| now - c.1 > STOPS_MS);
        (self.log)(&format!("seats: on the way to seat {seat}, the friend has {:?}: {}", self.their_seat.map(|t| t.1), if late { "let in first" } else { "stopped" }));
        if !late {
            game::finish(me);
        }
        if !late && self.boarding.is_none() && !self.wish.held(now)
            && let Some(own) = self.own_near(game::position(me), car)
        {
            // A tap means their own. While the button is still down it may become a hold, see `asks_in`.
            self.undecided = self.wish.down() && self.wish.since().is_some();
            if !self.undecided {
                self.into_own(me, Some(own));
            }
            return;
        }
        let (until, more, asked) = self.boarding.take().filter(|b| b.car == car).map_or((now + 6000.0, 3, None), |b| (b.until, b.more, b.asked));
        self.boarding = Some(Boarding { car, until, next: now + 150.0, more, asked, lets_go: 0.0 });
        self.trip_to = self.whose;
    }

    fn they_climb_into(&self, now: f64) -> Option<(Entity, i32)> {
        let (r, ..) = self.they_climb.as_ref().filter(|w| self.stage >= CARS && now - w.2 < CLIMB_MS)?;
        let known = match r.id {
            _ if self.meant(r) == Meant::Mine => self.my_car_of(r),
            _ if let Meant::Another(e) = self.meant(r) => Some(e),
            0 => None,
            id if self.hosting || self.my_numbered(id).is_some() => self.my_numbered(id),
            id => self.fleet.here().into_iter().chain(self.cop_fleet.here()).find(|t| t.0 == id).map(|t| t.1),
        };
        let fits = |e: &Entity| game::alive(*e) && game::model(*e) == r.model;
        known.filter(fits).or_else(|| game::vehicles().into_iter().find(|e| fits(e) && distance(game::position(*e), r.pos) < 2.5)).map(|e| (e, r.seat.into()))
    }

    fn hear_button(&mut self, now: f64, mine: Option<(Entity, i32)>) {
        let there = self.friend_here() && (self.they_climb.as_ref().is_some_and(|w| now - w.2 < CLIMB_MS) || self.track.latest().is_some_and(|f| f.ride.is_some()));
        if !there && !self.mates_ride(now) {
            self.wish = Default::default();
            return;
        }
        let button = (!self.barred && !travel::holds()).then(game::enter_button);
        self.wish.look(now, button, mine.is_none() && !self.menu.open && !self.chat.typing());
    }

    fn stows(&self, me: Entity) -> bool {
        let car = self.their_seat.map(|t| t.0).filter(|c| self.my.things.holds() && game::alive(*c));
        let yes = car.is_some_and(|c| crate::things::at_trunk(game::position(me), game::position(c), game::heading(c)));
        if yes {
            crate::arms::told("the enter key at a friend's trunk", "something is in the hand, so no seat");
        }
        yes
    }

    fn way_in(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, going: Option<(Entity, i32)>, connected: bool, knows: bool) {
        self.tell_way_in(now, going, connected, knows);
        let at_wheel = self.wheels_by_distance(game::position(me));
        self.bar_way(now, me, mine, going, at_wheel.first().copied());
    }

    fn tell_way_in(&mut self, now: f64, going: Option<(Entity, i32)>, connected: bool, knows: bool) {
        if let Some(g) = going {
            self.kept_out = Some((g, now + 400.0));
        }
        if let Some((car, seat)) = self.climbs.as_mut().filter(|c| connected && now - c.2 >= 80.0).map(|c| { c.2 = now; c.0 }) {
            let (yours, id) = self.named(car, self.whose.or(self.partner).unwrap_or(HOST_ID), knows);
            let r = Ride { model: game::model(car), pos: game::position(car), seat: aboard::told(car, seat) as i8, yours, id, ..Ride::default() };
            if let Some(link) = line(&self.link, self.whose, connected) {
                link.send(seats::say_way_in(&r));
            }
        }
    }

    fn bar_way(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, going: Option<(Entity, i32)>, car: Option<Entity>) {
        let barred = std::mem::take(&mut self.barred);
        if mine.is_some() || going.is_some() {
            return;
        }
        let Some(car) = car else { return };
        let here = game::position(me);
        let far = distance(game::position(car), here);
        if far >= GETS_IN {
            return;
        }
        if self.is_nearest(now, here, car, far) && !barred && self.own_near(here, car).is_none() && !crate::things::at_trunk(here, game::position(car), game::heading(car)) {
            if self.my.things.holds() {
                crate::arms::told("the enter key is off with something in the hand", &format!("{far:.1} m from the friend's car"));
            }
            travel::bar_cars();
            (self.barred, self.barred_at) = (true, now);
        }
    }

    /// Whether no other vehicle is closer than the friend's, looked at ten times a second.
    fn is_nearest(&mut self, now: f64, here: [f32; 3], car: Entity, far: f32) -> bool {
        if now - self.nearest.1 > 100.0 {
            let away = self.own_cars.away();
            self.nearest = (!game::vehicles().into_iter().any(|e| e != car && !away.contains(&e) && distance(game::position(e), here) < far), now);
        }
        self.nearest.0
    }

    fn keep_seat(&mut self, seat: Option<(Entity, i32)>, mine: Option<(Entity, i32)>) {
        let want = seat.filter(|s| s.1 == DRIVER && mine != Some(*s)).zip(self.body.entity).map(|(s, e)| (s.0, e)).filter(|(car, e)| game::alive(*car) && game::alive(*e));
        if want == self.theirs_only {
            return;
        }
        if let Some((car, _)) = self.theirs_only.take().filter(|t| game::alive(t.0)) {
            game::only_driver(car, None);
        }
        if let Some((car, e)) = want {
            game::only_driver(car, Some(e));
        }
        self.theirs_only = want;
    }

    fn carried_by(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>) {
        let seats: Vec<(Id, (Entity, i32))> = self.seats_by_id();
        let boats: Vec<Entity> = seats.iter().map(|s| s.1).filter(|t| mine.is_none() && t.1 == DRIVER && game::alive(t.0) && game::floats(t.0)).map(|t| t.0).collect();
        self.deck.look(now, me, &boats);
        let pilot = mine.and_then(|m| seats.iter().find(|s| s.1 == (m.0, DRIVER)).copied());
        if let Some((id, _)) = pilot {
            self.pilot = Some(id);
        }
        self.carried.look(me, mine, pilot.map(|p| p.1).or_else(|| mine.and_then(|m| seats.iter().map(|s| s.1).find(|s| s.0 == m.0))));
        let flown = pilot.is_some() || mine.is_some_and(|m| self.somebody_brings(now, m.0));
        if self.carried.takes_over(now, me, mine, flown)
            && let Some((car, _)) = mine
        {
            (self.log)("seats: nobody flies it any more, the player gets the wheel");
            game::board(me, car, DRIVER);
            self.say("Your friend is gone: you fly now");
        }
    }

    fn board(&mut self, now: f64, me: Entity, pos: [f32; 3], mine: Option<(Entity, i32)>) {
        if self.race.placing() {
            self.boarding = None;
        }
        let Some(b) = &mut self.boarding else { return };
        let car = b.car;
        if mine.is_some_and(|m| m.0 == car) {
            if let Some(b) = self.boarding.take().filter(|b| b.asked.is_some()) {
                (self.log)(&format!("seats: in, {:.0} ms after the button", now - b.asked.unwrap_or(now)));
            }
            return self.say("You got in");
        }
        if b.lets_go > 0.0 && mine.is_some() {
            // The other one was quicker: they sit in it.
            self.boarding = None;
            return;
        }
        if game::board_off() {
            self.boarding = None;
            return self.say(game::BOARD_OFF);
        }
        if let Some((into, _)) = game::entering(me) {
            b.next = b.next.max(now + 200.0);
            if into != car && now > b.lets_go || now > b.until {
                self.boarding = None;
            }
            return;
        }
        if now > b.until || !game::alive(car) {
            self.boarding = None;
            return self.say("Couldn't get in: stand next to the car and try again");
        }
        if now < b.next || !game::steady(me) {
            return;
        }
        if travel::holds() {
            travel::let_go(true);
            b.next = now + 200.0;
            return;
        }
        b.next = now + 800.0;
        let at = game::position(car);
        let vel = self.track.latest().filter(|f| f.flags & state::IN_VEHICLE != 0).map_or([0.0; 3], |f| f.vel);
        let (to, reach, wait) = meeting(at, vel, distance(at, pos));
        if distance(at, pos) > 8.0 && aboard::airborne(car) {
            self.boarding = None;
            return self.say("Your friend is in the air: get in once they are down");
        }
        if distance(at, pos) > reach {
            b.next = now + wait;
            (self.log)(&format!("getting in: {:.0} m off, car at {:.0} m/s", distance(at, pos), vel[0].hypot(vel[1])));
            game::load_ground(to);
            game::place(me, to);
            return;
        }
        let theirs = self.their_seat.filter(|t| t.0 == car).map(|t| t.1);
        match seats::pick(theirs, |s| game::seat_free(car, s)) {
            Some(seat) => game::board(me, car, seat),
            None => {
                self.boarding = None;
                self.say("No free seat");
            }
        }
    }

    fn hold_up(&mut self, me: Entity, pos: [f32; 3]) {
        let Some((until, at)) = self.hold else { return };
        if self.now() > until || self.boarding.is_some() || game::in_vehicle(me) || self.race.placing() {
            self.hold = None;
            return;
        }
        game::load_ground(at);
        if pos[2] < at[2] - 2.5 && game::steady(me) {
            game::place(me, at);
        }
    }

    fn read_me(&mut self, me: Entity, pos: [f32; 3], mine: Option<(Entity, i32)>) -> State {
        let now = self.now();
        if let Some((then, was)) = self.last {
            let dt = ((now - then) / 1000.0).max(0.001) as f32;
            let jumped = distance(pos, was) > 20.0;
            self.vel = std::array::from_fn(|i| if jumped { 0.0 } else { self.vel[i] * 0.5 + (pos[i] - was[i]) / dt * 0.5 });
        }
        self.last = Some((now, pos));
        let flag = |on, bit| if on { bit } else { 0 };
        let aboard = self.aboard.look(now, pos, self.vel, mine.map(|m| m.0));
        State {
            time: now as u32,
            flags: flag(mine.is_some() || aboard, state::IN_VEHICLE)
                | flag(game::dead(me), state::DEAD)
                | flag(game::jumping(me), state::JUMPING)
                | if mine.is_none() && !aboard { game::gait(me) << state::GAIT_SHIFT } else { 0 }
                | flag(self.hosting, state::HOST)
                | flag(self.set.no_police || !self.set.share_stars, state::OWN_STARS),
            pos,
            vel: self.vel,
            heading: wrap(game::heading(me)),
            model: crate::menu::shown_model(self.set.look, game::model(me)),
            clock: game::clock(),
            health: game::health(me),
            summon: self.summon,
            wanted: self.stars.0,
            ride: mine.filter(|_| !aboard).map(|(car, seat)| Ride { model: game::model(car), pos: game::position(car), rot: game::rotation(car),
                vel: self.vel, seat: aboard::told(car, seat) as i8, yours: false, id: 0 }),
            name: self.set.name.clone(),
        }
    }

    fn another_friend(&mut self, now: f64, was: &str) {
        self.chat.say(&format!("{was} left"), now);
        (self.joined, self.story) = (None, Story::default());
        self.forget_friend();
        let old = std::mem::take(&mut self.body);
        self.give_up_body(old);
        self.tidy_theirs(now);
        self.settle_in();
    }

    /// Nobody is there any more whose character it is. It stayed hidden and frozen where it was, for good.
    fn away_with_the_body(&mut self, now: f64) {
        self.gone_since = None;
        let old = std::mem::take(&mut self.body);
        self.give_up_body(old);
        self.tidy_theirs(now);
    }

    fn give_up_body(&mut self, mut old: Body) {
        old.give_up().into_iter().for_each(|e| self.bin.add(e, false));
        self.keep_seat(None, None);
        self.body.exact = old.exact.take();
    }

    fn take_from_others(&mut self, now: f64, new: Id, seats: &[Seat]) -> bool {
        let Some((body, track, feed, name, at)) = seats.iter().find(|s| s.id == new).and_then(|s| self.others.hand_over(*s)) else { return false };
        let old = std::mem::replace(&mut self.body, body);
        old.entity.into_iter().for_each(|e| self.bin.add(e, false));
        self.body.exact = old.exact.or_else(crate::exact::Exact::open);
        (self.track, self.feed, self.joined, self.heard_at) = (track, feed, name, at);
        self.summoned = self.track.latest().map(|s| s.summon);
        (self.here_since, self.stage) = (Some(now - STAGES[0].0), self.stage.max(1));
        true
    }

    fn tidy_theirs(&mut self, now: f64) {
        self.pass_cars_on(now, None);
        if let Some(me) = game::player() {
            self.friend_car.tidy(now, me, game::ride(me), true, &mut self.bin);
        }
    }

    fn hear(&mut self, s: State) {
        let now = self.now();
        if self.whose.is_none() && !s.name.is_empty() && let Some(was) = self.maybe_another.take().filter(|was| *was != s.name) {
            self.another_friend(now, &was);
        }
        let previous = self.summoned.filter(|_| self.friend_here());
        if !self.track.add(s, now) { return }
        let s = self.track.latest().expect("just accepted");
        let called = previous.is_some_and(|n| n != s.summon);
        self.summoned = Some(s.summon);
        self.heard_at = now;
        if !self.hosting && s.flags & state::HOST != 0 {
            self.together = s.flags & state::SHARED != 0;
        }
        let s = s.clone();
        if self.whose.is_none() {
            self.follow_clock(now, &s);
        }
        match (called, self.set.allow_bring) {
            (true, true) => (self.called, self.called_by) = (true, self.whose.or(self.partner)),
            (true, false) => self.say("Your friend wanted to bring you over"),
            _ => {}
        }
    }

    fn partner(&self, status: &Status) -> Option<Id> {
        match (status.connected, self.hosting) {
            (false, _) => None,
            (true, true) => status.primary,
            (true, false) => (status.primary == Some(status.me) || status.pairs(HOST_ID)).then_some(HOST_ID),
        }
    }

    fn lobby(&mut self, now: f64, status: &Status) -> Option<Id> {
        let partner = self.partner(status);
        let test = self.test && self.link.is_none();
        let seats: Vec<Seat> = if test { [4, 5].map(|id| Seat { id, serial: 1 }).to_vec() } else { status.players.clone() };
        let theirs = |all: &[Seat]| all.iter().copied().find(|s| Some(s.id) == partner);
        if partner != self.partner && partner.is_some()
            && let Some(was) = self.partner
            && let Some(seat) = seats.iter().copied().find(|s| s.id == was && self.seats.contains(s) && status.pairs(was))
        {
            self.demote(seat);
        }
        if partner != self.partner || theirs(&seats) != theirs(&self.seats) {
            self.vitals.parted();
            self.damage.parted();
            self.signals.parted();
            self.story.anew();
            self.cant_told = Default::default();
            if !self.heard_lately() {
                self.heard_at = f64::MIN;
            }
            if partner.is_some() && partner == self.partner {
                (self.summoned, self.maybe_another) = (None, self.joined.clone());
                self.settle_in();
            }
        }
        // The same friend is often back in a few seconds, and then goes on as they were.
        match (partner, self.partner) {
            (None, Some(_)) => self.gone_since = Some(now),
            (None, None) if self.gone_since.is_some_and(|t| now - t > GONE_MS) => self.away_with_the_body(now),
            (None, None) => {}
            _ => self.gone_since = None,
        }
        if partner != self.partner {
            (self.log)(&format!("lobby: the friend is player {partner:?} now, was {:?}; me {}", self.partner, status.me));
            let next = partner.filter(|new| self.mates.contains_key(new));
            if let (Some(was), Some(new)) = (self.partner, next) {
                if !seats.iter().any(|s| s.id == was) && let Some(name) = self.joined.clone() {
                    self.chat.say(&format!("{name} left"), now);
                }
                self.forget_friend();
                let old = std::mem::take(&mut self.body);
                self.give_up_body(old);
                self.tidy_theirs(now);
                self.body.exact = None;
                self.promote(new);
            } else if let Some(new) = next {
                self.promote(new);
            } else if let (None, Some(new)) = (self.partner, partner)
                && self.take_from_others(now, new, &seats)
            {
            } else if let (Some(was), Some(new)) = (self.partner, partner) {
                if !seats.iter().any(|s| s.id == was) && let Some(name) = self.joined.clone() {
                    self.chat.say(&format!("{name} left"), now);
                }
                self.others.only(&seats, &mut self.bin);
                self.joined = self.others.name_of(new);
                self.forget_friend();
                let old = std::mem::take(&mut self.body);
                self.give_up_body(old);
                self.body.look = self.others.look_of(new);
                self.tidy_theirs(now);
                self.take_from_others(now, new, &seats);
            }
            (self.partner, self.maybe_another) = (partner, None);
            self.settle_in();
        }
        if seats != self.seats {
            let count = seats.len();
            let mine = seats.iter().find(|s| s.id == status.me).map_or(0, |s| s.serial);
            for s in seats.iter().filter(|s| s.id != status.me && !self.seats.iter().any(|o| o.id == s.id && o.serial == s.serial)) {
                (self.log)(&format!("lobby: player {} came (serial {}), {count} in the game", s.id, s.serial));
            }
            // How much each did to the other's people is told as a sum. Both begin it anew, or neither does: whichever of
            // the two had to join again got another serial, and that both know. If only one did, a scratch would kill.
            for (s, same) in new_lines(&mut self.met, &seats, status.me, mine) {
                self.crowd.new_player(s);
                self.cops.0.new_player(s);
                self.real_drivers.new_player(s);
                self.real_riders.new_player(s);
                self.riders.new_player(s, same);
                self.fleet.new_player(s, same);
                self.cop_fleet.new_player(s, same);
                self.walkers.new_player(s, same);
                self.cop_walkers.new_player(s, same);
            }
            for s in self.seats.iter().filter(|s| s.id != status.me && !seats.iter().any(|n| n.id == s.id && n.serial == s.serial)) {
                let name = if Some(s.id) == partner { self.joined.clone() } else { self.mate_name(s.id).or_else(|| self.others.name_of(s.id)) };
                (self.log)(&format!("lobby: player {} ({}) went, {count} in the game", s.id, name.as_deref().unwrap_or("no name yet")));
                if let Some(name) = name.filter(|_| Some(s.id) != partner && !test) {
                    self.chat.say(&format!("{name} left ({count} in the game)"), now);
                }
            }
            self.seats = seats.clone();
        }
        self.doors.lobby(now, status.me, &seats);
        let log = self.log.clone();
        self.me_id = status.me;
        (self.sender.me, self.crowd.me, self.cops.0.me, self.cops.1.me, self.tow.me) = (status.me, status.me, status.me, status.me, status.me);
        self.sync_mates(now, status, partner);
        let plain: Vec<Seat> = seats.iter().copied().filter(|s| !self.mates.contains_key(&s.id)).collect();
        self.others.sync(&plain, if test { HOST_ID } else { status.me }, partner, &mut self.bin, &*log);
        for name in self.others.news.drain(..) {
            self.chat.say(&format!("{name} joined ({} in the game)", seats.len().max(2)), now);
        }
        partner
    }

    fn from_other(&mut self, now: f64, from: Id, p: &[u8]) {
        if p.first() == Some(&chat::TAG) {
            self.chat.hear(p, now);
            return;
        }
        if self.voice.hear(now, from, p, &self.set.voice) || self.poses.hear(from, p) {
            return;
        }
        if self.race.hear(now, from, false, p) || self.doors.hear(now, from, p, self.set.share_doors) {
            return;
        }
        if from == HOST_ID && self.weather.hear(now, p) {
            return;
        }
        if self.mates.contains_key(&from) {
            return self.from_mate(now, from, p);
        }
        if let Some(s) = self.others.hear(from, p, now, self.set.extras)
            && from == HOST_ID
            && s.flags & state::HOST != 0
        {
            self.follow_clock(now, &s);
        }
    }

    fn from_friend(&mut self, now: f64, from: Id, p: &[u8]) {
        let connected = self.link.is_some() && !self.seats.is_empty();
        let street = self.shares_streets();
        if p.first() == Some(&crate::outfits::TAG) {
            if self.share_outfits && connected {
                self.outfits.receive(now, p);
            }
            return;
        }
        if let Some(new) = self.marks.hear(now, p) {
            if new {
                let who = self.joined.clone().unwrap_or_else(|| "Your friend".into());
                self.say(&format!("{who} marked a spot"));
            }
            return;
        }
        if self.story.hear(p) || self.race.hear(now, from, true, p) {
            return;
        }
        if p.first() == Some(&chat::TAG) {
            self.chat.hear(p, now);
            return;
        }
        if self.voice.hear(now, from, p, &self.set.voice) || self.poses.hear(from, p) || self.phone.hear(now, p) {
            return;
        }
        if let Some(r) = seats::hear_way_in(p) {
            let since = self.they_climb.take().filter(|w| now - w.2 < CLIMB_MS && (w.0.seat, w.0.model) == (r.seat, r.model)).map_or(now, |w| w.1);
            self.they_climb = Some((r, since, now));
            return;
        }
        let leads = self.cars_of.riders.first() == Some(&from);
        if self.cars_of.riders.contains(&from) && self.my.ambience.hear_radio(now, from, leads, p) {
            return;
        }
        if self.arms.hear(now, p) || self.ambience.hear(now, p) || self.signals.hear(now, p) || self.doors.hear(now, from, p, self.set.share_doors) || self.damage.hear(now, p) || self.vitals.hear(now, p) || from == HOST_ID && self.weather.hear(now, p) || self.map.hear(from, p, self.cars_of.along.contains(&from)) {
            return;
        }
        if let Some(m) = Moves::decode(p) {
            self.feed.add(emotes::heard(m, self.set.extras));
            return;
        }
        if p.first() == Some(&paint::TAG) {
            if self.set.share_paint && connected {
                self.paint.hear(now, p);
            }
            return;
        }
        if self.stage >= CARS && self.tow.hear_from(from, now, p) {
            return;
        }
        if p.first() == Some(&police::TAG) {
            if self.stage >= PEOPLE {
                match Police::decode(p) {
                    Some(Police::OnFoot(c)) => self.cop_walkers.hear_from(from, c, now, self.set.extras || self.set.people_acts),
                    Some(Police::Cars(t)) => self.cop_fleet.hear_from(from, cars::air::left_out(t), now),
                    Some(Police::Aircraft(t)) => {
                        if let Some(t) = cars::air::only(t) {
                            crate::arms::told("police aircraft heard", &format!("{} of them", t.cars.len()));
                            self.cop_fleet.also(from, t, now);
                        }
                    }
                    Some(Police::Hits(h)) if self.set.extras => {
                        crate::arms::told("hits on this game's police", &format!("{} of them", h.0.len()));
                        self.cops.0.hit(from, &h, now);
                    }
                    Some(Police::Used(t)) if self.set.share_traffic => {
                        crate::arms::told("used vehicles heard", &format!("{} of them", t.cars.len()));
                        self.fleet.also(from, t, now);
                    }
                    _ => {}
                }
            }
            return;
        }
        if p.first() == Some(&looks::TAG) {
            match looks::Keys::decode(p) {
                Some(k) if k.whose == looks::PLAYER => looks::friend_is(from, &k),
                Some(k) if k.whose == looks::POLICE => self.cop_walkers.hear_looks(&k, now),
                Some(k) if k.whose == looks::STREET && !self.hosting && street => self.walkers.hear_looks(&k, now),
                _ => {}
            }
            return;
        }
        if p.first() == Some(&presets::TAG) {
            match presets::unpack(p) {
                Some(k) if k.whose == looks::PLAYER => self.friend_car.presets.hear(&k, now),
                Some(k) if k.whose == looks::POLICE => self.cop_fleet.presets.hear(&k, now),
                Some(k) => self.fleet.presets.hear(&k, now),
                None => {}
            }
            return;
        }
        if p.first() == Some(&people::TAG) {
            if p.get(1) == Some(&crate::things::KIND) {
                if self.set.share_things {
                    self.things.hear(p, now);
                }
            } else if p.get(1) == Some(&crate::carry::KIND) {
                if self.set.share_load {
                    self.load.hear(p, now);
                }
            } else if p.get(1) == Some(&swing::KIND) {
                self.swings.hear(p, now);
            } else if p.get(1) == Some(&crate::drivers::KIND) {
                match crate::drivers::Told::decode(p).filter(|_| self.set.extras && self.stage >= TRAFFIC) {
                    Some(crate::drivers::Told::Harm(h)) => self.real_drivers.hit(from, &h, now),
                    Some(crate::drivers::Told::Dead(all)) => {
                        self.fleet.hear_dead(from, &all, now);
                        self.cop_fleet.hear_dead(from, &all, now);
                    }
                    None => {}
                }
            } else if p.get(1) == Some(&cars::riders::KIND) {
                match cars::riders::Told::decode(p).filter(|_| self.set.extras && self.set.riders && self.stage >= PEOPLE) {
                    Some(cars::riders::Told::Sit { time, all }) => self.riders.hear(from, time, &all, now),
                    Some(cars::riders::Told::Harm(seat, h)) => self.real_riders.hit(from, seat, &h, now),
                    None => {}
                }
            } else if p.get(1) == Some(&crate::guns::KIND) {
                let shown = self.stage >= PEOPLE && (self.set.extras || self.set.people_acts);
                match crate::guns::Told::decode(p).filter(|_| shown) {
                    Some(t) if t.police => self.cop_walkers.hear_guns(from, &t, now),
                    Some(t) if !self.hosting && self.set.share_people && self.sides.takes_people(from) => self.walkers.hear_guns(from, &t, now),
                    _ => {}
                }
            } else if self.hosting {
                if self.set.extras {
                    Hits::decode(p).into_iter().for_each(|h| self.crowd.hit(from, &h, now));
                }
            } else if self.sides.takes_people(from) && self.set.share_people && self.stage >= PEOPLE {
                Crowd::decode(p).into_iter().for_each(|c| self.walkers.hear_from(from, c, now, self.set.extras || self.set.people_acts));
            }
            return;
        }
        let Some(m) = Message::decode(p) else { return };
        match m {
            Message::Player(s) => self.hear(s),
            Message::Traffic(t) if self.set.share_traffic && self.sides.takes_cars(from) && self.stage >= TRAFFIC => self.fleet.hear_from(from, cars::air::left_out(t), now),
            Message::Traffic(_) => {}
        }
    }

    fn follow_clock(&mut self, now: f64, s: &State) {
        if self.set.share_time && s.flags & state::HOST != 0 && now - self.clock_at > 1000.0 {
            self.clock_at = now;
            let mins = |c: [u8; 3]| i32::from(c[0]) * 60 + i32::from(c[1]);
            let off = (mins(s.clock) - mins(game::clock())).rem_euclid(1440);
            if (3..=1437).contains(&off) {
                game::set_clock(s.clock);
            }
        }
    }

    fn tick(&mut self) {
        self.come_back();
        let now = self.now();
        let slept = now - std::mem::replace(&mut self.ticked, now);
        let gone = slept;
        let stood = slept > SLEPT_MS;
        if stood {
            self.others.slept(slept);
        }
        let slept = (stood && self.heard_at > 0.0).then_some(slept);
        if let Some(ms) = slept {
            self.slept(ms);
        }
        self.here_since = if self.friend_here() { Some(self.here_since.unwrap_or(now)) } else { None };
        let reached = self.here_since.map_or(0, |t| stage(now - t));
        if !self.exact_tried {
            self.exact_tried = true;
            self.body.exact = crate::exact::Exact::open();
            (self.log)(&format!("exact friend position: {} (from the start)", self.body.exact.is_some()));
            cars::EXACT.store(u32::from(self.body.exact.is_some()), Relaxed);
        }
        if reached > self.stage {
            (self.log)(&format!("starting: {}", STAGES[reached as usize - 1].1));
        }
        self.stage = reached;
        self.mates_age(now, slept);
        if let Some(off) = game::switched_off() {
            self.chat.say(off, now);
            self.say_for(8000.0, off);
        }
        let status = self.link.as_ref().map(Link::status).unwrap_or_default();
        if let Some((was, who)) = self.code_was.take_if(|c| c.0 != status.code && status.code.is_some()) {
            let _ = was;
            let copied = status.code.as_deref().is_some_and(set_clipboard);
            status.code.as_deref().map(|c| crate::wine::keep_code(&self.dir, c));
            let end = if copied { "New join code copied, old ones stop" } else { "Old codes stop: use Copy join code" };
            self.say_for(12_000.0, &who.map_or(end.to_owned(), |w| format!("Kicked {w}. {end}")));
        }
        if let Some(code) = status.moved.clone().filter(|c| self.last_code.as_ref() != Some(c)) {
            let _ = fs::write(self.dir.join(LAST_CODE), &code);
            self.last_code = Some(code);
        }
        if status.failed {
            self.code_was = None;
            (self.link, self.hosting) = (None, false);
            self.others.clear(&mut self.bin);
            self.drop_mates();
            self.race.leave();
            self.forget_friend();
            self.say(&status.text);
        }
        // Who the player is can't change within a frame: the later asks in it take this answer (`game::once`).
        let me = game::once("player", Entity::default(), game::player).filter(|p| game::alive(*p) && game::screen_ready());
        if me.is_some() && self.was_me.is_some() && me != self.was_me {
            self.race.world_gone();
        }
        self.was_me = me.or(self.was_me);
        if me.is_none() {
            self.doors.loading();
        }
        if let Some(why) = self.pause.look(now, me.map(game::position), game::switching()) {
            (self.log)(&format!("pause: {why}, nothing is touched for a moment"));
            if let Some(b) = self.boarding.as_mut().filter(|b| b.more > 0) {
                (b.until, b.more) = (b.until + crate::pause::REST_MS, b.more - 1);
            }
        }
        if self.called && me.is_some() && !self.pause.on(now) {
            self.called = false;
            match self.called_by {
                Some(id) if self.mates.contains_key(&id) => self.with(id, |a| a.go_to_friend(me)),
                by if by == self.partner => self.go_to_friend(me),
                _ => {}
            }
        }
        #[cfg(feature = "dev")]
        for order in crate::dev::orders(&self.dir) {
            (self.log)(&format!("dev: {order}"));
            if let Some(text) = order.strip_prefix("act ") {
                let list = items(&self.facts(&status));
                if let Some(act) = list.into_iter().find(|i| i.1.starts_with(text)).map(|i| i.0) {
                    self.act(act, me, &status);
                }
            } else if let Some(text) = order.strip_prefix("all ") {
                let mut words = text.split_whitespace();
                let name: &'static str = Box::leak(words.next().unwrap_or("").to_string().into_boxed_str());
                let args: Vec<u64> = words.map(|w| if w.contains('.') { u64::from(w.parse::<f32>().unwrap_or(0.0).to_bits()) } else { w.parse().unwrap_or(0) }).collect();
                (self.log)(&format!("dev: {name} exists {}", game::exists(name)));
                if game::exists(name) {
                    self.fleet.on_all(name, &args);
                }
            } else if let Some(text) = order.strip_prefix("hold") {
                let w: Vec<&str> = text.split_whitespace().collect();
                let n = |i: usize| w.get(i).and_then(|w| w.parse::<f32>().ok()).unwrap_or(0.0);
                let model = w.first().and_then(|w| u64::from_str_radix(w, 16).ok());
                self.held_for_test = Some(model.map(|model| crate::things::Thing { model, bone: n(1) as i16, off: [n(2), n(3), n(4)], turn: [0.0; 3] }));
            } else if let Some(me) = me {
                crate::dev::obey(&order, me);
            }
        }
        let keys = std::mem::take(&mut *KEYS.lock().unwrap());
        let loading = self.link.as_ref().and_then(|l| l.desk.loading());
        let friends = self.set.run_in_menus && status.connected && (self.friend_here() || !self.mates_shown(now).is_empty() || !self.others.shown(now).is_empty());
        if let Some(text) = self.unpaused.run(now, friends, me.is_some() && !self.pause.on(now)) {
            (self.log)(&format!("menus: {text}"));
            self.chat.say(text, now);
        }
        for p in self.unpaused.keys(keys, self.menu.open, self.chat.typing()) {
            if p.vk == ENTER && !p.repeat && !self.menu.open && !self.loading_hidden && loading.is_some() {
                self.loading_hidden = true;
                continue;
            }
            // On the phone, T may be a letter.
            let may_open = !self.menu.open && (self.link.is_some() || self.test) && !self.my.phone.out(now);
            if self.chat.press(&p, may_open, now) {
                continue;
            }
            if p.vk == 0x46 && !p.repeat && !self.menu.open && me.is_some() {
                if p.at.elapsed().as_millis() < 1000 {
                    self.wish.key(now);
                }
                continue;
            }
            if !p.alt && !self.menu.open && !self.chat.typing() && me.is_some() && p.at.elapsed().as_millis() < 1000
                && self.voice.press(p.vk, &self.set.voice)
            {
                continue;
            }
            if p.vk == PLACE && !p.repeat && !p.alt && self.race.at_start() && self.race.tracks.making().is_none() && !self.menu.open && !self.chat.typing()
                && p.at.elapsed().as_millis() < 1000
            {
                self.race.asked.push(Ask::Turn);
                continue;
            }
            if (p.vk == PLACE || p.vk == TAKE_BACK) && !p.repeat && !p.alt && self.race.tracks.making().is_some() && !self.menu.open && !self.chat.typing()
                && p.at.elapsed().as_millis() < 1000
                && let Some(me) = me
            {
                if p.vk == TAKE_BACK {
                    self.race.tracks.take_back();
                } else if let Err(why) = self.race.tracks.put(game::position(me)) {
                    self.say(why);
                }
                continue;
            }
            if (p.vk == F2 || p.vk == F3) && !p.repeat && !p.alt && self.set.keys && !self.menu.open && !self.chat.typing()
                && p.at.elapsed().as_millis() < 1000
                && let Some(me) = me
            {
                if p.vk == F2 { self.mark(me) } else {
                    match self.nearest_mate(me) {
                        Some(id) => self.with(id, |a| a.quick_way(me)),
                        None => self.quick_way(me),
                    }
                }
                continue;
            }
            let list = items(&self.facts(&status));
            if let Some(act) = self.menu.key(p.vk, &list) {
                self.act(act, me, &status);
            }
        }
        if let Some(news) = self.link.as_ref().and_then(|l| l.desk.news()) {
            self.say_for(20_000.0, &news);
            self.saves_planned = saves::planned(&self.dir);
        }
        if me.is_some()
            && let Some(said) = self.saves_said.take()
        {
            self.say_for(20_000.0, &said);
        }
        if now >= self.update_at && now < 900_000.0 {
            self.update_at = now + 3000.0;
            self.update_said = crate::update::said(&self.dir).or(self.update_said.take());
        }
        if me.is_some()
            && let Some(said) = self.update_said.take()
        {
            self.say_for(15_000.0, &said);
        }
        self.loading_news(now, loading.as_ref());
        if self.slow.due(now, status.ping_ms.filter(|_| status.connected)) && self.set.tell_line {
            self.say(&format!("Slow connection: {} ms", status.ping_ms.unwrap_or(0)));
        }
        self.host_at_start(now, me, &status);
        self.rejoin_host(now, me.is_some());
        let partner = self.lobby(now, &status);
        self.linked = status.connected && partner.is_some();
        crate::lag::tick(self.set.make_up_ping, &status, gone);
        self.track.trip = crate::lag::of(partner.unwrap_or(HOST_ID));
        self.mates.iter_mut().for_each(|(id, m)| m.trip(crate::lag::of(*id)));
        self.others.trips();
        let waits = self.friend_waits() && self.heard_at > 0.0;
        if waits != std::mem::replace(&mut self.waited, waits) {
            (self.log)(if waits { "the friend's game stands still, all of theirs is kept" } else { "the friend's game goes on" });
        }
        let silent = self.who_waits();
        (self.fleet.quiet, self.cop_fleet.quiet, self.cop_walkers.quiet) = (waits && !self.hosting, false, false);
        (self.fleet.silent, self.cop_fleet.silent, self.cop_walkers.silent, self.walkers.silent) = (silent, silent, silent, silent);
        self.walkers.quiet = waits || self.linked && !self.hosting && self.together && self.walkers.held_up(now);
        self.chat.expect(status.players.len().saturating_sub(1), now);
        let heard: Vec<crate::link::Came> = self.link.iter().flat_map(|l| std::iter::from_fn(|| l.receive_at())).collect();
        self.rules(now, status.connected);
        for (from, p, at) in heard {
            // After the game stood still, what came meanwhile counts as new.
            crate::motion::came_ago(if stood { 0.0 } else { (at.elapsed().as_secs_f64() * 1000.0).min(gone) });
            if self.hear_rules(from, &p) {
                continue;
            }
            if stood && old_news(&p) {
                continue;
            }
            if Some(from) != partner {
                self.from_other(now, from, &p);
                continue;
            }
            self.from_friend(now, from, &p);
        }
        crate::motion::came_ago(0.0);
        match self.trip_to.filter(|id| self.mates.contains_key(id)) {
            Some(id) => self.with(id, |a| a.travel(now, me)),
            None => self.travel(now, me),
        }
        if let Some(me) = me {
            self.play(me, &status);
        }
        // The lasting limits also have to be put back when nobody is connected any more. While this player is
        // wanted, their own police come, and those are people of this game.
        let streets = self.hosts_streets(&status);
        game::limits(now, streets, streets && self.set.share_people && self.stars.0 == 0);
        game::no_lorries(now, status.connected && self.set.share_traffic && !self.set.big_trucks);
        if let Some(link) = self.link.as_ref().filter(|_| status.connected) {
            // The words are only put together when they are said, not each frame after.
            let cant = [
                (self.set.share_paint, paint::why_off().map(|w| ("Car paint and tuning can't be shared on this PC: ", w))),
                (self.set.share_doors, self.doors.why_off().map(|w| ("Doors can't be shared on this PC: ", w))),
                (self.set.share_doors, self.doors.in_mission().then_some(("Doors aren't shared while a mission runs on this PC", ""))),
            ];
            for (i, (head, why)) in cant.into_iter().enumerate().filter_map(|(i, (on, text))| Some((i, text.filter(|_| on)?))) {
                if !std::mem::replace(&mut self.cant_told[i], true) {
                    let text = format!("{head}{why}");
                    (self.log)(&format!("told: {text}"));
                    self.chat.say(&text, now);
                }
            }
            let weather = if self.hosting && self.set.share_weather { self.weather.outgoing(now) } else { None };
            self.chat.outgoing(now).into_iter().chain(weather).for_each(|p| link.send(p));
            self.tell_one(now, me);
            for id in self.mate_ids() {
                self.with(id, |a| a.tell_one(now, me));
            }
        }
        if me.is_some() && !self.pause.on(now) {
            self.weather.run(now, self.link.is_some() && !self.hosting && self.set.share_weather && self.stage >= WEATHER);
        }
        self.greet(now);
        self.greet_mates(now);
        if me.is_some() {
            self.show_on_map(now, &status);
        }
        self.chat.hold_controls(now);
        self.draw(&status);
        self.chat.draw(now);
        if let Some(l) = loading.filter(|_| !self.loading_hidden) {
            draw_loading(&l);
        }
        if now > self.report_at && (self.link.is_some() || self.test) {
            self.report_at = now + if cfg!(feature = "dev") { 2000.0 } else { 5000.0 };
            // There is no log in the version for players, and it is long to put together.
            if cfg!(feature = "dev") { (self.log)(&self.debug_lines(&status).join(" | ")) }
            spent::told();
            #[cfg(feature = "dev")]
            if let Some(me) = me {
                self.fleet.each(now, game::position(me));
                let (fleet, car, last, body, mine) = (&self.fleet, &self.friend_car, self.last_car, self.body.entity, game::ride(me));
                let ours = |e: Entity| e == me || Some(e) == body || Some(e) == last || mine.is_some_and(|m| m.0 == e) || car.knows(e) || fleet.has(e);
                (self.log)(&self.own_cars.census(game::position(me), fleet, ours));
            }
        }
    }

    fn tell_one(&mut self, now: f64, me: Option<Entity>) {
        let health = self.vitals.outgoing(now, me, self.set.pvp);
        self.story.mine = self.story.mine.or_else(|| match self.hosting {
            true => *self.offered.lock().unwrap(),
            false => Some(saves::known(&self.dir).installed.unwrap_or_default()),
        });
        let (story, different) = self.story.run(now);
        let mark = self.marks.outgoing(now);
        if let Some(line) = line(&self.link, self.whose, true) {
            health.into_iter().chain(mark).chain(story).for_each(|p| line.send(p));
        }
        if let Some(text) = different.filter(|_| self.shares_streets()) {
            (self.log)("story: the friend's game runs another story save");
            self.chat.say(text, now);
        }
    }

    fn hosts_streets(&self, status: &Status) -> bool {
        !self.hosting && self.together && status.connected && self.set.share_traffic
    }

    fn street_due(&self, now: f64, status: &Status) -> bool {
        status.connected && ((self.hosting || !self.together || !self.used.is_empty()) && self.set.share_traffic && now - self.traffic_at >= TRAFFIC_MS
            || self.hosting && self.set.share_people && now - self.crowd_at >= CROWD_MS
            || (self.stars.0 > 0 && self.set.share_people && !self.set.no_police || !self.cops.0.also.is_empty()) && now - self.cops_at >= 150.0)
    }

    fn play(&mut self, me: Entity, status: &Status) {
        let now = self.now();
        let pos = game::position(me);
        let mine = game::ride(me);
        self.last_car = mine.map(|m| m.0).or(self.last_car);
        self.look_at_sides(now, pos);
        self.hold_up(me, pos);
        let still = self.pause.on(now);
        crate::turns::begin(now, self.street_due(now, status));
        self.note_cars();
        self.hear_button(now, mine);
        let mates = self.mate_ids();
        let knows = self.partner.is_some_and(|id| status.pairs(id));
        if still {
            self.barred = false;
        } else {
            self.nearest_wheel = self.wheels_by_distance(pos).first().copied();
            let mut going = self.guard_seats(now, me, mine, knows);
            for id in &mates {
                going = self.with(*id, |a| {
                    let going = a.guard_seats(now, me, mine, true);
                    a.tell_way_in(now, going, status.connected, true);
                    going
                }).or(going);
            }
            self.way_in(now, me, mine, going, status.connected, knows);
            match self.trip_to.filter(|id| self.mates.contains_key(id)) {
                Some(id) => self.with(id, |a| {
                    a.follow_in(now, me, mine);
                    a.board(now, me, pos, mine);
                }),
                None => {
                    self.follow_in(now, me, mine);
                    self.board(now, me, pos, mine);
                }
            }
            self.police(now, me);
            self.stars(now, me, mine);
            self.script_list(now);
            self.emotes.run(now, me, self.set.extras);
        }
        let doing = self.emotes.show(self.reader.read(me, now));
        if self.set.debug
            && let Some(tasks) = self.reader.tasks(me, now)
        {
            (self.log)(&format!("tasks {tasks}  head {:.2}", self.reader.tall()));
        }
        if now - self.sent_at >= SEND_MS {
            self.sent_at = now;
            let state = self.read_me(me, pos, mine);
            self.sends = self.sends.wrapping_add(1);
            for id in &mates {
                let turn = self.sends % 3 == u32::from(*id) % 3;
                self.with(*id, |a| {
                    if !turn && a.track.latest().is_some_and(|f| distance(f.pos, pos) > SEEN_WELL) {
                        return;
                    }
                    let theirs = a.as_they_see(state.clone(), mine, *id, true);
                    if let Some(line) = line(&a.link, Some(*id), status.connected) {
                        line.send(Message::Player(theirs).encode());
                        line.send(doing.encode());
                    }
                });
            }
            if let Some(link) = self.link.as_ref().filter(|_| status.connected) {
                let all = status.players.iter().all(|s| s.id == status.me || status.pairs(s.id));
                let theirs = |knows| Message::Player(self.as_they_see(state.clone(), mine, self.partner.unwrap_or(HOST_ID), knows)).encode();
                if let Some(id) = self.partner.filter(|_| knows) {
                    link.send_to(id, theirs(true));
                    link.send_to(id, doing.encode());
                }
                if !all || !knows {
                    let mut plain = self.as_they_see(state.clone(), mine, self.partner.unwrap_or(HOST_ID), knows);
                    if knows && let (Some(r), Some(id)) = (plain.ride.as_mut().filter(|r| r.yours), self.partner) {
                        (r.yours, r.id) = (false, cars::sides::rides_with(id));
                    }
                    link.send(Message::Player(plain).encode());
                    link.send(doing.encode());
                }
            }
            if self.test {
                self.feed.add(doing);
                let (s, c) = state.heading.sin_cos();
                let beside = |p: [f32; 3], d: f32| [p[0] + c * d, p[1] + s * d, p[2]];
                let ride = state.ride.clone().filter(|_| mine.is_none_or(|m| self.friend_car.entity() != Some(m.0))).map(|r| Ride { pos: beside(r.pos, 4.5), id: 0, ..r });
                let flags = if ride.is_none() { state.flags & !state::IN_VEHICLE } else { state.flags };
                for (id, gap) in [(4, -2.0), (5, -4.0)] {
                    let other = State { pos: beside(pos, gap), ride: None, flags: state.flags & !state::IN_VEHICLE, name: format!("Test player {id}"), ..state.clone() };
                    self.others.hear(id, &Message::Player(other).encode(), now, self.set.extras);
                    self.others.hear(id, &doing.encode(), now, self.set.extras);
                }
                self.hear(State { pos: beside(pos, 2.0), ride, flags, name: "Test friend".into(), ..state });
            }
        }
        let log = self.log.clone();
        moves::SHARE_SCENES.store(self.set.share_scenes && self.stage >= PEOPLE, Relaxed);
        spent::on(Part::Others);
        self.others.run(now, me, still, &mut self.bin, &*log);
        if still {
            for p in self.my.arms.outgoing(now, me, self.set.extras) {
                if status.connected {
                    self.tell_all(p);
                }
            }
            spent::on(Part::Cars);
            self.pair_waits(now, me, mine);
            for id in &mates {
                self.with(*id, |a| a.pair_waits(now, me, mine));
            }
            spent::on(Part::Rest);
            return self.wait(now, me, status);
        }
        self.tell_own(now, me, mine, status);
        self.speak(now, pos, status);
        let mate::Shown { friend, seat } = self.pair(now, me, pos, mine, status);
        let mut seats: Vec<(Entity, i32)> = seat.into_iter().collect();
        for id in &mates {
            seats.extend(self.with(*id, |a| {
                let shown = a.pair(now, me, pos, mine, status);
                a.pair_after(now, me, pos, mine, &shown, status);
                shown.seat
            }));
        }
        cars::after(now, &seats, mine);
        self.carried_by(now, me, mine);
        self.move_bodies(now, me, pos, mine, status);
        let standing: Vec<_> = self.figures().into_iter().filter(|e| game::alive(*e) && !game::in_vehicle(*e)).map(|e| (e, game::position(e))).collect();
        crate::others::touching(&standing).into_iter().for_each(|(a, b)| game::pass_through(a, b));
        if self.set.extras {
            self.blasts(now, me, &mate::Shown { friend: friend.clone(), seat });
        }
        spent::on(Part::Doors);
        self.share_doors(now, me, pos, mine.is_some(), friend.as_ref(), status);
        spent::on(Part::Rest);
        self.ambience.settle();
        self.mates.values_mut().for_each(|m| m.settle());
        if self.set.extras {
            self.extras(now, me, friend.as_ref(), status);
        }
        let riders = self.cars_of.along.clone();
        let (packet, news) = self.map.waypoint(now, riders.len() > 1 && status.connected && self.set.extras, self.me_id);
        if let Some(p) = packet {
            riders.iter().filter(|id| **id != self.me_id).for_each(|id| self.tell(*id, p.clone()));
        }
        if news {
            let who = if riders.len() == 2 { self.joined.clone().filter(|_| self.partner.is_some_and(|id| riders.contains(&id))) } else { None };
            self.chat.say(&format!("{} changed the waypoint", who.unwrap_or_else(|| "Your friend".into())), now);
        }
        self.run_race(now, me, status);
        spent::on(Part::Cars);
        self.friend_car.tidy(now, me, mine, friend.is_none(), &mut self.bin);
        if self.hosting {
            self.together = self.partner.is_some_and(|id| self.sides.beside(id));
        } else if friend.is_none() {
            self.together = false;
        }
        // Together the host's traffic is all there is; apart each game makes and sends the cars on its
        // player's side, and cars are handed over, not swapped (the ReVIved-MP way, chosen 2026-12-20).
        let sends = self.sides.makes();
        self.keep_used(mine);
        self.sender.used.clone_from(&self.used);
        self.sender.only_used = !sends;
        if (sends || !self.used.is_empty()) && self.set.share_traffic && status.connected && now - self.traffic_at >= TRAFFIC_MS {
            self.traffic_at = now;
            let mut near = self.sides.listeners();
            near.retain(|l| distance(l.at, pos) < cars::SHARE_FAR);
            if !near.is_empty() {
                let copies = self.fleet.here().into_iter().map(|c| c.1).chain(self.own_cars.away().iter().copied());
                let not: Vec<Entity> = mine.map(|m| m.0).into_iter().chain(self.cars_in_use()).chain(copies)
                    .chain(self.cop_fleet.here().into_iter().map(|c| c.1)).chain(self.tow.copies()).chain(self.bin.vehicles()).collect();
                let people: Vec<Entity> = self.figures().into_iter().chain([me]).collect();
                for (id, all) in self.sender.look(now, pos, &near, &not, &people) {
                    for t in all {
                        let (street, used) = if sends { cars::air::apart(t) } else { (state::Traffic { time: 0, cars: Vec::new() }, Some(t).filter(|t| !t.cars.is_empty())) };
                        if sends {
                            self.tell(id, Message::Traffic(street).encode());
                        }
                        if let Some(t) = used {
                            self.tell(id, Police::Used(t).encode());
                        }
                    }
                }
            }
        }
        if status.connected {
            let lorries = self.all_seats(seat);
            if let Some(p) = self.tow.look(now, pos, self.last_car, &lorries) {
                self.tell_all(p);
            }
            if let Some(p) = self.sender.presets_in_turn(now, looks::STREET) {
                self.tell_all(p);
            }
        }
        spent::on(Part::People);
        if friend.as_ref().is_some_and(|f| f.ride.is_none()) {
            self.friend_car.alone();
            self.friend_car.hand_back(now, &mut self.fleet);
            self.friend_car.hand_back(now, &mut self.cop_fleet);
        }
        self.own_ways(status);
        // Not in the picture the cars were told in, unless they are told in every one: below 15 a second the people would never have a turn.
        let turn = now - self.traffic_at > 20.0 || now - self.crowd_at >= CROWD_MS * 2.0;
        if self.hosting && self.set.share_people && status.connected && now - self.crowd_at >= CROWD_MS && turn {
            self.crowd_at = now;
            let near = self.sides.for_people();
            if !near.is_empty() {
                // Who is being made for a friend's car stands beside it for a moment, and isn't somebody of this street.
                let not: Vec<Entity> = self.figures().into_iter().chain(self.cop_walkers.made()).chain(self.fleet.drivers()).chain(self.cop_fleet.drivers()).chain(self.riders.made()).chain(self.bin.people()).collect();
                self.crowd.friends = self.figures_by_id();
                for (id, crowd) in self.crowd.look(now, me, &near, &not, self.set.extras || self.set.people_acts) {
                    crowd.parts().into_iter().for_each(|c| self.tell(id, c.encode()));
                }
            }
        }
        self.tell_doings(now, me, friend.as_ref(), status);
        if self.hosting && self.set.share_people && status.connected && self.crowd.sent > 0 && (self.set.extras || self.set.people_acts) {
            let near = self.sides.for_people();
            for (id, t) in self.crowd.armed(now, me, &near) {
                self.tell(id, t.encode());
            }
        }
        if status.connected {
            self.crowd.settle(now, me);
            self.cops.0.friends = self.figures_by_id();
            self.cops.0.settle(now, me);
            if self.set.extras {
                let (mut real, not) = (std::mem::take(&mut self.real_drivers), self.figures());
                real.settle(now, me, game::DRIVER, |id| self.my_numbered(id), &not, |id| self.crowd.friends.iter().chain(&self.cops.0.friends).find(|f| f.0 == id).map(|f| f.1));
                if let Some(t) = real.dead(now, self.sender.shown().chain(self.cops.1.shown()), &not) {
                    self.tell_all(t.encode());
                }
                self.real_drivers = real;
                self.tell_riders(now, me, &not);
            }
            if let Some(k) = self.crowd.looks_in_turn(now, looks::STREET) {
                self.tell_all(k.encode());
            }
        }
        spent::on(Part::Cars);
        let most = if self.set.cars_proven { u32::MAX } else { cars::SAFE_CARS };
        let wait = self.body.busy();
        let ahead = std::array::from_fn(|i| pos[i] + self.vel[i] * 3.0);
        {
            let theirs: std::collections::HashSet<Entity> = self.figures().into_iter().chain(self.players_cars().into_iter().flat_map(|c| c.theirs(true).collect::<Vec<_>>())).collect();
            let (fleet, cops, tow, last, used) = (&self.fleet, &self.cop_fleet, &self.tow, self.last_car, &self.used);
            let ours = |e: Entity| e == me || used.contains(&e) || theirs.contains(&e) || Some(e) == last || mine.is_some_and(|m| m.0 == e) || fleet.has(e) || cops.has(e) || tow.knows(e);
            self.own_cars.run(now, &self.sides, fleet, ours);
            for e in fleet.gone.iter().copied().filter(|e| !ours(*e)) {
                self.own_cars.hide(now, e);
            }
        }
        self.fleet.gone.clear();
        let (lorries, held) = (self.all_seats(seat), self.all_numbers());
        let mut cars = self.take_cars();
        let gone = {
            let mut friends: Vec<(Id, &mut FriendCar)> = cars.iter_mut().map(|c| (c.0, &mut c.1)).collect();
            self.tow.run(now, me, ahead, mine.map(|m| m.0), &lorries, wait, most, sends, &mut self.fleet, &mut friends, self.own_cars.away(), &mut self.bin)
        };
        self.put_cars(cars);
        let (made, heard) = self.cop_fleet.count();
        self.fleet.leaves = heard.saturating_sub(made) as u32;
        self.fleet.run(now, me, ahead, mine.map(|m| m.0), &held, wait, most, self.own_cars.away(), &mut self.bin, self.sides.apart().then_some(&self.sides));
        self.fleet.gone.extend(gone);
        self.paint_cars(now, me, mine, friend.as_ref(), status);
        let wait = self.body.busy();
        let not: Vec<Entity> = self.fleet.drivers().into_iter().chain(self.riders.made()).chain(self.figures()).chain(self.bin.people()).collect();
        let figures = self.cars_of.figures.clone();
        spent::on(Part::People);
        #[cfg(feature = "dev")]
        if let Some(what) = self.held_for_test {
            self.holds_for_test.hear_for_test(what.into_iter().collect(), now);
            self.holds_for_test.run(now, Some(me));
            let told = self.things.last_told();
            self.things.hear_for_test(told, now);
        }
        self.show_held(now);
        let held = self.all_held();
        (self.crowd.held, self.walkers.held) = (held.clone(), held);
        self.walkers.run(now, me, ahead, &|id| figures.get(&id).copied(), &not, wait, &mut self.bin);
        self.walkers.keep_police = self.stars.0 > 0;
        self.own_cars.keep_police = self.stars.0 > 0;
        self.police_copies(now, me, pos, mine, status.connected, most, ahead);
        // While the line is gone nothing is said into it: who was killed is told once it is back.
        if status.connected {
            for (id, h) in self.walkers.hits(now) {
                self.tell(id, h.encode());
            }
            for (id, h) in self.cop_walkers.hits(now) {
                self.tell(id, Police::Hits(h).encode());
            }
        }
        let figures = self.cars_of.figures.clone();
        self.riders.run(now, me, [&self.fleet, &self.cop_fleet], &|id| figures.get(&id).copied(), self.body.busy(), &mut self.bin);
        if status.connected {
            for (id, t) in self.riders.hits(now) {
                self.tell(id, t.encode());
            }
            for (id, h) in self.fleet.harm.due(now).into_iter().chain(self.cop_fleet.harm.due(now)) {
                self.tell(id, crate::drivers::Told::Harm(h).encode());
            }
        }
        spent::on(Part::Cars);
        self.check_cars(now, me, pos);
        self.bin.empty(now);
        spent::on(Part::Rest);
        let who = friend.as_ref().map(|f| f.name.clone()).unwrap_or_default();
        for m in self.marks.shown(now) {
            place_tag(&if m.mine { "Your mark".to_string() } else { format!("{who}'s mark") }, m.at, pos, 0xE8B8_48FF);
        }
        if let Some(f) = friend.filter(|f| self.set.names.shown(distance(f.pos, pos))) {
            self.name_of_friend(now, &f, pos);
        }
        for (id, o) in self.others.shown_as(now).iter().filter(|o| self.set.names.shown(distance(o.1.pos, pos))) {
            let place = self.tags.place(now, *id, o.pos, o.vel, self.others.body_of(*id));
            name_tag(o, pos, place, self.voice.speaks(now, *id));
        }
    }

    /// Who sits beside and behind the drivers of this game's cars, and what friends did to them.
    fn tell_riders(&mut self, now: f64, me: Entity, figures: &[Entity]) {
        let mut real = std::mem::take(&mut self.real_riders);
        if self.set.riders && self.stage >= PEOPLE {
            let (friends, not) = (self.figures_by_id(), figures.iter().copied().chain(self.riders.made()).collect::<Vec<_>>());
            real.settle(now, me, |id| self.my_numbered(id), &not, |id| friends.iter().find(|f| f.0 == id).map(|f| f.1));
            let players: Vec<(Id, Entity)> = [(self.me_id, me)].into_iter().chain(friends.iter().copied()).collect();
            for (id, t) in real.look(now, self.me_id, self.sender.shown().chain(self.cops.1.shown()), &self.sides.for_police(), &players, &not) {
                self.tell(id, t.encode());
            }
        }
        self.real_riders = real;
    }

    fn pair_waits(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>) {
        // Nobody gets out while the game is paused: that time doesn't count.
        if let Some(out) = &mut self.leap.out {
            (out.since, out.next) = (now, now + 250.0);
        }
        let friend = self.track.now(now).filter(|_| self.stage > 0 && !(self.pilot == self.whose.or(self.partner) && self.carried.deserted(mine, self.heard_lately())));
        if let Some(r) = friend.as_ref().filter(|_| self.stage >= CARS).and_then(|f| f.ride.as_ref()).filter(|r| self.meant(r) == Meant::Theirs) {
            self.friend_car.goes_on(now, me, mine, r);
        }
    }

    fn pair(&mut self, now: f64, me: Entity, pos: [f32; 3], mine: Option<(Entity, i32)>, status: &Status) -> mate::Shown {
        let friend = self.track.now(now).filter(|_| self.stage > 0 && !(self.pilot == self.whose.or(self.partner) && self.carried.deserted(mine, self.heard_lately())));
        spent::on(Part::Cars);
        self.share_damage(now, me, mine, friend.as_ref(), status);
        let seat = friend.as_ref().filter(|_| self.stage >= CARS).and_then(|f| self.friend_ride(now, me, mine, f));
        if self.vitals.needs_new_body() || self.body.stray(friend.as_ref()) || self.body.lost {
            let old = self.body.start_over();
            (self.log)(&format!("body of player {} made again: new body {} stray {} lost {} ({})", self.whose.or(self.partner).unwrap_or(HOST_ID), self.vitals.needs_new_body(), old.stray(friend.as_ref()), old.lost, old.doing));
            old.entity.into_iter().for_each(|e| self.bin.add(e, false));
        }
        spent::on(Part::Others);
        let shown = self.body.shown();
        #[cfg(feature = "dev")]
        (*crate::dev::FRIEND.lock().unwrap_or_else(|e| e.into_inner()) = self.body.entity);
        if self.stage >= HEALTH || friend.is_none() {
            let (scene, before) = (self.body.moves.in_scene(), self.body.moves.before_scene());
            let theirs = self.body.entity.filter(|_| !scene || before);
            self.vitals.run(now, me, theirs, friend.as_ref().filter(|_| !scene), shown);
            if let Some(f) = friend.as_ref().filter(|f| !f.name.is_empty())
                && let Some(by_me) = self.vitals.died(now, f.flags & state::DEAD != 0)
            {
                self.chat.say(&if by_me { format!("You killed {}", f.name) } else { format!("{} died", f.name) }, now);
            }
            if self.set.flinch {
                self.vitals.flinch(now, self.body.entity.filter(|_| !scene), friend.as_ref(), shown);
            }
        }
        let stale = self.track.stale(now);
        let m = friend.as_ref().filter(|_| !stale).map_or_else(Moves::default, |f| self.feed.at(f.time));
        let kept_out = self.kept_out.filter(|k| now < k.1).map(|k| k.0);
        let in_the_way = kept_out.is_some() && kept_out == seat && seat.and_then(|(c, n)| game::in_seat(c, n)) != self.body.entity;
        if in_the_way || seat.is_some() || friend.is_none() || self.vitals.is_down() {
            self.body.unplaced();
        }
        if self.swings_here(now, friend.as_ref().filter(|_| !stale && !in_the_way && seat.is_none())) {
            self.body.swinging();
        } else if !in_the_way {
            self.body.moves.barred = self.vitals.pvp_on();
            self.body.drive(now, me, friend.as_ref(), seat, self.vitals.is_down(), &m, self.track.latest().filter(|_| !stale));
        }
        self.vitals.loosen(self.body.moves.lies());
        self.say_unseen(now, friend.as_ref());
        let armed = self.body.entity.filter(|e| self.body.shown() && !self.body.moves.untouchable() && !self.vitals.is_down() && distance(game::position(*e), pos) < 60.0);
        self.arms.run(now, armed, self.set.extras);
        self.keep_seat(seat, mine);
        spent::on(Part::Rest);
        if self.whose.is_none() {
            self.measure(now, friend.as_ref());
        }
        if self.share_outfits && (status.connected || self.test) {
            let target = self.body.entity.filter(|_| self.body.shown() && !self.body.moves.untouchable() && m.calm() && seat.is_none() && !self.vitals.is_down()
                && friend.as_ref().is_some_and(|f| crate::motion::distance(pos, f.pos) < 60.0));
            self.outfits.dress(now, me, target, false, &self.log);
            if let Some(message) = self.outfits.notice.take().or_else(|| self.my.outfits.notice.take()) {
                self.say(message);
            }
        }
        spent::on(Part::Cars);
        self.car_lights(now, mine, seat, status);
        mate::Shown { friend, seat }
    }

    fn pair_after(&mut self, now: f64, me: Entity, pos: [f32; 3], mine: Option<(Entity, i32)>, shown: &mate::Shown, status: &Status) {
        let mate::Shown { friend, seat } = shown;
        let (friend, _) = (friend.as_ref(), seat);
        self.friend_car.tidy(now, me, mine, friend.is_none(), &mut self.bin);
        if friend.is_some_and(|f| f.ride.is_none()) {
            self.friend_car.alone();
            self.friend_car.hand_back(now, &mut self.fleet);
            self.friend_car.hand_back(now, &mut self.cop_fleet);
        }
        self.tell_doings(now, me, friend, status);
        if self.set.extras {
            self.blasts(now, me, shown);
        }
        self.paint_cars(now, me, mine, friend, status);
        self.show_held(now);
        if let Some(f) = friend {
            for m in self.marks.shown(now).into_iter().filter(|m| !m.mine) {
                place_tag(&format!("{}'s mark", f.name), m.at, pos, 0xE8B8_48FF);
            }
            if self.set.names.shown(distance(f.pos, pos)) {
                self.name_of_friend(now, f, pos);
            }
        }
    }

    fn name_of_friend(&mut self, now: f64, f: &State, pos: [f32; 3]) {
        let who = self.whose.or(self.partner).unwrap_or(HOST_ID);
        let place = self.tags.place(now, who, f.pos, f.vel, self.body.entity.filter(|_| self.body.shown()));
        name_tag(f, pos, place, self.voice.speaks(now, who));
        self.vitals.draw_bar(place);
    }

    fn tell_doings(&mut self, now: f64, me: Entity, friend: Option<&State>, status: &Status) {
        let up = friend.filter(|f| f.flags & (state::DEAD | state::IN_VEHICLE | state::JUMPING) == 0)
            .is_some_and(|f| matches!(self.feed.at(f.time).action, moves::Action::None | moves::Action::Aim | moves::Action::Melee | moves::Action::Phone | moves::Action::Crouch));
        let body = self.body.entity.filter(|_| up && !self.vitals.is_down() && !self.body.moves.lies());
        let shoved = self.swings.shove(now, me, body);
        if let Some(link) = line(&self.link, self.whose, status.connected) {
            shoved.into_iter().for_each(|p| link.send(p));
        }
        // Whether a mission runs is asked last: it looks at every script there is.
        if self.set.flinch && self.swings.to_fall(now) && game::ride(me).is_none() && !self.deck.holds() && crate::missions::why().is_none() {
            self.swings.fall(now, me);
        }
    }

    fn speak(&mut self, now: f64, pos: [f32; 3], status: &Status) {
        let friend = self.partner.zip(self.track.now(now).filter(|_| status.connected && self.heard_lately()));
        let others = if status.connected { [self.mates_shown(now), self.others.shown_as(now)].concat() } else { Vec::new() };
        let all: Vec<crate::voice::Speaker> = friend.into_iter().chain(others)
            .map(|(id, f)| crate::voice::Speaker { id, at: f.pos, beside: self.cars_of.along.contains(&id) }).collect();
        for p in self.voice.run(now, &self.set.voice, (pos, moves::view()), &all) {
            self.tell_all(p);
        }
        if let Some(news) = self.voice.news() {
            self.say(news);
        }
        if let Some(s) = self.voice.sign(now, all.is_empty()).filter(|_| !crate::unpaused::page_up()) {
            let colour = if s.good { 0x6FD0_6FFF } else { 0xE8B8_48FF };
            game::rect(0.38, 0.893, 0.24, 0.043, 0x0000_00A0);
            game::text(s.text, 0.5, 0.896, 0.34, colour, Align::Centre);
            game::rect(0.44, 0.926, 0.12, 0.005, 0xFFFF_FF30);
            if let Some(level) = s.level.filter(|l| *l > 0.0) {
                game::rect(0.44, 0.926, 0.12 * level, 0.005, colour);
            }
        }
    }

    fn show_on_map(&mut self, now: f64, status: &Status) {
        let mut all = Vec::new();
        if self.set.map_icons && (status.connected || self.test) {
            let friend = self.partner.or(self.test.then_some(HOST_ID)).zip(self.track.now(now).filter(|_| self.friend_here()));
            all = friend.into_iter().chain(self.mates_shown(now)).chain(self.others.shown_as(now)).map(|(id, f)| crate::icons::Friend { id, at: f.pos, name: f.name }).collect();
        }
        self.icons_tried.watch(now, !all.is_empty());
        self.icons.run(now, &all, crate::unpaused::page_up());
    }

    /// The bodies as they are drawn, both ways; see [`crate::pose`].
    fn move_bodies(&mut self, now: f64, me: Entity, pos: [f32; 3], mine: Option<(Entity, i32)>, status: &Status) {
        const FAR: f32 = 150.0;
        let mut all = Vec::new();
        if self.set.poses && (status.connected || self.test) {
            all = self.posed(now);
            all.extend(self.others.posed(now, self.set.poses_in_cars));
            all.retain(|s| distance(game::position(s.body), pos) < FAR);
        }
        // In a vehicle as well, but not on the way in or out: that is a body on foot to one game and one that sits to the other.
        let own = Some(me).filter(|e| !all.is_empty() && game::alive(*e) && match mine {
            Some(_) => self.set.poses_in_cars && game::in_vehicle(*e),
            None => !game::in_vehicle(*e),
        });
        let (mut street, mut near) = (Vec::new(), Vec::new());
        if self.set.poses && self.set.poses_of_people && self.set.share_people && status.connected {
            if self.hosting {
                near = self.sides.for_people();
                street = self.crowd.closest(&near);
            } else {
                all.extend(self.walkers.posed(now, |who| self.poses.told_of(who)));
            }
        }
        let bodies: Vec<(u16, Entity)> = street.iter().map(|s| (s.0, s.1)).collect();
        self.poses_tried.watch(now, !all.is_empty() || !bodies.is_empty());
        self.hands_tried.watch(now, self.set.hands && game::hands_wait());
        game::fill_hands(self.set.hands);
        let told = self.poses.run(now, now as u32, own, &all, &bodies);
        for (id, p) in told.street {
            let whom = street.iter().find(|s| s.0 == id).map_or(0, |s| s.2);
            near.iter().filter(|l| whom & cars::sides::Hearers::mask(l.id) != 0).for_each(|l| self.tell(l.id, p.clone()));
        }
        if let Some(p) = told.own {
            if self.test {
                self.poses.hear(self.partner.unwrap_or(HOST_ID), &p);
            }
            if status.connected {
                self.tell_all(p);
            }
        }
        let whole: Vec<crate::pose::Who> = all.iter().map(|s| s.id).filter(|id| self.poses.whole(now, *id)).collect();
        self.body.posed = whole.contains(&self.partner.unwrap_or(HOST_ID).into());
        self.walkers.set_posed(&whole);
        self.mates_posed(&whole);
        self.others.set_posed(&whole);
    }

    fn tell_own(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, status: &Status) {
        let any = self.friend_here() || !self.mates.is_empty();
        let driving = mine.filter(|m| m.1 == DRIVER).map(|m| m.0);
        self.driving = driving.is_some();
        let mut all: Vec<Vec<u8>> = self.my.arms.outgoing(now, me, self.set.extras);
        if self.set.share_things {
            all.extend(self.my.things.look(now, me));
            all.extend(self.my.phone.look(now, me, &|| crate::things::models_on(me)));
        }
        if let Some(car) = driving {
            self.my.signals.dress(car, self.chosen);
        }
        let lamps = driving.map(|c| self.my.signals.read(now, c, self.chosen));
        all.extend(self.my.signals.outgoing(now, lamps));
        if self.set.pedals {
            all.extend(driving.and_then(|c| self.my.signals.hold(now, c)));
        }
        if self.share_outfits && (status.connected || self.test) {
            all.extend(self.my.outfits.tell(now, me, &self.log));
        }
        all.extend(self.my.look.due(now, me, any).map(|k| k.encode()));
        all.extend(self.my.car.due(now, mine.map(|m| m.0), any));
        let (crowd, walkers, hosting) = (&self.crowd, &self.walkers, self.hosting);
        let known = |e| if hosting { crowd.id_of(e) } else { walkers.id_of(e) };
        if self.set.share_load {
            all.extend(self.my.load.look(now, me, known));
        }
        let figures = &self.cars_of.figures;
        let who = |e| figures.iter().find(|f| *f.1 == e).map(|f| At::Player(*f.0)).or_else(|| known(e).map(At::Person));
        let swung = self.my.swings.look(now, me, who);
        if self.set.extras {
            self.my.ambience.songs(self.set.share_songs);
            let riders = &self.cars_of.riders;
            self.my.ambience.run_radio(now, riders.first() == Some(&self.me_id), riders.len() > 1);
            if status.connected {
                all.extend(self.my.ambience.outgoing(now, me));
            }
        }
        if self.set.share_paint && (status.connected || self.test) {
            let own = driving.filter(|car| self.cars_of.of.values().all(|e| e != car)).map(|car| (paint::MINE, car));
            let traffic = self.sender.shown().filter(|_| (self.sides.makes() || !self.used.is_empty()) && self.set.share_traffic);
            let cars: Vec<(u16, Entity)> = own.into_iter().chain(traffic).collect();
            self.my.paint.look_at_ours(now, &cars, &self.log);
        }
        if self.test {
            for p in &all {
                let _ = self.arms.hear(now, p) || self.ambience.hear(now, p) || self.signals.hear(now, p);
                if p.first() == Some(&crate::outfits::TAG) {
                    self.outfits.receive(now, p);
                }
            }
        }
        let Some(link) = self.link.as_ref().filter(|_| status.connected) else { return };
        let mates = self.mate_ids();
        for p in all {
            mates.iter().for_each(|id| link.send_to(*id, p.clone()));
            link.send(p);
        }
        if let Some(p) = swung {
            mates.iter().for_each(|id| link.send_to(*id, swing::told_to(&p, *id)));
            if let Some(id) = self.partner {
                link.send(swing::told_to(&p, id));
            }
        }
        let shared = self.sender.shown().filter(|_| self.sides.makes() && self.set.share_traffic);
        let sirens = [self.my.signals.sirens(now, false, shared), self.my.signals.sirens(now, true, self.cops.1.shown())];
        for p in sirens.into_iter().flatten() {
            if !self.hosting {
                mates.iter().for_each(|id| link.send_to(*id, p.clone()));
            }
            link.send_world(p);
        }
    }

    fn blasts(&mut self, now: f64, me: Entity, shown: &mate::Shown) {
        if shown.friend.is_some() {
            self.signals.show(now, me, false, &mut self.my.signals);
        }
        let scene = self.body.moves.untouchable();
        if !scene || game::in_vehicle(me) {
            self.ambience.run_room(now, me, self.body.entity.filter(|_| !scene), shown.friend.as_ref().map(|f| f.pos));
        }
    }
    fn tell_blasts(&mut self, now: f64, new: &[crate::signals::New], status: &Status) {
        self.signals.tell(now, new);
        if let (Some(p), Some(link)) = (self.signals.outgoing(now, None), line(&self.link, self.whose, status.connected)) {
            link.send(p);
        }
    }

    fn say_unseen(&mut self, now: f64, friend: Option<&State>) {
        let why = friend.and_then(|f| Some((f.name.clone(), self.body.why_unseen(now)?)));
        let Some((name, why)) = why else { return };
        if now - self.unseen_at > 45_000.0 {
            self.unseen_at = now;
            (self.log)(&format!("{name} isn't shown here: {why}; {}", self.body.doing));
            self.chat.say(&format!("{name} can't be shown here yet: {why}"), now);
        }
    }

    fn show_held(&mut self, now: f64) {
        let shoulder = self.body.entity.filter(|_| self.body.shown() && !self.body.moves.lies() && !self.vitals.is_down());
        let (crowd, walkers, hosting) = (&self.crowd, &self.walkers, self.hosting);
        self.load.run(now, shoulder, hosting, |id| if hosting { crowd.with_id(id) } else { walkers.with_id(id) });
        self.things.run(now, self.body.entity.filter(|_| self.body.shown()));
        let there = self.body.entity.filter(|e| game::alive(*e) && !game::dead(*e));
        let holds = there.filter(|e| self.set.share_things && self.body.shown() && !self.body.moves.untouchable() && !self.body.moves.lies() && !self.vitals.is_down() && !game::in_vehicle(*e));
        self.phone.run(now, holds, there);
    }

    fn swings_here(&mut self, now: f64, friend: Option<&State>) -> bool {
        let up = friend.is_some_and(|f| f.flags & (state::DEAD | state::IN_VEHICLE | state::JUMPING) == 0) && !self.vitals.is_down();
        let body = self.body.entity.filter(|_| up && self.body.shown() && !self.body.moves.untouchable() && !self.body.moves.lies());
        let (crowd, walkers, hosting) = (&self.crowd, &self.walkers, self.hosting);
        let (figures, me) = (&self.cars_of.figures, self.me_id);
        let swings = self.swings.run(now, body, |at| match at {
            At::You => game::player(),
            At::Person(id) => if hosting { crowd.with_id(id) } else { walkers.with_id(id) },
            At::Player(id) if id == me => game::player(),
            At::Player(id) => figures.get(&id).copied(),
        });
        if self.swings.stuck(now).is_some_and(|e| self.body.entity == Some(e)) {
            self.body.lost = true;
        }
        swings
    }

    fn wait(&mut self, now: f64, me: Entity, status: &Status) {
        crate::exact::unwant_all();
        self.run_race(now, me, status);
        self.own_ways(status);
    }

    fn run_race(&mut self, now: f64, me: Entity, status: &Status) {
        let who = crate::referee::Who::new(status, &self.set.name, |s| self.name_at(s));
        let ride = self.track.latest().filter(|_| self.friend_here()).and_then(|f| f.ride.as_ref());
        let friend_in = ride.and_then(|r| if r.yours { self.my_car_of(r) } else { self.friend_car.entity() });
        self.race.listens = !self.menu.open && !self.chat.typing();
        self.race.last_car = self.last_car;
        let (packets, said) = self.race.run(now, me, &who, friend_in);
        if let Some(link) = self.link.as_ref().filter(|_| status.connected) {
            packets.into_iter().for_each(|p| link.send(p));
        }
        said.into_iter().for_each(|s| self.chat.say(&s, now));
        for text in std::mem::take(&mut self.race.news) {
            self.chat.say(&text, now);
            self.say_for(10_000.0, &text);
        }
        self.race.trash.drain(..).for_each(|e| self.bin.add(e, true));
    }

    fn own_ways(&self, status: &Status) {
        crate::patch::full_speed(status.connected);
        if self.hosts_streets(status) {
            game::no_own_traffic();
        }
        if self.hosting && status.connected {
            if self.set.host_cars < 100 { game::traffic(f32::from(self.set.host_cars) / 100.0) }
            if self.set.host_people < 100 { game::people(f32::from(self.set.host_people) / 100.0) }
        }
    }

    fn paint_cars(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, friend: Option<&State>, status: &Status) {
        if !self.set.share_paint || !(status.connected || self.test) {
            self.friend_car.as_it_is();
            return;
        }
        // Each friend's paint has the looks of the cars they numbered. The first one's has all the others too.
        let theirs = |key: u16| match self.whose {
            Some(id) => cars::sides::is_from(key, id),
            None => !self.mates.keys().any(|id| cars::sides::is_from(key, *id)),
        };
        let street: Vec<paint::Copied> = self.fleet.copied().filter(|c| theirs(c.key)).collect();
        let copies: Vec<paint::Copied> = self.friend_car.copies(now).into_iter().chain(street).collect();
        let own = mine.is_none_or(|m| self.friend_car.entity() != Some(m.0) && self.cars_of.of.values().all(|e| *e != m.0));
        for p in self.paint.fit_theirs(now, &copies, &self.my.paint, own, &self.log) {
            match line(&self.link, self.whose, status.connected) {
                Some(link) => link.send(p),
                None => self.paint.hear(now, &p),
            }
        }
        let paint = &self.paint;
        self.friend_car.repaint(now, me, mine, friend.and_then(|f| f.ride.as_ref()), self.body.entity, paint.told_of(), &|e| paint.likeness(now, e));
    }

    fn share_damage(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, friend: Option<&State>, status: &Status) {
        let Some(f) = friend.filter(|_| self.stage >= CARS && status.connected) else {
            return self.damage.let_go();
        };
        let ride = f.ride.as_ref();
        let theirs = match ride {
            Some(r) if self.meant(r) == Meant::Mine => self.my_car_of(r).filter(|_| i32::from(r.seat) == DRIVER),
            _ => self.friend_car.entity(),
        };
        let theirs = theirs.filter(|e| game::alive(*e));
        let drives = ride.is_some_and(|r| i32::from(r.seat) == DRIVER);
        let mut traffic: Vec<(u16, Entity)> = if !self.set.share_traffic || !self.shares_streets() { Vec::new() } else if self.hosting { self.sender.shown().collect() } else { self.fleet.here() };
        let driving = mine.is_some_and(|m| m.1 == DRIVER);
        let left = self.last_car.filter(|e| mine.is_none() && !self.hosting && theirs != Some(*e) && traffic.iter().all(|t| t.1 != *e) && !self.friend_car.knows(*e) && game::alive(*e));
        let own = mine.filter(|_| driving).map(|m| m.0).or(left);
        traffic.retain(|t| Some(t.1) != own && Some(t.1) != theirs);
        let friend = theirs.filter(|e| Some(*e) != own).map(|car| damage::Friend { car, drives, vel: ride.map_or([0.0; 3], |r| r.vel) });
        let view = damage::View { now, me, hosting: self.leads(), mine: own, driving, friend, traffic };
        let packets = self.damage.run(&mut damage::Game { fires: true }, &view);
        if let Some(link) = line(&self.link, self.whose, true) {
            packets.into_iter().for_each(|p| link.send(p));
        }
    }

    fn check_cars(&mut self, now: f64, me: Entity, pos: [f32; 3]) {
        let Some((wheels, model)) = &mut self.check else { return };
        if self.bin.len() > 0 {
            return;
        }
        if let Some(e) = wheels.entity {
            *wheels = Wheels::default();
            self.bin.add(e, true);
            let n = cars::made();
            if n % 10 == 0 {
                self.say(&format!("Car check: {n} of {CHECK_CARS}"));
            }
            if n >= CHECK_CARS {
                self.check = None;
                self.set.cars_proven = true;
                self.save_settings();
                self.say("Car check passed: traffic has no limit now");
            }
            return;
        }
        let (s, c) = game::heading(me).sin_cos();
        wheels.make(now, *model, [pos[0] - s * 10.0, pos[1] + c * 10.0, pos[2] + 1.5], 0.0);
        if wheels.tries > 300 {
            self.check = None;
            self.say("Car check: the game makes no cars here");
        }
    }

    fn car_lights(&mut self, now: f64, mine: Option<(Entity, i32)>, seat: Option<(Entity, i32)>, _: &Status) {
        if let Some((car, DRIVER)) = seat
            && mine != Some((car, DRIVER))
        {
            self.signals.apply(now, car);
            if self.set.pedals {
                self.signals.held(now, car);
            }
        } else {
            self.signals.undriven(now);
        }
        self.signals.wail(now, false, &self.fleet.here());
        self.signals.wail(now, true, &self.cop_fleet.here());
    }

    fn share_doors(&mut self, now: f64, me: Entity, pos: [f32; 3], driving: bool, friend: Option<&State>, status: &Status) {
        let one = |id, s: &State| crate::doors::Player { id, at: s.pos, driving: s.flags & state::IN_VEHICLE != 0 };
        let friend = self.partner.zip(friend).map(|(id, f)| one(id, f));
        let others: Vec<_> = friend.into_iter().chain(self.mates_shown(now).iter().chain(&self.others.shown_as(now)).map(|(id, s)| one(*id, s))).collect();
        let packet = self.doors.run(now, me, pos, driving, &others, self.set.share_doors && status.connected);
        if let (Some(p), Some(link)) = (packet, &self.link) {
            link.send(p);
        }
    }

    fn extras(&mut self, now: f64, me: Entity, _: Option<&State>, status: &Status) {
        self.my.signals.put_out(now, me, false);
        let near = self.friends_at(now);
        if !near.is_empty() {
            self.my.signals.look_around(now, me, &near);
        }
        let new = self.my.signals.new_blasts();
        self.tell_blasts(now, &new, status);
        for id in self.mate_ids() {
            self.with(id, |a| a.tell_blasts(now, &new, status));
        }
    }

    fn loading_news(&mut self, now: f64, loading: Option<&Loading>) {
        let step = loading.map(|l| l.step.clone());
        if step == self.loading_step {
            return;
        }
        self.loading_hidden = false;
        if let Some(l) = loading {
            match &l.step {
                Step::Getting => self.chat.say(&format!("Loading {}'s story...", l.host), now),
                Step::Ready => {
                    self.chat.say(&format!("{}'s story is ready. Close the game with Alt+F4 and start it again", l.host), now);
                    self.saves_planned = saves::planned(&self.dir);
                }
                Step::Failed(why) => self.chat.say(&format!("Couldn't load {}'s story: {why}", l.host), now),
                Step::Checking => {}
            }
        }
        self.loading_step = step;
    }

    /// Before `rejoin_host`, which forgets that the friend's story is loaded.
    fn host_at_start(&mut self, now: f64, me: Option<Entity>, status: &Status) {
        let taken = self.link.is_some() || self.test || self.rejoin.is_some();
        if self.first_host.now(now, me.is_some() && !self.menu.open && !self.pause.on(now), taken) {
            if self.set.join_at_start && self.last_code.is_some() {
                self.act(Act::Rejoin, me, status);
                return self.chat.say("Joining your last game. F6 has the switch for this", now);
            }
            if !self.set.host_at_start { return }
            self.act(Act::Create, me, status);
            self.chat.say("You're hosting: friends can join with your code. F6 has it, and the switch for this", now);
        }
    }

    fn rejoin_host(&mut self, now: f64, in_world: bool) {
        let Some(host) = self.rejoin.clone().filter(|_| in_world && self.link.is_none() && !self.test) else { return };
        let Some(code) = self.last_code.clone() else {
            self.rejoin = None;
            return self.chat.say(&format!("You're in {host}'s story. Join with their code to play together"), now);
        };
        let at = *self.rejoin_at.get_or_insert(now + 5000.0);
        if now < at {
            return;
        }
        self.rejoin = None;
        self.go_online(Role::Join { code });
        self.chat.say(&format!("You're in {host}'s story. Joining their game again..."), now);
    }

    fn greet(&mut self, now: f64) {
        let name = self.track.latest().filter(|_| self.friend_here()).map(|f| f.name.clone());
        match (&self.joined, &name) {
            (None, Some(n)) => self.chat.say(&format!("{n} joined"), now),
            (Some(n), None) => {
                self.chat.say(&format!("{n} left"), now);
                self.story = Story::default();
                self.marks = Default::default();
            }
            _ => {}
        }
        self.joined = name;
        let theirs = self.track.latest().filter(|_| self.friend_here()).is_some_and(|f| f.flags & state::DEAD != 0);
        let mine = self.joined.is_some() && game::once("player", Entity::default(), game::player).is_some_and(|p| game::alive(p) && game::dead(p));
        let who = self.set.name.clone();
        // Theirs is told with who did it, see `Vitals::died`.
        if mine && !self.dead[0] && !who.is_empty() {
            self.chat.say(&format!("{who} died"), now);
        }
        self.dead = [mine, theirs];
    }

    /// Whether the player is on the way after a friend whose game moved them with `car`, or was moved with it by this
    /// game: it is left alone meanwhile.
    fn leaps(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, car: Entity, f: &State, r: &Ride) -> bool {
        let drives = mine == Some((car, DRIVER));
        let inside = mine.is_some_and(|m| m.0 == car) && drives != (i32::from(r.seat) == DRIVER) && !cars::air::flies(car);
        let place = game::position(car);
        let off = distance(place, r.pos);
        if !inside {
            self.leap.with = self.leap.with.filter(|w| w.0 != car);
            return false;
        }
        let own = self.leap.own;
        match self.leap.look(now, car, place, r.pos, distance(r.vel, [0.0; 3]).max(game::speed(car)), drives) {
            Moved::No => return false,
            Moved::Wait => return true,
            Moved::Own => {
                if own.is_none() {
                    (self.log)(&format!("seats: this game moved the player {off:.0} m with the vehicle, it stays there"));
                }
                return true;
            }
            Moved::Theirs if !travel::somewhere(f.pos) => return off > LEAPT,
            Moved::Theirs => {}
        }
        // Out of a race or a mission of this game nobody is taken: that would end it. What runs is looked up only now and
        // then, and may be read wrong for a moment, so it has to last.
        let bound = off > LEAPT && (self.race.on() || crate::missions::why().is_some());
        if bound && self.leap.bound.is_none() {
            // Nobody drives it any more.
            cars::halt(car);
        }
        self.leap.bound = if bound { self.leap.bound.or(Some(now)) } else { None };
        let bound = self.leap.bound.is_some_and(|b| now - b > 3000.0);
        // Nobody can go after them: the friend's copy is made anew where they are, and this one stays with the player.
        if off > LEAPT && (game::teleport_off() || self.leap.holds(car) || bound) && self.friend_car.entity() == Some(car) {
            (self.log)(&format!("seats: the friend's game moved them {off:.0} m, the player can't go after them and keeps this vehicle"));
            self.friend_car.part();
            return true;
        }
        if game::teleport_off() || self.leap.holds(car) || self.race.placing() || self.leap.bound.is_some() || self.trip.is_some() || self.boarding.is_some() || self.pause.on(now) {
            return off > LEAPT;
        }
        (self.log)(&format!("seats: the friend's game moved them {off:.0} m, the player goes after them"));
        let own = drives && (self.friend_car.entity() != Some(car) || self.meant(r) == Meant::Mine || self.my_car_of(r) == Some(car));
        self.leap.out = Some(Out { car, own, since: now, next: now + 250.0 });
        cars::halt(car);
        game::get_out_now(me);
        true
    }

    /// The player gets out and goes after them. Whatever the friend sits in by now, or if they got out: they are there.
    fn goes_after(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, f: &State) -> bool {
        let Some(out) = self.leap.out else { return false };
        if game::dead(me) || self.race.placing() {
            self.leap = Leap { barred: now + 10_000.0, ..Leap::default() };
            return false;
        }
        let ride = f.ride.as_ref();
        let off = distance(game::position(out.car), ride.map_or(f.pos, |r| r.pos));
        if now - out.since > 3000.0 || mine.is_some_and(|m| m.0 != out.car || off <= 30.0) {
            (self.log)(&format!("seats: not after them: {off:.0} m off, still in it: {}", mine.is_some()));
            self.leap.gave_up(now, out.car, off > 30.0 && mine.is_some_and(|m| m.0 == out.car));
            return false;
        }
        if mine.is_some() || game::entering(me).is_some() {
            if mine.is_some() {
                cars::halt(out.car);
            }
            if now >= out.next {
                self.leap.out = Some(Out { next: now + 250.0, ..out });
                game::get_out_now(me);
            }
            return true;
        }
        let here = game::position(me);
        // The player's own vehicle goes first: next to the player, once they are there, nothing is put anywhere.
        let own = out.own && ride.is_some_and(|r| self.meant(r) == Meant::Mine && travel::somewhere(r.pos));
        if own && now - out.since < 1500.0 && !ride.is_some_and(|r| cars::send(out.car, r.pos, r.rot)) {
            return true;
        }
        if self.trip.is_none() && let Some(trip) = Trip::along(now, me, here, f.pos) {
            (self.log)(&format!("seats: out after {:.0} ms, {:.0} m to go", now - out.since, distance(here, f.pos)));
            (self.trip, self.trip_to, self.hold) = (Some(trip), self.whose, None);
            self.leap = Leap { barred: now + 5000.0, fetch: own.then_some((out.car, now + 20_000.0)), ..Leap::default() };
            if self.friend_car.entity() == Some(out.car) {
                self.friend_car.part();
            }
        }
        true
    }

    fn friend_ride(&mut self, now: f64, me: Entity, mine: Option<(Entity, i32)>, f: &State) -> Option<(Entity, i32)> {
        if !f.ride.as_ref().is_some_and(|r| self.meant(r) == Meant::Mine) {
            self.has_mine = None;
        }
        if self.goes_after(now, me, mine, f) {
            return None;
        }
        if f.ride.is_none() {
            self.leap.on_foot(now, f.pos);
        }
        let r = f.ride.as_ref().filter(|r| !game::train_model(r.model))?;
        if let Some(m) = mine.filter(|m| m.1 == i32::from(r.seat) && self.contest.is(*m) && self.one_car(r, m.0, true)) {
            return Some(m);
        }
        if self.meant(r) == Meant::Mine && let Some(car) = self.my_car_of(r) {
            self.has_mine = Some(car);
            self.friend_car.was_really(now, car);
            let seat = i32::from(r.seat);
            if self.leaps(now, me, mine, car, f, r) {
                return None;
            }
            // They sit in it beside an empty seat, where their game took it: it stays with them until the player is back in.
            let fetched = self.leap.fetch.is_some_and(|(e, until)| e == car && now < until) && mine.is_none_or(|m| m.0 != car)
                && game::entering(me).is_none() && game::in_seat(car, DRIVER).is_none();
            if seat == DRIVER && mine != Some((car, DRIVER)) || fetched {
                cars::set_off(car, r.vel, me);
                drive(car, r.pos, r.rot, r.vel);
            }
            return Some((car, seat));
        }
        if r.id == 0 && let Some((e, seat)) = mine
            && seat != i32::from(r.seat) && game::model(e) == r.model && distance(game::position(e), r.pos) < 6.0
            && self.leaving.iter_mut().fold(false, |had, m| m.friend_car_mut().left_here(e) || had)
        {
            self.friend_car.has_left(e);
        }
        let near = if cars::sides::owner_of(r.id).is_some() { 6.0 } else if self.fleet.has_number(r.id) || self.cop_fleet.has_number(r.id) { 0.0 } else { (2.2 + distance(r.vel, [0.0; 3]) * 0.1).min(3.5) };
        let sat_in = |e: &Entity| mine.is_some_and(|m| m.1 != i32::from(r.seat)) && game::model(*e) == r.model && distance(game::position(*e), r.pos) < near && !self.knows_car(*e);
        let mine_by_number = self.my_numbered(r.id).or_else(|| mine.map(|m| m.0).filter(sat_in)).filter(|e| !self.leap.keeps(*e, mine, r.pos));
        let real = mine_by_number;
        let who = self.whose.or(self.partner).unwrap_or(HOST_ID);
        let mut own = std::mem::take(&mut self.friend_car);
        let seated = cars::one_car(now, who, r, &mut own, self.others_cars().into_iter(), real);
        self.friend_car = own;
        match seated {
            cars::Seated::With(car) => return Some((car, i32::from(r.seat))),
            cars::Seated::Wait => return None,
            cars::Seated::Own => {}
        }
        // Before one is taken from the street for them: it would be nobody's then, and stay for good.
        if let Some(car) = self.friend_car.entity().filter(|e| game::alive(*e)) && self.leaps(now, me, mine, car, f, r) {
            return None;
        }
        let police = cars::sides::of_police(r.id) && self.cop_fleet.model_of(r.id) == Some(r.model);
        if mine_by_number.is_none() && (!self.hosting && self.fleet.making(r.id) || police && self.cop_fleet.making(r.id)) {
            return None;
        }
        let real = match r.id {
            _ if mine_by_number.is_some() => mine_by_number.map(|e| (e, false)),
            0 => None,
            id if police => self.cop_fleet.take(id, &mut self.bin).map(|e| (e, true)),
            _ if self.hosting => None,
            id if self.fleet.model_of(id) != Some(r.model) => None,
            id => self.fleet.take(id, &mut self.bin).map(|e| (e, true)),
        }
        .filter(|r| game::alive(r.0));
        if let Some((car, DRIVER)) = mine.filter(|_| i32::from(r.seat) == DRIVER)
            && self.friend_car.entity() == Some(car)
            && real.is_none_or(|r| r.0 != car)
            && distance(game::position(car), r.pos) > 40.0
        {
            self.friend_car.part();
        }
        self.friend_car.whole = f.flags & state::DEAD == 0;
        let sits = self.friend_car.run(now, me, mine, r, real, &self.bin);
        self.friend_car.claim(&mut self.fleet, &mut self.bin);
        self.friend_car.claim(&mut self.cop_fleet, &mut self.bin);
        sits
    }

    fn keep_used(&mut self, mine: Option<(Entity, i32)>) {
        let copy = |e: Entity| self.fleet.has(e) || self.cop_fleet.has(e) || self.players_cars().into_iter().any(|c| c.made(e)) || self.tow.knows(e);
        let mut used = self.used.clone();
        if let Some((car, _)) = mine.filter(|m| used.first() != Some(&m.0) && !copy(m.0) && !game::train_model(game::model(m.0))) {
            used.retain(|e| *e != car);
            used.insert(0, car);
            used.truncate(MOST_USED);
        }
        used.retain(|e| game::alive(*e) && !game::dead(*e) && !copy(*e));
        self.used = used;
    }

    fn measure(&mut self, now: f64, friend: Option<&State>) {
        self.gaps.iter_mut().for_each(|g| g.roll(now));
        if now - self.gaps_at < 200.0 || !crate::turns::may(crate::turns::Job::Gaps) {
            return;
        }
        self.gaps_at = now;
        if let (Some(e), Some(f)) = (self.body.entity.filter(|e| self.body.shown() && game::alive(*e)), friend)
            && f.flags & state::IN_VEHICLE == 0
        {
            let which = if f.vel[0].hypot(f.vel[1]) > 0.3 { 0 } else { 1 };
            self.gaps[which].add(now, distance(game::position(e), f.pos));
        }
        if let (Some(e), Some(r)) = (self.friend_car.entity().filter(|e| game::alive(*e)), friend.and_then(|f| f.ride.as_ref())) {
            self.gaps[2].add(now, distance(game::position(e), r.pos));
        }
        for (moving, off) in self.fleet.gaps(now) {
            self.gaps[if moving { 3 } else { 4 }].add(now, off);
        }
        for off in self.walkers.gaps() {
            self.gaps[5].add(now, off);
        }
    }

    fn debug_lines(&self, s: &Status) -> Vec<String> {
        let now = self.now();
        let link = if self.link.is_none() { "off" } else if s.connected { "connected" } else { "waiting" };
        let ping = s.ping_ms.map_or("-".into(), |p| format!("{p} ms"));
        let mut v = vec![
            format!("Duomp {}  link version {}", env!("CARGO_PKG_VERSION"), state::VERSION),
            format!("link: {link} {} ping {ping}", s.route),
            format!("lobby: me {} of {} {:?}, friend {:?}, passed on {} refused {}; {}", s.me, s.players.len(), s.players.iter().map(|p| p.id).collect::<Vec<_>>(), self.partner, s.relayed, s.refused, self.others.line()),
            format!("mod time {}, frames {} in {} rounds, {} in the physics, {} ran into it, {}", spent::line(), FRAMES.load(Relaxed), ROUNDS.load(Relaxed), game::BUSY.load(Relaxed), OVERLAPS.load(Relaxed), crate::patch::step::line()),
        ];
        if self.share_outfits { v.push(self.outfits.status(now)); }
        if let Some((_, p)) = self.last {
            v.push(format!("me {:.1} {:.1} {:.1}  speed {:.1}", p[0], p[1], p[2], self.vel[0].hypot(self.vel[1])));
        }
        if let Some(f) = self.track.latest() {
            let ago = now - self.heard_at;
            v.push(format!("motion: delay {:.0} ms, ahead {:.0} ms for a way of {:.0}, stale {}, rejected {}", self.track.delay(), self.track.lead(), self.track.trip, self.track.stale(now), self.track.rejected));
            v.push(format!("friend {:.1} {:.1} {:.1}  heard {ago:.0} ms ago  flags {}", f.pos[0], f.pos[1], f.pos[2], f.flags));
            v.push(format!("friend model {:016X}", f.model));
        }
        v.push(self.body.feedback.line());
        v.push(self.body.feet.line());
        v.push(format!("body: {}  tries {}  jumps {}", self.body.doing, self.body.tries, self.body.jumps));
        v.push(format!("actions: {}  my head {:.2}", self.body.moves.doing, self.reader.tall()));
        let (made, known) = self.fleet.count();
        let car = if self.friend_car.entity().is_some() { "there" } else { "none" };
        v.push(format!("friend's car: {car}  tries {}", self.friend_car.tries()));
        v.push(format!("traffic: sent {} ({} moving)  made {made} of {known}  own put away {}  bin {}", self.sender.sent, self.sender.moving, self.own_cars.away().len(), self.bin.len()));
        v.push(format!("cars: {}", self.fleet.line()));
        v.push(format!("unfinished: {}", crate::world::line()));
        v.push(crate::patch::line());
        v.push(self.unpaused.line());
        v.push(crate::world::pools_line());
        #[cfg(feature = "dev")]
        v.push(format!("chain: {}", crate::dev::chain_line()));
        v.push(format!("moved at once, waited, given up: {:?}", game::WAITS.each_ref().map(|w| w.load(Relaxed))));
        v.push(format!("script cars {}", crate::world::script_cars().map_or("?".into(), |n| n.to_string())));
        #[cfg(feature = "dev")]
        v.push(crate::dev::count_line());
        #[cfg(feature = "dev")]
        if let Some(e) = self.friend_car.entity() {
            let b = self.body.entity.map_or("none".into(), |b| format!("in a vehicle {} still {} {}", game::in_vehicle(b), game::still(b), crate::world::moves_line(b)));
            v.push(format!("their car still {} physics at work {} asleep {} moves {}; body {b}", game::still(e), crate::world::physics_at_work(), game::asleep(e), crate::world::moves_line(e)));
        }
        let (walkers, heard) = self.walkers.count();
        let (a, left, (lie, story)) = (self.crowd.acts, self.crowd.left_out, self.walkers.stay());
        v.push(format!("people: sent {}  made {walkers} of {heard}  cars made in all {}  actions sent up {} down {} dead {} spot {} cower {} hands up {} flee {} fight {} fight friend {}  friend's hits done {} ({})  given {}  left out: in vehicles {} animals {} too many {}  bodies told {} here {}  own of the story {}", self.crowd.sent, cars::made(), a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], a[8], self.crowd.hurt, self.crowd.last_hit, people::ORDERS.load(std::sync::atomic::Ordering::Relaxed), left[0], left[1], left[2], self.crowd.bodies, lie, story));
        let (cw, ch) = self.cop_walkers.count();
        v.push(format!("police: my stars {}, theirs {}  sent on foot {} cars {}  theirs shown on foot {cw} of {ch}, cars {}  accomplice/together {}  shared {}", self.stars.0, self.their_stars, self.cops.0.sent, self.cops.1.sent, self.cop_fleet.here().len(), self.wanted.made, self.set.share_stars && !self.set.no_police));
        v.extend(self.ambience.status(now));
        v.push(self.poses.line());
        v.push(self.phone.line());
        v.push(self.icons.line());
        v.extend([self.arms.line(), self.paint.line(), self.signals.status(), self.doors.status(), self.damage.status(now), self.vitals.status(), self.weather.status(), self.map.status()]);
        let g = |i: usize| self.gaps[i].line();
        let here = game::player().map_or([0.0; 3], game::position);
        let own_near = game::vehicles().into_iter().filter(|e| distance(cars::lately(*e), here) < 150.0 && !self.fleet.has(*e) && !self.cop_fleet.has(*e)).count();
        v.push(format!("metres off, mean/worst: walking {}  standing {}  their car {}  traffic {}  parked {}  people {}  exact {} snaps {} nudges {} mirrored {} missed {}  cars placed {} smoothed {} waited {} near {} in contact {}   own cars near {} (own traffic {})", g(0), g(1), g(2), g(3), g(4), g(5), self.body.exact.is_some(), self.body.snaps, self.body.nudges, crate::exact::PLACED.load(Relaxed), crate::exact::MISSED.load(Relaxed), cars::PLACED.load(Relaxed), cars::SMOOTHED.load(Relaxed), cars::WAITED.load(Relaxed), cars::NEAR.load(Relaxed), cars::CONTACT_PUSHED.load(Relaxed), own_near, if self.hosting || !self.together { "on" } else { "off" }));
        if let (Some(e), Some(f)) = (self.body.entity.filter(|e| game::alive(*e)), self.track.at(now)) {
            v.push(format!("body off by {:.2} m", distance(game::position(e), f.pos)));
        }
        v
    }

    fn draw(&self, status: &Status) {
        let note = if self.now() < self.note.0 { self.note.1.as_str() } else { "" };
        if self.menu.open {
            game::hold_controls();
            let line = match &self.link {
                Some(_) if status.connected => format!("{} ({}{}){}", status.text, status.route, status.ping_ms.map(|p| format!(", {p} ms")).unwrap_or_default(),
                    if status.players.len() > 2 { format!(", {} of 6 playing", status.players.len()) } else { String::new() }),
                Some(_) => status.text.clone(),
                None if self.test => "Test friend is on".into(),
                None => "Not online".into(),
            };
            self.menu.draw(&items(&self.facts(status)), &line, note);
        } else if !note.is_empty() {
            notice(note, 0.064, WHITE);
        } else if let Some(hint) = self.race.tracks.hint().filter(|_| !self.race.on()) {
            notice(&hint, 0.064, 0xFFD2_3CFF);
        } else if let Some(hint) = self.ambience.hint(self.now()) {
            notice(&hint, 0.064, WHITE);
        }
        if let Some((text, colour)) = self.race.flash(self.now()) {
            notice_in(text, 0.104, colour, colour);
        }
        let silent = self.now() - self.heard_at;
        if let Some(n) = self.joined.as_ref().filter(|_| silent > 1500.0 && !self.test) {
            let secs = silent / 1000.0;
            match self.friend_waits() {
                true if self.set.tell_paused => notice(&format!("{n} is paused  {secs:.0} s"), 0.024, 0x8FB8_FFFF),
                false if self.set.tell_line => notice(&format!("{n}: no connection  {secs:.0} s"), 0.024, 0xE8B8_48FF),
                _ => {}
            }
        }
        self.race.draw(self.now(), self.menu.open);
        if self.set.debug {
            let lines = self.debug_lines(status);
            game::rect(0.67, 0.12, 0.31, 0.02 + 0.024 * lines.len() as f32, 0x0000_00B0);
            for (i, l) in lines.iter().enumerate() {
                game::text(l, 0.97, 0.13 + 0.024 * i as f32, 0.28, 0xD8FF_D8FF, Align::Right);
            }
        }
    }
}

const WHITE: u32 = 0xFFFF_FFFF;

/// One line at the top of the screen, on a dark strip as wide as it is, with the colour of its kind along the left edge.
fn notice(text: &str, y: f32, colour: u32) {
    notice_in(text, y, colour, WHITE);
}
/// The same with its words in a colour of their own.
fn notice_in(text: &str, y: f32, colour: u32, words: u32) {
    const SCALE: f32 = 0.3;
    let wide = crate::chat::wide(text, SCALE, crate::chat::aspect()) + 0.02;
    let left = 0.5 - wide / 2.0;
    game::rect(left, y, wide, 0.032, 0x1210_18C8);
    game::rect(left, y, 0.002, 0.032, colour);
    game::text(text, 0.5, y + 0.005, SCALE, words, Align::Centre);
}

const ENTER: u32 = 0x0D;
const F2: u32 = 0x71;
const F3: u32 = 0x72;

#[derive(Default)]
struct Slow {
    since: Option<f64>,
    told: bool,
}

impl Slow {
    const PING: u32 = 250;

    fn due(&mut self, now: f64, ping: Option<u32>) -> bool {
        match ping {
            Some(p) if p >= Self::PING => {
                let due = !self.told && now - *self.since.get_or_insert(now) >= 8000.0;
                self.told |= due;
                due
            }
            Some(p) if p < Self::PING / 2 => {
                *self = Slow::default();
                false
            }
            _ => {
                self.since = None;
                false
            }
        }
    }
}

fn draw_loading(l: &Loading) {
    if matches!(l.step, Step::Getting | Step::Checking) {
        game::hold_controls();
    }
    game::rect(0.0, 0.0, 1.0, 1.0, 0x0000_00D8);
    game::text(&format!("Loading {}'s story", l.host), 0.5, 0.36, 0.7, 0xFFFF_FFFF, Align::Centre);
    let part = if l.size == 0 { 0.0 } else { l.got as f32 / l.size as f32 };
    game::rect(0.3, 0.46, 0.4, 0.022, 0x3A36_44FF);
    game::rect(0.3, 0.46, 0.4 * part.clamp(0.0, 1.0), 0.022, 0xFF5F_A2FF);
    let (kb, of) = (l.got.div_ceil(1024), l.size.div_ceil(1024));
    let lines: Vec<String> = match &l.step {
        Step::Getting => vec![format!("Getting their save: {kb} of {of} kB"), "Your own saves are kept".into()],
        Step::Checking => vec!["Checking the save...".into()],
        Step::Ready => vec![
            format!("Close the game with Alt+F4 and start it again: you'll load into {}'s story", l.host),
            "Then load the newest story save. Duomp joins them again by itself".into(),
            "Your own saves are kept: F6, Put my own saves back".into(),
        ],
        Step::Failed(why) => vec![format!("Couldn't get it: {why}"), "Nothing was changed. It tries again when you join again".into()],
    };
    for (i, line) in lines.iter().enumerate() {
        game::text(line, 0.5, 0.51 + 0.034 * i as f32, 0.38, 0xE8E4_F0FF, Align::Centre);
    }
    game::text("Enter hides this", 0.5, 0.66, 0.3, 0x9A96_A2FF, Align::Centre);
}

#[derive(Debug, PartialEq)]
enum Side {
    Left,
    Right,
}

fn side(me: [f32; 3], view: [f32; 3], them: [f32; 3]) -> Side {
    let (a, b) = ([view[0] - me[0], view[1] - me[1]], [them[0] - me[0], them[1] - me[1]]);
    if a[0] * b[1] - a[1] * b[0] > 0.0 { Side::Left } else { Side::Right }
}

fn place_tag(what: &str, at: [f32; 3], me: [f32; 3], colour: u32) {
    if crate::unpaused::page_up() {
        return;
    }
    let far = distance(at, me);
    let (tag, x, y, align) = match (game::on_screen(at), moves::looking()) {
        (Some((x, y)), _) => (format!("{what}  {far:.0} m"), x, y - 0.062, Align::Centre),
        (None, Some(view)) => match side(me, view, at) {
            Side::Left => (format!("<  {what}  {far:.0} m"), 0.02, 0.5, Align::Left),
            Side::Right => (format!("{what}  {far:.0} m  >"), 0.98, 0.5, Align::Right),
        },
        _ => return,
    };
    if align as u64 == Align::Centre as u64 {
        game::rect(x - 0.0025, y + 0.032, 0.005, 0.03, 0x0000_00C0);
        game::rect(x - 0.0015, y + 0.0335, 0.003, 0.027, colour);
    }
    game::text(&tag, x + 0.001, y + 0.0015, 0.42, 0x0000_00E0, align);
    game::text(&tag, x, y, 0.42, colour, align);
}

fn name_tag(f: &State, me: [f32; 3], (at, alpha): ([f32; 3], f32), speaks: bool) {
    if crate::unpaused::page_up() {
        return;
    }
    let far = distance(f.pos, me);
    let Some((x, y)) = game::on_screen([at[0], at[1], at[2] + 1.15]) else {
        if far > 8.0
            && let Some(view) = moves::looking()
        {
            let (tag, x, align) = match side(me, view, f.pos) {
                Side::Left => (format!("<  {}  {far:.0} m", f.name), 0.02, Align::Left),
                Side::Right => (format!("{}  {far:.0} m  >", f.name), 0.98, Align::Right),
            };
            game::text(&tag, x + 0.001, 0.4615, 0.34, 0x0000_00C0, align);
            game::text(&tag, x, 0.46, 0.34, 0xFFB3_D1FF, align);
        }
        return;
    };
    let what = if f.flags & state::DEAD != 0 {
        " - down"
    } else if !speaks && f.flags & state::IN_VEHICLE != 0 {
        " - driving"
    } else if speaks {
        " - talking"
    } else {
        ""
    };
    if alpha <= 0.03 {
        return;
    }
    let tag = if far > 30.0 { format!("{}{what}  {far:.0} m", f.name) } else { format!("{}{what}", f.name) };
    game::text(&tag, x + 0.001, y + 0.0015, 0.32, crate::tags::faded(0x0000_00C0, alpha), Align::Centre);
    game::text(&tag, x, y, 0.32, crate::tags::faded(0xFFB3_D1FF, alpha), Align::Centre);
}

#[cfg(target_os = "linux")]
use crate::linux::clipboard::{get as clipboard, set as set_clipboard};

#[cfg(windows)]
fn clipboard() -> Option<String> {
    // SAFETY: the clipboard's text is read within its own size while it is open and locked.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let h = GetClipboardData(UNICODE_TEXT);
        let p = if h.is_null() { std::ptr::null_mut() } else { GlobalLock(h) } as *const u16;
        let text = (!p.is_null()).then(|| {
            let all = std::slice::from_raw_parts(p, (GlobalSize(h) / 2).min(4096));
            let text = String::from_utf16_lossy(all.split(|c| *c == 0).next().unwrap_or(&[]));
            GlobalUnlock(h);
            text
        });
        CloseClipboard();
        text
    }
}

#[cfg(windows)]
fn set_clipboard(text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: a fresh block of the text's size, filled before Windows takes it over.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
        let p = if h.is_null() { std::ptr::null_mut() } else { GlobalLock(h) } as *mut u16;
        let mut ok = !p.is_null();
        if ok {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
            GlobalUnlock(h);
            ok = !SetClipboardData(UNICODE_TEXT, h).is_null();
        }
        CloseClipboard();
        ok
    }
}

unsafe extern "C" fn on_key(vk: u32, down: i32, _: *mut c_void) {
    if let Some(p) = crate::menu::meant(vk).and_then(|vk| Press::read(vk, down != 0)) {
        #[cfg(target_os = "linux")]
        if crate::linux::typed::instead_of(&p) {
            return;
        }
        press(p);
    }
}

pub fn press(p: Press) {
    if let Ok(mut keys) = KEYS.lock()
        && keys.len() < 64
    {
        keys.push_back(p);
    }
}

static STOPPED: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn on_tick(_: *mut c_void) {
    let Ok(mut app) = APP.try_lock() else { return };
    let Some(a) = app.as_mut() else {
        if !crate::world::physics_at_work() {
            let _ = catch_unwind(|| travel::let_go(false));
        }
        if STOPPED.load(Relaxed) {
            let _ = catch_unwind(|| {
                if game::new_frame() {
                    game::text(concat!("Duomp ", env!("CARGO_PKG_VERSION"), " stopped because of an error. Restart the game to play together again."), 0.5, 0.04, 0.35, 0xFFB0_40FF, game::Align::Centre);
                }
            });
        }
        return;
    };
    // SAFETY: a plain question.
    game::ROUNDS.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, Relaxed);
    let round = AssertUnwindSafe(|| {
        ROUNDS.fetch_add(1, Relaxed);
        #[cfg(feature = "dev")]
        crate::dev::sample();
        spent::on(Part::Rest);
        if game::new_frame() {
            if let Some(line) = spent::next() {
                (a.log)(&line);
            }
            FRAMES.fetch_add(1, Relaxed);
            a.tick();
            OVERLAPS.fetch_add(crate::world::physics_at_work().into(), Relaxed);
        } else if !crate::world::physics_at_work() {
            let now = a.now();
            spent::on(Part::Cars);
            if !a.bin.is_empty() && !a.pause.on(now) {
                a.bin.empty(now);
            }
        }
        if !crate::world::physics_at_work() && !a.pause.on(a.now()) {
            spent::on(Part::Rest);
            game::held_calls();
            game::make_asked();
            crate::arms::put_away();
            spent::on(Part::Others);
            #[cfg(any(windows, target_os = "linux"))]
            crate::exact::place_wanted();
            spent::on(Part::Cars);
            cars::place_wanted();
        }
        spent::end();
        #[cfg(target_os = "linux")]
        KEEPS.store(a.menu.open || a.chat.typing(), Relaxed);
        #[cfg(target_os = "linux")]
        TYPES.store(a.chat.typing(), Relaxed);
    });
    if let Err(e) = catch_unwind(round) {
        let why = e.downcast_ref::<String>().map(String::as_str).or(e.downcast_ref::<&str>().copied()).unwrap_or("unknown");
        (a.log)(&format!("stopped by an error: {why}"));
        let _ = catch_unwind(AssertUnwindSafe(|| {
            crate::unpaused::off();
            crate::patch::full_speed(false);
            crate::patch::no_friends();
            crate::exact::unwant_all();
            game::limits(0.0, false, false);
            game::no_lorries(0.0, false);
            travel::let_go(true);
        }));
        let _ = catch_unwind(AssertUnwindSafe(|| {
            a.safe_again();
            if let Some(me) = game::player().filter(|_| a.set.no_police) { game::no_police(me, false) }
        }));
        let old = app.take();
        STOPPED.store(true, Relaxed);
        let _ = catch_unwind(AssertUnwindSafe(move || drop(old)));
    }
}

/// Linux: gets everything ready as the mod is loaded, before any of the game runs. `dir` is for Duomp's own files.
#[cfg(target_os = "linux")]
pub fn begin(dir: PathBuf) {
    crate::linux::saves_at_start(&dir);
    let app = App::new(dir);
    let log = app.log.clone();
    let _ = game::LOG.set(log.clone());
    if let Some(on) = crate::wine::line() {
        log(&on);
    }
    if app.set.guards {
        crate::patch::start(&log);
        if app.set.run_in_menus {
            crate::unpaused::start(&log);
        }
    } else {
        log("guards: switched off in online.ini");
    }
    *APP.lock().unwrap() = Some(app);
}

/// Linux: the game is there, on its script's thread.
///
/// # Safety
/// `api` is a whole table that stays.
#[cfg(target_os = "linux")]
pub unsafe fn meet(api: *const Api) -> Result<(), String> {
    // SAFETY: by the caller.
    unsafe { game::start(api, on_tick, on_key) }
}

/// Linux: the round of a script that may own things, between Duomp's own rounds.
#[cfg(target_os = "linux")]
pub fn between() {
    let Ok(mut app) = APP.try_lock() else { return };
    let Some(a) = app.as_mut() else { return };
    // SAFETY: a plain question.
    game::ROUNDS.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, Relaxed);
    let now = a.now();
    if crate::world::physics_at_work() || a.pause.on(now) {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !a.bin.is_empty() {
            a.bin.empty(now);
        }
        game::make_asked();
    }));
}

/// Linux: whether the menu or the chat has the keyboard, so that the game doesn't get the keys too.
#[cfg(target_os = "linux")]
static KEEPS: AtomicBool = AtomicBool::new(false);
/// Linux: whether the chat is open.
#[cfg(target_os = "linux")]
static TYPES: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "linux")]
pub fn types() -> bool {
    TYPES.load(Relaxed)
}
#[cfg(target_os = "linux")]
pub fn keeps_keys() -> bool {
    KEEPS.load(Relaxed)
}

#[cfg(target_os = "linux")]
pub fn end() {
    let old = APP.try_lock().ok().and_then(|mut a| a.take());
    drop(old);
}

/// Called by the script hook once it has loaded this file. Nonzero means "leave me out".
///
/// # Safety
/// `api` is the script hook's function table.
#[cfg(windows)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shvi_plugin_load(api: *const Api) -> i32 {
    // The game has ways into this file from here on, so it must never be let go, also when it can't start after all.
    #[cfg(windows)]
    crate::boot::stay();
    let Some(dir) = crate::boot::this_file().and_then(|f| f.ancestors().nth(3).map(Path::to_path_buf)) else { return -1 };
    let app = App::new(dir);
    let log = app.log.clone();
    let _ = game::LOG.set(app.log.clone());
    if let Some(on) = crate::wine::line() {
        log(&on);
    }
    if app.set.guards {
        crate::patch::start(&log);
        if app.set.run_in_menus {
            crate::unpaused::start(&log);
        }
    } else {
        log("guards: switched off in online.ini");
    }
    game::watch_faults();
    *APP.lock().unwrap() = Some(app);
    // SAFETY: the hook's table.
    match unsafe { game::start(api, on_tick, on_key) } {
        Ok(()) => {
            log("ready: F6 opens the menu");
            game::log("Duomp ready: F6 opens the menu");
            0
        }
        Err(e) => {
            log(&format!("not started: {e}"));
            -1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_friend_who_is_moved_is_followed_and_one_who_drives_on_is_not() {
        let car = Entity { lo: 7, hi: 0 };
        struct L(Leap);
        impl L {
            /// The vehicle stays where it is here, the friend has it so far off.
            fn look(&mut self, now: f64, car: Entity, off: f32, speed: f32) -> bool {
                let m = self.0.look(now, car, [5.0, 0.0, 0.0], [5.0 + off, 0.0, 0.0], speed, false);
                assert_ne!(m, Moved::Own);
                m == Moved::Theirs
            }
        }
        let with = |speed: f32| {
            let mut l = L(Leap::default());
            assert!(!l.look(0.0, car, 3.0, speed));
            l
        };
        // Moved by their game, standing or driving.
        assert!(with(0.0).look(20.0, car, 900.0, 0.0) && with(25.0).look(20.0, car, 90.0, 25.0));
        // One that never was with them isn't left for that.
        assert!(!L(Leap::default()).look(20.0, car, 900.0, 0.0));
        // Fast, and a little behind as ever.
        assert!(!with(60.0).look(20.0, car, 55.0, 60.0));
        // Three seconds without a word at 30 m/s: they drove on. The vehicle has a moment to be put after them.
        let mut l = with(30.0);
        assert!(!l.look(3000.0, car, 90.0, 30.0) && !l.look(4000.0, car, 60.0, 30.0));
        assert!(!l.look(4100.0, car, 4.0, 30.0) && !l.look(9000.0, car, 60.0, 30.0));
        // It stays behind although it was put after them again and again.
        assert!(l.look(10_600.0, car, 60.0, 30.0));
        // Not once more right after it didn't work.
        l.0.barred = 20_000.0;
        assert_eq!(l.0.look(12_000.0, car, [5.0, 0.0, 0.0], [905.0, 0.0, 0.0], 0.0, false), Moved::Wait);
        assert!(!l.look(12_100.0, car, 50.0, 0.0) && l.look(20_000.0, car, 900.0, 0.0));
        // Another vehicle starts anew.
        assert!(!l.look(20_100.0, Entity { lo: 8, hi: 0 }, 900.0, 0.0));
    }

    #[test]
    fn both_sides_begin_their_sums_anew_or_neither_does() {
        let seat = |id: Id, serial: u16| Seat { id, serial };
        let (mut host, mut guest) = (std::collections::BTreeMap::new(), std::collections::BTreeMap::new());
        let mut both = |seats: &[Seat]| {
            let mine = |me: Id| seats.iter().find(|s| s.id == me).map_or(0, |s| s.serial);
            (new_lines(&mut host, seats, 0, mine(0)).iter().any(|n| n.0 == 1), new_lines(&mut guest, seats, 1, mine(1)).iter().any(|n| n.0 == 0))
        };
        assert_eq!(both(&[seat(0, 0), seat(1, 40)]), (true, true));
        assert_eq!(both(&[seat(0, 0), seat(1, 40)]), (false, false));
        // A third one comes and goes: nothing changes between these two.
        assert_eq!(both(&[seat(0, 0), seat(1, 40), seat(2, 41)]), (false, false));
        // The line broke, and the guest is in again.
        assert_eq!(both(&[seat(0, 0), seat(1, 42)]), (true, true));
        // The guest saw nobody for a moment, and is the same one still.
        assert!(new_lines(&mut guest, &[], 1, 0).is_empty());
        assert!(new_lines(&mut guest, &[seat(0, 0), seat(1, 42)], 1, 42).is_empty());
        // Whether it is still the same game there: joined again, or their game begun anew.
        assert_eq!(new_lines(&mut guest, &[seat(0, 0), seat(1, 43)], 1, 43), [(0, true)]);
        assert_eq!(new_lines(&mut guest, &[seat(0, 0), seat(1, 900)], 1, 900), [(0, false)]);
        assert_eq!(new_lines(&mut guest, &[seat(0, 0), seat(1, 901), seat(2, 902)], 1, 901), [(0, true), (2, false)]);
    }

    #[test]
    fn a_passenger_whom_this_game_moved_a_little_isnt_fetched_back() {
        let car = Entity { lo: 7, hi: 0 };
        let x = |x: f32| [x, 0.0, 0.0];
        for by in [45.0, 60.0, 74.0, 300.0] {
            let mut l = Leap::default();
            assert_eq!(l.look(0.0, car, x(0.0), x(3.0), 0.0, false), Moved::No);
            assert_eq!(l.look(16.0, car, x(by), x(3.0), 0.0, false), Moved::Own, "{by} m");
            assert!((1..400).all(|i| l.look(16.0 + f64::from(i) * 16.0, car, x(by), x(3.0), 0.0, false) == Moved::Own), "{by} m");
        }
        // The friend is somewhere else, and nothing moved here: after them, as before.
        let mut l = Leap::default();
        assert_eq!(l.look(0.0, car, x(0.0), x(3.0), 0.0, false), Moved::No);
        assert_eq!(l.look(16.0, car, x(0.0), x(50.0), 0.0, false), Moved::No);
        assert_eq!(l.look(1600.0, car, x(0.0), x(50.0), 0.0, false), Moved::Theirs);
    }

    #[test]
    fn a_friend_who_got_out_and_drives_off_in_another_one_isnt_followed() {
        use crate::game::pretend;
        let _game = pretend::start();
        let car = pretend::add(pretend::Thing { car: true, ..Default::default() });
        let x = |x: f32| [x, 0.0, 0.0];
        let together = || {
            let mut l = Leap::default();
            assert_eq!(l.look(0.0, car, x(0.0), x(3.0), 0.0, false), Moved::No);
            l
        };
        // They walk about beside it for some seconds, take another one and are 60 m off.
        let mut l = together();
        (1..300).for_each(|i| l.on_foot(f64::from(i) * 16.0, x(4.0)));
        assert_eq!(l.look(5000.0, car, x(0.0), x(60.0), 10.0, false), Moved::No);
        assert_eq!(l.look(8000.0, car, x(0.0), x(600.0), 10.0, false), Moved::No);
        // On foot only for the moment in which their mission takes them away.
        for at in [4.0, 900.0] {
            let mut l = together();
            (1..60).for_each(|i| l.on_foot(f64::from(i) * 16.0, x(at)));
            assert_eq!(l.look(1000.0, car, x(0.0), x(900.0), 0.0, false), Moved::Theirs, "{at}");
        }
    }

    #[test]
    fn who_cant_get_out_isnt_pushed_across_the_map_and_keeps_the_vehicle_after_two_tries() {
        let car = Entity { lo: 7, hi: 0 };
        let (here, near, gone) = ([5.0, 0.0, 0.0], [8.0, 0.0, 0.0], [905.0, 0.0, 0.0]);
        for drives in [false, true] {
            let mut l = Leap::default();
            assert_eq!(l.look(0.0, car, here, near, 0.0, drives), Moved::No);
            let (mut now, mut tries) = (0.0, 0);
            while !l.holds(car) {
                now += 16.0;
                match l.look(now, car, here, gone, 0.0, drives) {
                    Moved::Theirs => {
                        tries += 1;
                        now += 3000.0;
                        l.gave_up(now, car, true);
                    }
                    m => assert_eq!(m, Moved::Wait, "{now}"),
                }
            }
            assert_eq!(tries, 2);
            assert!(now < 10_000.0, "{now}");
            // Another vehicle, or the friend back in this one: as ever.
            assert!(!l.holds(Entity { lo: 8, hi: 0 }));
            assert_eq!(l.look(now + 5000.0, car, here, near, 0.0, drives), Moved::No);
            assert!(!l.holds(car));
            // They did get out, or came together again.
            l.gave_up(now + 6000.0, car, false);
            assert!(l.out.is_none() && !l.holds(car) && l.barred > now + 15_000.0);
        }
    }

    #[test]
    fn a_vehicle_the_player_cant_leave_isnt_the_friends_until_they_are_out_or_together_again() {
        use crate::game::pretend;
        let _game = pretend::start();
        let car = pretend::add(pretend::Thing { car: true, ..Default::default() });
        let (near, gone) = ([20.0, 0.0, 0.0], [905.0, 0.0, 0.0]);
        let mut l = Leap::default();
        l.gave_up(0.0, car, true);
        assert!(!l.keeps(car, Some((car, 0)), gone), "the first try");
        l.gave_up(3000.0, car, true);
        for seat in [DRIVER, 0] {
            assert!(l.keeps(car, Some((car, seat)), gone) && !l.keeps(car, Some((car, seat)), near));
        }
        assert!(!l.keeps(car, None, gone) && !l.keeps(Entity { lo: 99, hi: 0 }, Some((car, 0)), gone));
    }

    #[test]
    fn a_vehicle_that_this_game_moved_with_the_player_stays_there() {
        let car = Entity { lo: 7, hi: 0 };
        let x = |x: f32| [x, 0.0, 0.0];
        for drives in [false, true] {
            // They drive along together, this one a little behind, until this game takes it elsewhere.
            let mut l = Leap::default();
            for i in 0..100 {
                assert_eq!(l.look(f64::from(i) * 33.0, car, x(i as f32), x(i as f32 + 12.0), 30.0, drives), Moved::No);
            }
            assert_eq!(l.look(3300.0, car, x(2000.0), x(112.0), 0.0, drives), Moved::Own);
            // For as long as they aren't together, even if it goes on from there, or the friend drives on.
            for i in 1..2000 {
                assert_eq!(l.look(3300.0 + f64::from(i) * 33.0, car, x(2000.0 + i as f32 * 0.5), x(112.0 + i as f32 * 0.1), 15.0, drives), Moved::Own);
            }
            // The friend came after them; from then on it is as ever.
            assert_eq!(l.look(70_000.0, car, x(3000.0), x(3010.0), 0.0, drives), Moved::No);
            assert_eq!(l.look(70_033.0, car, x(3000.0), x(9000.0), 0.0, drives), Moved::Theirs);
        }
    }

    #[test]
    fn whoever_drives_goes_after_a_friend_who_is_moved_but_not_after_one_who_is_behind() {
        let car = Entity { lo: 7, hi: 0 };
        let x = |x: f32| [x, 0.0, 0.0];
        let mut l = Leap::default();
        assert_eq!(l.look(0.0, car, x(0.0), x(5.0), 30.0, true), Moved::No);
        // Their copy is held up for ten seconds while the player drives on at 30 m/s.
        for i in 1..300 {
            let t = i as f32 * 0.033;
            assert_eq!(l.look(f64::from(t) * 1000.0, car, x(t * 30.0), x(5.0), 30.0, true), Moved::No, "{t}");
        }
        // And stops then.
        assert_eq!(l.look(10_000.0, car, x(300.0), x(5.0), 0.0, true), Moved::No);
        assert_eq!(l.look(10_010.0, car, x(300.0), x(298.0), 30.0, true), Moved::No);
        assert_eq!(l.look(10_033.0, car, x(301.0), x(-1500.0), 30.0, true), Moved::Theirs);
        // A moment without pictures: it drove on, nothing moved it.
        let mut l = Leap::default();
        assert_eq!(l.look(0.0, car, x(0.0), x(5.0), 40.0, true), Moved::No);
        assert_eq!(l.look(3000.0, car, x(120.0), x(5.0), 40.0, true), Moved::No);
        assert_eq!(l.look(3500.0, car, x(130.0), x(125.0), 40.0, true), Moved::No);
        assert!(!l.jumped);
        // Ten seconds of loading, then it stands 500 m further on while the friend drives on at 30 m/s: this game did that.
        assert_eq!(l.look(13_500.0, car, x(-370.0), x(430.0), 30.0, false), Moved::Own);
    }

    /// Piece 11: the friend's game takes them and their vehicle 900 m further on in one frame, with the player beside
    /// them here. Played through `friend_ride` in the pretend game: what the player's own game does with them.
    const Z11: f32 = 30.0;
    struct Ride11 {
        a: App,
        me: Entity,
        now: f64,
        dir: PathBuf,
        lines: Arc<Mutex<Vec<String>>>,
    }
    impl Ride11 {
        fn new(name: &str) -> Ride11 {
            let dir = std::env::temp_dir().join(format!("duomp-piece11-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let mut a = App::new(dir.clone());
            let lines: Arc<Mutex<Vec<String>>> = Arc::default();
            let kept = lines.clone();
            a.log = Arc::new(move |l: &str| kept.lock().unwrap().push(l.to_owned()));
            a.stage = PEOPLE;
            let me = crate::game::pretend::with(|w| { w.humans = true; w.me });
            crate::game::pretend::with(|w| { w.scripts = vec![crate::missions::STORY]; w.all.get_mut(&me).unwrap().pos = [0.0, 0.0, Z11] });
            // The app's own clock goes with the pretend game's.
            let now = crate::game::pretend::time().unwrap().1;
            a.start = Instant::now().checked_sub(std::time::Duration::from_secs_f64(now / 1000.0)).expect("a clock that far back");
            Ride11 { a, me, now: crate::game::pretend::time().unwrap().1, dir, lines }
        }
        /// One frame: the friend is at `x`, in their car, in `seat`. What the player sits in afterwards.
        fn frame(&mut self, x: f32, speed: f32, seat: i32, rides: bool) -> Option<(Entity, i32)> {
            self.frame_in(x, speed, seat, rides, false)
        }
        /// `yours`: they sit in the player's own vehicle.
        fn frame_in(&mut self, x: f32, speed: f32, seat: i32, rides: bool, yours: bool) -> Option<(Entity, i32)> {
            crate::game::pretend::step(16.0);
            self.now += 16.0;
            self.a.start = Instant::now().checked_sub(std::time::Duration::from_secs_f64(self.now / 1000.0)).unwrap();
            let ride = Ride { model: 5, pos: [x, 0.0, Z11], rot: [0.0; 3], vel: [speed, 0.0, 0.0], seat: seat as i8, yours, id: 0 };
            let f = State { time: self.now as u32, pos: [x, 0.0, Z11], vel: [speed, 0.0, 0.0], flags: if rides { state::IN_VEHICLE } else { 0 }, ride: rides.then_some(ride), ..State::default() };
            let mine = game::ride(self.me);
            self.a.pause.look(self.now, Some(game::position(self.me)), false);
            self.a.hear(State { name: "friend".into(), ..f.clone() });
            let seat = self.a.friend_ride(self.now, self.me, mine, &f);
            self.a.keep_seat(seat, mine);
            self.a.travel(self.now, Some(self.me));
            self.a.guard_seats(self.now, self.me, game::ride(self.me), true);
            self.a.follow_in(self.now, self.me, game::ride(self.me));
            self.a.board(self.now, self.me, game::position(self.me), game::ride(self.me));
            game::held_calls();
            self.a.last_car = game::ride(self.me).map(|m| m.0).or(self.a.last_car);
            game::ride(self.me)
        }
    }
    impl Drop for Ride11 {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn piece11_a_rider_whose_friend_is_moved_far_gets_out_goes_there_and_the_copy_never_takes_them_across_the_map() {
        use crate::game::pretend;
        let _game = pretend::start();
        let mut t = Ride11::new("rider");
        // The copy of their car is made, and the player sits beside them in it.
        let mut x = 0.0f32;
        for _ in 0..200 {
            t.frame(x, 0.0, DRIVER, true);
        }
        let copy = t.a.friend_car.entity().expect("a copy of their car");
        let me = t.me;
        pretend::with(|w| w.all.get_mut(&copy).unwrap().seats[1] = me);
        for _ in 0..60 {
            x += 12.0 * 0.016;
            assert_eq!(t.frame(x, 12.0, DRIVER, true), Some((copy, 0)));
        }
        let at = |e: Entity| pretend::with(|w| w.all[&e].pos);
        let before = at(copy);
        // Their game puts them 900 m further on within one frame.
        x += 900.0;
        let moved = t.now;
        let mut out_at = None;
        let mut trace = Vec::new();
        for i in 0..(6000 / 16) {
            let sits = t.frame(x, 0.0, DRIVER, true);
            if i < 400 && (i < 45 || i % 40 == 0) { trace.push(format!("{:.0} ms: copy at {:.1}, me at {:.1}, sits {sits:?}, out {}, trip {}, off {} with {:?} own {:?} barred {} race {} boarding {} pause {} follow {:?} seat {:?} here {} car {:?}", t.now - moved, at(copy)[0], at(me)[0], t.a.leap.out.is_some(), t.a.trip.is_some(), game::teleport_off(), t.a.leap.with, t.a.leap.own, t.a.leap.barred, t.a.race.placing(), t.a.boarding.is_some(), t.a.pause.on(t.now), t.a.follow_in, t.a.their_seat, t.a.friend_here(), t.a.friend_car.entity())); }
            if sits.is_some_and(|s| s.0 == copy) {
                assert!(distance(at(copy), before) < 30.0, "the copy went {} m with the player in it\n{}", distance(at(copy), before), trace.join("\n"));
            } else if out_at.is_none() {
                out_at = Some(t.now - moved);
            }
        }
        let out_at = out_at.expect("the player got out");
        let here = at(me);
        let now_in = game::ride(me);
        let theirs = t.a.friend_car.entity();
        println!("piece11: out after {out_at:.0} ms, the player is {:.0} m from the friend 6 s later, trip {}, leap out {}, sits in {now_in:?}, their car here {theirs:?} at {:?}", distance(here, [x, 0.0, Z11]), t.a.trip.is_some(), t.a.leap.out.is_some(), theirs.map(at));
        println!("{}", trace.join("\n"));
        println!("log: {:#?}", t.lines.lock().unwrap());
        assert!(out_at < 3000.0, "out after {out_at} ms");
        assert!(distance(here, [x, 0.0, Z11]) < 30.0, "the player stayed {} m behind", distance(here, [x, 0.0, Z11]));
        assert!(t.a.leap.out.is_none());
        assert!(now_in.is_some_and(|m| Some(m.0) == theirs && m.0 != copy), "in their car again");
    }

    #[test]
    fn hosting_by_itself_comes_once_and_never_over_what_the_player_chose() {
        // In the story for five seconds in a row, then once and never again.
        let mut h = FirstHost::default();
        assert!(!h.now(0.0, false, false) && !h.now(60_000.0, true, false) && !h.now(63_000.0, true, false));
        assert!(!h.now(64_000.0, false, false), "a menu or a loading screen begins the wait anew");
        assert!(!h.now(65_000.0, true, false) && !h.now(69_900.0, true, false) && h.now(70_000.0, true, false));
        assert!(!h.now(70_016.0, true, false) && !h.now(500_000.0, true, false), "not again after leaving");
        // Whoever joined or created one before stays with that, also once they have left.
        let mut h = FirstHost::default();
        assert!(!h.now(0.0, true, false) && !h.now(1000.0, true, true) && !h.now(90_000.0, true, false));
    }

    #[test]
    fn the_switch_for_hosting_by_itself_is_off_at_first_and_kept() {
        let dir = std::env::temp_dir().join(format!("duomp-host-start-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut set = Settings::load(&dir);
        assert!(!set.host_at_start && !set.join_at_start);
        set.join_at_start = true;
        set.save(&dir);
        assert!(Settings::load(&dir).join_at_start && !Settings::load(&dir).host_at_start);
        set.host_at_start = true;
        set.save(&dir);
        assert!(Settings::load(&dir).host_at_start && !Settings::load(&dir).join_at_start, "never both");
        let _ = fs::remove_dir_all(dir);
    }

    /// The friend's car is right beside the player, their own a little further off. What the button does.
    #[test]
    fn a_tap_means_the_own_car_close_by_and_holding_the_button_the_friends() {
        use crate::game::pretend::{self, Thing};
        let _game = pretend::start();
        // How long the button is down (ms), whether the own car is there: in which seat of whose car the player is then.
        for (down, own_there, wants) in [(100.0, true, None), (700.0, true, Some(0)), (100.0, false, Some(0)), (700.0, false, Some(0))] {
            let mut t = Ride11::new(&format!("tap-{down}-{own_there}"));
            let me = t.me;
            pretend::with(|w| w.all.get_mut(&me).unwrap().seats = Default::default());
            let own = pretend::add(Thing { car: true, model: 9, pos: [if own_there { -5.0 } else { -400.0 }, 0.0, Z11], ..Thing::default() });
            for _ in 0..200 {
                t.frame(3.0, 0.0, DRIVER, true);
            }
            let copy = t.a.friend_car.entity().expect("a copy of their car");
            pretend::with(|w| w.all.get_mut(&me).unwrap().pos = [0.0, 0.0, Z11]);
            t.a.used = vec![own];
            t.a.wish.look(t.now, Some([false, false]), true);
            let began = t.now;
            let mut sits = None;
            while t.now - began < 2500.0 {
                let is_down = t.now - began < down;
                t.a.wish.look(t.now, Some([t.now == began, is_down]), true);
                t.a.nearest_wheel = Some(copy);
                sits = t.frame(3.0, 0.0, DRIVER, true);
            }
            assert_eq!(sits, wants.map(|s| (copy, s)), "down {down}, own car close by {own_there}: {:?}", t.lines.lock().unwrap());
            if own_there && wants.is_none() {
                // The same tap, and this time the game went for the friend's car: it is stopped, and the own one it is.
                t.a.wish.look(t.now, Some([true, true]), true);
                t.a.turn_away(t.now, me, (copy, DRIVER));
                assert!(t.a.undecided && t.a.boarding.is_none(), "still down, so it may become a hold");
                t.a.wish.look(t.now, Some([false, false]), true);
                for _ in 0..60 {
                    sits = t.frame(3.0, 0.0, DRIVER, true);
                }
                assert_eq!(sits, Some((own, DRIVER)), "{:?}", t.lines.lock().unwrap());
            }
            pretend::with(|w| {
                w.all.get_mut(&copy).unwrap().seats = Default::default();
                w.all.get_mut(&me).unwrap().pos = [0.0, 0.0, Z11];
            });
            pretend::remove(own);
            pretend::remove(copy);
        }
    }

    /// Scenario 2, this player's side: they sit beside the friend, who drives, and this game takes them and the copy
    /// 900 m further on. They stay where their game put them; the copy isn't driven back to the friend.
    #[test]
    fn piece11_whom_this_game_moves_with_the_copy_stays_there_and_the_copy_is_not_brought_back() {
        use crate::game::pretend;
        let _game = pretend::start();
        let mut t = Ride11::new("moved");
        let mut x = 0.0f32;
        for _ in 0..200 {
            t.frame(x, 0.0, DRIVER, true);
        }
        let copy = t.a.friend_car.entity().expect("a copy of their car");
        let me = t.me;
        pretend::with(|w| w.all.get_mut(&copy).unwrap().seats[1] = me);
        for _ in 0..60 {
            x += 12.0 * 0.016;
            assert_eq!(t.frame(x, 12.0, DRIVER, true), Some((copy, 0)));
        }
        // A mission puts the player and the car they sit in 900 m further on.
        let to = [x + 900.0, 0.0, Z11];
        pretend::with(|w| { for e in [copy, me] { let t = w.all.get_mut(&e).unwrap(); (t.pos, t.vel) = (to, [0.0; 3]) } });
        let at = |e: Entity| pretend::with(|w| w.all[&e].pos);
        // The friend drives on for 5 s, then comes after them.
        for i in 0..(8000 / 16) {
            if i < 5000 / 16 { x += 12.0 * 0.016 } else if i == 5000 / 16 { x = to[0] - 4.0 }
            let sits = t.frame(x, if i < 5000 / 16 { 12.0 } else { 0.0 }, DRIVER, true);
            assert_eq!(sits, Some((copy, 0)), "{} ms: still in the copy", i * 16);
            assert!(distance(at(copy), to) < 20.0 || i > 5000 / 16, "{} ms: the copy was taken {} m back with the player in it", i * 16, distance(at(copy), to));
        }
        println!("log: {:#?}", t.lines.lock().unwrap());
        assert!(t.lines.lock().unwrap().iter().any(|l| l.contains("this game moved the player")));
        assert!(t.a.leap.out.is_none() && t.a.trip.is_none());
    }

    /// A mission of this game runs: nobody is taken out of it. The player keeps the vehicle where they are, and the friend's
    /// is another one from then on, instead of standing beside the player for as long as the mission takes.
    #[test]
    fn whoever_is_kept_by_a_mission_stays_and_the_friend_is_seen_where_they_went() {
        use crate::game::pretend;
        let _game = pretend::start();
        let mut t = Ride11::new("kept");
        for _ in 0..200 {
            t.frame(0.0, 0.0, DRIVER, true);
        }
        let copy = t.a.friend_car.entity().expect("a copy of their car");
        let me = t.me;
        pretend::with(|w| w.all.get_mut(&copy).unwrap().seats[1] = me);
        let mut x = 0.0f32;
        for _ in 0..60 {
            x += 12.0 * 0.016;
            t.frame(x, 12.0, DRIVER, true);
        }
        pretend::with(|w| w.scripts.push(0x4D27_C0B1));
        let at = |e: Entity| pretend::with(|w| w.all[&e].pos);
        let before = at(copy);
        x += 900.0;
        for i in 0..(9000 / 16) {
            let sits = t.frame(x, 0.0, DRIVER, true);
            assert_eq!(sits, Some((copy, 0)), "{} ms", i * 16);
            assert!(distance(at(copy), before) < 30.0, "the copy went {} m with the player in it", distance(at(copy), before));
            if i < 2500 / 16 {
                assert_eq!(t.a.friend_car.entity(), Some(copy), "{} ms: a script seen for a moment changes nothing", i * 16);
            }
        }
        // So far off nothing is made. They come back, and are seen in a vehicle of their own.
        assert_eq!(t.a.friend_car.entity(), None);
        x -= 750.0;
        (0..200).for_each(|_| assert_eq!(t.frame(x, 0.0, DRIVER, true), Some((copy, 0))));
        let theirs = t.a.friend_car.entity().expect("another copy");
        assert!(theirs != copy && distance(at(theirs), [x, 0.0, Z11]) < 5.0 && distance(at(copy), before) < 30.0);
        assert!(t.a.leap.out.is_none() && t.a.trip.is_none());
    }

    /// Scenario 2, the other side: this player drives their own car with the friend beside, and the friend's game
    /// takes them 900 m further on. The player gets out, their car goes there empty, the player goes after and gets in.
    #[test]
    fn piece11_a_driver_whose_passenger_is_moved_far_goes_after_them_and_takes_the_own_car_along() {
        use crate::game::pretend::{self, Thing};
        let _game = pretend::start();
        let mut t = Ride11::new("driver");
        let me = t.me;
        let mut seats = [Entity::default(); 16];
        seats[0] = me;
        let car = pretend::add(Thing { pos: [0.0, 0.0, Z11], car: true, model: 5, seats, ..Thing::default() });
        // As `play` has it before anything else: the car the player sits in.
        t.a.last_car = Some(car);
        let at = |e: Entity| pretend::with(|w| w.all[&e].pos);
        // They drive along, the friend's place as heard a little behind.
        pretend::with(|w| w.all.get_mut(&car).unwrap().vel = [12.0, 0.0, 0.0]);
        for _ in 0..200 {
            let x = at(car)[0] - 1.0;
            assert_eq!(t.frame_in(x, 12.0, 0, true, true), Some((car, DRIVER)));
        }
        println!("before: friend car {:?}, own car {car:?}, mine {:?}", t.a.friend_car.entity(), game::ride(me));
        let x = at(car)[0] + 900.0;
        let (moved, before) = (t.now, at(car));
        let mut out_at = None;
        for i in 0..(8000 / 16) {
            let sits = t.frame_in(x, 0.0, 0, true, true);
            if i < 6 || i % 60 == 0 { println!("{} ms: car at {:.0}, me at {:.0}, sits {sits:?}, out {:?}, meant {:?}, has_mine {:?}, fetch {:?}, trip {} seat {:?} follow {:?} their {:?}", i * 16, at(car)[0], at(me)[0], t.a.leap.out.map(|o| o.own), t.a.track.latest().and_then(|f| f.ride.clone()).map(|r| t.a.meant(&r)), t.a.has_mine, t.a.leap.fetch, t.a.trip.is_some(), t.a.their_seat, t.a.follow_in, t.a.their_car()); }
            if sits.is_some_and(|s| s.0 == car) && out_at.is_none() {
                assert!(distance(at(car), before) < 30.0, "the car went {} m with the player in it", distance(at(car), before));
            } else if out_at.is_none() {
                out_at = Some(t.now - moved);
            }
        }
        let out_at = out_at.expect("the player got out");
        println!("piece11: out after {out_at:.0} ms; 8 s later the player is {:.0} m from the friend, the car {:.0} m, sits in {:?}", distance(at(me), [x, 0.0, Z11]), distance(at(car), [x, 0.0, Z11]), game::ride(me));
        println!("log: {:#?}", t.lines.lock().unwrap());
        assert!(out_at < 3000.0);
        assert!(distance(at(me), [x, 0.0, Z11]) < 30.0 && distance(at(car), [x, 0.0, Z11]) < 30.0);
        assert_eq!(game::ride(me), Some((car, DRIVER)), "at the wheel of the own car again");
        assert!(t.a.leap.out.is_none());
    }

    /// Scenario 3: the friend gets out right after their game moved them. The player still goes there, nothing stays
    /// open, and they don't climb back into the copy that stayed behind.
    #[test]
    fn piece11_a_friend_who_gets_out_right_after_being_moved_is_still_gone_after_and_nothing_stays_open() {
        use crate::game::pretend;
        for rides_on in [1u32, 3, 20] {
            let _game = pretend::start();
            let mut t = Ride11::new("gets-out");
            let mut x = 0.0f32;
            for _ in 0..200 {
                t.frame(x, 0.0, DRIVER, true);
            }
            let copy = t.a.friend_car.entity().expect("a copy of their car");
            let me = t.me;
            pretend::with(|w| w.all.get_mut(&copy).unwrap().seats[1] = me);
            for _ in 0..60 {
                x += 12.0 * 0.016;
                t.frame(x, 12.0, DRIVER, true);
            }
            x += 900.0;
            let at = |e: Entity| pretend::with(|w| w.all[&e].pos);
            let before = at(copy);
            for i in 0..(8000 / 16) {
                let sits = t.frame(x, 0.0, DRIVER, i < rides_on);
                if sits.is_some_and(|s| s.0 == copy) {
                    assert!(distance(at(copy), before) < 30.0, "{rides_on}: the copy went {} m with the player in it", distance(at(copy), before));
                }
            }
            println!("piece11 {rides_on}: the player is {:.0} m from the friend, sits in {:?}, out {} trip {} boarding {} follow {:?}", distance(at(me), [x, 0.0, Z11]), game::ride(me), t.a.leap.out.is_some(), t.a.trip.is_some(), t.a.boarding.is_some(), t.a.follow_in);
            println!("log: {:#?}", t.lines.lock().unwrap());
            assert!(distance(at(me), [x, 0.0, Z11]) < 30.0, "{rides_on}: the player stayed behind");
            assert!(game::ride(me).is_none_or(|m| m.0 != copy), "{rides_on}: back in the copy that stayed behind");
            assert!(t.a.leap.out.is_none() && t.a.trip.is_none() && t.a.boarding.is_none(), "{rides_on}: something stays open");
        }
    }

    /// A street with 150 people and 80 cars around a host and a friend. What the mod asks of the game in each picture is
    /// counted: none may stand out, and all of it stays little. ODD=1 prints which questions those are.
    #[test]
    fn a_host_in_a_busy_street_asks_the_game_little_and_evenly() {
        use crate::game::pretend::{self, Thing};
        use std::collections::BTreeMap;
        let _game = pretend::start();
        let mut t = Ride11::new("busy");
        (t.a.hosting, t.a.set.riders, t.a.partner) = (true, true, Some(1));
        let me = t.me;
        let n = |i: u32, m: u32| (i * 7919 % m) as f32;
        let person = |pos: [f32; 3], model: u32, armed: bool| pretend::add(Thing { pos, model: model.into(), hp: 200, most: 200, weapon: if armed { 0x5DD5_E66D } else { 0 }, ..Thing::default() });
        for i in 0..150u32 {
            let e = person([n(i, 160) - 80.0, n(i + 31, 170) - 85.0, Z11], 200 + i % 40, i % 10 == 0);
            pretend::with(|w| w.all.get_mut(&e).unwrap().vel[0] = if i % 3 == 0 { 0.0 } else { 1.3 });
        }
        for i in 0..80u32 {
            let pos = [n(i, 400) - 200.0, n(i + 17, 390) - 195.0, Z11];
            let mut seats = [Entity::default(); 16];
            if i % 2 == 0 {
                seats[0] = person(pos, 300 + i, false);
            }
            if i % 4 == 0 {
                seats[1] = person(pos, 300 + i, true);
            }
            pretend::add(Thing { pos, car: true, model: 20 + u64::from(i % 9), seats, vel: [if i % 2 == 0 { 9.0 } else { 0.0 }, 0.0, 0.0], ..Thing::default() });
        }
        let seat = |id: Id| Seat { id, ..Default::default() };
        let status = Status { connected: true, me: HOST_ID, players: vec![seat(HOST_ID), seat(1)], able: [true; crate::link::MOST_PLAYERS], ..Default::default() };
        let mut frames: Vec<(u32, BTreeMap<&'static str, u32>)> = Vec::new();
        let mut slow = (0, 0);
        // The last ones on a PC that manages ten pictures a second.
        for i in 0..560 {
            let ms = if i < 500 { 33.0 } else { 100.0 };
            if i == 500 {
                assert!(t.a.crowd.sent > 50 && t.a.sender.shown().count() > 20, "the street is told of");
            }
            pretend::step(ms);
            game::new_frame();
            game::FRAME.fetch_add(1, Relaxed);
            t.now += ms;
            t.a.start = Instant::now().checked_sub(std::time::Duration::from_secs_f64(t.now / 1000.0)).unwrap();
            t.a.hear(State { time: t.now as u32, pos: [8.0, 0.0, Z11], name: "friend".into(), ..State::default() });
            t.a.pause.look(t.now, Some(game::position(me)), false);
            let was = pretend::with(|w| w.calls.clone());
            let (cars, people) = (t.a.traffic_at, t.a.crowd_at);
            t.a.play(me, &status);
            slow.0 += u32::from(i >= 500 && t.a.traffic_at != cars);
            slow.1 += u32::from(i >= 500 && t.a.crowd_at != people);
            if (200..500).contains(&i) {
                let mut new = pretend::with(|w| w.calls.clone());
                new.retain(|k, v| {
                    *v -= was.get(k).copied().unwrap_or(0);
                    *v > 0
                });
                frames.push((new.values().sum(), new));
            }
        }
        assert!(slow.0 >= 55 && slow.1 >= 25, "cars in {} and people in {} of 60 slow pictures", slow.0, slow.1);
        frames.sort_by_key(|f| f.0);
        let (half, most) = (frames[frames.len() / 2].0, frames[frames.len() - 1].0);
        println!("{half} questions in half of the pictures, {most} at most");
        if std::env::var_os("ODD").is_some() {
            let mut all: Vec<_> = frames[frames.len() - 1].1.iter().collect();
            all.sort_by_key(|a| std::cmp::Reverse(*a.1));
            println!("{:?}", &all[..all.len().min(30)]);
        }
        assert!(most < 1600 && most < half * 3, "{half}, at most {most}");
        assert_eq!(pretend::with(|w| w.odd.clone()), BTreeMap::new());
    }

    #[test]
    fn a_moving_car_is_met_ahead_and_a_parked_one_beside() {
        assert_eq!(meeting([10.0, 0.0, 5.0], [0.0; 3], 9.0), ([12.5, 0.0, 5.6], 8.0, 800.0));
        let (to, reach, wait) = meeting([0.0; 3], [0.0, 20.0, 0.0], 9.0);
        assert!((to[0] - 2.5).abs() < 0.01 && (to[1] - 9.0).abs() < 0.01 && reach == 20.0 && wait < 500.0);
        assert_eq!(meeting([0.0; 3], [60.0, 0.0, 0.0], 9.0).1, 25.0);
        assert!(meeting([0.0; 3], [0.0, 20.0, 0.0], 100.0).0[1] > 30.0, "the pause after a long jump");
    }

    #[test]
    fn the_marker_points_the_shorter_way_round() {
        let (me, north) = ([0.0; 3], [0.0, 60.0, 0.0]);
        assert_eq!(side(me, north, [-5.0, 1.0, 0.0]), Side::Left);
        assert_eq!(side(me, north, [5.0, -20.0, 0.0]), Side::Right);
    }

    #[test]
    fn a_slow_line_is_told_once_and_a_short_hiccup_never() {
        let mut s = Slow::default();
        let mut told = |from: i32, ping: Option<u32>| (from..from + 200).filter(|i| s.due(f64::from(*i) * 100.0, ping)).count();
        assert_eq!(told(0, Some(300)), 1);
        assert_eq!(told(200, Some(300)), 0, "not over and over");
        assert_eq!(told(400, Some(40)) + told(600, None), 0);
        assert_eq!(told(800, Some(400)), 1, "again after it was fine");
        let mut s = Slow::default();
        assert!((0..200).all(|i| !s.due(f64::from(i) * 100.0, Some(if i % 30 == 0 { 900 } else { 30 }))));
    }

    #[test]
    fn things_start_one_after_another() {
        assert_eq!((stage(0.0), stage(499.0), stage(500.0), stage(1e9)), (0, 0, 1, PEOPLE));
        assert!(STAGES.windows(2).all(|w| w[1].0 - w[0].0 >= 1000.0));
        for (n, what) in [(HEALTH, "health"), (TRAFFIC, "traffic"), (CARS, "cars"), (WEATHER, "weather"), (PEOPLE, "people")] {
            assert_eq!(STAGES[n as usize - 1].1, what);
        }
    }
}
