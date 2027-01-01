//! `GSSimRadar`: a HUD radar's dots from the players' own objects in one call, and a map's footprint mesh from its
//! solids. Fatal Contact's `fc_hud_radar_dots.gd` and `fc_hud_radar_map.gd` are the specification.

use crate::killview_roster::names;
use crate::roster_tick::field;
use godot::builtin::{AnyArray, VarArray};
use godot::classes::{CollisionShape3D, ConcavePolygonShape3D, ConvexPolygonShape3D, Node};
use godot::prelude::*;
use gs_sim_radar::{Body, Footprints, Radar, View};

names! {
    player_id, team, health, alive, controller, state, position, yaw, mirrored, mirror_fire_seq, mirror_weapon,
    weapons, fire_seq, arsenal, id
}

/// The radar of one viewer.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRadar {
    #[init(val = Names::new())]
    k: Names,
    radar: Radar,
    bodies: Vec<Body>,
    count: i64,
}

#[godot_api]
impl GSSimRadar {
    #[constant]
    const API: i64 = 1;

    /// The 2D MultiMesh buffer (colours and custom data) of [param players]' dots. [param view] is, in order: now, eye
    /// x, y, z, yaw, pixels per metre, half width, half height, circle, viewer id, viewer team, sided, team dots, enemy
    /// dots, always, shot time, shot fade, floor band, floor alpha, margin, the team colour's r, g, b and the enemy's, and
    /// where the fire counts wrap.
    /// [param silent] names the weapons whose use gives nobody away. [method count] says how many dots it holds.
    #[func]
    pub(crate) fn frame(
        &mut self,
        players: AnyArray,
        view: PackedFloat64Array,
        silent: PackedStringArray,
    ) -> PackedFloat32Array {
        crate::calls::hit("GSSimRadar.frame");
        self.count = 0;
        let v = view.as_slice();
        if v.len() < 27 {
            return PackedFloat32Array::new();
        }
        let view = View {
            now: v[0],
            eye: [v[1] as f32, v[2] as f32, v[3] as f32],
            yaw: v[4],
            pixels_per_metre: v[5],
            half: [v[6] as f32, v[7] as f32],
            circle: v[8] != 0.0,
            viewer_id: v[9] as i64,
            viewer_team: v[10] as i64,
            sided: v[11] != 0.0,
            team_on: v[12] != 0.0,
            enemy_on: v[13] != 0.0,
            always: v[14] != 0.0,
            shot_time: v[15],
            shot_fade: v[16],
            floor_band: v[17],
            floor_alpha: v[18],
            margin: v[19],
            team_colour: [v[20] as f32, v[21] as f32, v[22] as f32],
            enemy_colour: [v[23] as f32, v[24] as f32, v[25] as f32],
        };
        self.radar.begin(view.now, v[26] as i64);
        self.bodies.clear();
        for player in players.iter_shared() {
            if let Ok(player) = player.try_to::<Gd<Node>>()
                && let Some(body) = self.read(&player.upcast::<Object>(), &silent)
            {
                self.bodies.push(body);
            }
        }
        let (buffer, count) = self.radar.frame(&view, &self.bodies);
        self.count = count as i64;
        PackedFloat32Array::from(buffer)
    }

    /// The dots in the last [method frame]'s buffer.
    #[func]
    pub(crate) fn count(&self) -> i64 {
        crate::calls::hit("GSSimRadar.count");
        self.count
    }

    /// Forgets every shot, for a new match.
    #[func]
    pub(crate) fn clear(&mut self) {
        crate::calls::hit("GSSimRadar.clear");
        self.radar.clear();
        self.count = 0;
    }

