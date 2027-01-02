//! `GSSimNpcSounds` and `GSSimNpcHeat`: GameSpice NPC AI's sound board and heat map
//! ([`gs_sim_npcai::world`]).

use std::collections::HashMap;

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_npcai::world::{Board, Channel, Grid};

use crate::names::{alive, names, read, write};
use crate::stock::Stock;

names!(KeeperKeys {
    map_id,
    adopt,
    heatmap,
    heat = "_heat",
    since_sample = "_since_sample",
    since_save = "_since_save",
    sample_every,
    save_every,
    persist,
    save,
    cell_size,
    half_life,
    capacity,
    record_all,
    traffic,
});

thread_local! {
    static KEEPER: KeeperKeys = KeeperKeys::default();
}

static HEATMAP: Stock = Stock::new("gs_npc_ai_heatmap.gd", &["record_all"]);

/// `GSNpcAiHeatKeeper.tick`: the script swaps the map and saves; a sample goes straight into the cells unless the heat
/// map's class records its own way. `at` is asked for on a sample only.
pub(crate) fn keep(
    keeper: &Gd<Object>,
    delta: f64,
    map: &StringName,
    at: impl FnOnce() -> PackedVector3Array,
    now: f64,
    director: &Variant,
) {
    KEEPER.with(|k| {
        let mut keeper = keeper.clone();
        if read::<StringName>(&keeper, &k.map_id) != *map {
            keeper.call(
                &k.adopt,
                &[map.to_variant(), now.to_variant(), director.clone()],
            );
        }
        let since_sample = read::<f64>(&keeper, &k.since_sample) + delta;
        let since_save = read::<f64>(&keeper, &k.since_save) + delta;
        let sampled = since_sample >= read::<f64>(&keeper, &k.sample_every);
        write(
            &mut keeper,
            &k.since_sample,
            if sampled { 0.0 } else { since_sample },
        );
        if sampled && let Some(mut heatmap) = alive::<Object>(&keeper, &k.heatmap) {
            let at = at();
            if HEATMAP.own(&heatmap) != 0 {
                heatmap.call(
                    &k.record_all,
                    &[k.traffic.to_variant(), at.to_variant(), now.to_variant()],
                );
            } else if let Some(mut heat) = alive::<GSSimNpcHeat>(&heatmap, &k.heat) {
                let (cell, half_life) =
                    (read(&heatmap, &k.cell_size), read(&heatmap, &k.half_life));
                let capacity = read(&heatmap, &k.capacity);
                heat.bind_mut().record_all(
                    k.traffic.clone(),
                    at,
                    now,
                    1.0,
                    cell,
                    half_life,
                    capacity,
                );
            }
        }
        let saves =
            read::<bool>(&keeper, &k.persist) && since_save >= read::<f64>(&keeper, &k.save_every);
        write(
            &mut keeper,
            &k.since_save,
            if saves { 0.0 } else { since_save },
        );
        if saves {
            keeper.call(&k.save, &[now.to_variant()]);
        }
    });
}

