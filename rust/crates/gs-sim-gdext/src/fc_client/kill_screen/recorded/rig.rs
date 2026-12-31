//! Replay weapon parking, model swaps, hand contacts and attachments.
use super::*;
static SWAP: Stock = Stock::new(
    "fc_kill_pov_view.gd",
    &["_swap_rig", "_park_rig", "_holds_current", "_on_hands"],
);
static VIEW_RESET: Stock = Stock::new("aw_view_model.gd", &["on_reset", "aim", "equipped"]);
static POSE_RESET: Stock = Stock::new("aw_weapon_pose.gd", &["reset"]);
static WALL_RESET: Stock = Stock::new("aw_wall_slam.gd", &["reset"]);
static CHARGE_RESET: Stock = Stock::new("aw_charge_fx.gd", &["reset"]);
static OVERLAY: Stock = Stock::new("aw_view_overlay.gd", &["update"]);
static GRIP: Stock = Stock::new("gs_player_view_arms.gd", &["set_held", "_apply_mode"]);
fn reset(view: &mut Gd<Node3D>) {
    if VIEW_RESET.own(view) & 1 != 0 {
        view.call("on_reset", &[]);
        return;
    }
    if let Some(mut pose) = obj(view.upcast_ref(), "_pose") {
        if POSE_RESET.own(&pose) != 0 {
            pose.call("reset", &[]);
        } else {
            pose.set("_sway", &Vector2::ZERO.to_variant());
            for key in ["_kick_rotation", "_kick_rotation_velocity"] {
                pose.set(key, &Vector3::ZERO.to_variant());
            }
            for key in [
                "_roll",
                "_strafe",
                "_bob_amount",
                "_run_shown",
                "_kick",
                "_kick_velocity",
                "_extra_pitch",
                "_extra_pitch_velocity",
                "_extra_back",
                "_extra_back_velocity",
                "_landing",
                "_charge",
                "_charge_target",
                "_strain",
                "_aim",
                "_inspect_weight",
                "_windup_f",
                "_windup_w",
                "_windup_hold",
            ] {
                pose.set(key, &0.0f64.to_variant());
            }
            pose.set("_action", &1.0f64.to_variant());
            pose.set("_inspect", &1.0f64.to_variant());
            pose.set("_windup_target", &(-1.0f64).to_variant());
        }
    }
    if let Some(mut wall) = obj(view.upcast_ref(), "_wall") {
        if WALL_RESET.own(&wall) != 0 {
            wall.call("reset", &[]);
        } else {
            for key in [
                "amount",
                "velocity",
                "closing",
                "lateral",
                "_closing_target",
                "_lateral_target",
            ] {
                wall.set(key, &0.0f64.to_variant());
            }
            wall.set("facing", &1.0f64.to_variant());
            wall.set("_lean_gain", &1.0f64.to_variant());
            wall.set("lean", &Vector2::DOWN.to_variant());
            wall.set("_lean_target", &Vector2::DOWN.to_variant());
            wall.set("normal_local", &Vector3::ZERO.to_variant());
        }
    }
    view.get("_wall_excluded").call("clear", &[]);
    view.set("_look_seen", &false.to_variant());
    view.set("_aim_fraction", &0.0f64.to_variant());
    view.set("_clip_left", &0.0f64.to_variant());
    #[cfg(feature = "world_hold")]
    if let Ok(mut overlay) = view.get("_overlay").try_to::<Gd<Node>>() {
        if OVERLAY.own(&overlay) != 0 {
            overlay.call("update", &vslice![false, Variant::nil()]);
        } else {
            crate::weapon_fx::overlay::update_pass(&overlay, false, None);
        }
    }
    #[cfg(feature = "world_hold")]
    if let Ok(mut charge) = view.get("_charge_fx").try_to::<Gd<Node3D>>() {
        if CHARGE_RESET.own(&charge) != 0 {
            charge.call("reset", &[]);
        } else {
            charge.set_visible(false);
            if let Ok(mut drawn) = charge
                .get("_drawn")
                .try_to::<Gd<crate::weapon_fx::charge::GSSimChargeFx>>()
            {
                drawn.bind_mut().reset();
            }
        }
    }
}
fn release(screen: &Gd<Node>, rig: &Gd<Node3D>, due: i64) {
    let Some(mut tree) = screen.get_tree() else {
        return;
    };
    let rest = ((due - Time::singleton().get_ticks_msec() as i64) as f64 / 1000.0).max(0.01);
    let Some(mut timer) = tree.create_timer_ex(rest).ignore_time_scale(true).done() else {
        return;
    };
    let view_id = screen.instance_id();
    let rig_id = rig.instance_id();
    timer.connect(
        "timeout",
        &Callable::from_fn("release_replay_port", move |_| {
            let (Ok(screen), Ok(mut rig)) = (
                Gd::<Node>::try_from_instance_id(view_id),
                Gd::<Node3D>::try_from_instance_id(rig_id),
            ) else {
                return;
            };
            if !screen.get("_rigs").call("has", &vslice![rig]).booleanize() {
                return;
            }
            if (Time::singleton().get_ticks_msec() as i64) < due {
                release(&screen, &rig, due);
            } else {
                reset(&mut rig);
            }
        }),
    );
}
fn park(screen: &mut Gd<Node>, mut rig: Gd<Node3D>) {
    if SWAP.own(screen) & 2 != 0 {
        screen.call("_park_rig", &vslice![rig]);
        return;
    }
    if VIEW_RESET.own(&rig) & 2 != 0 {
        rig.call("aim", &vslice![false]);
    } else {
        rig.set("_aim_held", &false.to_variant());
    }
    reset(&mut rig);
    rig.set_visible(false);
    rig.set_process_mode(godot::classes::node::ProcessMode::DISABLED);
    rig.set_name("SpareHands");
    if rig.get_parent().as_ref() != Some(screen) {
        if let Some(mut parent) = rig.get_parent() {
            parent.remove_child(&rig);
        }
        screen.add_child_ex(&rig).force_readable_name(true).done();
    }
    let pool = screen.get("_rigs");
    pool.call("append", &vslice![rig]);
    if let Ok(overlay) = rig.get("_overlay").try_to::<Gd<Node>>()
        && let Some(settings) = overlay.get_script()
    {
        let idle = settings
            .get("release_idle_sec")
            .try_to::<f64>()
            .unwrap_or(0.0);
        if idle > 0.0 && screen.is_inside_tree() {
            release(
                screen,
                &rig,
                Time::singleton().get_ticks_msec() as i64 + ((idle + 0.1) * 1000.0) as i64,
            );
        }
    }
    while pool.call("size", &[]).to::<i64>() > 10 {
        if let Ok(mut old) = pool.call("pop_front", &[]).try_to::<Gd<Node>>()
            && !old.is_queued_for_deletion()
        {
            old.queue_free();
        }
    }
}
pub(super) fn swap(
    screen: &mut Script,
    id: &StringName,
    art: Option<&Script>,
    stock: bool,
) -> bool {
    let own = SWAP.own(screen);
    if !stock && own & 1 != 0 {
        return screen.call("_swap_rig", vslice![id]).booleanize();
    }
    if !screen
        .get("_replay_hitch")
        .try_to::<Script>()
        .ok()
        .is_some_and(|script| flag(&script, "killview_cache"))
    {
        return false;
    }
    let Ok(mut node) = screen.clone().try_cast::<Node>() else {
        return false;
    };
    let Ok(old) = screen.get("hands").try_to::<Gd<Node3D>>() else {
        return false;
    };
    let Some(mut camera) = old.get_parent() else {
        return false;
    };
    let pool = screen.get("_rigs");
    let Ok(rigs) = pool.try_to::<AnyArray>() else {
        return false;
    };
    let found = rigs.iter_shared().enumerate().find_map(|(index, value)| {
        let mut rig = value.try_to::<Gd<Node3D>>().ok()?;
        if rig.is_queued_for_deletion() {
            return None;
        }
        let holds = if own & 4 != 0 {
            screen.call("_holds_current", vslice![rig, id]).booleanize()
        } else {
            let held = if VIEW_RESET.own(&rig) & 4 != 0 {
                rig.call("equipped", &[])
            } else {
                rig.get("_id")
            };
            held == id.to_variant()
                && art.is_none_or(|art| rig.get("_source_art") == art.to_variant())
        };
        holds.then_some((index, rig))
    });
    let Some((i, mut rig)) = found else {
        return false;
    };
    pool.call("remove_at", &vslice![i as i64]);
    let callback = screen
        .get("_replay_hands")
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid());
    let mut old = old;
    if old.has_signal("hands_reached") && old.is_connected("hands_reached", &callback) {
        old.disconnect("hands_reached", &callback);
    }
    park(&mut node, old);
    screen.set("hands", &rig.to_variant());
    rig.set_process_mode(godot::classes::node::ProcessMode::INHERIT);
    rig.set_visible(flag(screen, "visible"));
    rig.set_name("KillerHands");
    let feel = screen.get("feel_rules");
    if !feel.is_nil() {
        rig.set("feel_rules", &feel);
    }
    let ads = screen.get("ads_rules");
    if rig.get("ads_rules") != ads {
        rig.set("ads_rules", &ads);
    }
    if let Some(mut parent) = rig.get_parent() {
        parent.remove_child(&rig);
    }
    camera.add_child(&rig);
    rig.set_process(false);
    screen.set("_grip", &Variant::nil());
    screen.set("_depth", &1.0f64.to_variant());
    screen.set("_pose", &StringName::default().to_variant());
    if let Some(arms) = obj(screen, "arms")
        && rig.has_signal("hands_reached")
    {
        if let Ok(native) = screen.get("_screen").try_to::<Gd<GSSimFcKillScreen>>()
            && let Some(follow) = native.bind().follow.clone()
        {
            follow
                .bind()
                .size_hands(&arms, rig.clone().upcast(), 0.0, &StringName::default());
        }
        if callback.is_valid() {
            rig.connect("hands_reached", &callback);
        }
    }
    true
}
fn hands(
    follow: &GSSimViewFollow,
    screen: &mut Script,
    anchor: Gd<Node3D>,
    at: Vector3,
    fore: Vector3,
    pose: StringName,
) {
    let (Some(mut arms), Some(model)) = (obj(screen, "arms"), obj(screen, "hands")) else {
        return;
    };
    screen.set(
        "_depth",
        &crate::view_follow::depth_of(&anchor).to_variant(),
    );
    screen.set("_pose", &pose.to_variant());
    let one = matches!(pose.to_string().as_str(), "melee" | "thrown" | "fists");
    let held = obj(screen, "_grip").filter(|g| {
        g.get("anchor") == anchor.to_variant()
            && g.get("support").to::<Vector3>().is_finite() != one
    });
    let mut grip = if let Some(grip) = held {
        grip
    } else {
        let Some(mut grip) = obj(screen, "_replay_grip")
            .and_then(|mut script| script.call("new", &[]).try_to::<Script>().ok())
        else {
            return;
        };
        grip.set("anchor", &anchor.to_variant());
        grip.set("grip", &at.to_variant());
        if !one {
            grip.set("support", &fore.to_variant());
        }
        screen.set("_grip", &grip.to_variant());
        if !GRIP.extends(&arms) || GRIP.own(&arms) != 0 {
            arms.call("set_held", vslice![grip]);
        } else {
            for key in ["_last_pole_right", "_last_pole_left"] {
                arms.set(key, &Vector3::ZERO.to_variant());
            }
            for key in [
                "_pole_speed_right",
                "_pole_speed_left",
                "_turn_right",
                "_turn_left",
            ] {
                arms.set(key, &0.0f64.to_variant());
            }
            arms.set("_swap_cut", &true.to_variant());
            arms.set("_grip", &grip.to_variant());
            arms.call("_apply_mode", &[]);
        }
        grip
    };
    grip.set("grip", &at.to_variant());
    if !one {
        grip.set("support", &fore.to_variant());
    }
    let bounds = if pose == "melee" {
        Aabb::default()
    } else {
        crate::view_follow::bounds_of(model.clone(), screen.get("_boxes").to()).unwrap_or_default()
    };
    grip.set("bounds", &bounds.to_variant());
    let Some(arms_script) = obj(screen, "_replay_arms") else {
        return;
    };
    let art = obj(&model, "_source_art");
    let kinds = arms_script.get("hand_kinds").to::<AnyDictionary>();
    let poses = arms_script.get("POSE_KINDS").to::<AnyDictionary>();
    #[cfg(not(feature = "arms"))]
    let id = art.map_or_else(|| StringName::default().to_variant(), |art| art.get("id"));
    #[cfg(feature = "arms")]
    let kind = crate::arms::GSSimViewArms::hand_kind(art, kinds, pose, poses);
    #[cfg(not(feature = "arms"))]
    let kind = kinds
        .get(&id)
        .or_else(|| poses.get(&pose))
        .and_then(|v| v.try_to::<StringName>().ok())
        .unwrap_or_else(|| "rifle".into());
    follow.fit_fingers(&arms, grip, kind, Some(model));
}
#[godot_api(secondary)]
impl GSSimFcKillScreen {
    #[func]
    fn replay_hands(
        &self,
        anchor: Gd<Node3D>,
        grip: Vector3,
        fore: Vector3,
        pose: StringName,
        mut screen: Script,
    ) {
        if SWAP.own(&screen) & 8 != 0 {
            screen.call("_on_hands", vslice![anchor, grip, fore, pose]);
            return;
        }
        self.stock_hands(anchor, grip, fore, pose, screen);
    }
    #[func]
    fn stock_hands(
        &self,
        anchor: Gd<Node3D>,
        grip: Vector3,
        fore: Vector3,
        pose: StringName,
        mut screen: Script,
    ) {
        if let Some(follow) = self.follow.as_ref() {
            hands(&follow.bind(), &mut screen, anchor, grip, fore, pose);
        }
    }
    #[func]
    fn stock_fitting(&self, screen: Script, killer: i64, id: StringName) {
        fit(&screen, killer, &id);
    }
    #[func]
    fn replay_fitting(&self, id: StringName, mut screen: Script) {
        let killer = whole(&screen, "_replay_killer");
        if FIT.own(&screen) != 0 {
            screen.call("_dress_killer_gun", vslice![killer, id]);
        } else {
            fit(&screen, killer, &id);
        }
    }
    #[func]
    fn replay_swap(&self, mut screen: Script, id: StringName) -> bool {
        let art = obj(&screen, "_replay_art")
            .and_then(|table| table.get("_table").to::<AnyDictionary>().get(&id))
            .and_then(|v| v.try_to::<Script>().ok());
        swap(&mut screen, &id, art.as_ref(), true)
    }
}

