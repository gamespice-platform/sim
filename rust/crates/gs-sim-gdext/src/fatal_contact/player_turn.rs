//! The rest of `GSSimOwnTick`: a player's head (hit zones, the map's volumes skipped, the fall-out check) and its weapon
//! turn (idle row, idle, empty hands or the full context). The rig and the map are called by name.

use crate::own_tick::{GSSimOwnTick, asks, clock};
use crate::roster_tick::{add, field, put};
use crate::stock::Stock;
use crate::zz_own::says_again;
use godot::builtin::AnyArray;
use godot::prelude::*;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        pub(crate) struct Names { $($n: StringName),* }
        impl Names {
            pub(crate) fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    // The head.
    _head_tick, _head_row, _head_rev, _head_reach, _head_ratio, _head_out, _volumes_clear_tick, _tick_start,
    _post_moved, _fit_k, _map, _fall_out_depth, _volumes_send, _visit_map_volumes, _volumes_skip,
    head_verify, head_fast, head_checked, head_misses, head_script, mechanics_skips, lean_tick,
    hitboxes, stand_y, stand_h, height, shape, position, global_position, mechanics, acts, pushes, gravity, conveyors,
    volumes, swim, waist, reach,
    ladder, manifest_path, bounds, spawns, p_hitbox, p_mechanics,
    avatar_crouch_zone_lift_units, avatar_unit_metres,
    // The movement head of a hooked player.
    _yaw_before_tick, _position_two_back, now, wish, _hull_tick, solid_hulls_fn, player_id,
    body_last_tick, body_every, body_skipped, body_d, buttons, has_external_velocity, p_pre,
    // The controller and its state.
    controller, state, motor, tunables, revision, radius, stand_height, crouch_height, crouch_fraction, _f, yaw, pitch,
    tick, current_command, velocity, sprinting,
    // The weapon turn.
    weapons, arsenal, _command, _posture_tick, _cool_now, _idle_now, empty_lane, idle_tick, _late_behind_now, _muzzle,
    _full_ctx, health, simulate_cooling_row, simulate_idle_row, simulate_idle, simulate_tick, simulate_empty,
    view_model, set_sprinting, used, rebase_next_use, charge_weapon_phases, on,
    p_weapons, p_wctx, pwx_cool_row, pwx_idle_row, pwx_idle_ctx, pwx_empty, pwx_full,
    // The weapon context.
    index, charge, held_ticks, aiming, replayed, sprint_blocks_aim, entity, origin, direction, speed, airborne, crouched,
    sliding, wall_running, extra, strafe, hurt_tick, last_damage_tick, sprint_blocks_fire, sprint_can_shoot,
    sprint_shot_follows_barrel, authority,
}

/// `FcVolumePrefilter`: how far a body may move from its tick start, and the reaches below and above it.
const SLACK: f64 = 1.0;
const SIDE: f64 = 3.0;
const DOWN: f64 = 3.0;
const OVER: f64 = 5.0;
/// Values of a row of `GSSimServerTick.post_head`: valid, skip, scale and the feet.
const HEAD_OUT: usize = 6;
/// `GSHitbox.Shape.CAPSULE`.
const CAPSULE: i64 = 0;
/// `pre_answer`'s kind for a body that sits the tick out.
const COASTS: i64 = 2;
/// The state columns read here (`GSFpsStateColumns`).
const COL_VX: usize = 3;
const COL_VZ: usize = 5;
const COL_MODE: usize = 9;
const COL_YAW: usize = 12;
const COL_SLIDE: usize = 17;
const COL_WALL_RUN: usize = 22;
const COL_CROUCH: usize = 30;

