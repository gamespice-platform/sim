//! A fit belongs to the transport's player. The authority checks the
//! catalogue before recording it, then mirrors its own code on refusal.
use super::{Obj, flag, obj, player};
use crate::{gs_weapon::fitting, stock::Stock, zz_ticks::GSSimZzTicks};
use godot::prelude::*;
use gs_sim_snapshot::Writer;

static GAME: Stock = Stock::new("zz_game.gd", &["fit_weapon"]);
static BRIDGE: Stock = Stock::new(
    "zz_net_bridge.gd",
    &["_fit_asked", "_resync_fitting", "notice"],
);

fn constant(game: &Obj, name: &str) -> Option<Obj> {
    let mut script = game.get_script()?;
    loop {
        if let Some(value) = script.get_script_constant_map().get(name) {
            return value.try_to().ok();
        }
        script = script.get_base_script()?;
    }
}

fn base(game: &Obj, id: &StringName) -> Option<(Obj, Obj)> {
    let mut weapons = constant(game, "ZzWeapons")?;
    if crate::zz_asks::dict(&weapons, "_by_id").is_empty() {
        weapons.call("all_defs", &[]);
    }
    let def = crate::zz_asks::dict(&weapons, "_by_id")
        .get(id)?
        .try_to::<Obj>()
        .ok()?;
    let mut packs = constant(game, "ZzPacks")?;
    let cat = obj(&packs, "_attachments")
        .or_else(|| packs.call("attachment_catalogue", &[]).try_to().ok())?;
    Some((def, cat))
}

fn apply(player: &mut Obj, def: &Obj, cat: &mut Obj, fit: &Obj) -> Option<Obj> {
    let legal = fitting::validate(cat, def, fit)?;
    if !flag(&legal, "ok") {
        return Some(legal);
    }
    let id = def.get("id").to::<StringName>();
    let copy = fitting::duplicate(fit, &fit.get("_fitted").to::<VarDictionary>())?;
    let mut saved = player.get("fittings").to::<VarDictionary>();
    saved.set(&id, &copy);
    player.set("carry_dirty", &true.to_variant());
    if let Some(mut arsenal) = obj(player, "weapons").and_then(|rig| obj(&rig, "arsenal")) {
        fitting::apply_saved(&mut arsenal, &saved);
    }
    Some(legal)
}

pub(crate) fn fit(game: &mut Obj, player: &mut Obj, id: &StringName, fit: &Obj) -> Option<Obj> {
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return game
            .call("fit_weapon", vslice![*player, *id, *fit])
            .try_to()
            .ok();
    }
    let Some((def, mut cat)) = base(game, id) else {
        return fitting::error("invalid", "There is no such weapon to fit.", "");
    };
    apply(player, &def, &mut cat, fit)
}

fn refuse(bridge: &mut Obj, peer: i64, message: &GString, player: &Obj, def: &Obj, cat: &mut Obj) {
    if BRIDGE.own(bridge) & 4 != 0 {
        bridge.call("notice", vslice![peer, *message]);
    } else {
        let mut w = Writer::new();
        crate::net_bits::stream::write_text(&mut w, &message.to_string(), 256);
        super::super::signals::tell(bridge, peer, 10, &PackedByteArray::from(w.bytes));
    }
    if BRIDGE.own(bridge) & 2 != 0 {
        bridge.call("_resync_fitting", vslice![peer, *player, *def]);
        return;
    }
    let id = def.get("id").to::<StringName>();
    let code = player
        .get("fittings")
        .to::<VarDictionary>()
        .get(&id)
        .and_then(|v| v.try_to::<Obj>().ok())
        .map_or(0, |mut fit| fitting::encode(cat, def, &mut fit));
    let mut w = Writer::new();
    crate::net_bits::stream::write_text(&mut w, &id.to_string(), 64);
    w.write_varint(code.max(0));
    super::super::signals::tell(bridge, peer, 59, &PackedByteArray::from(w.bytes));
}

fn receive(bridge: &mut Obj, peer: i64, id: &StringName, code: i64) {
    let (Some(mut game), Some(mut player)) = (obj(bridge, "game"), player(bridge, peer)) else {
        return;
    };
    let Some((def, mut cat)) = base(&game, id) else {
        return;
    };
    let bits = fitting::bits(&mut cat, &def).clamp(0, 62);
    if code < 0 || code >= (1i64 << bits) {
        refuse(
            bridge,
            peer,
            &GString::from("That fitting is not one this server knows."),
            &player,
            &def,
            &mut cat,
        );
        return;
    }
    let Some(fit) = fitting::decode(&mut cat, &def, code) else {
        return;
    };
    let result = if GAME.own(&game) != 0 {
        game.call("fit_weapon", vslice![player, *id, fit])
            .try_to()
            .ok()
    } else {
        apply(&mut player, &def, &mut cat, &fit)
    };
    if let Some(result) = result
        && !flag(&result, "ok")
        && let Some(error) = obj(&result, "error")
    {
        refuse(
            bridge,
            peer,
            &error.get("message").stringify(),
            &player,
            &def,
            &mut cat,
        );
    }
}

pub(super) fn request(bridge: &mut Obj, peer: i64, id: &StringName, code: i64) {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 1 != 0 {
        bridge.call(
            "_fit_asked",
            vslice![peer, vdict! {"id"=>id,"code"=>code,"ok"=>true}],
        );
    } else {
        receive(bridge, peer, id, code)
    }
}

#[godot_api(secondary)]
impl GSSimZzTicks {
    #[func]
    fn fit_weapon(
        game: Obj,
        player: Option<Obj>,
        id: StringName,
        fitting: Option<Obj>,
    ) -> Option<Obj> {
        let (Some(mut player), Some(fit)) = (player, fitting) else {
            return fitting::error("invalid", "There is no such weapon to fit.", "");
        };
        let Some((def, mut cat)) = base(&game, &id) else {
            return fitting::error("invalid", "There is no such weapon to fit.", "");
        };
        apply(&mut player, &def, &mut cat, &fit)
    }

    #[func]
    fn fit_request(mut bridge: Obj, peer: i64, id: StringName, code: i64) {
        receive(&mut bridge, peer, &id, code)
    }
}
