//! Transfer changed profiles and resident state into the bot's mind, including
//! the first think and a change of weapon, settings, body or route.
use crate::brain::GSSimBotMind;
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
type Mind = Gd<GSSimBotMind>;
static TRICKS: Stock = Stock::new("gs_bot_tricks.gd", &["_hand_to", "_unpack"]);
static UNSTICK: Stock = Stock::new("gs_bot_unstick.gd", &["_hand_to", "_unpack"]);
static AIM: Stock = Stock::new("gs_bot_aim.gd", &["_pack_profile"]);
static BRAIN: Stock = Stock::new("gs_bot_brain.gd", &["_memory_push", "_road_sync"]);

fn num(o: &Obj, key: &str) -> f64 {
    o.get(key).try_to_relaxed().unwrap_or_default()
}
fn set(o: &mut Obj, key: &str, value: impl ToGodot) {
    o.set(key, &value.to_variant());
}
fn flag(o: &Obj, key: &str) -> f64 {
    i64::from(o.get(key).booleanize()) as f64
}
fn changed(o: &Obj, part: &Obj, keys: &[(&str, &str)]) -> bool {
    keys.iter().any(|(a, b)| o.get(a) != part.get(b))
}
fn record(o: &mut Obj, part: &Obj, keys: &[(&str, &str)]) {
    for (a, b) in keys {
        o.set(a, &part.get(b));
    }
}

pub(super) fn aim(brain: &mut Obj, style: &Obj) {
    if let Ok(mut aim) = brain.get("aim").try_to::<Obj>() {
        brain.set("_aim_style", &style.get("rev"));
        aim.set("reach_k", &style.get("reach_k"));
        aim.set("burst_k", &style.get("burst_k"));
    }
}

pub(super) fn lod(brain: &mut Obj, world: &Obj) {
    if let Ok(mut mind) = brain.get("_mind").try_to::<Mind>() {
        record(
            brain,
            world,
            &[("_lod_far", "sight_far"), ("_lod_reuse", "sight_far_reuse")],
        );
        mind.bind_mut()
            .set_sight_lod(num(world, "sight_far"), num(world, "sight_far_reuse"));
    }
}

pub(super) fn rules(brain: &mut Obj, me: &Obj, p: &Obj, style: &Obj, settings: &Obj) {
    let Ok(mut mind) = brain.get("_mind").try_to::<Mind>() else {
        return;
    };
    set(brain, "_rules_settings", settings.clone());
    brain.set("_rules_rev", &settings.get("revision"));
    brain.set("_rules_style", &style.get("rev"));
    record(brain, me, &[("_rules_id", "id"), ("_rules_team", "team")]);
    brain.set("_rules_error", &p.get("aim_error"));
    let row = PackedFloat64Array::from([
        num(p, "fov") * 0.5,
        num(p, "sight"),
        num(p, "hearing"),
        num(p, "stop_to_shoot") + num(style, "stop_b"),
        num(p, "crouch") + num(style, "crouch_b"),
        num(p, "cover"),
        num(p, "hesitate"),
        num(p, "peek") + num(style, "peek_b"),
        num(p, "aggression") + num(style, "aggression_b"),
        num(p, "grenades"),
        num(p, "reaction"),
        num(p, "react_jitter"),
        num(p, "notice"),
        num(p, "aim_error"),
        num(p, "memory"),
    ]);
    mind.bind_mut()
        .set_rules(me.get("id").to(), me.get("team").to(), row);
}

fn calm(brain: &mut Obj, mind: &mut Mind, p: &Obj, turn: &Obj) {
    if brain.get("_mem_dirty").booleanize() {
        if BRAIN.own(brain) & 1 != 0 {
            brain.call("_memory_push", &[]);
        } else {
            super::sensed::push_stock(brain);
        }
    }
    if brain.get("_glance_held") != mind.to_variant() {
        let row = if let Ok(old) = brain.get("_glance_held").try_to::<Mind>() {
            let row = old.bind().glance_state();
            for (i, key) in ["_glance_next", "_glance_until", "_glance_off"]
                .iter()
                .enumerate()
            {
                set(brain, key, row[i]);
            }
            row
        } else {
            PackedFloat64Array::from([
                num(brain, "_glance_next"),
                num(brain, "_glance_until"),
                num(brain, "_glance_off"),
            ])
        };
        mind.bind_mut().glance_load(row);
        set(brain, "_glance_held", mind.clone());
    }
    if brain.get("_road_dirty").booleanize()
        || brain.get("_road_mind") != mind.to_variant()
        || brain.get("_road_goal") != brain.get("_route_goal")
    {
        if BRAIN.own(brain) & 2 != 0 {
            brain.call("_road_sync", &[]);
        } else {
            let goal = brain.get("_route_goal").to::<Vector3>();
            mind.bind_mut().road_load(
                goal,
                brain.get("_route").to(),
                brain.get("_route_rides").to(),
            );
            set(brain, "_road_mind", mind.clone());
            set(brain, "_road_goal", goal);
            set(brain, "_road_dirty", false);
        }
    }
    let base = [("_calm_memory", "memory"), ("_calm_glance", "glance")];
    let view = [
        ("_calm_prediction", "prediction"),
        ("_calm_smooth", "turn_smooth"),
        ("_calm_rate", "turn_rate"),
    ];
    if brain.get("_calm_mind") != mind.to_variant()
        || changed(brain, p, &base)
        || changed(brain, turn, &view)
    {
        set(brain, "_calm_mind", mind.clone());
        record(brain, p, &base);
        record(brain, turn, &view);
        mind.bind_mut().set_calm(
            num(p, "memory"),
            num(turn, "prediction"),
            num(turn, "turn_smooth"),
            num(turn, "turn_rate"),
            num(p, "glance"),
        );
    }
}

