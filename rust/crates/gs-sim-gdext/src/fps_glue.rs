//! The per-tick bookkeeping of the first-person motor's scripts (`GSSimFpsSettle`).

use crate::roster_tick::{Names, add, vec3};
use crate::roster_tick_end::count;
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static MOTOR: Stock = Stock::new(
    "gs_fps_motor.gd",
    &[
        "_surface_id_for",
        "_resolve_surface",
        "_settle_surface",
        "_ground_node",
    ],
);
static SURFACES: Stock = Stock::new("gs_fps_surface_set.gd", &["get_surface", "_build"]);
thread_local! {static KEYS:Names = Names::new();}

static RESOLVER: Stock = Stock::new("gs_fps_controller.gd", &["_resolve_surface_id"]);
/// The most colliders a controller remembers; past it all are asked again.
const SURFACES_KEPT: usize = 512;

/// `GSFpsSurfaceSet.resolve_from_node`: the node's metadata, its first group with the prefix, or its parent's metadata.
fn surface_of(node: &Gd<Node>, metadata: &StringName, prefix: &str) -> StringName {
    let marked = |node: &Gd<Node>| {
        node.has_meta(metadata)
            .then(|| StringName::from(&node.get_meta(metadata).stringify()))
    };
    marked(node)
        .or_else(|| {
            if prefix.is_empty() {
                return None;
            }
            node.get_groups().iter_shared().find_map(|group| {
                let group = group.to_string();
                group.strip_prefix(prefix).map(StringName::from)
            })
        })
        .or_else(|| marked(&node.get_parent()?))
        .unwrap_or_default()
}

/// `GSFpsController._resolve_surface_id`: the surface of the collider with this instance id, remembered.
fn scene_surface(controller: &Obj, id: i64) -> StringName {
    let mut cache = controller.get("_surface_cache").to::<VarDictionary>();
    if let Some(known) = cache.get(id) {
        return known.try_to().unwrap_or_default();
    }
    let node = godot::obj::InstanceId::try_from_i64(id)
        .and_then(|id| Gd::<Node>::try_from_instance_id(id).ok());
    let name = node
        .zip(controller.get("surfaces").try_to::<Obj>().ok())
        .map(|(node, surfaces)| {
            let metadata = StringName::from(&surfaces.get("metadata_key").stringify());
            let prefix = surfaces.get("group_prefix").stringify().to_string();
            surface_of(&node, &metadata, &prefix)
        })
        .unwrap_or_default();
    if cache.len() > SURFACES_KEPT {
        cache.clear();
    }
    cache.set(id, &name);
    name
}

fn surface_id(m: &mut Obj, id: i64) -> StringName {
    if MOTOR.own(m) & 1 != 0 {
        return m.call("_surface_id_for", &[id.to_variant()]).to();
    }
    let resolver = m.get("surface_resolver").to::<Callable>();
    if id == 0 || !resolver.is_valid() {
        return StringName::default();
    }
    if resolver
        .method_name()
        .is_some_and(|n| n == StringName::from("_resolve_surface_id"))
        && let Some(controller) = resolver.object()
        && RESOLVER.extends(&controller)
        && RESOLVER.own(&controller) == 0
    {
        return scene_surface(&controller, id);
    }
    let name = resolver.callv(&varray![id]);
    name.try_to()
        .unwrap_or_else(|_| StringName::from(&name.stringify()))
}

fn resolve(m: &mut Obj, s: &Obj, mut surfaces: Obj) {
    if MOTOR.own(m) & 2 != 0 {
        m.call("_resolve_surface", &[s.to_variant()]);
        return;
    }
    let id = s.get("surface");
    let surface = if SURFACES.own(&surfaces) & 1 != 0 {
        surfaces.call("get_surface", &[id])
    } else {
        if !surfaces.get("_built").booleanize() {
            surfaces.call("_build", &[]);
        }
        let by_id = surfaces.get("_by_id").to::<VarDictionary>();
        by_id
            .get(&id)
            .filter(|v| !v.is_nil())
            .unwrap_or_else(|| surfaces.get("fallback"))
    };
    m.set("_surface", &surface);
}

