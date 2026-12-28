//! `GSSimWeaponSpread`: gs-weapon's `GSWeaponHitscan._tick` and `_spread_with` (with `GSWeaponSpreadRules` and
//! `GSWeaponBallistics.spread_for`), bit for bit the script's, reading and writing the behaviour's `state`
//! dictionary in place. The caller keeps one per weapon behaviour: the weapon's numbers are set once
//! ([method set_tuning]) and again only when they change, so a tick marshals the posture row and nothing else.

use godot::prelude::*;

use crate::any_dict;
use gs_sim_math::Vec3;
use gs_sim_weapon::shot::{Recoil, RecoilState, Shot, offset_direction, recoil, scatter};
use gs_sim_weapon::{
    Frame, Posture, Rules, State, Tuning, WROTE_BLOOM, WROTE_FACTOR, WROTE_MOTION, WROTE_NOW,
    WROTE_SINCE, rest, rests, spread_with, tick,
};

/// The behaviour's state keys (`GSWeaponHitscan._SINCE` and the rest), as dictionary keys.
pub(crate) struct Keys {
    pub(crate) since: Variant,
    pub(crate) bloom: Variant,
    motion: Variant,
    factor: Variant,
    pub(crate) now: Variant,
    recoil_n: Variant,
    recoil_tick: Variant,
    recoil_ax: Variant,
    recoil_ay: Variant,
}

impl Keys {
    fn new() -> Self {
        let k = |s: &str| StringName::from(s).to_variant();
        Self {
            since: k("since_use"),
            bloom: k("bloom"),
            motion: k("motion"),
            factor: k("spread_factor"),
            now: k("spread_now"),
            recoil_n: k("recoil_n"),
            recoil_tick: k("recoil_tick"),
            recoil_ax: k("recoil_ax"),
            recoil_ay: k("recoil_ay"),
        }
    }
}

/// One hitscan weapon's spread tick. Until [method set_tuning] succeeds every call answers -1 and writes nothing.
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimWeaponSpread {
    pub(crate) tuning: Option<Tuning>,
    pub(crate) frame: Frame,
    pub(crate) keys: Keys,
    /// [method scatter]'s pellets, kept so a shot allocates no buffer.
    pub(crate) pellets: Vec<Vec3>,
}

#[godot_api]
impl IRefCounted for GSSimWeaponSpread {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            tuning: None,
            frame: Frame::default(),
            keys: Keys::new(),
            pellets: Vec::new(),
        }
    }
}

fn float_of(v: &Variant) -> Option<f64> {
    match v.get_type() {
        VariantType::FLOAT => Some(v.to::<f64>()),
        VariantType::INT => Some(v.to::<i64>() as f64),
        _ => None,
    }
}

pub(crate) fn vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn int_of(v: &Variant) -> Option<i64> {
    match v.get_type() {
        VariantType::INT => Some(v.to::<i64>()),
        VariantType::FLOAT => Some(v.to::<f64>() as i64),
        _ => None,
    }
}

impl GSSimWeaponSpread {
    pub(crate) fn read(&self, state: &VarDictionary) -> State {
        let k = &self.keys;
        State {
            since: int_of(&state.get_or_nil(&k.since)),
            bloom: float_of(&state.get_or_nil(&k.bloom)),
            motion: float_of(&state.get_or_nil(&k.motion)),
            factor: float_of(&state.get_or_nil(&k.factor)),
            now: float_of(&state.get_or_nil(&k.now)),
        }
    }

    /// The numbers and state a table needs to tick this weapon itself; `None` with no tuning.
    pub(crate) fn lendable(&self, state: &VarDictionary) -> Option<(Tuning, Frame, State)> {
        Some((self.tuning?, self.frame, self.read(state)))
    }

