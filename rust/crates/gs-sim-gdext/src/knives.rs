//! `GSSimKnives`: the whole tick, mirror flight and frame of gs-weapon's `GSWeaponKnives` in one call each.
//! The layer keeps its Knife objects and rules. The native pass owns stock contacts, returns, pickups and presentation.

use crate::gs_weapon::inventory;
use crate::ribbons::v;
use crate::stock::Stock;
mod events;
mod launch;
pub(crate) mod mirror;
#[cfg(feature = "net_core")]
pub(crate) mod wire;
pub(crate) use launch::command;
static KNIVES: Stock = Stock::new(
    "gs_weapon_knives.gd",
    &[
        "_tell",
        "_finish",
        "_kill",
        "_give_back",
        "_end_bare_hands",
        "_mark_wound",
        "_make_holder",
        "_drop_view",
    ],
);
#[cfg(feature = "motor")]
static FC: Stock = Stock::new("fc_game.gd", &["player_for", "player_ids"]);
#[cfg(feature = "motor")]
static PLAYER: Stock = Stock::new("fc_player.gd", &["is_alive", "muzzle_position"]);
#[cfg(feature = "survivors")]
static SURVIVOR: Stock = Stock::new("zz_player.gd", &["is_alive", "muzzle_position"]);

fn player_for(call: &Callable, id: i64) -> Option<Obj> {
    #[cfg(feature = "motor")]
    if call.method_name() == Some("player_for".into())
        && let Some(mut game) = call.object()
        && FC.extends(&game)
    {
        return crate::fc_tick::who::player_of(&mut game, id);
    }
    call.call(vslice![id]).try_to().ok()
}

fn ids_of(call: &Callable) -> Variant {
    #[cfg(feature = "motor")]
    if call.method_name() == Some("player_ids".into())
        && let Some(mut game) = call.object()
        && FC.extends(&game)
    {
        return crate::fc_tick::who::ids(&mut game);
    }
    call.call(&[])
}

fn lives(player: &mut Obj) -> bool {
    #[cfg(feature = "motor")]
    if PLAYER.extends(player) {
        return crate::fc_tick::who::living(player);
    }
    #[cfg(feature = "survivors")]
    if SURVIVOR.extends(player) && SURVIVOR.own(player) & 1 == 0 {
        return crate::zz_survivor::is_alive(player);
    }
    player.call("is_alive", &[]).booleanize()
}

fn muzzle(player: &mut Obj) -> Option<Vector3> {
    #[cfg(feature = "motor")]
    if PLAYER.extends(player) {
        return Some(crate::fc_tick::who::muzzle(player));
    }
    // A survivor's hand is their eye; a script's own `eye_position` is still asked.
    #[cfg(feature = "survivors")]
    if SURVIVOR.extends(player) && SURVIVOR.own(player) & 2 == 0 {
        let controller: Obj = player.get("controller").try_to().ok()?;
        let state: Obj = controller.get("state").try_to().ok()?;
        return Some(crate::zz_own::eye_position(player, &state));
    }
    player.call("muzzle_position", &[]).try_to().ok()
}

use crate::roster_tick::{field, put};
use crate::thrown::{g, placed};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform, minf};
use gs_sim_present::thrown::{knife_holder, knife_tumble};
use gs_sim_weapon::knives::{self, Path};
use std::rc::Rc;

/// `GSWeaponKnives.Phase`.
const FLY: i64 = 0;
const STUCK: i64 = 2;
const GONE: i64 = 3;
/// Seconds a flight, and a knife lying about, last before it goes back to its owner.
const FLIGHT_SECONDS: f64 = 10.0;
const LIFETIME_SECONDS: f64 = 90.0;
/// How far the tip goes in, how far off a ragdoll part may be, and how long one is looked for.
const EMBED: f32 = 0.07;
const PART_REACH: f64 = 1.2;
const SEEK_SECONDS: f64 = 0.6;
/// `GSWeaponCommand.BUTTON_AIM`.
const BUTTON_AIM: i64 = 1 << 8;
/// Radians a second it tumbles.
const SPIN: f64 = 22.0;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}

