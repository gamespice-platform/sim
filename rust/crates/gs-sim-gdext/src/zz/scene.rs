//! What a client draws that is not a zombie, once a frame: crates easing to where the server has them, pools growing,
//! sentries turning, things in the air, flashes fading, tongues, and the special at the lens.

use godot::classes::light_3d::Param;
use godot::classes::{Camera3D, MeshInstance3D, Node3D, OmniLight3D};
use godot::prelude::*;
use std::f64::consts::TAU;

/// How fast a moved crate eases to its told pose.
const LOOT_EASE: f64 = 14.0;
/// A pool is full size at this age, and starts at the first share of it.
const POOL_FULL: f64 = 1.0;
const POOL_LEAST: f64 = 0.2;
/// A sentry's barrel, radians a second: a little faster than the server's, so it is on target when the shot is told.
const TURRET_TURN: f64 = 9.0;
/// A sentry quiet this long scans from side to side.
const TURRET_IDLE: f64 = 1.0;
const TURRET_SCAN: f64 = 0.6;
const TURRET_FLASH: f64 = 0.06;
const TURRET_FLASH_ENERGY: f32 = 3.0;
const BLAST_FADE: f64 = 12.0;
/// A lying pipe or grenade this near a blast was what went off.
const BLAST_TAKES: f32 = 1.5;
/// Where the special at the lens stands: this far in front, its feet this share of its height under the eye.
const LENS_AHEAD: f32 = 1.15;
const LENS_DROP: f64 = 0.82;

struct Crate {
    id: i64,
    node: Gd<Node3D>,
    turned: Gd<Node3D>,
    at: Vector3,
    turn: Quaternion,
}

struct Pool {
    id: i64,
    pool: Gd<Node3D>,
    radius: f64,
    age: f64,
}

struct Turret {
    id: i64,
    node: Gd<Node3D>,
    head: Option<Gd<Node3D>>,
    gun: Option<Gd<Node3D>>,
    muzzle: Option<Gd<Node3D>>,
    flash: Gd<OmniLight3D>,
    yaw: f64,
    pitch: f64,
    want_yaw: f64,
    want_pitch: f64,
    idle: f64,
    flash_left: f64,
}

struct Thrown {
    id: i64,
    node: Gd<Node3D>,
    velocity: Vector3,
    pipe: bool,
    /// A pipe or a grenade: it lies where it lands until it goes off.
    lies: bool,
    /// A rocket flies straight.
    falls: bool,
    beep: f64,
    landed: bool,
}

struct Blast {
    node: Gd<Node3D>,
    light: Gd<OmniLight3D>,
    left: f64,
}

struct Tongue {
    victim: Gd<Node3D>,
    holder: Gd<Node3D>,
    pieces: Vec<Gd<Node3D>>,
    knot: Gd<Node3D>,
}

struct Lens {
    view: Gd<Node3D>,
    holder: Gd<Node3D>,
    tall: f64,
}

/// The rows of everything above. One for each world view.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZombieScene {
    crates: Vec<Crate>,
    pools: Vec<Pool>,
    turrets: Vec<Turret>,
    flying: Vec<Thrown>,
    blasts: Vec<Blast>,
    tongues: Vec<Tongue>,
    lens: Option<Lens>,
}

fn free(node: &mut Gd<Node3D>) {
    if node.is_instance_valid() {
        node.queue_free();
    }
}

/// The short way round from `from` to `to`.
fn turn_to(from: f64, to: f64) -> f64 {
    let d = (to - from) % TAU;
    (2.0 * d) % TAU - d
}

/// Lays a unit-tall cylinder from `a` to `b`.
fn stretch(piece: &mut Gd<Node3D>, a: Vector3, b: Vector3) {
    let length = a.distance_to(b);
    if length < 0.001 || !piece.is_instance_valid() {
        return;
    }
    let up = (b - a) / length;
    let across = if up.dot(Vector3::FORWARD).abs() < 0.95 {
        Vector3::FORWARD
    } else {
        Vector3::RIGHT
    };
    let side = up.cross(across).normalized();
    // Scaled in the world's axes, as Basis.scaled does.
    let world = Vector3::new(1.0, length * 1.08, 1.0);
    let basis = Basis::from_cols(side * world, up * world, side.cross(up) * world);
    piece.set_global_transform(Transform3D::new(basis, (a + b) * 0.5));
}

