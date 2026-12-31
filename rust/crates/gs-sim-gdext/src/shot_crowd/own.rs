//! The shots a watcher's one-ray call does not cover, whole in one call each: a machine's own use with all its pellets,
//! a beam, a rail, a rocket's launch, and an impact the game traced itself.

use std::cell::Cell;
use std::f64::consts::TAU;
use std::rc::Rc;

use godot::global::randf_range;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::effects::{Effect, Kind};
use gs_sim_present::shot;

use super::{
    Body, Found, GSSimShotCrowd, Hold, Look, Mount, Ride, Row, Rules, Seat, draws, g, is_body,
    muzzle_free_turn, ribbon, takes_marks, told, too_far, trace, v,
};

/// A first-person flash and its light, seconds: a core left alone after the petals read as a light blob.
const NEAR_LIFE: f64 = 0.06;
/// The first-person light: the most it gives (times the scale), how far ahead of the muzzle it sits, and its reach with no
/// view layer of its own, where it lights the world too.
const NEAR_LIGHT_MAX: f64 = 3.3;
const NEAR_LIGHT_AHEAD: f32 = 0.15;
const NEAR_LIGHT_REACH: f64 = 1.0;
/// A sniper's widest first-person core, and any gun's widest fan petal, metres.
const NEAR_SNIPER_CORE: f64 = 0.12;
const NEAR_PETAL_WIDE: f64 = 0.08;

const BEAM_WIDTH: f64 = 0.05;
const BEAM_LIFE: f64 = 0.08;
const BEAM_HOLD: f64 = 0.6;
const BEAM_GLOW: f64 = 0.12;
const BEAM_HIT_GLOW: f64 = 0.3;
/// How far off the wall a beam's glow stands, or the wall cuts the disc in half.
const BEAM_HIT_LIFT: f32 = 0.04;

const RAIL_WIDTH: f64 = 0.03;
const RAIL_LIFE: f64 = 0.9;
const RAIL_HOLD: f64 = 0.4;
/// The draw from which a rail counts as full.
const RAIL_FULL: f64 = 0.98;

const BLAST_PUFFS: usize = 6;
const BLAST_LIFE: f64 = 1.1;
const BLAST_LOOKS: [Look; 3] = [Look::Blast, Look::BlastMid, Look::BlastDark];

fn between(low: f64, high: f64) -> f64 {
    randf_range(low, high)
}

/// How a first-person flash differs, from the second half of the flash row.
struct Near {
    scale: f64,
    across: f64,
    ahead: f64,
    fan: usize,
    fan_out: f64,
    fan_length: f64,
    through: bool,
}