fn point(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn vector(p: [f32; 3]) -> Vector3 {
    Vector3::new(p[0], p[1], p[2])
}

static SOUNDS: Stock = Stock::new("gs_npc_ai_sounds.gd", &["emit"]);

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(crate) fn sound(
    sounds: &mut Gd<Object>,
    kind: i64,
    at: Vector3,
    radius: f64,
    now: f64,
    duration: f64,
    owner: StringName,
    extent: f64,
) -> i64 {
    let class = crate::stock::constant(sounds, "Sound").and_then(|v| v.try_to::<Gd<Object>>().ok());
    let Some(class) = class.filter(|_| SOUNDS.extends(sounds) && SOUNDS.own(sounds) == 0) else {
        return sounds
            .call(
                "emit",
                vslice![kind, at, radius, now, duration, owner, extent],
            )
            .to();
    };
    push_sound(
        sounds, class, kind, at, radius, now, duration, owner, extent,
    )
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn push_sound(
    sounds: &mut Gd<Object>,
    mut class: Gd<Object>,
    kind: i64,
    at: Vector3,
    radius: f64,
    now: f64,
    duration: f64,
    owner: StringName,
    extent: f64,
) -> i64 {
    let id = sounds.get("_next_id").to::<i64>();
    let Ok(mut noise) = class.call("new", &[]).try_to::<Gd<Object>>() else {
        return 0;
    };
    let radius = radius.max(0.);
    let extent = if extent < 0. { radius } else { extent };
    let ends = now + duration.max(0.);
    noise.set("id", &id.to_variant());
    noise.set("kind", &kind.to_variant());
    noise.set("position", &at.to_variant());
    noise.set("radius", &radius.to_variant());
    noise.set("extent", &extent.to_variant());
    noise.set("owner", &owner.to_variant());
    noise.set("made_at", &now.to_variant());
    noise.set("expires_at", &ends.to_variant());
    sounds.set("_next_id", &(id + 1).to_variant());
    if let Ok(mut board) = sounds.get("_board").try_to::<Gd<GSSimNpcSounds>>() {
        board
            .bind_mut()
            .add(noise.to_variant(), id, now, ends, at, radius, 128);
    }
    id
}

/// The live sounds of one `GSNpcAiSounds`, each with its script object.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcSounds {
    board: Board<Variant>,
}

#[godot_api]
impl GSSimNpcSounds {
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn emit(
        mut sounds: Gd<Object>,
        class: Gd<Object>,
        kind: i64,
        at: Vector3,
        radius: f64,
        now: f64,
        duration: f64,
        owner: StringName,
        extent: f64,
    ) -> i64 {
        crate::calls::hit("GSSimNpcSounds.emit");
        push_sound(
            &mut sounds,
            class,
            kind,
            at,
            radius,
            now,
            duration,
            owner,
            extent,
        )
    }

    /// Keeps [param sound]; expired ones go first, then the oldest over [param capacity].
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add(
        &mut self,
        sound: Variant,
        id: i64,
        now: f64,
        expires: f64,
        at: Vector3,
        radius: f64,
        capacity: i64,
    ) {
        crate::calls::hit("GSSimNpcSounds.add");
        let capacity = usize::try_from(capacity).unwrap_or(0);
        self.board
            .add(sound, id, now, expires, point(at), radius, capacity);
    }

    /// The live sounds newer than [param after] that a listener at [param at] hears.
    #[func]
    pub(crate) fn audible(&self, at: Vector3, now: f64, hearing: f64, after: i64) -> VarArray {
        crate::calls::hit("GSSimNpcSounds.audible");
        self.board
            .audible(point(at), now, hearing, after)
            .cloned()
            .collect()
    }

    #[func]
    fn all(&self) -> VarArray {
        crate::calls::hit("GSSimNpcSounds.all");
        self.board.all().cloned().collect()
    }

    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimNpcSounds.size");
        self.board.len() as i64
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimNpcSounds.clear");
        self.board.clear();
    }
}

/// The channels of one `GSNpcAiHeatmap`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcHeat {
    channels: HashMap<StringName, Channel>,
    order: Vec<StringName>,
}

impl GSSimNpcHeat {
    fn channel(&mut self, name: &StringName) -> &mut Channel {
        if !self.channels.contains_key(name) {
            self.order.push(name.clone());
        }
        self.channels.entry(name.clone()).or_default()
    }
}

#[godot_api]
impl GSSimNpcHeat {
    /// One tick of [param keeper], a `GSNpcAiHeatKeeper`, with where the players stand (Vector3s).
    #[func]
    fn keep(
        keeper: Gd<Object>,
        delta: f64,
        map: StringName,
        positions: AnyArray,
        now: f64,
        director: Variant,
    ) {
        crate::calls::hit("GSSimNpcHeat.keep");
        let at = || {
            let places = positions.iter_shared();
            places.filter_map(|p| p.try_to::<Vector3>().ok()).collect()
        };
        keep(&keeper, delta, &map, at, now, &director);
    }

