use crate::{
    game::{self, Entity},
    link::Log,
};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub const TAG: u8 = 12;
const LIMIT: usize = 48;
/// Said once when a piece of a friend's clothes can't be put on here: shown under the menu's list, so it fits there.
const NEEDS_KIT: &str = "A piece of their clothes is left out: only street people wear it";
const TURNED_OFF: &str = "Shared clothes are off until a restart: the game failed";
const ITEMS: &[(u32, u8)] = include!("garments.in");
static FAILED: AtomicBool = AtomicBool::new(false);

type Kit = (u32, u32, u8, u64);
static KITS: &[Kit] = include!("kits.in");

fn kits(id: u32) -> &'static [Kit] {
    let lo = KITS.partition_point(|row| row.0 < id);
    let hi = KITS.partition_point(|row| row.0 <= id);
    &KITS[lo..hi]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Piece {
    id: u32,
    pack: u32,
}

impl Piece {
    fn regular(id: u32) -> Self {
        Self { id, pack: 0 }
    }

    fn read(raw: u64) -> Option<Self> {
        let id = raw as u32;
        let pack = (raw >> 32) as u32;
        if regular_category(id).is_some() {
            return Some(Self::regular(id));
        }
        let choices = kits(id);
        // Older saved looks can lack a key. Use the catalog's first entry,
        // the same fallback as Kerosene. Unknown packs never cross the wire.
        let row = choices
            .iter()
            .find(|k| k.1 == pack)
            .or_else(|| choices.first())?;
        Some(Self { id, pack: row.1 })
    }

    fn kit(self) -> Option<&'static Kit> {
        kits(self.id).iter().find(|row| row.1 == self.pack)
    }
    fn category(self) -> Option<u8> {
        if self.pack == 0 {
            regular_category(self.id)
        } else {
            self.kit().map(|row| row.2)
        }
    }
}

fn regular_category(id: u32) -> Option<u8> {
    if id == 0xFC2EF652 {
        return Some(15);
    }
    if matches!(id, 0x7F442986 | 0x33C11108) {
        return Some(9);
    }
    ITEMS
        .binary_search_by_key(&id, |p| p.0)
        .ok()
        .map(|i| ITEMS[i].1)
}

#[derive(Debug, PartialEq, Clone)]
struct Outfit {
    model: u64,
    items: Vec<Piece>,
}

