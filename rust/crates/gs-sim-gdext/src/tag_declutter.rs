//! `GSSimTagDeclutter`: gs-ui's `GSTagDeclutter.sweep` over its `GSHealthTag`s, `sync_screen_max` and `screen_box`
//! included; a tag of an extended script is asked for its own box and side. The sums are the script's, in f64, rounded where it stores them in a `Vector2` or a `Rect2`.

use godot::builtin::AnyArray;
use godot::classes::{Node3D, ShaderMaterial, Tween, VisualInstance3D};
use godot::prelude::*;

use crate::any_dict::array;
use crate::roster_tick::field;

/// `GSTagDeclutter`'s constants and `GSHealthTag.PLATE_HEIGHT`.
const SLACK: f32 = 0.1;
const HOLD: f64 = 0.9;
const FRIEND_RANK: i64 = 1 << 24;
const INDEX_BITS: u32 = 10;
const PLATE_HEIGHT: f64 = 0.28;

/// A `Rect2` as the script holds one.
#[derive(Clone, Copy)]
struct Area {
    at: [f32; 2],
    size: [f32; 2],
}

impl Area {
    /// `Rect2.grow_individual` by `by` on every side of its axis.
    fn grown(self, by: [f32; 2]) -> Self {
        Self {
            at: [self.at[0] - by[0], self.at[1] - by[1]],
            size: [
                self.size[0] + (by[0] + by[0]),
                self.size[1] + (by[1] + by[1]),
            ],
        }
    }

    /// `Rect2.intersects`: a shared edge does not count.
    fn meets(self, other: Self) -> bool {
        (0..2).all(|k| {
            self.at[k] < other.at[k] + other.size[k] && self.at[k] + self.size[k] > other.at[k]
        })
    }
}

impl From<Rect2> for Area {
    fn from(r: Rect2) -> Self {
        Self {
            at: [r.position.x, r.position.y],
            size: [r.size.x, r.size.y],
        }
    }
}

impl From<Area> for Rect2 {
    fn from(a: Area) -> Self {
        Self::new(
            Vector2::new(a.at[0], a.at[1]),
            Vector2::new(a.size[0], a.size[1]),
        )
    }
}

struct Seen {
    tag: Gd<Node3D>,
    area: Area,
    cluttered: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTagDeclutter {
    #[init(val = ["_bar", "_plate", "_bar_size", "_plate_friend", "_screen_max", "cluttered",
        "declutter", "sync_screen_max", "screen_box", "is_friend"].map(StringName::from))]
    k: [StringName; 10],
    seen: Vec<Option<Seen>>,
    order: Vec<i64>,
    kept: Vec<Area>,
}

impl GSSimTagDeclutter {
    /// `GSHealthTag.screen_box`.
    fn area(
        &self,
        tag: &Gd<Object>,
        scale: f64,
        local: Vector3,
        focal: f64,
        screen_max: f64,
    ) -> Option<Area> {
        let [bar, plate, bar_size, ..] = &self.k;
        let bar: Gd<VisualInstance3D> = field(tag, bar)?;
        let plate: Gd<VisualInstance3D> = field(tag, plate)?;
        let bar_size: Vector2 = field(tag, bar_size)?;
        let barred = bar.is_visible();
        let depth = (-f64::from(local.z)).max(0.01);
        let mut unit = scale * focal / depth;
        if screen_max > 0.0 {
            unit = unit.min(screen_max * 2.0 / PLATE_HEIGHT);
        }
        let mut wide = if barred { f64::from(bar_size.x) } else { 0.0 };
        let mut low = -f64::from(bar_size.y) * 0.5;
        let mut high = f64::from(bar_size.y) * 0.5;
        if plate.is_visible() {
            let size = plate.get_scale();
            let middle = f64::from(plate.get_position().y);
            wide = wide.max(f64::from(size.x));
            high = middle + f64::from(size.y) * 0.5;
            if !barred {
                low = middle - f64::from(size.y) * 0.5;
            }
        }
        Some(Area {
            at: [
                (f64::from(local.x) * focal / depth - wide * 0.5 * unit) as f32,
                (f64::from(local.y) * focal / depth + low * unit) as f32,
            ],
            size: [(wide * unit) as f32, ((high - low) * unit) as f32],
        })
    }

    /// An extended tag's box and side, through the hooks its script may override. None for a stock tag.
    fn hooked(&self, tag: &mut Gd<Node3D>, local: Vector3, focal: f64) -> Option<(Area, bool)> {
        tag.get_script()?.get_base_script()?;
        let area = tag.call(&self.k[8], &[local.to_variant(), focal.to_variant()]);
        let area = area.try_to::<Rect2>().ok()?;
        let friend = tag.call(&self.k[9], &[]).booleanize();
        Some((area.into(), friend))
    }

    fn tell(&self, seen: &mut Seen, hide: bool) {
        if seen.cluttered != hide {
            seen.tag.call(&self.k[6], &[hide.to_variant()]);
        }
    }
}

#[godot_api]
impl GSSimTagDeclutter {
    #[constant]
    const API: i64 = 1;

