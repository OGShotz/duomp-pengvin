use std::collections::BTreeMap;

use crate::body::{Body, Look};
use crate::cars::Bin;
use crate::emotes;
use crate::game::{self, Entity};
use crate::link::{Id, Seat};
use crate::motion::Track;
use crate::moves::{Feed, Moves};
use crate::state::{self, Message, State};

#[derive(Default)]
pub struct Other {
    pub serial: u16,
    track: Track,
    feed: Feed,
    body: Body,
    pub name: Option<String>,
    heard_at: f64,
    again: Again,
}

#[derive(Default)]
struct Again {
    last: Option<f64>,
    wait: f64,
}

impl Again {
    const LEAST_MS: f64 = 3000.0;
    const MOST_MS: f64 = 12_000.0;

    fn due(&mut self, now: f64, lost: bool) -> bool {
        let gone = self.last.map_or(f64::MAX, |t| now - t);
        if gone < if lost { self.wait } else { Self::LEAST_MS } {
            return false;
        }
        self.wait = if lost && gone < self.wait * 2.0 { (self.wait * 2.0).min(Self::MOST_MS) } else { Self::LEAST_MS };
        self.last = Some(now);
        true
    }
}

const TOUCH: f32 = 3.0;

pub(crate) fn touching(all: &[(Entity, [f32; 3])]) -> Vec<(Entity, Entity)> {
    let near = |(i, a): (usize, &(Entity, [f32; 3]))| {
        let a = *a;
        all[i + 1..].iter().filter(move |b| crate::motion::distance(a.1, b.1) < TOUCH).map(move |b| (a.0, b.0)).collect::<Vec<_>>()
    };
    all.iter().enumerate().flat_map(near).collect()
}

#[derive(Default)]
pub struct Others {
    players: BTreeMap<Id, Other>,
    pub heard: u64,
    pub remade: u32,
    pub news: Vec<String>,
}

impl Others {
    pub fn sync(&mut self, seats: &[Seat], me: Id, friend: Option<Id>, bin: &mut Bin, log: &dyn Fn(&str)) {
        let wanted: Vec<Seat> = seats.iter().copied().filter(|s| s.id != me && Some(s.id) != friend).collect();
        let stale: Vec<Id> = self.players.iter().filter(|(id, o)| !wanted.iter().any(|s| s.id == **id && s.serial == o.serial)).map(|p| *p.0).collect();
        for id in stale {
            let mut o = self.players.remove(&id).expect("listed");
            o.body.drop_making();
            crate::patch::friend(id, None, None);
            log(&format!("others: player {id} ({}) taken away{}", o.name.as_deref().unwrap_or("no name yet"), if Some(id) == friend { ": the friend now" } else { "" }));
            o.body.entity.into_iter().for_each(|e| bin.add(e, false));
        }
        for s in wanted {
            self.players.entry(s.id).or_insert_with(|| {
                log(&format!("others: player {} (serial {}) is shown here", s.id, s.serial));
                Other { serial: s.serial, body: Body::of_another(), ..Other::default() }
            });
        }
    }

    /// Those whose number somebody else has by now go away.
    pub fn only(&mut self, seats: &[Seat], bin: &mut Bin) {
        let stale: Vec<Id> = self.players.iter().filter(|(id, o)| seats.iter().any(|s| s.id == **id && s.serial != o.serial)).map(|p| *p.0).collect();
        for id in stale {
            let mut o = self.players.remove(&id).expect("listed");
            o.body.drop_making();
            crate::patch::friend(id, None, None);
            o.body.entity.into_iter().for_each(|e| bin.add(e, false));
        }
    }

    pub fn clear(&mut self, bin: &mut Bin) {
        for (_, mut o) in std::mem::take(&mut self.players) {
            o.body.drop_making();
            o.body.entity.into_iter().for_each(|e| bin.add(e, false));
        }
        crate::patch::others(&[]);
    }

    pub fn hear(&mut self, id: Id, p: &[u8], now: f64, extras: bool) -> Option<State> {
        let o = self.players.get_mut(&id)?;
        if let Some(m) = Moves::decode(p) {
            o.feed.add(emotes::heard(m, extras));
            self.heard += 1;
            return None;
        }
        let Some(Message::Player(s)) = Message::decode(p) else { return None };
        if o.name.is_none() {
            self.news.push(s.name.clone());
        }
        o.name = Some(s.name.clone());
        if o.track.add(s.clone(), now) {
            o.heard_at = now;
            self.heard += 1;
            return Some(s);
        }
        None
    }