impl Outfit {
    fn encode(&self, time: u32) -> Vec<u8> {
        let mut p = vec![TAG, self.items.len() as u8];
        p.extend(time.to_le_bytes());
        p.extend(self.model.to_le_bytes());
        for id in &self.items {
            p.extend(id.id.to_le_bytes());
            p.extend(id.pack.to_le_bytes());
        }
        p
    }
    fn decode(p: &[u8]) -> Option<(u32, Self)> {
        if p.len() < 22
            || p.len() > 14 + 8 * LIMIT
            || p[0] != TAG
            || p.len() != 14 + 8 * usize::from(p[1])
        {
            return None;
        }
        let time = u32::from_le_bytes(p[2..6].try_into().ok()?);
        let model = u64::from_le_bytes(p[6..14].try_into().ok()?);
        if model == 0 {
            return None;
        }
        let mut items = Vec::new();
        for bytes in p[14..].chunks_exact(8) {
            let id = Piece {
                id: u32::from_le_bytes(bytes[..4].try_into().ok()?),
                pack: u32::from_le_bytes(bytes[4..].try_into().ok()?),
            };
            id.category()?;
            if items.last().is_some_and(|last: &Piece| last.id >= id.id) {
                return None;
            }
            items.push(id);
        }
        Some((time, Self { model, items }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Wear(Piece),
    Remove(Piece),
}

// Equip first. Never strip a default shirt or trousers just because a snapshot lacks them, except a
// top when the snapshot has trousers and no top: the player is bare-chested.
// Only clear obsolete accessories or garments with a confirmed same-category replacement.
// A piece the copy won't take (it is in `skip` by now) keeps the old clothes on, but no longer the old hat,
// glasses or bag: one refused garment kept those on for good (FasterMP #38, outfit.rs, GPL-3.0-or-later).
fn difference(want: &Outfit, have: &Outfit, skip: &[Change]) -> Option<Change> {
    if want.model != have.model || want.items.is_empty() {
        return None;
    }
    if let Some(&piece) = want
        .items
        .iter()
        .filter(|&&p| !have.items.contains(&p) && !skip.contains(&Change::Wear(p)))
        .min_by_key(|p| match p.category() {
            Some(9) => 0,
            Some(19) => 2,
            _ => 1,
        })
    {
        return Some(Change::Wear(piece));
    }
    if !want.items.iter().all(|id| have.items.contains(id)) {
        return extra(want, have, skip);
    }
    let worn = |c: std::ops::RangeInclusive<u8>| want.items.iter().any(|p| p.category().is_some_and(|k| c.contains(&k)));
    let bare = worn(10..=14) && !worn(0..=9);
    for &id in &have.items {
        if want.items.iter().any(|p| p.id == id.id) || skip.contains(&Change::Remove(id)) {
            continue;
        }
        let Some(cat) = id.category() else { continue };
        if accessory(cat)
            || bare && cat <= 6
            || want
                .items
                .iter()
                .any(|&new| new.category() == Some(cat) && have.items.contains(&new))
        {
            return Some(Change::Remove(id));
        }
    }
    None
}

/// Hats, helmets, masks, glasses, headphones, jewellery, watches, gloves, bags, body armour, and the tails
/// of costumes: what comes off without undressing anybody. The numbers are Kerosene's categories.
fn accessory(category: u8) -> bool {
    matches!(category, 17..=28 | 31)
}

fn extra(want: &Outfit, have: &Outfit, skip: &[Change]) -> Option<Change> {
    if !want.items.iter().any(|p| p.category().is_some_and(|c| (7..=14).contains(&c))) {
        return None;
    }
    let refused = |c| want.items.iter().any(|p| p.category() == Some(c) && !have.items.contains(p));
    let gone = have.items.iter().find(|p| {
        p.category().is_some_and(|c| accessory(c) && !refused(c))
            && !want.items.iter().any(|w| w.id == p.id)
            && !skip.contains(&Change::Remove(**p))
    });
    gone.map(|p| Change::Remove(*p))
}

#[cfg(target_os = "linux")]
use crate::linux::c::{wardrobe_change, wardrobe_check, wardrobe_read};
#[cfg(target_env = "msvc")]
unsafe extern "C" {
    fn wardrobe_check(base: usize) -> i32;
    fn wardrobe_read(base: usize, who: &Entity, items: *mut u64, capacity: u32) -> i32;
    fn wardrobe_change(
        base: usize,
        who: &Entity,
        commands: &game::ClothingCommands,
        item: u32,
        pack: u32,
        donor: u64,
        remove: i32,
        request: i32,
        extras: i32,
    ) -> i32;
}

struct Engine {
    base: usize,
    commands: game::ClothingCommands,
}
impl Engine {
    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    fn open() -> Option<Self> {
        let (base, 0x0B06D000) = crate::boot::game()? else {
            return None;
        };
        // SAFETY: boot checked the build stamp and module mapping. Check all entry points.
        if unsafe { wardrobe_check(base as usize) } != 1 {
            return None;
        }
        Some(Self {
            base: base as usize,
            commands: game::clothing_commands()?,
        })
    }
    #[cfg(not(any(target_env = "msvc", target_os = "linux")))]
    fn open() -> Option<Self> {
        None
    }

    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    fn read(&self, e: Entity) -> Result<Option<Outfit>, &'static str> {
        let mut ids = vec![0; 512];
        // SAFETY: the C reader bounds the count by this buffer length and retains no pointers.
        let count = game::watched("reading an outfit", || unsafe { wardrobe_read(self.base, &e, ids.as_mut_ptr(), ids.len() as u32) }, |r| *r >= 0).unwrap_or(-1);
        if count < 0 {
            return Err("component read failed");
        }
        if count == 0 {
            return Ok(None);
        }
        ids.truncate(count as usize);
        let mut ids: Vec<_> = ids.into_iter().filter_map(Piece::read).collect();
        ids.sort_unstable();
        ids.dedup_by_key(|p| p.id);
        if ids.len() > LIMIT {
            return Ok(None);
        }
        Ok(Some(Outfit {
            model: game::model(e),
            items: ids,
        }))
    }
    #[cfg(not(any(target_env = "msvc", target_os = "linux")))]
    fn read(&self, _: Entity) -> Result<Option<Outfit>, &'static str> {
        Ok(None)
    }

    #[cfg(any(target_env = "msvc", target_os = "linux"))]
    fn apply(&self, e: Entity, change: Change, request: bool, extras: bool) -> i32 {
        let (piece, remove) = match change {
            Change::Wear(id) => (id, 0),
            Change::Remove(id) => (id, 1),
        };
        let donor = piece.kit().map_or(0, |k| k.3);
        // SAFETY: only called on the script thread with the current stand-in and catalog IDs.
        unsafe {
            wardrobe_change(
                self.base,
                &e,
                &self.commands,
                piece.id,
                piece.pack,
                donor,
                remove,
                request as i32,
                extras as i32,
            )
        }
    }
    #[cfg(not(any(target_env = "msvc", target_os = "linux")))]
    fn apply(&self, _: Entity, _: Change, _: bool, _: bool) -> i32 {
        -1
    }
}

#[derive(Default)]
struct Fit {
    target: Option<Entity>,
    after: f64,
    pending: Option<(Change, f64, f64)>,
    skip: Vec<Change>,
    attempts: Vec<Change>,
    matched: bool,
}

#[derive(Default)]
pub struct Sync {
    pub notice: Option<&'static str>,
    needs_kit: bool,
    engine: Option<Engine>,
    next_read: f64,
    next_fit: f64,
    local: Option<Outfit>,
    remote: Option<(u32, f64, Outfit)>,
    fit: Fit,
}
impl Sync {
    pub fn retry(&mut self) {
        self.fit = Fit::default();
        self.needs_kit = false;
    }