#[godot_api(secondary)]
impl GSSimShotCrowd {
    /// Draws one use of [param owner] from [param muzzle], every ray of it. [param rays]: where each ray starts and its way,
    /// in pairs. [param style]: 0 a launch (no ray), 1 rounds, 2 a beam, 3 a rail; how far a ray reaches; the rail's draw
    /// (0..1); 1 for a rocket's backblast; the flash's size (0 = none); the visual layer of the flash, from 1 (0 = the world's);
    /// 1 where [param body_trace] is the whole trace and no ray is cast here.
    /// [param flash], [param round] and [param rules] as [method shot] reads them (the rules' reach is where a miss is drawn
    /// to). [param flash] goes on for the machine's own view: scale, widest core, metres ahead, fan petals, degrees they
    /// splay, their longest, 1 to draw through the gun; its light then takes no wall into account.
    /// [param follow] valid returns the muzzle as it is now, and what leaves the barrel rides it. [param landed] valid is
    /// called with position, normal, collider, [param sound] and shape in place of drawing the impact.
    /// Returns where the last body was hit and drawn, or an infinite vector.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn fire(
        &mut self,
        owner: Gd<Node3D>,
        muzzle: Transform3D,
        rays: PackedVector3Array,
        style: PackedFloat64Array,
        flash: PackedFloat64Array,
        round: PackedFloat64Array,
        rules: PackedFloat64Array,
        exclude: Array<Rid>,
        body_trace: Callable,
        landed: Callable,
        sound: StringName,
        follow: Callable,
        pack: Option<Gd<Node3D>>,
    ) -> Vector3 {
        crate::calls::hit("GSSimShotCrowd.fire");
        let mut on_body = Vector3::ONE * f32::INFINITY;
        let numbers = self.numbers(&owner, &rules);
        let (style, flash, round, r) = (
            style.as_slice(),
            flash.as_slice(),
            round.as_slice(),
            numbers.as_slice(),
        );
        if style.len() < 7
            || flash.len() < 8
            || round.len() < 3
            || r.len() < 9
            || !owner.is_inside_tree()
        {
            godot_error!("GSSimShotCrowd.fire: short arrays, or a shooter out of the tree");
            return on_body;
        }
        super::limits::douse(pack.as_ref());
        let mut rules = Rules::read(r);
        let miss = rules.reach;
        rules.reach = style[1];
        let id = owner.instance_id().to_i64();
        let eye = self.eye();
        let mount = follow.is_valid().then(|| Mount {
            seat: Rc::new(Seat::View(follow, Cell::new((0, None)))),
            on: Transform3D::IDENTITY,
            onto: muzzle.affine_inverse(),
        });
        if mount.is_some() {
            self.place_soon();
        }
        let mut space = owner
            .get_world_3d()
            .and_then(|w| w.get_direct_space_state());
        let near = (flash.len() >= 15).then(|| Near {
            scale: flash[8],
            across: flash[9],
            ahead: flash[10],
            fan: flash[11].max(0.0) as usize,
            fan_out: flash[12],
            fan_length: flash[13],
            through: flash[14] != 0.0,
        });
        let size = style[4];
        if size > 0.0 {
            self.layer = match style[5] as u32 {
                0 => 0,
                layer => 1 << (layer - 1).min(31),
            };
            if let Some(near) = &near {
                self.near_flash(id, muzzle, size, flash, near, &rules, mount.as_ref(), pack);
                self.near_light(id, muzzle, size, flash, &rules, eye, mount.as_ref());
            } else {
                self.flash(id, muzzle, size, flash, &rules, mount.as_ref(), pack);
                self.light(id, muzzle, size, flash, &rules, eye, space.as_mut());
            }
            self.layer = 0;
        }
        if style[3] != 0.0 {
            self.blast(id, muzzle, rules.live_cap);
        }
        for ray in rays.as_slice().as_chunks::<2>().0 {
            let (start, dir) = (ray[0], v(ray[1]).normalized());
            if !g(dir).is_finite() || dir.length_squared() < 0.5 {
                continue;
            }
            let found = if style[6] != 0.0 {
                told(&body_trace, start, g(dir), rules.reach)
            } else {
                space
                    .as_mut()
                    .and_then(|s| trace(s, start, g(dir), &rules, &exclude, &body_trace))
            };
            let end = found
                .as_ref()
                .map_or(start + g(dir) * rules.reach.min(miss) as f32, |f| f.at);
            match style[0] as i64 {
                2 => self.beam(
                    id,
                    muzzle.origin,
                    end,
                    found.is_some(),
                    rules.live_cap,
                    mount.as_ref(),
                ),
                3 => self.rail(
                    id,
                    muzzle.origin,
                    end,
                    style[2],
                    rules.live_cap,
                    mount.as_ref(),
                ),
                _ => {
                    if !eye.is_some_and(|e| shot::toward_viewer(v(start), dir, e, rules.clear)) {
                        self.tracer(
                            id,
                            v(muzzle.origin),
                            v(end),
                            round,
                            rules.live_cap,
                            mount.as_ref(),
                        );
                    }
                }
            }
            let Some(found) = found else {
                continue;
            };
            if landed.is_valid() {
                let args = [
                    found.at.to_variant(),
                    found.normal.to_variant(),
                    found.collider.to_variant(),
                    sound.to_variant(),
                    found.shape.to_variant(),
                ];
                // Unborrowed: it may draw on this crowd.
                let _free = self.base_mut();
                landed.call(&args);
                continue;
            }
            if !found.at.is_finite() || !draws(found.collider.as_ref()) {
                continue;
            }
            let body = is_body(found.collider.as_ref());
            if self.impact(id, &found, body, round[2], &rules, eye) && body {
                on_body = found.at;
            }
            self.hear(&owner, &found, body, eye, r);
        }
        on_body
    }

    /// Draws a shot of [param owner] landing at [param at] on [param collider], facing [param normal], and plays its sound
    /// when [param rules] carry how it is heard. [param flesh]: 1 a body, 0 the world, -1 what the collider says.
    /// [param hit] is the round's hit scale; [param rules] as [method shot] reads them.
    /// Returns 0 when nothing is drawn, 1 on the world, 2 on a body.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn impact_at(
        &mut self,
        owner: Gd<Node3D>,
        at: Vector3,
        normal: Vector3,
        collider: Variant,
        shape: i64,
        flesh: i64,
        hit: f64,
        rules: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimShotCrowd.impact_at");
        let numbers = self.numbers(&owner, &rules);
        let r = numbers.as_slice();
        if r.len() < 9 || !at.is_finite() {
            return 0;
        }
        let found = Found {
            at,
            normal,
            collider: collider.try_to::<Gd<Node>>().ok(),
            shape,
        };
        if !draws(found.collider.as_ref()) {
            return 0;
        }
        let body = match flesh {
            0 => false,
            1 => true,
            _ => is_body(found.collider.as_ref()),
        };
        let eye = self.eye();
        let id = owner.instance_id().to_i64();
        let drew = self.impact(id, &found, body, hit, &Rules::read(r), eye);
        self.hear(&owner, &found, body, eye, r);
        if drew { 1 + i64::from(body) } else { 0 }
    }

    /// Whether a mark may stay on [param collider].
    #[func]
    fn marks_on(collider: Variant) -> bool {
        crate::calls::hit("GSSimShotCrowd.marks_on");
        takes_marks(collider.try_to::<Gd<Node>>().ok().as_ref())
    }
}

