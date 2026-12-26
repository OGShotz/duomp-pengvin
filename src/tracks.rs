//! The race tracks to choose from, and how a player makes one of their own: they drive over roads the game has and
//! put a waypoint down here and there. Each is a small file in the `tracks` folder, named as the track is:
//! `laps=3`, then a line `x y z` for each waypoint, the start line first. Whoever races along needs no file, as the
//! whole track comes with the race.
use std::fs;
use std::path::{Path, PathBuf};

use crate::game;
use crate::referee::{MOST_POINTS, OVAL, distance2};

/// Around the raceway and out over the hills behind it, some 9 km. The points are FasterMP's, driven there by them
/// (apps/sixm-server/resources/race/races.luau, GPL-3.0-or-later): those of their route that a race has room for.
const TOUR: [[f32; 3]; 32] = [
    [-6720.85, 2212.74, 17.94], [-6818.67, 2097.52, 17.92], [-7083.55, 2102.32, 16.22], [-6972.62, 1987.07, 22.28],
    [-6776.71, 1976.90, 15.73], [-6566.39, 2057.20, 18.68], [-6272.10, 2564.66, 25.53], [-6070.61, 2750.85, 35.68],
    [-5716.32, 2744.13, 35.40], [-5543.82, 2657.16, 37.29], [-5605.72, 2108.97, 47.29], [-5817.70, 2075.48, 52.06],
    [-5876.83, 2124.13, 60.63], [-5651.36, 2596.74, 79.15], [-6089.74, 2184.81, 85.29], [-6238.21, 1912.17, 65.79],
    [-6240.93, 1429.06, 35.60], [-6434.68, 1110.63, 24.36], [-6576.88, 1169.97, 18.47], [-6658.69, 1290.57, 18.74],
    [-6663.56, 1666.48, 27.59], [-6756.92, 1791.53, 32.76], [-6856.09, 1751.35, 32.09], [-6892.75, 1632.81, 28.91],
    [-6724.30, 1287.28, 15.63], [-6919.48, 1186.32, 14.24], [-7004.51, 1609.00, 14.61], [-7247.43, 1928.31, 13.01],
    [-7149.58, 2130.55, 15.60], [-6910.36, 2238.68, 17.92], [-6687.36, 2504.31, 17.92], [-6574.38, 2390.24, 17.92],
];
/// The keys for a waypoint, and for saying at the start that one is ready; and to take a waypoint back: `;` and `'`.
/// Neither the game, Pengvin, LMB, VODKA nor Kerosene has a use for them, unlike F2 and F3 (looked up 2026-12-26).
pub const PLACE: u32 = 0xBA;
pub const TAKE_BACK: u32 = 0xDE;
const LAPS: u8 = 3;
const MOST_LAPS: u8 = 9;
/// Waypoints count from 22 m off (referee.rs), so two of them are never passed at once.
const APART: f32 = 45.0;
const LEAST: usize = 3;
const MOST_FILES: usize = 100;
const FOLDER: &str = "tracks";
/// Where a track that was taken off the list goes, so that nothing is lost.
const REMOVED: &str = "removed";

#[derive(Clone, Debug, PartialEq)]
pub struct Course {
    pub name: String,
    pub laps: u8,
    pub points: Vec<[f32; 3]>,
    /// Made by a player, so it has a file.
    pub own: bool,
}

pub struct Tracks {
    dir: PathBuf,
    all: Vec<Course>,
    at: usize,
    pub laps: u8,
    /// The waypoints put down so far, while a track is made.
    draft: Option<Vec<[f32; 3]>>,
    signs: Vec<(i32, [f32; 3])>,
    old_signs: Vec<i32>,
}

impl Default for Tracks {
    fn default() -> Tracks {
        Tracks::load(Path::new(""))
    }
}

fn bundled() -> Vec<Course> {
    let one = |name: &str, laps, points: &[[f32; 3]]| Course { name: name.into(), laps, points: points.to_vec(), own: false };
    vec![one("Gellhorn Raceway", LAPS, &OVAL), one("Gellhorn hills, 9 km", 1, &TOUR)]
}

