//! `GSSimFcNear`: the living players near a point or a box, off the tick's own rows, and the victims a utility grenade
//! or a fire may reach (`game/fc_grenades.gd`, `game/fc_knife_near.gd`). A superset: each caller measures who is named.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_players::zones::{Body, Zones};

use crate::fc_tick::{alive, asks, float, int, object, path, player, vec3};
use crate::player_state::GSSimPlayerState;
use crate::player_zones::named;

/// Metres added to a knife's reach (gs-weapon takes a player as 1.8 m tall whatever the avatar's hull is), and to a
/// blast's or a fire's.
const KNIFE_SPARE: f32 = 2.0;
const BLAST_SPARE: f32 = 0.5;
/// `GSUtilityZones.FIRE_HEIGHT` where that class cannot be read.
const FIRE_HEIGHT: f64 = 2.0;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcNear {}

/// The avatar's standing hull, by its cvars.
fn hull() -> Option<Body> {
    let sizes = asks::tunables()?;
    let metres = float(&sizes.get("avatar_unit_metres"));
    Some(Body {
        radius: float(&sizes.get("avatar_radius_units")) * metres,
        below: 0.0,
        height: float(&sizes.get("avatar_height_units")) * metres,
    })
}

fn push_cube(rows: &mut Vec<f32>, at: Vector3, half: f32) {
    rows.extend([at.x - half, at.y - half, at.z - half]);
    rows.extend([half * 2.0; 3]);
}

/// The living players whose hull may touch one of `rows` (six floats a box), in roster order; nobody without a table.
fn touching(table: &Variant, rows: &[f32]) -> PackedInt64Array {
    let (Ok(state), Some(body)) = (table.try_to::<Gd<GSSimPlayerState>>(), hull()) else {
        return PackedInt64Array::new();
    };
    let mut zones = Zones::default();
    zones.set(rows);
    named(&state, &zones, &body)
}

/// The players who may touch the one `area`.
pub(crate) fn in_box(table: &Variant, area: Aabb) -> PackedInt64Array {
    let (at, size) = (area.position, area.size);
    touching(table, &[at.x, at.y, at.z, size.x, size.y, size.z])
}

/// Lowest id first: whoever may stand in a burning fire or in the last blast's reach. Everybody on a tick without rows.
fn exposed(game: &mut Gd<Object>, grenades: &Gd<Object>) -> Vec<i64> {
    let table = crate::fc_tick::table(game);
    if table.is_nil() {
        let ids = crate::fc_tick::who::ids(game).try_to::<AnyArray>();
        return ids.map_or_else(
            |_| Vec::new(),
            |ids| ids.iter_shared().map(|id| int(&id)).collect(),
        );
    }
    let mut rows = Vec::new();
    let reach = float(&grenades.get("_reach"));
    if reach > 0.0 {
        let at = vec3(&grenades.get("_reach_at"));
        push_cube(&mut rows, at, reach as f32 + BLAST_SPARE);
    }
    let tall = object(grenades, "zones").map_or(FIRE_HEIGHT, |zones| {
        zones.get("FIRE_HEIGHT").try_to().unwrap_or(FIRE_HEIGHT)
    });
    let fires = object(grenades, "zones").map(|zones| zones.get("_fires"));
    if let Some(Ok(fires)) = fires.map(|fires| fires.try_to::<AnyArray>()) {
        for fire in fires.iter_shared() {
            let Ok(fire) = fire.try_to::<AnyDictionary>() else {
                continue;
            };
            let at = vec3(&fire.get("position").unwrap_or_default());
            let wide = float(&fire.get("radius").unwrap_or_default()).max(tall);
            push_cube(&mut rows, at, wide as f32 + BLAST_SPARE);
        }
    }
    let mut ids = touching(&table, &rows).to_vec();
    ids.sort_unstable();
    ids
}

/// One `GSUtilityZones` victim row.
fn victim(id: i64, feet: Vector3, eye: Variant, forward: Variant) -> VarDictionary {
    let mut row = VarDictionary::new();
    row.set("id", id);
    row.set("position", feet);
    row.set("eye", &eye);
    row.set("forward", &forward);
    row
}

/// The horde's monsters in the last blast's reach.
fn add_monsters(out: &mut VarArray, game: &Gd<Object>, grenades: &Gd<Object>) -> Option<()> {
    let reach = float(&grenades.get("_reach"));
    if reach <= 0.0 {
        return None;
    }
    let mut horde = object(game, "horde")?;
    let mut spawner = object(&horde, "spawner")?;
    let near = [grenades.get("_reach_at"), reach.to_variant()];
    let npcs = spawner.call("npcs_near", &near).try_to::<AnyArray>().ok()?;
    for npc in npcs.iter_shared() {
        let entity = int(&horde.call("entity_id_for", std::slice::from_ref(&npc)));
        let Some(mut npc) = crate::fc_tick::as_object(&npc) else {
            continue;
        };
        if entity == 0 || !npc.call("is_alive", &[]).booleanize() {
            continue;
        }
        let feet = vec3(&npc.call("position", &[]));
        let body = object(&npc, "node").and_then(|node| node.try_cast::<Node3D>().ok());
        let forward = body.map_or(Vector3::FORWARD, |b| {
            -b.get_global_transform().basis.col_c()
        });
        let up = object(&npc, "def").map_or(0.0, |def| float(&def.get("eye_height")));
        let eye = feet + Vector3::new(0.0, up as f32, 0.0);
        let row = victim(entity, feet, eye.to_variant(), forward.to_variant());
        out.push(&row.to_variant());
    }
    Some(())
}

#[godot_api]
impl GSSimFcNear {
    /// The living players who may be within [param reach] of one of the lying [param knives], lowest id first.
    #[func]
    fn near_knives(
        &self,
        table: Variant,
        knives: PackedVector3Array,
        reach: f64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimFcNear.near_knives");
        let mut rows = Vec::with_capacity(knives.len() * 6);
        for &at in knives.as_slice() {
            push_cube(&mut rows, at, reach as f32 + KNIFE_SPARE);
        }
        let mut ids = touching(&table, &rows);
        ids.as_mut_slice().sort_unstable();
        ids
    }

    /// The [code]GSUtilityZones[/code] victim rows [param grenades] offers: living players near its fires and its last
    /// blast, then the monsters near that blast.
    #[func]
    fn victims(&self, grenades: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimFcNear.victims");
        let mut out = VarArray::new();
        let Some(mut game) = object(&grenades, "game") else {
            return out;
        };
        let players = game.get("_players");
        for id in exposed(&mut game, &grenades) {
            let Some(mut who) = player(&players, id).filter(alive) else {
                continue;
            };
            let Some(state) = path(&who, &["controller", "state"]) else {
                continue;
            };
            let feet = vec3(&state.get("position"));
            let eye = crate::fc_tick::who::muzzle(&mut who);
            let aim = crate::fc_tick::who::player_aim(&who);
            let row = victim(id, feet, eye, aim.to_variant());
            out.push(&row.to_variant());
        }
        add_monsters(&mut out, &game, &grenades);
        out
    }
}