fn mouth(mut view: Gd<Node>) -> Option<Vector3> {
    static VIEW: crate::stock::Stock = crate::stock::Stock::new("zz_zombie_view.gd", &["mouth"]);
    if !VIEW.extends(&view) || VIEW.own(&view) != 0 {
        return view.call("mouth", &[]).try_to().ok();
    }
    let head = view
        .get("_bones")
        .to::<VarDictionary>()
        .get(&StringName::from("Head"))
        .and_then(|head| head.try_to_relaxed::<i32>().ok())
        .unwrap_or(-1);
    if head >= 0
        && let Ok(skeleton) = view
            .get("_skeleton")
            .try_to::<Gd<godot::classes::Skeleton3D>>()
    {
        let scale = crate::game_frame::float(&view.get("_scale")).max(0.01) as f32;
        let at = Vector3::new(0., 0.1, 0.16) / scale;
        return Some(skeleton.get_global_transform() * skeleton.get_bone_global_pose(head) * at);
    }
    let height = view
        .get("_look")
        .to::<VarDictionary>()
        .get("height")
        .map_or(1.75, |height| crate::game_frame::float(&height));
    Some(
        view.try_cast::<Node3D>().ok()?.get_global_position()
            + Vector3::UP * (height * 0.88) as f32,
    )
}

impl Tongue {
    fn cut(&mut self) {
        for piece in &mut self.pieces {
            free(piece);
        }
        free(&mut self.knot);
    }

    fn draw(&mut self) {
        let view = self
            .holder
            .get_node_or_null("View")
            .filter(|view| view.has_method("mouth"));
        let from = view
            .and_then(mouth)
            .unwrap_or_else(|| self.holder.get_global_position() + Vector3::new(0.0, 1.7, 0.0));
        let to = self.victim.get_global_position() + Vector3::new(0.0, 1.15, 0.0);
        let length = from.distance_to(to);
        if length < 0.05 {
            return;
        }
        // It sags between the two, more the slacker it is (a short one is pulled tight).
        let sag = (length * 0.06).clamp(0.05, 0.9);
        let count = self.pieces.len() as f32;
        let point = |i: usize| {
            let f = i as f32 / count;
            from.lerp(to, f) + Vector3::DOWN * sag * 4.0 * f * (1.0 - f)
        };
        for (i, piece) in self.pieces.iter_mut().enumerate() {
            stretch(piece, point(i), point(i + 1));
        }
        if self.knot.is_instance_valid() {
            self.knot.set_global_position(to + Vector3::DOWN * 0.1);
        }
    }
}

impl Turret {
    fn turn(&mut self, delta: f64) {
        self.idle += delta;
        if self.idle > TURRET_IDLE {
            self.want_yaw += delta * TURRET_SCAN;
            self.want_pitch = 0.0;
        }
        let step = TURRET_TURN * delta;
        self.yaw += turn_to(self.yaw, self.want_yaw).clamp(-step, step);
        self.pitch += (self.want_pitch - self.pitch).clamp(-step, step);
        if let Some(head) = self.head.as_mut().filter(|n| n.is_instance_valid()) {
            let mut at = head.get_rotation();
            at.y = self.yaw as f32;
            head.set_rotation(at);
        }
        if let Some(gun) = self.gun.as_mut().filter(|n| n.is_instance_valid()) {
            let mut at = gun.get_rotation();
            at.x = self.pitch as f32;
            gun.set_rotation(at);
        }
        if self.flash_left > 0.0 {
            self.flash_left -= delta;
            if self.flash_left <= 0.0 && self.flash.is_instance_valid() {
                self.flash.set_param(Param::ENERGY, 0.0);
            }
        }
    }
}

impl GSSimZombieScene {
    fn ease_crates(&mut self, delta: f64) {
        let k = (delta * LOOT_EASE).clamp(0.0, 1.0) as f32;
        self.crates.retain_mut(|c| {
            if !c.node.is_instance_valid() || !c.turned.is_instance_valid() {
                return false;
            }
            let at = c.node.get_global_position().lerp(c.at, k);
            let turn = c.turned.get_quaternion().slerp(c.turn, k);
            // There: nothing to write until the server moves it again.
            let there = at.distance_squared_to(c.at) < 1e-8 && turn.dot(c.turn).abs() > 0.999_999;
            c.node.set_global_position(if there { c.at } else { at });
            c.turned.set_quaternion(if there { c.turn } else { turn });
            !there
        });
    }