impl GSSimShotCrowd {
    /// A new effect drawn with a quad of `look` at `at`.
    #[allow(clippy::too_many_arguments)]
    fn piece(
        &mut self,
        owner: i64,
        look: Look,
        at: Transform3D,
        fx: Effect,
        ride: Option<Ride>,
        cap: usize,
    ) {
        if let Some(node) = self.quad(look, at) {
            let body = Body::Quad(look, node);
            self.push(
                cap,
                Row {
                    owner,
                    body,
                    fx,
                    ride,
                },
            );
        }
    }

    /// A flash half a metre from the eye: its core and petals are held to sizes that leave the sight picture free.
    #[allow(clippy::too_many_arguments)]
    fn near_flash(
        &mut self,
        owner: i64,
        muzzle: Transform3D,
        size: f64,
        row: &[f64],
        near: &Near,
        rules: &Rules,
        mount: Option<&Mount>,
        pack: Option<Gd<Node3D>>,
    ) {
        let forward = -muzzle.basis.col_c().normalized();
        let sniper = row[7] > 0.0;
        let widest = if sniper {
            NEAR_SNIPER_CORE
        } else {
            near.across
        };
        let across = (0.15 * size * between(0.85, 1.15)).min(widest) * near.scale;
        let (core, petal) = if near.through {
            (Look::NearFlash, Look::NearPetal)
        } else {
            (Look::Flash, Look::Petal)
        };
        // A scale of nothing would leave a basis the ride cannot square again.
        if across > 0.0 {
            let turned = muzzle.basis.orthonormalized() * muzzle_free_turn(between(0.0, TAU));
            let at = Transform3D::new(
                turned * Basis::from_scale(Vector3::ONE * across as f32),
                muzzle.origin + forward * near.ahead as f32,
            );
            let ride = mount.map(|m| Ride {
                scale: Some(across as f32),
                pack: pack.map(|p| (p, m.on)),
                ..Ride::at(m, at)
            });
            let fx = Effect {
                kind: Kind::Flash,
                life: NEAR_LIFE,
                size: across,
                ..Default::default()
            };
            self.piece(owner, core, at, fx, ride, rules.live_cap);
        }
        let petal_fx = || Effect {
            kind: Kind::Beam,
            life: row[5],
            hold: row[6],
            ..Default::default()
        };
        let crossed = Self::petals(
            muzzle,
            row[3].max(0.0) as i64,
            size as f32,
            row[4] as f32,
            sniper,
            true,
            near.scale as f32,
        );
        for at in crossed.iter_shared() {
            let ride = mount.map(|m| Ride::at(m, at));
            self.piece(owner, petal, at, petal_fx(), ride, rules.live_cap);
        }
        // A shotgun's star: petals splayed off the bore all round it, each facing back along it.
        let aside = if forward.dot(Vector3::UP).abs() < 0.98 {
            Vector3::UP
        } else {
            Vector3::RIGHT
        };
        let side = forward.cross(aside).normalized();
        let spin = between(0.0, TAU);
        let (sin, cos) = near.fan_out.to_radians().sin_cos();
        for i in 0..near.fan {
            let turn = spin + TAU * i as f64 / near.fan as f64;
            let radial = side.rotated(forward, turn as f32);
            let along = (forward * cos as f32 + radial * sin as f32).normalized();
            let length =
                (0.16 * size * row[4] * between(0.75, 1.15)).min(near.fan_length) * near.scale;
            let width = (0.04 * size).min(NEAR_PETAL_WIDE) * near.scale;
            let across = along.cross(forward).normalized();
            let at = Transform3D::new(
                Basis::from_cols(
                    across * width as f32,
                    along * length as f32,
                    across.cross(along),
                ),
                muzzle.origin + along * (length * 0.5) as f32,
            );
            let ride = mount.map(|m| Ride::at(m, at));
            self.piece(owner, Look::NearPetal, at, petal_fx(), ride, rules.live_cap);
        }
    }

