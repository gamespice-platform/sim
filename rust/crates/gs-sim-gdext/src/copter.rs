//! `GSSimCopter`: the rest of Smash Copter's tick and frame, everything its platforms (`GSSimDecks`) do not cover.
//!
//! The specification is the game's script: `sc_copter.gd` `_drive`, `sc_player.gd` `_on_simulated`, the loops of
//! `sc_game_world.gd`, `sc_game_toys.gd` and `sc_game_bot_scan.gd` over players and props, `sc_cannon.gd` `_age_props`,
//! `sc_audio.gd` `present` and `sc_copter_body.gd` `_process`. What follows from a landing, a fall or a creak stays there.

use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary};
use godot::classes::RigidBody3D;
use godot::prelude::*;
use gs_sim_decks::{
    Act, Creak, Flight, GONE, STANDING, Vec2, carried, creak, fly, landing, lift, rotor,
};
use gs_sim_math::{Vec3, Xform};
use std::collections::HashSet;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        #[allow(non_snake_case)]
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}

names! {
    // A player.
    stock_reads, is_alive, ground_speed, controller, health, alive, riding, standing_on, mass_kg, carried_metres, _ride_id, _ride_was,
    // Its controller and state.
    state, tunables, position, velocity, mode, ground_id, crouch_fraction, radius, stand_height, crouch_height,
    // A prop.
    instance_id, def, mass,
    // A deck.
    centre, sink, previous_sink, lean, previous_normal,
    // The platforms, and a player's own step after the move.
    _by_body, decks, after_tick,
    // A body that carries whoever stands on it.
    sc_carrier,
}

pub(crate) static AFTER: crate::stock::Stock =
    crate::stock::Stock::new("sc_player.gd", &["after_tick", "_on_simulated"]);

