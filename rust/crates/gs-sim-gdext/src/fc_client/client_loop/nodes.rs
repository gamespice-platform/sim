//! Engine callbacks for the client and its presentation. Each runs on its original node so
//! process priority, pause mode and the client's loading and shutdown switches still apply.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use std::rc::Rc;

use godot::classes::InputEvent;
use godot::prelude::*;

use super::{GSSimFcClientLoop, Inner, NAMES, frame};

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcClientNode {
    inner: Option<Rc<Inner>>,
    base: Base<Node>,
}

#[godot_api]
impl GSSimFcClientNode {
    #[func(gd_self)]
    fn _on_local_spawn(this: Gd<Self>, at: Transform3D) {
        super::spawn::local(&mut this.upcast(), at);
    }
    #[func(gd_self)]
    fn _ask_respawn(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_ask_respawn");
        super::input::ask_respawn(&mut this.upcast());
    }
    #[func(gd_self)]
    fn toggle_roam(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "toggle_roam");
        crate::fc_client::spectator::toggle(&mut this.upcast());
    }
    #[func(gd_self)]
    fn is_roaming(this: Gd<Self>) -> bool {
        crate::fc_client::spectator::roaming(&this.upcast())
    }
    #[func(gd_self)]
    fn _watching_other(this: Gd<Self>) -> bool {
        crate::fc_client::spectator::other(&this.upcast())
    }
    #[func(gd_self)]
    fn _new_free_cam(this: Gd<Self>, current: Transform3D) {
        let _entered = crate::stock::entered(&this, "_new_free_cam");
        crate::fc_client::spectator::new_camera(&mut this.upcast(), current);
    }
    #[func]
    fn configure_client(&mut self, parts: VarDictionary) {
        let mut runner = GSSimFcClientLoop::new_gd();
        runner.bind_mut().setup(parts);
        self.inner = runner.bind().inner.clone();
    }

    #[func]
    fn _press_action(&mut self, event: Gd<InputEvent>) {
        let Some(inner) = self.inner.clone() else {
            return;
        };
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        inner.press(&mut client, &event);
    }

    #[func]
    fn _ask_prop(&mut self, action: i64) {
        let _entered = crate::stock::entered(&self.to_gd(), "_ask_prop");
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        super::input::ask_prop(&mut client, action);
    }

    #[func]
    fn _cycled_slot(&mut self, step: i64) -> i64 {
        let _entered = crate::stock::entered(&self.to_gd(), "_cycled_slot");
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        super::input::cycled_slot(&mut client, step)
    }

    #[func]
    fn cycle_scope_zoom(&mut self) -> i64 {
        let _entered = crate::stock::entered(&self.to_gd(), "cycle_scope_zoom");
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        super::input::cycle_scope_zoom(&mut client)
    }

    #[func]
    fn _scoped(&mut self) -> bool {
        let _entered = crate::stock::entered(&self.to_gd(), "_scoped");
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        super::input::scoped(&mut client)
    }

    #[func]
    fn _menu_open(&self) -> bool {
        Inner::stock_menu_open(&self.to_gd().upcast())
    }
}

#[godot_api]
impl INode for GSSimFcClientNode {
    fn input(&mut self, event: Gd<InputEvent>) {
        let Some(inner) = self.inner.clone() else {
            return;
        };
        let client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        inner.heal_shift(&client, &event);
    }

    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let Some(inner) = self.inner.clone() else {
            return;
        };
        let client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        inner.unhandled(client, event);
    }

    fn process(&mut self, delta: f64) {
        let Some(inner) = self.inner.clone() else {
            return;
        };
        let client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        inner.frame(&client, delta);
    }

    fn physics_process(&mut self, delta: f64) {
        let Some(inner) = self.inner.clone() else {
            return;
        };
        let client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        inner.tick(&client, delta);
    }
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcPresentationNode {
    announcer: Option<Gd<Object>>,
    base: Base<Node>,
}

#[godot_api]
impl GSSimFcPresentationNode {
    #[func]
    fn configure_announcer(&mut self, announcer: Gd<Object>) {
        self.announcer = Some(announcer);
    }
}

#[godot_api]
impl INode for GSSimFcPresentationNode {
    fn process(&mut self, _delta: f64) {
        let Some(announcer) = self.announcer.clone() else {
            return;
        };
        let presentation = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        frame::idle(&presentation, &announcer, &NAMES.with(Rc::clone));
    }
}
