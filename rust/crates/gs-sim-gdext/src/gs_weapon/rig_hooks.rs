//! The bodies behind a rig's event and posture hooks. A game still overrides the script method; the stock one is this.

use super::bridge;
use crate::names::{held, names, read, write};
use godot::prelude::*;

names!(Keys {
    _player,
    _view,
    _world,
    _fx,
    _picture,
    _shown,
    _shown_fit,
    _fx_origin_known,
    ads_rules,
    set_def_row,
    set_kick_params,
    _sprinting,
    equip,
    equipped,
    spin_stop,
    with_overrides,
    id,
    params,
    tags,
    thrown,
    accuracy_class,
    spread_aim,
    spread_hip,
    recoil_aim,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Tells the view model whether the carrier's posture this tick is a sprint.
pub(super) fn sprint(rig: &Gd<Object>) {
    KEYS.with(|k| {
        if let Some(mut player) = held::<Object>(rig, &k._player) {
            tell_sprint(rig, &bridge::sprinting(&mut player).to_variant());
        }
    });
}

/// `set_sprinting` on the rig's view, only when the sprint starts or ends.
pub(super) fn tell_sprint(rig: &Gd<Object>, on: &Variant) {
    KEYS.with(|k| {
        if let Some(mut view) = held::<Object>(rig, &k._view)
            && view.get(&k._sprinting) != *on
        {
            super::aw_view::sprint(&mut view, on);
        }
    });
}

static EMPTY: crate::stock::Stock = crate::stock::Stock::new(
    "aw_weapon_rig.gd",
    &["_empty_hand_shown", "_empty_hand_art"],
);
pub(super) fn empty_hand(rig: &mut Gd<Object>) -> bool {
    if !EMPTY.extends(rig) || EMPTY.own(rig) & 1 != 0 {
        return rig.call("_empty_hand_shown", &[]).booleanize();
    }
    rig.get("empty_hand_view").booleanize()
        && rig
            .get("arsenal")
            .try_to::<Gd<Object>>()
            .is_ok_and(|arsenal| !arsenal.get("_slots").to::<VarDictionary>().is_empty())
}

fn empty_art(rig: &mut Gd<Object>) -> Option<Gd<Object>> {
    if !EMPTY.extends(rig) || EMPTY.own(rig) & 2 != 0 {
        return rig.call("_empty_hand_art", &[]).try_to().ok();
    }
    let mut script = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/fc_weapons/art/aw_weapon_visual.gd",
    )
    .ok()?;
    let mut art = script.call("new", &[]).try_to::<Gd<Object>>().ok()?;
    let fists = StringName::from("fists").to_variant();
    art.set("id", &fists);
    art.set("pose", &fists);
    art.set("aim_enabled", &false.to_variant());
    Some(art)
}

/// The sprint carry over the hip hold by pose: offset in metres, then rotation in degrees.
pub(crate) fn sprint_carry(pose: &str) -> (Vector3, Vector3) {
    let (offset, turn) = match pose {
        "pistol" => ([-0.04, -0.02, 0.05], [28.0, 18.0, -14.0]),
        "melee" => ([0.05, -0.19, 0.03], [-22.0, -8.0, -5.0]),
        "thrown" => ([0.0, -0.14, 0.02], [-10.0, 0.0, 10.0]),
        "heavy" => ([-0.1, -0.18, 0.17], [-18.0, 36.0, -28.0]),
        _ => ([-0.1, -0.16, 0.16], [-14.0, 38.0, -24.0]),
    };
    let v = |a: [f32; 3]| Vector3::new(a[0] as real, a[1] as real, a[2] as real);
    (v(offset), v(turn))
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRigHooks {}

#[godot_api]
impl GSSimRigHooks {
    #[func]
    fn show_fitting(mut rig: Gd<Object>, arsenal: Gd<Object>) {
        super::aw_view::stock_fitting(&mut rig, &arsenal);
    }

    /// `AwWeaponRig._show_sprint`.
    #[func]
    fn show_sprint(rig: Gd<Object>) {
        crate::calls::hit("GSSimRigHooks.show_sprint");
        sprint(&rig);
    }

    /// `AwWeaponArtTable.sprint_view`: `[offset, rotation degrees]`.
    #[func]
    fn sprint_view(pose: StringName) -> VarArray {
        crate::calls::hit("GSSimRigHooks.sprint_view");
        let (offset, turn) = sprint_carry(&pose.to_string());
        let mut out = VarArray::new();
        out.push(&offset.to_variant());
        out.push(&turn.to_variant());
        out
    }

    /// The class's `spread_aim`, `spread_hip` and `recoil_aim` for ballistics that set none of their own.
    #[func]
    pub(super) fn class_preset(b: Gd<Object>, def: Gd<Object>) -> Vector3 {
        crate::calls::hit("GSSimRigHooks.class_preset");
        KEYS.with(|k| {
            let class = super::spread::accuracy_class(
                &b.get(&k.accuracy_class).to(),
                &def.get(&k.tags),
                &def.get(&k.id).to(),
            );
            let row = super::spread::accuracy_row(&class);
            let read = |key: &StringName| row.get(key).map_or(0.0, |v| v.to::<f64>() as real);
            Vector3::new(
                read(&k.spread_aim),
                read(&k.spread_hip),
                read(&k.recoil_aim),
            )
        })
    }

    /// The weapon in hand changed: the models, the aim row and the equip sound. `table` is the art table.
    #[func]
    pub(super) fn weapon_shown(
        mut rig: Gd<Object>,
        id: StringName,
        def: Option<Gd<Object>>,
        table: VarDictionary,
    ) {
        crate::calls::hit("GSSimRigHooks.weapon_shown");
        KEYS.with(|k| {
            write(&mut rig, &k._shown, id.clone());
            let mut art = table
                .get(&id.to_variant())
                .and_then(|v| v.try_to::<Gd<Object>>().ok());
            let params = def
                .as_ref()
                .and_then(|d| d.get(&k.params).try_to::<VarDictionary>().ok());
            // A profile's `extra: art:` overrides the table's art, as a figure's held gun does.
            let own = params
                .as_ref()
                .and_then(|p| p.get(&"art".to_variant()))
                .filter(|v| v.get_type() == VariantType::DICTIONARY);
            if let (Some(found), Some(own)) = (art.as_mut(), own) {
                art = super::appearance::overrides(found, own);
            }
            let mut view_art = art.clone();
            if view_art.is_none() && empty_hand(&mut rig) {
                view_art = empty_art(&mut rig);
            }
            if let Some(def) = def.as_ref()
                && let Some(mut rules) = held::<Object>(&rig, &k.ads_rules)
            {
                let row = params
                    .as_ref()
                    .and_then(|p| p.get(&"ads".to_variant()))
                    .unwrap_or_default();
                super::ads::set_row(&rules, &def.get(&k.id).to(), &row);
            }
            if let Some(mut view) = held::<Object>(&rig, &k._view) {
                #[cfg(feature = "world_hold")]
                super::hand_model::equip(&mut view, view_art, false);
                #[cfg(not(feature = "world_hold"))]
                view.call(&k.equip, &[view_art.to_variant()]);
                let kick = params.clone().unwrap_or_default();
                super::appearance::kick(&mut view, &kick);
            }
            if let Some(mut world) = held::<Object>(&rig, &k._world) {
                #[cfg(feature = "world_hold")]
                super::aw_build::equip(&mut world, art);
                #[cfg(not(feature = "world_hold"))]
                world.call(&k.equip, &[art.to_variant()]);
            }
            write(&mut rig, &k._shown_fit, GString::new());
            rig.emit_signal(&k.equipped, &[id.to_variant()]);
            if id.is_empty() || !read::<bool>(&rig, &k._fx_origin_known) {
                return;
            }
            if let Some(mut fx) = held::<Object>(&rig, &k._fx) {
                let thrown = def
                    .as_ref()
                    .is_some_and(|d| d.get(&k.tags).to::<Array<StringName>>().contains(&k.thrown));
                let at = super::aw_view::listen(&mut rig);
                if let Ok(mut fx) = fx.clone().try_cast::<Node3D>() {
                    super::sounds::play(
                        &mut fx,
                        &id,
                        at.to(),
                        super::sounds::Handling::Equip(thrown),
                    );
                } else {
                    fx.call("play_equip", &vslice![at, thrown, id]);
                }
            }
        });
    }

    /// Stops the spinning barrels and their sound.
    #[func]
    pub(super) fn stop_spin(rig: Gd<Object>) {
        crate::calls::hit("GSSimRigHooks.stop_spin");
        KEYS.with(|k| {
            if let Some(mut picture) = held::<Object>(&rig, &k._picture) {
                if let Ok(native) = picture
                    .clone()
                    .try_cast::<super::picture::GSSimRigPicture>()
                {
                    native.bind().spin_stop();
                } else {
                    picture.call(&k.spin_stop, &[]);
                }
            }
            if let Some(mut fx) = held::<Object>(&rig, &k._fx) {
                super::sounds::stop_spin(&mut fx);
            }
        });
    }

    /// Counts and shows [param outcome] as a use of [param rig]'s weapon, for a caller that made the outcome itself.
    #[func]
    fn record_use(rig: Gd<Object>, outcome: Gd<Object>) {
        crate::calls::hit("GSSimRigHooks.record_use");
        super::rig::record_use(rig, &outcome);
    }

    /// `AwViewModel.on_used`: the kick, the belt, the bolt and the round that left.
    #[func]
    fn view_used(mut view: Gd<Node3D>, outcome: Option<Gd<Object>>) {
        crate::calls::hit("GSSimRigHooks.view_used");
        if let Some(outcome) = outcome {
            super::view_shot::used(&mut view, &outcome);
        }
    }

    /// `AwWorldModel.on_fired`: somebody else's gun kicks and its shot is drawn.
    #[func]
    fn world_fired(mut model: Gd<Node3D>, recoil: Vector2, kind: i64, shown: bool) {
        crate::calls::hit("GSSimRigHooks.world_fired");
        super::world_shot::stock(&mut model, recoil, kind, shown);
    }

    /// `AwWorldModel.on_fired_at`: the same, flying to where the carrier looks.
    #[func]
    fn world_fired_at(
        mut model: Gd<Node3D>,
        recoil: Vector2,
        kind: i64,
        eye: Vector3,
        aim: Vector3,
    ) {
        crate::calls::hit("GSSimRigHooks.world_fired_at");
        super::world_shot::aimed(&mut model, recoil, kind, eye, aim);
    }

    /// `AwWorldModel.shot_transform`.
    #[func]
    fn world_line(model: Gd<Node3D>) -> Transform3D {
        crate::calls::hit("GSSimRigHooks.world_line");
        super::world_shot::line(&model)
    }

    /// `AwWorldModel.muzzle_transform`.
    #[func]
    fn world_muzzle(model: Gd<Node3D>) -> Transform3D {
        crate::calls::hit("GSSimRigHooks.world_muzzle");
        super::world_shot::mouth(&model)
    }

    /// Adds `GSSimRigTurn.take_phases`' ten numbers to the script's totals and returns them: microseconds, then calls.
    #[func]
    fn add_phases(
        mut us: PackedInt64Array,
        mut calls: PackedInt64Array,
    ) -> Array<PackedInt64Array> {
        crate::calls::hit("GSSimRigHooks.add_phases");
        let taken = super::rig_turn::phases();
        let split = us.len();
        for (i, n) in us.as_mut_slice().iter_mut().enumerate() {
            *n += taken.get(i).copied().unwrap_or(0);
        }
        for (i, n) in calls.as_mut_slice().iter_mut().enumerate() {
            *n += taken.get(split + i).copied().unwrap_or(0);
        }
        let mut out = Array::new();
        out.push(&us);
        out.push(&calls);
        out
    }
}