    fn grow_pools(&mut self, delta: f64) {
        self.pools.retain_mut(|p| {
            if !p.pool.is_instance_valid() {
                return false;
            }
            p.age += delta;
            let r = (p.radius * p.age.clamp(POOL_LEAST, POOL_FULL)) as f32;
            p.pool.set_scale(Vector3::new(r, 1.0, r));
            p.age < POOL_FULL
        });
    }

    fn fly_on(&mut self, delta: f64, gravity: f64) {
        self.flying.retain_mut(|t| {
            if !t.node.is_instance_valid() {
                return false;
            }
            if t.landed {
                // A pipe on the ground blinks.
                if t.pipe {
                    t.beep += delta;
                    t.node.set_visible((t.beep * 3.0) % 1.0 < 0.6);
                }
                return true;
            }
            if t.falls {
                t.velocity.y -= (gravity * delta) as f32;
            }
            let at = t.node.get_global_position() + t.velocity * delta as f32;
            t.node.set_global_position(at);
            true
        });
    }

    fn fade_blasts(&mut self, delta: f64) {
        self.blasts.retain_mut(|b| {
            b.left -= delta;
            if b.light.is_instance_valid() {
                let param = Param::ENERGY;
                let energy = f64::from(b.light.get_param(param)) - delta * BLAST_FADE;
                b.light.set_param(param, energy.max(0.0) as f32);
            }
            if b.left <= 0.0 {
                free(&mut b.node);
            }
            b.left > 0.0
        });
    }

    fn at_lens(&mut self, camera: Option<Gd<Camera3D>>, world: &Gd<Node3D>) {
        let kept = self.lens.as_ref().is_none_or(|lens| {
            lens.holder.is_instance_valid()
                && lens.view.is_instance_valid()
                && lens
                    .view
                    .get_parent()
                    .is_some_and(|p| p.instance_id() == world.instance_id())
        });
        if !kept {
            self.lens = None;
        }
        let (Some(lens), Some(camera)) = (self.lens.as_mut(), camera) else {
            return;
        };
        let mut ahead = -camera.get_global_basis().col_c();
        ahead.y = 0.0;
        if ahead.length() < 0.01 {
            return;
        }
        let eye = camera.get_global_position();
        let at =
            eye + ahead.normalized() * LENS_AHEAD + Vector3::DOWN * (lens.tall * LENS_DROP) as f32;
        lens.view.set_global_position(at);
        lens.view.look_at(Vector3::new(eye.x, at.y, eye.z));
    }
}

#[godot_api]
impl GSSimZombieScene {
    #[constant]
    const API: i64 = 1;

    /// Crates the server moved, `[id, at, rotation]` each, eased to over the next frames. [param loot] is id -> node; a
    /// node whose `turn` meta names a child has that turned in its place.
    #[func]
    pub(crate) fn move_loot(&mut self, loot: AnyDictionary, rows: AnyArray) {
        crate::calls::hit("GSSimZombieScene.move_loot");
        for row in rows.iter_shared() {
            let Ok(row) = row.try_to::<AnyArray>() else {
                continue;
            };
            if row.len() < 3 {
                continue;
            }
            let (Ok(id), Ok(at), Ok(turn)) = (
                row.at(0).try_to::<i64>(),
                row.at(1).try_to::<Vector3>(),
                row.at(2).try_to::<Quaternion>(),
            ) else {
                continue;
            };
            if let Some(known) = self.crates.iter_mut().find(|c| c.id == id) {
                (known.at, known.turn) = (at, turn);
                continue;
            }
            let Some(node) = loot.get(id).and_then(|v| v.try_to::<Gd<Node3D>>().ok()) else {
                continue;
            };
            let turned = if node.has_meta("turn") {
                node.get_meta("turn").try_to::<Gd<Node3D>>().ok()
            } else {
                None
            };
            self.crates.push(Crate {
                id,
                turned: turned.unwrap_or_else(|| node.clone()),
                node,
                at,
                turn,
            });
        }
    }

