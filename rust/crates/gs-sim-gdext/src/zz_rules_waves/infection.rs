//! Infection draws without replacement and leaves one living survivor.
//! A possessed zombie and its AI fallback both receive the nearest target.
use super::{GSSimZzWaves, Obj, obj, whole, zz_asks};
use crate::{
    stock::Stock,
    zz::{deaths, life},
    zz_survivor::feet,
    zz_tick::as_obj,
};
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;

static INFECTION: Stock = Stock::new("zz_infection.gd", &["_strike", "_on_strike", "turn"]);
static POSSESSION: Stock = Stock::new("zz_possession.gd", &["possess"]);
static PLAYER: Stock = Stock::new("zz_player.gd", &["feet"]);
static GAME: Stock = Stock::new("zz_game.gd", &["survivors"]);

fn players(game: &mut Obj) -> Vec<Obj> {
    let all = if GAME.own(game) != 0 {
        crate::zz_tick::rows(&game.call("survivors", &[]))
            .iter()
            .filter_map(as_obj)
            .collect()
    } else {
        zz_asks::survivors(game)
    };
    all.into_iter().filter(|p| whole(p, "life") != 2).collect()
}

fn position(player: &Obj) -> Vector3 {
    if PLAYER.own(player) != 0 {
        player.clone().call("feet", &[]).to()
    } else {
        feet(player)
    }
}

fn possess(possession: &mut Obj, player: &Obj, npc: &mut Obj) {
    if !POSSESSION.extends(possession) || POSSESSION.own(possession) != 0 {
        possession.call("possess", vslice![*player, *npc]);
        return;
    }
    let Some(mut brain) = obj(npc, "brain").filter(|brain| brain.has_method("_npc_driven")) else {
        return;
    };
    let Some(mut script) = crate::zz_tick::global("GSNpcDrive") else {
        return;
    };
    let Some(mut drive) = as_obj(&script.call("new", &[])) else {
        return;
    };
    let id = player.get("player_id");
    drive.set("active", &true.to_variant());
    drive.set("holder", &id);
    drive.set("move", &Vector2::ZERO.to_variant());
    drive.set("buttons", &0i64.to_variant());
    drive.set("_pressed", &0i64.to_variant());
    brain.set("drive", &drive.to_variant());
    npc.set("engaged_at", &f64::INFINITY.to_variant());
    let instance = npc.get("instance_id");
    possession.get("holds").call("set", vslice![id, instance]);
    possession.emit_signal("changed", vslice![id, instance]);
}

fn turn(infection: &mut Obj, player: &mut Obj) {
    if INFECTION.own(infection) & 4 != 0 {
        infection.call("turn", vslice![*player]);
        return;
    }
    let Some(mut game) = obj(infection, "game") else {
        return;
    };
    let at = position(player);
    life::die(
        &mut game,
        player,
        StringName::from("infection"),
        StringName::from("infected"),
        None,
    );
    let Some(mut spawner) = obj(&game, "horde").and_then(|h| obj(&h, "spawner")) else {
        return;
    };
    let Some(cfg) = obj(&game, "config") else {
        return;
    };
    let kind = StringName::from(&cfg.get("infect_kind").stringify());
    let mut spawn = |id: StringName| {
        crate::gs_npc::spawning::spawn(
            &mut spawner,
            id,
            at,
            StringName::from("infected"),
            Basis::IDENTITY,
        )
    };
    let Some(mut npc) = spawn(kind.clone()).or_else(|| {
        if kind.to_string() != "common" {
            spawn(StringName::from("common"))
        } else {
            None
        }
    }) else {
        return;
    };
    let turned_now = (whole(infection, "turned") + 1).to_variant();
    infection.set("turned", &turned_now);
    if !player.get("input_move").is_nil()
        && let Some(mut possession) = obj(&game, "possession")
    {
        possess(&mut possession, player, &mut npc);
    }
    let Some(target) = players(&mut game).into_iter().min_by(|a, b| {
        position(a)
            .distance_squared_to(at)
            .total_cmp(&position(b).distance_squared_to(at))
    }) else {
        return;
    };
    let id = target.get("player_id").to::<StringName>();
    if !id.is_empty()
        && let Some(mut brain) = obj(&npc, "brain")
        && !deaths::forced(&mut brain, &id)
    {
        brain.call("force_target", vslice![id]);
    }
}

pub(super) fn strike(infection: &mut Obj) {
    if !INFECTION.extends(infection) || INFECTION.own(infection) & 3 != 0 {
        infection.call("_strike", &[]);
        return;
    }
    let Some(mut game) = obj(infection, "game") else {
        return;
    };
    let Some(cfg) = obj(&game, "config") else {
        return;
    };
    let Ok(mut rng) = infection.get("_rng").try_to::<Gd<RandomNumberGenerator>>() else {
        return;
    };
    let mut living = players(&mut game);
    let count = whole(&cfg, "infect_count").min(living.len() as i64 - 1);
    for _ in 0..count {
        let index = rng.randi() as usize % living.len();
        turn(infection, &mut living.remove(index));
    }
    let turned = whole(infection, "turned");
    if turned > 0 {
        game.emit_signal("notice", vslice![format!("{turned} of you have turned.")]);
    }
}

#[godot_api(secondary)]
impl GSSimZzWaves {
    #[func]
    fn strike(mut infection: Obj) {
        let _entered = crate::stock::entered(&infection, "_strike");
        strike(&mut infection)
    }
    #[func]
    fn turn(mut infection: Obj, mut player: Obj) {
        let _entered = crate::stock::entered(&infection, "turn");
        turn(&mut infection, &mut player)
    }
}