    pub fn trips(&mut self) {
        self.players.iter_mut().for_each(|(id, o)| o.track.trip = crate::lag::of(*id));
    }

    pub fn slept(&mut self, ms: f64) {
        self.players.values_mut().filter(|o| o.heard_at > 0.0).for_each(|o| o.heard_at += ms);
    }

    /// Whoever sits there, if it is who was shown: somebody else who took their number meanwhile isn't given their body.
    pub fn hand_over(&mut self, seat: Seat) -> Option<(Body, Track, Feed, Option<String>, f64)> {
        self.players.get(&seat.id).filter(|o| o.serial == seat.serial)?;
        self.players.remove(&seat.id).map(|mut o| {
            o.body.another = false;
            (o.body, o.track, o.feed, o.name, if o.heard_at > 0.0 { o.heard_at } else { f64::MIN })
        })
    }

    pub fn name_of(&self, id: Id) -> Option<String> {
        self.players.get(&id).and_then(|o| o.name.clone())
    }

    pub fn look_of(&self, id: Id) -> Look {
        self.players.get(&id).map(|o| o.body.look).unwrap_or_default()
    }

    pub fn entities(&self) -> Vec<Entity> {
        self.players.values().filter_map(|o| o.body.entity).collect()
    }

    pub fn busy(&self) -> bool {
        self.players.values().any(|o| o.body.busy())
    }

    pub fn run(&mut self, now: f64, me: Entity, still: bool, bin: &mut Bin, log: &dyn Fn(&str)) {
        if still {
            return;
        }
        let mut on_foot = Vec::new();
        for (id, o) in &mut self.players {
            let them = o.track.now(now).filter(|_| now - o.heard_at < 4000.0);
            if (o.body.stray(them.as_ref()) || o.body.lost) && o.again.due(now, o.body.lost) {
                log(&format!("others: player {id}'s character made again (lost {}: {})", o.body.lost, o.body.doing));
                let old = o.body.start_over();
                old.entity.into_iter().for_each(|e| bin.add(e, false));
                self.remade += 1;
            }
            if o.body.entity.is_none() && !o.body.busy() && them.as_ref().is_some_and(|f| f.flags & state::IN_VEHICLE != 0) {
                continue;
            }
            let stale = o.track.stale(now);
            let m = them.as_ref().filter(|_| !stale).map_or_else(Moves::default, |f| o.feed.at(f.time));
            let down = them.as_ref().is_some_and(|f| f.flags & state::DEAD != 0);
            o.body.drive(now, me, them.as_ref(), None, down, &m, o.track.latest().filter(|_| !stale));
            if let Some(e) = o.body.entity.filter(|e| o.body.shown() && !game::in_vehicle(*e)) {
                on_foot.push((*id, crate::world::place_of(e)));
            }
        }
        for id in self.players.keys() {
            crate::patch::friend(*id, on_foot.iter().find(|f| f.0 == *id).and_then(|f| f.1), None);
        }
    }

    pub fn shown(&self, now: f64) -> Vec<State> {
        self.shown_as(now).into_iter().map(|o| o.1).collect()
    }
    pub fn body_of(&self, id: Id) -> Option<Entity> {
        self.players.get(&id).filter(|o| o.body.shown()).and_then(|o| o.body.entity)
    }
    pub fn posed(&self, now: f64, in_cars: bool) -> Vec<crate::pose::Shown> {
        self.players.iter().filter_map(|(id, o)| {
            let body = o.body.entity.filter(|e| o.body.shown() && game::alive(*e))?;
            let may = o.track.latest().is_some_and(|f| crate::pose::alike(f, body, in_cars)) && !o.track.stale(now) && !o.body.moves.untouchable() && !o.body.moves.lies();
            Some(crate::pose::Shown { id: (*id).into(), body, may })
        }).collect()
    }
    pub fn set_posed(&mut self, whole: &[crate::pose::Who]) {
        self.players.iter_mut().for_each(|(id, o)| o.body.posed = whole.contains(&(*id).into()));
    }
    pub fn shown_as(&self, now: f64) -> Vec<(Id, State)> {
        self.players.iter().filter(|(_, o)| now - o.heard_at < 4000.0).filter_map(|(id, o)| Some((*id, o.track.now(now)?))).collect()
    }