    #[func]
    pub(crate) fn drop_loot(&mut self, id: i64) {
        crate::calls::hit("GSSimZombieScene.drop_loot");
        self.crates.retain(|c| c.id != id);
    }

    /// Spreads the `Pool` under hazard [param node] to [param radius] over its first second.
    #[func]
    pub(crate) fn grow(&mut self, id: i64, node: Gd<Node3D>, radius: f64) {
        crate::calls::hit("GSSimZombieScene.grow");
        self.pools.retain(|p| p.id != id);
        if let Some(pool) = node.try_get_node_as::<Node3D>("Pool") {
            self.pools.push(Pool {
                id,
                pool,
                radius,
                age: 0.0,
            });
        }
    }

    #[func]
    pub(crate) fn settle(&mut self, id: i64) {
        crate::calls::hit("GSSimZombieScene.settle");
        self.pools.retain(|p| p.id != id);
    }

    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_turret(
        &mut self,
        id: i64,
        node: Gd<Node3D>,
        head: Option<Gd<Node3D>>,
        gun: Option<Gd<Node3D>>,
        muzzle: Option<Gd<Node3D>>,
        flash: Gd<OmniLight3D>,
        yaw: f64,
    ) {
        crate::calls::hit("GSSimZombieScene.add_turret");
        self.remove_turret(id);
        self.turrets.push(Turret {
            id,
            node,
            head,
            gun,
            muzzle,
            flash,
            yaw,
            pitch: 0.0,
            want_yaw: yaw,
            want_pitch: 0.0,
            idle: 0.0,
            flash_left: 0.0,
        });
    }

    /// Turns a sentry's barrel to [param target] and lights its flash. Returns the muzzle, or nil for one not drawn.
    #[func]
    pub(crate) fn fire_turret(&mut self, id: i64, target: Vector3) -> Variant {
        crate::calls::hit("GSSimZombieScene.fire_turret");
        let Some(t) = self
            .turrets
            .iter_mut()
            .find(|t| t.id == id && t.node.is_instance_valid())
        else {
            return Variant::nil();
        };
        let from = t.muzzle.as_ref().unwrap_or(&t.node).get_global_position();
        let pivot = t
            .head
            .as_ref()
            .map_or(from, |head| head.get_global_position());
        let to = target - pivot;
        t.want_yaw = f64::from(-to.x).atan2(f64::from(-to.z));
        t.want_pitch = (f64::from(to.y) - 0.3).atan2(f64::from(to.x.hypot(to.z)));
        t.idle = 0.0;
        t.flash_left = TURRET_FLASH;
        t.flash.set_param(Param::ENERGY, TURRET_FLASH_ENERGY);
        from.to_variant()
    }

    #[func]
    pub(crate) fn remove_turret(&mut self, id: i64) {
        crate::calls::hit("GSSimZombieScene.remove_turret");
        self.turrets.retain_mut(|t| {
            if t.id == id {
                free(&mut t.node);
            }
            t.id != id
        });
    }

    #[func]
    pub(crate) fn throw(&mut self, id: i64, node: Gd<Node3D>, velocity: Vector3, kind: StringName) {
        crate::calls::hit("GSSimZombieScene.throw");
        self.flying.retain(|t| t.id != id);
        let kind = kind.to_string();
        self.flying.push(Thrown {
            id,
            node,
            velocity,
            pipe: kind == "pipe",
            lies: kind == "pipe" || kind == "grenade",
            falls: kind != "rocket",
            beep: 0.0,
            landed: false,
        });
    }

    /// It struck the world: its arc starts again from [param at].
    #[func]
    pub(crate) fn bounce(&mut self, id: i64, at: Vector3, velocity: Vector3) {
        crate::calls::hit("GSSimZombieScene.bounce");
        if let Some(t) = self.flying.iter_mut().find(|t| t.id == id && !t.landed) {
            if t.node.is_instance_valid() {
                t.node.set_global_position(at);
            }
            t.velocity = velocity;
        }
    }

    /// Down at [param at]: it lies there if it [param stays], else it is gone. False for one not known.
    #[func]
    pub(crate) fn land(&mut self, id: i64, at: Vector3, stays: bool) -> bool {
        crate::calls::hit("GSSimZombieScene.land");
        let Some(i) = self.flying.iter().position(|t| t.id == id) else {
            return false;
        };
        if stays {
            let t = &mut self.flying[i];
            if t.node.is_instance_valid() {
                t.node.set_global_position(at);
            }
            t.velocity = Vector3::ZERO;
            t.landed = true;
        } else {
            free(&mut self.flying.remove(i).node);
        }
        true
    }

