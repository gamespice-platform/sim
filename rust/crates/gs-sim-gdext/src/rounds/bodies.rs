//! One player's body in a frame: seen or not, a figure or a prop, what it holds, and its beacon.

use super::{
    ARMED, CARRIERS, GSSimRoundFrame, Mem, Moved, OWN_BEACON, Obj, PROPS, RIDERS, RIGS, WATCHERS,
};
use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary, Basis, EulerOrder};
use godot::classes::{Engine, Node, Node3D};
use godot::obj::InstanceId;
use godot::prelude::*;

/// `GSFpsState.Mode.GROUND`.
const GROUND: i64 = 0;
/// `ARMED_WEAPON` and `ARMED_GUN` of a Murder Mystery player.
const WEAPON: i64 = 1;
const GUN: i64 = 2;
/// The longest step one pose animates, in seconds.
const LONGEST_STEP: f64 = 0.1;

/// Who looks at this frame, and from where.
pub(super) struct View {
    pub(super) own: Option<InstanceId>,
    pub(super) watched: Option<InstanceId>,
    pub(super) networked: bool,
    pub(super) first_person: bool,
    pub(super) delta: f64,
    pub(super) period: f64,
}

/// How a figure stands: its feet, the way it faces in degrees, how fast it walks, and what its legs and head do.
pub(super) struct Stance {
    pub(super) at: Vector3,
    pub(super) yaw: f64,
    pub(super) pitch: f64,
    pub(super) speed: f64,
    pub(super) motion: VarDictionary,
}

impl GSSimRoundFrame {
    /// A player's colour: their shirt's, or their side's.
    pub(super) fn colour(&self, body: &Obj, sides: &VarDictionary) -> Color {
        if !self.painted.is_empty()
            && let Some(own) = self
                .painted
                .get(&body.get(&self.n.player_id))
                .and_then(|own| own.try_to::<Color>().ok())
        {
            return own;
        }
        let count = self.palette.len() as i64;
        if let Some(hues) = &self.hues {
            let side = self.side_of(body, sides);
            if side < 1 || side > hues.teams.min(count) {
                let hue = (side as f64 * hues.step).rem_euclid(1.0);
                return Color::from_hsv(hue, hues.saturation, hues.value);
            }
            return self.palette[(side - 1) as usize];
        }
        if count == 0 {
            return self.plain;
        }
        if self.has(ARMED) {
            let shirt: i64 = field(body, &self.n.shirt).unwrap_or(0);
            return self.palette[shirt.rem_euclid(count) as usize];
        }
        let side = self.side_of(body, sides);
        if side < 1 {
            return self.plain;
        }
        self.palette[((side - 1) % count) as usize]
    }

    fn side_of(&self, body: &Obj, sides: &VarDictionary) -> i64 {
        sides
            .get(&body.get(&self.n.player_id))
            .and_then(|side| side.try_to_relaxed::<i64>().ok())
            .unwrap_or(0)
    }

    /// Draws one player and their beacon, and answers whether the body is seen.
    pub(super) fn draw(
        &mut self,
        body: &Obj,
        colour: Color,
        view: &View,
        moved: &mut Moved,
    ) -> bool {
        let id = Some(body.instance_id());
        let mine = id == view.own;
        let at = self.drawn_at(body, view.networked && !mine);
        let hidden = (mine && view.first_person) || id == view.watched;
        let shown = self.body(body, colour, hidden, at, view.delta, moved);
        let local = mine && (view.first_person || self.has(OWN_BEACON));
        self.beacon(body, at, local, view);
        shown
    }