pub(crate) fn settle(m: &mut Obj, s: &mut Obj) {
    if MOTOR.own(m) & 4 != 0 {
        m.call("_settle_surface", &[s.to_variant()]);
        return;
    }
    stock_settle(m, s);
}

fn stock_settle(m: &mut Obj, s: &mut Obj) {
    let Ok(surfaces) = m.get("surfaces").try_to::<Obj>() else {
        return;
    };
    let name = if crate::fps_state::get(s, "mode").to::<i64>() == GROUND {
        surface_id(m, crate::fps_state::get(s, "ground_id").to())
    } else {
        StringName::default()
    };
    s.set("surface", &name.to_variant());
    resolve(m, s, surfaces.clone());
    let standable = m
        .get("_surface")
        .try_to::<Obj>()
        .is_ok_and(|surface| surface.get("standable").booleanize());
    if name != StringName::default() && !standable {
        if let Ok(mut body) = m.get("body").try_to::<Obj>() {
            crate::fps_bodies::refuse(&mut body, s.get("ground_id").to());
        }
        s.set("mode", &AIR.to_variant());
        s.set("ground_normal", &Vector3::UP.to_variant());
        s.set("ground_id", &0i64.to_variant());
        s.set("surface", &StringName::default().to_variant());
        resolve(m, s, surfaces);
        m.set("_rest_valid", &false.to_variant());
    }
    m.set("_rest_surface", &s.get("surface"));
}

pub(crate) fn ground(m: &mut Obj, id: i64) -> Variant {
    if id == 0 {
        return Variant::nil();
    }
    if MOTOR.own(m) & 8 != 0 {
        return m.call("_ground_node", &[id.to_variant()]);
    }
    m.get("body").try_to::<Obj>().map_or_else(
        |_| Variant::nil(),
        |body| crate::fps_bodies::collider(&body, id),
    )
}

fn apply_position(m: &mut Obj, s: &mut Obj, row: &[f64]) -> i64 {
    s.set("position", &vec3(row, 0).to_variant());
    s.set("velocity", &vec3(row, 3).to_variant());
    s.set("ground_normal", &vec3(row, 6).to_variant());
    s.set("mode", &(row[9] as i64).to_variant());
    s.set(
        "ground_id",
        &((row[10] as i64) | (row[11] as i64) << 32).to_variant(),
    );
    flags(m, s, row)
}

fn flags(m: &mut Obj, s: &mut Obj, row: &[f64]) -> i64 {
    let flags = row[12] as i64;
    if flags & 4 != 0 {
        s.set("surface", &StringName::default().to_variant());
    }
    KEYS.with(|k| count(m, &k.tick_counts(), &row[13..20]));
    flags
}

fn counters(m: &mut Obj, row: &[f64]) {
    m.set("view_turn", &row[39].to_variant());
    KEYS.with(|k| count(m, &k.full_counts(), &row[40..45]));
}

pub(crate) fn full_settle(m: &mut Obj, s: &Obj, flags: i64) {
    KEYS.with(|k| {
        if flags & 2 != 0 {
            add(m, &k.reused_ground_ticks, 1);
        }
        if flags & 16 != 0 {
            godot_warn!("[gs_player_controller] velocity became non-finite; reset to zero");
        }
        if flags & 8 == 0 {
            return;
        }
        add(m, &k.settled_ground_ticks, 1);
        m.set("_rest_native", &false.to_variant());
        m.set("_rest_in_script", &true.to_variant());
        let valid = m.get("reuse_settled_ground").booleanize()
            && crate::fps_state::get(s, "mode").to::<i64>() == GROUND;
        m.set("_rest_valid", &valid.to_variant());
        for (target, source) in [
            ("_rest_position", "position"),
            ("_rest_velocity", "velocity"),
            ("_rest_normal", "ground_normal"),
            ("_rest_ground_id", "ground_id"),
            ("_rest_surface", "surface"),
        ] {
            m.set(target, &s.get(source));
        }
        let height = crate::fps_rows::height(m, s);
        m.set("_rest_height", &height.to_variant());
        let ground = ground(m, s.get("ground_id").to());
        m.set("_rest_ground_node", &ground);
        if let Ok(node) = ground.try_to::<Gd<Node3D>>() {
            m.set(
                "_rest_ground_xform",
                &node.get_global_transform().to_variant(),
            );
        }
    });
}

