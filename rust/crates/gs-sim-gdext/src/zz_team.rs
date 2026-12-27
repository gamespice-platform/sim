//! `GSSimZzTeam`: what Zombie Zone's round asks of its whole team every tick (who is on a side, how many stand, who is
//! in a shelter, whom a survivor looks at), one call each over the players' dictionary (`zz_game.gd`).

use crate::names::{held, names, read, write};
use crate::sight::{GSSimSightRay, SightQuery};
use crate::zz_survivor::{is_alive, is_pinned, is_up, object, stand};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

/// `ZzPlayer.Life`.
const DOWN: i64 = 1;
const DEAD: i64 = 2;
/// How far a map's area reaches past its box, and how far above the feet a survivor is looked for.
const GROWN: f32 = 0.05;
const OFF_GROUND: f32 = 0.1;
/// Metres a reach is stretched by, to the middle of a body.
const TO_MIDDLE: f64 = 0.8;
/// Half a body's height.
const HALF: f32 = 0.9;

names!(Keys {
    watching,
    life,
    controller,
    state,
    pitch,
    yaw,
    in_end_area,
    alive,
    node
});

/// A corner of a map document's area (`ZzMapDoc.v3`).
fn corner(area: &AnyDictionary, name: &str) -> Vector3 {
    let Some(value) = area.get(&name.to_variant()) else {
        return Vector3::ZERO;
    };
    if let Ok(v) = value.try_to::<Vector3>() {
        return v;
    }
    let Ok(list) = value.try_to::<AnyArray>() else {
        return Vector3::ZERO;
    };
    let at = |i: usize| {
        let v = list.get(i).unwrap_or_default();
        v.try_to::<f64>()
            .or_else(|_| v.try_to::<i64>().map(|v| v as f64))
            .unwrap_or(0.0) as f32
    };
    if list.len() < 3 {
        return Vector3::ZERO;
    }
    Vector3::new(at(0), at(1), at(2))
}

/// The areas of one kind ("start", "end") in a map's document, as low and high corners.
fn areas(doc: &AnyDictionary, kind: &str) -> Vec<(Vector3, Vector3)> {
    let of = doc
        .get("areas")
        .and_then(|areas| areas.try_to::<AnyDictionary>().ok())
        .and_then(|areas| areas.get(kind))
        .and_then(|areas| areas.try_to::<AnyArray>().ok());
    let Some(of) = of else { return Vec::new() };
    of.iter_shared()
        .filter_map(|area| area.try_to::<AnyDictionary>().ok())
        .map(|area| {
            let low = corner(&area, "min");
            let size = corner(&area, "max") - low;
            let grown = Vector3::new(GROWN, GROWN, GROWN);
            let position = low - grown;
            (position, position + (size + grown * 2.0))
        })
        .collect()
}

/// `AABB.has_point`: both faces count as inside.
fn holds(low: Vector3, high: Vector3, p: Vector3) -> bool {
    p.x >= low.x && p.y >= low.y && p.z >= low.z && p.x <= high.x && p.y <= high.y && p.z <= high.z
}

fn inside(boxes: &[(Vector3, Vector3)], feet: Vector3) -> bool {
    let p = feet + Vector3::new(0.0, OFF_GROUND, 0.0);
    boxes.iter().any(|&(low, high)| holds(low, high, p))
}

/// The players of `side`, in the dictionary's order.
fn on(players: &AnyDictionary, sides: &AnyDictionary, side: i64) -> Vec<Gd<Object>> {
    players
        .iter_shared()
        .filter(|(id, _)| {
            let of = sides.get(id).and_then(|of| of.try_to::<i64>().ok());
            of.unwrap_or(0) == side
        })
        .filter_map(|(_, player)| object(player))
        .collect()
}

