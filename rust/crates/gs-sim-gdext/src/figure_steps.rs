//! `GSSimFigureSteps`: gs-player-char's `GSHumanoidFigureBatch.animate_all` hands a frame's figures here instead of
//! asking each one in script whether it is posed this frame. Every figure's counters live here from its first batch on
//! (the figure's own fields read and write them); one [method run] looks at all of them from the cameras, sets their
//! shadows and draw ranges, and returns only the ones to pose, to lift or to give another body.

use std::collections::HashMap;

use godot::builtin::AnyArray;
use godot::classes::camera_3d::{KeepAspect, ProjectionType};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{Camera3D, Engine, MeshInstance3D};
use godot::obj::{InstanceId, Singleton};
use godot::prelude::*;
use gs_sim_figure::steps::{Entry, Eye, Look, Place, Row, Tune, look};
use gs_sim_math::Vec3 as V3;

/// One figure: its node, its drawn mesh and its counters.
struct Figure {
    id: InstanceId,
    mesh: Option<InstanceId>,
    row: Row,
}

/// The camera of one viewport on one process frame.
struct View {
    frame: u64,
    viewport: InstanceId,
    camera: Option<InstanceId>,
    eye: Option<Eye>,
}

/// Every batched figure, by the slot [method join] gave each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigureSteps {
    figures: Vec<Figure>,
    slots: HashMap<InstanceId, usize>,
    tune: Tune,
    view: Option<View>,
    due: Vec<(usize, usize)>,
    lifts: Vec<(usize, usize)>,
    details: Vec<(usize, i64)>,
    eyes: Vec<Eye>,
    out: Vec<f64>,
}

#[godot_api]
impl GSSimFigureSteps {
    /// Puts [param figure] on the list with its counters as the script left them ([method write]'s fields in order) and
    /// returns its slot. A freed figure's slot is given out again.
    #[func]
    fn join(&mut self, figure: Gd<Node3D>, counters: PackedFloat64Array, lift_at: Vector3) -> i32 {
        crate::calls::hit("GSSimFigureSteps.join");
        let id = figure.instance_id();
        let mut row = Row::default();
        row.lift_at = v3(lift_at);
        for (field, value) in counters.as_slice().iter().enumerate() {
            set(&mut row, field, *value);
        }
        let made = Figure {
            id,
            mesh: None,
            row,
        };
        let dead = |f: &Figure| Gd::<Node3D>::try_from_instance_id(f.id).is_err();
        let slot = match self.slots.get(&id) {
            Some(slot) => *slot,
            None => self
                .figures
                .iter()
                .position(dead)
                .unwrap_or(self.figures.len()),
        };
        if slot == self.figures.len() {
            self.figures.push(made);
        } else {
            self.slots.remove(&self.figures[slot].id);
            self.figures[slot] = made;
        }
        self.slots.insert(id, slot);
        slot as i32
    }

    /// The body in [param slot]: the mesh drawn, how many bodies it swaps between by distance, whether it has clips to
    /// step, and its height in metres. Told whenever the figure is built or cleared.
    #[func]
    fn body(
        &mut self,
        slot: i32,
        mesh: Option<Gd<MeshInstance3D>>,
        details: i64,
        posed: bool,
        height: f64,
    ) {
        crate::calls::hit("GSSimFigureSteps.body");
        if let Some(figure) = self.figure(slot) {
            figure.mesh = mesh.map(|m| m.instance_id());
            figure.row.details = details;
            figure.row.posed = posed;
            figure.row.height = height;
        }
    }

    /// Whether the figure in [param slot] is drawn at the eye: near and in view while shown, by no camera test.
    #[func]
    fn set_at_eye(&mut self, slot: i32, on: bool) {
        crate::calls::hit("GSSimFigureSteps.set_at_eye");
        if let Some(figure) = self.figure(slot) {
            figure.row.at_eye = on;
        }
    }

    /// The figure in [param slot] looked for the floor under [param at].
    #[func]
    fn settle(&mut self, slot: i32, at: Vector3) {
        crate::calls::hit("GSSimFigureSteps.settle");
        if let Some(figure) = self.figure(slot) {
            figure.row.lift_at = v3(at);
        }
    }