names! {
    // The layer.
    _knives, _empty_for, _model_box, rules, weapon_id, is_authority, tick_rate, glide_sync_ticks, combat, player_for,
    player_ids, near_ids, ragdolls, _kill, _tell, _finish, _give_back, _end_bare_hands, _make_holder, _mark_wound,
    // A knife.
    owner, phase, victim, at, velocity, facing, age, bounces, holder, part, part_local, seek, spun, bled, settled,
    drawn_phase, drawn_at, drawn_facing, speed, boomerang, glide, turn, origin, path_dir, path_side, path_out,
    path_radius, path_angle, path_flown, path_len, leg, homing, riding, offset,
    // A player.
    arsenal, controller, state, position,
    // The throw key.
    _aim_held, _charge, id, buttons,
    // Combat and the ragdolls.
    point, normal, blocked, live, part_nodes,
}

type Obj = Gd<Object>;

fn vec(o: &Obj, name: &StringName) -> Vec3 {
    v(field(o, name).unwrap_or(Vector3::ZERO))
}

fn float(o: &Obj, name: &StringName) -> f64 {
    field(o, name).unwrap_or(0.0)
}

fn int(o: &Obj, name: &StringName) -> i64 {
    field(o, name).unwrap_or(0)
}

fn on(o: &Obj, name: &StringName) -> bool {
    field(o, name).unwrap_or(false)
}

fn put_vec(o: &mut Obj, name: &StringName, value: Vec3) {
    put(o, name, g(value));
}

/// Player ids as a game answers them: packed, or an array of ints.
fn id_list(answer: &Variant) -> Vec<i64> {
    if let Ok(packed) = answer.try_to::<PackedInt64Array>() {
        return packed.to_vec();
    }
    if let Ok(packed) = answer.try_to::<PackedInt32Array>() {
        return packed.as_slice().iter().map(|&id| i64::from(id)).collect();
    }
    let Ok(list) = answer.try_to::<AnyArray>() else {
        return Vec::new();
    };
    list.iter_shared()
        .filter_map(|id| id.try_to_relaxed::<i64>().ok())
        .collect()
}

/// The knives of [param layer] as they are now: a script may add or erase some while they are walked.
fn knives_of(layer: &Obj, k: &Names) -> Vec<Obj> {
    let Some(all) = field::<AnyDictionary>(layer, &k._knives) else {
        return Vec::new();
    };
    all.values_array()
        .iter_shared()
        .filter_map(|knife| knife.try_to().ok())
        .collect()
}

fn path_of(knife: &Obj, k: &Names) -> Path {
    Path {
        origin: vec(knife, &k.origin),
        dir: vec(knife, &k.path_dir),
        side: vec(knife, &k.path_side),
        out: float(knife, &k.path_out),
        radius: float(knife, &k.path_radius),
        angle: float(knife, &k.path_angle),
    }
}

/// One contact of a sweep.
struct Contact {
    hit: Obj,
    point: Vec3,
    normal: Vec3,
    blocked: bool,
}

/// One pass over the layer: what it reads once, and the names.
struct Pass<'a> {
    k: &'a Names,
    layer: Obj,
    combat: Option<Obj>,
    player_for: Callable,
    rules: VarDictionary,
    weapon_id: Variant,
    delta: f64,
    authority: bool,
    /// Everybody's feet, or those `near_ids` named, gathered when a knife first asks.
    everybody: Option<Vec<(i64, Obj, Vec3)>>,
    near: Option<Vec<(i64, Obj, Vec3)>>,
}

impl<'a> Pass<'a> {
    fn new(layer: Obj, delta: f64, k: &'a Names) -> Self {
        Self {
            k,
            combat: field(&layer, &k.combat),
            player_for: field(&layer, &k.player_for).unwrap_or_else(Callable::invalid),
            rules: crate::any_dict::element(&layer.get(&k.rules)),
            weapon_id: layer.get(&k.weapon_id),
            delta,
            authority: on(&layer, &k.is_authority),
            everybody: None,
            near: None,
            layer,
        }
    }

    fn rule(&self, name: &str, unset: f64) -> f64 {
        self.rules
            .get(name)
            .and_then(|value| value.try_to_relaxed().ok())
            .unwrap_or(unset)
    }

    fn custom(&self, mask: u32) -> bool {
        !KNIVES.extends(&self.layer) || KNIVES.own(&self.layer) & mask != 0
    }

    fn tell(&mut self, knife: &Obj) {
        if self.custom(1) {
            self.layer.call(&self.k._tell, &[knife.to_variant()]);
        } else {
            events::tell(&mut self.layer, knife, self.k)
        }
    }