fn read(text: &str) -> Option<(u8, Vec<[f32; 3]>)> {
    let (mut laps, mut points) = (LAPS, Vec::new());
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(n) = line.strip_prefix("laps=") {
            laps = n.trim().parse().ok().filter(|n| (1..=MOST_LAPS).contains(n))?;
            continue;
        }
        let p: Vec<f32> = line.split_whitespace().map(|v| v.parse().ok()).collect::<Option<_>>()?;
        let p: [f32; 3] = p.try_into().ok()?;
        if !p.iter().all(|c| c.is_finite() && c.abs() <= 50_000.0) || points.len() == MOST_POINTS {
            return None;
        }
        points.push(p);
    }
    // A file somebody wrote by hand obeys the same rules as a track made in the game.
    let n = points.len();
    (n >= LEAST && (0..n).all(|i| distance2(points[i], points[(i + 1) % n]) >= APART)).then_some((laps, points))
}

fn write(c: &Course) -> String {
    let mut text = format!("laps={}\n", c.laps);
    c.points.iter().for_each(|p| text += &format!("{:.2} {:.2} {:.2}\n", p[0], p[1], p[2]));
    text
}

/// A name that is a file's too, on Windows and on Linux.
fn file_name(name: &str) -> Option<String> {
    let name: String = name.trim().chars().filter(|c| c.is_ascii_alphanumeric() || " -_'".contains(*c)).take(24).collect();
    let name = name.trim().to_string();
    let first = name.split(' ').next().unwrap_or("").to_ascii_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&first.as_str())
        || first.len() == 4 && (first.starts_with("COM") || first.starts_with("LPT")) && first.as_bytes()[3].is_ascii_digit();
    (!name.is_empty() && !device).then_some(name)
}

impl Tracks {
    pub fn load(dir: &Path) -> Tracks {
        let dir = dir.join(FOLDER);
        let mut own: Vec<Course> = fs::read_dir(&dir).into_iter().flatten().flatten().take(MOST_FILES).filter_map(|f| {
            let path = f.path();
            let name = path.file_stem()?.to_str().and_then(file_name)?;
            if path.extension()? != "txt" || path.file_stem()?.to_str()? != name || fs::metadata(&path).ok()?.len() > 10_000 {
                return None;
            }
            let (laps, points) = read(&fs::read_to_string(&path).ok()?)?;
            Some(Course { name, laps, points, own: true })
        }).collect();
        own.sort_by_key(|c| c.name.to_ascii_lowercase());
        let mut all = bundled();
        all.extend(own);
        Tracks { dir, laps: all[0].laps, all, at: 0, draft: None, signs: Vec::new(), old_signs: Vec::new() }
    }

    pub fn chosen(&self) -> &Course {
        &self.all[self.at]
    }
    pub fn next(&mut self) {
        self.choose((self.at + 1) % self.all.len());
    }
    fn choose(&mut self, at: usize) {
        self.at = at;
        self.laps = self.all[at].laps;
    }
    pub fn next_laps(&mut self) {
        self.laps = self.laps % MOST_LAPS + 1;
    }

    /// How many waypoints the track in the making has.
    pub fn making(&self) -> Option<usize> {
        self.draft.as_ref().map(Vec::len)
    }
    pub fn begin(&mut self) {
        self.draft.get_or_insert_default();
    }
    pub fn give_up(&mut self) {
        self.draft = None;
    }

