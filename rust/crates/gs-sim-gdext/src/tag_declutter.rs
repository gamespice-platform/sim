//! `GSSimTagDeclutter`: gs-ui's `GSTagDeclutter.sweep` over its `GSHealthTag`s, `sync_screen_max` and `screen_box`
//! included. The sums are the script's, in f64, rounded where it stores them in a `Vector2` or a `Rect2`.

use godot::builtin::AnyArray;
use godot::classes::{Node3D, VisualInstance3D};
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

struct Seen {
    tag: Gd<Node3D>,
    area: Area,
    cluttered: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTagDeclutter {
    #[init(val = ["_bar", "_plate", "_bar_size", "_plate_friend", "_screen_max", "cluttered",
        "declutter", "sync_screen_max"].map(StringName::from))]
    k: [StringName; 8],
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

    /// One sweep over `tags`, as a camera of inverse `view` and projection scale `focal` sees them; without `ranked`
    /// (switched off, or no camera) every tag is shown. `screen_max` is `GSHealthTag.screen_max`.
    #[func]
    fn sweep(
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
            let area = self.area(&own, f64::from(tag.get_scale().y), local, focal, screen_max);
            let friend = field(&own, &self.k[3]).unwrap_or(false);
            let Some(area) = area else {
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