    pub fn status(&self, now: f64) -> String {
        if FAILED.load(Relaxed) {
            return "outfits: disabled".into();
        }
        let mine = self.local.as_ref().map_or(0, |o| o.items.len());
        let incoming = self
            .remote
            .as_ref()
            .filter(|(_, at, _)| now - at <= 5000.0)
            .map_or_else(
                || "waiting".to_string(),
                |(_, _, o)| o.items.len().to_string(),
            );
        let state = if self.needs_kit {
            "kit needs extras"
        } else if self.fit.matched {
            "checked"
        } else {
            "pending"
        };
        format!(
            "outfits: mine {mine}, friend {incoming}, {state}, skipped {}",
            self.fit.skip.len()
        )
    }

    fn sample(&mut self, now: f64, current: Option<Outfit>) -> Option<Vec<u8>> {
        let stable = current == self.local;
        self.local = current;
        self.local
            .as_ref()
            .filter(|look| stable && look.model != 0 && !look.items.is_empty())
            .map(|look| look.encode(now as u32))
    }

    pub fn receive(&mut self, now: f64, p: &[u8]) {
        let Some((stamp, outfit)) = Outfit::decode(p) else {
            return;
        };
        if let Some((last, at, old)) = &self.remote {
            if now - at < 5000.0 && stamp.wrapping_sub(*last) as i32 <= 0 {
                return;
            }
            if *old != outfit || now - at >= 5000.0 {
                self.retry()
            }
        }
        self.remote = Some((stamp, now, outfit));
    }

    pub fn tick(
        &mut self,
        now: f64,
        me: Entity,
        target: Option<Entity>,
        testing: bool,
        extras: bool,
        log: &Log,
    ) -> Option<Vec<u8>> {
        self.when_due(now, log, |s| s.step(now, me, target, testing, extras, log))
    }

    pub fn tell(&mut self, now: f64, me: Entity, log: &Log) -> Option<Vec<u8>> {
        if now < self.next_read {
            return None;
        }
        self.when_due(now, log, |s| {
            s.open(log)?;
            s.read_own(now, me, false, log)
        })
    }

