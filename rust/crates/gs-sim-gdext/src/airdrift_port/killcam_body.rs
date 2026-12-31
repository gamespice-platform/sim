//! How Airdrift's killcam reads and poses a drawn body (`airdrift_killcam_bodies.gd`): `GSKillcamHost` asks these once
//! per body per recorded tick, and again per body per replayed frame.

use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;

use crate::game_frame::{num, obj};
use crate::net_glue::flag;
use crate::stock::Stock;

type Obj = Gd<Object>;

/// Ids for players the server never numbered start here, past every entity id.
const LOCAL_ID_BASE: i64 = 1 << 40;
/// The eye's height with no motor to ask.
const EYE: f64 = 1.6;

static TABLE: Stock = Stock::new("gs_entity_table.gd", &["id_for_key", "key_for_id"]);

/// `GSKillcamHost`'s body hooks, on one game.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftKillcamBody {
    /// The game whose players are drawn.
    #[var]
    game: Option<Gd<Node>>,
    /// Who is alive, by player id; a player not named here is.
    #[var]
    alive: VarDictionary,
    local: Vec<StringName>,
}

impl GSSimAirdriftKillcamBody {
    fn child(&self, name: &str) -> Option<Obj> {
        obj(&self.game.clone()?.upcast(), name)
    }

    fn players(&self) -> Option<AnyDictionary> {
        let game: Obj = self.game.clone()?.upcast();
        game.get("players").try_to().ok()
    }
}

#[godot_api]
impl GSSimAirdriftKillcamBody {
    /// A client's entity table is empty, so a player the server never numbered gets a local id. An empty key (a world
    /// or environment killer) is nobody: 0.
    #[func]
    fn id_for(&mut self, key: StringName) -> i64 {
        crate::calls::hit("GSSimAirdriftKillcamBody.id_for");
        if key.is_empty() {
            return 0;
        }
        let id = self.child("entities").map_or(0, |mut table| {
            if !TABLE.extends(&table) || TABLE.own(&table) & 1 != 0 {
                return table.call("id_for_key", &[key.to_variant()]).to();
            }
            table
                .get("_by_key")
                .to::<AnyDictionary>()
                .get(&key.to_variant())
                .map_or(0, |id| id.to())
        });
        if id != 0 {
            return id;
        }
        let place = self.local.iter().position(|known| *known == key);
        LOCAL_ID_BASE
            + place.unwrap_or_else(|| {
                self.local.push(key);
                self.local.len() - 1
            }) as i64
    }

    #[func]
    fn id_of(&mut self, player: Obj) -> i64 {
        self.id_for(player.get("player_id").to())
    }

    #[func]
    fn every(&self) -> Variant {
        self.players()
            .map_or_else(|| VarArray::new().to_variant(), |all| all.values_array().to_variant())
    }

    /// The player an id names, or null.
    #[func]
    fn player_for(&self, id: i64) -> Variant {
        let mut key = self
            .child("entities")
            .map_or_else(StringName::default, |mut table| {
                crate::gs_entity::key_for_id(&mut table, id)
            });
        if key.is_empty() {
            let Some(known) = usize::try_from(id - LOCAL_ID_BASE)
                .ok()
                .and_then(|place| self.local.get(place))
            else {
                return Variant::nil();
            };
            key = known.clone();
        }
        self.players()
            .and_then(|all| all.get(&key.to_variant()))
            .unwrap_or_default()
    }

    /// `[feet, yaw, pitch, alive, eye height]`: where the body was drawn, not where the tick put it.
    #[func]
    fn state_of(&self, player: Obj) -> VarArray {
        crate::calls::hit("GSSimAirdriftKillcamBody.state_of");
        let Some(controller) = obj(&player, "controller") else {
            return VarArray::new();
        };
        let Some(mut state) = obj(&controller, "state") else {
            return VarArray::new();
        };
        let stood: Vector3 = state.get("position").to();
        let eye = obj(&controller, "motor")
            .and_then(|motor| crate::script_answers::eye(&motor, &state))
            .map_or(EYE, |eye| f64::from(eye.y - stood.y));
        let mut feet: Vector3 = player.get("global_position").to();
        let mut look = (num(&state, "yaw"), num(&state, "pitch"));
        if flag(&player, "has_camera") {
            if let Ok(drawn) =
                crate::rounds::render_state(controller, &StringName::from("render_state"))
                    .try_to::<Obj>()
            {
                state = drawn;
            }
            feet = state.get("position").to::<Vector3>()
                + player.get("drawn_offset").to::<Vector3>();
            look = match player.get("view_now").try_to::<Vector2>() {
                Ok(now) => (f64::from(now.x), f64::from(now.y)),
                Err(_) => (num(&state, "yaw"), num(&state, "pitch")),
            };
        }
        // The value, not the key: `set_alive` writes false for the dead.
        let alive = self
            .alive
            .get(&player.get("player_id"))
            .is_none_or(|alive| alive.booleanize());
        varray![feet, look.0, look.1, alive, eye]
    }

    /// Poses a player's rig at a recorded place, first putting down in [param touched] what `restore_body` needs.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn place_body(
        &self,
        player: Obj,
        feet: Vector3,
        yaw: f64,
        shown: bool,
        pitch: f64,
        speed: f64,
        mut touched: VarDictionary,
    ) {
        crate::calls::hit("GSSimAirdriftKillcamBody.place_body");
        let Ok(mut rig) = player.get("rig").try_to::<Gd<Node3D>>() else {
            return;
        };
        let Some(mut person) = obj(&rig.clone().upcast(), "person") else {
            return;
        };
        if !touched.contains_key(&player) {
            touched.set(
                &player,
                &varray![
                    rig.get_global_transform(),
                    rig.is_visible(),
                    &person.get("hide_head")
                ],
            );
        }
        rig.set_visible(shown);
        if !shown {
            return;
        }
        rig.set_global_position(feet);
        rig.set_global_basis(Basis::from_axis_angle(
            Vector3::UP,
            yaw.to_radians() as f32,
        ));
        person.set("hide_head", &false.to_variant());
        let motion = vdict! { "on_floor" => true, "aim" => pitch.to_radians() };
        crate::fc_client::figure::replay(&mut person, &motion, speed);
    }
}