    /// Draws one player's body at `at`, and answers whether it is seen.
    pub(super) fn body(
        &mut self,
        body: &Obj,
        colour: Color,
        hidden: bool,
        at: Vector3,
        delta: f64,
        moved: &mut Moved,
    ) -> bool {
        let alive = self.is_alive(body);
        let mut figure = self.figure_of(body);
        if self.has(PROPS) {
            if alive && let Some(disguise) = self.disguise_of(body) {
                if let Some(figure) = &mut figure {
                    figure.set_visible(false);
                }
                self.prop(body, &disguise, !hidden, at);
                return !hidden;
            }
            if let Some(mut model) = field::<Gd<Node3D>>(body, &self.n.prop_model) {
                model.set_visible(false);
            }
        }
        let shown = alive
            && !hidden
            && !(self.has(WATCHERS) && field(body, &self.n.watching).unwrap_or(false))
            && !(self.has(RIDERS) && field(body, &self.n.riding).unwrap_or(false));
        let Some(mut figure) = self.built(body, figure, shown, colour) else {
            return false;
        };
        figure.set_visible(shown);
        if !shown {
            return false;
        }
        if self.has(RIGS) {
            self.hold(body, &mut figure);
        }
        if self.has(CARRIERS) {
            self.carry(body, &mut figure);
        }
        if self.has(ARMED) {
            self.arm(body, &mut figure);
        }
        if let Some(state) = self.state_of(body) {
            let velocity: Vector3 =
                crate::fps_state::field(&state, "velocity").unwrap_or(Vector3::ZERO);
            let pitch: f64 = field(&state, &self.n.pitch).unwrap_or(0.0);
            let mode: i64 = crate::fps_state::field(&state, "mode").unwrap_or(GROUND);
            let crouch: f64 = crate::fps_state::field(&state, "crouch_fraction").unwrap_or(0.0);
            let mut motion: VarDictionary = field(body, &self.n._motion).unwrap_or_default();
            motion.set("on_floor", mode == GROUND);
            motion.set("vertical", velocity.y);
            motion.set("crouched", crouch > 0.5);
            motion.set("aim", pitch.to_radians());
            let stance = Stance {
                at,
                yaw: crate::fps_state::field(&state, "yaw").unwrap_or(0.0),
                pitch,
                speed: f64::from(Vector2::new(velocity.x, velocity.z).length()),
                motion,
            };
            self.pose(&mut figure, &stance, delta, moved);
        }
        true
    }

    pub(super) fn figure_of(&self, body: &Obj) -> Option<Gd<Node3D>> {
        field::<Gd<Node3D>>(body, &self.n.figure)
    }

    /// The disguise a player wears, if they wear one.
    pub(super) fn disguise_of(&self, body: &Obj) -> Option<Obj> {
        field::<Obj>(body, &self.n.disguise).filter(|disguise| {
            field::<StringName>(disguise, &self.n.prop_id).is_some_and(|id| !id.is_empty())
        })
    }

    /// The figure of a player, made or dressed again by the game's script when their look changed.
    fn built(
        &mut self,
        body: &Obj,
        figure: Option<Gd<Node3D>>,
        shown: bool,
        colour: Color,
    ) -> Option<Gd<Node3D>> {
        if figure.is_none() && !shown {
            return None;
        }
        let avatar = body.get(&self.n.avatar).object_id_unchecked();
        let known = self.seen.entry(body.instance_id()).or_default();
        let same = figure.as_ref().is_some_and(|figure| {
            known.figure == Some(figure.instance_id())
                && known.avatar == avatar
                && known.colour == Some(colour)
        });
        if same {
            return figure;
        }
        body.clone()
            .call(&self.n.build_figure, &[colour.to_variant()]);
        let figure = self.figure_of(body)?;
        self.seen.insert(
            body.instance_id(),
            Mem {
                figure: Some(figure.instance_id()),
                avatar,
                colour: Some(colour),
                ..Mem::default()
            },
        );
        Some(figure)
    }