    /// The own view's flash light, a little ahead of the muzzle and riding it.
    #[allow(clippy::too_many_arguments)]
    fn near_light(
        &mut self,
        owner: i64,
        muzzle: Transform3D,
        size: f64,
        row: &[f64],
        rules: &Rules,
        eye: Option<Vec3>,
        mount: Option<&Mount>,
    ) {
        let lit = |r: &&Row| r.owner == owner && matches!(r.body, Body::Lamp(_));
        if rules.light_scale <= 0.0
            || self.rows.iter().filter(lit).count() >= rules.light_cap
            || too_far(eye, v(muzzle.origin), rules.light_distance)
            || (self.light_ok.is_valid() && !crate::gs_fx::lights::stock_light(&self.light_ok))
        {
            return;
        }
        let energy = (1.4 * size * row[0] / row[1].max(0.01)).min(NEAR_LIGHT_MAX);
        let mut reach = (1.8 * size).min(row[2]);
        if self.layer == 0 {
            reach = reach.min(NEAR_LIGHT_REACH);
        }
        let at = muzzle.origin - muzzle.basis.col_c().normalized() * NEAR_LIGHT_AHEAD;
        let ride = mount.map(|m| Ride::at(m, Transform3D::new(Basis::IDENTITY, at)));
        let energy = energy * rules.light_scale;
        self.lamp(owner, at, energy, reach, NEAR_LIFE, rules.live_cap, ride);
    }

