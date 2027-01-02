//! Recorded gun changes, wrapped shot counts and crosshair feedback.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::{CanvasLayer, ICanvasLayer, Node3D, Time};
static SCREEN: Stock = Stock::new(
    "fc_kill_pov_view.gd",
    &[
        "_hold_gun",
        "_weapon_in",
        "_fire",
        "_say_ammo",
        "_fired",
        "_fire_fx",
    ],
);
static RECOIL: Stock = Stock::new(
    "fc_kill_pov_recoil.gd",
    &["shots", "_one", "kick", "_new_weapon"],
);
use crate::fc_client::recoil::kick_spring;
static RULES: Stock = Stock::new("gs_weapon_recoil_rules.gd", &["apply", "posture"]);
static CROSS: Stock = Stock::new("gs_crosshair.gd", &["set_aim", "set_spread", "flash_hit"]);
static HANDS: Stock = Stock::new(
    "aw_view_model.gd",
    &[
        "aim",
        "drive",
        "_process",
        "aim_fov_scale",
        "arms_hidden_by_scope",
    ],
);
static ARMS: Stock = Stock::new("gs_player_view_arms.gd", &["tick"]);

#[cfg(feature = "arms")]
mod look;
pub(super) mod mount;
#[cfg(feature = "arms")]
mod pool;
mod rig;
#[cfg(feature = "motor")]
mod warm;

