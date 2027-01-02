//! Live rules update both the movement body and its query state. Changing a
//! water setting invalidates the shared spatial data before moving anyone.
use super::{Obj, Stock, as_obj, dict, flag, int, num, obj};
use crate::{survivors::GSSimWaterBoxes, zz_tick::GSSimZzTick};
use godot::classes::{CapsuleShape3D, CollisionObject3D, CollisionShape3D};
use godot::prelude::*;

static GAME: Stock = Stock::new(
    "zz_game.gd",
    &["_apply_body_mask", "apply_pass_through", "_water_boxes"],
);
static BODY: Stock = Stock::new(
    "gs_player_body_rules.gd",
    &[
        "apply_to",
        "apply_hull",
        "apply_exceptions",
        "blocks",
        "mask",
    ],
);
static CONTROL: Stock = Stock::new(
    "gs_fps_controller.gd",
    &[
        "set_collision_mask",
        "set_pass_out_layers",
        "set_extra_excludes",
        "_exclude_list",
    ],
);
static ZZ_CONTROL: Stock = Stock::new("zz_controller.gd", &["set_wade_scale", "set_crawl_speed"]);
static PLAYER: Stock = Stock::new(
    "zz_player.gd",
    &["retune_slide", "set_water", "level_at", "eye_position"],
);
static WATER: Stock = Stock::new("zz_water_rules.gd", &["is_on", "pace_in"]);
static LANE: Stock = Stock::new(
    "zz_survivors_lane.gd",
    &["reload_water", "water_for", "give_water", "share_water"],
);
static SWIM: Stock = Stock::new("gs_fps_swim_mode.gd", &["_exit"]);
static LADDER: Stock = Stock::new("gs_fps_ladder_mode.gd", &[]);
static TEAM: Stock = Stock::new(
    "gs_team_block_rules.gd",
    &["blocks", "relation", "_holder", "_override", "_side"],
);
static MOTOR: Stock = Stock::new("gs_fps_motor.gd", &["register_modifier", "set_mode"]);

fn apply_mask(game: &mut Obj, player: &mut Obj) {
    let (Some(mut layout), Some(mut control), Some(mut rules)) = (
        obj(game, "physics"),
        obj(player, "controller"),
        obj(game, "body_rules"),
    ) else {
        return;
    };
    let mut base = i64::from(super::starts::player_mask(&mut layout));
    if obj(game, "pass_rules").is_some_and(|p| flag(&p, "humans_pass")) {
        base &= !super::layer_mask(&layout, "barricade");
    }
    let layer = super::layer_mask(&layout, "player");
    let solid = flag(&rules, "solid");
    let stock = BODY.extends(&rules) && BODY.own(&rules) == 0;
    if !stock || !CONTROL.extends(&control) || CONTROL.own(&control) & 3 != 0 {
        rules.call("apply_to", vslice![control, base, layer]);
    } else {
        let mask = if solid { base | layer } else { base & !layer };
        let pass = if solid { layer } else { 0 };
        control.set("_pass_out_mask", &pass.to_variant());
        for key in ["_base_tunables", "tunables", "body"] {
            if let Some(mut body) = obj(&control, key) {
                body.set("collision_mask", &mask.to_variant());
                if key == "body" {
                    body.set("pass_out_mask", &pass.to_variant())
                }
            }
        }
    }
    let Some(t) = obj(&control, "tunables") else {
        return;
    };
    if let Some(mut rig) = obj(player, "weapons") {
        rig.set("wall_extra_mask", &t.get("collision_mask"))
    }
    let height = num(&t, "stand_height");
    let radius = num(&t, "radius");
    if !stock {
        rules.call("apply_hull", vslice![*player, height, radius]);
        return;
    }
    let Ok(mut node) = player.clone().try_cast::<CollisionObject3D>() else {
        return;
    };
    let mut hull = if let Some(shape) = node
        .get_node_or_null("SolidHull")
        .and_then(|n| n.try_cast::<CollisionShape3D>().ok())
    {
        shape
    } else {
        let mut shape = CollisionShape3D::new_alloc();
        shape.set_name("SolidHull");
        shape.set_shape(&CapsuleShape3D::new_gd());
        node.add_child(&shape);
        shape
    };
    if let Some(mut capsule) = hull
        .get_shape()
        .and_then(|s| s.try_cast::<CapsuleShape3D>().ok())
    {
        capsule.set_radius(radius as f32);
        capsule.set_height(height.max(radius * 2.) as f32);
        hull.set_position(Vector3::UP * (capsule.get_height() * 0.5));
        hull.set_disabled(!solid);
    }
}

