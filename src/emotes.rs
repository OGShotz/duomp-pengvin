use crate::game::{self, Entity, call, exists, hash, unf, yes};
use crate::moves::{Action, Moves};

struct Emote {
    label: &'static str,
    scenario: u32,
    guess: bool,
}

const fn emote(label: &'static str, name: &str, guess: bool) -> Emote {
    Emote { label, scenario: hash(name) as u32, guess }
}

const ALL: [Emote; 5] = [
    emote("smoke", "stand_smoke_gangvibe", false),
    emote("lean", "dps_lean_wall", false),
    emote("sit", "rsp_sit_ground", false),
    emote("dance", "stand_dance_hiphop_low", true),
    emote("cheer", "stand_cheer", true),
];

const MOVED: f32 = 0.3;
const BEGIN_MS: f64 = 5000.0;

const INPUT_MOVE_LR: u64 = hash("input_move_lr") & 0xFFFF_FFFF;
const INPUT_MOVE_UD: u64 = hash("input_move_ud") & 0xFFFF_FFFF;
const INPUT_AIM: u64 = hash("input_aim") & 0xFFFF_FFFF;

fn after(at: Option<usize>, extras: bool) -> Option<usize> {
    (at.map_or(0, |i| i + 1)..ALL.len()).find(|i| extras || !ALL[*i].guess)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Not,
    Stop,
    Over,
}

#[derive(Clone, Copy, Debug)]
struct Seen {
    free: bool,
    moving: bool,
    active: bool,
}

struct Playing {
    at: usize,
    since: f64,
    begun: bool,
}

impl Playing {
    fn step(&mut self, now: f64, s: Seen) -> End {
        self.begun |= s.active;
        match () {
            _ if !s.free => End::Over,
            _ if s.moving => End::Stop,
            _ if self.begun && !s.active => End::Over,
            _ if !self.begun && now - self.since > BEGIN_MS => End::Stop,
            _ => End::Not,
        }
    }
}

#[derive(Default)]
pub struct Emotes(Option<Playing>);

impl Emotes {
    pub fn label(&self) -> Option<&'static str> {
        can().then(|| self.0.as_ref().map_or("off", |p| ALL[p.at].label))
    }

    pub fn next(&mut self, now: f64, me: Entity, extras: bool) -> Option<&'static str> {
        if !can() {
            return Some("Emotes don't work on this game version");
        }
        let seen = see(me);
        if !seen.free || seen.moving || seen.active && self.0.is_none() {
            return Some("Stand still on foot first");
        }
        match after(self.0.as_ref().map(|p| p.at), extras) {
            Some(at) => {
                game::start_scene(me, ALL[at].scenario);
                self.0 = Some(Playing { at, since: now, begun: false });
            }
            None => self.stop(me),
        }
        None
    }

    pub fn run(&mut self, now: f64, me: Entity, extras: bool) {
        let Some(p) = &mut self.0 else { return };
        match p.step(now, see(me)) {
            End::Over => self.0 = None,
            End::Stop => self.stop(me),
            End::Not if ALL[p.at].guess && !extras => self.stop(me),
            End::Not => {}
        }
    }

    pub fn stop(&mut self, me: Entity) {
        if self.0.take().is_some() {
            game::finish(me);
        }
    }

    pub fn show(&self, m: Moves) -> Moves {
        match &self.0 {
            Some(p) if p.begun && matches!(m.action, Action::None | Action::Crouch | Action::Scenario) => {
                Moves { action: Action::Scenario, scenario: ALL[p.at].scenario, ..m }
            }
            _ => m,
        }
    }
}

pub fn heard(m: Moves, extras: bool) -> Moves {
    let guess = m.action == Action::Scenario && ALL.iter().any(|e| e.guess && e.scenario == m.scenario);
    if guess && !extras { Moves { action: Action::None, scenario: 0, ..m } } else { m }
}