    pub fn line(&self) -> String {
        let each: Vec<String> = self.players.iter().map(|(id, o)| format!("{id}:{}:{}", o.name.as_deref().unwrap_or("?"), o.body.doing)).collect();
        format!("others {} [{}] heard {} remade {}", self.players.len(), each.join(", "), self.heard, self.remade)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_is_lost_again_and_again_is_made_less_and_less_often() {
        let (mut a, mut times) = (Again::default(), Vec::new());
        times.extend((0..3750).map(|i| f64::from(i) * 16.0).filter(|t| a.due(*t, true)));
        assert_eq!(times.len(), 7, "{times:?}");
        let gaps: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
        assert!((3000.0..3020.0).contains(&gaps[0]) && gaps[3..].iter().all(|g| (12_000.0..12_020.0).contains(g)), "{gaps:?}");
        assert!(a.due(100_000.0, true) && !a.due(102_900.0, true) && a.due(103_000.0, true));
        let mut a = Again::default();
        assert!(a.due(0.0, false) && !a.due(2000.0, false) && a.due(3000.0, false) && a.due(6000.0, true));
    }

    /// Of three others, the second leaves and somebody else gets their number. Nothing of the one who left is kept for
    /// the newcomer (name, what was heard), and the one who becomes the friend is taken out, here or by hand_over.
    #[test]
    fn whose_number_another_takes_starts_afresh_and_the_friend_is_never_shown_twice() {
        let (mut o, mut bin, log) = (Others::default(), Bin::default(), |_: &str| {});
        let seat = |id, serial| Seat { id, serial };
        let said = |name: &str, time| Message::Player(State { name: name.into(), time, ..State::default() }).encode();
        o.sync(&[seat(0, 1), seat(1, 2), seat(2, 3), seat(3, 4)], 0, Some(1), &mut bin, &log);
        assert_eq!(o.players.keys().copied().collect::<Vec<_>>(), [2, 3], "not me and not the friend");
        assert!(o.hear(2, &said("Two", 5000), 100.0, false).is_some() && o.hear(3, &said("Three", 5000), 100.0, false).is_some());
        assert!(o.hear(1, &said("Friend", 5000), 100.0, false).is_none(), "the friend's words aren't for these");
        assert_eq!(std::mem::take(&mut o.news), ["Two", "Three"]);
        o.sync(&[seat(0, 1), seat(1, 2), seat(3, 4)], 0, Some(1), &mut bin, &log);
        assert!(o.name_of(2).is_none() && o.shown(150.0).len() == 1);
        o.sync(&[seat(0, 1), seat(1, 2), seat(2, 9), seat(3, 4)], 0, Some(1), &mut bin, &log);
        assert!(o.name_of(2).is_none() && o.shown_as(150.0).iter().all(|s| s.0 == 3), "nothing heard from the newcomer yet");
        assert!(o.hear(2, &said("New", 200), 300.0, false).is_some(), "their own clock, behind the one who left");
        assert_eq!((o.name_of(2).as_deref(), std::mem::take(&mut o.news).as_slice()), (Some("New"), &["New".to_string()][..]));
        o.sync(&[seat(0, 1), seat(2, 9), seat(3, 4)], 0, Some(3), &mut bin, &log);
        assert_eq!(o.players.keys().copied().collect::<Vec<_>>(), [2], "the new friend is no longer one of these");
        assert!(o.hand_over(seat(2, 8)).is_none() && o.players.len() == 1, "somebody else has that number by now");
        assert!(o.hand_over(seat(2, 9)).is_some_and(|h| h.3.as_deref() == Some("New")) && o.players.is_empty());
        o.sync(&[seat(0, 1), seat(2, 9)], 0, Some(2), &mut bin, &log);
        assert!(o.players.is_empty() && o.entities().is_empty());
    }

    #[test]
    fn only_those_beside_each_other_pass_through() {
        let e = |n| Entity { lo: n, hi: 1 };
        let at = |n, x| (e(n), [x, 0.0, 0.0]);
        assert_eq!(touching(&[at(1, 0.0), at(2, 2.0), at(3, 4.0), at(4, 90.0)]), [(e(1), e(2)), (e(2), e(3))]);
        assert_eq!(touching(&[at(1, 0.0), at(2, f32::NAN)]), []);
        assert_eq!(touching(&[at(1, 0.0); 5]).len(), 10);
        assert!(touching(&[]).is_empty());
    }
}