    fn finish(&mut self, knife: &Obj, to: i64, returning: bool) {
        let args = [knife.to_variant(), to.to_variant(), returning.to_variant()];
        if self.custom(2) {
            self.layer.call(&self.k._finish, &args);
        } else {
            self.finish_stock(knife, to, returning)
        }
    }

    /// Player [param id] when there is one and they live.
    fn living(&self, id: i64) -> Option<Obj> {
        if !self.player_for.is_valid() {
            return None;
        }
        let mut player = player_for(&self.player_for, id)?;
        self.lives(&mut player).then_some(player)
    }

    fn lives(&self, player: &mut Obj) -> bool {
        lives(player)
    }

    /// Whether [param player] has an arsenal without this knife in it.
    fn wants(&self, player: &Obj) -> bool {
        field::<Obj>(player, &self.k.arsenal)
            .is_some_and(|mut arsenal| !inventory::carries(&mut arsenal, &self.weapon_id.to()))
    }

    fn feet(&self, player: &Obj) -> Option<Vec3> {
        let controller: Obj = field(player, &self.k.controller)?;
        let state: Obj = field(&controller, &self.k.state)?;
        crate::fps_state::field(&state, "position").map(v)
    }

    /// The hand of knife [param knife]'s thrower, while they live and could take it back.
    fn hand(&self, knife: &Obj) -> Option<Vec3> {
        let mut thrower = self.living(int(knife, &self.k.owner))?;
        if !self.wants(&thrower) {
            return None;
        }
        muzzle(&mut thrower).map(v)
    }

    /// What the blade meets on [param step]: bodies too until its first bounce, on the server. The game's own trace casts it.
    fn sweep(&self, knife: &Obj, step: Vec3) -> Option<Contact> {
        let k = self.k;
        let mut combat = self.combat.clone()?;
        let length = step.length();
        if length <= 0.0 {
            return None;
        }
        let hit = crate::gs_combat::resolve::bullets::knife(
            &mut combat,
            g(vec(knife, &k.at)),
            g(step.normalized()),
            length as f64,
            int(knife, &k.owner),
            self.authority && int(knife, &k.bounces) == 0,
        )?;
        Some(Contact {
            point: vec(&hit, &k.point),
            normal: vec(&hit, &k.normal),
            blocked: on(&hit, &k.blocked),
            hit,
        })
    }

    fn bounce(&self, knife: &mut Obj, contact: &Contact) {
        let k = self.k;
        let after = knives::bounce(
            vec(knife, &k.velocity),
            vec(knife, &k.facing),
            int(knife, &k.bounces),
            contact.point,
            contact.normal,
        );
        put_vec(knife, &k.at, after.at);
        put_vec(knife, &k.velocity, after.velocity);
        put(knife, &k.bounces, after.bounces);
        if after.rests {
            put_vec(knife, &k.facing, after.facing);
            put(knife, &k.phase, 1_i64);
        }
    }

    /// A Boomerang that will not be caught falls from where it is.
    fn drop_out(&mut self, knife: &mut Obj) {
        let k = self.k;
        put(knife, &k.glide, false);
        put(knife, &k.homing, false);
        put_vec(knife, &k.turn, Vec3::ZERO);
        put_vec(knife, &k.velocity, Vec3::ZERO);
        put(knife, &k.bounces, int(knife, &k.bounces).max(1));
        self.tell(knife);
    }

    /// Bends a homing one toward the hand; false when it is over (caught, or nobody to catch it).
    fn home(&mut self, knife: &mut Obj) -> bool {
        let k = self.k;
        let Some(hand) = self.hand(knife) else {
            self.drop_out(knife);
            return false;
        };
        let to = hand - vec(knife, &k.at);
        let speed = float(knife, &k.speed);
        if f64::from(to.length()) <= self.rule("pickup", 1.0) + speed * self.delta {
            self.finish(knife, int(knife, &k.owner), true);
            return false;
        }
        let bent = knives::home(vec(knife, &k.velocity), to, speed);
        put_vec(knife, &k.velocity, bent);
        true
    }

    /// Whether the thrower catches it as it passes their hand on the way back.
    fn catches(&mut self, knife: &Obj) -> bool {
        let reach = self.rule("boomerang_catch", 0.0);
        if reach <= 0.0 {
            return false;
        }
        let at = vec(knife, &self.k.at);
        let near = self
            .hand(knife)
            .is_some_and(|hand| f64::from(hand.distance_to(at)) <= reach);
        if near {
            self.finish(knife, int(knife, &self.k.owner), true);
        }
        near
    }