    /// Every key of `s` into `state`, one it lacks erased: a lent state coming back.
    pub(crate) fn write_all(&self, s: &State, state: &mut VarDictionary) {
        let k = &self.keys;
        match s.since {
            Some(v) => state.set(&k.since, v),
            None => {
                state.remove(&k.since);
            }
        }
        let floats = [
            (&k.bloom, s.bloom),
            (&k.motion, s.motion),
            (&k.factor, s.factor),
            (&k.now, s.now),
        ];
        for (key, value) in floats {
            match value {
                Some(v) => state.set(key, v),
                None => {
                    state.remove(key);
                }
            }
        }
    }

    pub(crate) fn posture(row: &PackedFloat64Array) -> Option<Posture> {
        Posture::from_row(row.as_slice())
    }

    pub(crate) fn read_recoil(&self, state: &VarDictionary) -> RecoilState {
        let k = &self.keys;
        RecoilState {
            n: int_of(&state.get_or_nil(&k.recoil_n)),
            tick: int_of(&state.get_or_nil(&k.recoil_tick)),
            ax: float_of(&state.get_or_nil(&k.recoil_ax)),
            ay: float_of(&state.get_or_nil(&k.recoil_ay)),
        }
    }

    /// All four recoil keys into `state`, as a use leaves them.
    pub(crate) fn write_recoil(&self, s: &RecoilState, state: &mut VarDictionary) {
        let k = &self.keys;
        state.set(&k.recoil_n, s.n.unwrap_or(0));
        state.set(&k.recoil_tick, s.tick.unwrap_or(0));
        state.set(&k.recoil_ax, s.ax.unwrap_or(0.0));
        state.set(&k.recoil_ay, s.ay.unwrap_or(0.0));
    }

    /// [method tick]'s body: tick [param s] (read from [param state]) and write back the keys it changed.
    pub(crate) fn run(
        &self,
        t: &Tuning,
        p: Option<&Posture>,
        s: &mut State,
        state: &mut VarDictionary,
    ) -> f64 {
        let out = tick(t, p, &self.frame, s);
        let k = &self.keys;
        if out.wrote & WROTE_SINCE != 0 {
            state.set(&k.since, s.since.unwrap_or(0));
        }
        if out.wrote & WROTE_BLOOM != 0 {
            state.set(&k.bloom, s.bloom.unwrap_or(0.0));
        }
        if out.wrote & WROTE_MOTION != 0 {
            match s.motion {
                Some(m) => state.set(&k.motion, m),
                None => {
                    state.remove(&k.motion);
                }
            }
        }
        if out.wrote & WROTE_FACTOR != 0 {
            state.set(&k.factor, s.factor.unwrap_or(1.0));
        }
        if out.wrote & WROTE_NOW != 0 {
            state.set(&k.now, s.now.unwrap_or(0.0));
        }
        out.shown.unwrap_or(-1.0)
    }

    /// [method idle]'s body on a posture row slice (its first 9 floats are read).
    pub(crate) fn idle_on(&self, state: &mut VarDictionary, posture: &[f64], rest_ok: bool) -> f64 {
        let (Some(t), Some(p)) = (self.tuning.as_ref(), Posture::from_row(posture)) else {
            return -1.0;
        };
        let mut s = self.read(state);
        if rest_ok && rests(t, &self.frame, &s) {
            rest(&mut s);
            state.set(&self.keys.since, s.since.unwrap_or(0));
            return -2.0;
        }
        self.run(t, Some(&p), &mut s, state)
    }
}

#[godot_api]
impl GSSimWeaponSpread {
    /// The weapon's numbers: `[spread, spread_moving, spread_speed_ref, spread_airborne, spread_crouched, bloom,
    /// bloom_max, scaled_per_tick(bloom_recovery), _bloom_delay_of(b), _settle_ticks_of(b), hip, slide, sprint,
    /// flinch, bloom_crouch, aim]`, each accuracy term already the field when 0 or more, else the class preset.
    /// False (and the weapon cleared) for a short row.
    #[func]
    fn set_tuning(&mut self, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimWeaponSpread.set_tuning");
        self.tuning = Tuning::from_row(row.as_slice());
        self.tuning.is_some()
    }