fn blocks(pair: &Callable, a: &Variant, b: &Variant) -> bool {
    if !pair.is_valid() {
        return true;
    }
    if let Some(rules) = pair.object()
        && pair.method_name() == Some(StringName::from("blocks"))
        && pair.get_bound_arguments_count() == 0
        && TEAM.extends(&rules)
        && TEAM.own(&rules) == 0
        && rules.get("team_set").is_nil()
        && let Some(config) = obj(&rules, "config")
    {
        let overrides = dict(&rules, "_overrides");
        let team = flag(&config, "team_block");
        let enemy = flag(&config, "enemy_block");
        if overrides.is_empty() && team == enemy {
            return team;
        }
        let side = rules.get("side_fn").to::<Callable>();
        let side_of = |key: &Variant| {
            if !side.is_valid() {
                return GString::new();
            }
            let value = side.call(std::slice::from_ref(key));
            if value.is_nil() {
                GString::new()
            } else {
                value.stringify()
            }
        };
        let left = side_of(a);
        let right = side_of(b);
        let same = !left.is_empty() && left == right;
        let base = if same { team } else { enemy };
        if overrides.is_empty() {
            return base;
        }
        let asked = |key: &Variant, side: &GString| {
            let holder = if int(&config, "scope") == 1 && !side.is_empty() {
                GString::from(format!("t:{side}").as_str())
            } else {
                key.stringify()
            };
            overrides
                .get(&holder)
                .and_then(|v| v.try_to::<VarArray>().ok())
                .and_then(|row| row.get(usize::from(!same)))
                .map_or(-1, |v| v.to::<i64>())
        };
        let first = asked(a, &left);
        let second = asked(b, &right);
        return if base {
            first != 0 && second != 0
        } else {
            first == 1 && second == 1
        };
    }
    pair.call(vslice![*a, *b]).booleanize()
}

fn exceptions(game: &Obj) {
    let Some(mut rules) = obj(game, "body_rules") else {
        return;
    };
    let players = dict(game, "players")
        .iter_shared()
        .filter_map(|(id, who)| {
            let who = as_obj(&who)?;
            let controller = obj(&who, "controller")?;
            Some((id, who, controller))
        })
        .collect::<Vec<_>>();
    if !BODY.extends(&rules) || BODY.own(&rules) != 0 {
        let mut entries = VarDictionary::new();
        for (id, player, controller) in players {
            entries.set(&id, &vdict! {"body"=>&player,"controller"=>&controller});
        }
        rules.call("apply_exceptions", vslice![entries]);
        return;
    }
    let pair = rules.get("pair_fn").to::<Callable>();
    let solid = flag(&rules, "solid");
    for (key, _, control) in &players {
        let mut control = control.clone();
        let mut rids = Array::<Rid>::new();
        for (other, body, _) in &players {
            if key != other
                && (!solid || !blocks(&pair, key, other))
                && let Ok(body) = body.clone().try_cast::<CollisionObject3D>()
            {
                rids.push(body.get_rid());
            }
        }
        if !CONTROL.extends(&control) || CONTROL.own(&control) & 12 != 0 {
            control.call("set_extra_excludes", vslice![rids]);
            continue;
        }
        control.set("_extra_exclude", &rids.to_variant());
        if let Some(mut body) = obj(&control, "body") {
            let mut all = Array::<Rid>::new();
            if let Some(node) =
                obj(&control, "_body_node").and_then(|n| n.try_cast::<CollisionObject3D>().ok())
            {
                all.push(node.get_rid());
            }
            all.extend_array(&rids);
            body.set("exclude", &all.to_variant());
        }
    }
}