type Obj = Gd<Object>;
static RIG: Stock = Stock::new(
    "aw_weapon_rig.gd",
    &[
        "simulate_tick",
        "simulate_idle",
        "simulate_idle_row",
        "simulate_cooling_row",
        "simulate_empty",
        "view_model",
    ],
);
fn stock_rig(rig: &Obj, mask: u32) -> bool {
    RIG.extends(rig)
        && RIG.own(rig) & mask == 0
        && rig.get("_ready_for_use").booleanize()
        && !rig.get("_turn").is_nil()
        && !rig.get("phase_timers").booleanize()
}
fn rig_tick(rig: &mut Obj, command: &Variant, tick: i64, ctx: Option<Obj>, k: &Names) -> Variant {
    if stock_rig(rig, 1)
        && let Ok(command) = command.try_to::<Obj>()
        && let Ok(arsenal) = rig.get("arsenal").try_to::<Obj>()
    {
        let bound = crate::fc_tick::global("AwWallSlam")
            .is_some_and(|wall| wall.get("bound_first").booleanize());
        let out = crate::gs_weapon::rig_turn::GSSimRigTurn {}.tick(
            rig.clone(),
            command,
            tick,
            ctx,
            crate::gs_weapon::lanes::gate(&arsenal),
            bound,
            false,
        );
        return out.to_variant();
    }
    rig.call(&k.simulate_tick, vslice![*command, tick, ctx])
}

/// What the head and the weapon turn keep between players: their names and the game's weapon census script.
pub(crate) struct Turn {
    k: Names,
    census: Option<Obj>,
    /// The game's body tunables script: the crouched zones' lift and the map unit, both statics.
    pub(crate) sizes: Option<Obj>,
}

impl Default for Turn {
    fn default() -> Self {
        Self {
            k: Names::new(),
            census: None,
            sizes: None,
        }
    }
}

#[godot_api(secondary)]
impl GSSimOwnTick {
    /// [param sizes] is the body tunables script (the crouched zones' lift and the map unit); [param census] the one whose
    /// `on` turns the weapon tick's split sections on.
    #[func]
    fn set_scripts(&mut self, sizes: Obj, census: Obj) {
        crate::calls::hit("GSSimOwnTick.set_scripts");
        self.turn.sizes = Some(sizes);
        self.turn.census = Some(census);
    }

    /// The post-head pass's gate: 1 marked clear on [param tick] with a body inside the prefilter's reaches, 0 not, -1 no
    /// motor or tunables.
    #[func]
    fn head_gate(&self, mut player: Obj, tick: i64) -> f64 {
        crate::calls::hit("GSSimOwnTick.head_gate");
        self.turn.gate(&mut player, tick)
    }

    /// Whether the map's volumes can be skipped: marked clear on [param tick], within the slack of [param start].
    #[func]
    fn volumes_skip(&self, player: Obj, tick: i64, start: Vector3) -> bool {
        crate::calls::hit("GSSimOwnTick.volumes_skip");
        self.turn.skips(&player, tick, start) == Some(true)
    }

    /// The hit zones fitted to [param crouch] (0 standing, 1 crouched).
    #[func]
    fn fit_zones(&self, mut player: Obj, crouch: f64) {
        crate::calls::hit("GSSimOwnTick.fit_zones");
        self.turn.fit_crouch(&mut player, crouch);
    }

    /// The hit zones and the map's volumes after the motor.
    #[func]
    fn head(&self, mut player: Obj, tick: i64, delta: f64) {
        crate::calls::hit("GSSimOwnTick.head");
        self.headed(&mut player, tick, delta);
    }

    /// `pre`'s saves for a hooked player's row in the roster fill; [param row] at [param at] gets the 6 floats the state's
    /// columns do not hold.
    #[func]
    fn pre_row(&self, mut player: Obj, tick: i64, movement: Obj, row: Variant, at: i64) {
        crate::calls::hit("GSSimOwnTick.pre_row");
        self.row_head(&mut player, tick, &movement, row, at);
    }

    /// The native pass's answer for a hooked player ([param out] at [param at]: kind, delta, wish x, wish z): the wish and
    /// the body tier's bookkeeping. Returns the motor's delta.
    #[func]
    fn pre_answer(&self, mut player: Obj, tick: i64, out: PackedFloat64Array, at: i64) -> f64 {
        crate::calls::hit("GSSimOwnTick.pre_answer");
        let row = out.as_slice().get(at as usize..at as usize + 4);
        row.and_then(|row| self.turn.answered(&mut player, tick, row))
            .unwrap_or(0.0)
    }

    /// The idle or cooling weapon tick over posture row [param row].
    #[func]
    fn idle_row(&self, mut player: Obj, row: Variant, still: Variant) -> Variant {
        crate::calls::hit("GSSimOwnTick.idle_row");
        self.idle_turn(&mut player, &row, &still)
            .unwrap_or_default()
    }