    /// A ribbon between two points; with a mount its near end stays on the muzzle.
    #[allow(clippy::too_many_arguments)]
    fn ribbon_piece(
        &mut self,
        owner: i64,
        look: Look,
        (from, to): (Vector3, Vector3),
        width: f64,
        (life, hold): (f64, f64),
        cap: usize,
        mount: Option<&Mount>,
    ) {
        let Some(at) = ribbon(from, to, width as f32) else {
            return;
        };
        let ride = mount.map(|m| Ride {
            hold: Hold::Ribbon(to, width as f32),
            ..Ride::at(m, at)
        });
        let fx = Effect {
            kind: Kind::Beam,
            life,
            hold,
            ..Default::default()
        };
        self.piece(owner, look, at, fx, ride, cap);
    }

    /// One use of a held beam: the ribbon, a glow at the emitter and one where it lands. It lives about as long as the gap
    /// between two uses, so a held beam reads as continuous.
    fn beam(
        &mut self,
        owner: i64,
        from: Vector3,
        to: Vector3,
        hit: bool,
        cap: usize,
        mount: Option<&Mount>,
    ) {
        if from.distance_to(to) < 0.05 {
            return;
        }
        let width = BEAM_WIDTH * between(0.85, 1.15);
        let fades = (BEAM_LIFE, BEAM_HOLD);
        self.ribbon_piece(owner, Look::Beam, (from, to), width, fades, cap, mount);
        let mut glow = |look, at: Vector3, across: f64, mount: Option<&Mount>| {
            let scale = (across * between(0.85, 1.15)) as f32;
            let at = Transform3D::new(Basis::from_scale(Vector3::ONE * scale), at);
            let fx = Effect {
                kind: Kind::Beam,
                life: BEAM_LIFE,
                hold: BEAM_HOLD,
                ..Default::default()
            };
            let ride = mount.map(|m| Ride::at(m, at));
            self.piece(owner, look, at, fx, ride, cap);
        };
        glow(Look::BeamGlow, from, BEAM_GLOW, mount);
        if hit {
            let off = to + (from - to).normalized() * BEAM_HIT_LIFT;
            glow(Look::BeamHit, off, BEAM_HIT_GLOW, None);
        }
    }

    /// A rail's release: one ribbon, thinner and shorter-lived below full draw.
    fn rail(
        &mut self,
        owner: i64,
        from: Vector3,
        to: Vector3,
        draw: f64,
        cap: usize,
        mount: Option<&Mount>,
    ) {
        if from.distance_to(to) < 0.05 {
            return;
        }
        let full = if draw >= RAIL_FULL {
            1.0
        } else {
            0.45 + 0.4 * draw.clamp(0.0, 1.0)
        };
        let fades = (RAIL_LIFE * (0.65 + 0.35 * full), RAIL_HOLD);
        let width = RAIL_WIDTH * full;
        self.ribbon_piece(owner, Look::Rail, (from, to), width, fades, cap, mount);
    }

    /// A rocket's backblast: puffs strung back from the tube's rear, a metre behind the muzzle, swelling as they drift off.
    fn blast(&mut self, owner: i64, muzzle: Transform3D, cap: usize) {
        let forward = -muzzle.basis.col_c().normalized();
        let rear = muzzle.origin - forward;
        for i in 0..BLAST_PUFFS {
            let along = i as f64 / (BLAST_PUFFS - 1) as f64;
            let at =
                rear - forward * (0.15 + along) as f32 + Vector3::UP * between(-0.03, 0.05) as f32;
            let size = (0.4 + along * 0.5) * between(0.9, 1.1);
            let fx = Effect {
                kind: Kind::Mist,
                life: BLAST_LIFE,
                size,
                from: v(at),
                to: v(-forward * (0.6 + along * 0.6) as f32 + Vector3::UP * 0.15),
                ..Default::default()
            };
            let place = Transform3D::new(Basis::from_scale(Vector3::ONE * size as f32), at);
            let look = BLAST_LOOKS[i % BLAST_LOOKS.len()];
            self.piece(owner, look, place, fx, None, cap);
        }
    }
}