    /// Stands a figure on its feet and queues its legs for the frame's one animation call.
    pub(super) fn pose(
        &self,
        figure: &mut Gd<Node3D>,
        stance: &Stance,
        delta: f64,
        moved: &mut Moved,
    ) {
        figure.set_global_position(stance.at);
        figure.set_rotation(Vector3::new(0.0, stance.yaw.to_radians() as f32, 0.0));
        let mut holder = figure.clone().upcast::<Object>();
        put(&mut holder, &self.n._posed, true);
        let Some(mut person) = field::<Obj>(&holder, &self.n.person) else {
            return;
        };
        put(&mut person, &self.n._motion, stance.motion.clone());
        for name in [
            &self.n.sprinting,
            &self.n.downed,
            &self.n.propped,
            &self.n.seated,
            &self.n.driving,
        ] {
            put(&mut person, name, false);
        }
        let aim = stance.pitch.to_radians();
        let aim = if aim.is_finite() { aim } else { 0.0 };
        put(
            &mut person,
            &self.n.aim_pitch,
            aim.clamp(-self.aim_limit, self.aim_limit),
        );
        put(&mut person, &self.n._view_pitch, aim);
        let now = Engine::singleton().get_process_frames() as i64;
        let before: i64 = field(&person, &self.n._posed_frame).unwrap_or(-1);
        put(&mut person, &self.n._posed_frame, now);
        let frames = if before < 0 { 0 } else { now - before };
        moved.persons.push(&person.to_variant());
        moved.speeds.push(stance.speed);
        moved
            .deltas
            .push((delta * frames as f64).clamp(0.0, LONGEST_STEP));
    }

    /// Animates every figure the frame posed.
    pub(super) fn animate(&self, batch: Option<Obj>, moved: Moved) {
        let Some(mut batch) = batch else {
            return;
        };
        if moved.speeds.is_empty() {
            return;
        }
        #[cfg(feature = "figure")]
        if let Ok(native) = batch
            .clone()
            .try_cast::<crate::figure_batch::GSSimFigureBatch>()
        {
            crate::figure_batch::GSSimFigureBatch::animate(
                native,
                moved.persons.upcast_any_array(),
                PackedFloat64Array::from(moved.speeds),
                PackedFloat64Array::from(moved.deltas),
                -1,
            );
            return;
        }
        batch.call(
            &self.n.animate_all,
            &[
                moved.persons.to_variant(),
                PackedFloat64Array::from(moved.speeds).to_variant(),
                PackedFloat64Array::from(moved.deltas).to_variant(),
            ],
        );
    }

    /// Puts what a player holds into the figure's hands, and plays the shots since the last frame.
    fn hold(&mut self, body: &Obj, figure: &mut Gd<Node3D>) {
        let mut body = body.clone();
        let rig = field::<Obj>(&body, &self.n.weapons).or_else(|| {
            body.clone()
                .try_cast::<Node>()
                .ok()?
                .get_node_or_null("Weapons")
                .map(Gd::upcast)
        });
        let armed = rig.and_then(|rig| Some((field::<Obj>(&rig, &self.n.arsenal)?, rig)));
        let (id, switching, fired, kind) = if let Some((arsenal, rig)) = armed {
            let id = self.current(&arsenal);
            let done: i64 = field(&arsenal, &self.n._switch_done_tick).unwrap_or(-1);
            let count: i64 = field(&rig, &self.n.fire_seq).unwrap_or(0);
            let count = count % self.wrap;
            let before: i64 = field(&body, &self.n._seen_fire_seq).unwrap_or(-1);
            let fired = if before >= 0 {
                (count - before).rem_euclid(self.wrap)
            } else {
                0
            };
            put(&mut body, &self.n._seen_fire_seq, count);
            (id, done >= 0, fired, rig.get(&self.n.fire_kind))
        } else if field(&body, &self.n.mirrored).unwrap_or(false) {
            (
                self.mirrored(&body),
                field(&body, &self.n.mirror_switching).unwrap_or(false),
                field(&body, &self.n.mirror_fired).unwrap_or(0),
                body.get(&self.n.mirror_fire_kind),
            )
        } else {
            (StringName::default(), false, 0, 0.to_variant())
        };
        put(&mut body, &self.n.mirror_fired, 0i64);
        let known = self.seen.entry(body.instance_id()).or_default();
        let now = Some((id, switching));
        if known.held != now {
            if let Some((id, switching)) = &now {
                figure.call(&self.n.hold, &[id.to_variant(), switching.to_variant()]);
            }
            known.held = now;
        }
        if fired > 0 {
            figure.call(&self.n.fired, &[fired.to_variant(), kind]);
        }
    }