    /// The weapon tick of a player the row lane does not take.
    #[func]
    fn weapon(&self, mut player: Obj, tick: i64) -> Variant {
        crate::calls::hit("GSSimOwnTick.weapon");
        self.weapon_turn(&mut player, tick).unwrap_or_default()
    }

    /// The whole weapon turn a roster turn handed back.
    #[func]
    pub(crate) fn owed(&self, mut player: Obj, tick: i64) -> Variant {
        crate::calls::hit("GSSimOwnTick.owed");
        let k = &self.turn.k;
        for lane in [&k._idle_now, &k._cool_now, &k.empty_lane] {
            put(&mut player, lane, false);
        }
        self.settled(&mut player, tick);
        self.weapon_turn(&mut player, tick).unwrap_or_default()
    }

    /// Sideways speed across the aim (positive right) that bends the wall-shot barrel; 0 while wall-running.
    #[func]
    fn strafe_of(&self, state: Obj) -> f64 {
        crate::calls::hit("GSSimOwnTick.strafe_of");
        self.turn.strafe(&state).unwrap_or(0.0)
    }
}

impl GSSimOwnTick {
    /// `head` for [param p]; a player whose script overrides the zones' fit has its own called.
    pub(crate) fn headed(&self, p: &mut Obj, tick: i64, delta: f64) {
        let k = &self.turn.k;
        if self.turn.fast(p, tick) == Some(true) {
            return;
        }
        let since = self.fine().then(clock);
        put(p, &k._post_moved, false);
        if self.stock(p) {
            self.turn.fit_stance(p);
        } else {
            fit_present(p);
        }
        if let Some(since) = since {
            self.charge(&k.p_hitbox, since);
        }
        let since = clock();
        if says_again(p, &["_visit_map_volumes", "_volumes_skip"]) {
            p.call(
                &k._visit_map_volumes,
                &[tick.to_variant(), delta.to_variant()],
            );
        } else {
            self.visit_volumes_of(p, tick, delta);
        }
        self.charge(&k.p_mechanics, since);
    }

    fn row_head(
        &self,
        p: &mut Obj,
        tick: i64,
        movement: &Obj,
        row: Variant,
        at: i64,
    ) -> Option<()> {
        let k = &self.turn.k;
        let since = self.fine().then(clock);
        let mut controller: Obj = field(p, &k.controller)?;
        let state: Obj = field(&controller, &k.state)?;
        p.set(&k._tick_start, &state.get(&k.position));
        p.set(&k._yaw_before_tick, &state.get(&k.yaw));
        put(
            p,
            &k._position_two_back,
            crate::fps_state::previous_position(&controller)?,
        );
        put(&mut field::<Obj>(p, &k.ladder)?, &k.now, tick);
        // The wish is the unsanitised move's.
        let stick: Vector2 = field(movement, &self.stick)?;
        put(p, &k._hull_tick, tick);
        let hulls: Callable = field(p, &k.solid_hulls_fn)?;
        self.command(
            &mut controller,
            movement,
            &hulls,
            field(p, &k.player_id)?,
            tick,
        );
        let held: i64 = field(&field::<Obj>(&controller, &k.current_command)?, &k.buttons)?;
        let values = [
            field::<i64>(p, &k.body_last_tick)? as f64,
            field::<i64>(p, &k.body_every)? as f64,
            held as f64,
            f64::from(u8::from(asks(&controller, &k.has_external_velocity))),
            f64::from(stick.x),
            f64::from(stick.y),
        ];
        // Through the Variant: a typed packed array would be a copy.
        for (i, value) in values.iter().enumerate() {
            row.call("set", &[(at + i as i64).to_variant(), value.to_variant()]);
        }
        if let Some(since) = since {
            self.charge(&k.p_pre, since);
        }
        Some(())
    }