fn modifier(control: &mut Obj, speed: f64, wade: bool) {
    let key = StringName::from(if wade { "zz_wading" } else { "zz_down" });
    let method = if wade {
        "set_wade_scale"
    } else {
        "set_crawl_speed"
    };
    let Some(mut motor) = obj(control, "motor") else {
        return;
    };
    let defs = dict(&motor, "modifier_defs");
    let Some(mut entry) = defs.get(&key).and_then(|v| as_obj(&v)).filter(|_| {
        ZZ_CONTROL.extends(control)
            && ZZ_CONTROL.own(control) == 0
            && MOTOR.extends(&motor)
            && MOTOR.own(&motor) & 1 == 0
    }) else {
        control.call(method, vslice![speed]);
        return;
    };
    if wade {
        entry.set("max_speed_scale", &speed.clamp(0.05, 1.).to_variant());
        entry.set("jump_scale", &0.9f64.to_variant());
    } else {
        let max = obj(control, "tunables")
            .map_or(0.1, |t| num(&t, "max_speed"))
            .max(0.1);
        let scale = speed.max(0.) / max;
        entry.set("deny_move", &(speed <= 0.).to_variant());
        entry.set("max_speed_scale", &scale.to_variant());
        entry.set(
            "friction_scale",
            &(if speed > 0. { scale } else { 1. }).to_variant(),
        );
    }
}

fn water_boxes(game: &mut Obj) -> Array<Aabb> {
    if !GAME.extends(game) || GAME.own(game) & 4 != 0 {
        return game.call("_water_boxes", &[]).to();
    }
    let (Some(map), Some(mut rules)) = (obj(game, "map"), obj(game, "water_rules")) else {
        return Array::new();
    };
    let enabled = if WATER.extends(&rules) && WATER.own(&rules) & 1 == 0 {
        num(&rules, "enabled") >= 0.5
    } else {
        rules.call("is_on", &[]).booleanize()
    };
    if enabled {
        map.get("water_boxes").to()
    } else {
        Array::new()
    }
}

pub(crate) fn reload(lane: &mut Obj, boxes: Array<Aabb>) {
    if LANE.extends(lane)
        && LANE.own(lane) & 1 == 0
        && let Some(mut after) = obj(lane, "_after")
        && let Ok(mut water) = lane.get("_water").try_to::<Gd<GSSimWaterBoxes>>()
    {
        lane.set("_boxes", &boxes.to_variant());
        lane.set("_box_count", &(boxes.len() as i64).to_variant());
        after.set("_mechanics_id", &(-1i64).to_variant());
        let loads = (int(lane, "loads") + 1).to_variant();
        lane.set("loads", &loads);
        water.bind_mut().load(boxes);
    } else {
        lane.call("reload_water", vslice![boxes]);
    }
}

fn water_for(lane: &mut Obj, boxes: &Array<Aabb>) -> Option<Gd<GSSimWaterBoxes>> {
    if !LANE.extends(lane) || LANE.own(lane) & 2 != 0 {
        return lane.call("water_for", vslice![*boxes]).try_to().ok();
    }
    if boxes.is_empty() {
        return None;
    }
    if !godot::global::is_same(&lane.get("_boxes"), &boxes.to_variant())
        || int(lane, "_box_count") != boxes.len() as i64
    {
        reload(lane, boxes.clone())
    }
    lane.get("_water").try_to().ok()
}

fn give(lane: &mut Obj, player: &mut Obj, boxes: &Array<Aabb>) {
    if !LANE.extends(lane) || LANE.own(lane) & 4 != 0 {
        lane.call("give_water", vslice![*player]);
        return;
    }
    player.set("water_native", &water_for(lane, boxes).to_variant());
    player.set("after_move", &Variant::nil());
    let (Some(swim), Some(ladder), Some(mut after)) = (
        obj(player, "swim"),
        obj(player, "ladder"),
        obj(lane, "_after"),
    ) else {
        return;
    };
    if !SWIM.extends(&swim)
        || SWIM.own(&swim) != 0
        || !LADDER.extends(&ladder)
        || !PLAYER.extends(player)
        || PLAYER.own(player) & 12 != 0
        || player.has_method("_volume_forces")
    {
        return;
    }
    if !godot::global::is_same(&after.get("_water"), &boxes.to_variant())
        || int(&after, "_water_count") != boxes.len() as i64
    {
        after.set("_water", &boxes.to_variant());
        after.set("_water_count", &(boxes.len() as i64).to_variant());
        after.set("_mechanics_id", &(-1i64).to_variant());
    }
    player.set("after_move", &after.to_variant());
}

