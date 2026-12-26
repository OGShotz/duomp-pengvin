use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

use super::{Entity, f, unf, xy};

pub const BOAT: u64 = 90;
pub const BUS: u64 = 91;
pub const HELI: u64 = 93;
pub const PLANE: u64 = 94;
fn flies(model: u64) -> bool {
    matches!(model, HELI | PLANE)
}
pub const BIKE: u64 = 80;
pub const BICYCLE: u64 = 81;
pub const QUAD: u64 = 82;
pub const JETSKI: u64 = 83;
pub const ROWING: u64 = 84;
pub const LORRY: u64 = 85;
pub const TRAILER: u64 = 86;
pub const TRAIN: u64 = 87;

pub const HITCHED: u8 = 0xFE;
pub fn kind(e: Entity) -> Option<u8> {
    maybe(|w| w.all.get(&e).and_then(|t| kind_of(t.model))).flatten()
}
fn kind_of(model: u64) -> Option<u8> {
    Some(match model {
        BIKE => 7,
        BICYCLE => 8,
        QUAD => 2,
        JETSKI => 9,
        ROWING => 11,
        LORRY => 0,
        TRAILER => HITCHED,
        TRAIN => 12,
        _ => return None,
    })
}

#[derive(Clone, Default)]
pub struct Thing {
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    pub rot: [f32; 3],
    pub model: u64,
    pub car: bool,
    pub seats: [Entity; 16],
    pub on: Entity,
    pub spin: [f32; 3],
    pub hit: f64,
    pub dead: bool,
    pub limp: f64,
    pub out: f64,
    pub hp: u16,
    pub most: u16,
    pub melee: f64,
    pub target: Entity,
    pub anchored: bool,
    pub air: bool,
    pub engine: bool,
    pub blades: f32,
    pub asleep: bool,
    pub deck: Entity,
    pub firm: bool,
    pub group: u64,
    pub through: Option<Entity>,
    pub unseen: bool,
    pub hollow: bool,
    pub held: bool,
    pub born: Option<f64>,
    /// One of the story's, how they stand to the player, and whether the player harmed them.
    pub story: bool,
    pub stands: u64,
    pub harmed: bool,
    /// What they hold and have with them, whom they fight, and whether a shot of theirs is seen now.
    pub weapon: u32,
    pub has: Vec<u32>,
    pub foe: Entity,
    pub fires: bool,
    pub arm: Entity,
}

#[derive(Default)]
pub struct World {
    pub all: HashMap<Entity, Thing>,
    pub order: Vec<Entity>,
    pub me: Entity,
    pub calls: BTreeMap<&'static str, u32>,
    pub frame: u32,
    pub ms: f64,
    hi: u64,
    coming: HashMap<usize, f64>,
    gone: Vec<f64>,
    pub odd: BTreeMap<String, u32>,
    pub left: Vec<(Entity, u64)>,
    pub fists: f32,
    pub sees: bool,
    /// The player holds the horn.
    pub honks: bool,
    pub humans: bool,
    /// Where each shot that does no harm went, and the harm it was given.
    pub bullets: Vec<([f32; 3], u64)>,
    /// The game's own scripts that run, by the hashes of their names.
    pub scripts: Vec<u32>,
}