    pub(crate) fn idle_turn(&self, p: &mut Obj, row: &Variant, still: &Variant) -> Option<Variant> {
        let k = &self.turn.k;
        let since = clock();
        let mut weapons: Obj = field(p, &k.weapons)?;
        let cools = field(p, &k._cool_now) == Some(true);
        let (command, tick) = (p.get(&k._command), p.get(&k._posture_tick));
        let out = if stock_rig(&weapons, if cools { 8 } else { 4 }) {
            let turn = crate::gs_weapon::rig_turn::GSSimRigTurn {};
            let command = command.try_to::<Obj>().ok()?;
            let tick = tick.to::<i64>();
            let row = row.to::<PackedFloat64Array>();
            if cools {
                turn.cooling_tick(weapons.clone(), command, tick, row)
                    .to_variant()
            } else {
                turn.idle_tick(
                    weapons.clone(),
                    command,
                    tick,
                    row,
                    still.booleanize(),
                    false,
                )
                .to_variant()
            }
        } else if cools {
            weapons.call(&k.simulate_cooling_row, &[command, tick, row.clone()])
        } else {
            let args = [command, tick, row.clone(), still.clone()];
            weapons.call(&k.simulate_idle_row, &args)
        };
        self.turn.hands(p, &mut weapons);
        let split = if cools {
            &k.pwx_cool_row
        } else {
            &k.pwx_idle_row
        };
        self.weapon_time(split, since, true);
        Some(out)
    }

    pub(crate) fn weapon_turn(&self, p: &mut Obj, tick: i64) -> Option<Variant> {
        let k = &self.turn.k;
        let mut since = clock();
        let mut weapons: Obj = field(p, &k.weapons)?;
        let (command, now) = (p.get(&k._command), tick.to_variant());
        // Nothing pressed and nothing under way: the rig builds its own posture, so no context is filled.
        if field(p, &k._idle_now) == Some(true) {
            let out = if field(p, &k.idle_tick) == Some(true) {
                if stock_rig(&weapons, 6) {
                    crate::gs_weapon::rig_turn::GSSimRigTurn {}
                        .idle_tick(
                            weapons.clone(),
                            command.to(),
                            tick,
                            PackedFloat64Array::new(),
                            false,
                            false,
                        )
                        .to_variant()
                } else {
                    weapons.call(&k.simulate_idle, &[command, now])
                }
            } else {
                rig_tick(&mut weapons, &command, tick, None, k)
            };
            self.turn.hands(p, &mut weapons);
            self.weapon_time(&k.pwx_idle_ctx, since, true);
            return Some(out);
        }
        // Nothing in hand: whatever is pressed, no tick reads a context.
        if field(p, &k.empty_lane) == Some(true) {
            let out = if stock_rig(&weapons, 16) {
                if weapons.get("empty_hands").booleanize() {
                    crate::gs_weapon::rig_turn::GSSimRigTurn {}
                        .empty(weapons.clone(), command.to(), tick)
                        .to_variant()
                } else {
                    Variant::nil()
                }
            } else {
                weapons.call(&k.simulate_empty, &[command.clone(), now.clone()])
            };
            if !out.is_nil() {
                put(p, &k._late_behind_now, 0_i64);
                self.weapon_time(&k.pwx_empty, since, false);
                return Some(out);
            }
        }
        let context = self.turn.context(p, tick)?;
        if self.fine() {
            self.charge(&k.p_wctx, since);
            since = clock();
        }
        let out = rig_tick(&mut weapons, &command, tick, Some(context), k);
        // A late shot is timed from its own command's tick, as the shooter's client timed it.
        let behind: i64 = field(p, &k._late_behind_now).unwrap_or(0);
        if behind > 0 {
            let used = out.try_to::<Obj>().ok().and_then(|o| field(&o, &k.used));
            if used == Some(true)
                && let Some(mut arsenal) = field::<Obj>(p, &k.arsenal)
                && arsenal.has_method(&k.rebase_next_use)
            {
                arsenal.call(&k.rebase_next_use, &[(-behind).to_variant()]);
            }
            put(p, &k._late_behind_now, 0_i64);
        }
        self.weapon_time(&k.pwx_full, since, true);
        Some(out)
    }

    fn weapon_time(&self, split: &StringName, since: i64, phases: bool) {
        let k = &self.turn.k;
        self.charge(&k.p_weapons, since);
        if self
            .turn
            .census
            .as_ref()
            .is_some_and(|c| field(c, &k.on) == Some(true))
        {
            self.charge(split, since);
        }
        if phases
            && self.fine()
            && let Some(mut probe) = self.probe.clone()
        {
            probe.call(&k.charge_weapon_phases, &[]);
        }
    }
}

impl Turn {
    /// `head_gate`; measures the body's reach and crouch ratio again when the tunables changed.
    pub(crate) fn gate(&self, p: &mut Obj, tick: i64) -> f64 {
        self.measured(p, tick).unwrap_or(-1.0)
    }

