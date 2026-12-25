use std::collections::VecDeque;
use std::hash::{BuildHasher, Hasher, RandomState};

use crate::game::{self, Entity, call, exists};
use crate::motion::distance;
use crate::state::{self, State};

const TAG: [u8; 2] = [4, 1];
const MOST_A_HIT: u16 = 150;
const MOST_A_SECOND: u16 = 300;
const MOST_HITS: usize = 16;
const DEEP: u16 = 5000;
const OURS_MS: f64 = 1500.0;
const SOON_MS: f64 = 150.0;
const LEFT_CAR_MS: f64 = 3000.0;
const OWED_MS: f64 = 1000.0;
const CLOSE: f32 = 60.0;
const CIVILIANS: u32 = 0x02B8_FA80;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Life {
    pvp: bool,
    life: u16,
    health: u16,
    max: u16,
}

impl Life {
    fn most(&self) -> u16 {
        self.max.max(self.health).clamp(MOST_A_SECOND, MOST_A_HIT * MOST_HITS as u16)
    }

    fn share(&self) -> Option<f32> {
        (self.max > 0).then(|| (f32::from(self.health) / f32::from(self.max)).min(1.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    seq: u32,
    life: u16,
    damage: u16,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Packet {
    from: u32,
    to: u32,
    n: u32,
    got: u32,
    life: Life,
    hits: Vec<Hit>,
}

fn take<const N: usize>(b: &mut &[u8]) -> Option<[u8; N]> {
    let (head, rest) = b.split_first_chunk::<N>()?;
    *b = rest;
    Some(*head)
}

impl Packet {
    fn encode(&self) -> Vec<u8> {
        let mut b = TAG.to_vec();
        [self.from, self.to, self.n, self.got].iter().for_each(|v| b.extend(v.to_le_bytes()));
        b.push(self.life.pvp.into());
        [self.life.life, self.life.health, self.life.max].iter().for_each(|v| b.extend(v.to_le_bytes()));
        for h in &self.hits {
            b.extend(h.seq.to_le_bytes());
            b.extend(h.life.to_le_bytes());
            b.extend(h.damage.to_le_bytes());
        }
        b
    }

    fn decode(mut b: &[u8]) -> Option<Packet> {
        let b = &mut b;
        if take(b)? != TAG {
            return None;
        }
        let mut long = || take(b).map(u32::from_le_bytes);
        let (from, to, n, got) = (long()?, long()?, long()?, long()?);
        let pvp = match take(b)? {
            [0] => false,
            [1] => true,
            _ => return None,
        };
        let mut short = || take(b).map(u16::from_le_bytes);
        let life = Life { pvp, life: short()?, health: short()?, max: short()? };
        let mut hits: Vec<Hit> = Vec::new();
        while !b.is_empty() {
            let h = Hit { seq: u32::from_le_bytes(take(b)?), life: u16::from_le_bytes(take(b)?), damage: u16::from_le_bytes(take(b)?) };
            let last = hits.last().map_or(0, |h| h.seq);
            if h.seq <= last || !(1..=MOST_A_HIT).contains(&h.damage) || hits.len() == MOST_HITS {
                return None;
            }
            hits.push(h);
        }
        (from != 0).then_some(Packet { from, to, n, got, life, hits })
    }
}

struct Exchange {
    me: u32,
    n: u32,
    made: u32,
    open: VecDeque<Hit>,
    them: u32,
    gone: VecDeque<u32>,
    heard: u32,
    got: u32,
    theirs: Life,
    taken: VecDeque<(f64, u16)>,
}

impl Exchange {
    fn new(me: u32) -> Self {
        Exchange {
            me: me.max(1), n: 0, made: 0, open: VecDeque::new(), them: 0, gone: VecDeque::new(), heard: 0, got: 0,
            theirs: Life::default(), taken: VecDeque::new(),
        }
    }

    fn hit(&mut self, damage: u16) {
        let mut left = damage.min(self.theirs.most());
        while left > 0 && self.open.len() < 4 * MOST_HITS {
            let damage = left.min(MOST_A_HIT);
            left -= damage;
            self.made += 1;
            self.open.push_back(Hit { seq: self.made, life: self.theirs.life, damage });
        }
    }

    fn packet(&mut self, mine: Life) -> Packet {
        self.n += 1;
        let hits = self.open.iter().take(MOST_HITS).copied().collect();
        Packet { from: self.me, to: self.them, n: self.n, got: self.got, life: mine, hits }
    }

    fn hear(&mut self, now: f64, p: &Packet, mine: Life) -> u16 {
        if p.from == self.me || self.gone.contains(&p.from) {
            return 0;
        }
        if p.from != self.them {
            if self.them != 0 {
                self.gone.push_back(self.them);
                if self.gone.len() > 64 {
                    self.gone.pop_front();
                }
            }
            (self.them, self.heard, self.got) = (p.from, 0, 0);
            self.open.clear();
        }
        if p.n > self.heard {
            (self.heard, self.theirs) = (p.n, p.life);
        }
        if p.to != self.me {
            return 0;
        }
        if p.got <= self.made {
            self.open.retain(|h| h.seq > p.got);
        }
        let mut damage = 0;
        for h in &p.hits {
            if h.seq > self.got {
                self.got = h.seq;
                if mine.pvp && p.life.pvp && h.life == mine.life && mine.health > 0 {
                    damage += self.allow(now, h.damage, mine.most());
                }
            }
        }
        damage
    }

    fn allow(&mut self, now: f64, damage: u16, most: u16) -> u16 {
        self.taken.retain(|(at, _)| now - at < 1000.0);
        let sum: u16 = self.taken.iter().map(|t| t.1).sum();
        let damage = damage.min(MOST_A_HIT).min(most.saturating_sub(sum));
        if damage > 0 {
            self.taken.push_back((now, damage));
        }
        damage
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cause {
    Ours,
    Others,
    Nobody,
    Unknown,
}

fn cause(culprits: Option<&[usize]>, ours: &[usize]) -> Cause {
    match culprits {
        None => Cause::Unknown,
        Some([]) => Cause::Nobody,
        Some(c) if c.iter().any(|c| ours.contains(c)) => Cause::Ours,
        Some(_) => Cause::Others,
    }
}

#[derive(Default)]
struct Blame {
    at: Option<f64>,
    proven: bool,
}

impl Blame {
    fn share(&mut self, now: f64, cause: Cause, lost: u16, attacked: bool, health: u16) -> u16 {
        if cause == Cause::Ours {
            (self.at, self.proven) = (Some(now), true);
        }
        if lost == 0 {
            return 0;
        }
        let ours = self.at.is_some_and(|t| now - t < SOON_MS);
        if cause != Cause::Ours {
            self.at = None;
        }
        match cause {
            Cause::Ours => lost,
            Cause::Others => 0,
            Cause::Nobody if self.proven => if ours { lost } else { 0 },
            Cause::Nobody | Cause::Unknown => if attacked { lost.min(MOST_A_HIT).min(health.saturating_sub(1)) } else { 0 },
        }
    }
}

#[derive(Debug, PartialEq)]
enum Fate {
    Fine,
    Kill,
    Raise,
}

fn fate(friend_dead: bool, down: bool) -> Fate {
    match (friend_dead, down) {
        (true, false) => Fate::Kill,
        (false, true) => Fate::Raise,
        _ => Fate::Fine,
    }
}

#[derive(Default)]
struct Hurt {
    was: Option<(u64, u16)>,
    at: f64,
}

impl Hurt {
    fn see(&mut self, now: f64, model: u64, health: u16) -> bool {
        let was = self.was.replace((model, health));
        let hurt = health > 0 && was.is_some_and(|(m, h)| m == model && h > health) && now - self.at >= 400.0;
        if hurt {
            self.at = now;
        }
        hurt
    }
}

#[derive(Default)]
struct Stand {
    entity: Option<Entity>,
    open: Option<bool>,
    set_at: f64,
    full: u16,
    max: u16,
    changed: Option<u64>,
    braced: bool,
    loose: bool,
    down: bool,
    left: bool,
    raising: bool,
    tried_at: f64,
    tries: u32,
}

impl Stand {
    fn expose(&mut self, me: Entity, e: Entity, first: bool) {
        let group = group_of(me);
        self.changed = Some(group);
        if group != 0 {
            join(e, CIVILIANS.into());
            if group_of(e) != u64::from(CIVILIANS) {
                join(e, group);
            }
            if exists("SET_ENTITY_CAN_BE_DAMAGED_BY_RELATIONSHIP_GROUP") {
                call("SET_ENTITY_CAN_BE_DAMAGED_BY_RELATIONSHIP_GROUP", &[e.lo, e.hi, 1, group]);
            }
        }
        if !self.braced && !self.loose && !game::limp(e) && !game::blind() {
            switch(e, "SET_PED_CAN_RAGDOLL", false);
            self.braced = true;
        }
        switch(e, "SET_ENTITY_CAN_BE_DAMAGED", true);
        switch(e, "SET_ENTITY_ONLY_DAMAGED_BY_PLAYER", true);
        if first {
            call("SET_PED_MAX_HEALTH", &[e.lo, e.hi, DEEP.into()]);
            set_health(e, DEEP);
            forget_damage(e);
            self.full = game::health(e);
        }
        switch(e, "SET_ENTITY_INVINCIBLE", false);
    }

    fn unbrace(&mut self, e: Entity) {
        if std::mem::take(&mut self.braced) {
            switch(e, "SET_PED_CAN_RAGDOLL", true);
        }
    }

    fn protect(&mut self, e: Entity) {
        switch(e, "SET_ENTITY_INVINCIBLE", true);
        let Some(group) = self.changed.take() else { return };
        switch(e, "SET_ENTITY_ONLY_DAMAGED_BY_PLAYER", false);
        self.unbrace(e);
        if group != 0 {
            join(e, group);
        }
        if close(e) {
            call("SET_PED_MAX_HEALTH", &[e.lo, e.hi, self.max.into()]);
            set_health(e, self.max);
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Me {
    dead: bool,
    health: u16,
    max: u16,
}
fn read_me(me: Entity) -> Me {
    game::once("vitals", me, || Me { dead: game::dead(me), health: game::health(me), max: max_health(me) })
}

pub struct Vitals {
    talk: Exchange,
    mine: Life,
    dead: bool,
    sent: Option<(f64, Life)>,
    owed: (f64, u16),
    attacked_at: f64,
    drove: Option<(Entity, f64)>,
    blame: Blame,
    stand: Stand,
    hurting: Hurt,
    started: u32,
    pub testing: bool,
    dealt: u32,
    hurt: u32,
    ignored: u32,
    /// When the friend last hurt the player, and the player them, and whether they lay dead at the last look.
    hurt_at: f64,
    dealt_at: f64,
    lay: Option<bool>,
}

/// A death this long after a blow is still put down to it.
const BY_MS: f64 = 5000.0;

impl Default for Vitals {
    fn default() -> Self {
        Vitals {
            talk: Exchange::new(RandomState::new().build_hasher().finish() as u32), mine: Life::default(), dead: false, sent: None,
            owed: (0.0, 0), attacked_at: f64::MIN, drove: None, blame: Blame::default(), stand: Stand::default(), hurting: Hurt::default(), started: 0, testing: false, dealt: 0, hurt: 0, ignored: 0,
            hurt_at: f64::MIN, dealt_at: f64::MIN, lay: None,
        }
    }
}

impl Vitals {
    pub fn outgoing(&mut self, now: f64, me: Option<Entity>, pvp: bool) -> Option<Vec<u8>> {
        self.mine.pvp = pvp;
        if let Some(me) = me {
            let is = read_me(me);
            self.see_me(is.dead, is.health, is.max);
        }
        if self.testing {
            self.talk.theirs = self.mine;
            return None;
        }
        if !self.due(now) {
            return None;
        }
        self.sent = Some((now, self.mine));
        Some(self.talk.packet(self.mine).encode())
    }

    fn see_me(&mut self, dead: bool, health: u16, max: u16) {
        if self.dead && !dead {
            self.mine.life = self.mine.life.wrapping_add(1);
        }
        self.dead = dead;
        (self.mine.health, self.mine.max) = (if dead { 0 } else { health }, max);
    }

    fn due(&self, now: f64) -> bool {
        let Some((at, was)) = self.sent else { return true };
        let wait = if !self.talk.open.is_empty() || was != self.mine { 50.0 } else { 500.0 };
        now - at >= wait
    }

    pub fn hear(&mut self, now: f64, packet: &[u8]) -> bool {
        if !packet.starts_with(&TAG) {
            return false;
        }
        if let Some(p) = Packet::decode(packet).filter(|_| !self.testing) {
            let damage = self.talk.hear(now, &p, self.mine);
            if damage > 0 {
                self.owed = (now, self.owed_at(now).saturating_add(damage));
            }
        }
        true
    }

    /// Whether the friend has just died, and by the player.
    pub fn died(&mut self, now: f64, dead: bool) -> Option<bool> {
        let was = self.lay.replace(dead);
        (dead && was == Some(false)).then(|| now - self.dealt_at < BY_MS)
    }
    /// How long ago they hurt the player, if that is what killed them now.
    pub fn killed_me(&self, now: f64) -> Option<f64> {
        Some(now - self.hurt_at).filter(|t| *t < BY_MS)
    }

    fn owed_at(&self, now: f64) -> u16 {
        if now - self.owed.0 < OWED_MS { self.owed.1 } else { 0 }
    }

    pub fn pvp_on(&self) -> bool {
        self.mine.pvp && self.talk.theirs.pvp
    }

    pub fn run(&mut self, now: f64, me: Entity, character: Option<Entity>, friend: Option<&State>, shown: bool) {
        self.take_damage(now, me);
        if self.pvp_on() && game::once("attacking", me, || attacking(me)) {
            self.attacked_at = now;
        }
        if self.pvp_on() && let Some((car, _)) = game::once("ride", me, || game::ride(me)).filter(|r| r.1 == game::DRIVER) {
            self.drove = Some((car, now));
        }
        let Some(e) = character.filter(|e| game::alive(*e)) else {
            self.stand = Stand::default();
            return;
        };
        if self.stand.entity != Some(e) {
            self.stand = Stand { entity: Some(e), ..Stand::default() };
        }
        let Some(f) = friend else { return self.guard(now, me, e, false) };
        let gone = f.flags & state::DEAD != 0;
        let near = close(e);
        let shown = shown && near;
        let down = fallen(e);
        if self.stand.open == Some(true) && !gone {
            self.read_damage(now, me, e, down);
        }
        match fate(gone && shown, down && !gone && near) {
            Fate::Fine if gone && down => {}
            Fate::Fine => {
                self.stand.tries = 0;
                let open = self.pvp_on() && shown && !gone;
                self.guard(now, me, e, open);
            }
            what => self.bring_about(now, e, what),
        }
        self.stand.down = down || (gone && shown);
        // They live again, but too far from here to be raised where they lie.
        self.stand.left = down && !gone && !near;
    }

    /// Their character starts when the friend is hurt, by anyone: the game's own reaction to a blow, set off
    /// with one point of damage from nobody (FasterMP's way, combat.rs), and its health put back at once.
    /// What this player does to it the game shows by itself.
    pub fn flinch(&mut self, now: f64, character: Option<Entity>, friend: Option<&State>, shown: bool) {
        let Some(f) = friend else { return self.hurting = Hurt::default() };
        let hurt = self.hurting.see(now, f.model, f.health);
        let Some(e) = character.filter(|e| hurt && shown && game::alive(*e)) else { return };
        if self.stand.down || f.flags & (state::DEAD | state::IN_VEHICLE) != 0 || now - self.attacked_at < OURS_MS || !close(e) {
            return;
        }
        let health = game::health(e);
        if health < 20 || max_health(e) == 0 || !exists("SET_ENTITY_HEALTH") || game::limp(e) || fallen(e) || !game::still(e) {
            return;
        }
        switch(e, "SET_ENTITY_INVINCIBLE", false);
        game::hurt(e, 1);
        set_health(e, health);
        if self.stand.open == Some(true) {
            self.stand.full = game::health(e);
        } else {
            switch(e, "SET_ENTITY_INVINCIBLE", true);
        }
        forget_damage(e);
        self.started += 1;
    }

    pub fn loosen(&mut self, on: bool) {
        self.stand.loose = on;
        if on && let Some(e) = self.stand.entity.filter(|e| game::alive(*e)) {
            self.stand.unbrace(e);
        }
    }

    pub fn is_down(&self) -> bool {
        self.stand.down
    }

    pub fn needs_new_body(&self) -> bool {
        self.stand.left || self.stand.down && self.stand.raising && self.stand.tries >= 5
    }

    fn take_damage(&mut self, now: f64, me: Entity) {
        let damage = self.owed_at(now);
        self.owed.1 = 0;
        if damage == 0 {
            return;
        }
        let health = game::health(me);
        if health > 0 && !game::dead(me) && !game::blind() {
            set_health(me, health.saturating_sub(damage));
            game::once_more(me);
            self.hurt += u32::from(damage);
            self.hurt_at = now;
        }
    }

    fn read_damage(&mut self, now: f64, me: Entity, e: Entity, down: bool) {
        let left = if down && game::dead(e) { 0 } else { game::health(e) };
        let lost = self.stand.full.saturating_sub(left);
        self.stand.full = self.stand.full.max(left);
        let by = crate::world::hurt_by(e);
        let why = cause(by.as_deref(), &if by.as_ref().is_some_and(|b| !b.is_empty()) { hands(me, still_theirs(self.drove, now), e) } else { Vec::new() });
        let attacked = now - self.attacked_at < OURS_MS;
        let health = self.talk.theirs.health.saturating_sub(self.talk.open.iter().fold(0, |sum, h| h.damage.saturating_add(sum)));
        let told = self.blame.share(now, why, lost, attacked, health);
        if lost == 0 && !down {
            if why == Cause::Ours {
                forget_damage(e);
            }
            return;
        }
        if told > 0 {
            self.dealt += u32::from(told.min(self.talk.theirs.most()));
            self.dealt_at = now;
            if !self.testing {
                self.talk.hit(told);
            }
        }
        if told < lost {
            self.ignored += u32::from(lost - told);
            crate::arms::told("friend's character hurt, not counted as this player's", &format!("{why:?}, just after our shot {attacked}"));
        }
        if down {
            self.stand.open = None;
        } else {
            set_health(e, DEEP);
            self.stand.full = game::health(e);
        }
        forget_damage(e);
    }

    fn bring_about(&mut self, now: f64, e: Entity, what: Fate) {
        let raise = what == Fate::Raise;
        if self.stand.raising != raise {
            (self.stand.raising, self.stand.tries) = (raise, 0);
        }
        if self.stand.tries > 0 && now - self.stand.tried_at < 1000.0 {
            return;
        }
        (self.stand.tried_at, self.stand.open) = (now, None);
        self.stand.tries += 1;
        let max = if self.stand.max > 0 { self.stand.max } else { max_health(e) };
        if raise {
            if let Some(n) = ["RESURRECT_PED", "REVIVE_INJURED_PED"].into_iter().find(|n| exists(n)) {
                call(n, &[e.lo, e.hi]);
            }
            set_health(e, max);
            drop_tasks(e);
            return;
        }
        switch(e, "SET_ENTITY_INVINCIBLE", false);
        switch(e, "SET_ENTITY_ONLY_DAMAGED_BY_PLAYER", false);
        switch(e, "SET_ENTITY_CAN_BE_DAMAGED", true);
        self.stand.unbrace(e);
        if self.stand.tries > 1 {
            set_health(e, max);
            drop_tasks(e);
        }
        set_health(e, 0);
    }

    fn guard(&mut self, now: f64, me: Entity, e: Entity, open: bool) {
        let s = &mut self.stand;
        if s.open == Some(open) && now - s.set_at < 1000.0 {
            return;
        }
        if s.max == 0 {
            s.max = max_health(e);
        }
        let open = open && s.max > 0 && ["SET_ENTITY_HEALTH", "SET_PED_MAX_HEALTH"].iter().all(|n| exists(n));
        let was = s.open.replace(open);
        s.set_at = now;
        if open { s.expose(me, e, was != Some(true)) } else { s.protect(e) }
    }

    pub fn draw_bar(&self, (at, alpha): ([f32; 3], f32)) {
        let faded = |rgba| crate::tags::faded(rgba, alpha);
        let Some(share) = self.talk.theirs.share().filter(|_| alpha > 0.03) else { return };
        let Some((x, y)) = game::on_screen([at[0], at[1], at[2] + 1.15]) else { return };
        let (w, h, y) = (0.05, 0.005, y + 0.028);
        game::rect(x - w / 2.0 - 0.001, y - 0.0015, w + 0.002, h + 0.003, faded(0x0000_00B0));
        let colour = if share > 0.5 { 0x6FD0_6FFF } else if share > 0.25 { 0xE8B8_48FF } else { 0xE050_48FF };
        if share > 0.0 {
            game::rect(x - w / 2.0, y, w * share, h, faded(colour));
        }
    }

    pub fn parted(&mut self) {
        self.talk.open.clear();
        self.talk.gone.clear();
        self.owed.1 = 0;
        self.mine.life = self.mine.life.wrapping_add(1);
    }

    pub fn stop(&mut self) {
        if let Some(e) = self.stand.entity.filter(|e| game::alive(*e)) {
            self.stand.protect(e);
        }
        let blame = Blame { proven: self.blame.proven, ..Blame::default() };
        *self = Vitals { mine: self.mine, dead: self.dead, blame, ..Vitals::default() };
    }

    pub fn status(&self) -> String {
        let (m, t) = (self.mine, self.talk.theirs);
        format!(
            "health {}/{}  friend {}/{}  pvp me {} friend {}  dealt {} taken {} undone {} waiting {}  character {}/{}  started {}",
            m.health, m.max, t.health, t.max, m.pvp as u8, t.pvp as u8, self.dealt, self.hurt, self.ignored, self.talk.open.len(),
            self.stand.full, self.stand.max, self.started
        )
    }
}

fn max_health(e: Entity) -> u16 {
    if !exists("GET_ENTITY_MAX_HEALTH") {
        return 0;
    }
    (call("GET_ENTITY_MAX_HEALTH", &[e.lo, e.hi, 0])[0] as i32).clamp(0, 65535) as u16
}

fn set_health(e: Entity, health: u16) {
    if exists("SET_ENTITY_HEALTH") && max_health(e) > 0 {
        call("SET_ENTITY_HEALTH", &[e.lo, e.hi, health.into(), 0, 0, 0, 0]);
    }
}

fn drop_tasks(e: Entity) {
    game::finish(e);
}

fn fallen(e: Entity) -> bool {
    game::dead(e) || (exists("IS_PED_DEAD_OR_DYING") && game::yes(call("IS_PED_DEAD_OR_DYING", &[e.lo, e.hi, 1])))
}

fn attacking(me: Entity) -> bool {
    ["IS_PED_SHOOTING", "IS_PED_IN_MELEE_COMBAT"].iter().any(|n| exists(n) && game::yes(call(n, &[me.lo, me.hi])))
}

fn still_theirs(drove: Option<(Entity, f64)>, now: f64) -> Option<Entity> {
    drove.filter(|d| now - d.1 < LEFT_CAR_MS).map(|d| d.0)
}

fn hands(me: Entity, car: Option<Entity>, e: Entity) -> Vec<usize> {
    let car = car.filter(|c| game::alive(*c) && game::ride(e).is_none_or(|r| r.0 != *c));
    [Some(me), car].into_iter().flatten().filter_map(crate::world::place_of).collect()
}

fn close(e: Entity) -> bool {
    game::once("player", Entity::default(), game::player).is_some_and(|me| distance(game::position(e), game::position(me)) < CLOSE)
}

fn forget_damage(e: Entity) {
    if exists("CLEAR_ENTITY_LAST_DAMAGE_ENTITY") {
        call("CLEAR_ENTITY_LAST_DAMAGE_ENTITY", &[e.lo, e.hi]);
    }
}

fn switch(e: Entity, name: &'static str, on: bool) {
    if exists(name) {
        call(name, &[e.lo, e.hi, on.into()]);
    }
}

fn group_of(e: Entity) -> u64 {
    call("GET_PED_RELATIONSHIP_GROUP_HASH", &[e.lo, e.hi])[0] & 0xFFFF_FFFF
}

fn join(e: Entity, group: u64) {
    call("SET_PED_RELATIONSHIP_GROUP_HASH", &[e.lo, e.hi, group]);
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Life = Life { pvp: true, life: 0, health: 130, max: 130 };

    fn pair() -> (Exchange, Exchange) {
        let (mut a, mut b) = (Exchange::new(1), Exchange::new(2));
        let p = a.packet(UP);
        b.hear(0.0, &p, UP);
        let p = b.packet(UP);
        a.hear(0.0, &p, UP);
        (a, b)
    }

    #[test]
    fn a_death_is_told_once_and_put_down_to_a_blow_just_before() {
        let mut v = Vitals::default();
        assert_eq!((v.died(0.0, true), v.killed_me(0.0)), (None, None), "dead when met is no news");
        assert_eq!((v.died(100.0, false), v.died(200.0, true), v.died(300.0, true)), (None, Some(false), None));
        v.died(400.0, false);
        (v.dealt_at, v.hurt_at) = (1000.0, 1000.0);
        assert_eq!((v.died(1200.0, true), v.killed_me(1500.0), v.killed_me(9000.0)), (Some(true), Some(500.0), None));
        v.died(1300.0, false);
        assert_eq!(v.died(9000.0, true), Some(false));
    }

    #[test]
    fn two_who_hit_this_player_in_one_frame_both_count() {
        use crate::game::pretend::{self, Thing};
        let _game = pretend::start();
        game::ONCE_ON.set(true);
        let me = pretend::add(Thing { hp: 130, most: 130, ..Thing::default() });
        let mut all: Vec<Vitals> = (0..5).map(|_| Vitals::default()).collect();
        for v in &mut all {
            v.outgoing(10.0, Some(me), true);
        }
        assert!(all.iter().all(|v| v.mine.health == 130));
        for (v, damage) in all.iter_mut().zip([30, 45, 0, 0, 5]) {
            v.owed = (20.0, damage);
        }
        all.iter_mut().for_each(|v| v.run(20.0, me, None, None, false));
        assert_eq!(game::health(me), 50);
        for v in &mut all {
            v.outgoing(20.0, Some(me), true);
        }
        assert!(all.iter().all(|v| v.mine.health == 50 && v.owed.1 == 0), "and each tells its own friend so");
        let life: Vec<u16> = all.iter().map(|v| v.mine.life).collect();
        for (hp, dead) in [(0, true), (130, false)] {
            pretend::with(|w| { let t = w.all.get_mut(&me).unwrap(); (t.hp, t.dead) = (hp, dead) });
            game::once_more(me);
            all.iter_mut().for_each(|v| drop(v.outgoing(30.0, Some(me), true)));
        }
        assert!(all.iter().zip(life).all(|(v, l)| v.mine.life == l + 1));
        game::ONCE_ON.set(false);
    }

    #[test]
    fn being_hurt_shows_once_for_a_burst_and_not_for_a_change_of_character() {
        let mut h = Hurt::default();
        assert!(!h.see(1000.0, 1, 130), "nothing to compare with yet");
        assert!(h.see(1016.0, 1, 120));
        assert!(!h.see(1100.0, 1, 110) && !h.see(1500.0, 1, 110));
        assert!(h.see(1600.0, 1, 100));
        assert!(!h.see(3000.0, 1, 130), "healed");
        assert!(!h.see(4000.0, 2, 90), "another character");
        assert!(!h.see(5000.0, 2, 0), "dying is shown elsewhere");
    }

    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, sides: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % sides
        }
    }

    #[test]
    fn damage_lands_exactly_once_on_a_bad_line() {
        for seed in 0..200 {
            let (mut a, mut b) = pair();
            let (mut dice, mut air) = (Dice(seed), Vec::new());
            let (mut dealt, mut taken) = (0u32, 0u32);
            for round in 0..600 {
                let now = round as f64 * 200.0;
                if round < 400 && dice.roll(2) == 0 {
                    let damage = dice.roll(20) as u16 + 1;
                    dealt += u32::from(damage);
                    a.hit(damage);
                }
                for (to_b, p) in [(true, a.packet(UP)), (false, b.packet(UP))] {
                    for _ in 0..dice.roll(3) {
                        air.push((to_b, p.encode()));
                    }
                }
                while air.len() > 8 || (round >= 400 && !air.is_empty()) {
                    let (to_b, p) = air.swap_remove(dice.roll(air.len() as u64) as usize);
                    let p = Packet::decode(&p).unwrap();
                    if to_b {
                        taken += u32::from(b.hear(now, &p, UP));
                    } else {
                        assert_eq!(a.hear(now, &p, UP), 0);
                    }
                }
            }
            assert_eq!(dealt, taken, "seed {seed}");
            assert!(a.open.is_empty());
        }
    }

    #[test]
    fn a_restart_on_either_side_repeats_nothing() {
        let (mut a, mut b) = pair();
        a.hit(10);
        let first = a.packet(UP);
        assert_eq!(b.hear(0.0, &first, UP), 10);
        let mut a = Exchange::new(3);
        let hello = a.packet(UP);
        assert_eq!(b.hear(0.0, &hello, UP), 0);
        let p = b.packet(UP);
        a.hear(0.0, &p, UP);
        a.hit(20);
        let second = a.packet(UP);
        assert_eq!(b.hear(0.0, &second, UP), 20);
        for old in [&first, &second, &hello] {
            assert_eq!(b.hear(0.0, old, UP), 0);
        }
        a.hit(30);
        let mut b = Exchange::new(4);
        assert_eq!(b.hear(0.0, &a.packet(UP), UP), 0);
        a.hear(0.0, &b.packet(UP), UP);
        assert!(a.open.is_empty());
        a.hit(40);
        assert_eq!(b.hear(0.0, &a.packet(UP), UP), 40);
    }

    #[test]
    fn only_so_much_damage_a_hit_and_a_second() {
        let (mut a, mut b) = pair();
        a.hit(5000);
        assert_eq!(b.hear(0.0, &a.packet(UP), UP), MOST_A_SECOND);
        (0..10).for_each(|_| a.hit(100));
        assert_eq!(b.hear(100.0, &a.packet(UP), UP), 0);
        // What was over the limit is gone, not saved up.
        assert_eq!(b.hear(5000.0, &a.packet(UP), UP), 0);
        a.hit(7);
        assert_eq!(b.hear(5000.0, &a.packet(UP), UP), 7);
        // Restarting doesn't lift the limit.
        let mut sum = 0;
        for me in 10..30 {
            let p = Packet { from: me, to: 2, n: 1, life: UP, hits: vec![Hit { seq: 1, life: 0, damage: 150 }], ..Packet::default() };
            sum += b.hear(5100.0, &p, UP);
        }
        assert_eq!(sum, MOST_A_SECOND - 7);
    }

    #[derive(Default)]
    struct Released { got: u32, taken: Vec<(f64, u16)> }
    impl Released {
        fn hear(&mut self, now: f64, p: &Packet) -> u16 {
            assert!(p.hits.len() <= 16 && p.hits.iter().all(|h| (1..=150).contains(&h.damage)), "0.3.6 refuses {p:?}");
            assert!(p.hits.windows(2).all(|w| w[0].seq < w[1].seq));
            let mut damage = 0;
            for h in p.hits.iter().filter(|h| h.seq > self.got) {
                self.taken.retain(|t| now - t.0 < 1000.0);
                let d = h.damage.min(300 - self.taken.iter().map(|t| t.1).sum::<u16>());
                self.taken.push((now, d));
                damage += d;
            }
            self.got = p.hits.last().map_or(self.got, |h| self.got.max(h.seq));
            damage
        }
    }

    #[test]
    fn a_blow_that_kills_gets_through_whole_here_and_in_the_released_version() {
        for (max, blow, new, old) in [(170, 150, 150, 150), (170, 170, 170, 170), (200, 200, 200, 200), (170, 400, 300, 300), (400, 400, 400, 300), (170, 5000, 300, 300), (900, 5000, 900, 300)] {
            let theirs = Life { health: max, max, ..UP };
            let (mut a, mut b) = pair();
            a.hear(0.0, &b.packet(theirs), UP);
            a.hit(blow);
            let p = Packet::decode(&a.packet(UP).encode()).expect("fit to send");
            assert_eq!(Released::default().hear(0.0, &p), old, "{blow} of {max}, 0.3.6");
            assert_eq!(b.hear(0.0, &p, theirs), new, "{blow} of {max}");
            assert!(new >= blow.min(max) && old >= blow.min(max).min(300), "as dead as they should be");
            assert_eq!(b.hear(2000.0, &a.packet(UP), theirs), 0);
            a.hear(2000.0, &b.packet(theirs), UP);
            assert!(a.open.is_empty());
        }
        let theirs = |health| Life { health, max: 400, ..UP };
        let (mut a, mut b) = pair();
        a.hear(0.0, &b.packet(theirs(400)), UP);
        a.hit(250);
        assert_eq!(b.hear(0.0, &a.packet(UP), theirs(400)), 250);
        a.hit(200);
        assert!(b.hear(100.0, &a.packet(UP), theirs(150)) >= 150);
        a.hear(0.0, &b.packet(Life { health: u16::MAX, max: u16::MAX, ..UP }), UP);
        a.open.clear();
        a.hit(u16::MAX);
        assert_eq!(a.open.len(), MOST_HITS);
        (0..10).for_each(|_| a.hit(u16::MAX));
        assert_eq!(a.open.len(), 4 * MOST_HITS);
        assert!(a.open.iter().zip(a.open.iter().skip(1)).all(|(x, y)| y.seq == x.seq + 1));
        assert_eq!(b.allow(200.0, 100, 300), 0);
    }

    #[test]
    fn big_blows_land_exactly_once_on_a_bad_line_in_both_versions() {
        for seed in 0..60 {
            let (mut a, mut b) = pair();
            let (mut old, mut dice, mut air) = (Released::default(), Dice(seed), Vec::new());
            let (mut dealt, mut taken, mut taken_old) = (0u32, 0u32, 0u32);
            for round in 0..900 {
                let now = f64::from(round) * 200.0;
                // One blow every ten seconds, so that the limit for a second isn't in it.
                if round < 800 && round % 50 == 0 {
                    let damage = [170, 200, 300][dice.roll(3) as usize];
                    dealt += u32::from(damage);
                    a.hit(damage);
                }
                for (to_b, p) in [(true, a.packet(UP)), (false, b.packet(UP))] {
                    for _ in 0..[0, 0, 0, 0, 1, 2][dice.roll(6) as usize] {
                        air.push((to_b, p.encode()));
                    }
                }
                while air.len() > 3 || (round >= 800 && !air.is_empty()) {
                    let (to_b, p) = air.swap_remove(dice.roll(air.len() as u64) as usize);
                    let p = Packet::decode(&p).unwrap();
                    if to_b {
                        taken += u32::from(b.hear(now, &p, UP));
                        taken_old += u32::from(old.hear(now, &p));
                    } else {
                        a.hear(now, &p, UP);
                    }
                }
            }
            assert_eq!((taken, taken_old), (dealt, dealt), "seed {seed}");
            assert!(a.open.is_empty());
        }
    }

    #[test]
    fn only_what_this_player_did_to_the_character_is_told() {
        const ME: usize = 0x1000;
        const MY_CAR: usize = 0x2000;
        const PASSING: usize = 0x3000;
        let ours = [ME, MY_CAR];
        for (by, attacked, all, some) in [
            (Some(vec![]), true, 0, 0),                  // it fell, though we are shooting
            (Some(vec![]), false, 0, 0),
            (Some(vec![PASSING]), true, 0, 0),           // bumped by a car, though we are shooting
            (Some(vec![PASSING]), false, 0, 0),
            (Some(vec![ME]), true, 5000, 40),
            (Some(vec![ME]), false, 5000, 40),           // a bomb of ours going off later
            (Some(vec![MY_CAR]), false, 5000, 40),
            (Some(vec![PASSING, ME]), true, 5000, 40),
            (None, false, 0, 0),
            (None, true, 99, 40),                        // the friend has 100 left: it doesn't kill
        ] {
            for (lost, told) in [(5000, all), (40, some)] {
                let mut b = Blame { proven: true, ..Blame::default() };
                assert_eq!(b.share(0.0, cause(by.as_deref(), &ours), lost, attacked, 100), told, "{by:?} {attacked} {lost}");
            }
        }
        let mut b = Blame::default();
        assert_eq!(b.share(0.0, Cause::Ours, 0, true, 100), 0);
        assert_eq!(b.share(50.0, Cause::Nobody, 30, true, 100), 30);
        assert_eq!(b.share(60.0, Cause::Nobody, 500, true, 100), 0);
        assert_eq!(b.share(70.0, Cause::Ours, 0, true, 100), 0);
        assert_eq!(b.share(900.0, Cause::Nobody, 500, true, 100), 0);
        assert_eq!(Blame::default().share(0.0, Cause::Unknown, 5000, true, 0), 0);
        let mut b = Blame::default();
        assert_eq!([(0.0, Cause::Ours), (16.0, Cause::Ours), (33.0, Cause::Nobody), (50.0, Cause::Nobody)].map(|(t, c)| b.share(t, c, 30, true, 100)), [30, 30, 30, 0]);
        assert_eq!([(100.0, Cause::Ours), (116.0, Cause::Others), (133.0, Cause::Nobody)].map(|(t, c)| b.share(t, c, 30, true, 100)), [30, 0, 0]);
        let mut b = Blame::default();
        assert_eq!([(true, 5000), (true, 40), (false, 40)].map(|(shot, lost)| b.share(0.0, Cause::Nobody, lost, shot, 100)), [99, 40, 0]);
        assert_eq!(b.share(0.0, Cause::Nobody, 5000, true, 500), MOST_A_HIT);
        assert_eq!(b.share(0.0, Cause::Others, 40, true, 100), 0);
        b.share(10.0, Cause::Ours, 40, true, 100);
        assert_eq!(b.share(500.0, Cause::Nobody, 40, true, 100), 0);
        let mut v = Vitals { blame: b, ..Vitals::default() };
        v.stop();
        assert!(v.blame.proven && v.blame.at.is_none());
    }

    #[test]
    fn a_car_just_jumped_out_of_is_still_this_players() {
        let car = Entity { lo: 5, hi: 6 };
        assert_eq!(still_theirs(Some((car, 1000.0)), 1000.0), Some(car));
        assert_eq!(still_theirs(Some((car, 1000.0)), 3900.0), Some(car));
        assert_eq!(still_theirs(Some((car, 1000.0)), 4000.0), None);
        assert_eq!(still_theirs(None, 0.0), None);
    }

    #[test]
    fn a_blow_stored_through_a_broken_line_hurts_nobody_on_coming_back() {
        let game = || {
            let mut v = Vitals::default();
            v.see_me(false, 170, 170);
            v
        };
        let (mut a, mut b) = (game(), game());
        let meet = |a: &mut Vitals, b: &mut Vitals, now: f64| {
            for i in 0..4 {
                let now = now + f64::from(i) * 600.0;
                if let Some(p) = a.outgoing(now, None, true) { b.hear(now, &p); }
                if let Some(p) = b.outgoing(now, None, true) { a.hear(now, &p); }
            }
            b.owed_at(now + 1800.0)
        };
        assert_eq!(meet(&mut a, &mut b, 0.0), 0);
        a.talk.hit(400);
        (a.parted(), b.parted());
        assert_eq!((a.talk.open.len(), meet(&mut a, &mut b, 20_000.0)), (0, 0));
        a.talk.hit(400);
        b.parted();
        assert_eq!(meet(&mut a, &mut b, 40_000.0), 0);
        assert!(a.talk.open.is_empty(), "confirmed, so it isn't said for ever");
        a.talk.hit(150);
        let p = a.outgoing(60_000.0, None, true).unwrap();
        b.hear(60_000.0, &p);
        assert_eq!(b.owed_at(60_000.0), 150);
    }

    #[test]
    fn both_must_want_pvp_and_only_the_living_are_hurt() {
        let off = Life { pvp: false, ..UP };
        let dead = Life { health: 0, ..UP };
        let next = Life { life: 1, ..UP };
        for (mine, theirs, hurts) in [(UP, UP, 9), (off, UP, 0), (UP, off, 0), (off, off, 0), (dead, UP, 0), (next, UP, 0)] {
            let (mut a, mut b) = pair();
            a.hit(9);
            assert_eq!(b.hear(0.0, &a.packet(theirs), mine), hurts, "{mine:?} {theirs:?}");
            a.hear(0.0, &b.packet(mine), theirs);
            assert!(a.open.is_empty());
            assert_eq!(b.hear(0.0, &a.packet(UP), UP), 0);
        }
        let mut v = Vitals::default();
        for (mine, theirs) in [(false, false), (true, false), (false, true), (true, true)] {
            (v.mine.pvp, v.talk.theirs.pvp) = (mine, theirs);
            assert_eq!(v.pvp_on(), mine && theirs);
        }
    }

    #[test]
    fn bad_packets_are_refused() {
        let good = Packet { from: 1, to: 2, n: 3, got: 4, life: UP, hits: vec![Hit { seq: 5, life: 0, damage: 20 }, Hit { seq: 7, life: 0, damage: 1 }] };
        let sent = good.encode();
        assert_eq!(Packet::decode(&sent), Some(good.clone()));
        for cut in 0..sent.len() {
            assert_eq!(Packet::decode(&sent[..cut]).is_some(), cut == sent.len() - 8 || cut == sent.len() - 16, "{cut}");
        }
        let hits = |h: &[(u32, u16)]| Packet { hits: h.iter().map(|h| Hit { seq: h.0, life: 0, damage: h.1 }).collect(), ..good.clone() };
        let many: Vec<_> = (1..=17).map(|i| (i, 1)).collect();
        for bad in [hits(&[(1, MOST_A_HIT + 1)]), hits(&[(1, u16::MAX)]), hits(&[(1, 0)]), hits(&[(0, 5)]), hits(&[(2, 5), (2, 5)]),
            hits(&[(3, 5), (2, 5)]), hits(&many), Packet { from: 0, ..good.clone() }] {
            assert_eq!(Packet::decode(&bad.encode()), None, "{bad:?}");
        }
        let (mut dice, mut v) = (Dice(1), Vitals::default());
        for _ in 0..50_000 {
            let mut b: Vec<u8> = (0..dice.roll(80)).map(|_| dice.roll(256) as u8).collect();
            if dice.roll(2) == 0 {
                b.splice(0..b.len().min(2), TAG);
            }
            v.hear(dice.roll(10_000) as f64, &b);
        }
        let (mut a, _) = pair();
        a.hit(5);
        a.hear(0.0, &Packet { from: 2, to: 1, n: 9, got: 99, life: UP, hits: vec![] }, UP);
        assert_eq!(a.open.len(), 1);
    }

    #[test]
    fn late_packets_do_not_bring_back_old_health() {
        let (mut a, mut b) = pair();
        let old = a.packet(UP);
        let hurt = Life { health: 65, ..UP };
        b.hear(0.0, &a.packet(hurt), UP);
        b.hear(0.0, &old, UP);
        assert_eq!(b.theirs.share(), Some(0.5));
        assert_eq!(Life { health: 200, max: 130, ..UP }.share(), Some(1.0));
        assert_eq!(Life::default().share(), None);
    }

    #[test]
    fn the_character_dies_and_rises_only_with_its_player() {
        assert_eq!(fate(false, false), Fate::Fine);
        assert_eq!(fate(true, false), Fate::Kill);
        assert_eq!(fate(true, true), Fate::Fine);
        assert_eq!(fate(false, true), Fate::Raise);
    }

    #[test]
    fn a_new_life_starts_at_the_respawn_and_old_damage_is_forgotten() {
        let (mut v, mut them) = (Vitals::default(), Exchange::new(1));
        v.see_me(false, 130, 130);
        let hello = v.outgoing(0.0, None, true).unwrap();
        them.hear(0.0, &Packet::decode(&hello).unwrap(), UP);
        assert!(v.outgoing(100.0, None, true).is_none());
        them.hit(50);
        assert!(v.hear(100.0, &them.packet(UP).encode()));
        assert_eq!((v.owed_at(100.0), v.owed_at(100.0 + OWED_MS)), (50, 0));
        v.see_me(true, 0, 130);
        assert!(v.outgoing(120.0, None, true).is_some());
        v.see_me(false, 130, 130);
        assert_eq!(v.mine.life, 1);
        them.hit(60);
        v.hear(5000.0, &them.packet(UP).encode());
        assert_eq!(v.owed_at(5000.0), 0);
        assert!(!v.hear(0.0, &[4, 2, 0]) && !v.hear(0.0, &[1]));
    }
}