    /// Whether a prop is held out in front: the gravity gun's where this process runs it, the wire's bit elsewhere.
    fn carry(&mut self, body: &Obj, figure: &mut Gd<Node3D>) {
        let carrying = match field::<Obj>(body, &self.n.grab) {
            Some(grab) => field::<Obj>(&grab, &self.n.carried).is_some(),
            None => field(body, &self.n.carrying).unwrap_or(false),
        };
        let known = self.seen.entry(body.instance_id()).or_default();
        if known.carrying != Some(carrying) {
            known.carrying = Some(carrying);
            figure.set(&self.n.carrying, &carrying.to_variant());
        }
    }

    /// The weapon an arsenal has in hand.
    fn current(&self, arsenal: &Obj) -> StringName {
        field::<AnyDictionary>(arsenal, &self.n._slots)
            .and_then(|slots| slots.get(&arsenal.get(&self.n._current)))
            .and_then(|slot| slot.try_to::<Obj>().ok())
            .and_then(|slot| field::<Obj>(&slot, &self.n.def))
            .and_then(|def| field(&def, &self.n.id))
            .unwrap_or_default()
    }

    /// The weapon the wire says a player holds: the first one dealt that lives in the mirrored slot.
    fn mirrored(&self, body: &Obj) -> StringName {
        let slot: i64 = field(body, &self.n.mirror_slot).unwrap_or(0);
        if slot <= 0 {
            return StringName::default();
        }
        field::<AnyArray>(body, &self.n.dealt)
            .and_then(|dealt| {
                dealt
                    .iter_shared()
                    .filter_map(|id| id.try_to_relaxed::<StringName>().ok())
                    .find(|id| self.slots.get(id) == Some(&slot))
            })
            .unwrap_or_default()
    }

    /// The weapon in hand, by the rig or by the wire.
    pub(super) fn held(&self, body: &Obj) -> StringName {
        #[cfg(all(feature = "seek", feature = "brain"))]
        {
            static PROP: crate::stock::Stock =
                crate::stock::Stock::new("ph_player.gd", &["held_id"]);
            if PROP.extends(body) && PROP.own(body) == 0 {
                return crate::prophunt::world::player::held(body);
            }
        }
        body.clone()
            .call(&self.n.held_id, &[])
            .try_to_relaxed::<StringName>()
            .unwrap_or_default()
    }

    /// A figure that hides its weapon: what it has drawn, the blood on it, and its stabs.
    fn arm(&mut self, body: &Obj, figure: &mut Gd<Node3D>) {
        let armed = if field(body, &self.n.has_gun).unwrap_or(false) {
            GUN
        } else if field(body, &self.n.weapon_drawn).unwrap_or(false) {
            WEAPON
        } else {
            0
        };
        let weapon: StringName = field(body, &self.n.weapon_id).unwrap_or_default();
        let blood: i64 = field(body, &self.n.blood).unwrap_or(0);
        let known = self.seen.entry(body.instance_id()).or_default();
        let now = Some((armed, weapon));
        if known.armed != now {
            if let Some((armed, weapon)) = &now {
                figure.call(&self.n.hold, &[armed.to_variant(), weapon.to_variant()]);
            }
            known.armed = now;
        }
        if known.blood != Some(blood) {
            known.blood = Some(blood);
            figure.call(&self.n.bleed, &[blood.to_variant()]);
        }
        let attacks: i64 = field(body, &self.n.attacks).unwrap_or(0);
        if attacks != field(body, &self.n._attacks_drawn).unwrap_or(0) {
            put(&mut body.clone(), &self.n._attacks_drawn, attacks);
            if armed == WEAPON {
                figure.call(&self.n.strike, &[]);
            }
        }
    }