impl World {
    fn check(&mut self, name: &'static str, e: Entity, args: &[u64]) {
        let ms = self.ms;
        let mut odd = |what: &str| {
            // ODD=1 says where it was asked for.
            if std::env::var_os("ODD").is_some() {
                println!("{ms:.0} {name}: {what} {e:?}\n{}", std::backtrace::Backtrace::force_capture());
            }
            *self.odd.entry(format!("{name}: {what}")).or_default() += 1;
        };
        let to = |a: &[u64]| [unf(a[2]), unf(a[2] >> 32), unf(a[3])];
        let moves = matches!(name, "SET_ENTITY_COORDS_NO_OFFSET" | "SET_ENTITY_ROTATION");
        if (moves || matches!(name, "SET_ENTITY_VELOCITY" | "SET_ENTITY_ANGULAR_VELOCITY")) && !to(args).iter().all(|v| v.is_finite()) {
            odd("not a number");
        }
        // These are for the world, not for somebody in it.
        let world = ["CLEAR_AREA", "SET_TIME_SCALE", "SET_VEHICLE_MODEL_IS_SUPPRESSED"].contains(&name) || name.contains("_DENSITY_MULTIPLIER");
        let order = !world && ["SET_", "TASK_", "CLEAR_", "ACTIVATE_", "DELETE_"].iter().any(|s| name.starts_with(s));
        let Some(t) = self.all.get(&e) else {
            if order { odd("nobody there") }
            return;
        };
        if t.air && !t.car && ["TASK_STAND_STILL", "TASK_JUMP", "TASK_ACHIEVE_HEADING"].contains(&name) {
            odd("someone who falls");
        }
        let kind = kind_of(t.model);
        if t.model == TRAIN && (order || name.starts_with("FREEZE_")) {
            odd("a train");
        }
        if matches!(name, "SET_VEHICLE_BURNOUT" | "SET_VEHICLE_HANDBRAKE") && kind.is_some_and(|k| !matches!(k, 0 | 2))
            || name == "IS_VEHICLE_WINDOW_INTACT" && kind.is_some_and(|k| k > 6) || name == "SET_VEHICLE_STEER_BIAS" && kind == Some(HITCHED)
        {
            odd("a part it hasn't got");
        }
        if name == "SET_ENTITY_COORDS_NO_OFFSET" && t.car && (self.all.contains_key(&t.on) || self.all.values().any(|o| o.on == e && o.car)) {
            odd("torn from what it is hitched to");
        }
        if name == "CLEAR_PED_TASKS" && t.dead {
            odd("someone dead");
        }
        let delete = name == "DELETE_VEHICLE";
        if !t.car || !moves && !delete {
            return;
        }
        if t.hit > self.ms {
            odd("in the middle of a crash");
        }
        if moves && t.born.is_some_and(|b| self.ms - b < 190.0) {
            odd("just made");
        }
        if delete && t.seats.iter().any(|s| self.all.contains_key(s)) {
            odd("with someone in it");
        }
        let near = |p: [f32; 3]| (0..3).map(|i| (p[i] - to(args)[i]).powi(2)).sum::<f32>() < 1.9 * 1.9;
        if name == "SET_ENTITY_COORDS_NO_OFFSET" && !t.hollow && self.all.iter().any(|(o, t)| *o != e && t.car && !t.hollow && near(t.pos)) {
            odd("into another car");
        }
    }

    fn delete(&mut self, e: Entity) {
        let ms = self.ms;
        self.gone.retain(|t| ms - t < 100.0);
        self.gone.push(ms);
        if self.gone.len() > 3 {
            *self.odd.entry("more than three deleted in a tenth of a second".into()).or_default() += 1;
        }
        self.take(e);
    }

    fn take(&mut self, e: Entity) {
        self.all.remove(&e);
        self.order.retain(|o| *o != e);
        self.all.values_mut().for_each(|t| t.seats.iter_mut().filter(|s| **s == e).for_each(|s| *s = Entity::default()));
    }
}

thread_local!(static WORLD: RefCell<Option<World>> = const { RefCell::new(None) });
static ONE: Mutex<(u64, f64)> = Mutex::new((7_000_000, 1e6));

pub struct Game(MutexGuard<'static, (u64, f64)>, #[allow(dead_code)] MutexGuard<'static, ()>);

impl Drop for Game {
    fn drop(&mut self) {
        let w = WORLD.with(|w| w.borrow_mut().take()).expect("a world");
        *self.0 = (w.hi, w.ms + 100_000.0);
    }
}

pub fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let one = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    crate::cars::places::forget();
    crate::arms::forget_claims();
    one
}

pub fn start() -> Game {
    let alone = alone();
    let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    WORLD.with(|w| *w.borrow_mut() = Some(World { hi: one.0, ms: one.1, frame: one.1 as u32, fists: 1.0, ..World::default() }));
    let me = add(Thing::default());
    with(|w| w.me = me);
    Game(one, alone)
}

pub fn with<T>(f: impl FnOnce(&mut World) -> T) -> T {
    WORLD.with(|w| f(w.borrow_mut().as_mut().expect("a world")))
}
fn maybe<T>(f: impl FnOnce(&mut World) -> T) -> Option<T> {
    WORLD.with(|w| w.borrow_mut().as_mut().map(f))
}