    /// Moves the Boomerang along its path: the step to take, and whether that is its end.
    fn along_path(&mut self, knife: &mut Obj) -> (Vec3, bool) {
        let k = self.k;
        let (path, speed) = (path_of(knife, k), float(knife, &k.speed));
        let length = float(knife, &k.path_len);
        let flown = minf(float(knife, &k.path_flown) + speed * self.delta, length);
        let mut arrived = flown >= length;
        let (place, heading) = path.point(flown);
        put(knife, &k.path_flown, flown);
        put_vec(knife, &k.velocity, heading.scale(speed));
        let step = if arrived { path.origin } else { place } - vec(knife, &k.at);
        let leg = path.leg(flown);
        if leg != int(knife, &k.leg) {
            put(knife, &k.leg, leg);
            put_vec(knife, &k.turn, path.turn(leg, speed));
            if leg == 2 && self.rule("boomerang_to_thrower", 0.0) != 0.0 {
                put(knife, &k.homing, true);
                put(knife, &k.path_len, 0.0);
                arrived = false;
            }
            self.tell(knife);
        }
        (step, arrived)
    }

    /// The velocity after the tick's fall or turn, written back.
    fn coast(&self, knife: &mut Obj, glides: bool) -> Vec3 {
        let k = self.k;
        let velocity = vec(knife, &k.velocity);
        let velocity = if glides {
            knives::glide(velocity, vec(knife, &k.turn), self.delta)
        } else {
            knives::fall(velocity, int(knife, &k.bounces), self.delta)
        };
        put_vec(knife, &k.velocity, velocity);
        velocity
    }

    fn fly(&mut self, knife: &mut Obj) {
        let k = self.k;
        let glides = on(knife, &k.glide);
        let homing = glides && on(knife, &k.homing);
        let (step, arrived) = if glides && !homing && float(knife, &k.path_len) > 0.0 {
            self.along_path(knife)
        } else {
            if homing && !self.home(knife) {
                return;
            }
            (self.coast(knife, glides).scale(self.delta), false)
        };
        if let Some(contact) = self.sweep(knife, step) {
            let args = [knife.to_variant(), contact.hit.to_variant()];
            if !contact.blocked
                && if self.custom(4) {
                    self.layer.call(&k._kill, &args).booleanize()
                } else {
                    self.kill_stock(knife, &contact.hit)
                }
            {
                return;
            }
            put(knife, &k.glide, false);
            put_vec(knife, &k.turn, Vec3::ZERO);
            self.bounce(knife, &contact);
            self.tell(knife);
            return;
        }
        put_vec(knife, &k.at, vec(knife, &k.at) + step);
        let velocity = vec(knife, &k.velocity);
        if velocity.length() > 0.5 {
            put_vec(knife, &k.facing, velocity.normalized());
        }
        let returning = on(knife, &k.boomerang) && glides && int(knife, &k.leg) == 2;
        if returning && self.catches(knife) {
            return;
        }
        if arrived {
            put_vec(knife, &k.at, vec(knife, &k.origin));
            self.drop_out(knife);
        }
    }

    /// Keeps a knife in a living body with it; once they are dead it stays where it was.
    fn ride(&mut self, knife: &mut Obj) {
        let k = self.k;
        let Some(victim) = self.living(int(knife, &k.victim)) else {
            put(knife, &k.riding, false);
            self.tell(knife);
            return;
        };
        if let Some(feet) = self.feet(&victim) {
            put_vec(knife, &k.at, feet + vec(knife, &k.offset));
        }
    }

    /// The players of [param ids] with a body, and where it stands.
    fn gather(&self, ids: &[i64]) -> Vec<(i64, Obj, Vec3)> {
        ids.iter()
            .filter_map(|&id| {
                let player = player_for(&self.player_for, id)?;
                let feet = self.feet(&player)?;
                Some((id, player, feet))
            })
            .collect()
    }