/// `GSFpsState.Mode.GROUND` and `AIR`.
const GROUND: i64 = 0;
const AIR: i64 = 1;
/// `GSFpsStateColumns.CLOCKS` and the number of clock columns.
const CLOCKS: usize = 14;
const CLOCK_COUNT: usize = 13;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFpsSettle {}

#[godot_api]
impl GSSimFpsSettle {
    #[func]
    pub(crate) fn full_tick(
        &self,
        mut motor: Obj,
        mut state: Obj,
        command: Obj,
        delta: f64,
        tun: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimFpsSettle.full_tick");
        let Ok(mut body) = motor.get("body").try_to::<Obj>() else {
            return false;
        };
        let mut row = [0.0; 55];
        crate::fps_rows::input(&mut motor, &state, &command, delta, &mut row);
        let answer = crate::fps_bodies::single(
            &mut body,
            2,
            PackedFloat64Array::from(row),
            tun,
            0,
            VarArray::new(),
        );
        if answer.len() < 45 {
            return false;
        }
        motor.set("_rest_valid", &false.to_variant());
        let flags = apply_position(&mut motor, &mut state, answer.as_slice());
        settle(&mut motor, &mut state);
        full_settle(&mut motor, &state, flags);
        counters(&mut motor, answer.as_slice());
        self.write_clocks(state, answer, 0);
        true
    }

    #[func]
    fn apply_counts(
        &self,
        mut motor: Obj,
        mut state: Obj,
        answer: PackedFloat64Array,
        offset: i64,
        resident: bool,
    ) {
        crate::calls::hit("GSSimFpsSettle.apply_counts");
        let Some(row) = answer.as_slice().get(offset as usize..) else {
            return;
        };
        if row.len() < 45 {
            return;
        }
        if resident {
            flags(&mut motor, &mut state, row);
        } else {
            let flags = flags(&mut motor, &mut state, row);
            full_settle(&mut motor, &state, flags);
        }
        counters(&mut motor, row);
    }

    #[func]
    fn settle_surface(&self, mut motor: Gd<Object>, mut state: Gd<Object>) {
        crate::calls::hit("GSSimFpsSettle.settle_surface");
        stock_settle(&mut motor, &mut state);
    }

    /// `GSFpsMotor.categorise_ground`: the body's native tick at the state's own spot, applied
    /// and its ground surface settled through the motor's methods.
    #[func]
    pub(crate) fn categorise(&self, mut motor: Gd<Object>, mut state: Gd<Object>) {
        crate::calls::hit("GSSimFpsSettle.categorise");
        /// `GSFpsState.Mode.NOCLIP`.
        const NOCLIP: i64 = 2;
        let int = |name: &str| state.get(name).try_to_relaxed::<i64>().unwrap_or_default();
        let mode = int("mode");
        if mode == NOCLIP {
            return;
        }
        motor.set("_rest_valid", &false.to_variant());
        let tun = crate::fps_rows::tick(&mut motor);
        if tun.is_empty() {
            return;
        }
        let v3 = |name: &str| state.get(name).try_to::<Vector3>().unwrap_or_default();
        let (p, v, n) = (v3("position"), v3("velocity"), v3("ground_normal"));
        let id = int("ground_id");
        let height = crate::fps_rows::height(&motor, &state);
        let row = PackedFloat64Array::from(
            &[
                p.x as f64,
                p.y as f64,
                p.z as f64,
                v.x as f64,
                v.y as f64,
                v.z as f64,
                n.x as f64,
                n.y as f64,
                n.z as f64,
                mode as f64,
                (id & 0xffff_ffff) as f64,
                (id >> 32) as f64,
                height,
                0.0,
                0.0,
                0.0,
                0.0,
            ][..],
        );
        let Ok(mut body) = motor.get("body").try_to::<Gd<Object>>() else {
            return;
        };
        let r = crate::fps_bodies::single(&mut body, 0, row, tun, 0, VarArray::new());
        if r.len() >= 23 {
            apply_position(&mut motor, &mut state, r.as_slice());
            settle(&mut motor, &mut state);
        }
    }

