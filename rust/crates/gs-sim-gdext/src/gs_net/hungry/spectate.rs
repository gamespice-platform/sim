//! What gs-spectate asks Hungario about its players, and the spectator host's turn of the world tick.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{AnyArray, AnyDictionary, Obj, client, flag, monster, obj};
use crate::{spectate_camera::host::controls, stock::Stock};
use godot::prelude::*;

static HOST: Stock = Stock::new(
    "hungry_spectate.gd",
    &[
        "tick",
        "_current_tick",
        "advance_live",
        "_participants",
        "_team_of",
        "_is_alive",
        "_pose_of",
    ],
);

pub(super) fn tick(host: &mut Obj, tick: i64, delta: f64) {
    let own = HOST.own(host);
    if own & 1 != 0 {
        host.call("tick", vslice![delta]);
    } else if own & 6 != 0 {
        controls::live(host);
    } else {
        controls::step_host(host, tick);
    }
}

/// The side number gs-spectate knows `key` by: 0 is no team.
fn team(world: &Obj, key: &GString) -> i64 {
    static STACK: Stock = Stock::new("hungry_player_stack.gd", &["team_index_of"]);
    static ROSTER: Stock = Stock::new("gs_team_roster.gd", &["team_of"]);
    static SET: Stock = Stock::new(
        "gs_team_set.gd",
        &["is_playing", "playing_ids", "playing_teams"],
    );
    let Some(mut stack) = obj(world, "player_stack") else {
        return 0;
    };
    let Some((roster, set)) =
        obj(&stack, "teams").and_then(|roster| Some((roster.clone(), obj(&roster, "teams")?)))
    else {
        return 0;
    };
    if STACK.own(&stack) != 0 || ROSTER.own(&roster) != 0 || SET.own(&set) != 0 {
        return stack.call("team_index_of", vslice![*key]).to();
    }
    let Some(side) = roster
        .get("_team_of")
        .to::<AnyDictionary>()
        .get(key)
        .filter(|side| !side.stringify().is_empty())
    else {
        return 0;
    };
    set.get("teams")
        .to::<AnyArray>()
        .iter_shared()
        .filter_map(|team| team.try_to::<Obj>().ok())
        .filter(|team| flag(team, "playing"))
        .position(|team| team.get("id") == side)
        .map_or(0, |at| at as i64 + 1)
}

/// The host's answers. The host keeps it: a [`Callable`] holds no reference.
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimHungrySpectate {
    world: Option<Obj>,
    base: Base<RefCounted>,
}

impl GSSimHungrySpectate {
    fn world(&self) -> Option<Obj> {
        self.world.clone().filter(|world| world.is_instance_valid())
    }
    fn living(&self, key: &GString) -> Option<Obj> {
        monster(&self.world()?, key.to_int()).filter(|monster| flag(monster, "alive"))
    }
}

#[godot_api]
impl GSSimHungrySpectate {
    /// Points the manager of `host` here for every question the host's own class does not answer.
    #[func]
    fn answer_for(host: Obj, world: Obj) -> Option<Gd<Self>> {
        let mut manager = obj(&host, "manager")?;
        let answers = Gd::<Self>::from_init_fn(|base| Self {
            world: Some(world),
            base,
        });
        let own = HOST.own(&host);
        for (bit, field, method) in [
            (8, "participants_fn", "participants"),
            (16, "team_fn", "team_of"),
            (32, "alive_fn", "is_alive"),
            (64, "pose_fn", "pose_of"),
        ] {
            if own & bit == 0 {
                manager.set(field, &answers.callable(method).to_variant());
            }
        }
        Some(answers)
    }

    /// Everybody in the world, by number.
    #[func]
    fn participants(&self) -> PackedStringArray {
        let Some(world) = self.world() else {
            return PackedStringArray::new();
        };
        let mut ids: Vec<i64> = world
            .get("_monsters")
            .to::<AnyDictionary>()
            .keys_shared()
            .filter_map(|id| id.try_to().ok())
            .collect();
        ids.sort_unstable();
        ids.iter()
            .map(|id| GString::from(&id.to_string()))
            .collect()
    }

    #[func]
    fn team_of(&self, key: GString) -> i64 {
        self.world().map_or(0, |world| team(&world, &key))
    }

    #[func]
    fn is_alive(&self, key: GString) -> bool {
        self.living(&key).is_some()
    }

    /// The centroid rather than a piece: after a burst the pieces are most of a screen apart.
    #[func]
    fn pose_of(&self, key: GString) -> Transform3D {
        self.living(&key).map_or(Transform3D::IDENTITY, |monster| {
            let at = client::centre(&monster);
            Transform3D::new(Basis::IDENTITY, Vector3::new(at.x, 0., at.y))
        })
    }
}