    /// The footprint mesh of [param boxes] (position, size pairs) and of every enabled convex or concave collision
    /// shape under [param root] (null for none): [vertices, heights, fill indices, line indices].
    #[func]
    pub(crate) fn map_mesh(&self, root: Option<Gd<Node>>, boxes: PackedVector3Array) -> VarArray {
        crate::calls::hit("GSSimRadar.map_mesh");
        let mut solids = Footprints::default();
        let mut corners = [[0.0f32; 3]; 8];
        for pair in boxes.as_slice().as_chunks::<2>().0 {
            let (from, to) = (pair[0], pair[0] + pair[1]);
            for (i, c) in corners.iter_mut().enumerate() {
                *c = [
                    if i & 1 != 0 { to.x } else { from.x },
                    if i & 2 != 0 { to.y } else { from.y },
                    if i & 4 != 0 { to.z } else { from.z },
                ];
            }
            solids.add(&corners);
        }
        if let Some(root) = root {
            walk(&root, &mut solids);
        }
        let mesh = solids.mesh();
        let flat = |from: &[[f32; 2]]| {
            from.iter()
                .map(|p| Vector2::new(p[0], p[1]))
                .collect::<PackedVector2Array>()
        };
        let mut out = VarArray::new();
        out.push(&flat(&mesh.vertices).to_variant());
        out.push(&flat(&mesh.heights).to_variant());
        out.push(&PackedInt32Array::from(mesh.fill).to_variant());
        out.push(&PackedInt32Array::from(mesh.lines).to_variant());
        out
    }
}

impl GSSimRadar {
    fn read(&mut self, p: &Gd<Object>, silent: &PackedStringArray) -> Option<Body> {
        let k = &self.k;
        let id = field::<i64>(p, &k.player_id)?;
        let state = field::<Gd<Object>>(p, &k.controller)
            .and_then(|c| field::<Gd<Object>>(&c, &k.state))?;
        let at = crate::fps_state::field::<Vector3>(&state, "position")?;
        let mirrored = field::<bool>(p, &k.mirrored).unwrap_or(false);
        let fire_count = if mirrored {
            field::<i64>(p, &k.mirror_fire_seq).unwrap_or(0)
        } else {
            field::<Gd<Object>>(p, &k.weapons)
                .and_then(|rig| field::<i64>(&rig, &k.fire_seq))
                .unwrap_or(0)
        };
        let fired = self.radar.scan(id, fire_count);
        // What is in hand is only asked of those whose count moved.
        let loud = fired && {
            let held = if mirrored {
                field::<StringName>(p, &k.mirror_weapon)
            } else {
                field::<Gd<Object>>(p, &k.arsenal)
                    .and_then(|a| {
                        crate::held_slot::current_def(&a)
                            .try_to::<Gd<Object>>()
                            .ok()
                    })
                    .and_then(|def| field::<StringName>(&def, &k.id))
            };
            held.is_none_or(|w| !silent.contains(&GString::from(&w)))
        };
        Some(Body {
            id,
            team: field::<i64>(p, &k.team).unwrap_or(-1),
            pos: [at.x, at.y, at.z],
            yaw: crate::fps_state::field::<f64>(&state, "yaw").unwrap_or(0.0),
            alive: field::<Gd<Object>>(p, &k.health)
                .and_then(|h| field::<bool>(&h, &k.alive))
                .unwrap_or(false),
            loud,
        })
    }
}

fn walk(node: &Gd<Node>, solids: &mut Footprints) {
    if let Ok(shape) = node.clone().try_cast::<CollisionShape3D>()
        && !shape.is_disabled()
        && let Some(res) = shape.get_shape()
    {
        let at = shape.get_global_transform();
        let world = |p: &Vector3| {
            let w = at * *p;
            [w.x, w.y, w.z]
        };
        match res.try_cast::<ConvexPolygonShape3D>() {
            Ok(convex) => {
                let points: Vec<[f32; 3]> =
                    convex.get_points().as_slice().iter().map(world).collect();
                solids.add(&points);
            }
            Err(res) => {
                if let Ok(concave) = res.try_cast::<ConcavePolygonShape3D>() {
                    for triangle in concave.get_faces().as_slice().as_chunks::<3>().0 {
                        solids.add(&[
                            world(&triangle[0]),
                            world(&triangle[1]),
                            world(&triangle[2]),
                        ]);
                    }
                }
            }
        }
    }
    for child in node.get_children().iter_shared() {
        walk(&child, solids);
    }
}