    /// `GSHealthTag.declutter`: fades `tag` out of the way (`hide`) or back over `seconds`, the engine running the fade;
    /// writes nothing while the tag already is as asked.
    #[func]
    fn declutter(&self, mut tag: Gd<Node3D>, hide: bool, seconds: f64) {
        crate::calls::hit("GSSimTagDeclutter.declutter");
        if bool::try_from_variant(&tag.get("cluttered")).ok() == Some(hide) {
            return;
        }
        tag.set("cluttered", &hide.to_variant());
        let goal = if hide { 0.0_f64 } else { 1.0 }.to_variant();
        if let Ok(mut old) = tag.get("_clutter_tween").try_to::<Gd<Tween>>() {
            old.kill();
            tag.set("_clutter_tween", &Variant::nil());
        }
        let own: Gd<Object> = tag.clone().upcast();
        let mut materials: Vec<Gd<ShaderMaterial>> = ["_material", "_plate_material"]
            .into_iter()
            .filter_map(|name| field(&own, &StringName::from(name)))
            .collect();
        if let Some(label) = field::<Gd<Object>>(&own, &StringName::from("_label")) {
            let surfaces = label.get("materials").try_to::<AnyArray>();
            if let Ok(surfaces) = surfaces {
                materials.extend(
                    array(surfaces)
                        .iter_shared()
                        .filter_map(|m| m.try_to::<Gd<ShaderMaterial>>().ok()),
                );
            }
        }
        if !tag.is_inside_tree() {
            for mut material in materials {
                material.set_shader_parameter("clutter", &goal);
            }
            return;
        }
        let mut tween = tag.create_tween();
        tween.set_parallel();
        for material in materials {
            tween.tween_property(&material, "shader_parameter/clutter", &goal, seconds);
        }
        tag.set("_clutter_tween", &tween.to_variant());
    }

    /// `GSHealthTag.screen_box`: what `tag` covers on a screen of projection scale `focal`, `local` being its place in
    /// the camera's space.
    #[func]
    fn box_of(&self, tag: Gd<Node3D>, local: Vector3, focal: f64, screen_max: f64) -> Rect2 {
        crate::calls::hit("GSSimTagDeclutter.box_of");
        let scale = f64::from(tag.get_scale().y);
        self.area(&tag.upcast(), scale, local, focal, screen_max)
            .map_or_else(Rect2::default, Rect2::from)
    }

    /// One sweep over `tags`, as a camera of inverse `view` and projection scale `focal` sees them; without `ranked`
    /// (switched off, or no camera) every tag is shown. `screen_max` is `GSHealthTag.screen_max`.
    #[func]
    pub(crate) fn sweep(
        &mut self,
        tags: AnyArray,
        view: Transform3D,
        focal: f64,
        ranked: bool,
        screen_max: f64,
    ) {
        crate::calls::hit("GSSimTagDeclutter.sweep");
        let tags = array(tags);
        let mut seen = std::mem::take(&mut self.seen);
        let mut order = std::mem::take(&mut self.order);
        let mut kept = std::mem::take(&mut self.kept);
        for (i, tag) in tags.iter_shared().enumerate() {
            seen.push(None);
            let Ok(mut tag) = tag.try_to::<Gd<Node3D>>() else {
                continue;
            };
            let own: Gd<Object> = tag.clone().upcast();
            if field::<f64>(&own, &self.k[4]) != Some(screen_max) {
                tag.call(&self.k[7], &[]);
            }
            let cluttered = field(&own, &self.k[5]).unwrap_or(false);
            let local = view * tag.get_global_position();
            let measured = self.hooked(&mut tag, local, focal).or_else(|| {
                let scale = f64::from(tag.get_scale().y);
                let area = self.area(&own, scale, local, focal, screen_max)?;
                Some((area, field(&own, &self.k[3]).unwrap_or(false)))
            });
            let Some((area, friend)) = measured else {
                continue;
            };
            let mut one = Seen {
                tag,
                area,
                cluttered,
            };
            if !ranked || local.z >= 0.0 {
                self.tell(&mut one, false);
                continue;
            }
            let hold = if cluttered { 1.0 } else { HOLD };
            let rank = (-f64::from(local.z) * hold * 1000.0) as i64;
            let rank = rank + if friend { FRIEND_RANK } else { 0 };
            order.push(rank << INDEX_BITS | i as i64);
            seen[i] = Some(one);
        }
        order.sort_unstable();
        for key in &order {
            let Some(one) = seen[(key & ((1 << INDEX_BITS) - 1)) as usize].as_mut() else {
                continue;
            };
            let part = if one.cluttered { SLACK } else { -SLACK };
            let tested = one.area.grown(one.area.size.map(|s| s * part * 0.5));
            let hide = kept.iter().any(|k| k.meets(tested));
            self.tell(one, hide);
            if !hide {
                kept.push(one.area);
            }
        }
        seen.clear();
        order.clear();
        kept.clear();
        (self.seen, self.order, self.kept) = (seen, order, kept);
    }
}
