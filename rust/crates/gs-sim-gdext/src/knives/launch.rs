//! The throw key consumes a slot and launches the knife in the same tick.
use super::*;
static INPUT: Stock = Stock::new(
    "gs_weapon_knives.gd",
    &[
        "input",
        "charge_of",
        "_release",
        "throw",
        "_launch_boomerang",
        "_wait_bare_handed",
    ],
);
static COMMAND: Stock = Stock::new("gs_weapon_command.gd", &["aim_direction"]);
static HAND: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &["empty_hand", "current_slot", "current_def"],
);

fn aim(fire: &mut Obj) -> Vector3 {
    if !COMMAND.extends(fire) || COMMAND.own(fire) != 0 {
        return fire.call("aim_direction", &[]).to();
    }
    let yaw = fire.get("yaw").to::<f64>().to_radians();
    let pitch = fire.get("pitch").to::<f64>().to_radians();
    let (s, c) = pitch.sin_cos();
    Vector3::new((-yaw.sin() * c) as f32, s as f32, (-yaw.cos() * c) as f32).normalized()
}

pub(super) fn path(pass: &mut Pass<'_>, knife: &mut Obj, power: f64) {
    let k = pass.k;
    put(knife, &k.boomerang, true);
    put(knife, &k.glide, true);
    put_vec(knife, &k.origin, vec(knife, &k.at));
    let aim = g(vec(knife, &k.velocity)).normalized();
    let set = pass.rule("boomerang_speed", 0.0);
    let speed = if set > 0.0 {
        set
    } else {
        pass.rule("speed", 40.0) * power
    };
    put_vec(knife, &k.velocity, v(aim * speed as f32));
    put(knife, &k.speed, speed);
    let distance = pass.rule("boomerang_distance", 18.0);
    if distance <= 0.0 || speed <= 0.0 {
        return;
    }
    let mut right = aim.cross(Vector3::UP);
    if right.length() < 0.01 {
        right = Vector3::RIGHT
    }
    let left = pass
        .rules
        .get("boomerang_left")
        .is_some_and(|v| v.booleanize());
    let radius = pass.rule("boomerang_radius", 5.0).max(0.0);
    let out = (distance - radius).max(0.0);
    let angle = std::f64::consts::PI + 2.0 * radius.atan2(out);
    put_vec(knife, &k.path_dir, v(aim));
    put_vec(
        knife,
        &k.path_side,
        v(right.normalized() * if left { -1.0 } else { 1.0 }),
    );
    put(knife, &k.path_radius, radius);
    put(knife, &k.path_out, out);
    put(knife, &k.path_angle, angle);
    put(knife, &k.path_len, 2.0 * out + radius * angle);
    put(knife, &k.leg, 0i64);
    put_vec(knife, &k.turn, Vec3::ZERO);
}

