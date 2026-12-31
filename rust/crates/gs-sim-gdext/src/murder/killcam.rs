//! How Murder Mystery's final killcam reads and poses a drawn body: `GSKillcamHost` asks these once per body per
//! recorded frame, and again per body per replayed frame.

use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;

use super::body::{alive, eye_height};
use crate::game_frame::{num, obj};

type Obj = Gd<Object>;

/// The gun's id in `mm_weapon_icons.gd`.
const GUN: &str = "gun";

fn flag(o: &Obj, key: &str) -> bool {
    o.get(key).booleanize()
}

/// `MmKillPov.hash_of` of what is out: the gun if they carry it, else the blade they have drawn, else 0.
fn weapon_hash(player: &Obj) -> f64 {
    let id = if flag(player, "has_gun") {
        GString::from(GUN)
    } else if flag(player, "weapon_drawn") {
        player.get("weapon_id").stringify()
    } else {
        return 0.0;
    };
    if id.is_empty() {
        return 0.0;
    }
    (id.to_variant().call("hash", &[]).to::<i64>() & 0xFF_FFFF) as f64
}

/// `GSKillcamHost`'s body hooks, on one client.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMmKillcamBody {
    /// The client whose game's players are drawn.
    #[var]
    client: Option<Gd<Node>>,
}

impl GSSimMmKillcamBody {
    fn host(&self) -> Option<Obj> {
        self.client
            .clone()
            .filter(|client| client.is_instance_valid())
            .map(|client| client.upcast())
    }

    fn players(&self) -> Option<AnyDictionary> {
        obj(&self.host()?, "game")?.get("players").try_to().ok()
    }

    fn watch_id(&self) -> i64 {
        self.host()
            .and_then(|host| host.get("_watch_id").try_to_relaxed().ok())
            .unwrap_or(0)
    }
}

#[godot_api]
impl GSSimMmKillcamBody {
    #[func]
    fn every(&self) -> Variant {
        crate::calls::hit("GSSimMmKillcamBody.every");
        self.players().map_or_else(
            || VarArray::new().to_variant(),
            |all| all.values_array().to_variant(),
        )
    }

    /// The session a player id names: `local` is whoever this client is, `u<session>` anybody else.
    #[func]
    fn id_of(&self, player: Obj) -> i64 {
        crate::calls::hit("GSSimMmKillcamBody.id_of");
        let id = player.get("player_id").stringify().to_string();
        if id == "local" {
            return self.watch_id();
        }
        id.strip_prefix('u').unwrap_or(&id).parse().unwrap_or(0)
    }

    /// The player an id names, or null.
    #[func]
    fn player_for(&self, id: i64) -> Variant {
        crate::calls::hit("GSSimMmKillcamBody.player_for");
        if id == self.watch_id()
            && let Some(own) = self.host().and_then(|host| obj(&host, "player"))
        {
            return own.to_variant();
        }
        self.players()
            .and_then(|all| all.get(&StringName::from(&format!("u{id}")).to_variant()))
            .unwrap_or_default()
    }

    /// `[feet, yaw, pitch, alive, eye height, weapon hash]`: where the body was drawn, not where the tick put it.
    #[func]
    fn state_of(&self, mut player: Obj) -> VarArray {
        crate::calls::hit("GSSimMmKillcamBody.state_of");
        let Some(state) = obj(&player, "controller").and_then(|c| obj(&c, "state")) else {
            return VarArray::new();
        };
        let feet: Vector3 = obj(&player, "figure")
            .filter(|figure| flag(figure, "visible"))
            .unwrap_or_else(|| player.clone())
            .get("global_position")
            .to();
        let alive = alive(&mut player) && !flag(&player, "watching");
        let eye = eye_height(&mut player, &state);
        varray![
            feet,
            num(&state, "yaw"),
            num(&state, "pitch"),
            alive,
            eye,
            weapon_hash(&player)
        ]
    }

    /// Poses a player's figure at a recorded place, first putting down in [param touched] what `restore_body` needs.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn place_body(
        &self,
        mut player: Obj,
        feet: Vector3,
        yaw: f64,
        shown: bool,
        pitch: f64,
        speed: f64,
        mut touched: VarDictionary,
    ) {
        crate::calls::hit("GSSimMmKillcamBody.place_body");
        let mut drawn = obj(&player, "figure");
        if drawn.is_none() {
            if !shown {
                return;
            }
            player.call("build_figure", &[Color::WHITE.to_variant()]);
            drawn = obj(&player, "figure");
            // A figure made for the replay goes back hidden.
            touched.set(&player, &varray![false]);
        }
        let Some(mut figure) = drawn.and_then(|f| f.try_cast::<Node3D>().ok()) else {
            return;
        };
        if !touched.contains_key(&player) {
            touched.set(&player, &varray![figure.is_visible()]);
        }
        figure.set_visible(shown);
        if !shown {
            return;
        }
        figure.set_global_position(feet);
        figure.set_rotation(Vector3::new(0.0, yaw.to_radians() as f32, 0.0));
        let Some(mut person) = obj(&figure.clone().upcast(), "person") else {
            return;
        };
        figure.set("_posed", &true.to_variant());
        let motion = vdict! { "on_floor" => true, "aim" => pitch.to_radians() };
        crate::fc_client::figure::replay(&mut person, &motion, speed);
    }
}
