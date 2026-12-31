//! The world's clock, the client's input and draw, the HUD and the rotor each
//! run on a native child of the node that owns their state.
use super::{frame, game::Obj, hud, input};
use crate::copter::GSSimCopter;
use crate::game_frame::num;
use crate::stock::Stock;
use godot::classes::{INode, Node, RigidBody3D};
use godot::prelude::*;

#[derive(Clone, Copy)]
enum Work {
    World,
    Client,
    Hud,
    Rotor,
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimCopterTicker {
    parent: Option<Obj>,
    work: Option<Work>,
}

#[godot_api]
impl INode for GSSimCopterTicker {
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        if matches!(self.work, Some(Work::Client))
            && let Some(client) = self.parent.clone().filter(Gd::is_instance_valid)
        {
            crate::game_input::armed(client, event, true);
        }
    }
    fn physics_process(&mut self, delta: f64) {
        let Some(mut parent) = self.parent.clone().filter(Gd::is_instance_valid) else {
            return;
        };
        match self.work {
            Some(Work::World) => GSSimCopter::physics(parent, delta),
            Some(Work::Client) => input::physics(&mut parent, delta),
            _ => {}
        }
    }
    fn process(&mut self, delta: f64) {
        let Some(mut parent) = self.parent.clone().filter(Gd::is_instance_valid) else {
            return;
        };
        match self.work {
            Some(Work::Client) => frame::frame(&mut parent, delta),
            Some(Work::Hud) => hud::frame(&mut parent, delta),
            Some(Work::Rotor) => {
                let Ok(body) = parent.clone().try_cast::<RigidBody3D>() else {
                    return;
                };
                let Ok(sim) = parent
                    .get("_native")
                    .try_to::<Obj>()
                    .and_then(|native| native.get("sim").try_to::<Gd<GSSimCopter>>())
                else {
                    return;
                };
                let speed = sim.bind().spin(
                    body,
                    parent.get("_rotor").try_to().ok(),
                    parent.get("_tail_rotor").try_to().ok(),
                    num(&parent, "_rotor_speed"),
                    7.0,
                    46.0,
                    delta,
                );
                parent.set("_rotor_speed", &speed.to_variant());
            }
            _ => {}
        }
    }
}

fn attach(mut parent: Gd<Node>, work: Work, physics: bool, process: bool) {
    let mut ticker = GSSimCopterTicker::new_alloc();
    {
        let mut state = ticker.bind_mut();
        state.parent = Some(parent.clone().upcast());
        state.work = Some(work);
    }
    parent.add_child(&ticker);
    ticker.set_process_unhandled_input(matches!(work, Some(Work::Client)));
    ticker.set_physics_process(physics);
    ticker.set_process(process);
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn attach_world(world: Gd<Node>) {
        static WORLD: Stock = Stock::new("sc_game.gd", &["_physics_process"]);
        attach(world.clone(), Work::World, WORLD.own(&world) == 0, false);
    }
    #[func]
    fn attach_client(client: Gd<Node>) {
        static CLIENT: Stock = Stock::new("sc_client.gd", &["_physics_process", "_process"]);
        let own = CLIENT.own(&client);
        attach(client, Work::Client, own & 1 == 0, own & 2 == 0);
    }
    #[func]
    fn attach_hud(hud: Gd<Node>) {
        static HUD: Stock = Stock::new("sc_hud.gd", &["_process"]);
        attach(hud.clone(), Work::Hud, false, HUD.own(&hud) == 0);
    }
    #[func]
    fn attach_rotor(body: Gd<Node>) {
        static ROTOR: Stock = Stock::new("sc_copter_body.gd", &["_process"]);
        attach(body.clone(), Work::Rotor, false, ROTOR.own(&body) == 0);
    }
}