pub fn add(t: Thing) -> Entity {
    with(|w| {
        w.hi += 1;
        let e = Entity { lo: 77, hi: w.hi };
        w.all.insert(e, t);
        w.order.push(e);
        e
    })
}
pub fn remove(e: Entity) {
    with(|w| w.take(e));
}
pub fn step(ms: f64) {
    with(|w| {
        (w.ms, w.frame) = (w.ms + ms, w.frame + 1);
        for t in w.all.values_mut() {
            if flies(t.model) {
                weigh(t, ms as f32 / 1000.0);
            }
            t.pos = std::array::from_fn(|i| t.pos[i] + t.vel[i] * ms as f32 / 1000.0);
            t.rot = if flies(t.model) { crate::cars::air::turned(t.rot, t.spin, ms as f32 / 1000.0) } else { std::array::from_fn(|i| t.rot[i] + t.spin[i] * ms as f32 / 1000.0) };
            if !t.car && (t.dead || t.limp > w.ms) {
                t.vel = t.vel.map(|v| v * 0.5f32.powf(ms as f32 / 100.0));
            }
        }
        let lorries: Vec<(Entity, Thing)> = w.all.iter().filter(|(_, t)| t.car && w.all.get(&t.on).is_some_and(|l| l.car)).map(|(e, t)| (*e, w.all[&t.on].clone())).collect();
        for (e, l) in lorries {
            let (sin, cos) = l.rot[2].sin_cos();
            w.all.entry(e).and_modify(|t| (t.pos, t.rot, t.vel) = ([l.pos[0] + sin * 9.0, l.pos[1] - cos * 9.0, l.pos[2]], l.rot, l.vel));
        }
    });
}
fn weigh(t: &mut Thing, s: f32) {
    let ground = t.pos[2] <= 0.0;
    if !t.asleep && !ground {
        t.vel[2] -= 9.81 * s;
    }
    if ground {
        t.dead |= t.vel[2] < -8.0;
        (t.pos[2], t.vel[2]) = (0.0, t.vel[2].max(0.0));
        t.vel = t.vel.map(|v| v * 0.5f32.powf(s * 5.0));
        t.asleep |= t.vel.iter().all(|v| v.abs() < 0.02);
    }
    if t.asleep {
        (t.vel, t.spin) = ([0.0; 3], [0.0; 3]);
    }
    t.blades = (t.blades - 0.1 * s).max(0.0);
}
pub fn asked() -> u32 {
    with(|w| std::mem::take(&mut w.calls).values().sum())
}
pub fn often(name: &str) -> u32 {
    with(|w| w.calls.get(name).copied().unwrap_or(0))
}
pub fn time() -> Option<(u32, f64)> {
    maybe(|w| (w.frame, w.ms))
}

pub fn scripts() -> Option<Vec<u32>> {
    maybe(|w| w.scripts.clone())
}

pub fn exists() -> Option<bool> {
    maybe(|_| true)
}
pub fn list(cars: bool) -> Option<Vec<Entity>> {
    maybe(|w| {
        *w.calls.entry(if cars { "all cars" } else { "all people" }).or_default() += 1;
        w.order.iter().copied().filter(|e| w.all[e].car == cars).collect()
    })
}

pub fn make(which: usize, car: bool, model: u64, pos: [f32; 3], heading: f32) -> Option<Entity> {
    if car && model == TRAIN {
        with(|w| *w.odd.entry("a train was made".into()).or_default() += 1);
    }
    let ready = with(|w| {
        let ms = w.ms;
        let at = *w.coming.entry(which).or_insert(ms + 100.0 + (w.hi % 11) as f64 * 10.0);
        (ms >= at).then(|| {
            w.coming.remove(&which);
            *w.calls.entry("made").or_default() += 1;
            ms
        })
    })?;
    Some(add(Thing { pos, car, model, rot: [0.0, 0.0, heading], born: Some(ready), ..Thing::default() }))
}