    fn measured(&self, p: &mut Obj, tick: i64) -> Option<f64> {
        let k = &self.k;
        let controller: Obj = field(p, &k.controller)?;
        let own: Obj = field(&controller, &k.tunables)?;
        let run: Obj = field(&field::<Obj>(&controller, &k.motor)?, &k.tunables)?;
        let rev = field::<i64>(&run, &k.revision)? * 65536 + field::<i64>(&own, &k.revision)?;
        if rev < 0 {
            return None;
        }
        if field::<i64>(p, &k._head_rev)? != rev {
            let reaches = self.reaches(p, &run)?;
            let ratio = self.ratio(&own)?;
            put(p, &k._head_rev, rev);
            put(p, &k._head_reach, reaches);
            put(p, &k._head_ratio, ratio);
        }
        let clear =
            field::<bool>(p, &k._head_reach)? && field::<i64>(p, &k._volumes_clear_tick)? == tick;
        Some(if clear { 1.0 } else { 0.0 })
    }

    /// Whether the body of motor tunables [param run], the ladder's reach and the swim's waist stay inside the prefilter.
    fn reaches(&self, p: &Obj, run: &Obj) -> Option<bool> {
        let k = &self.k;
        let ladder: f64 = field(&field::<Obj>(p, &k.ladder)?, &k.reach)?;
        let waist: f64 = field(&field::<Obj>(p, &k.swim)?, &k.waist)?;
        let side = field::<f64>(run, &k.radius)? + ladder + SLACK;
        let up = field::<f64>(run, &k.stand_height)?.max(waist) + SLACK;
        Some(side <= SIDE && up <= DOWN && SLACK <= OVER)
    }

    /// `FcPlayerTunables.crouch_zone_ratio` of [param own]'s heights.
    fn ratio(&self, own: &Obj) -> Option<f64> {
        let k = &self.k;
        let given = self.sizes.clone();
        let sizes = &given.or_else(crate::fc_tick::asks::tunables)?;
        let lift: f64 = field(sizes, &k.avatar_crouch_zone_lift_units)?;
        let unit: f64 = field(sizes, &k.avatar_unit_metres)?;
        let stand: f64 = field(own, &k.stand_height)?;
        let crouch: f64 = field(own, &k.crouch_height)?;
        Some(((crouch + lift.max(0.0) * unit) / stand.max(0.01)).clamp(0.0, 1.0))
    }

    pub(super) fn skips(&self, p: &Obj, tick: i64, start: Vector3) -> Option<bool> {
        let k = &self.k;
        if field::<i64>(p, &k._volumes_clear_tick)? != tick {
            return Some(false);
        }
        let controller: Obj = field(p, &k.controller)?;
        let run: Obj = field(&field::<Obj>(&controller, &k.motor)?, &k.tunables)?;
        let at: Vector3 = field(&field::<Obj>(&controller, &k.state)?, &k.position)?;
        Some(near(start, at) && self.reaches(p, &run)?)
    }

    /// The head from gs-sim's row: a player marked clear whose feet stayed within the slack and still stand where the
    /// motor left them fits its zones, skips the volumes and keeps only the fall-out check. False runs the whole head.
    fn fast(&self, p: &mut Obj, tick: i64) -> Option<bool> {
        let k = &self.k;
        if field::<i64>(p, &k._head_tick)? != tick {
            return Some(false);
        }
        put(p, &k._head_tick, -1_i64);
        let rows: PackedFloat64Array = field(p, &k._head_out)?;
        let from = usize::try_from(field::<i64>(p, &k._head_row)?).ok()? * HEAD_OUT;
        let row = rows.as_slice().get(from..from + HEAD_OUT)?;
        let controller: Obj = field(p, &k.controller)?;
        let state: Obj = field(&controller, &k.state)?;
        let feet: Vector3 = crate::fps_state::field(&state, "position")?;
        let start: Vector3 = field(p, &k._tick_start)?;
        let part = crate::fps_state::field::<f64>(&state, "crouch_fraction")?.clamp(0.0, 1.0);
        if field::<i64>(p, &k._volumes_clear_tick)? != tick {
            return Some(false);
        }
        let (skip, scale) = if row[0] == 1.0 {
            if Vector3::new(row[3] as f32, row[4] as f32, row[5] as f32) != feet {
                return Some(false);
            }
            (row[1] == 1.0, row[2])
        } else {
            // No slot ran for the row (a far bot's body sat this tick out).
            if !self.skips(p, tick, start)? {
                return Some(false);
            }
            add(p, &k.head_script, 1);
            (true, lerp(1.0, field(p, &k._head_ratio)?, part))
        };
        if field(p, &k.head_verify) == Some(true) {
            add(p, &k.head_checked, 1);
            let whole = lerp(1.0, self.ratio(&field(&controller, &k.tunables)?)?, part);
            if skip != self.skips(p, tick, start)? || scale != whole {
                add(p, &k.head_misses, 1);
            }
            return Some(false);
        }
        if !skip || !near(start, feet) {
            return Some(false);
        }
        put(p, &k._post_moved, false);
        self.fit(p, scale);
        self.passed(p, feet);
        add(p, &k.head_fast, 1);
        Some(true)
    }