fn recorded(screen: &Script, hash: f32) -> StringName {
    let (Some(roles), Some(art)) = (obj(screen, "_replay_roles"), obj(screen, "_replay_art"))
    else {
        return StringName::default();
    };
    let Ok(names) = screen
        .get("_replay_names")
        .try_to::<Gd<crate::fc_tick::weapon_names::GSSimFcWeaponNames>>()
    else {
        return StringName::default();
    };
    names.bind().of(f64::from(hash), roles, art)
}
pub(super) fn weapon(screen: &Script, hash: f32) -> StringName {
    if SCREEN.own(screen) & 2 != 0 {
        return screen.clone().call("_weapon_in", vslice![hash]).to();
    }
    let selected = screen.get("kill_weapon").to::<StringName>();
    if !selected.is_empty() {
        return selected;
    }
    recorded(screen, hash)
}
pub(super) fn hold(screen: &Script, hash: f32) {
    if SCREEN.own(screen) & 1 != 0 {
        screen.clone().call("_hold_gun", vslice![hash]);
        return;
    }
    let selected = screen.get("kill_weapon").to::<StringName>();
    let id = recorded(screen, hash);
    let other = !selected.is_empty() && !id.is_empty() && id != selected;
    let gun = if selected.is_empty() { id } else { selected };
    let mut screen = screen.clone();
    screen.set("_gun_id", &gun.to_variant());
    screen.set("_gun_other", &other.to_variant());
    let Some(mut hands) = obj(&screen, "hands").filter(|_| !gun.is_empty()) else {
        return;
    };
    let Some(mut table) = obj(&screen, "_replay_art") else {
        return;
    };
    let cache = table.get("_table").to::<AnyDictionary>();
    let rows = if cache.is_empty() || table.get("_built_pending").booleanize() {
        table.call("table", &[]).to::<AnyDictionary>()
    } else {
        cache
    };
    let Some(art) = rows.get(&gun).and_then(|row| row.try_to::<Script>().ok()) else {
        return;
    };
    if hands.get("_id") == gun.to_variant() && hands.get("_source_art") == art.to_variant() {
        return;
    }
    if !rig::swap(&mut screen, &gun, Some(&art), false) {
        crate::gs_weapon::hand_model::equip(&mut hands, Some(art), false);
    }
}
pub(super) fn view(
    hands: &Script,
    aim: bool,
    turned: Vector2,
    speed: f32,
    grounded: bool,
    crouched: bool,
) {
    let mut view = hands.clone();
    let own = HANDS.own(hands);
    if own & 1 != 0 {
        view.call("aim", vslice![aim]);
    } else {
        view.set("_aim_held", &aim.to_variant());
    }
    if own & 2 != 0 {
        view.call("drive", vslice![turned, speed, grounded, crouched]);
    } else {
        crate::gs_weapon::aw_view::drive(
            &mut view,
            turned,
            f64::from(speed),
            grounded,
            crouched,
            f64::NAN,
        );
    }
}
pub(super) fn draw(hands: &Script, delta: f64) {
    #[cfg(all(feature = "world_hold", feature = "net_history"))]
    if HANDS.own(hands) & 4 == 0
        && let Some(frame) = crate::view_frame::native(hands)
        && let Ok(node) = hands.clone().try_cast::<Node3D>()
    {
        crate::view_frame::GSSimViewModelFrame::frame(frame, node, delta);
        return;
    }
    hands.clone().call("_process", vslice![delta]);
}
pub(super) fn zoom(hands: &Script) -> f64 {
    #[cfg(all(feature = "world_hold", feature = "net_history"))]
    if HANDS.own(hands) & 8 == 0
        && let Some(frame) = crate::view_frame::native(hands)
        && let Ok(node) = hands.clone().try_cast::<Node3D>()
    {
        return crate::view_frame::GSSimViewModelFrame::aim_fov_scale(frame, node);
    }
    hands
        .clone()
        .call("aim_fov_scale", &[])
        .try_to_relaxed()
        .unwrap_or(1.)
}
pub(super) fn hidden(hands: &Script) -> bool {
    #[cfg(all(feature = "world_hold", feature = "net_history"))]
    if HANDS.own(hands) & 16 == 0
        && let Some(hidden) = crate::view_frame::arms_hidden(hands)
    {
        return hidden;
    }
    hands.clone().call("arms_hidden_by_scope", &[]).booleanize()
}
pub(super) fn arms(arms: &Script, speed: f32, delta: f64) {
    #[cfg(feature = "arms")]
    if ARMS.own(arms) == 0
        && let Ok(mut node) = arms.clone().try_cast::<Node3D>()
    {
        crate::arms_tick::pose(&mut node, f64::from(speed), delta);
        return;
    }
    arms.clone().call("tick", vslice![speed, delta]);
}
pub(super) fn cross(cross: &mut Script, aim: f32, spread: f32, hit: bool) {
    let own = CROSS.own(cross);
    if own & 1 != 0 {
        cross.call("set_aim", vslice![aim]);
    } else {
        cross.set("_aim", &aim.clamp(0., 1.).to_variant());
    }
    if own & 2 != 0 {
        cross.call("set_spread", vslice![spread]);
    } else {
        cross.set("_target_degrees", &spread.to_variant());
        if num(cross, "close_sec") <= 0. || f64::from(spread) >= num(cross, "_spread_degrees") {
            cross.set("_spread_degrees", &spread.to_variant());
        }
        if let Ok(mut item) = cross.clone().try_cast::<CanvasItem>() {
            item.queue_redraw();
        }
    }
    if hit {
        if own & 4 != 0 {
            cross.call("flash_hit", &[]);
        } else {
            let until = Time::singleton().get_ticks_msec() as i64
                + (num(cross, "hit_flash_sec") * 1000.) as i64;
            cross.set("_hit_until_ms", &until.to_variant());
            if let Ok(mut item) = cross.clone().try_cast::<CanvasItem>() {
                item.queue_redraw();
            }
        }
    }
}
pub(super) fn ammo(screen: &Script, mag: i64, reserve: i64, any: bool) {
    if SCREEN.own(screen) & 8 != 0 {
        screen.clone().call("_say_ammo", vslice![mag, reserve, any]);
        return;
    }
    if let Some(mut label) = obj(screen, "label") {
        let text = if any {
            format!("{mag} / {reserve}")
        } else {
            String::new()
        };
        label.set("text", &text.to_variant());
    }
}
/// The shots recorded since the last frame, not made yet.
struct Shots {
    count: i64,
    now: i64,
    interval: i64,
    tuning: Option<Script>,
}
impl Shots {
    fn make(
        &self,
        recoil: &mut Script,
        aux: &PackedFloat32Array,
        id: &StringName,
        index: i64,
    ) -> Option<Script> {
        let tick = self.now - (self.count - 1 - index) * self.interval;
        outcome(recoil, aux, id, self.tuning.as_ref(), tick)
    }
}
/// Steps the recoil's clock, weapon and shot count, and answers what was fired since.
fn shots(
    recoil: &mut Script,
    id: &StringName,
    aux: &PackedFloat32Array,
    delta: f64,
) -> Option<Shots> {
    let seq = aux.as_slice()[FIRE_SEQ];
    let clock = num(recoil, "_clock") + delta.max(0.);
    recoil.set("_clock", &clock.to_variant());
    if recoil.get("_id") != id.to_variant() {
        recoil.set("_id", &id.to_variant());
        if RECOIL.own(recoil) & 8 != 0 {
            recoil.call("_new_weapon", vslice![*id]);
        } else {
            recoil.get("_state").call("clear", &[]);
            if let Ok(on) = recoil.get("on_weapon").try_to::<Callable>()
                && on.is_valid()
            {
                on.call(vslice![*id]);
            }
        }
    }
    let prior = num(recoil, "_seq");
    recoil.set("_seq", &seq.to_variant());
    if prior < 0. || f64::from(seq) == prior {
        return None;
    }
    let rate = whole(recoil, "tick_rate");
    let def = obj(recoil, "catalogue")
        .and_then(|catalogue| catalogue.get("_by_id").try_to::<AnyDictionary>().ok())
        .and_then(|defs| defs.get(id))
        .and_then(|value| value.try_to::<Script>().ok());
    let interval = def
        .as_ref()
        .map_or(6, |def| whole(def, "use_interval_ticks").max(1));
    let tuning = def
        .as_ref()
        .and_then(|def| obj(def, "tuning"))
        .filter(|tuning| tuning.get("recoil_pitch").try_to::<f64>().is_ok());
    Some(Shots {
        count: (seq as i64 - prior as i64).rem_euclid(4096).min(8),
        now: (clock * rate as f64) as i64,
        interval,
        tuning,
    })
}
#[godot_api(secondary)]
impl GSSimFcKillScreen {
    /// The outcomes of the shots [param recoil] has not seen yet in the recorded floats [param aux] of weapon [param id].
    #[func]
    fn recoil_shots(
        mut recoil: Script,
        id: StringName,
        aux: PackedFloat32Array,
        delta: f64,
    ) -> VarArray {
        let mut out = VarArray::new();
        if let Some(run) = shots(&mut recoil, &id, &aux, delta) {
            for index in 0..run.count {
                if let Some(shot) = run.make(&mut recoil, &aux, &id, index) {
                    out.push(&shot.to_variant());
                }
            }
        }
        out
    }
}
pub(super) fn fire(screen: &Script, aux: &PackedFloat32Array, cam: &Gd<Camera3D>, delta: f64) {
    if SCREEN.own(screen) & 4 != 0 {
        screen.clone().call("_fire", vslice![*aux, *cam, delta]);
        return;
    }
    let Some(mut recoil) = obj(screen, "recoil") else {
        return;
    };
    let id = recorded(screen, aux.as_slice()[WEAPON]);
    let Some(run) = shots(&mut recoil, &id, aux, delta) else {
        return;
    };
    if flag(screen, "_gun_other") {
        return;
    }
    for index in 0..run.count {
        let Some(outcome) = run.make(&mut recoil, aux, &id, index) else {
            continue;
        };
        let gun = screen.get("_gun_id");
        if SCREEN.own(screen) & 16 != 0 {
            screen.clone().call("_fired", vslice![gun, outcome, *cam]);
            continue;
        }
        let Some(mut hands) =
            obj(screen, "hands").and_then(|hands| hands.try_cast::<Node3D>().ok())
        else {
            continue;
        };
        crate::gs_weapon::view_shot::on_used(&mut hands, &outcome);
        if RECOIL.own(&recoil) & 4 != 0 {
            recoil.call("kick", vslice![outcome]);
        } else if let Some(mut spring) = obj(&recoil, "_recoil") {
            kick_spring(&mut spring, &outcome);
        }
        if obj(screen, "flashes").is_some() {
            if SCREEN.own(screen) & 32 != 0 {
                screen.clone().call("_fire_fx", vslice![gun, outcome, *cam]);
            } else {
                crate::gs_weapon::record::replay(screen, gun.to(), outcome, cam.clone());
            }
        }
    }
}
fn outcome(
    recoil: &mut Script,
    aux: &PackedFloat32Array,
    id: &StringName,
    tuning: Option<&Script>,
    tick: i64,
) -> Option<Script> {
    if RECOIL.own(recoil) & 2 != 0 {
        return recoil
            .call("_one", vslice![*aux, *id, tuning.cloned(), tick])
            .try_to()
            .ok();
    }
    let mut shot = obj(recoil, "_outcome_type")?
        .call("new", &[])
        .try_to::<Script>()
        .ok()?;
    shot.set("used", &true.to_variant());
    shot.set("kind", &recoil.get("_shot_kind"));
    let a = aux.as_slice();
    let bits = a[FLAGS] as i64;
    let recorded = Vector2::new(a[8], a[9]);
    if let (Some(mut rules), Some(tuning)) = (obj(recoil, "rules"), tuning) {
        if RULES.extends(&rules) && RULES.own(&rules) == 0 {
            let posture = gs_sim_weapon::Posture {
                tick,
                aiming: a[ADS] > 0.5,
                crouched: bits & CROUCHED != 0,
                airborne: bits & GROUNDED == 0 && a[SPEED] != 0.,
                speed: f64::from(a[SPEED]),
                ..gs_sim_weapon::Posture::SETTLED
            };
            crate::gs_weapon::uses::replay_recoil(
                &rules,
                tuning,
                recoil.get("_state").to(),
                posture,
                id,
                whole(recoil, "tick_rate"),
                &mut shot,
            );
        } else {
            let mut ctx = obj(recoil, "_context_type")?
                .call("new", &[])
                .try_to::<Script>()
                .ok()?;
            ctx.set("tick", &tick.to_variant());
            ctx.set("aiming", &(a[ADS] > 0.5).to_variant());
            ctx.set("crouched", &(bits & CROUCHED != 0).to_variant());
            ctx.set(
                "airborne",
                &(bits & GROUNDED == 0 && a[SPEED] != 0.).to_variant(),
            );
            ctx.set("speed", &a[SPEED].to_variant());
            rules.call(
                "apply",
                vslice![
                    shot,
                    *tuning,
                    recoil.get("_state"),
                    ctx,
                    *id,
                    whole(recoil, "tick_rate")
                ],
            );
        }
        if recorded != Vector2::ZERO && bits & 4 != 0 {
            shot.set("recoil", &recorded.to_variant());
        }
    } else if recorded != Vector2::ZERO {
        shot.set("recoil", &recorded.to_variant());
        shot.set("recoil_signed", &(bits & 4 != 0).to_variant());
    } else if let Some(tuning) = tuning {
        let kick = Vector2::new(
            num(tuning, "recoil_pitch") as f32,
            num(tuning, "recoil_yaw") as f32,
        );
        shot.set("recoil", &kick.to_variant());
        shot.set("recoil_recovery", &tuning.get("recoil_recovery"));
    } else {
        shot.set("recoil", &Vector2::new(0.5, 0.1).to_variant());
    }
    Some(shot)
}
#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimFcKillViewNode {
    base: Base<CanvasLayer>,
}

#[godot_api]
impl GSSimFcKillViewNode {}
#[godot_api]
impl ICanvasLayer for GSSimFcKillViewNode {
    fn process(&mut self, _delta: f64) {
        let mut screen = self.to_gd().upcast::<Object>();
        let mut free = self.base_mut();
        if obj(&screen, "_building_arms").is_some() {
            #[cfg(feature = "arms")]
            pool::step(&mut screen);
            #[cfg(not(feature = "arms"))]
            screen.call("_step_arms", &[]);
        }
        if obj(&screen, "_building_arms").is_none() {
            let next = whole(&screen, "_next_killer");
            screen.set("_next_killer", &0i64.to_variant());
            free.set_process(false);
            if next != 0 {
                #[cfg(feature = "arms")]
                pool::prepare(&mut screen, next);
                #[cfg(not(feature = "arms"))]
                screen.call("prepare_killer_arms", vslice![next]);
            }
        }
    }
}
