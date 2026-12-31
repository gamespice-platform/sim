//! What Fatal Contact's touch overlay asks its client every frame (`GSMobileControls`' callables), bound to the client
//! and the name tag rules by `fc_touch.gd`: may auto fire and aim assist act, from where, and at whom.

use super::touch::GSSimFcTouch;
use crate::fc_tick::who;
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::{Camera3D, Input, Node, Node3D, input::MouseMode};
use godot::prelude::*;

type Obj = Gd<Object>;

static CLIENT: Stock = Stock::new(
    "fc_client.gd",
    &[
        "touch_live",
        "mouse_drives_view",
        "is_roaming",
        "_watching_other",
    ],
);
const LIVE: u32 = 1;
const DRIVES: u32 = 2;
const ROAMING: u32 = 4;
const OTHER: u32 = 8;

/// Aim assist's candidates: within this many degrees of the crosshair and metres, each checked for a wall.
const ASSIST_CONE_DEG: f64 = 10.0;
const ASSIST_RANGE: f64 = 80.0;

/// The camera the client's viewport draws with.
fn camera(client: &Obj) -> Option<Gd<Camera3D>> {
    let node = client.clone().try_cast::<Node>().ok()?;
    if !node.is_inside_tree() {
        return None;
    }
    node.get_viewport()?.get_camera_3d()
}

/// Alive, playing, and the pointer is the aim. A client's own hooks still answer their part.
fn live(client: &mut Obj) -> bool {
    let own = CLIENT.own(client);
    if own & LIVE != 0 {
        return client.call("touch_live", &[]).booleanize();
    }
    if !CLIENT.extends(client) {
        return false;
    }
    let Some(mut player) = obj(client, "player") else {
        return false;
    };
    if !who::living(&mut player) {
        return false;
    }
    let drives = if own & DRIVES != 0 {
        client.call("mouse_drives_view", &[]).booleanize()
    } else {
        let forced = client.get("mouse_capture_override");
        if forced.is_nil() {
            Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
        } else {
            forced.booleanize()
        }
    };
    if !drives {
        return false;
    }
    let roaming = if own & ROAMING != 0 {
        client.call("is_roaming", &[]).booleanize()
    } else {
        super::spectator::roaming(client)
    };
    if roaming {
        return false;
    }
    !if own & OTHER != 0 {
        client.call("_watching_other", &[]).booleanize()
    } else {
        super::spectator::other(client)
    }
}

/// One question's view: the judge told who looks, the camera, the player and everybody in the game.
struct Ask {
    judge: Gd<GSSimFcTouch>,
    camera: Gd<Camera3D>,
    me: Gd<Node3D>,
    others: AnyArray,
    mask: u32,
}

fn ask(client: &Obj, rules: &Obj) -> Option<Ask> {
    let camera = camera(client)?;
    let me = obj(client, "player")?.try_cast::<Node3D>().ok()?;
    let mut others = VarArray::new();
    if let Some(game) = obj(client, "game")
        && let Ok(players) = game.get("_players").try_to::<AnyDictionary>()
    {
        for (_, player) in players.iter_shared() {
            others.push(&player);
        }
    }
    let mut judge = GSSimFcTouch::new_gd();
    let whole = |key: &str| rules.get(key).try_to::<i64>();
    judge.bind_mut().set_viewer(
        whole("viewer_id").unwrap_or(-1),
        whole("viewer_team").unwrap_or(-1),
    );
    Some(Ask {
        judge,
        camera,
        me,
        others: others.upcast_any_array(),
        mask: whole("occluder_mask").unwrap_or(0) as u32,
    })
}

#[godot_api(secondary)]
impl GSSimFcTouch {
    /// `live_fn`: whether auto fire and aim assist may act.
    #[func]
    fn live(mut client: Gd<Object>) -> bool {
        crate::calls::hit("GSSimFcTouch.live");
        live(&mut client)
    }

    /// `eye_fn`: where the view is from.
    #[func]
    fn eye(client: Gd<Object>) -> Vector3 {
        crate::calls::hit("GSSimFcTouch.eye");
        camera(&client).map_or(Vector3::ZERO, |camera| camera.get_global_position())
    }

    /// `crosshair_fn`: what the drawn camera's crosshair is on.
    #[func]
    fn crosshair(client: Gd<Object>, rules: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimFcTouch.crosshair");
        let Some(mut a) = ask(&client, &rules) else {
            return 0;
        };
        let space = a
            .camera
            .get_world_3d()
            .and_then(|world| world.get_direct_space_state());
        a.judge.bind_mut().crosshair_kind(
            a.camera.get_global_position(),
            -a.camera.get_global_basis().col_c(),
            a.me,
            a.others,
            space,
            a.mask,
        )
    }

    /// `targets_fn`: the chests aim assist may pull to.
    #[func]
    fn targets(client: Gd<Object>, rules: Gd<Object>) -> PackedVector3Array {
        crate::calls::hit("GSSimFcTouch.targets");
        let Some(mut a) = ask(&client, &rules) else {
            return PackedVector3Array::new();
        };
        let space = a
            .camera
            .get_world_3d()
            .and_then(|world| world.get_direct_space_state());
        a.judge.bind_mut().assist_targets(
            a.camera.get_global_position(),
            -a.camera.get_global_basis().col_c(),
            a.me,
            a.others,
            space,
            a.mask,
            ASSIST_CONE_DEG,
            ASSIST_RANGE,
        )
    }
}
