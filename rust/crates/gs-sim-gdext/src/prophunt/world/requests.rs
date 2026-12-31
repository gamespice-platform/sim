//! Prop Hunt's reliable controls and the same disguise transition on both ends.
use super::{GSSimPhGame, Obj, flag, now, num, obj, whole};
use crate::stock::Stock;
use godot::{
    classes::{
        CapsuleShape3D, CharacterBody3D, Node3D, PhysicsRayQueryParameters3D,
        PhysicsShapeQueryParameters3D,
    },
    prelude::*,
};
static PLAYER: Stock = Stock::new(
    "ph_player.gd",
    &[
        "is_disguised",
        "apply_disguise",
        "_fit_hitboxes",
        "is_alive",
        "place_at",
    ],
);
static DISGUISE: Stock = Stock::new(
    "gs_prop_disguise.gd",
    &[
        "is_disguised",
        "standing_hull",
        "to_wire",
        "box_transform",
        "middle_height",
        "duplicate_value",
    ],
);
static GAME: Stock = Stock::new(
    "ph_game.gd",
    &[
        "turn",
        "toggle_flashlight",
        "taunt",
        "apply_disguise_wire",
        "queue_disguise",
        "queue_reveal",
        "_make_room",
        "flashlight_conf",
    ],
);
#[derive(GodotClass)]
#[class(base=CharacterBody3D,init)]
pub struct GSSimPhPlayer {
    base: Base<CharacterBody3D>,
}
fn person(game: &Obj, id: &StringName) -> Option<Obj> {
    game.get("players")
        .to::<VarDictionary>()
        .get(id)?
        .try_to()
        .ok()
}
fn alive(player: &Obj) -> bool {
    if PLAYER.own(player) & 8 != 0 {
        return player.clone().call("is_alive", &[]).booleanize();
    }
    obj(player, "health").is_none_or(|h| flag(&h, "alive"))
}
pub(crate) fn hidden(d: &Obj) -> bool {
    if DISGUISE.own(d) & 1 != 0 {
        return d.clone().call("is_disguised", &[]).booleanize();
    }
    !d.get("prop_id").to::<StringName>().is_empty()
}
pub(crate) fn disguised(player: &Obj) -> bool {
    if PLAYER.own(player) & 1 != 0 {
        return player.clone().call("is_disguised", &[]).booleanize();
    }
    obj(player, "disguise").is_some_and(|d| hidden(&d))
}
fn basis(d: &Obj, yaw: f64) -> Basis {
    let pitch = num(d, "pitch").to_radians() as f32;
    let roll = num(d, "roll").to_radians() as f32;
    Basis::from_euler(
        EulerOrder::YXZ,
        Vector3::new(pitch, yaw.to_radians() as f32, roll),
    )
}
fn standing(d: &Obj) -> Vector3 {
    let b = basis(d, 0.);
    let size = d.get("size").to::<Vector3>();
    b.col_a().abs() * size.x + b.col_b().abs() * size.y + b.col_c().abs() * size.z
}
fn hull(d: &Obj, rules: &Obj) -> Vector2 {
    if DISGUISE.own(d) & 2 != 0 {
        return d.clone().call("standing_hull", vslice![rules]).to();
    }
    let size = standing(d);
    let radius = (size.x.min(size.z) * 0.5).clamp(
        num(rules, "hull_min_radius") as f32,
        num(rules, "hull_max_radius") as f32,
    );
    let height = size.y.clamp(
        num(rules, "hull_min_height") as f32,
        num(rules, "hull_max_height") as f32,
    );
    Vector2::new(radius, height.max(radius * 2.))
}
pub(crate) fn wire(d: &Obj) -> VarDictionary {
    if DISGUISE.own(d) & 4 != 0 {
        return d.clone().call("to_wire", &[]).to();
    }
    let size = d.get("size").to::<Vector3>();
    vdict! {"p"=>d.get("prop_id").stringify(),"s"=>varray![size.x,size.y,size.z],"y"=>num(d,"yaw"),"t"=>num(d,"pitch"),"r"=>num(d,"roll"),"l"=>flag(d,"locked")}
}
fn from_wire(game: &Obj, wire: &VarDictionary) -> Option<Obj> {
    let mut d = obj(game, "_disguise_type")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    let key = wire
        .get("p")
        .map_or_else(StringName::new, |v| StringName::from(&v.stringify()));
    d.set("prop_id", &key.to_variant());
    if let Some(size) = wire
        .get("s")
        .and_then(|v| v.try_to::<VarArray>().ok())
        .filter(|a| a.len() == 3)
    {
        let v = Vector3::new(size.at(0).to(), size.at(1).to(), size.at(2).to());
        d.set("size", &v.to_variant());
    }
    for (key, field) in [("y", "yaw"), ("t", "pitch"), ("r", "roll")] {
        if let Some(value) = wire.get(key) {
            d.set(field, &value);
        }
    }
    d.set(
        "locked",
        &wire.get("l").is_some_and(|v| v.booleanize()).to_variant(),
    );
    Some(d)
}
fn hitboxes(player: &mut Obj) {
    if PLAYER.own(player) & 4 != 0 {
        player.call("_fit_hitboxes", &[]);
        return;
    }
    let Some(mut hits) = obj(player, "hitboxes").filter(Gd::is_instance_valid) else {
        return;
    };
    let d = obj(player, "disguise").filter(hidden);
    for field in ["_chest_box", "_head_box"] {
        if let Some(mut body) = obj(player, field) {
            body.set("enabled", &d.is_none().to_variant());
        }
    }
    let Some(mut body) = obj(player, "_prop_box") else {
        return;
    };
    body.set("enabled", &d.is_some().to_variant());
    let (middle, radius) = if let Some(mut d) = d {
        let size = d.get("size").to::<Vector3>();
        let view = obj(player, "controller")
            .and_then(|c| obj(&c, "state"))
            .map_or(0., |s| num(&s, "yaw"));
        let hooks = DISGUISE.own(&d);
        let middle = if hooks & 16 != 0 {
            d.call("middle_height", &[]).to::<f64>() as f32
        } else {
            standing(&d).y * 0.5
        };
        let pose = if hooks & 8 != 0 {
            d.call("box_transform", vslice![view]).to()
        } else {
            let yaw = if flag(&d, "locked") {
                num(&d, "yaw")
            } else {
                view
            };
            Transform3D::new(basis(&d, yaw), Vector3::UP * middle)
        };
        body.set("half_extents", &(size * 0.5).to_variant());
        body.set("transform", &pose.to_variant());
        (middle, (size.length() * 0.6).max(0.5))
    } else {
        (0.9, 1.5)
    };
    hits.set("bounds_offset", &(Vector3::UP * middle).to_variant());
    hits.set("bounds_radius", &radius.to_variant());
}
fn wear(player: &mut Obj, next: Option<Obj>) {
    if PLAYER.own(player) & 2 != 0 {
        player.call("apply_disguise", vslice![next]);
        return;
    }
    let d = next.or_else(|| {
        obj(player, "_disguise_type")?
            .call("new", &[])
            .try_to()
            .ok()
    });
    player.set("disguise", &d.to_variant());
    let Some(mut t) = obj(player, "controller").and_then(|c| obj(&c, "tunables")) else {
        return;
    };
    let (radius, height, crouch, step, can_crouch) =
        if let Some((d, rules)) = d.filter(hidden).zip(obj(player, "rules")) {
            let h = hull(&d, &rules);
            (h.x, h.y, h.y, (h.y * 0.45).min(0.4), false)
        } else {
            (0.35, 1.8, 0.95, 0.4, true)
        };
    for (field, value) in [
        ("radius", radius),
        ("stand_height", height),
        ("crouch_height", crouch),
        ("step_height", step),
    ] {
        t.set(field, &value.to_variant());
    }
    t.set("can_crouch", &can_crouch.to_variant());
    hitboxes(player);
}
pub(crate) fn apply(game: &mut Obj, id: &StringName, wire: VarDictionary) {
    if GAME.own(game) & 8 != 0 {
        game.call("apply_disguise_wire", vslice![id, wire]);
        return;
    }
    let Some(mut player) = person(game, id) else {
        return;
    };
    wear(&mut player, from_wire(game, &wire));
    game.emit_signal("disguise_changed", vslice![id]);
}
fn room(game: &mut Obj, player: &mut Obj, d: &Obj) -> bool {
    if GAME.own(game) & 64 != 0 {
        return game.call("_make_room", vslice![player, d]).booleanize();
    }
    let (Some(mut physics), Some(controller), Some(mut space)) = (
        obj(game, "physics"),
        obj(player, "controller"),
        game.clone()
            .try_cast::<Node3D>()
            .ok()
            .and_then(|node| node.get_world_3d())
            .and_then(|world| world.get_direct_space_state()),
    ) else {
        return true;
    };
    let (Some(state), Some(rules)) = (obj(&controller, "state"), obj(game, "rules")) else {
        return false;
    };
    let height = if hidden(d) {
        hull(d, &rules)
    } else {
        Vector2::new(0.35, 1.8)
    };
    let at = state.get("position").to::<Vector3>();
    let mask = ["world", "prop"].into_iter().fold(0u32, |mask, name| {
        mask | physics
            .call("layer_mask", vslice![StringName::from(name)])
            .to::<i64>() as u32
    });
    let mut capsule = CapsuleShape3D::new_gd();
    let radius = (height.x - 0.03).max(0.05);
    capsule.set_radius(radius);
    capsule.set_height((height.y - 0.06).max(radius * 2.));
    let mut query = PhysicsShapeQueryParameters3D::new_gd();
    query.set_shape(&capsule);
    query.set_collision_mask(mask);
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_collision_mask(mask);
    let old = obj(&controller, "tunables").map_or(1.8, |t| num(&t, "stand_height") as f32);
    let middle = Vector3::UP * (old.min(height.y) * 0.5);
    for i in 0..17 {
        let spot = if i == 0 {
            at
        } else {
            let angle = std::f32::consts::TAU * ((i - 1) % 8) as f32 / 8.;
            at + Vector3::new(angle.cos(), 0., angle.sin()) * if i <= 8 { 0.3 } else { 0.6 }
        };
        query.set_transform(Transform3D::new(
            Basis::IDENTITY,
            spot + Vector3::UP * (height.y * 0.5 + 0.02),
        ));
        if !space
            .intersect_shape_ex(&query)
            .max_results(1)
            .done()
            .is_empty()
        {
            continue;
        }
        if i != 0 {
            ray.set_from(at + middle);
            ray.set_to(spot + middle);
            if !space.intersect_ray(&ray).is_empty() {
                continue;
            }
            ray.set_from(spot + Vector3::UP * 0.3);
            ray.set_to(spot - Vector3::UP * 0.5);
            if space.intersect_ray(&ray).is_empty() {
                continue;
            }
            player.call("place_at", vslice![spot, num(&state, "yaw")]);
        }
        return true;
    }
    false
}
pub(crate) fn turn(game: &mut Obj, id: &StringName, how: i64) -> bool {
    if GAME.own(game) & 1 != 0 {
        return game.call("turn", vslice![id, how]).booleanize();
    }
    let Some(mut player) = person(game, id).filter(|p| disguised(p) && alive(p)) else {
        return false;
    };
    let (Some(mut previous), Some(rules)) = (obj(&player, "disguise"), obj(game, "rules")) else {
        return false;
    };
    let next = if DISGUISE.own(&previous) & 32 != 0 {
        previous.call("duplicate_value", &[]).try_to().ok()
    } else {
        from_wire(game, &wire(&previous))
    };
    let Some(mut d) = next else { return false };
    match how {
        0 => {
            let locked = !flag(&d, "locked");
            d.set("locked", &locked.to_variant());
            if locked
                && let Some(state) =
                    obj(&player, "controller").and_then(|controller| obj(&controller, "state"))
            {
                d.set("yaw", &state.get("yaw"));
            }
        }
        1..=4 => {
            let field = if how <= 2 { "pitch" } else { "roll" };
            let delta = num(&rules, "tilt_step") * if how % 2 == 1 { 1. } else { -1. };
            let limit = num(&rules, "max_tilt");
            let old = num(&d, field);
            let angle = (old + delta).clamp(-limit, limit);
            if (old - angle).abs() < 1e-5 {
                return false;
            }
            d.set(field, &angle.to_variant());
        }
        5 => {
            d.set("pitch", &0f64.to_variant());
            d.set("roll", &0f64.to_variant());
        }
        _ => return false,
    }
    if how != 0
        && !hull(&d, &rules).is_equal_approx(hull(&previous, &rules))
        && !room(game, &mut player, &d)
    {
        game.emit_signal(
            "refused",
            vslice![id, "There is no room to turn it that way here."],
        );
        return false;
    }
    wear(&mut player, Some(d));
    game.emit_signal("disguise_changed", vslice![id]);
    true
}
pub(crate) fn light(game: &mut Obj, id: &StringName) -> bool {
    if GAME.own(game) & 2 != 0 {
        return game.call("toggle_flashlight", vslice![id]).booleanize();
    }
    let Some(mut player) = person(game, id).filter(|p| alive(p) && !flag(p, "watching")) else {
        return false;
    };
    let Some(cfg) =
        obj(game, "flashlight_config").or_else(|| game.call("flashlight_conf", &[]).try_to().ok())
    else {
        return false;
    };
    let maps = cfg.get("allowed_maps").to::<PackedStringArray>();
    let name = game
        .get("map_doc")
        .to::<VarDictionary>()
        .get("id")
        .map_or_else(GString::new, |v| v.stringify());
    if !flag(&cfg, "enabled") || (!maps.is_empty() && !maps.as_slice().contains(&name)) {
        return false;
    }
    player.set("flashlight", &(!flag(&player, "flashlight")).to_variant());
    true
}
pub(crate) fn queue(game: &mut Obj, id: &StringName, reveal: bool) {
    let key = if reveal {
        "queue_reveal"
    } else {
        "queue_disguise"
    };
    let hook = if reveal { 32 } else { 16 };
    if GAME.own(game) & hook != 0 {
        game.call(key, vslice![id]);
        return;
    }
    game.get("_pending_hide")
        .call("append", vslice![vdict! {"id"=>id,"reveal"=>reveal}]);
}
pub(crate) fn taunt(game: &mut Obj, id: &StringName, taunt: &StringName) -> bool {
    if GAME.own(game) & 4 != 0 {
        return game.call("taunt", vslice![id, taunt]).booleanize();
    }
    let Some(mut player) = person(game, id).filter(|p| alive(p) && !flag(p, "watching")) else {
        return false;
    };
    if game
        .get("sides")
        .to::<VarDictionary>()
        .get(id)
        .is_none_or(|v| v.to::<i64>() != 1)
    {
        return false;
    }
    if whole(game, "phase") != 2 {
        game.emit_signal(
            "refused",
            vslice![id, "Taunts start when the hunters are let go."],
        );
        return false;
    }
    let Some(mut taunts) = obj(game, "taunts") else {
        return false;
    };
    let time = now(game);
    let Ok(may) = taunts.call("may_taunt", vslice![id, time]).try_to::<Obj>() else {
        return false;
    };
    if !flag(&may, "ok") {
        if let Some(error) = obj(&may, "error") {
            game.emit_signal("refused", vslice![id, error.get("message")]);
        }
        return false;
    }
    let played = taunts
        .call(
            "taunt",
            vslice![id, time, taunt, false, whole(game, "_tick")],
        )
        .to::<VarDictionary>();
    if played.is_empty() {
        return false;
    }
    player.set(
        "points",
        &(whole(&player, "points") + played.at("points").to::<i64>()).to_variant(),
    );
    let sound = played.at("id");
    player.set("taunting_id", &sound);
    if let Some(mut progress) = obj(game, "progress") {
        progress.call("on_taunted", vslice![id, false]);
    }
    game.emit_signal("taunted", vslice![id, sound, false]);
    true
}
#[godot_api]
impl GSSimPhPlayer {
    #[func(gd_self)]
    fn apply_disguise(this: Gd<Self>, next: Option<Obj>) {
        wear(&mut this.upcast(), next)
    }
    #[func(gd_self)]
    fn is_disguised(this: Gd<Self>) -> bool {
        disguised(&this.upcast())
    }
    #[func(gd_self)]
    fn _fit_hitboxes(this: Gd<Self>) {
        hitboxes(&mut this.upcast())
    }
    #[func(gd_self)]
    fn is_alive(this: Gd<Self>) -> bool {
        alive(&this.upcast())
    }
}
#[godot_api(secondary)]
impl GSSimPhGame {
    #[func(gd_self)]
    fn queue_disguise(this: Gd<Self>, id: StringName) {
        queue(&mut this.upcast(), &id, false)
    }
    #[func(gd_self)]
    fn queue_reveal(this: Gd<Self>, id: StringName) {
        queue(&mut this.upcast(), &id, true)
    }
    #[func(gd_self)]
    fn turn(this: Gd<Self>, id: StringName, how: i64) -> bool {
        turn(&mut this.upcast(), &id, how)
    }
    #[func(gd_self)]
    fn toggle_flashlight(this: Gd<Self>, id: StringName) -> bool {
        light(&mut this.upcast(), &id)
    }
    #[func(gd_self)]
    fn taunt(
        this: Gd<Self>,
        id: StringName,
        #[opt(default=StringName::new())] taunt_id: StringName,
    ) -> bool {
        taunt(&mut this.upcast(), &id, &taunt_id)
    }
    #[func(gd_self)]
    fn apply_disguise_wire(this: Gd<Self>, id: StringName, wire: VarDictionary) {
        apply(&mut this.upcast(), &id, wire)
    }
    #[func(gd_self)]
    fn _make_room(this: Gd<Self>, mut player: Obj, next: Obj) -> bool {
        room(&mut this.upcast(), &mut player, &next)
    }
}