fn wait(pass: &mut Pass<'_>, knife: &Obj) {
    let k = pass.k;
    if pass
        .rules
        .get("boomerang_empty_hand")
        .is_some_and(|v| !v.booleanize())
        || !pass.player_for.is_valid()
    {
        return;
    }
    let owner = int(knife, &k.owner);
    let Some(player) = player_for(&pass.player_for, owner) else {
        return;
    };
    let Some(mut arsenal) =
        field::<Obj>(&player, &k.arsenal).filter(|a| a.has_method("empty_hand"))
    else {
        return;
    };
    if !HAND.extends(&arsenal) || HAND.own(&arsenal) & 1 != 0 {
        arsenal.call("empty_hand", &[]);
    } else if arsenal.get("_current").to::<i64>() != 0 {
        crate::gs_weapon::carry::force(&mut arsenal, 0)
    }
    pass.layer
        .get(&k._empty_for)
        .to::<VarDictionary>()
        .set(owner, &knife.get(&k.id));
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn make(
    pass: &mut Pass<'_>,
    owner: i64,
    from: Vector3,
    aim: Vector3,
    carried: Vector3,
    power: f64,
    boomerang: bool,
    state: VarDictionary,
) -> i64 {
    let k = pass.k;
    let Some(script) = pass.layer.get_script() else {
        return 0;
    };
    let mut class = crate::stock::script_constant(&script, "Knife")
        .and_then(|v| v.try_to::<Obj>().ok())
        .or_else(|| {
            let script = godot::tools::try_load::<godot::classes::Script>(
                "res://addons/gs_weapon/thrown/gs_weapon_knives.gd",
            )
            .ok()?;
            script.get_script_constant_map().get("Knife")?.try_to().ok()
        });
    let Some(class) = class.as_mut() else {
        return 0;
    };
    let mut knife = class.call("new", &[]).to::<Obj>();
    let id = pass.layer.get("_next_id").to::<i64>();
    pass.layer.set("_next_id", &(id + 1).to_variant());
    pass.layer.set("_throw_power", &power.to_variant());
    let velocity = aim.normalized() * pass.rule("speed", 40.0) as f32 * power as f32 + carried;
    put(&mut knife, &k.id, id);
    put(&mut knife, &k.owner, owner);
    put(&mut knife, &k.at, from);
    put(&mut knife, &k.velocity, velocity);
    put(&mut knife, &k.facing, velocity.normalized());
    put(&mut knife, &k.speed, velocity.length() as f64);
    put(&mut knife, &k.state, state);
    let own = INPUT.own(&pass.layer);
    if boomerang {
        if own & 16 != 0 {
            pass.layer.call("_launch_boomerang", vslice![knife]);
        } else {
            path(pass, &mut knife, power)
        }
    }
    let mut knives = pass.layer.get(&k._knives).to::<VarDictionary>();
    knives.set(id, &knife);
    if boomerang {
        if own & 32 != 0 {
            pass.layer.call("_wait_bare_handed", vslice![knife]);
        } else {
            wait(pass, &knife)
        }
    }
    pass.tell(&knife);
    if knives.len() > 32
        && let Some(oldest) = knives
            .keys_array()
            .iter_shared()
            .map(|id| id.to::<i64>())
            .min()
        && let Some(old) = knives.get(oldest).and_then(|v| v.try_to::<Obj>().ok())
    {
        pass.finish(&old, int(&old, &k.owner), true)
    }
    id
}

fn release(pass: &mut Pass<'_>, id: i64, mut player: Obj, mut fire: Obj, power: f64) {
    let k = pass.k;
    let Some(mut arsenal) = field::<Obj>(&player, &k.arsenal) else {
        return;
    };
    let own = HAND.own(&arsenal);
    let def = if own & 4 != 0 {
        arsenal.call("current_def", &[])
    } else {
        crate::held_slot::current_def(&arsenal)
    };
    if INPUT.own(&pass.layer) & 4 != 0 {
        pass.layer
            .call("_release", vslice![id, player, def, fire, power]);
        return;
    }
    let boomerang = def.try_to::<Obj>().ok().is_some_and(|def| {
        def.get("params")
            .to::<VarDictionary>()
            .get("boomerang")
            .is_some_and(|v| v.booleanize())
    });
    let slot = if own & 2 != 0 {
        arsenal.call("current_slot", &[]).to()
    } else {
        arsenal.get("_current").to()
    };
    let state = inventory::drop_slot(&mut arsenal, slot, &crate::any_dict::no_array());
    if state.is_empty() {
        return;
    }
    let Some(from) = muzzle(&mut player) else {
        return;
    };
    let heading = aim(&mut fire);
    let carried = field::<Obj>(&player, &k.controller)
        .and_then(|c| field::<Obj>(&c, &k.state))
        .map_or(Vector3::ZERO, |state| {
            crate::fps_state::value::<Vector3>(&state, "velocity")
        });
    if INPUT.own(&pass.layer) & 8 != 0 {
        pass.layer.call(
            "throw",
            vslice![id, from, heading, carried, power, boomerang, state],
        );
    } else {
        make(pass, id, from, heading, carried, power, boomerang, state);
    }
}

pub(crate) fn command(
    layer: &mut Obj,
    id: i64,
    player: Obj,
    fire: Option<Obj>,
    charge: bool,
) -> f64 {
    let own = if INPUT.extends(layer) {
        INPUT.own(layer)
    } else {
        3
    };
    if own & 1 != 0 {
        layer.call("input", vslice![id, player, fire]);
    } else if let Some(fire) = fire
        && let Ok(native) = layer.get("_native").try_to::<Gd<GSSimKnives>>()
    {
        GSSimKnives::command(native, layer.clone(), id, player, fire)
    }
    if !charge {
        return -1.0;
    }
    if own & 2 != 0 {
        return layer.call("charge_of", vslice![id]).to();
    }
    GSSimKnives::charge_of(layer.clone(), id)
}

#[godot_api(secondary)]
impl GSSimKnives {
    #[func(gd_self)]
    fn command(this: Gd<Self>, layer: Obj, id: i64, player: Obj, fire: Obj) {
        let k = this.bind().k.clone();
        if let Some(power) = throw_key(&layer, id, player.clone(), fire.clone(), &k) {
            release(&mut Pass::new(layer, 0.0, &k), id, player, fire, power)
        }
    }

    #[func]
    fn charge_of(layer: Obj, id: i64) -> f64 {
        let Some(held) = layer.get("_charge").to::<VarDictionary>().get(id) else {
            return -1.0;
        };
        let seconds = layer
            .get("rules")
            .to::<VarDictionary>()
            .get("charge_sec")
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or(1.0);
        if seconds <= 0.0 {
            return 1.0;
        }
        (held.to::<i64>() as f64 / layer.get("tick_rate").to::<i64>() as f64 / seconds)
            .clamp(0.0, 1.0)
    }

    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn launch(
        this: Gd<Self>,
        layer: Obj,
        owner: i64,
        from: Vector3,
        aim: Vector3,
        carried: Vector3,
        power: f64,
        boomerang: bool,
        state: VarDictionary,
    ) -> i64 {
        let k = this.bind().k.clone();
        make(
            &mut Pass::new(layer, 0.0, &k),
            owner,
            from,
            aim,
            carried,
            power,
            boomerang,
            state,
        )
    }
}