    pub fn dress(&mut self, now: f64, me: Entity, target: Option<Entity>, extras: bool, log: &Log) {
        if self.remote.is_none() || target.is_none() && self.fit.target.is_none() {
            return;
        }
        self.when_due(now, log, |s| {
            s.open(log)?;
            s.fit_on(now, me, target, extras, log).map(|()| None)
        });
    }

    fn when_due(&mut self, now: f64, log: &Log, step: impl FnOnce(&mut Self) -> Result<Option<Vec<u8>>, &'static str>) -> Option<Vec<u8>> {
        if FAILED.load(Relaxed) || now < self.next_fit || !crate::turns::may(crate::turns::Job::Outfit) {
            return None;
        }
        self.next_fit = now + 250.0;
        match step(self) {
            Ok(packet) => packet,
            Err(reason) => {
                FAILED.store(!cfg!(test), Relaxed);
                self.notice = Some(TURNED_OFF);
                log(&format!("outfits disabled for this session: {reason}"));
                None
            }
        }
    }

    fn step(
        &mut self,
        now: f64,
        me: Entity,
        target: Option<Entity>,
        testing: bool,
        extras: bool,
        log: &Log,
    ) -> Result<Option<Vec<u8>>, &'static str> {
        self.open(log)?;
        let packet = self.read_own(now, me, testing, log)?;
        self.fit_on(now, me, target, extras, log)?;
        Ok(packet)
    }