fn vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn vector3(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

fn xform(t: Transform3D) -> Xform {
    let r = t.basis.rows;
    Xform {
        rows: [vec3(r[0]), vec3(r[1]), vec3(r[2])],
        origin: vec3(t.origin),
    }
}

fn row(at: usize) -> i32 {
    i32::try_from(at).unwrap_or(i32::MAX)
}

fn field<T: FromGodot>(of: &Gd<Object>, name: &StringName) -> Option<T> {
    of.get(name).try_to_relaxed::<T>().ok()
}

fn put(of: &mut Gd<Object>, name: &StringName, value: impl ToGodot) {
    of.set(name, &value.to_variant());
}

fn by_id<T: GodotClass + Inherits<Object>>(id: i64) -> Option<Gd<T>> {
    Gd::try_from_instance_id(InstanceId::try_from_i64(id)?).ok()
}

/// A player as every loop here first asks of it.
struct Who {
    player: Gd<Object>,
    controller: Gd<Object>,
    state: Gd<Object>,
    /// Whether `is_alive` and `ground_speed` are the game's own.
    stock: bool,
    alive: bool,
    riding: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCopter {
    #[init(val = Names::new())]
    k: Names,
    /// The props the walk of [`GSSimCopter::landing`] has passed this tick.
    seen: HashSet<i64>,
}

impl GSSimCopter {
    /// `None` when a player is not whole. One that keeps its own `is_alive` is asked.
    fn who(&self, player: &Variant) -> Option<Who> {
        let k = &self.k;
        let mut player = player.try_to::<Gd<Object>>().ok()?;
        let stock = field::<bool>(&player, &k.stock_reads).unwrap_or(true);
        let controller = field::<Gd<Object>>(&player, &k.controller)?;
        let state = field::<Gd<Object>>(&controller, &k.state)?;
        let alive = if stock {
            field::<Gd<Object>>(&player, &k.health)
                .is_none_or(|h| field::<bool>(&h, &k.alive).unwrap_or(false))
        } else {
            player.call(&k.is_alive, &[]).booleanize()
        };
        let riding = field::<bool>(&player, &k.riding)?;
        Some(Who {
            player,
            controller,
            state,
            stock,
            alive,
            riding,
        })
    }

    fn everybody(&self, players: &AnyDictionary) -> Vec<(Variant, Who)> {
        players
            .iter_shared()
            .filter_map(|(id, player)| Some((id, self.who(&player)?)))
            .collect()
    }

    /// `GSPropInstance.body()`.
    fn body_of(&self, prop: &Gd<Object>) -> Option<Gd<RigidBody3D>> {
        by_id(field(prop, &self.k.instance_id)?)
    }

    /// The body of a prop the spawner still counts.
    fn live_body(&self, prop: &Gd<Object>) -> Option<Gd<RigidBody3D>> {
        if !field::<bool>(prop, &self.k.alive)? {
            return None;
        }
        self.body_of(prop)
    }

    /// `ScPlatforms.lift_at`; zero for a deck that has gone.
    fn deck_lift(&self, deck: &Gd<Object>, at: Vec3) -> Option<f64> {
        let k = &self.k;
        if field::<i32>(deck, &k.state)? == GONE {
            return None;
        }
        let lean = field::<Vector2>(deck, &k.lean)?;
        Some(lift(
            vec3(field(deck, &k.centre)?),
            field(deck, &k.sink)?,
            field(deck, &k.previous_sink)?,
            Vec2::new(lean.x, lean.y),
            vec3(field(deck, &k.previous_normal)?),
            at,
        ))
    }

    /// `_carry_on_body`: by the body's own motion since the last tick.
    fn ride(
        &self,
        player: &mut Gd<Node3D>,
        me: &mut Gd<Object>,
        state: &mut Gd<Object>,
        ground: i64,
    ) {
        let k = &self.k;
        let body = by_id::<Node3D>(ground).filter(|b| b.has_meta(&k.sc_carrier));
        let Some(body) = body else {
            put(me, &k._ride_id, 0_i64);
            return;
        };
        let now = body.get_global_transform();
        if field::<i64>(me, &k._ride_id) != Some(ground) {
            put(me, &k._ride_id, ground);
            put(me, &k._ride_was, now);
            return;
        }
        let was = field::<Transform3D>(me, &k._ride_was).unwrap_or(now);
        put(me, &k._ride_was, now);
        let Some(at) = crate::fps_state::field::<Vector3>(state, "position") else {
            return;
        };
        if let Some(to) = carried(&xform(now), &xform(was), vec3(at)) {
            player.set_global_position(vector3(to));
            put(state, &k.position, vector3(to));
        }
    }
}

#[godot_api]
impl GSSimCopter {
    /// `ScCopter._drive`: the chassis' own numbers read, the machine flown, and the script told only when it reaches or
    /// leaves its ceiling, or goes over or rights itself.
    #[func]
    fn drive_chassis(&self, mut chassis: Gd<Object>, command: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimCopter.drive_chassis");
        if delta <= 0.0 {
            return;
        }
        let Ok(mut vehicle) = chassis.get("vehicle").try_to::<Gd<Object>>() else {
            return;
        };
        let Ok(body) = vehicle.call("body", &[]).try_to::<Gd<RigidBody3D>>() else {
            return;
        };
        let Ok(tunables) = chassis.get("tunables").try_to::<Gd<Object>>() else {
            return;
        };
        let number = |of: &Gd<Object>, key: &str| -> f64 {
            of.get(key).try_to_relaxed().unwrap_or_default()
        };
        let meta = vehicle.get("meta").to::<AnyDictionary>();
        let cyclic = meta
            .get(&StringName::from("cyclic").to_variant())
            .and_then(|v| v.try_to::<Vector2>().ok())
            .unwrap_or_default();
        let ceiling = meta
            .get(&StringName::from("ceiling").to_variant())
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or_default();
        let flew = self.fly(
            body,
            number(&command, "throttle"),
            number(&command, "brake"),
            cyclic,
            number(&chassis, "steering"),
            number(&chassis, "lift_ratio"),
            number(&chassis, "gravity"),
            number(&chassis, "_top_speed"),
            ceiling,
            number(&tunables, "engine_force"),
            delta,
        );
        let over = flew & 1 != 0;
        if over != chassis.get("_at_ceiling").booleanize() {
            chassis.call("_note_ceiling", vslice![over, ceiling]);
        }
        let inverted = flew & 2 != 0;
        if inverted != chassis.get("_inverted").booleanize() {
            chassis.call("_note_inverted", vslice![inverted]);
        }
    }

    /// One tick of a machine: every force and torque of `ScCopter._drive`, applied in its order. Answers 1 for over its
    /// ceiling plus 2 for on its back; the script tells the edges.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fly(
        &self,
        mut body: Gd<RigidBody3D>,
        throttle: f64,
        brake: f64,
        cyclic: Vector2,
        steering: f64,
        lift_ratio: f64,
        gravity: f64,
        top_speed: f64,
        ceiling: f64,
        engine_force: f64,
        delta: f64,
    ) -> i32 {
        crate::calls::hit("GSSimCopter.fly");
        let flight = Flight {
            at: xform(body.get_global_transform()),
            velocity: vec3(body.get_linear_velocity()),
            spin: vec3(body.get_angular_velocity()),
            mass: f64::from(body.get_mass()),
            throttle,
            brake,
            cyclic: Vec2::new(cyclic.x, cyclic.y),
            steering,
            lift_ratio,
            gravity,
            top_speed,
            ceiling,
            engine_force,
            delta,
        };
        fly(&flight, |act| match act {
            Act::Force(f) => body.apply_central_force(vector3(f)),
            Act::Torque(t) => body.apply_torque(vector3(t)),
        })
    }

    /// A player after its move: `ScPlayer._on_simulated` with the lift of the deck under it, or the ride on a machine.
    /// [param by_body] and [param decks] are the field's own.
    #[func]
    pub(crate) fn carry(
        &self,
        mut player: Gd<Node3D>,
        mut state: Gd<Object>,
        by_body: AnyDictionary,
        decks: AnyArray,
    ) {
        crate::calls::hit("GSSimCopter.carry");
        let k = &self.k;
        let mut me = player.clone().upcast::<Object>();
        let at = crate::fps_state::field::<Vector3>(&state, "position").unwrap_or_default();
        player.set_global_position(at);
        let ground = crate::fps_state::field::<i64>(&state, "ground_id").unwrap_or(0);
        let index = by_body
            .get(ground)
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(-1);
        put(&mut me, &k.standing_on, index.max(-1));
        let Ok(deck) = usize::try_from(index) else {
            self.ride(&mut player, &mut me, &mut state, ground);
            return;
        };
        put(&mut me, &k._ride_id, 0_i64);
        let lift = decks
            .get(deck)
            .and_then(|d| d.try_to::<Gd<Object>>().ok())
            .and_then(|d| self.deck_lift(&d, vec3(at)))
            .unwrap_or(0.0);
        // `is_zero_approx`.
        if lift.abs() < 0.000_01 {
            return;
        }
        let mut to = player.get_global_position();
        to.y = (f64::from(to.y) + lift) as f32;
        player.set_global_position(to);
        let to = player.get_global_position();
        put(&mut state, &k.position, to);
        let metres = field::<f64>(&me, &k.carried_metres).unwrap_or(0.0);
        put(&mut me, &k.carried_metres, metres + lift.abs());
    }

    /// [method carry] for every row of [param due] in [param seated] that is still there, after the rows' walk. Without
    /// platforms ([param platforms] null) a player is only put where it moved to. A class with an `after_tick` or
    /// `_on_simulated` of its own is asked instead.
    #[func]
    pub(crate) fn carry_all(&self, seated: AnyArray, due: PackedInt64Array, platforms: Variant) {
        crate::calls::hit("GSSimCopter.carry_all");
        let k = &self.k;
        let platforms = platforms.try_to::<Gd<Object>>().ok();
        let maps = platforms.as_ref().and_then(|p| {
            Some((
                field::<AnyDictionary>(p, &k._by_body)?,
                field::<AnyArray>(p, &k.decks)?,
            ))
        });
        for row in due.as_slice() {
            let Some(mut player) = usize::try_from(*row)
                .ok()
                .and_then(|at| seated.get(at))
                .and_then(|p| p.try_to::<Gd<Node3D>>().ok())
            else {
                continue;
            };
            let mut me = player.clone().upcast::<Object>();
            if AFTER.own(&me) != 0 {
                if AFTER.own(&me) & 1 != 0 {
                    me.call(&k.after_tick, &[]);
                } else {
                    let state = me.get("controller").to::<Gd<Object>>().get("state");
                    me.call("_on_simulated", &[0i64.to_variant(), state]);
                }
                continue;
            }
            let Some(state) = field::<Gd<Object>>(&me, &k.controller)
                .and_then(|c| field::<Gd<Object>>(&c, &k.state))
            else {
                continue;
            };
            if let Some((by_body, decks)) = &maps {
                self.carry(player, state, by_body.clone(), decks.clone());
            } else {
                player.set_global_position(
                    crate::fps_state::field(&state, "position").unwrap_or_default(),
                );
                put(&mut me, &k.standing_on, -1_i64);
            }
        }
    }

    /// `_apply_wind`: a push on every loose prop, and on whoever is in the air.
    #[func]
    pub(crate) fn blow(
        &self,
        props: AnyArray,
        players: AnyDictionary,
        push: Vector3,
        delta: f64,
        air: i64,
    ) {
        crate::calls::hit("GSSimCopter.blow");
        let all = self.everybody(&players);
        let force = vec3(push);
        for prop in props.iter_shared() {
            let body = prop
                .try_to::<Gd<Object>>()
                .ok()
                .and_then(|p| self.body_of(&p));
            if let Some(mut body) = body
                && !body.is_freeze_enabled()
            {
                let mass = f64::from(body.get_mass());
                body.apply_central_force(vector3(force.scale(mass)));
            }
        }
        let k = &self.k;
        let gust = force.scale(delta);
        for (_, mut who) in all {
            if who.riding || !who.alive || field::<i64>(&who.state, &k.mode) != Some(air) {
                continue;
            }
            let was = field::<Vector3>(&who.state, &k.velocity).unwrap_or_default();
            put(&mut who.state, &k.velocity, vector3(vec3(was) + gust));
        }
    }

    /// `_load_platforms`' rows, in the order `ScPlatforms.load_all` takes them: the decks stood on, where, kilos
    /// and speed for each, then where each prop is and its kilos.
    #[func]
    pub(crate) fn gather_loads(&self, players: AnyDictionary, props: AnyArray) -> VarArray {
        crate::calls::hit("GSSimCopter.gather_loads");
        let k = &self.k;
        let all = self.everybody(&players);
        let mut riders = PackedInt32Array::new();
        let mut rider_at = PackedVector3Array::new();
        let mut weights = PackedFloat64Array::new();
        for (_, mut who) in all {
            let on = field::<i32>(&who.player, &k.standing_on).unwrap_or(-1);
            if on < 0 || who.riding || !who.alive {
                continue;
            }
            let speed = if who.stock {
                let v = field::<Vector3>(&who.state, &k.velocity).unwrap_or_default();
                f64::from(Vec2::new(v.x, v.z).length())
            } else {
                let own = who.player.call(&k.ground_speed, &[]);
                own.try_to_relaxed::<f64>().unwrap_or(0.0)
            };
            riders.push(on);
            rider_at.push(field::<Vector3>(&who.state, &k.position).unwrap_or_default());
            weights.push(field(&who.player, &k.mass_kg).unwrap_or(0.0));
            weights.push(speed);
        }
        let mut prop_at = PackedVector3Array::new();
        let mut prop_kilos = PackedFloat64Array::new();
        for prop in props.iter_shared() {
            let Ok(prop) = prop.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(body) = self.live_body(&prop) else {
                continue;
            };
            let kilos = field::<Gd<Object>>(&prop, &k.def)
                .and_then(|def| field::<f64>(&def, &k.mass))
                .unwrap_or(0.0);
            prop_at.push(body.get_global_position());
            prop_kilos.push(kilos);
        }
        varray![&riders, &rider_at, &weights, &prop_at, &prop_kilos]
    }

    /// `_watch_props` from the prop at [param from] to the next that landed: its index, where and how fast, or empty past
    /// the last. The script lands it and asks again from the next, so a landing is felt by the props after it.
    /// [param velocities] is the script's own memory of the last tick, written here.
    #[func]
    pub(crate) fn landing(
        &mut self,
        props: AnyArray,
        from: i64,
        mut velocities: VarDictionary,
        min_speed: f64,
        loss: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimCopter.landing");
        let from = usize::try_from(from).unwrap_or(0);
        if from == 0 {
            self.seen.clear();
        }
        for at in from..props.len() {
            let Some(prop) = props.get(at).and_then(|p| p.try_to::<Gd<Object>>().ok()) else {
                continue;
            };
            let Some(body) = self.live_body(&prop) else {
                continue;
            };
            let id = field::<i64>(&prop, &self.k.instance_id).unwrap_or(0);
            self.seen.insert(id);
            let was = velocities
                .get(id)
                .and_then(|v| v.try_to::<Vector3>().ok())
                .unwrap_or_default();
            let now = body.get_linear_velocity();
            velocities.set(id, now);
            if let Some(speed) = landing(was.y, now.y, min_speed, loss) {
                return varray![row(at), body.get_global_position(), speed];
            }
        }
        for id in velocities.keys_array().iter_shared() {
            if id.try_to::<i64>().is_ok_and(|i| !self.seen.contains(&i)) {
                velocities.remove(&id);
            }
        }
        VarArray::new()
    }

    /// Whom `_watch_falls` has to look at: the ids of the living that ride, or are at or under [param floor].
    #[func]
    pub(crate) fn fallen(&self, players: AnyDictionary, floor: f64) -> VarArray {
        crate::calls::hit("GSSimCopter.fallen");
        let all = self.everybody(&players);
        let mut ids = VarArray::new();
        for (id, who) in all {
            let low = || {
                field::<Vector3>(&who.state, &self.k.position)
                    .is_some_and(|at| f64::from(at.y) <= floor)
            };
            if who.alive && (who.riding || low()) {
                ids.push(&id);
            }
        }
        varray![&ids]
    }

    /// `_advance_toys`' rows: the living's feet, velocities, radii and heights.
    #[func]
    pub(crate) fn walkers(&self, players: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimCopter.walkers");
        let k = &self.k;
        let all = self.everybody(&players);
        let mut feet = PackedVector3Array::new();
        let mut velocities = PackedVector3Array::new();
        let mut radii = PackedFloat64Array::new();
        let mut heights = PackedFloat64Array::new();
        for (_, who) in all.into_iter().filter(|(_, who)| who.alive) {
            let (mut radius, mut height) = (0.35, 1.8);
            if let Some(tunables) = field::<Gd<Object>>(&who.controller, &k.tunables) {
                let of = |name| field::<f64>(&tunables, name).unwrap_or(0.0);
                let crouch = field::<f64>(&who.state, &k.crouch_fraction).unwrap_or(0.0);
                let stand = of(&k.stand_height);
                radius = of(&k.radius);
                height = stand + (of(&k.crouch_height) - stand) * crouch;
            }
            feet.push(field::<Vector3>(&who.state, &k.position).unwrap_or_default());
            velocities.push(field::<Vector3>(&who.state, &k.velocity).unwrap_or_default());
            radii.push(radius);
            heights.push(height);
        }
        varray![&feet, &velocities, &radii, &heights]
    }

    /// `_age_props`: every age in [param ages] [param delta] older; answers the ids at or past [param limit].
    #[func]
    pub(crate) fn age(&self, mut ages: VarDictionary, delta: f64, limit: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimCopter.age");
        let mut expired = PackedInt64Array::new();
        for key in ages.keys_array().iter_shared() {
            let age = ages
                .get(&key)
                .and_then(|a| a.try_to_relaxed::<f64>().ok())
                .unwrap_or(0.0)
                + delta;
            ages.set(&key, age);
            if age >= limit
                && let Ok(id) = key.try_to::<i64>()
            {
                expired.push(id);
            }
        }
        expired
    }

    /// `ScAudio.present`: the decks whose lean just reached [param at] of [param collapse] and creak now.
    /// [param creaking] is the script's own memory, written here.
    #[func]
    pub(crate) fn creaks(
        &self,
        decks: AnyArray,
        mut creaking: VarDictionary,
        collapse: f64,
        at: f64,
        clears_at: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimCopter.creaks");
        let mut sounds = PackedInt32Array::new();
        for (i, deck) in decks.iter_shared().enumerate() {
            let index = i64::from(row(i));
            let lean = deck
                .try_to::<Gd<Object>>()
                .ok()
                .filter(|d| field::<i32>(d, &self.k.state) == Some(STANDING))
                .and_then(|d| field::<Vector2>(&d, &self.k.lean));
            let Some(lean) = lean else {
                creaking.remove(index);
                continue;
            };
            let fraction = f64::from(Vec2::new(lean.x, lean.y).length()) / collapse;
            match creak(fraction, creaking.contains_key(index), at, clears_at) {
                Creak::Leave => {}
                Creak::Clear => {
                    creaking.remove(index);
                }
                Creak::Sound => {
                    creaking.set(index, true);
                    sounds.push(row(i));
                }
            }
        }
        sounds
    }

    /// A frame of the chopper's rotors, wound toward what the machine is doing; answers their speed.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spin(
        &self,
        body: Gd<RigidBody3D>,
        main: Option<Gd<Node3D>>,
        tail: Option<Gd<Node3D>>,
        speed: f64,
        idle: f64,
        flying: f64,
        delta: f64,
    ) -> f64 {
        crate::calls::hit("GSSimCopter.spin");
        let moving = (!body.is_freeze_enabled())
            .then(|| f64::from(vec3(body.get_linear_velocity()).length()));
        let speed = rotor(speed, moving, idle, flying, delta);
        if let Some(mut main) = main {
            main.rotate_y((speed * delta) as f32);
        }
        if let Some(mut tail) = tail {
            tail.rotate_x((speed * 1.6 * delta) as f32);
        }
        speed
    }
}