fn can() -> bool {
    ["TASK_START_SCENARIO_IN_PLACE_HASH", "IS_PED_ACTIVE_IN_SCENARIO", "CLEAR_PED_TASKS", "GET_CONTROL_NORMAL"].iter().all(|n| exists(n))
}

fn see(me: Entity) -> Seen {
    let is = |what: &'static str| exists(what) && yes(call(what, &[me.lo, me.hi]));
    let busy = game::dead(me) || game::in_vehicle(me) || game::jumping(me) || game::limp(me)
        || ["IS_PED_FALLING", "IS_PED_SWIMMING", "IS_PED_CLIMBING", "IS_PED_IN_MELEE_COMBAT", "IS_PED_SHOOTING"].into_iter().any(is);
    let pushed = |input: u64| unf(call("GET_CONTROL_NORMAL", &[0, input])[0]).abs() > MOVED;
    Seen { free: !busy, moving: [INPUT_MOVE_LR, INPUT_MOVE_UD, INPUT_AIM].into_iter().any(pushed), active: game::in_scene(me) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STILL: Seen = Seen { free: true, moving: false, active: true };

    #[test]
    fn the_names_are_the_games_own() {
        assert_eq!([0, 1, 2].map(|i: usize| ALL[i].scenario), [0x9C6D_D335, 0x3A3D_EBC6, 0xA1D7_7BBF]);
        assert_eq!([INPUT_MOVE_LR, INPUT_MOVE_UD, INPUT_AIM], [0x4D8F_B4C1, 0xFDA8_3190, 0xF84F_A74F]);
    }

    #[test]
    fn the_list_goes_round_and_guesses_need_the_extras() {
        let round = |extras| {
            let (mut at, mut all) = (None, vec![]);
            while let Some(i) = after(at, extras) {
                all.push(ALL[i].label);
                at = Some(i);
            }
            all
        };
        assert_eq!(round(false), ["smoke", "lean", "sit"]);
        assert_eq!(round(true), ["smoke", "lean", "sit", "dance", "cheer"]);
        assert_eq!(after(Some(3), false), None);
    }

    #[test]
    fn moving_ends_it_and_so_does_never_beginning() {
        let start = || Playing { at: 0, since: 1000.0, begun: false };
        let mut p = start();
        assert_eq!(p.step(1100.0, Seen { active: false, ..STILL }), End::Not);
        assert_eq!(p.step(2000.0, STILL), End::Not);
        assert_eq!(p.step(900_000.0, STILL), End::Not);
        assert_eq!(p.step(900_010.0, Seen { moving: true, ..STILL }), End::Stop);
        assert_eq!(p.step(900_020.0, Seen { active: false, ..STILL }), End::Over);
        assert_eq!(p.step(900_030.0, Seen { free: false, moving: true, ..STILL }), End::Over);
        assert_eq!(start().step(6100.0, Seen { active: false, ..STILL }), End::Stop);
        assert_eq!(start().step(1050.0, Seen { moving: true, active: false, ..STILL }), End::Stop);
    }

    #[test]
    fn the_friend_is_told_once_it_has_begun_but_not_over_something_more_telling() {
        let mut e = Emotes(Some(Playing { at: 2, since: 0.0, begun: false }));
        let low = Moves { action: Action::Crouch, ..Moves::default() };
        assert_eq!(e.show(low), low);
        e.0.as_mut().unwrap().begun = true;
        assert_eq!(e.show(low), Moves { action: Action::Scenario, scenario: 0xA1D7_7BBF, ..low });
        let hit = Moves { action: Action::Ragdoll, ..low };
        assert_eq!((e.show(hit), Emotes::default().show(low)), (hit, low));
    }

    #[test]
    fn a_friends_guess_is_dropped_without_the_extras() {
        let m = |i: usize| Moves { action: Action::Scenario, scenario: ALL[i].scenario, weapon: 7, ..Moves::default() };
        assert_eq!(heard(m(0), false), m(0));
        assert_eq!(heard(m(3), true), m(3));
        assert_eq!(heard(m(3), false), Moves { weapon: 7, ..Moves::default() });
    }
}