    /// What a player who skips the map's volumes still does: the node on its feet, and back to a spawn out of the map.
    fn passed(&self, p: &mut Obj, feet: Vector3) -> Option<()> {
        let map: Obj = field(p, &self.k._map)?;
        if field::<Obj>(&map, &self.k.mechanics).is_some() {
            add(p, &self.k.mechanics_skips, 1);
        }
        self.placed(p, &map, feet);
        self.fell_out(p, &map, feet)
    }

    /// The node on the feet the map's mechanics left at `feet`.
    pub(super) fn placed(&self, p: &mut Obj, map: &Obj, feet: Vector3) -> Option<()> {
        let k = &self.k;
        let mechanics = field::<Obj>(map, &k.mechanics)?;
        let inside = |mode: &StringName| {
            let volumes = field::<Obj>(p, mode).and_then(|m| field::<AnyArray>(&m, &k.volumes));
            volumes.is_some_and(|v| !v.is_empty())
        };
        // `FcMapMechanics.acts`, unless a map's own script says otherwise.
        let acts = || {
            if says_again(&mechanics, &["acts"]) {
                return asks(&mechanics, &k.acts);
            }
            let some = |list: &StringName| {
                field::<AnyArray>(&mechanics, list).is_some_and(|l| !l.is_empty())
            };
            some(&k.pushes) || some(&k.gravity) || some(&k.conveyors)
        };
        if inside(&k.ladder) || inside(&k.swim) || acts() {
            put(p, &k._post_moved, true);
        }
        // Unmoved (most ticks) the node is left alone: a write sends every child's transform round again.
        if field(p, &k.lean_tick) != Some(true)
            || field::<Vector3>(p, &k.global_position) != Some(feet)
        {
            put(p, &k.global_position, feet);
        }
        Some(())
    }

    /// `FcMap.is_imported`.
    pub(super) fn imported(&self, map: &Obj) -> bool {
        field::<GString>(map, &self.k.manifest_path).is_some_and(|path| !path.is_empty())
    }

    /// Back to the first spawn of an imported map once `feet` are far enough under it.
    pub(super) fn fell_out(&self, p: &mut Obj, map: &Obj, feet: Vector3) -> Option<()> {
        let k = &self.k;
        if !self.imported(map) {
            return None;
        }
        let bounds: Aabb = field(map, &k.bounds)?;
        let depth: f64 = field(p, &k._fall_out_depth)?;
        if f64::from(feet.y) < f64::from(bounds.position.y) - depth {
            let spawn: Transform3D = field::<AnyArray>(map, &k.spawns)?.get(0)?.try_to().ok()?;
            let yaw = f64::from(spawn.basis.get_euler().y).to_degrees();
            p.call(
                &k._volumes_send,
                &[spawn.origin.to_variant(), yaw.to_variant()],
            );
        }
        Some(())
    }

    fn crouch_of(&self, p: &Obj) -> Option<f64> {
        let k = &self.k;
        let controller: Obj = field(p, &k.controller)?;
        field(&field::<Obj>(&controller, &k.state)?, &k.crouch_fraction)
    }

    pub(crate) fn fit_stance(&self, p: &mut Obj) -> Option<()> {
        self.fit_crouch(p, self.crouch_of(p)?)
    }