fn set_water(player: &mut Obj, boxes: &Array<Aabb>, rules: &Obj) {
    if !PLAYER.extends(player) || PLAYER.own(player) & 2 != 0 {
        player.call("set_water", vslice![*boxes, *rules]);
        return;
    }
    player.set("water", &boxes.to_variant());
    player.set("water_native", &Variant::nil());
    if let Some(mut swim) = obj(player, "swim") {
        swim.set("volumes", &boxes.to_variant());
        swim.set("swim_speed", &rules.get("swim_speed"));
        if let Some(mut control) = obj(player, "controller") {
            modifier(&mut control, num(rules, "wade_scale"), true);
            if boxes.is_empty()
                && let (Some(mut state), Some(mut motor)) =
                    (obj(&control, "state"), obj(&control, "motor"))
                && crate::fps_state::value::<i64>(&state, "mode") == int(&swim, "mode_id")
            {
                if MOTOR.extends(&motor)
                    && MOTOR.own(&motor) & 2 == 0
                    && SWIM.extends(&swim)
                    && SWIM.own(&swim) == 0
                {
                    state.set("mode", &1i64.to_variant());
                } else {
                    motor.call("set_mode", vslice![state, 1i64]);
                }
            }
        }
    }
    player.set("air", &rules.get("drown_seconds"));
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn set_body_mask(mut game: Obj, mut player: Obj) {
        apply_mask(&mut game, &mut player)
    }
    #[func]
    fn pass_through(game: Obj) {
        exceptions(&game)
    }
    #[func]
    fn refresh_bodies(mut game: Obj) {
        let hooks = GAME.own(&game);
        for mut player in dict(&game, "players")
            .values_array()
            .iter_shared()
            .filter_map(|v| as_obj(&v))
        {
            if hooks & 1 != 0 {
                game.call("_apply_body_mask", vslice![player]);
            } else {
                apply_mask(&mut game, &mut player)
            }
        }
        if hooks & 2 != 0 {
            game.call("apply_pass_through", &[]);
        } else {
            exceptions(&game)
        }
    }
    #[func]
    fn refresh_slide(game: Obj) {
        for mut player in dict(&game, "players")
            .values_array()
            .iter_shared()
            .filter_map(|v| as_obj(&v))
        {
            if PLAYER.own(&player) & 1 != 0 {
                player.call("retune_slide", &[]);
            } else if let Some(mut t) = obj(&player, "controller").and_then(|c| obj(&c, "tunables"))
            {
                super::classes::slide(
                    &mut t,
                    obj(&player, "config").as_ref(),
                    obj(&player, "slide_rules"),
                );
            }
        }
    }
    #[func]
    fn refresh_crawl(game: Obj) {
        let Some(rules) = obj(&game, "crawl_rules") else {
            return;
        };
        for player in dict(&game, "players")
            .values_array()
            .iter_shared()
            .filter_map(|v| as_obj(&v))
        {
            if let Some(mut control) = obj(&player, "controller") {
                modifier(&mut control, num(&rules, "speed"), false)
            }
        }
    }
    #[func]
    fn refresh_water(mut game: Obj) {
        let boxes = water_boxes(&mut game);
        let (Some(mut lane), Some(rules)) =
            (obj(&game, "survivors_lane"), obj(&game, "water_rules"))
        else {
            return;
        };
        reload(&mut lane, boxes.clone());
        let players = dict(&game, "players");
        for mut player in players
            .values_array()
            .iter_shared()
            .filter_map(|v| as_obj(&v))
        {
            set_water(&mut player, &boxes, &rules)
        }
        if LANE.own(&lane) & 8 != 0 {
            lane.call("share_water", vslice![players]);
        } else {
            for mut player in players
                .values_array()
                .iter_shared()
                .filter_map(|v| as_obj(&v))
            {
                give(&mut lane, &mut player, &boxes)
            }
        }
    }
    #[func]
    fn water_boxes(mut game: Obj) -> Array<Aabb> {
        let _entered = crate::stock::entered(&game, "_water_boxes");
        water_boxes(&mut game)
    }
    #[func]
    fn water_pace(mut game: Obj, feet: Vector3) -> f64 {
        let boxes = water_boxes(&mut game);
        if boxes.is_empty() {
            return 1.;
        }
        let (Some(mut lane), Some(mut rules)) =
            (obj(&game, "survivors_lane"), obj(&game, "water_rules"))
        else {
            return 1.;
        };
        let water = water_for(&mut lane, &boxes);
        if !WATER.extends(&rules) || WATER.own(&rules) & 2 != 0 {
            return rules.call("pace_in", vslice![water, feet]).to();
        }
        match water.map_or(0, |water| water.bind().depth(feet)) {
            2 => num(&rules, "zombie_deep"),
            1 => num(&rules, "zombie_wade"),
            _ => 1.,
        }
    }
    #[func]
    fn in_water(player: Obj) -> bool {
        int(&player, "water_level") != 0
    }
}