    #[func]
    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        channel: StringName,
        at: Vector3,
        now: f64,
        weight: f64,
        cell: f64,
        half_life: f64,
        capacity: i64,
    ) {
        crate::calls::hit("GSSimNpcHeat.record");
        let capacity = usize::try_from(capacity).unwrap_or(0);
        let grid = Grid { cell, half_life };
        self.channel(&channel)
            .record(grid, point(at), now, weight, capacity);
    }

    /// [method record] for every point of [param at], in order.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn record_all(
        &mut self,
        channel: StringName,
        at: PackedVector3Array,
        now: f64,
        weight: f64,
        cell: f64,
        half_life: f64,
        capacity: i64,
    ) {
        crate::calls::hit("GSSimNpcHeat.record_all");
        if at.is_empty() {
            return;
        }
        let capacity = usize::try_from(capacity).unwrap_or(0);
        let held = self.channel(&channel);
        for &spot in at.as_slice() {
            held.record(Grid { cell, half_life }, point(spot), now, weight, capacity);
        }
    }

    #[func]
    fn value_at(
        &self,
        channel: StringName,
        at: Vector3,
        now: f64,
        cell: f64,
        half_life: f64,
    ) -> f64 {
        crate::calls::hit("GSSimNpcHeat.value_at");
        let grid = Grid { cell, half_life };
        self.channels
            .get(&channel)
            .map_or(0.0, |c| c.value_at(grid, point(at), now))
    }

    /// [param shape] is cell size, half life, radius and minimum.
    #[func]
    pub(crate) fn hottest(
        &self,
        channel: StringName,
        near: Vector3,
        now: f64,
        count: i64,
        shape: PackedFloat64Array,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimNpcHeat.hottest");
        let (&[cell, half_life, radius, minimum], Some(held)) =
            (shape.as_slice(), self.channels.get(&channel))
        else {
            return PackedVector3Array::new();
        };
        let grid = Grid { cell, half_life };
        let count = usize::try_from(count).unwrap_or(0);
        held.hottest(grid, point(near), radius, now, count, minimum)
            .into_iter()
            .map(vector)
            .collect()
    }

    #[func]
    pub(crate) fn flow_at(
        &self,
        channel: StringName,
        at: Vector3,
        now: f64,
        cell: f64,
        half_life: f64,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcHeat.flow_at");
        let grid = Grid { cell, half_life };
        self.channels
            .get(&channel)
            .map_or(Vector3::ZERO, |c| vector(c.flow_at(grid, point(at), now)))
    }

    #[func]
    fn cell_count(&self, channel: StringName) -> i64 {
        crate::calls::hit("GSSimNpcHeat.cell_count");
        self.channels.get(&channel).map_or(0, |c| c.len() as i64)
    }

    /// The channels in the order they were first written.
    #[func]
    fn channel_names(&self) -> Array<StringName> {
        crate::calls::hit("GSSimNpcHeat.channel_names");
        self.order.iter().cloned().collect()
    }

    /// `[x, z, weight]` per cell of [param channel], decayed to [param now].
    #[func]
    fn rows(&self, channel: StringName, now: f64, cell: f64, half_life: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimNpcHeat.rows");
        let grid = Grid { cell, half_life };
        self.channels
            .get(&channel)
            .map_or_else(PackedFloat64Array::new, |c| {
                PackedFloat64Array::from(c.rows(grid, now).as_slice())
            })
    }

    #[func]
    fn load(&mut self, channel: StringName, rows: PackedFloat64Array, now: f64) {
        crate::calls::hit("GSSimNpcHeat.load");
        self.channel(&channel).load(rows.as_slice(), now);
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimNpcHeat.clear");
        self.channels.clear();
        self.order.clear();
    }
}
