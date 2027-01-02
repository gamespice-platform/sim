//! Fatal Contact takes carries in m/s as a position offset this tick. Only
//! teleports go through the landing callback: arena pushes stay predicted.

use crate::map_io::GSSimMapIo;
use godot::prelude::*;

use crate::fc_tick::who;
use crate::stock::Stock;

type Obj = Gd<Object>;
static FC: Stock = Stock::new("fc_map_io.gd", &["_carry", "_move", "_damage"]);

fn lookup(fc: &Obj, id: i64) -> Option<(Obj, Obj)> {
    let mut game = fc.get("game").try_to::<Obj>().ok()?;
    let player = who::player_of(&mut game, id)?;
    Some((game, player))
}

fn carry(fc: &Obj, id: i64, speed: Vector3) {
    let Some((game, player)) = lookup(fc, id) else {
        return;
    };
    let Ok(controller) = player.get("controller").try_to::<Obj>() else {
        return;
    };
    let Ok(mut state) = controller.get("state").try_to::<Obj>() else {
        return;
    };
    let rate = game
        .get("tick_rate")
        .try_to_relaxed::<i64>()
        .unwrap_or_default();
    if rate > 0 {
        crate::map_warp::offset(&mut state, speed / (rate as f32));
    }
}

fn landing(fc: &Obj, id: i64, pose: Transform3D) {
    let Some((_, mut player)) = lookup(fc, id) else {
        return;
    };
    if !player.get("controller").is_nil() && who::living(&mut player) {
        let at = pose.origin + Vector3::UP * 0.4572;
        let yaw = pose.basis.get_euler().y.to_degrees();
        crate::map_warp::landing(&mut player, at, f64::from(yaw));
    }
}

fn damage(fc: &Obj, id: i64, amount: f64) {
    let Some((game, mut player)) = lookup(fc, id) else {
        return;
    };
    let Ok(mut combat) = game.get("combat").try_to::<Obj>() else {
        return;
    };
    if who::living(&mut player) {
        let tick = game
            .get("_tick")
            .try_to_relaxed::<i64>()
            .unwrap_or_default();
        crate::gs_combat::direct::world(&mut combat, id, amount, tick);
    }
}

pub(crate) fn callback(fc: &Obj, method: &StringName, args: &[Variant]) -> bool {
    if !FC.extends(fc) {
        return false;
    }
    let Some(id) = args.first().and_then(|v| v.try_to::<i64>().ok()) else {
        return false;
    };
    let Some(arg) = args.get(1) else {
        return false;
    };
    match method.to_string().as_str() {
        "_carry" if FC.own(fc) & 1 == 0 => {
            if let Ok(speed) = arg.try_to::<Vector3>() {
                carry(fc, id, speed);
            }
        }
        "_move" if FC.own(fc) & 2 == 0 => {
            if let Ok(pose) = arg.try_to::<Transform3D>() {
                landing(fc, id, pose);
            }
        }
        "_damage" if FC.own(fc) & 4 == 0 => {
            if let Ok(amount) = arg.try_to_relaxed::<f64>() {
                damage(fc, id, amount);
            }
        }
        _ => return false,
    }
    true
}

#[godot_api(secondary)]
impl GSSimMapIo {
    #[func]
    fn fc_carry(&self, fc: Obj, id: i64, speed: Vector3) {
        crate::calls::hit("GSSimMapIo.fc_carry");
        carry(&fc, id, speed);
    }
    #[func]
    fn fc_landing(&self, fc: Obj, id: i64, pose: Transform3D) {
        crate::calls::hit("GSSimMapIo.fc_landing");
        landing(&fc, id, pose);
    }
    #[func]
    fn fc_damage(&self, fc: Obj, id: i64, amount: f64) {
        crate::calls::hit("GSSimMapIo.fc_damage");
        damage(&fc, id, amount);
    }
}