    /// The arsenal's side: its `spread_rules` as `[enabled, scale, mult_hip, mult_aim, mult_stand, mult_walk,
    /// mult_run, mult_air, mult_sprint, mult_slide, mult_crouch, walk_speed, run_speed,
    /// recovery_per_tick(running_tick_rate()), max_spread]` (empty: no rules object), its `crosshair_cone`, and
    /// `running_tick_rate()`. False for a row that is neither empty nor whole (the rules are then dropped).
    #[func]
    fn set_frame(&mut self, rules: PackedFloat64Array, cone: bool, rate: i64) -> bool {
        crate::calls::hit("GSSimWeaponSpread.set_frame");
        let r = rules.as_slice();
        let parsed = Rules::from_row(r);
        self.frame = Frame {
            rules: parsed,
            cone,
            rate,
        };
        r.is_empty() || parsed.is_some()
    }

    /// `GSWeaponHitscan._native_ready`: the twin's rows brought up to date from the behaviour [param hitscan].
    #[func]
    fn ready(
        &mut self,
        hitscan: Gd<Object>,
        ballistics: Gd<Object>,
        rules: Option<Gd<Object>>,
        cone: bool,
    ) -> bool {
        crate::calls::hit("GSSimWeaponSpread.ready");
        self.ready_for(hitscan, ballistics, rules, cone)
    }

    /// `GSWeaponHitscan._tick`: rows up to date, one tick with the posture read from [param ctx] (null: none).
    #[func]
    fn advance(
        &mut self,
        hitscan: Gd<Object>,
        ballistics: Gd<Object>,
        rules: Option<Gd<Object>>,
        ctx: Option<Gd<Object>>,
    ) {
        crate::calls::hit("GSSimWeaponSpread.advance");
        self.advance_for(hitscan, ballistics, rules, ctx);
    }

    /// The 16 numbers [method ready] would send for [param hitscan] holding [param ballistics].
    #[func]
    fn tuning_row(
        &self,
        hitscan: Gd<Object>,
        ballistics: Option<Gd<Object>>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimWeaponSpread.tuning_row");
        match ballistics {
            Some(b) => self.row_for(hitscan, b),
            None => PackedFloat64Array::from(&[0.0; 16][..]),
        }
    }

    /// `_tick(ctx)` on [param state]: [param posture] is `[speed, airborne, crouched, aiming, sliding, sprinting,
    /// wall_running, tick, hurt_tick]`, or empty for a tick with no context. Returns the cone it computed (the
    /// behaviour's `_shown`), or -1 when it computed none (no context, no tuning).
    #[func]
    fn tick(&self, state: AnyDictionary, posture: PackedFloat64Array) -> f64 {
        crate::calls::hit("GSSimWeaponSpread.tick");
        let Some(t) = self.tuning.as_ref() else {
            return -1.0;
        };
        let p = Self::posture(&posture);
        any_dict::edit(state, |state| {
            let mut s = self.read(state);
            self.run(t, p.as_ref(), &mut s, state)
        })
    }

    /// An idle player's tick in one call: [method GSWeaponHitscan.rest_tick] when [param rest_ok] (the carrier is
    /// settled and the arsenal skips rest ticks) and the state has nothing to recover, else the [method tick] the arsenal
    /// would run with [param posture] (the `idle_posture` context as a row). Returns -2 for a rest tick (only the ticks
    /// since the last use moved; the cone was not computed), the cone for a tick, -1 with no tuning or a short row.
    #[func]
    fn idle(&self, state: AnyDictionary, posture: PackedFloat64Array, rest_ok: bool) -> f64 {
        crate::calls::hit("GSSimWeaponSpread.idle");
        any_dict::edit(state, |state| {
            self.idle_on(state, posture.as_slice(), rest_ok)
        })
    }