    fn open(&mut self, log: &Log) -> Result<(), &'static str> {
        if self.engine.is_none() {
            self.engine = Engine::open();
            self.engine
                .as_ref()
                .ok_or("requires Xbox 1.0.2.1, MSVC and both clothing commands")?;
            log("outfits: build and clothing commands checked");
        }
        Ok(())
    }

    fn read_own(&mut self, now: f64, me: Entity, testing: bool, log: &Log) -> Result<Option<Vec<u8>>, &'static str> {
        let mut packet = None;
        if now >= self.next_read && game::alive(me) {
            self.next_read = now + 1000.0;
            let worn = self.engine.as_ref().unwrap().read(me)?;
            if self.local != worn {
                log(&format!(
                    "outfits: {} recognized local items",
                    worn.as_ref().map_or(0, |x| x.items.len())
                ));
            }
            if let Some(bytes) = self.sample(now, worn) {
                if testing {
                    self.receive(now, &bytes)
                } else {
                    packet = Some(bytes)
                }
            }
        }
        Ok(packet)
    }

    fn fit_on(&mut self, now: f64, me: Entity, target: Option<Entity>, extras: bool, log: &Log) -> Result<(), &'static str> {
        if self.fit.target != target {
            self.fit = Fit {
                target,
                after: now + 1000.0,
                ..Default::default()
            };
        }
        let Some(e) = target.filter(|&e| e != me) else {
            return Ok(());
        };
        let Some((_, at, want)) = &self.remote else {
            return Ok(());
        };
        let fit = &mut self.fit;
        if now - at > 5000.0
            || now < fit.after
            || !game::alive(e)
            || !game::steady(e)
            || game::in_vehicle(e)
            || game::model(e) != want.model
        {
            return Ok(());
        }
        if !game::still(e) {
            self.next_fit = now;
            return Ok(());
        }
        let engine = self.engine.as_ref().unwrap();
        let Some(have) = engine.read(e)? else {
            return Ok(());
        };
        let Some(change) = difference(want, &have, &fit.skip) else {
            if !fit.matched {
                let found = want
                    .items
                    .iter()
                    .filter(|id| have.items.contains(id))
                    .count();
                log(&format!(
                    "outfits: {found}/{} requested items on friend, {} skipped",
                    want.items.len(),
                    fit.skip.len()
                ));
                fit.matched = true;
            }
            fit.attempts.clear();
            fit.pending = None;
            fit.after = now + 1500.0;
            return Ok(());
        };
        fit.matched = false;
        let (start, last) = match fit.pending {
            Some((op, start, last)) if op == change => (start, last),
            _ => (now, f64::NEG_INFINITY),
        };
        if now - start > 12000.0 || fit.attempts.iter().filter(|&&op| op == change).count() >= 2 {
            log(&format!("outfits: {change:?} not confirmed, skipping"));
            fit.skip.push(change);
            fit.pending = None;
            return Ok(());
        }
        let request = now - last >= 1000.0;
        if game::player() != Some(me) || !game::alive(e) || game::model(e) != want.model {
            return Ok(());
        }
        let result = game::watched("outfit change", || engine.apply(e, change, request, extras), |r| *r > 0);
        match result.unwrap_or(-1) {
            0 => {
                log(&format!("outfits: {change:?} refused"));
                fit.skip.push(change);
                fit.pending = None;
            }
            1 => fit.pending = Some((change, start, if request { now } else { last })),
            2 => {
                fit.attempts.push(change);
                fit.pending = None;
                fit.after = now + 1500.0;
            }
            3 => {
                if !self.needs_kit {
                    self.notice = Some(NEEDS_KIT);
                    self.needs_kit = true;
                }
                log(&format!(
                    "outfits: {change:?} needs an NPC kit, left out"
                ));
                fit.skip.push(change);
                fit.pending = None;
            }
            _ => return Err("item loader or clothing command faulted"),
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn test_packet() -> Vec<u8> {
    let mut items: Vec<_> = ITEMS[..LIMIT - 2]
        .iter()
        .map(|x| Piece::regular(x.0))
        .collect();
    items.push(Piece::read(0x408405AA).unwrap());
    items.push(Piece::read(0xD9E5EE46_C69879C5).unwrap());
    items.sort_unstable();
    Outfit { model: 123, items }.encode(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(cat: u8) -> Piece {
        Piece::regular(ITEMS.iter().find(|p| p.1 == cat).expect("an item").0)
    }

    #[test]
    fn a_bare_chest_takes_the_top_off_but_a_missing_read_does_not() {
        let (shirt, pants, shoes) = (first(0), first(10), first(15));
        let have = Outfit { model: 1, items: vec![shirt, pants, shoes] };
        let bare = Outfit { model: 1, items: vec![pants, shoes] };
        assert_eq!(difference(&bare, &have, &[]), Some(Change::Remove(shirt)));
        let little = Outfit { model: 1, items: vec![shoes] };
        assert_eq!(difference(&little, &Outfit { model: 1, items: vec![shirt, shoes] }, &[]), None);
        let dressed = Outfit { model: 1, items: vec![shirt, pants, shoes] };
        assert_eq!(difference(&dressed, &have, &[]), None);
    }

    #[test]
    fn what_the_clothes_say_fits_the_menu() {
        for text in [NEEDS_KIT, TURNED_OFF] {
            assert!(crate::menu::tests::fits_under_the_list(text, 0.28), "{text}");
        }
    }

    fn look(ids: &[Piece]) -> Outfit {
        Outfit {
            model: 123,
            items: ids.to_vec(),
        }
    }
    fn item(cat: u8, n: usize) -> Piece {
        Piece::regular(ITEMS.iter().filter(|x| x.1 == cat).nth(n).unwrap().0)
    }

    #[test]
    fn catalog_is_sorted_and_excludes_body_and_cosmetic_groups() {
        assert!(ITEMS.windows(2).all(|p| p[0].0 < p[1].0));
        assert!(
            ITEMS
                .iter()
                .all(|&(id, c)| id != 0 && c < 29 && !matches!(id, 0xF31883A7 | 0x28B9713F))
        );
    }
    #[test]
    fn kit_catalog_only_maps_known_garments_and_packs() {
        let mut seen = std::collections::HashSet::new();
        assert!(KITS.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        for &(id, pack, category, _) in KITS {
            assert!(seen.insert((id, pack)));
            assert!(!matches!(id, 0 | 0xF31883A7 | 0x28B9713F));
            assert_ne!(pack, 0);
            assert!(category < 29 || category == 31);
            assert!(regular_category(id).is_none());
            let piece = Piece::read((u64::from(pack) << 32) | u64::from(id)).unwrap();
            assert_eq!(piece, Piece { id, pack });
            assert_eq!(piece.category(), Some(category));
        }
    }

    #[test]
    fn costume_is_sent_before_accessories_and_mask_goes_on_last() {
        let suit = Piece::read(0x408405AA).unwrap();
        let mask = Piece::read(0xD9E5EE46_C69879C5).unwrap();
        let tail = Piece::read(0x5E478C3C).unwrap();
        let gloves = Piece::read(0xB9936C3B).unwrap();
        let shoes = Piece::read(0x7C92E429).unwrap();
        assert_ne!(suit.kit().unwrap().3, 0);
        assert_ne!(Piece::read(0x6515CECD).unwrap().kit().unwrap().3, 0);
        let mut desired = look(&[mask, shoes, gloves, tail, suit]);
        desired.items.sort_unstable();
        let mut sender = Sync::default();
        assert!(sender.sample(1., Some(desired.clone())).is_none());
        let packet = sender.sample(1001., Some(desired.clone())).unwrap();
        let mut receiver = Sync::default();
        receiver.receive(30., &packet);
        let want = &receiver.remote.unwrap().2;
        assert_eq!(*want, desired);
        let mut have = look(&[]);
        for index in 0..5 {
            let Some(Change::Wear(next)) = difference(want, &have, &[]) else {
                panic!("missing piece")
            };
            if index == 0 {
                assert_eq!(next, suit)
            }
            if index == 4 {
                assert_eq!(next, mask)
            }
            have.items.push(next);
        }
        assert_eq!(difference(want, &have, &[]), None);
    }

    #[test]
    fn variant_changes_cannot_remove_the_new_color_or_inject_unknown_packs() {
        let a = Piece::read(0xD9E5EE46_C69879C5).unwrap();
        let b = Piece::read(0x44E21C90_C69879C5).unwrap();
        assert_ne!(a, b);
        assert_eq!(
            difference(&look(&[b]), &look(&[a]), &[]),
            Some(Change::Wear(b))
        );
        assert_eq!(difference(&look(&[b]), &look(&[a, b]), &[]), None);
        for invalid in [
            vec![a, b],
            vec![Piece {
                id: a.id,
                pack: 0x12345678,
            }],
            vec![Piece::regular(a.id)],
            vec![Piece {
                pack: b.pack,
                ..item(1, 0)
            }],
        ] {
            assert!(Outfit::decode(&look(&invalid).encode(7)).is_none());
        }
    }

    #[test]
    fn snapshots_are_bounded_and_complete() {
        assert_eq!(Outfit::decode(&test_packet()).unwrap().1.items.len(), LIMIT);
        let all = look(
            &ITEMS[..LIMIT]
                .iter()
                .map(|x| Piece::regular(x.0))
                .collect::<Vec<_>>(),
        );
        let bytes = all.encode(1234);
        assert_eq!(Outfit::decode(&bytes), Some((1234, all)));
        for i in 0..bytes.len() {
            assert!(Outfit::decode(&bytes[..i]).is_none())
        }
        let a = item(1, 0);
        for ids in [
            vec![],
            vec![Piece::regular(0)],
            vec![a, a],
            vec![item(1, 1), a],
            ITEMS[..LIMIT + 1]
                .iter()
                .map(|x| Piece::regular(x.0))
                .collect(),
        ] {
            assert!(Outfit::decode(&look(&ids).encode(1)).is_none())
        }
    }
    #[test]
    fn skips_transient_reads_and_repeats_stable_snapshots() {
        let mut s = Sync::default();
        let a = Some(look(&[item(0, 0)]));
        assert!(s.sample(1., a.clone()).is_none());
        assert!(s.sample(2., None).is_none());
        assert!(s.sample(3., a.clone()).is_none());
        assert!(s.sample(4., a.clone()).is_some());
        assert!(s.sample(5., a).is_some());
        assert!(s.sample(6., Some(look(&[item(1, 0)]))).is_none());
    }
    #[test]
    fn lost_reordered_and_restarted_sessions() {
        let mut s = Sync::default();
        let a = look(&[item(0, 0)]);
        let b = look(&[item(1, 0)]);
        s.receive(1., &a.encode(100));
        s.fit.skip.push(Change::Wear(item(0, 0)));
        s.receive(2., &b.encode(90));
        s.receive(3., &a.encode(200));
        assert_eq!(s.fit.skip.len(), 1);
        s.receive(6000., &b.encode(1));
        assert_eq!(s.remote.unwrap().2, b);
        assert!(s.fit.skip.is_empty());
    }
    #[test]
    fn no_removal_until_replacements_are_visible() {
        let (shirt, old, hat) = (item(0, 0), item(0, 1), item(17, 0));
        let want = look(&[shirt]);
        let have = look(&[old, hat]);
        assert_eq!(difference(&want, &have, &[]), Some(Change::Wear(shirt)));
        assert_eq!(difference(&want, &have, &[Change::Wear(shirt)]), None);
        assert_eq!(
            difference(&want, &look(&[shirt, old, hat]), &[]),
            Some(Change::Remove(old))
        );
        assert_eq!(
            difference(&want, &look(&[shirt, hat]), &[]),
            Some(Change::Remove(hat))
        );
        assert_eq!(difference(&want, &look(&[shirt, item(10, 0)]), &[]), None);
        assert_eq!(difference(&want, &Outfit { model: 2, ..have }, &[]), None);
        assert_eq!(difference(&want, &want, &[]), None);
    }
    #[test]
    fn a_refused_garment_keeps_clothes_on_but_not_hats_glasses_and_bags() {
        let (jacket, pants) = (item(4, 0), item(10, 0));
        let (old, old_pants, shoes) = (item(4, 1), item(10, 1), item(15, 0));
        let extras = [item(17, 0), item(20, 0), item(27, 0)];
        let want = look(&[jacket, pants]);
        let mut have = look(&[old, old_pants, shoes, extras[0], extras[1], extras[2], pants]);
        assert_eq!(difference(&want, &have, &[]), Some(Change::Wear(jacket)));
        let mut skip = vec![Change::Wear(jacket)];
        for off in extras {
            assert_eq!(difference(&want, &have, &skip), Some(Change::Remove(off)));
            have.items.retain(|p| *p != off);
        }
        assert_eq!(difference(&want, &have, &skip), None);
        have.items.extend(extras);
        skip.push(Change::Remove(extras[0]));
        assert_eq!(difference(&want, &have, &skip), Some(Change::Remove(extras[1])));
    }
    #[test]
    fn an_accessory_stays_when_its_own_replacement_is_refused_or_they_still_wear_it() {
        let (jacket, pants, hat, new_hat, glasses) = (item(4, 0), item(10, 0), item(17, 0), item(17, 1), item(20, 0));
        let have = look(&[pants, hat, glasses]);
        let skip = [Change::Wear(jacket), Change::Wear(new_hat)];
        assert_eq!(difference(&look(&[jacket, pants, new_hat, glasses]), &have, &skip), None);
        assert_eq!(difference(&look(&[jacket, pants, hat, glasses]), &have, &skip), None);
        assert_eq!(difference(&look(&[jacket, pants, new_hat]), &have, &skip), Some(Change::Remove(glasses)));
    }
    #[test]
    fn a_read_without_anything_on_the_legs_takes_nothing_off() {
        let (jacket, shoes, hat) = (item(4, 0), item(15, 0), item(17, 0));
        let have = look(&[shoes, hat]);
        assert_eq!(difference(&look(&[jacket, shoes]), &have, &[Change::Wear(jacket)]), None);
    }
    #[cfg(target_env = "msvc")]
    #[test]
    fn rejects_unknown_executable_before_calling_game() {
        let unrelated = vec![0u8; 0x526E340 + 16];
        // SAFETY: the buffer spans all signature offsets.
        assert_eq!(unsafe { wardrobe_check(unrelated.as_ptr() as usize) }, 0);
    }

    #[test]
    fn nothing_sent_ends_the_game() {
        let (mut theirs, have) = (Sync::default(), Outfit { model: 123, items: vec![first(0), first(10), first(15)] });
        let mut two = [item(1, 0), item(10, 0)];
        two.sort();
        crate::state::shaken(&[test_packet(), look(&two).encode(5)], |b| {
            if let Some((_, o)) = Outfit::decode(b) {
                assert!(o.items.len() <= LIMIT && o.items.windows(2).all(|p| p[0].id < p[1].id));
                difference(&o, &have, &[]);
            }
            theirs.receive(0.0, b);
        });
    }
}