    pub(crate) fn fit_crouch(&self, p: &mut Obj, crouch: f64) -> Option<()> {
        let k = &self.k;
        field::<Obj>(p, &k.hitboxes)?;
        let own: Obj = field(&field::<Obj>(p, &k.controller)?, &k.tunables)?;
        self.fit(p, lerp(1.0, self.ratio(&own)?, crouch.clamp(0.0, 1.0)))
    }

    /// The zones at height scale [param scale]: heights scale, widths do not, and the feet stay on the ground.
    pub(crate) fn fit(&self, p: &mut Obj, scale: f64) -> Option<()> {
        let k = &self.k;
        let mut zones: Obj = field(p, &k.hitboxes)?;
        if field::<f64>(p, &k._fit_k) == Some(scale) {
            return None;
        }
        put(p, &k._fit_k, scale);
        let boxes = zones.call(&k.hitboxes, &[]).try_to::<AnyArray>().ok()?;
        for mut zone in boxes.iter_shared().filter_map(|b| b.try_to::<Obj>().ok()) {
            let mut at: Vector3 = field(&zone, &k.position)?;
            if !zone.has_meta(&k.stand_y) {
                zone.set_meta(&k.stand_y, &f64::from(at.y).to_variant());
                let height = zone.get(&k.height);
                zone.set_meta(&k.stand_h, &height);
            }
            let y: f64 = zone.get_meta(&k.stand_y).try_to().ok()?;
            let h: f64 = zone.get_meta(&k.stand_h).try_to().ok()?;
            at.y = (y * scale) as f32;
            put(&mut zone, &k.position, at);
            if field::<i64>(&zone, &k.shape) == Some(CAPSULE) {
                let round = field::<f64>(&zone, &k.radius)? * 2.0 + 0.02;
                put(&mut zone, &k.height, (h * scale).max(round));
            }
        }
        Some(())
    }

    fn answered(&self, p: &mut Obj, tick: i64, row: &[f64]) -> Option<f64> {
        let k = &self.k;
        let wish = Vector3::new(row[2] as f32, 0.0, row[3] as f32);
        put(&mut field::<Obj>(p, &k.ladder)?, &k.wish, wish);
        if row[0] as i64 != COASTS {
            put(p, &k.body_last_tick, tick);
            put(p, &k.body_d, row[1]);
            return Some(row[1]);
        }
        let controller: Obj = field(p, &k.controller)?;
        let command: Obj = field(&controller, &k.current_command)?;
        let mut state: Obj = field(&controller, &k.state)?;
        state.set(&k.yaw, &command.get(&k.yaw));
        state.set(&k.pitch, &command.get(&k.pitch));
        add(&mut state, &k.tick, 1);
        add(p, &k.body_skipped, 1);
        put(p, &k.body_d, 0.0);
        Some(0.0)
    }

    /// The rig's idle tick has no controller to ask for the sprint: the hands are told here.
    fn hands(&self, p: &Obj, weapons: &mut Obj) -> Option<()> {
        let k = &self.k;
        let mut hands: Obj = if stock_rig(weapons, 32) {
            weapons.get("_view").try_to().ok()?
        } else {
            weapons.call(&k.view_model, &[]).try_to().ok()?
        };
        let state: Obj = field(&field::<Obj>(p, &k.controller)?, &k.state)?;
        let on = state.get(&k.sprinting);
        if hands.get("_sprinting") != on {
            crate::gs_weapon::aw_view::sprint(&mut hands, &on);
        }
        Some(())
    }

    fn strafe(&self, state: &Obj) -> Option<f64> {
        let columns: PackedFloat64Array = field(state, &self.k._f)?;
        Some(strafe(
            crate::fps_state::field(state, "velocity")?,
            columns.as_slice(),
        ))
    }