    /// `GSHumanoidFigure`'s static ranges and steps, told when one changed.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn tune(
        &mut self,
        shadow_range: f64,
        draw_range: f64,
        lift_range: f64,
        near: f64,
        far: f64,
        offscreen_step: i64,
        unseen_step: i64,
        lazy_unseen: bool,
        lod_bias: f64,
    ) {
        crate::calls::hit("GSSimFigureSteps.tune");
        self.tune = Tune {
            shadow_range,
            draw_range,
            lift_range,
            near,
            far,
            offscreen_step: offscreen_step.max(1),
            unseen_step: unseen_step.max(1),
            lazy_unseen,
            lod_bias,
        };
    }

    /// Forgets the frame's camera: it moved after a figure was stepped.
    #[func]
    fn forget_camera(&mut self) {
        crate::calls::hit("GSSimFigureSteps.forget_camera");
        self.view = None;
    }

    /// One counter of the figure in [param slot]: 0 frame, 1 anim step, 2 owed seconds, 3 drawn, 4 distance, 5 seen,
    /// 6 detail, 7 foregrip age, 8 foregrip stale.
    #[func]
    fn read(&mut self, slot: i32, field: i32) -> f64 {
        crate::calls::hit("GSSimFigureSteps.read");
        self.figure(slot).map_or(0.0, |f| get(&f.row, field))
    }

    /// Writes the counter [method read] reads.
    #[func]
    fn write(&mut self, slot: i32, field: i32, value: f64) {
        crate::calls::hit("GSSimFigureSteps.write");
        if let (Some(figure), Ok(field)) = (self.figure(slot), usize::try_from(field)) {
            set(&mut figure.row, field, value);
        }
    }

    /// The posed figure in [param slot] ended its step: its foregrip is a step older.
    #[func]
    fn shut(&mut self, slot: i32) {
        crate::calls::hit("GSSimFigureSteps.shut");
        if let Some(figure) = self.figure(slot) {
            figure.row.shut();
        }
    }

    /// Whether the figure in [param slot] still holds the foregrip last handed over.
    #[func]
    fn grip_fresh(&mut self, slot: i32) -> bool {
        crate::calls::hit("GSSimFigureSteps.grip_fresh");
        self.figure(slot).is_some_and(|f| f.row.grip_fresh())
    }

    /// Counts the first [param count] of [param figures], each at its entry of [param speeds] over its entry of
    /// [param deltas]. [param lods] are the distances a body is swapped past, [param watchers] the instance ids of
    /// further cameras. Returns the numbers of due, lifted and swapped figures, then a row for each: due
    /// (entry, owed seconds, last speed, seen, distance), lifted (entry), swapped (entry, level). When some figures
    /// have no slot nothing is counted: it returns -1 and their entries, to [method join] and call again.
    #[func]
    fn run(
        &mut self,
        figures: AnyArray,
        speeds: PackedFloat64Array,
        deltas: PackedFloat64Array,
        count: i64,
        lods: PackedFloat32Array,
        watchers: PackedInt64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFigureSteps.run");
        let n = usize::try_from(count).unwrap_or(0);
        let n = n.min(figures.len()).min(speeds.len()).min(deltas.len());
        let mut nodes = Vec::with_capacity(n);
        self.out.clear();
        for entry in 0..n {
            let Ok(node) = figures.at(entry).try_to::<Gd<Node3D>>() else {
                nodes.push(None);
                continue;
            };
            let slot = self.slots.get(&node.instance_id()).copied();
            if slot.is_none() {
                self.out.push(entry as f64);
            }
            nodes.push(slot.map(|slot| (slot, node)));
        }
        if !self.out.is_empty() {
            self.out.insert(0, -1.0);
            return PackedFloat64Array::from(self.out.as_slice());
        }
        let others = watching(watchers.as_slice());
        let frame = Engine::singleton().get_process_frames();
        self.due.clear();
        self.lifts.clear();
        self.details.clear();
        for (entry, found) in nodes.iter().enumerate() {
            let Some((slot, node)) = found else {
                continue;
            };
            let slot = *slot;
            let place = node.is_inside_tree().then(|| {
                let t = node.get_global_transform();
                Place {
                    at: v3(t.origin),
                    up: v3(t.basis.col_b()),
                    shown: node.is_visible_in_tree(),
                }
            });
            let seen = self.look_at(slot, node, place.as_ref(), &others, frame);
            let told = self.figures[slot].row.count(
                Entry {
                    speed: speeds.as_slice()[entry],
                    delta: deltas.as_slice()[entry],
                },
                seen,
                place.map(|p| p.at),
                lods.as_slice(),
                self.tune.lift_range,
            );
            if told.due {
                self.due.push((slot, entry));
            }
            if told.lift {
                self.lifts.push((slot, entry));
            }
            if let Some(level) = told.detail {
                self.details.push((entry, level));
            }
        }
        self.rows()
    }
}

impl GSSimFigureSteps {
    fn figure(&mut self, slot: i32) -> Option<&mut Figure> {
        self.figures.get_mut(usize::try_from(slot).ok()?)
    }