    /// Shows [param node] for [param seconds], its [param light] fading; a pipe or grenade lying there went off.
    #[func]
    pub(crate) fn blast(&mut self, node: Gd<Node3D>, light: Gd<OmniLight3D>, seconds: f64) {
        crate::calls::hit("GSSimZombieScene.blast");
        let at = node.get_global_position();
        self.flying.retain_mut(|t| {
            let burst = t.lies
                && t.node.is_instance_valid()
                && t.node.get_global_position().distance_to(at) < BLAST_TAKES;
            if burst {
                t.node.queue_free();
            }
            !burst
        });
        self.blasts.push(Blast {
            node,
            light,
            left: seconds,
        });
    }

    /// Draws a tongue of [param pieces] from [param holder]'s mouth to [param victim], [param knot] at the chest.
    #[func]
    pub(crate) fn tongue(
        &mut self,
        victim: Gd<Node3D>,
        holder: Gd<Node3D>,
        pieces: Array<Gd<MeshInstance3D>>,
        knot: Gd<Node3D>,
    ) {
        crate::calls::hit("GSSimZombieScene.tongue");
        self.tongues.push(Tongue {
            victim,
            holder,
            pieces: pieces.iter_shared().map(Gd::upcast).collect(),
            knot,
        });
    }

    #[func]
    pub(crate) fn cut(&mut self, victim: Gd<Node3D>) {
        crate::calls::hit("GSSimZombieScene.cut");
        let id = victim.instance_id();
        self.tongues.retain_mut(|t| {
            let held = t.victim.instance_id_unchecked() == id;
            if held {
                t.cut();
            }
            !held
        });
    }

    /// Keeps [param view], [param tall] metres high, in front of the camera until its [param holder] goes.
    #[func]
    pub(crate) fn hold_at_lens(&mut self, view: Gd<Node3D>, holder: Gd<Node3D>, tall: f64) {
        crate::calls::hit("GSSimZombieScene.hold_at_lens");
        self.lens = Some(Lens { view, holder, tall });
    }

    #[func]
    pub(crate) fn leave_lens(&mut self) {
        crate::calls::hit("GSSimZombieScene.leave_lens");
        self.lens = None;
    }

    /// One frame. [param world] is the node everything hangs from, [param gravity] what a thrown thing falls by.
    #[func(gd_self)]
    pub(super) fn present(
        mut this: Gd<Self>,
        delta: f64,
        camera: Option<Gd<Camera3D>>,
        world: Gd<Node3D>,
        gravity: f64,
    ) {
        crate::calls::hit("GSSimZombieScene.present");
        let mut tongues = {
            let mut me = this.bind_mut();
            me.ease_crates(delta);
            me.grow_pools(delta);
            for t in &mut me.turrets {
                t.turn(delta);
            }
            me.fly_on(delta, gravity);
            me.fade_blasts(delta);
            me.at_lens(camera, &world);
            std::mem::take(&mut me.tongues)
        };
        // Unbound: a view's `mouth` is script.
        tongues.retain_mut(|t| {
            let held = t.victim.is_instance_valid() && t.holder.is_instance_valid();
            if held {
                t.draw();
            } else {
                t.cut();
            }
            held
        });
        let mut me = this.bind_mut();
        tongues.append(&mut me.tongues);
        me.tongues = tongues;
    }

    /// Frees everything thrown, every tongue and every sentry.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimZombieScene.clear");
        self.crates.clear();
        self.pools.clear();
        for mut t in self.turrets.drain(..) {
            free(&mut t.node);
        }
        for mut t in self.flying.drain(..) {
            free(&mut t.node);
        }
        for mut t in self.tongues.drain(..) {
            t.cut();
        }
        self.lens = None;
    }

    /// How many sentries, thrown things and tongues are drawn, in that order.
    #[func]
    fn counts(&self) -> Vector3i {
        crate::calls::hit("GSSimZombieScene.counts");
        Vector3i::new(
            self.turrets.len() as i32,
            self.flying.len() as i32,
            self.tongues.len() as i32,
        )
    }
}