    /// The player's kept weapon context, every field written: from the simulated state, never a rendered one, so the
    /// spread is the same on both ends.
    fn context(&self, p: &Obj, tick: i64) -> Option<Obj> {
        let k = &self.k;
        let mut ctx: Obj = field(p, &k._full_ctx)?;
        let controller: Obj = field(p, &k.controller)?;
        let state: Obj = field(&controller, &k.state)?;
        let own: Obj = field(&controller, &k.tunables)?;
        let command: Obj = field(p, &k._command)?;
        let columns: PackedFloat64Array = field(&state, &k._f)?;
        let f = columns.as_slice();
        put(&mut ctx, &k.index, 0_i64);
        put(&mut ctx, &k.charge, 1.0);
        put(&mut ctx, &k.held_ticks, 0_i64);
        for off in [&k.aiming, &k.replayed, &k.sprint_blocks_aim] {
            put(&mut ctx, off, false);
        }
        ctx.set(&k.entity, &p.get(&k.player_id));
        put(&mut ctx, &k.tick, tick);
        ctx.set(&k.origin, &p.get(&k._muzzle));
        let aim = aim(field(&command, &k.yaw)?, field(&command, &k.pitch)?);
        put(&mut ctx, &k.direction, aim);
        let flat = Vector2::new(f[COL_VX] as f32, f[COL_VZ] as f32);
        put(&mut ctx, &k.speed, f64::from(flat.length()));
        put(&mut ctx, &k.airborne, f[COL_MODE] as i64 != 0);
        put(&mut ctx, &k.crouched, f[COL_CROUCH] > 0.001);
        put(&mut ctx, &k.sliding, f[COL_SLIDE] >= 0.0);
        put(&mut ctx, &k.wall_running, f[COL_WALL_RUN] >= 0.0);
        let across = strafe(crate::fps_state::field(&state, "velocity")?, f);
        field::<VarDictionary>(&ctx, &k.extra)?.set(&k.strafe.clone(), across);
        ctx.set(&k.sprinting, &state.get(&k.sprinting));
        let hurt: i64 = field(&field::<Obj>(p, &k.health)?, &k.last_damage_tick)?;
        put(&mut ctx, &k.hurt_tick, hurt.max(-1));
        put(
            &mut ctx,
            &k.sprint_blocks_fire,
            !field::<bool>(&own, &k.sprint_can_shoot)?,
        );
        ctx.set(
            &k.sprint_shot_follows_barrel,
            &own.get(&k.sprint_shot_follows_barrel),
        );
        ctx.set(
            &k.authority,
            &field::<Obj>(p, &k.arsenal)?.get(&k.authority),
        );
        Some(ctx)
    }
}

/// The hook of [method fit_present] a player's script may still say.
static FITS: Stock = Stock::new("fc_player.gd", &["fit_hitboxes_to_crouch"]);

thread_local! {
    /// For a fit asked outside a [`GSSimOwnTick`]: the sizes come from the game's own script.
    static LOOSE: Turn = Turn::default();
}

/// The zones of `p` fitted to `crouch`: by its script's `fit_hitboxes_to_crouch` when it overrides it.
pub(crate) fn fit_to(p: &mut Obj, crouch: f64) {
    if FITS.own(p) == 0 {
        LOOSE.with(|turn| turn.fit_crouch(p, crouch));
        return;
    }
    p.call("fit_hitboxes_to_crouch", &[crouch.to_variant()]);
}

/// The zones of `p` fitted to its present stance: by its script's `fit_hitboxes_to_crouch` when it overrides it.
pub(crate) fn fit_present(p: &mut Obj) {
    if FITS.own(p) == 0 {
        LOOSE.with(|turn| turn.fit_stance(p));
        return;
    }
    let crouch = LOOSE.with(|turn| turn.crouch_of(p));
    if let Some(crouch) = crouch {
        p.call("fit_hitboxes_to_crouch", &[crouch.to_variant()]);
    }
}

fn near(start: Vector3, at: Vector3) -> bool {
    f64::from(start.distance_squared_to(at)) <= SLACK * SLACK
}

fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from + (to - from) * t
}

/// `GSWeaponCommand.aim_direction`, normalized again as the context keeps it.
fn aim(yaw: f64, pitch: f64) -> Vector3 {
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    let flat = pitch.cos();
    let way = Vector3::new(
        (-yaw.sin() * flat) as f32,
        pitch.sin() as f32,
        (-yaw.cos() * flat) as f32,
    );
    way.normalized().normalized()
}

/// The velocity along the right of the aim's yaw; 0 while wall-running, as the drawn view does.
fn strafe(velocity: Vector3, columns: &[f64]) -> f64 {
    if columns[COL_WALL_RUN] >= 0.0 {
        return 0.0;
    }
    let yaw = columns[COL_YAW].to_radians() as f32;
    f64::from(velocity.dot(Vector3::new(yaw.cos(), 0.0, -yaw.sin())))
}