    /// What the cameras see of the figure in [param slot] (`step_for_distance`), its mesh told what follows from it.
    fn look_at(
        &mut self,
        slot: usize,
        node: &Gd<Node3D>,
        place: Option<&Place>,
        others: &[Watcher],
        frame: u64,
    ) -> Look {
        if !self.figures[slot].row.posed {
            return Look::BLIND;
        }
        if self.figures[slot].row.at_eye {
            return Look {
                seen: place.is_some_and(|p| p.shown),
                ..Look::BLIND
            };
        }
        let (Some(place), Some(viewport)) = (place, node.get_viewport()) else {
            return Look::BLIND;
        };
        let id = viewport.instance_id();
        if self
            .view
            .as_ref()
            .is_none_or(|v| v.frame != frame || v.viewport != id)
        {
            let camera = viewport.get_camera_3d();
            self.view = Some(View {
                frame,
                viewport: id,
                camera: camera.as_ref().map(|c| c.instance_id()),
                eye: camera.as_ref().map(eye_of),
            });
        }
        let Some((camera, eye)) = self.view.as_ref().and_then(|v| Some((v.camera?, v.eye?))) else {
            return Look::BLIND;
        };
        self.eyes.clear();
        self.eyes
            .extend(others.iter().filter(|w| w.id != camera).map(|w| w.eye));
        let figure = &self.figures[slot];
        let found = look(&self.tune, &eye, &self.eyes, place, figure.row.height);
        if let Some(mesh) = figure.mesh {
            draw(mesh, &self.tune, found.shadowed);
        }
        found
    }

    /// The lists of this run as [method run] returns them; every figure on them is off them again.
    fn rows(&mut self) -> PackedFloat64Array {
        self.out.push(self.due.len() as f64);
        self.out.push(self.lifts.len() as f64);
        self.out.push(self.details.len() as f64);
        for (slot, entry) in &self.due {
            let row = &mut self.figures[*slot].row;
            let owed = row.take();
            let seen = f64::from(u8::from(row.seen));
            self.out
                .extend([*entry as f64, owed, row.speed, seen, row.distance]);
        }
        for (slot, entry) in &self.lifts {
            self.figures[*slot].row.lifted();
            self.out.push(*entry as f64);
        }
        for (entry, level) in &self.details {
            self.out.extend([*entry as f64, *level as f64]);
        }
        PackedFloat64Array::from(self.out.as_slice())
    }
}

/// A camera besides the viewport's own that draws the figures.
struct Watcher {
    id: InstanceId,
    eye: Eye,
}

/// The live cameras among [param ids].
fn watching(ids: &[i64]) -> Vec<Watcher> {
    let live = |id: &i64| {
        let id = InstanceId::try_from_i64(*id)?;
        let camera = Gd::<Camera3D>::try_from_instance_id(id).ok()?;
        camera.is_inside_tree().then(|| Watcher {
            id,
            eye: eye_of(&camera),
        })
    };
    ids.iter().filter_map(live).collect()
}

/// Where [param camera] stands and how wide it sees.
fn eye_of(camera: &Gd<Camera3D>) -> Eye {
    let t = camera.get_global_transform();
    let size = camera
        .get_viewport()
        .map_or(Vector2::ONE, |v| v.get_visible_rect().size);
    let perspective = camera.get_projection() == ProjectionType::PERSPECTIVE;
    Eye::new(
        v3(t.origin),
        v3(t.basis.col_c()),
        perspective.then(|| f64::from(camera.get_fov())),
        (size.x, size.y),
        camera.get_keep_aspect_mode() == KeepAspect::HEIGHT,
    )
}

/// The shadow, draw range and level-of-detail bias of a figure's mesh, written only when they change.
fn draw(mesh: InstanceId, tune: &Tune, shadowed: bool) {
    let Ok(mut mesh) = Gd::<MeshInstance3D>::try_from_instance_id(mesh) else {
        return;
    };
    let shadow = if shadowed {
        ShadowCastingSetting::ON
    } else {
        ShadowCastingSetting::OFF
    };
    let now = mesh.get_cast_shadows_setting();
    if now != ShadowCastingSetting::SHADOWS_ONLY && now != shadow {
        mesh.set_cast_shadows_setting(shadow);
    }
    if mesh.get_visibility_range_end() != tune.draw_range as f32 {
        mesh.set_visibility_range_end(tune.draw_range as f32);
    }
    if mesh.get_lod_bias() != tune.lod_bias as f32 {
        mesh.set_lod_bias(tune.lod_bias as f32);
    }
}

/// The counters by [method GSSimFigureSteps.read]'s numbers.
fn get(row: &Row, field: i32) -> f64 {
    let flag = |on: bool| f64::from(u8::from(on));
    match field {
        0 => row.frame as f64,
        1 => row.step as f64,
        2 => row.owed,
        3 => flag(row.drawn),
        4 => row.distance,
        5 => flag(row.seen),
        6 => row.detail as f64,
        7 => row.grip_age as f64,
        8 => flag(row.grip_stale),
        _ => 0.0,
    }
}

fn set(row: &mut Row, field: usize, value: f64) {
    match field {
        0 => row.frame = value as i64,
        1 => row.step = (value as i64).max(1),
        2 => row.owed = value,
        3 => row.drawn = value != 0.0,
        4 => row.distance = value,
        5 => row.seen = value != 0.0,
        6 => row.detail = value as i64,
        7 => row.grip_age = value as i64,
        8 => row.grip_stale = value != 0.0,
        _ => {}
    }
}

fn v3(v: Vector3) -> V3 {
    V3::new(v.x, v.y, v.z)
}
