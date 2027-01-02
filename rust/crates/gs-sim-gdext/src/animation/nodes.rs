//! Native animation entry points. The graph and thresholds remain editable
//! on the same resources as before.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{locomotion::GSSimLocomotion, machine::GSSimAnimMachine};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::AnimationPlayer;
use godot::prelude::*;

type Obj = Gd<Object>;

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimAnimationLocomotionNode {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimAnimationLocomotionNode {
    #[func(gd_self)]
    fn advance(
        this: Gd<Self>,
        motion: AnyDictionary,
        delta: f64,
        #[opt(default=f64::NAN)] speed_now: f64,
    ) -> StringName {
        let mut state = this.upcast::<Object>();
        let Some(mut mind) =
            obj(&state, "_mind").and_then(|m| m.try_cast::<GSSimLocomotion>().ok())
        else {
            return state.get("_state").to();
        };
        let next = mind.bind_mut().advance(
            motion,
            delta,
            speed_now,
            num(&state, "run_speed"),
            num(&state, "run_exit_speed"),
            num(&state, "move_speed"),
            num(&state, "move_exit_speed"),
            num(&state, "air_grace"),
            num(&state, "jump_speed"),
            num(&state, "land_time"),
            num(&state, "land_threshold"),
            num(&state, "land_stride_speed"),
        );
        state.set("_state", &next.to_variant());
        next
    }
    #[func]
    fn state(&self) -> StringName {
        self.base().get("_state").to()
    }
    #[func]
    fn is_airborne(&self) -> bool {
        let state = self.state();
        state == "jump" || state == "fall"
    }
    #[func]
    fn is_moving(&self) -> bool {
        let state = self.state();
        ["walk", "run", "crouch_walk"]
            .iter()
            .any(|name| state == *name)
    }
    #[func]
    fn forget_state(&mut self) {
        self.base_mut()
            .set("_state", &StringName::from("idle").to_variant());
        if let Ok(mut mind) = self.base().get("_mind").try_to::<Gd<GSSimLocomotion>>() {
            mind.bind_mut().forget();
        }
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimAnimationMachineNode {
    base: Base<RefCounted>,
}

fn machine(owner: &Obj) -> Option<Gd<GSSimAnimMachine>> {
    owner.get("_native").try_to().ok()
}

fn drive(
    owner: Obj,
    player: Gd<AnimationPlayer>,
    shown: StringName,
    params: AnyDictionary,
    delta: f64,
) -> StringName {
    let (Some(native), Some(config)) = (machine(&owner), obj(&owner, "config")) else {
        return StringName::default();
    };
    GSSimAnimMachine::drive(native, owner, config, player, shown, params, delta)
}

#[godot_api]
impl GSSimAnimationMachineNode {
    #[func]
    fn trigger(&mut self, name: StringName) {
        if let Ok(mut native) = self.base().get("_native").try_to::<Gd<GSSimAnimMachine>>() {
            native.bind_mut().trigger(name);
        }
    }
    #[func(gd_self)]
    fn tick(this: Gd<Self>, params: AnyDictionary, delta: f64) -> StringName {
        let owner = this.upcast::<Object>();
        let (Some(native), Some(config)) = (machine(&owner), obj(&owner, "config")) else {
            return obj(&owner, "graph")
                .map_or_else(StringName::default, |g| g.get("initial").to());
        };
        GSSimAnimMachine::tick(native, owner, config, params, delta)
    }
    #[func(gd_self)]
    fn drive(
        this: Gd<Self>,
        player: Gd<AnimationPlayer>,
        shown: StringName,
        params: AnyDictionary,
        delta: f64,
    ) -> StringName {
        drive(this.upcast(), player, shown, params, delta)
    }
    #[func]
    fn blend_weight(&self) -> f64 {
        self.base()
            .get("_native")
            .try_to::<Gd<GSSimAnimMachine>>()
            .map_or(1.0, |m| m.bind().blend_weight())
    }
    #[func]
    fn clip(&self) -> StringName {
        self.base()
            .get("_native")
            .try_to::<Gd<GSSimAnimMachine>>()
            .map_or_else(|_| StringName::default(), |m| m.bind().clip())
    }
    #[func]
    fn speed(&self) -> f64 {
        let scale = num(&self.base().get("config").to::<Obj>(), "speed_scale");
        self.base()
            .get("_native")
            .try_to::<Gd<GSSimAnimMachine>>()
            .map_or(scale, |m| m.bind().speed() * scale)
    }
    #[func]
    fn pose(&self) -> VarDictionary {
        let Ok(m) = self.base().get("_native").try_to::<Gd<GSSimAnimMachine>>() else {
            return self.base().get("_no_pose").to();
        };
        let scale = num(&self.base().get("config").to::<Obj>(), "speed_scale");
        m.bind().pose(scale)
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimAnimationPlayerViewNode {
    base: Base<Node>,
}

#[godot_api]
impl GSSimAnimationPlayerViewNode {
    #[func(gd_self)]
    fn drive(this: Gd<Self>, params: AnyDictionary, delta: f64) -> StringName {
        let mut view = this.upcast::<Object>();
        let Some(mut owner) = obj(&view, "machine") else {
            return StringName::default();
        };
        let Some(player) = obj(&view, "player").and_then(|p| p.try_cast::<AnimationPlayer>().ok())
        else {
            return StringName::default();
        };
        let shown = view.get("_clip").to::<StringName>();
        static MACHINE: Stock = Stock::new("gs_animation_machine.gd", &["drive"]);
        let clip = if MACHINE.extends(&owner) && MACHINE.own(&owner) == 0 {
            drive(owner, player, shown.clone(), params, delta)
        } else {
            owner
                .call("drive", vslice![player, shown, params, delta])
                .to()
        };
        if clip != StringName::default() && clip != shown {
            view.set("_clip", &clip.to_variant());
            view.emit_signal("clip_changed", vslice![clip]);
        }
        clip
    }
}