    /// The knives lying still handed to the game's `near_ids`, for who may be by one.
    fn ask_near(&mut self, all: &[Obj], reach: f64) {
        let k = self.k;
        let near_ids: Callable = field(&self.layer, &k.near_ids).unwrap_or_else(Callable::invalid);
        if reach <= 0.0 || !near_ids.is_valid() {
            return;
        }
        let still: PackedVector3Array = all
            .iter()
            .filter(|knife| int(knife, &k.phase) != FLY && !on(knife, &k.riding))
            .map(|knife| g(vec(knife, &k.at)))
            .collect();
        if still.is_empty() {
            return;
        }
        #[cfg(feature = "motor")]
        let answer = crate::fc_server::near::knife_ids(&near_ids, still.clone(), reach)
            .unwrap_or_else(|| near_ids.call(vslice![still, reach]));
        #[cfg(not(feature = "motor"))]
        let answer = near_ids.call(vslice![still, reach]);
        if !answer.is_nil() {
            self.near = Some(self.gather(&id_list(&answer)));
        }
    }

    /// Whoever lives without a knife within reach of one lying still takes it.
    fn offer(&mut self, knife: &Obj, was_still: bool, reach: f64) {
        let k = self.k;
        let player_ids: Callable =
            field(&self.layer, &k.player_ids).unwrap_or_else(Callable::invalid);
        if reach <= 0.0 || int(knife, &k.phase) == FLY || !player_ids.is_valid() {
            return;
        }
        let from_near = was_still && self.near.is_some();
        if !from_near && self.everybody.is_none() {
            self.everybody = Some(self.gather(&id_list(&ids_of(&player_ids))));
        }
        let at = vec(knife, &k.at);
        let rider = on(knife, &k.riding).then(|| int(knife, &k.victim));
        let people = if from_near {
            &self.near
        } else {
            &self.everybody
        };
        let by: Vec<(i64, Obj)> = people
            .iter()
            .flatten()
            .filter(|(id, _, feet)| Some(*id) != rider && knives::in_reach(*feet, at, reach))
            .map(|(id, player, _)| (*id, player.clone()))
            .collect();
        for (id, mut player) in by {
            if !self.lives(&mut player) || !self.wants(&player) {
                continue;
            }
            if self.give_back(&player, knife) {
                self.finish(knife, id, false);
                return;
            }
        }
    }

    /// Ends the bare-handed wait of every thrower whose Boomerang no longer glides back.
    fn end_waits(&mut self) {
        let k = self.k;
        let Some(waits) = field::<AnyDictionary>(&self.layer, &k._empty_for) else {
            return;
        };
        if waits.is_empty() {
            return;
        }
        let knives = crate::any_dict::element(&self.layer.get(&k._knives));
        for owner in waits.keys_array().iter_shared() {
            let knife = waits.get(&owner).and_then(|id| knives.get(&id));
            let flies = knife
                .and_then(|w| w.try_to::<Obj>().ok())
                .is_some_and(|w| int(&w, &k.phase) == FLY && on(&w, &k.glide));
            if !flies {
                if self.custom(16) {
                    self.layer.call(&k._end_bare_hands, &[owner]);
                } else {
                    self.end_bare_stock(owner.to())
                }
            }
        }
    }

    fn server(&mut self) {
        let k = self.k;
        let all = knives_of(&self.layer, k);
        let reach = self.rule("pickup", 1.0);
        let rate = int(&self.layer, &k.tick_rate) as f64;
        let sync = int(&self.layer, &k.glide_sync_ticks);
        self.ask_near(&all, reach);
        for mut knife in all {
            let age = int(&knife, &k.age) + 1;
            put(&mut knife, &k.age, age);
            let phase = int(&knife, &k.phase);
            let still = phase != FLY && !on(&knife, &k.riding);
            if phase == FLY {
                self.fly(&mut knife);
            }
            let phase = int(&knife, &k.phase);
            if phase == GONE {
                continue;
            }
            if phase == FLY && sync > 0 && age % sync == 0 && on(&knife, &k.glide) {
                self.tell(&knife);
            }
            if on(&knife, &k.riding) {
                self.ride(&mut knife);
            }
            let lasts = if phase == FLY {
                FLIGHT_SECONDS
            } else {
                LIFETIME_SECONDS
            };
            if age >= (lasts * rate) as i64 {
                self.finish(&knife, int(&knife, &k.owner), true);
                continue;
            }
            self.offer(&knife, still, reach);
        }
        self.end_waits();
    }