    /// `_spread_with(b, ctx, _rules())`: the cone for [param posture] over [param state], changing nothing; -1 with
    /// no tuning or a short posture row.
    #[func]
    pub(crate) fn spread(&self, state: AnyDictionary, posture: PackedFloat64Array) -> f64 {
        crate::calls::hit("GSSimWeaponSpread.spread");
        let state = any_dict::read(state);
        match (self.tuning.as_ref(), Self::posture(&posture)) {
            (Some(t), Some(p)) => spread_with(t, &p, &self.frame, &self.read(&state)),
            _ => -1.0,
        }
    }

    /// `GSWeaponSpreadRules.target_factor(ctx)` under the frame's rules (1 with none or disabled).
    #[func]
    fn target_factor(&self, posture: PackedFloat64Array) -> f64 {
        crate::calls::hit("GSSimWeaponSpread.target_factor");
        match (self.frame.rules.as_ref(), Self::posture(&posture)) {
            (Some(r), Some(p)) => r.target_factor(&p),
            _ => 1.0,
        }
    }

    /// `GSWeaponBallistics.spread_for(speed, airborne, crouched)`; -1 with no tuning.
    #[func]
    fn spread_for(&self, speed: f64, airborne: bool, crouched: bool) -> f64 {
        crate::calls::hit("GSSimWeaponSpread.spread_for");
        self.tuning
            .as_ref()
            .map_or(-1.0, |t| t.spread_for(speed, airborne, crouched))
    }

    /// `GSWeaponRecoilRules.apply` then `offset_direction` for one use, on [param state]'s `recoil_*` keys (all four
    /// set). [param posture] is the use's posture row (as [method tick]'s; its tick is the use's), [param row]
    /// `[maxi(tick_rate, 1), reset, b.recoil_recovery * recovery, b.recoil_build * build, b.recoil_build_max * build,
    /// b.recoil_pitch * vertical, b.recoil_yaw * horizontal, share, follow, seed_for(b, id), scale, mult_aim,
    /// mult_crouch, mult_air, mult_move, weapon aim, weapon crouch, weapon move]` (the weapon terms of
    /// `recoil_posture`, each the field when 0 or more, else the class preset). Returns `[recoil.x, recoil.y, dir.x,
    /// dir.y, dir.z]`: the outcome's view kick and [param direction] turned by the bullet's offset. Empty (and
    /// nothing written) for a short row.
    #[func]
    fn recoil(
        &self,
        state: AnyDictionary,
        posture: PackedFloat64Array,
        row: PackedFloat64Array,
        direction: Vector3,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimWeaponSpread.recoil");
        let (Some(r), Some(p)) = (Recoil::from_row(row.as_slice()), Self::posture(&posture)) else {
            return PackedFloat64Array::new();
        };
        let kick = any_dict::edit(state, |state| {
            let mut s = self.read_recoil(state);
            let kick = recoil(&r, &p, &mut s);
            self.write_recoil(&s, state);
            kick
        });
        let d = offset_direction(vec3(direction), kick.offset.0, kick.offset.1);
        PackedFloat64Array::from(
            &[
                kick.view.0 as f64,
                kick.view.1 as f64,
                d.x as f64,
                d.y as f64,
                d.z as f64,
            ][..],
        )
    }

    /// `GSShot.scatter()` for a shot of [param pellet_count] pellets along [param direction]: its `pellets`, as the
    /// typed array the script keeps.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn scatter(
        &mut self,
        direction: Vector3,
        spread: f64,
        entity: i64,
        tick: i64,
        index: i64,
        pellet_count: i64,
        fixed: bool,
    ) -> Array<Vector3> {
        crate::calls::hit("GSSimWeaponSpread.scatter");
        let shot = Shot {
            direction: vec3(direction),
            spread,
            entity,
            tick,
            index,
            pellet_count,
            fixed,
        };
        scatter(&shot, &mut self.pellets);
        let mut out = Array::<Vector3>::new();
        for p in &self.pellets {
            out.push(Vector3::new(p.x, p.y, p.z));
        }
        out
    }
}
