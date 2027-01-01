//! These child nodes run at the parent's place in the tree. The script still owns scene
//! construction and its public event handlers. There is no script process callback.
use super::map::{child, flag, num, real};
use super::view::GSSimWipeoutView;
use super::watch::GSSimWipeoutWatch;
use crate::stock::Stock;
use godot::classes::{INode, Node, Node3D, Time};
use godot::prelude::*;

type Obj = Gd<Object>;
static GAME: Stock = Stock::new("wo_game.gd", &["simulate", "_step"]);
static CLIENT: Stock = Stock::new("wo_client.gd", &["_physics_process", "_process"]);

#[derive(GodotClass)]
#[class(base=Node, init)]
pub struct GSSimWipeoutTicker {
    parent: Option<Obj>,
    work: Option<Work>,
}
#[derive(Clone, Copy)]
enum Work {
    Client,
    World,
    Crowd { cool: f64, calm: f64 },
    Weather,
}

#[godot_api]
impl INode for GSSimWipeoutTicker {
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        if matches!(self.work, Some(Work::Client))
            && let Some(client) = self.parent.clone().filter(Gd::is_instance_valid)
        {
            crate::game_input::armed(client, event, false);
        }
    }
    fn physics_process(&mut self, delta: f64) {
        let Some(mut parent) = self.parent.clone().filter(Gd::is_instance_valid) else {
            return;
        };
        match self.work {
            Some(Work::World) => {
                if !flag(&parent, "authoritative")
                    || flag(&parent, "external_tick")
                    || child(&parent, "match_node").is_none()
                {
                    return;
                }
                let hooks = GAME.own(&parent);
                if hooks & 1 != 0 {
                    parent.call("simulate", vslice![delta]);
                    return;
                }
                let tick = num(&parent, "_tick") + 1;
                parent.set("_tick", &tick.to_variant());
                if hooks & 2 != 0 {
                    parent.call("_step", vslice![delta]);
                } else {
                    super::game::step(&mut parent, delta);
                }
            }
            Some(Work::Client) => {
                if let Ok(view) = parent.get("_frame").try_to::<Gd<GSSimWipeoutView>>() {
                    view.bind().physics(&mut parent, delta);
                }
            }
            _ => {}
        }
    }

    fn process(&mut self, delta: f64) {
        let Some(mut parent) = self.parent.clone().filter(Gd::is_instance_valid) else {
            return;
        };
        match self.work {
            Some(Work::Client) => {
                if let Ok(view) = parent.get("_frame").try_to::<Gd<GSSimWipeoutView>>() {
                    view.bind().draw(&mut parent, delta);
                }
            }
            Some(Work::Crowd { cool, calm }) => {
                if !flag(&parent, "draw_world") {
                    return;
                }
                let excitement = (real(&parent, "excitement") - cool * delta).max(calm);
                parent.set("excitement", &excitement.to_variant());
                if let Ok(view) = parent.get("_view").try_to::<Gd<GSSimWipeoutView>>() {
                    view.bind().crowd(
                        parent.get("_crowd_materials").to(),
                        parent.get("_flags").to(),
                        excitement,
                        Time::singleton().get_ticks_msec() as f64 / 1000.,
                    );
                }
            }
            Some(Work::Weather) => weather(&mut parent, delta),
            _ => {}
        }
    }
}

fn weather(view: &mut Obj, delta: f64) {
    let Some(stage) = child(view, "stage") else {
        return;
    };
    let tick = view.get("tick_fn").to::<Callable>();
    let now = if !tick.is_valid() {
        -1
    } else if tick
        .method_name()
        .is_some_and(|method| method == "current_tick")
        && let Some(game) = tick.object().filter(|game| GAME.extends(game))
    {
        num(&game, "_tick")
    } else {
        tick.call(&[]).try_to_relaxed().unwrap_or(-1)
    };
    let stormy = if let Ok(mut bolts) = view
        .get("_bolts")
        .try_to::<Gd<crate::strike_bolts::GSSimStrikeBolts>>()
    {
        bolts
            .bind_mut()
            .step(view.clone().cast::<Node3D>(), stage.clone(), now, delta)
    } else {
        !stage
            .get("strikes")
            .to::<godot::builtin::AnyArray>()
            .is_empty()
    };
    let Some(mut rain) = child(view, "_weather") else {
        return;
    };
    if flag(view, "_stormy") != stormy {
        view.set("_stormy", &stormy.to_variant());
        if stormy {
            let doc = view.get("doc_for").to::<Callable>().call(vslice![stage]);
            rain.call("apply", &[doc]);
        } else {
            rain.call("clear", &[]);
        }
    }
    #[cfg(feature = "weather")]
    if stormy
        && let Some(camera) = child(view, "camera")
        && let Ok(native) = rain
            .get("_native")
            .try_to::<Gd<crate::weather_live::GSSimWeather>>()
    {
        native.bind().advance(
            rain.cast::<Node3D>(),
            delta,
            camera.get("global_position").to(),
            -1.,
        );
    }
}

fn attach(mut parent: Gd<Node>, work: Work, physics: bool, process: bool) {
    let mut ticker = GSSimWipeoutTicker::new_alloc();
    {
        let mut state = ticker.bind_mut();
        state.parent = Some(parent.clone().upcast());
        state.work = Some(work);
    }
    parent.add_child(&ticker);
    ticker.set_process_unhandled_input(matches!(work, Work::Client));
    ticker.set_physics_process(physics);
    ticker.set_process(process);
}

#[godot_api(secondary)]
impl GSSimWipeoutWatch {
    #[func]
    fn attach_world(game: Gd<Node>) {
        attach(game, Work::World, true, false);
    }
    #[func]
    fn attach_weather(view: Gd<Node>) {
        attach(view, Work::Weather, false, true);
    }
}

#[godot_api(secondary)]
impl GSSimWipeoutView {
    #[func]
    fn attach_client(&self, client: Gd<Node>) {
        let own = CLIENT.own(&client.clone().upcast::<Object>());
        attach(client, Work::Client, own & 1 == 0, own & 2 == 0);
    }
    #[func]
    fn attach_course(&self, course: Gd<Node>, cool: f64, calm: f64) {
        attach(course, Work::Crowd { cool, calm }, false, true);
    }
}