    /// A client's mirrors between the server's events, against the world only.
    fn mirrors(&mut self) {
        let k = self.k;
        for mut knife in knives_of(&self.layer, k) {
            if int(&knife, &k.phase) != FLY {
                continue;
            }
            let age = int(&knife, &k.age) + 1;
            put(&mut knife, &k.age, age);
            let glides = on(&knife, &k.glide);
            let step = self.coast(&mut knife, glides).scale(self.delta);
            if let Some(contact) = self.sweep(&knife, step) {
                put(&mut knife, &k.glide, false);
                self.bounce(&mut knife, &contact);
            } else {
                let at = vec(&knife, &k.at) + step;
                put_vec(&mut knife, &k.at, at);
            }
        }
    }

    /// Whether it was drawn at rest where it still is.
    fn stays(&self, knife: &Obj) -> bool {
        let k = self.k;
        on(knife, &k.settled)
            && knife.get(&k.phase) == knife.get(&k.drawn_phase)
            && knife.get(&k.at) == knife.get(&k.drawn_at)
            && knife.get(&k.facing) == knife.get(&k.drawn_facing)
            && !on(knife, &k.riding)
            && float(knife, &k.seek) <= 0.0
    }

    fn settle(&self, knife: &mut Obj) {
        let k = self.k;
        put(knife, &k.settled, true);
        for (drawn, now) in [
            (&k.drawn_phase, &k.phase),
            (&k.drawn_at, &k.at),
            (&k.drawn_facing, &k.facing),
        ] {
            let value = knife.get(now);
            knife.set(drawn, &value);
        }
    }

    fn draw(&mut self, knife: &mut Obj) -> Option<()> {
        let k = self.k;
        let mut holder = match field::<Gd<Node3D>>(knife, &k.holder) {
            Some(holder) => holder,
            None => {
                let made = if self.custom(64) {
                    self.layer.call(&k._make_holder, &[])
                } else {
                    events::holder(&mut self.layer, self.k)?.to_variant()
                };
                knife.set(&k.holder, &made);
                made.try_to().ok()?
            }
        };
        put(knife, &k.settled, false);
        let mut model = holder.get_child(0)?.try_cast::<Node3D>().ok()?;
        let size: Aabb = field(&self.layer, &k._model_box)?;
        let phase = int(knife, &k.phase);
        if phase == STUCK {
            self.draw_stuck(knife, &mut holder, &mut model, size);
            return Some(());
        }
        let (at, facing) = (vec(knife, &k.at), vec(knife, &k.facing));
        let centre = v(size.center());
        holder.set_global_transform(placed(&knife_holder(facing, at)));
        if phase == FLY {
            // End over end about its own centre.
            let spun = float(knife, &k.spun) + SPIN * self.delta;
            put(knife, &k.spun, spun);
            model.set_transform(placed(&knife_tumble(spun, centre)));
        } else {
            // Flat on its side, a hair over the floor.
            let quarter = std::f64::consts::FRAC_PI_2 as f32;
            let mut lie = Xform::from_axis_angle(Vec3::new(0.0, 0.0, -1.0), quarter);
            let up = (f64::from(size.size.x) * 0.5 + 0.005) as f32;
            lie.origin = Vec3::new(0.0, up, 0.0) + lie.basis_xform(-centre);
            model.set_transform(placed(&lie));
            self.settle(knife);
        }
        Some(())
    }