static FIT: Stock = Stock::new("fc_kill_pov_lens.gd", &["_dress_killer_gun"]);
fn fit(screen: &Script, killer: i64, id: &StringName) {
    let (Some(mut model), Some(mut game)) = (obj(screen, "hands"), obj(screen, "rules")) else {
        return;
    };
    if killer == 0 || !game.has_method("player_for") {
        return;
    }
    let Some(player) = crate::fc_tick::who::player_of(&mut game, killer) else {
        return;
    };
    let fitting = if flag(&player, "mirrored") {
        if player.get("mirror_weapon") != id.to_variant() {
            None
        } else {
            let mut catalogue = obj(screen, "recoil").and_then(|recoil| obj(&recoil, "catalogue"));
            let def = catalogue
                .as_mut()
                .and_then(|catalogue| crate::gs_weapon::inventory::catalogue_def(catalogue, id));
            let Some(mut attachments) = obj(screen, "_replay_attachments") else {
                return;
            };
            let mut pack = obj(&attachments, "_catalogue");
            if pack.is_none() {
                pack = attachments.call("catalogue", &[]).try_to().ok();
            }
            pack.zip(def).and_then(|(mut pack, def)| {
                if crate::gs_weapon::fitting::bits(&mut pack, &def) > 32 {
                    return None;
                }
                crate::gs_weapon::fitting::decode(&mut pack, &def, whole(&player, "mirror_fitted"))
            })
        }
    } else {
        obj(&player, "arsenal")
            .and_then(|arsenal| {
                crate::gs_weapon::inventory::front(&arsenal, whole(&arsenal, "_current"))
            })
            .filter(|slot| crate::gs_weapon::inventory::slot_id(slot) == *id)
            .and_then(|slot| obj(&slot, "fitting"))
    };
    #[cfg(feature = "world_hold")]
    crate::gs_weapon::aw_dress::set(&mut model, fitting, false);
    #[cfg(not(feature = "world_hold"))]
    model.call("set_fitting", vslice![fitting]);
}