    /// Draws a disguised player as their prop, on the feet at `at`.
    pub(super) fn prop(&self, body: &Obj, disguise: &Obj, shown: bool, at: Vector3) {
        let model = field::<Gd<Node3D>>(body, &self.n.prop_model);
        let same = body.get(&self.n._drawn_prop) == disguise.get(&self.n.prop_id);
        let Some(mut model) = model.filter(|_| same) else {
            body.clone().call(
                &self.n._present_prop,
                &[shown.to_variant(), at.to_variant()],
            );
            return;
        };
        model.set_visible(shown);
        if !shown {
            return;
        }
        let yaw: f64 = if field(disguise, &self.n.locked).unwrap_or(false) {
            field(disguise, &self.n.yaw)
        } else {
            self.state_of(body)
                .and_then(|state| crate::fps_state::field(&state, "yaw"))
        }
        .unwrap_or(0.0);
        let size: Vector3 = field(disguise, &self.n.size).unwrap_or(Vector3::ZERO);
        let turn = self.lean(disguise, yaw);
        let up = Vector3::new(0.0, (self.standing(disguise) * 0.5) as f32, 0.0);
        let origin = at + up - turn * Vector3::new(0.0, size.y * 0.5, 0.0);
        model.set_global_transform(Transform3D::new(turn, origin));
    }

    fn lean(&self, disguise: &Obj, yaw: f64) -> Basis {
        let pitch: f64 = field(disguise, &self.n.pitch).unwrap_or(0.0);
        let roll: f64 = field(disguise, &self.n.roll).unwrap_or(0.0);
        Basis::from_euler(
            EulerOrder::YXZ,
            Vector3::new(
                pitch.to_radians() as f32,
                yaw.to_radians() as f32,
                roll.to_radians() as f32,
            ),
        )
    }

    /// How tall a disguise stands, leaning as it does.
    pub(super) fn standing(&self, disguise: &Obj) -> f64 {
        let size: Vector3 = field(disguise, &self.n.size).unwrap_or(Vector3::ZERO);
        let lean = self.lean(disguise, 0.0);
        f64::from(
            lean.col_a().y.abs() * size.x
                + lean.col_b().y.abs() * size.y
                + lean.col_c().y.abs() * size.z,
        )
    }

    /// Moves a player's beacon; the script makes one and takes it away.
    fn beacon(&self, body: &Obj, at: Vector3, local: bool, view: &View) {
        let wanted = (field(body, &self.n.beacon).unwrap_or(false)
            || (self.has(PROPS) && field(body, &self.n.marked).unwrap_or(false)))
            && self.is_alive(body);
        let marker = field::<Gd<Node3D>>(body, &self.n.beacon_marker);
        match marker {
            None if !wanted => {}
            Some(mut marker) if wanted => {
                if field::<bool>(&marker.clone().upcast(), &self.n.local_view) != Some(local) {
                    marker.set(&self.n.local_view, &local.to_variant());
                }
                marker.set_global_position(at);
                #[cfg(any(
                    feature = "playlot",
                    feature = "airdrift",
                    feature = "buses",
                    feature = "deathrun",
                    feature = "witches",
                    feature = "survivors"
                ))]
                crate::player_present::beacon::advance(&mut marker, view.delta);
                #[cfg(not(any(
                    feature = "playlot",
                    feature = "airdrift",
                    feature = "buses",
                    feature = "deathrun",
                    feature = "witches",
                    feature = "survivors"
                )))]
                marker.call(&self.n.advance, &[view.delta.to_variant()]);
            }
            _ => {
                let mut args = vec![view.delta.to_variant(), at.to_variant(), local.to_variant()];
                if !self.has(OWN_BEACON) {
                    args.push(view.period.to_variant());
                }
                body.clone().call(&self.n.present_beacon, &args);
            }
        }
    }
}