fn feet(player: &Gd<Object>) -> Option<Vector3> {
    stand(player).map(|(feet, _)| feet)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzTeam {
    k: Keys,
    query: SightQuery,
    /// Whether the last `aimed_at` passed somebody by who was out of reach, and somebody behind a wall.
    #[var(no_set)]
    seen_far: bool,
    #[var(no_set)]
    blocked: bool,
}

impl GSSimZzTeam {
    fn watching(&self, player: &Gd<Object>) -> bool {
        read(player, &self.k.watching)
    }

    /// The body points of everybody alive who is not watching.
    fn bodies(&self, players: &AnyDictionary) -> impl Iterator<Item = Vector3> {
        players
            .iter_shared()
            .filter_map(|(_, player)| object(player))
            .filter(|player| is_alive(player) && !self.watching(player))
            .filter_map(|player| feet(&player))
            .map(|feet| feet + Vector3::UP * HALF)
    }

    /// `ZzPlayer.aim_direction`.
    fn aim(&self, player: &Gd<Object>) -> Option<Vector3> {
        let controller: Gd<Object> = held(player, &self.k.controller)?;
        let state: Gd<Object> = held(&controller, &self.k.state)?;
        let angle = |name| read::<f64>(&state, name).to_radians() as f32;
        let turned = Vector3::new(angle(&self.k.pitch), angle(&self.k.yaw), 0.0);
        Some(-Basis::from_euler(EulerOrder::YXZ, turned).col_c())
    }
}

#[godot_api]
impl GSSimZzTeam {
    /// The players of `side` (`sides`: player id -> side, 0 when absent), in their dictionary's order.
    #[func]
    fn on_side(&self, players: AnyDictionary, sides: AnyDictionary, side: i64) -> VarArray {
        crate::calls::hit("GSSimZzTeam.on_side");
        on(&players, &sides, side)
            .iter()
            .map(|player| player.to_variant())
            .collect()
    }

    /// Of those on `side` who are not watching: alive (x), on their feet and held by nothing (y).
    #[func]
    fn standing(&self, players: AnyDictionary, sides: AnyDictionary, side: i64) -> Vector2i {
        crate::calls::hit("GSSimZzTeam.standing");
        let mut out = Vector2i::ZERO;
        for player in on(&players, &sides, side) {
            if self.watching(&player) || !is_alive(&player) {
                continue;
            }
            out.x += 1;
            out.y += i32::from(is_up(&player) && !is_pinned(&player));
        }
        out
    }

    /// Writes `in_end_area` on everybody of `side` and answers whether somebody is on their feet and all who are stand
    /// in an "end" area of the map's document `doc`.
    #[func]
    fn all_in(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        side: i64,
        doc: AnyDictionary,
    ) -> bool {
        crate::calls::hit("GSSimZzTeam.all_in");
        let boxes = areas(&doc, "end");
        let (mut anybody, mut everyone) = (false, true);
        for mut player in on(&players, &sides, side) {
            let sheltered =
                is_alive(&player) && feet(&player).is_some_and(|feet| inside(&boxes, feet));
            write(&mut player, &self.k.in_end_area, sheltered);
            if is_up(&player) && !self.watching(&player) {
                anybody = true;
                everyone &= sheltered;
            }
        }
        anybody && everyone
    }

    /// Whether somebody of `side` on their feet is outside every "start" area of the map's document `doc`: 1 or 0, and
    /// -1 when it has none.
    #[func]
    fn left_start(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        side: i64,
        doc: AnyDictionary,
    ) -> i64 {
        crate::calls::hit("GSSimZzTeam.left_start");
        let boxes = areas(&doc, "start");
        if boxes.is_empty() {
            return -1;
        }
        i64::from(on(&players, &sides, side).iter().any(|player| {
            is_up(player)
                && !self.watching(player)
                && feet(player).is_some_and(|feet| !inside(&boxes, feet))
        }))
    }

    /// Whether somebody of `side` on their feet is within `radius` of `at`.
    #[func]
    fn anybody_near(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        side: i64,
        at: Vector3,
        radius: f64,
    ) -> bool {
        crate::calls::hit("GSSimZzTeam.anybody_near");
        on(&players, &sides, side).iter().any(|player| {
            is_up(player)
                && feet(player).is_some_and(|feet| f64::from(feet.distance_to(at)) <= radius)
        })
    }

    /// The body points of everybody alive who is not watching, for the map's triggers.
    #[func]
    fn points(&self, players: AnyDictionary) -> PackedVector3Array {
        crate::calls::hit("GSSimZzTeam.points");
        self.bodies(&players).collect()
    }

    /// Whether one of `points` is in `zone`.
    #[func]
    fn anybody_in(&self, players: AnyDictionary, zone: Aabb) -> bool {
        crate::calls::hit("GSSimZzTeam.anybody_in");
        let high = zone.position + zone.size;
        self.bodies(&players)
            .any(|point| holds(zone.position, high, point))
    }

    /// Where whoever stands in `zone` is, the one nearest its centre: a player's body or one of `npcs`; null for nobody.
    #[func]
    fn opener(&self, players: AnyDictionary, npcs: AnyArray, zone: Aabb) -> Variant {
        crate::calls::hit("GSSimZzTeam.opener");
        let high = zone.position + zone.size;
        let centre = zone.center();
        let crowd = npcs
            .iter_shared()
            .filter_map(object)
            .filter(|npc| read(npc, &self.k.alive))
            .filter_map(|npc| held::<Node3D>(&npc, &self.k.node))
            .map(|node| node.get_global_position());
        let mut best = None;
        let mut gap = f32::INFINITY;
        for at in self.bodies(&players).chain(crowd) {
            let apart = at.distance_to(centre);
            if holds(zone.position, high, at) && apart < gap {
                gap = apart;
                best = Some(at);
            }
        }
        best.map_or(Variant::nil(), |at| at.to_variant())
    }

    /// The nearest to `at` within `radius` metres of a game's hazard `areas` (id -> {kind, at}) of any kind but
    /// `harmless`; infinite for none.
    #[func]
    fn nearest_hazard(
        areas: AnyDictionary,
        harmless: StringName,
        at: Vector3,
        radius: f64,
    ) -> Vector3 {
        crate::calls::hit("GSSimZzTeam.nearest_hazard");
        let mut best = Vector3::INF;
        let mut gap = f64::INFINITY;
        for (_, area) in areas.iter_shared() {
            let Ok(area) = area.try_to::<AnyDictionary>() else {
                continue;
            };
            let of = |key: &str| area.get(&StringName::from(key)).unwrap_or_default();
            if of("kind") == harmless.to_variant() {
                continue;
            }
            let Ok(place) = of("at").try_to::<Vector3>() else {
                continue;
            };
            let apart = f64::from(place.distance_to(at));
            if apart <= radius && apart < gap {
                gap = apart;
                best = place;
            }
        }
        best
    }

    /// The nearest dead player of `side` to `player` within `range` metres and an arm's length, or null.
    #[func]
    fn nearest_dead(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        side: i64,
        player: Gd<Object>,
        range: f64,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimZzTeam.nearest_dead");
        let from = feet(&player)?;
        let mut gap = range + TO_MIDDLE;
        let mut best = None;
        for other in on(&players, &sides, side) {
            if other == player || read::<i64>(&other, &self.k.life) != DEAD {
                continue;
            }
            let apart =
                feet(&other).map_or(f64::INFINITY, |feet| f64::from(feet.distance_to(from)));
            if apart < gap {
                gap = apart;
                best = Some(other);
            }
        }
        best
    }

    /// Whom of `side` `player` looks at within `reach`, closer than the cosine `dot`. `down`: 0 those not on the
    /// floor, 1 those on it (at a wider angle), 2 everybody alive. `ray` is bound to the world's walls; without it
    /// `clear` (`func(from, to) -> bool`) answers. `seen_far` and `blocked` tell why nobody was found.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn aimed_at(
        mut this: Gd<Self>,
        players: AnyDictionary,
        sides: AnyDictionary,
        side: i64,
        player: Gd<Object>,
        down: i64,
        reach: f64,
        dot: f64,
        ray: Option<Gd<GSSimSightRay>>,
        clear: Callable,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimZzTeam.aimed_at");
        {
            let mut me = this.bind_mut();
            (me.seen_far, me.blocked) = (false, false);
        }
        let (mut seen_far, mut blocked) = (false, false);
        let (_, eye) = stand(&player)?;
        let aim = this.bind().aim(&player)?;
        let conf = ray.map(|ray| ray.bind().conf());
        let (watching, life) = (this.bind().k.watching.clone(), this.bind().k.life.clone());
        // Taken out, so that a hook may ask too.
        let mut query = std::mem::take(&mut this.bind_mut().query);
        let (height, wider) = if down == 1 { (0.3, 0.15) } else { (1.0, 0.0) };
        let mut best_dot = dot;
        let mut best = None;
        for other in on(&players, &sides, side) {
            if other == player || read::<bool>(&other, &watching) || !is_alive(&other) {
                continue;
            }
            if down != 2 && (read::<i64>(&other, &life) == DOWN) != (down == 1) {
                continue;
            }
            let Some(feet) = feet(&other) else { continue };
            let middle = feet + Vector3::new(0.0, height, 0.0);
            if f64::from(eye.distance_to(middle)) > reach + TO_MIDDLE {
                seen_far = true;
                continue;
            }
            let to = (middle - eye).try_normalized().unwrap_or(Vector3::ZERO);
            let d = f64::from(aim.dot(to)) + wider;
            if d <= best_dot {
                continue;
            }
            let sees = match &conf {
                Some(conf) => conf.clear_to(&mut query, eye, middle),
                None => clear
                    .call(&[eye.to_variant(), middle.to_variant()])
                    .try_to()
                    .unwrap_or(false),
            };
            if !sees {
                blocked = true;
                continue;
            }
            best_dot = d;
            best = Some(other);
        }
        let mut me = this.bind_mut();
        (me.query, me.seen_far, me.blocked) = (query, seen_far, blocked);
        best
    }
}
