//! Place the hip hold under the hands' lens. The fit changes the grip, then keeps the muzzle
//! still while shrinking the gun to its screen and grip limits.
use super::{ads, aw_sound, rig_hooks::GSSimRigHooks};
use godot::builtin::math::ApproxEq;
use godot::classes::{Resource, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
const ASPECT: f32 = 16.0 / 9.0;
const NEAR: f32 = 0.1;
const FAR: f32 = 1.4;
const HAND: f32 = 0.95;
const AW: &str = "res://addons/fc_weapons/content/aw_ads_rules.gd";
const ZEE: &str = "res://addons/zee_weapons/content/zee_ads_rules.gd";
struct Fit {
    offset: Vector3,
    rotation: Vector3,
    orientation: Basis,
    scale: f32,
    depth: f32,
    tangent: f32,
    muzzle: Vector3,
    /// The end of the bore the zero is aimed from: never the model's muzzle socket.
    bore: Vector3,
    /// How the model is turned while its zero is worked out: the arena guns leave it out.
    zeroing: Basis,
    box_: Aabb,
    zero: f32,
    roll: f32,
    lean: f32,
    back: bool,
}

impl Fit {
    fn basis(&self) -> Basis {
        self.orientation
            * crate::weapon_fx::aim::degrees(self.rotation).scaled(Vector3::ONE * self.scale)
    }
    fn at(&self, point: Vector3) -> Vector3 {
        self.offset + self.basis() * point
    }
    fn muzzle(&self) -> Vector3 {
        self.at(self.muzzle)
    }
    fn screen(&self, point: Vector3) -> Vector2 {
        screen(point, self.depth, self.tangent)
    }
    fn turn(&mut self) {
        if self.zero <= 0.0 {
            let z = (-self.offset.z - self.depth).max(0.05);
            let below = (-self.offset.y).max(0.0);
            self.rotation.y = -((self.offset.x - below * self.lean.to_radians().tan()) / z)
                .atan()
                .to_degrees();
            self.rotation.z = self.roll;
            return;
        }
        self.rotation = Vector3::new(0.0, 0.0, self.roll);
        let target = Vector3::new(0.0, 0.0, -self.zero - self.depth);
        for _ in 0..10 {
            let held = self.zeroing
                * crate::weapon_fx::aim::degrees(self.rotation).scaled(Vector3::ONE * self.scale);
            let end = self.offset + held * self.bore;
            let to = self.zeroing.inverse() * (target - end).normalized_or_zero();
            let sign = if self.back { -1.0 } else { 1.0 };
            self.rotation.x = sign * to.y.clamp(-1.0, 1.0).asin().to_degrees();
            self.rotation.y = (-sign * to.x).atan2(-sign * to.z).to_degrees();
        }
    }
    fn corners(&self) -> [Vector3; 8] {
        let xf = Transform3D::new(self.basis(), self.offset);
        std::array::from_fn(|i| {
            let p = Vector3::new((i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32);
            xf * (self.box_.position + self.box_.size * p)
        })
    }
    fn nearest(&self) -> f32 {
        self.corners()
            .into_iter()
            .map(|v| -v.z - self.depth)
            .fold(f32::INFINITY, f32::min)
    }
    fn size(&self) -> Vector2 {
        let mut lo = Vector2::INF;
        let mut hi = -Vector2::INF;
        for p in self.corners() {
            let screen = self.screen(p);
            lo = lo.coord_min(screen);
            hi = hi.coord_max(screen);
        }
        hi.coord_min(Vector2::ONE).coord_max(Vector2::ZERO)
            - lo.coord_min(Vector2::ONE).coord_max(Vector2::ZERO)
    }
    fn nearer(&mut self) {
        let ahead = -self.offset.z - self.depth;
        if ahead > HAND {
            let ratio = HAND / ahead;
            let eye = Vector3::new(0., 0., -self.depth);
            self.offset = eye + (self.offset - eye) * ratio;
            self.scale *= ratio;
        }
    }
    fn place(&mut self, want: Vector3, clear: f32, across: f32) {
        let mut grip = Vector2::new(want.x, want.y);
        let span = grip.y - want.z;
        if span <= 0.0 {
            return;
        }
        let far = (FAR / self.tangent).max(NEAR);
        let mut depth = (-self.offset.z - self.depth).clamp(NEAR, far);
        let room = if clear > 0.0 {
            clear / self.tangent
        } else {
            clear
        };
        for i in 0..33 {
            self.offset = Vector3::new(
                (grip.x - 0.5) * 2.0 * self.tangent * ASPECT * depth,
                -(grip.y - 0.5) * 2.0 * self.tangent * depth,
                -depth - self.depth,
            );
            self.turn();
            if i == 32 {
                break;
            }
            let tip = self.screen(self.muzzle());
            let have = grip.y - tip.y;
            if across > 0.0 {
                grip.x = (grip.x + across - tip.x).clamp(want.x, 1.0);
            }
            let step = if have <= 0.001 {
                0.8
            } else {
                (have / span).clamp(0.8, 1.25)
            };
            depth = (depth * step)
                .max(depth + room - self.nearest())
                .clamp(NEAR, far);
        }
        self.nearer();
    }
    fn shift(&mut self, delta: Vector2) {
        let depth = (-self.muzzle().z - self.depth).max(0.02);
        self.offset += Vector3::new(
            delta.x * 2.0 * self.tangent * ASPECT * depth,
            -delta.y * 2.0 * self.tangent * depth,
            0.0,
        );
    }
    fn cover(&mut self, limit: Vector2, across: f32) {
        if self.box_.size == Vector3::ZERO || limit.x <= 0.0 && limit.y <= 0.0 {
            return;
        }
        let size = self.size();
        if limit.y > 0.0 && size.y > limit.y {
            let drop = (size.y - limit.y).min((0.63 - self.screen(self.muzzle()).y).max(0.0));
            self.shift(Vector2::new(0.0, drop));
        }
        for _ in 0..8 {
            let size = self.size();
            let x = if limit.x > 0.0 && size.x > limit.x {
                limit.x / size.x
            } else {
                1.0
            };
            let y = if limit.y > 0.0 && size.y > limit.y {
                limit.y / size.y
            } else {
                1.0
            };
            let ratio = x.min(y);
            if ratio >= 0.999 {
                return;
            }
            let muzzle = self.muzzle();
            self.scale *= ratio * 0.98;
            self.offset += muzzle - self.muzzle();
            if across > 0.0 {
                self.shift(Vector2::new(
                    (across - self.screen(self.muzzle()).x).max(0.0),
                    0.0,
                ));
            }
        }
    }
    fn keep(&mut self, grip: Vector3, support: Vector3, limit: Vector2) {
        let inside = |fit: &Fit| {
            [grip, support]
                .into_iter()
                .filter(|v| v.is_finite())
                .all(|p| {
                    let at = fit.screen(fit.at(p));
                    (limit.x <= 0.0 || at.x <= limit.x) && (limit.y <= 0.0 || at.y <= limit.y)
                })
        };
        if inside(self) {
            return;
        }
        let scale = self.scale;
        let offset = self.offset;
        let muzzle = self.muzzle();
        let (mut lo, mut hi) = (0.2, 1.0);
        for _ in 0..14 {
            let ratio = (lo + hi) * 0.5;
            self.scale = scale * ratio;
            self.offset = offset;
            self.offset += muzzle - self.muzzle();
            if inside(self) {
                lo = ratio;
            } else {
                hi = ratio;
            }
        }
        self.scale = scale * lo;
        self.offset = offset;
        self.offset += muzzle - self.muzzle();
    }
    fn even(&mut self, hand: Vector3, mag: f32, cover: Vector2, clear: f32) {
        let at = self.at(hand) + Vector3::BACK * self.depth;
        let ahead = -at.z;
        if mag <= 0.0 || ahead <= NEAR || self.scale >= mag * ahead || self.scale <= 0.0 {
            return;
        }
        let offset = self.offset;
        let size = self.size();
        let limit = Vector2::new(
            if cover.x > 0.0 {
                cover.x.max(size.x)
            } else {
                1.0
            },
            if cover.y > 0.0 {
                cover.y.max(size.y)
            } else {
                1.0
            },
        );
        let muzzle = self
            .screen(self.muzzle())
            .coord_min(Vector2::new(0.53, 0.53));
        let near = self.nearest().min(clear.max(NEAR));
        let (mut lo, mut hi) = (1.0, mag * ahead / self.scale);
        for _ in 0..12 {
            let ratio = (lo + hi) * 0.5;
            self.offset = offset + at / ratio - at;
            let drawn = self.size();
            let tip = self.screen(self.muzzle());
            if drawn.x <= limit.x
                && drawn.y <= limit.y
                && tip.x >= muzzle.x
                && tip.y >= muzzle.y
                && self.nearest() >= near
            {
                lo = ratio;
            } else {
                hi = ratio;
            }
        }
        self.offset = offset + at / lo - at;
    }
}

fn screen(point: Vector3, depth: f32, tangent: f32) -> Vector2 {
    let ahead = (-point.z - depth).max(0.02);
    Vector2::new(
        0.5 + 0.5 * point.x / ahead / (tangent * ASPECT),
        0.5 - 0.5 * point.y / ahead / tangent,
    )
}

fn grip(art: &Obj, box_: Aabb) -> Vector3 {
    let point = art.get("grip_socket").to::<Vector3>();
    if point.is_finite() {
        return point;
    }
    if box_.size == Vector3::ZERO {
        return Vector3::ZERO;
    }
    let up = art.get("grip_up").to::<f64>() as f32;
    let along = art.get("grip_along").to::<f64>() as f32;
    Vector3::new(
        0.,
        box_.position.y + box_.size.y * up,
        box_.position.z + box_.size.z * (1.0 - along),
    )
}

pub(super) fn sized(art: &Obj, rules: Option<Obj>, depth: f32, fov: f32, zee: bool) -> Option<Obj> {
    let id = art.get("id").to::<StringName>();
    let thrown = art.get("pose").to::<StringName>() == "thrown";
    let forward = art
        .get("model_forward")
        .to::<Vector3>()
        .normalized_or_zero();
    if !thrown
        && (if zee {
            forward.z.abs() <= 0.9999
        } else {
            !forward.approx_eq(&Vector3::FORWARD)
        })
    {
        return Some(art.clone());
    }
    let path = art.get("model_path").to::<GString>();
    if thrown && (rules.is_none() || path.is_empty()) {
        return Some(art.clone());
    }
    let specs = godot::tools::try_load::<Script>(if zee { ZEE } else { AW })
        .ok()
        .map(|script| aw_sound::table(&script, "SPECS"))
        .unwrap_or_default();
    let read = |key: &str| {
        rules.as_ref().map_or_else(
            || {
                specs
                    .get(key)
                    .and_then(|row| crate::any_dict::element(&row).get("default"))
                    .unwrap_or_default()
            },
            |rules| ads::rule(rules, &id, key),
        )
    };
    let num = |key: &str| crate::game_frame::float(&read(key)) as f32;
    let fit = !zee && !path.is_empty() && read("hip_fit").booleanize();
    let box_ = if fit || thrown {
        super::model_cache::bounds(&path.to_variant(), zee)
    } else {
        Aabb::default()
    };
    let mut out = art
        .clone()
        .try_cast::<Resource>()
        .ok()?
        .duplicate_resource_ex()
        .done_or_null()?
        .upcast::<Object>();
    if thrown {
        let extent = box_.size.x.max(box_.size.y).max(box_.size.z);
        if extent <= 0.0 {
            return Some(art.clone());
        }
        out.set("view_scale", &(num("thrown_span") / extent).to_variant());
        return Some(out);
    }
    let scale = art.get("view_scale").to::<f64>() as f32;
    let mut offset = art.get("view_offset").to::<Vector3>();
    // The raised hold keeps the authored offset; a longer eye relief does not move it.
    let aim = art.get("aim_offset").to::<Vector3>();
    let mut size = scale;
    if rules.is_some() {
        size *= num("view_scale");
        offset += Vector3::new(
            num("view_shift_x"),
            num("view_shift_y"),
            num("view_shift_z"),
        );
        if !zee {
            let old = art.get("aim_eye_relief").to::<f64>() as f32;
            let relief = num("aim_relief");
            if relief > old {
                out.set("aim_eye_relief", &relief.to_variant());
            }
        }
    }
    let rotation = art.get("view_rotation").to::<Vector3>();
    let mut reach = art.get("muzzle_distance").to::<f64>() as f32;
    if reach <= 0.0 && !path.is_empty() {
        reach = super::model_cache::distance(&path.to_variant(), forward, zee) as f32;
    }
    let bore = forward * reach + art.get("muzzle_offset").to::<Vector3>();
    let mut muzzle = bore;
    let socket = art.get("muzzle_socket").to::<Vector3>();
    if socket.is_finite() && !zee {
        muzzle = socket;
    }
    let orientation = crate::weapon_fx::aim::orientation(forward);
    let mut frame = Fit {
        offset,
        rotation,
        scale: size,
        orientation,
        depth,
        tangent: (fov.to_radians() * 0.5).tan(),
        box_,
        muzzle,
        bore,
        zero: num("hip_zero"),
        roll: rotation.z * num("hip_cant"),
        lean: num("hip_lean"),
        zeroing: if zee { orientation } else { Basis::IDENTITY },
        back: zee && forward.z > 0.0,
    };
    frame.turn();
    if fit {
        let clear = num("hip_fit_clear");
        let across = rules.as_ref().map_or_else(
            || num("hip_fit_muzzle_x"),
            |rules| ads::muzzle_x(rules, &id) as f32,
        );
        let cover = Vector2::new(num("hip_cover_w"), num("hip_cover_h"));
        let hand = grip(art, box_);
        frame.place(
            Vector3::new(
                num("hip_fit_grip_x"),
                num("hip_fit_grip_y"),
                num("hip_fit_muzzle_y"),
            ),
            clear,
            across,
        );
        frame.cover(cover, across);
        frame.keep(
            hand,
            art.get("support_grip").to(),
            Vector2::new(num("hip_grip_most_x"), num("hip_grip_most_y")),
        );
        frame.nearer();
        frame.even(hand, num("hip_mag"), cover, clear);
    }
    out.set("view_offset", &frame.offset.to_variant());
    out.set("view_rotation", &frame.rotation.to_variant());
    out.set("view_scale", &frame.scale.to_variant());
    if scale > 0.0 {
        out.set("aim_offset", &(aim * (frame.scale / scale)).to_variant());
    }
    Some(out)
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn hip_hold(art: Obj, rules: Option<Obj>, depth: f64, fov: f64, zee: bool) -> Option<Obj> {
        sized(&art, rules, depth as f32, fov as f32, zee)
    }
    /// Where a gun's firing hand closes, in the model's own space.
    #[func]
    fn hip_hand(art: Obj, bounds: Aabb) -> Vector3 {
        grip(&art, bounds)
    }
    /// A point of the hands' space on a 0..1 screen, y down, through a `fov`-degree lens.
    #[func]
    fn hip_screen(point: Vector3, fov: f64, depth: f64) -> Vector2 {
        screen(point, depth as f32, (fov as f32 * 0.5).to_radians().tan())
    }
}