fn fight(
    brain: &mut Obj,
    mind: &mut Mind,
    p: &Obj,
    turn: &Obj,
    aim: &mut Obj,
    style: &Obj,
    settings: &Obj,
) -> bool {
    let solver = aim.get("aim_solver");
    if solver != aim.get("_solver_had") {
        mind.bind_mut().set_aim_solver(solver.to());
        aim.set("_solver_had", &solver);
    }
    if brain.get("_fight_mind") == mind.to_variant()
        && brain.get("_fight_settings") == settings.to_variant()
        && brain.get("_fight_rev") == settings.get("revision")
        && brain.get("_fight_style") == style.get("rev")
        && brain.get("_fight_engaged") == aim.get("engaged_at")
    {
        return true;
    }
    let burst = num(aim, "burst_k");
    let mut row = PackedFloat64Array::from([
        num(turn, "prediction"),
        num(turn, "track_lag"),
        num(turn, "overshoot"),
        num(turn, "aim_floor"),
        num(turn, "aim_settle"),
        num(turn, "fire_cone"),
        num(turn, "turn_smooth"),
        num(turn, "turn_rate"),
        num(turn, "max_range") * num(aim, "reach_k"),
        num(turn, "burst_range"),
        num(turn, "burst") * burst,
        num(turn, "burst_pause") / burst,
        num(p, "range") * num(style, "range_k"),
        num(p, "strafe") * num(style, "strafe_k"),
        num(p, "strafe_jitter"),
        num(p, "strafe_time"),
        num(p, "jump"),
    ]);
    if AIM.own(aim) != 0 {
        row = aim.call("_pack_profile", &vslice![&row, 0i64]).to();
    }
    set(brain, "_fight_row", row.clone());
    if !mind.bind_mut().set_fight(row) {
        return false;
    }
    set(brain, "_fight_mind", mind.clone());
    set(brain, "_fight_settings", settings.clone());
    brain.set("_fight_rev", &settings.get("revision"));
    brain.set("_fight_style", &style.get("rev"));
    brain.set("_fight_engaged", &aim.get("engaged_at"));
    true
}

pub(super) fn hand(part: &mut Obj, mind: &mut Mind, tricks: bool) {
    if part.get("_held") == mind.to_variant() {
        return;
    }
    if (if tricks {
        TRICKS.own(part)
    } else {
        UNSTICK.own(part)
    }) != 0
    {
        part.call("_hand_to", &[mind.to_variant()]);
        return;
    }
    let prior = part.get("_held").try_to::<Mind>().ok();
    let state = if let Some(prior) = prior {
        let state = if tricks {
            prior.bind().tricks_state()
        } else {
            prior.bind().unstick_state()
        };
        let r = state.as_slice();
        if tricks {
            set(part, "_phase", r[0] as i64);
            for (index, key) in [
                (1, "_at"),
                (2, "_until"),
                (3, "_look_at"),
                (4, "_quiet_until"),
                (9, "_duck_until"),
                (10, "_duck_next"),
                (11, "_air_next"),
            ] {
                set(part, key, r[index]);
            }
            set(part, "_wall", crate::roster_tick::vec3(r, 5));
            set(part, "_chain", r[8] != 0.0);
            set(part, "_was_crouch", r[12] != 0.0);
        } else {
            set(part, "level", r[0] as i64);
            set(part, "_anchor", crate::roster_tick::vec3(r, 2));
            for (index, key) in [
                (1, "_stuck_since"),
                (5, "_anchor_at"),
                (6, "_pushed"),
                (7, "_seen"),
                (8, "_side"),
            ] {
                set(part, key, r[index]);
            }
        }
        state
    } else if tricks {
        let wall = part.get("_wall").to::<Vector3>();
        PackedFloat64Array::from([
            num(part, "_phase"),
            num(part, "_at"),
            num(part, "_until"),
            num(part, "_look_at"),
            num(part, "_quiet_until"),
            wall.x as f64,
            wall.y as f64,
            wall.z as f64,
            flag(part, "_chain"),
            num(part, "_duck_until"),
            num(part, "_duck_next"),
            num(part, "_air_next"),
            flag(part, "_was_crouch"),
        ])
    } else {
        let anchor = part.get("_anchor").to::<Vector3>();
        PackedFloat64Array::from([
            num(part, "level"),
            num(part, "_stuck_since"),
            anchor.x as f64,
            anchor.y as f64,
            anchor.z as f64,
            num(part, "_anchor_at"),
            num(part, "_pushed"),
            num(part, "_seen"),
            num(part, "_side"),
        ])
    };
    if tricks {
        mind.bind_mut().tricks_load(state);
    } else {
        mind.bind_mut().unstick_load(state);
    }
    set(part, "_held", mind.clone());
}