    /// In the body: the tip past the hit point, with the living victim, then with the ragdoll part nearest it.
    fn draw_stuck(
        &mut self,
        knife: &mut Obj,
        holder: &mut Gd<Node3D>,
        model: &mut Gd<Node3D>,
        size: Aabb,
    ) {
        let k = self.k;
        let centre = size.center();
        let place = Vector3::new(-centre.x, -centre.y, -size.position.z - EMBED);
        model.set_transform(Transform3D::new(Basis::IDENTITY, place));
        if !on(knife, &k.bled) || holder.get_child_count() < 2 {
            if self.custom(32) {
                self.layer.call(&k._mark_wound, &[knife.to_variant()]);
            } else {
                events::wound(&self.layer, knife, holder, k)
            }
        }
        let facing = vec(knife, &k.facing);
        if on(knife, &k.riding) {
            let rider = self.living(int(knife, &k.victim));
            if let Some(feet) = rider.and_then(|rider| self.feet(&rider)) {
                let at = feet + vec(knife, &k.offset);
                holder.set_global_transform(placed(&knife_holder(facing, at)));
                return;
            }
            put(knife, &k.riding, false);
            put(knife, &k.seek, SEEK_SECONDS);
        }
        if !knife.get(&k.part).is_nil() {
            let part: Option<Gd<Node3D>> = field(knife, &k.part);
            if let Some(part) = part.filter(|part| part.is_inside_tree()) {
                let local: Transform3D = field(knife, &k.part_local).unwrap_or_default();
                holder.set_global_transform(part.get_global_transform() * local);
                return;
            }
            knife.set(&k.part, &Variant::nil());
        }
        let at = vec(knife, &k.at);
        let here = placed(&knife_holder(facing, at));
        holder.set_global_transform(here);
        let mut seek = float(knife, &k.seek);
        if seek > 0.0 {
            seek -= self.delta;
            if let Some(part) = self.nearest_part(g(at)) {
                let local = part.get_global_transform().affine_inverse() * here;
                put(knife, &k.part, part);
                put(knife, &k.part_local, local);
                put(knife, &k.seek, 0.0);
                return;
            }
            put(knife, &k.seek, seek);
        }
        if seek <= 0.0 {
            self.settle(knife);
        }
    }

    /// The part of the game's ragdolls nearest [param at], within [constant PART_REACH].
    fn nearest_part(&self, at: Vector3) -> Option<Gd<Node3D>> {
        let k = self.k;
        let mut ragdolls: Obj = field(&self.layer, &k.ragdolls)?;
        if !ragdolls.has_method(&k.live) {
            return None;
        }
        #[cfg(feature = "ragdoll")]
        let stock = crate::ragdoll::bodies::live::stock(&ragdolls);
        #[cfg(feature = "ragdoll")]
        let dolls = if stock {
            crate::ragdoll::bodies::live::live(&ragdolls)
        } else {
            ragdolls.call(&k.live, &[]).try_to().ok()?
        };
        #[cfg(not(feature = "ragdoll"))]
        let dolls: AnyArray = ragdolls.call(&k.live, &[]).try_to().ok()?;
        let mut best = None;
        let mut least = PART_REACH;
        for doll in dolls.iter_shared() {
            let Ok(mut doll) = doll.try_to::<Obj>() else {
                continue;
            };
            if !doll.has_method(&k.part_nodes) {
                continue;
            }
            #[cfg(feature = "ragdoll")]
            if stock {
                for part in crate::ragdoll::bodies::live::nodes(&doll).iter_shared() {
                    let away = f64::from(v(part.get_global_position()).distance_to(v(at)));
                    if away < least {
                        least = away;
                        best = Some(part);
                    }
                }
                continue;
            }
            let Ok(parts) = doll.call(&k.part_nodes, &[]).try_to::<AnyArray>() else {
                continue;
            };
            for part in parts.iter_shared() {
                let Ok(part) = part.try_to::<Gd<Node3D>>() else {
                    continue;
                };
                let away = f64::from(v(part.get_global_position()).distance_to(v(at)));
                if away < least {
                    least = away;
                    best = Some(part);
                }
            }
        }
        best
    }
}

/// Nothing of it is borrowed while a script runs, so an event may come back in.
/// How hard a throw wound up for `held` ticks is: `GSWeaponKnives.power_fraction`.
fn power(rules: &AnyDictionary, held: i64, tick_rate: i64) -> f64 {
    let rule = |name: &str, unset: f64| {
        rules
            .get(name)
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or(unset)
    };
    let seconds = rule("charge_sec", 1.0);
    let full = if seconds <= 0.0 {
        1.0
    } else {
        (held as f64 / tick_rate as f64 / seconds).clamp(0.0, 1.0)
    };
    let least = rule("charge_min", 0.35);
    least + (1.0 - least) * full
}