    pub fn put(&mut self, at: [f32; 3]) -> Result<(), &'static str> {
        let Some(d) = &mut self.draft else { return Err("Build a track first: F6, Race") };
        if d.len() == MOST_POINTS {
            return Err("That's as many waypoints as a track can have: save it in F6, Race");
        }
        if d.last().is_some_and(|l| distance2(*l, at) < APART) {
            return Err("Too close to the last waypoint: drive on a little (45 m)");
        }
        d.push(at);
        Ok(())
    }
    pub fn take_back(&mut self) -> bool {
        self.draft.as_mut().is_some_and(|d| d.pop().is_some())
    }

    /// Keeps the track in the making and chooses it. What it is called, or why it can't be kept yet.
    pub fn save(&mut self) -> Result<String, &'static str> {
        let Some(points) = self.draft.clone() else { return Err("Build a track first: F6, Race") };
        if points.len() < LEAST {
            return Err("A track needs at least 3 waypoints");
        }
        if distance2(points[0], points[points.len() - 1]) < APART {
            return Err("The last waypoint is too close to the start: take it back (' key, or hold the horn)");
        }
        let name = (1..).map(|n| format!("Track {n}")).find(|n| self.free(n)).unwrap_or_default();
        let c = Course { name: name.clone(), laps: LAPS, points, own: true };
        self.keep(&c)?;
        self.all.push(c);
        self.draft = None;
        self.choose(self.all.len() - 1);
        Ok(name)
    }
    fn free(&self, name: &str) -> bool {
        !self.all.iter().any(|c| c.name.eq_ignore_ascii_case(name)) && !self.file(name).exists()
    }
    fn file(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.txt"))
    }
    fn keep(&self, c: &Course) -> Result<(), &'static str> {
        fs::create_dir_all(&self.dir).and_then(|()| crate::saves::write_whole(&self.file(&c.name), write(c).as_bytes()))
            .map_err(|_| "The track couldn't be written to the disk")
    }

    pub fn rename(&mut self, to: &str) -> Result<String, &'static str> {
        let Some(to) = file_name(to) else { return Err("Copy a name first (letters and numbers, 24 at most)") };
        let was = self.chosen().clone();
        if !was.own || !self.free(&to) {
            return Err("There is a track of that name already");
        }
        fs::rename(self.file(&was.name), self.file(&to)).map_err(|_| "The track's file couldn't be renamed")?;
        self.all[self.at].name.clone_from(&to);
        Ok(to)
    }

    /// Takes a player's own track off the list. Its file is only moved.
    pub fn remove(&mut self) -> Result<String, &'static str> {
        let was = self.chosen().clone();
        if !was.own {
            return Err("This track belongs to the mod");
        }
        let away = self.dir.join(REMOVED);
        let to = (0..).map(|n| away.join(if n == 0 { format!("{}.txt", was.name) } else { format!("{} {n}.txt", was.name) })).find(|p| !p.exists()).unwrap_or_default();
        fs::create_dir_all(&away).and_then(|()| fs::rename(self.file(&was.name), to)).map_err(|_| "The track's file couldn't be moved")?;
        self.all.remove(self.at);
        self.choose(0);
        Ok(was.name)
    }

    /// What to do next, at the top of the screen while a track is made.
    pub fn hint(&self) -> Option<String> {
        Some(match self.making()? {
            0 => "; key or horn: start line here. Cars line up behind it, so take a straight road".into(),
            1 => "; key or horn: next waypoint, straight ahead on the same road".into(),
            n if n == MOST_POINTS => format!("{n} waypoints, no more fit. F6, Race to save"),
            n => format!("{n} waypoints.  ; or horn: next.  ' or hold the horn: take back.  F6 to save"),
        })
    }

    /// The waypoints put down so far, on the map.
    pub fn show(&mut self) {
        self.old_signs.retain(|b| !game::remove_blip(*b));
        let want = self.draft.as_deref().unwrap_or_default();
        let n = self.signs.iter().zip(want).take_while(|(s, w)| s.1 == **w).count();
        self.old_signs.extend(self.signs.drain(n..).map(|s| s.0));
        if let Some(p) = want.get(n).filter(|_| game::owns_things()) {
            // One in each picture is soon enough. One the game refuses is not asked for again.
            self.signs.push((game::objective_blip(*p).unwrap_or(0), *p));
        }
        self.old_signs.retain(|b| *b != 0);
    }
    pub fn world_gone(&mut self) {
        self.signs.clear();
        self.old_signs.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("duomp-tracks-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }
    const RING: [[f32; 3]; 4] = [[0.0, 0.0, 5.0], [0.0, 100.0, 5.5], [100.0, 100.0, 6.0], [100.0, 0.0, 5.25]];

    #[test]
    fn a_track_is_made_kept_named_raced_and_put_away() {
        let d = room("made");
        let mut t = Tracks::load(&d);
        assert!(t.put(RING[0]).is_err() && t.save().is_err() && !t.take_back(), "nothing is made yet");
        t.begin();
        assert_eq!((t.put(RING[0]), t.making()), (Ok(()), Some(1)));
        assert!(t.put([10.0, 0.0, 5.0]).is_err() && t.save().is_err());
        assert!(t.put(RING[1]).is_ok() && t.put([0.0, 900.0, 0.0]).is_ok() && t.take_back() && t.making() == Some(2));
        t.begin();
        assert_eq!(t.making(), Some(2), "asked for twice nothing is lost");
        assert!(t.put(RING[2]).is_ok() && t.put([1.0, 1.0, 5.0]).is_ok() && t.save().is_err(), "it ends on the start line");
        assert!(t.take_back() && t.put(RING[3]).is_ok());
        assert_eq!((t.save().as_deref(), t.making()), (Ok("Track 1"), None));
        assert_eq!((t.chosen().points.as_slice(), t.chosen().own, t.laps), (&RING[..], true, 3));
        assert!(t.rename("gellhorn raceway").is_err() && t.rename("///").is_err() && t.rename("con").is_err());
        assert_eq!(t.rename(" ../Harbour: run\n").as_deref(), Ok("Harbour run"));
        let mut again = Tracks::load(&d);
        assert_eq!(again.all, t.all);
        again.choose(2);
        assert_eq!(again.remove().as_deref(), Ok("Harbour run"));
        assert!(again.remove().is_err() && !again.chosen().own, "the mod's own stay");
        assert_eq!(Tracks::load(&d).all.len(), 2);
        assert!(d.join("tracks/removed/Harbour run.txt").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn the_mods_tracks_and_every_choice_can_be_raced() {
        let mut t = Tracks::load(Path::new("nowhere at all"));
        for _ in 0..2 {
            let c = t.chosen().clone();
            assert_eq!(read(&write(&c)), Some((c.laps, c.points)), "{}", c.name);
            t.next();
        }
        assert_eq!((t.at, t.laps), (0, 3));
        let laps: Vec<u8> = (0..9).map(|_| { t.next_laps(); t.laps }).collect();
        assert_eq!(laps, [4, 5, 6, 7, 8, 9, 1, 2, 3]);
    }

    #[test]
    fn a_file_with_nonsense_is_passed_over() {
        let good = "# mine\nlaps=2\n0 0 0\n0 100 0\n100 100 0\n";
        assert_eq!(read(good).map(|r| (r.0, r.1.len())), Some((2, 3)));
        let many: String = (0..33).map(|i| format!("{} 0 0\n", i * 100)).collect();
        for bad in ["", "0 0 0\n0 100 0", "laps=0\n0 0 0\n0 100 0\n100 100 0", "laps=10\n0 0 0\n0 100 0\n100 100 0", "0 0 0\n0 1 0\n100 100 0",
            "0 0\n0 100 0\n100 100 0", "0 0 NaN\n0 100 0\n100 100 0", "0 0 0\n0 1e9 0\n100 100 0", "0 0 0\n0 100 0\n100 100 0\nhello", &many] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_track_has_room_for_as_many_waypoints_as_a_race_carries() {
        let mut t = Tracks::load(Path::new("nowhere at all"));
        t.begin();
        for i in 0..MOST_POINTS {
            assert_eq!(t.put([i as f32 * 50.0, 0.0, 0.0]), Ok(()));
        }
        assert!(t.put([-500.0, 0.0, 0.0]).is_err());
        assert!((0..=MOST_POINTS).all(|n| { t.draft = Some(vec![[0.0; 3]; n]); t.hint().is_some() }));
        t.give_up();
        assert_eq!((t.making(), t.hint()), (None, None));
    }
}
