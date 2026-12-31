//! Who stands where for one spawn request, and who can see a place: the director's `_context` dictionary, read once.
use godot::prelude::*;

use crate::any_dict;

type Point = [f32; 3];

pub(super) fn point(v: Vector3) -> Point {
    [v.x, v.y, v.z]
}

/// The points of an `Array`, typed or not, or of a packed array.
pub(super) fn points(v: &Variant) -> Vec<Point> {
    if let Ok(packed) = v.try_to::<PackedVector3Array>() {
        return packed.as_slice().iter().map(|v| point(*v)).collect();
    }
    let Ok(list) = v.try_to::<godot::builtin::AnyArray>() else {
        return Vec::new();
    };
    list.iter_shared()
        .filter_map(|v| v.try_to::<Vector3>().ok())
        .map(point)
        .collect()
}

pub(super) struct Scene {
    pub(super) context: VarDictionary,
    pub(super) extra: VarDictionary,
    pub(super) enemies: Vec<Point>,
    pub(super) friends: Vec<Point>,
    pub(super) tick: i64,
    pub(super) tick_rate: i64,
    /// The enemies as the game gave them, for the game's own sight test.
    raw: Variant,
    can_see: Option<Callable>,
    site_seen: Option<Callable>,
}

impl Scene {
    pub(super) fn new(context: &Variant) -> Self {
        let context = any_dict::element(context);
        let value = |key: &str| context.get(key).unwrap_or_default();
        let whole = |key: &str| value(key).try_to_relaxed::<i64>().unwrap_or(0);
        let raw = value("enemies");
        Self {
            extra: any_dict::element(&value("extra")),
            enemies: points(&raw),
            friends: points(&value("friends")),
            tick: whole("tick"),
            tick_rate: whole("tick_rate"),
            raw,
            can_see: callable(&value("can_see")),
            site_seen: callable(&value("site_seen")),
            context,
        }
    }

    /// Whether the game can answer sight questions at all.
    pub(super) fn sighted(&self) -> bool {
        self.can_see.is_some()
    }

    /// Whether an enemy sees `at`. The game's one answer for all enemies when it has one, else `can_see` of each.
    pub(super) fn seen(&self, at: Vector3) -> bool {
        self.seen_from(at, &self.enemies, || self.raw.clone())
    }

    /// Whether anyone, enemy or friend, sees `at`.
    pub(super) fn seen_by_players(&self, at: Vector3) -> bool {
        let all: Vec<Point> = self.everyone().collect();
        self.seen_from(at, &all, || {
            let list: VarArray = all.iter().map(|p| place(*p).to_variant()).collect();
            list.to_variant()
        })
    }

    pub(super) fn everyone(&self) -> impl Iterator<Item = Point> + '_ {
        self.enemies.iter().chain(&self.friends).copied()
    }

    fn seen_from(&self, at: Vector3, eyes: &[Point], raw: impl Fn() -> Variant) -> bool {
        if eyes.is_empty() {
            return false;
        }
        if let Some(whole) = &self.site_seen {
            return whole.call(&[at.to_variant(), raw()]).booleanize();
        }
        self.can_see.as_ref().is_some_and(|sees| {
            eyes.iter().any(|eye| {
                sees.call(&[place(*eye).to_variant(), at.to_variant()])
                    .booleanize()
            })
        })
    }
}

fn place(p: Point) -> Vector3 {
    Vector3::new(p[0], p[1], p[2])
}

pub(super) fn callable(v: &Variant) -> Option<Callable> {
    v.try_to::<Callable>().ok().filter(Callable::is_valid)
}