pub(super) fn body(brain: &mut Obj, p: &Obj) -> Option<bool> {
    let mut mind = brain.get("_mind").try_to::<Mind>().ok()?;
    let mut aim = brain.get("aim").try_to::<Obj>().ok()?;
    if aim.get("_n") != mind.to_variant() {
        return Some(false);
    }
    let mut style = brain.get("style").try_to::<Obj>().ok()?;
    let settings = brain.get("settings").try_to::<Obj>().ok()?;
    let turn = aim
        .get("settings")
        .try_to::<Obj>()
        .ok()?
        .get("profile")
        .try_to::<Obj>()
        .ok()?;
    let mut tricks = brain.get("tricks").try_to::<Obj>().ok()?;
    let mut unstick = brain.get("_unstick").try_to::<Obj>().ok()?;
    if style.get("active").booleanize() && !super::style::home(&mut style, &mut mind) {
        return Some(false);
    }
    calm(brain, &mut mind, p, &turn);
    if !fight(brain, &mut mind, p, &turn, &mut aim, &style, &settings) {
        return Some(false);
    }
    hand(&mut tricks, &mut mind, true);
    hand(&mut unstick, &mut mind, false);
    if brain.get("_think_mind") != mind.to_variant()
        || brain.get("_think_settings") != settings.to_variant()
        || brain.get("_think_rev") != settings.get("revision")
        || brain.get("_think_slide") != tricks.get("slide_speed")
    {
        let row = PackedFloat64Array::from([
            num(p, "jump"),
            num(p, "trick_chain"),
            num(p, "cover_crouch"),
            num(p, "trick_delay"),
            num(p, "air_jump"),
            num(p, "wall_run"),
            num(p, "slide"),
            num(&tricks, "slide_speed"),
            num(p, "stranded_sec"),
        ]);
        set(brain, "_think_row", row.clone());
        if !mind.bind_mut().set_think(row) {
            return Some(false);
        }
        set(brain, "_think_mind", mind.clone());
        set(brain, "_think_settings", settings.clone());
        brain.set("_think_rev", &settings.get("revision"));
        brain.set("_think_slide", &tricks.get("slide_speed"));
    }
    if brain.get("_body_mind") != mind.to_variant() {
        let row = PackedFloat64Array::from([
            num(&aim, "react_at"),
            num(&aim, "engaged_at"),
            num(&aim, "first_shot_at"),
            num(&aim, "first_shot_error"),
            num(brain, "_strafe"),
            num(brain, "_strafe_until"),
            num(brain, "_strafe_eased"),
            num(brain, "_hesitate_until"),
            flag(brain, "_roll_stop"),
            flag(brain, "_roll_crouch"),
            flag(brain, "_roll_cover"),
        ]);
        set(brain, "_body_row", row.clone());
        if !mind.bind_mut().body_load(row) {
            return Some(false);
        }
        set(brain, "_body_mind", mind);
    }
    Some(true)
}

#[godot_api(secondary)]
impl GSSimBotMind {
    #[func(gd_self)]
    fn take_style(_this: Gd<Self>, mut brain: Obj, style: Obj) {
        aim(&mut brain, &style);
    }

    #[func(gd_self)]
    fn take_lod(_this: Gd<Self>, mut brain: Obj, world: Obj) {
        lod(&mut brain, &world);
    }

    #[func(gd_self)]
    fn take_rules(_this: Gd<Self>, mut brain: Obj, me: Obj, p: Obj) {
        let style = brain.get("style").to::<Obj>();
        let settings = brain.get("settings").to::<Obj>();
        rules(&mut brain, &me, &p, &style, &settings);
    }
}