    /// A whole native tick's clocks and wall counters (values `o + 23..36`) into the state's
    /// column block, and its wall normal (`o + 36..39`).
    #[func]
    fn write_clocks(&self, mut state: Gd<Object>, r: PackedFloat64Array, o: i64) {
        crate::calls::hit("GSSimFpsSettle.write_clocks");
        let (r, o) = (r.as_slice(), o as usize);
        let Ok(mut f) = state.get("_f").try_to::<PackedFloat64Array>() else {
            return;
        };
        if f.len() < CLOCKS + CLOCK_COUNT || r.len() < o + 39 {
            return;
        }
        f.as_mut_slice()[CLOCKS..CLOCKS + CLOCK_COUNT]
            .copy_from_slice(&r[o + 23..o + 23 + CLOCK_COUNT]);
        state.set("_f", &f.to_variant());
        let normal = Vector3::new(r[o + 36] as f32, r[o + 37] as f32, r[o + 38] as f32);
        state.set("wall_normal", &normal.to_variant());
    }

    /// `GSFpsMotorBatch.start`: which row paths this loop takes, from the batch's switches
    /// (`native_*`, `steady_rows`) and what the library offers (`_*_ok`).
    #[func]
    pub(crate) fn batch_flags(&self, mut batch: Gd<Object>) {
        crate::calls::hit("GSSimFpsSettle.batch_flags");
        let on = |batch: &Gd<Object>, name: &str| batch.get(name).booleanize();
        let states =
            on(&batch, "_cols_ok") && on(&batch, "_states_ok") && on(&batch, "native_state");
        let finish = states && on(&batch, "_finish_ok") && on(&batch, "native_finish");
        let steady = states
            && [
                "steady_rows",
                "_crouch_ok",
                "native_crouch",
                "_fill_ok",
                "native_fill",
            ]
            .iter()
            .all(|name| on(&batch, name));
        let bodies = steady && on(&batch, "_body_ok") && on(&batch, "native_body");
        batch.set("_use_states", &states.to_variant());
        batch.set("_use_finish", &finish.to_variant());
        batch.set("_use_steady", &steady.to_variant());
        batch.set("opens_bodies", &bodies.to_variant());
    }

    /// `GSFpsBody._hit_of`: a native answer into `hit` (a new `GSFpsBody.Hit`), left a miss when
    /// `a` is empty.
    #[func]
    fn fill_hit(&self, mut hit: Gd<RefCounted>, a: PackedFloat64Array) -> Gd<RefCounted> {
        crate::calls::hit("GSSimFpsSettle.fill_hit");
        let a = a.as_slice();
        if a.len() < 10 {
            return hit;
        }
        let v3 = |i: usize| Vector3::new(a[i] as f32, a[i + 1] as f32, a[i + 2] as f32);
        hit.set("hit", &true.to_variant());
        hit.set("fraction", &a[0].to_variant());
        hit.set("normal", &v3(1).to_variant());
        hit.set("point", &v3(4).to_variant());
        hit.set("depth", &a[7].to_variant());
        let id = a[8] as i64 | ((a[9] as i64) << 32);
        hit.set("collider_id", &id.to_variant());
        hit
    }

    /// `GSFpsController._resolve_surface_id`.
    #[func]
    fn resolve_surface(controller: Gd<Object>, id: i64) -> StringName {
        crate::calls::hit("GSSimFpsSettle.resolve_surface");
        scene_surface(&controller, id)
    }

    /// `GSFpsSurfaceSet.resolve_from_node`.
    #[func]
    fn surface_of(node: Option<Gd<Node>>, metadata: StringName, prefix: GString) -> StringName {
        crate::calls::hit("GSSimFpsSettle.surface_of");
        node.map(|node| surface_of(&node, &metadata, &prefix.to_string()))
            .unwrap_or_default()
    }

    /// `GSFpsController._add_laps`: `laps` added onto `total`, phase by phase.
    #[func]
    fn add_laps(&self, mut total: PackedInt64Array, laps: PackedInt64Array) -> PackedInt64Array {
        crate::calls::hit("GSSimFpsSettle.add_laps");
        for (sum, lap) in total.as_mut_slice().iter_mut().zip(laps.as_slice()) {
            *sum += *lap;
        }
        total
    }
}