/// `GSSimKnives.input`: the power of the throw this tick makes, if it makes one.
fn throw_key(layer: &Obj, id: i64, mut player: Obj, mut fire: Obj, k: &Names) -> Option<f64> {
    if !on(layer, &k.is_authority) {
        return None;
    }
    let arsenal: Obj = field(&player, &k.arsenal)?;
    let key = id.to_variant();
    let mut aim_held: VarDictionary = field(layer, &k._aim_held)?;
    let mut charge: VarDictionary = field(layer, &k._charge)?;
    let buttons = int(&fire, &k.buttons);
    let down = buttons & BUTTON_AIM != 0;
    let was = aim_held.get(&key).is_some_and(|v| v.booleanize());
    if was != down {
        aim_held.set(&key, &down.to_variant());
    }
    let wound: Option<i64> = charge.get(&key).and_then(|v| v.try_to().ok());
    // Most players on most ticks: nothing held, nothing wound up.
    if !down && wound.is_none() {
        return None;
    }
    let rules: AnyDictionary = field(layer, &k.rules)?;
    if rules.get("enabled").is_some_and(|v| !v.booleanize()) {
        charge.remove(&key);
        return None;
    }
    let def = crate::held_slot::current_def(&arsenal).try_to::<Obj>().ok();
    let in_hand = def.is_some_and(|def| {
        field::<StringName>(&def, &k.id) == field::<StringName>(layer, &k.weapon_id)
    });
    if let Some(held) = wound {
        if !in_hand || !lives(&mut player) {
            charge.remove(&key);
            return None;
        }
        put(&mut fire, &k.buttons, buttons & !BUTTON_AIM);
        if down {
            charge.set(&key, &(held + 1).to_variant());
            return None;
        }
        charge.remove(&key);
        let charges = rules.get("charge").is_some_and(|v| v.booleanize());
        return Some(if charges {
            power(&rules, held, int(layer, &k.tick_rate))
        } else {
            1.0
        });
    }
    if was || !in_hand {
        return None;
    }
    put(&mut fire, &k.buttons, buttons & !BUTTON_AIM);
    if rules.get("charge").is_some_and(|v| v.booleanize()) {
        charge.set(&key, &0_i64.to_variant());
        return None;
    }
    Some(1.0)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKnives {
    #[init(val = Rc::new(Names::new()))]
    k: Rc<Names>,
}

#[godot_api]
impl GSSimKnives {
    #[constant]
    const API: i64 = 1;

    /// One server tick of [param layer], after the players moved: flight, contacts, bounces, the Boomerang's return, the
    /// knives in bodies, expiry, pickups and the bare-handed waits.
    #[func(gd_self)]
    pub(crate) fn tick(this: Gd<Self>, layer: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimKnives.tick");
        let names = this.bind().k.clone();
        Pass::new(layer, delta, &names).server();
    }

    /// The aim key of player `id` for this tick, before they simulate: its rising edge with the knife in hand throws, or
    /// with the rule `charge` winds up and the release throws; the button is cleared on `fire` while it is the knife's.
    /// Answers the power (0 to 1) of a throw to make now, or -1.
    #[func(gd_self)]
    fn input(
        this: Gd<Self>,
        layer: Gd<Object>,
        id: i64,
        player: Gd<Object>,
        fire: Gd<Object>,
    ) -> f64 {
        crate::calls::hit("GSSimKnives.input");
        let names = this.bind().k.clone();
        throw_key(&layer, id, player, fire, &names).unwrap_or(-1.0)
    }

    /// One client tick: the mirrored knives in flight, against the world only.
    #[func(gd_self)]
    pub(crate) fn mirror_tick(this: Gd<Self>, layer: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimKnives.mirror_tick");
        let names = this.bind().k.clone();
        Pass::new(layer, delta, &names).mirrors();
    }

    /// One frame: every knife placed that does not lie where it was drawn last.
    #[func(gd_self)]
    pub(crate) fn draw(this: Gd<Self>, layer: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimKnives.draw");
        let names = this.bind().k.clone();
        let mut pass = Pass::new(layer, delta, &names);
        for mut knife in knives_of(&pass.layer, &names) {
            if !pass.stays(&knife) {
                pass.draw(&mut knife);
            }
        }
    }

    /// Lays the loop a Boomerang [param knife] thrown from its place along its velocity flies, at [param power] (0 to 1).
    #[func(gd_self)]
    fn lay_path(this: Gd<Self>, layer: Gd<Object>, mut knife: Gd<Object>, power: f64) {
        let names = this.bind().k.clone();
        launch::path(&mut Pass::new(layer, 0.0, &names), &mut knife, power);
    }

    /// Where the Boomerang [param knife] is after [param metres] of its path, and the unit direction it points there.
    #[func]
    fn path_point(&self, knife: Gd<Object>, metres: f64) -> VarArray {
        crate::calls::hit("GSSimKnives.path_point");
        let (place, heading) = path_of(&knife, &self.k).point(metres);
        varray![g(place), g(heading)]
    }
}