pub fn call(name: &'static str, args: &[u64]) -> Option<[u64; 2]> {
    maybe(|w| {
        *w.calls.entry(name).or_default() += 1;
        let cells = |e: Entity| [e.lo, e.hi];
        if name == "PLAYER_PED_ID" {
            return cells(w.me);
        }
        match name {
            "HAS_MODEL_LOADED" | "IS_MODEL_IN_CDIMAGE" | "VI_COOP_REQUEST_PED_REMOVAL_CONTEXT" => return [1, 0],
            "IS_MODEL_A_VEHICLE" => return [(args[0] < 100 || crate::race::CARS.iter().any(|c| c.1 == args[0])).into(), 0],
            "IS_CONTROL_PRESSED" if args[1] == crate::signals::INPUT_VEH_HORN => return [w.honks.into(), 0],
            "HAS_COLLISION_LOADED_AROUND_ENTITY" => return [1, 0],
            "_0x6241EB3F464A92E9" => return [(args[0] == HELI).into(), 0],
            "_0x535078529427C5E3" => return [(args[0] == PLANE).into(), 0],
            "TASK_LEAVE_VEHICLE" => {
                let car = Entity { lo: args[2], hi: args[3] };
                if let Some(t) = w.all.get_mut(&car).filter(|t| flies(t.model)) {
                    if t.pos[2] > 0.05 && args[4] != 16 {
                        *w.odd.entry("climbs out in the air".into()).or_default() += 1;
                    }
                    t.seats.iter_mut().filter(|s| s.lo == args[0] && s.hi == args[1]).for_each(|s| *s = Entity::default());
                }
            }
            "IS_THIS_MODEL_A_BOAT" => return [matches!(args[0], BOAT | JETSKI | ROWING).into(), 0],
            "IS_THIS_MODEL_A_TRAIN" => return [(args[0] == TRAIN).into(), 0],
            "DELETE_VEHICLE" | "DELETE_PED" | "SET_ENTITY_AS_NO_LONGER_NEEDED" => {
                // SAFETY: the mod hands over an entity of its own.
                let e = unsafe { *(args[0] as *const Entity) };
                w.check(name, e, args);
                if name.starts_with("DELETE") { w.delete(e) } else { w.all.entry(e).and_modify(|t| t.born = None); }
                return [0; 2];
            }
            "SET_AI_MELEE_WEAPON_DAMAGE_MODIFIER" => { w.fists = unf(args[0]); return [0; 2] }
            "GET_SCREEN_COORD_FROM_WORLD_COORD" if w.sees => {
                // SAFETY: the mod's own two numbers.
                [args[2], args[3]].into_iter().for_each(|at| unsafe { *(at as *mut f32) = 0.5 });
                return [1, 0];
            }
            "RESET_AI_MELEE_WEAPON_DAMAGE_MODIFIER" => { w.fists = 1.0; return [0; 2] }
            "TASK_MELEE" => {
                // SAFETY: the mod's block, which begins with who swings and at whom.
                let b = unsafe { *(args[0] as *const [u64; 4]) };
                let ms = w.ms;
                w.all.get_mut(&Entity { lo: b[0], hi: b[1] }).into_iter().for_each(|t| (t.melee, t.target) = (ms + 700.0, Entity { lo: b[2], hi: b[3] }));
                return [0; 2];
            }
            "SHOOT_SINGLE_BULLET_BETWEEN_COORDS_IGNORE_ENTITY" => {
                w.bullets.push(([unf(args[2]), unf(args[2] >> 32), unf(args[3])], args[4]));
                return [0; 2];
            }
            "IS_WEAPON_VALID" => return [1, 0],
            "GET_WEAPONTYPE_GROUP" => return [crate::moves::name("group_rifle").into(), 0],
            _ => {}
        }
        let of = Entity { lo: args.first().copied().unwrap_or(0), hi: args.get(1).copied().unwrap_or(0) };
        w.check(name, of, args);
        if name == "SET_PED_INTO_VEHICLE" && w.all.values().any(|t| t.seats.contains(&of) && !t.held && t.vel.iter().any(|v| v.abs() > 1.0)) {
            *w.odd.entry("out of one car into another at speed".into()).or_default() += 1;
        }
        let sits = match name {
            "IS_PED_IN_ANY_VEHICLE" | "GET_VEHICLE_PED_IS_USING" => w.all.iter().find(|(_, t)| t.seats.contains(&of)).map(|(e, _)| *e),
            "TASK_LEAVE_VEHICLE" => {
                w.left.push((of, args[4]));
                w.all.values_mut().for_each(|t| t.seats.iter_mut().filter(|s| **s == of).for_each(|s| *s = Entity::default()));
                let air = w.all.get(&Entity { lo: args[2], hi: args[3] }).is_some_and(|t| t.air);
                w.all.entry(of).and_modify(|t| t.air = air);
                return [0; 2];
            }
            "SET_PED_INTO_VEHICLE" | "TASK_WARP_PED_INTO_VEHICLE" => {
                let car = Entity { lo: args[2], hi: args[3] };
                w.all.values_mut().for_each(|t| t.seats.iter_mut().filter(|s| **s == of).for_each(|s| *s = Entity::default()));
                if let Some(t) = w.all.get_mut(&car) { t.seats[(args[4] as i64 + 1) as usize] = of }
                return [0; 2];
            }
            _ => None,
        };
        let (ms, humans) = (w.ms, w.humans);
        if name == "IS_ENTITY_ATTACHED_TO_ANY_VEHICLE" {
            return [w.all.get(&of).and_then(|t| w.all.get(&t.on)).is_some_and(|o| o.car).into(), 0];
        }
        let Some(t) = w.all.get_mut(&of) else { return [0; 2] };
        let place = |p: [f32; 3]| [xy(p), f(p[2])];
        let given = |a: &[u64]| [unf(a[2]), unf(a[2] >> 32), unf(a[3])];
        match name {
            "DOES_ENTITY_EXIST" => [1, 0],
            "GET_ENTITY_COORDS" => place(t.pos),
            "GET_ENTITY_ROTATION" => place(t.rot),
            "GET_ENTITY_MODEL" => [t.model, 0],
            "GET_ENTITY_SPEED" => [f(t.vel.iter().map(|v| v * v).sum::<f32>().sqrt()), 0],
            "GET_PED_IN_VEHICLE_SEAT" => cells(t.seats[(args[2] as i64 + 1) as usize]),
            "IS_VEHICLE_SEAT_FREE" => [(t.car && t.seats[(args[2] as i64 + 1) as usize] == Entity::default()).into(), 0],
            "GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS" => [match t.model { BUS => 14, TRAILER => -1, _ => 3 } as i32 as u32 as u64, 0],
            "IS_ENTITY_IN_AIR" => [(t.air || flies(t.model) && t.pos[2] > 0.05).into(), 0],
            "IS_PED_FALLING" => [(t.air && !t.car && sits.is_none()).into(), 0],
            "GET_ENTITY_HEIGHT_ABOVE_GROUND" => [f(if flies(t.model) { t.pos[2] } else if t.air { 80.0 } else { 0.5 }), 0],
            "GET_ENTITY_UPRIGHT_VALUE" => [f(1.0), 0],
            "GET_ENTITY_ATTACHED_TO" => cells(t.on),
            "IS_PED_HUMAN" => [(humans && !t.car).into(), 0],
            "IS_ENTITY_A_PED" => [(!t.car).into(), 0],
            "IS_ENTITY_ATTACHED" => [(t.on != Entity::default()).into(), 0],
            "IS_PED_IN_ANY_VEHICLE" => [sits.is_some().into(), 0],
            "GET_VEHICLE_PED_IS_USING" => cells(sits.unwrap_or_default()),
            "SET_ENTITY_COORDS_NO_OFFSET" => { (t.pos, t.asleep) = (given(args), false); [0; 2] }
            "ACTIVATE_PHYSICS" => { t.asleep &= !flies(t.model); [0; 2] }
            "IS_ENTITY_STATIC" => [t.asleep.into(), 0],
            "IS_PED_ON_SPECIFIC_VEHICLE" => [(t.deck != Entity::default() && t.deck == Entity { lo: args[2], hi: args[3] }).into(), 0],
            "SET_PED_CAN_RAGDOLL" => { t.firm = args[2] == 0; [0; 2] }
            "GET_PED_RELATIONSHIP_GROUP_HASH" => [t.group, 0],
            "GET_VEHICLE_BODY_HEALTH" | "GET_VEHICLE_ENGINE_HEALTH" | "GET_VEHICLE_PETROL_TANK_HEALTH" if flies(t.model) => [f(1.0), 0],
            "SET_VEHICLE_ENGINE_ON" => { t.engine = args[2] != 0; [0; 2] }
            "_0xD33613CFE552CF8A" => [t.engine.into(), 0],
            "_0xEF04CB3267A60B06" => { t.blades = 1.0; [0; 2] }
            "_0xA8495F4E84092CC4" => { t.blades = unf(args[2]); [0; 2] }
            "SET_ENTITY_NO_COLLISION_ENTITY" => { t.through = (args[4] == 0).then_some(Entity { lo: args[2], hi: args[3] }); [0; 2] }
            "SET_ENTITY_VELOCITY" => {
                t.vel = if t.anchored || t.asleep || t.held { [0.0; 3] } else { given(args) };
                t.anchored |= matches!(t.model, BOAT | JETSKI | ROWING) && t.vel == [0.0; 3];
                [0; 2]
            }
            "SET_VEHICLE_FORWARD_SPEED" => {
                let (v, (sin, cos)) = (unf(args[2]), t.rot[2].sin_cos());
                (t.vel, t.asleep) = ([-sin * v, cos * v, 0.0], false);
                [0; 2]
            }
            "IS_ENTITY_A_VEHICLE" => [t.car.into(), 0],
            "SET_BOAT_ANCHOR" => { t.anchored = args[2] != 0; [0; 2] }
            "SET_ENTITY_ROTATION" => { (t.rot, t.spin) = (given(args), [0.0; 3]); [0; 2] }
            "SET_ENTITY_ANGULAR_VELOCITY" => { t.spin = given(args); [0; 2] }
            "HAS_ENTITY_COLLIDED_WITH_ANYTHING" => [(t.hit > ms).into(), 0],
            "IS_ENTITY_DEAD" => [t.dead.into(), 0],
            "IS_PED_PERFORMING_MELEE_ACTION" | "IS_PED_IN_MELEE_COMBAT" => [(t.melee > ms).into(), 0],
            "GET_MELEE_TARGET_FOR_PED" => cells(t.target),
            "CLEAR_PED_TASKS" => { t.melee = 0.0; [0; 2] }
            "IS_PED_RAGDOLL" => [(t.limp > ms).into(), 0],
            "WAS_PED_KNOCKED_OUT" => [(t.out > ms).into(), 0],
            "_0x54B629567F80CD9A" => { t.limp = ms + 2000.0; [1, 0] }
            "TASK_KNOCKED_OUT" => { t.out = ms + args[2] as f64; [0; 2] }
            "SET_ENTITY_COLLISION" => { t.hollow = args[2] == 0; [0; 2] }
            "FREEZE_ENTITY_POSITION" => { t.held = args[2] != 0; if t.held { t.vel = [0.0; 3] } [0; 2] }
            "SET_ENTITY_VISIBLE" => { t.unseen = args[2] == 0; [0; 2] }
            "GET_ENTITY_HEALTH" => [t.hp.into(), 0],
            "IS_ENTITY_A_MISSION_ENTITY" => [t.story.into(), 0],
            "GET_CURRENT_PED_WEAPON" => {
                // SAFETY: the mod's own word.
                unsafe { *(args[2] as *mut u64) = t.weapon.into() };
                [1, 0]
            }
            "GET_CURRENT_PED_WEAPON_ENTITY_INDEX" => cells(if t.weapon == 0 { Entity::default() } else { t.arm }),
            "HAS_PED_GOT_WEAPON" => [t.has.contains(&(args[2] as u32)).into(), 0],
            "SET_CURRENT_PED_WEAPON" => {
                let w = args[2] as u32;
                if w == crate::moves::UNARMED { t.weapon = 0 } else if t.has.contains(&w) { t.weapon = w }
                [0; 2]
            }
            "IS_PED_IN_COMBAT" => [(t.foe != Entity::default() && t.foe == Entity { lo: args[2], hi: args[3] }).into(), 0],
            "IS_PED_SHOOTING" => [t.fires.into(), 0],
            "GET_RELATIONSHIP_BETWEEN_PEDS" => [if t.stands == 0 { 255 } else { t.stands }, 0],
            "HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY" => [t.harmed.into(), 0],
            "CLEAR_ENTITY_LAST_DAMAGE_ENTITY" => { t.harmed = false; [0; 2] }
            "GET_ENTITY_MAX_HEALTH" => [t.most.into(), 0],
            "APPLY_DAMAGE_TO_PED" => {
                let by = args[2] as u16;
                t.dead |= by >= 1000 || t.most > 0 && by >= t.hp;
                t.hp = t.hp.saturating_sub(by);
                [0; 2]
            }
            "SET_ENTITY_HEALTH" => { (t.hp, t.dead) = (args[2] as u16, args[2] == 0); [0; 2] }
            "DOES_ENTITY_BELONG_TO_THIS_SCRIPT" => [t.born.is_some().into(), 0],
            _ => [0; 2],
        }
    })
}
