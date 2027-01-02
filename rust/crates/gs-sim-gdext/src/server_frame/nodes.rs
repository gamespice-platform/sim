// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{GSSimServerFrame, Obj};
use crate::stock::Stock;
use godot::classes::{Engine, INode, Node};
use godot::prelude::*;

static SERVER: Stock = Stock::new("gs_server_tick.gd", &[]);
static CONSOLE: Stock = Stock::new("gs_console_exec.gd", &[]);
static EVENTS: Stock = Stock::new("gs_event_bus.gd", &[]);
static RCON: Stock = Stock::new("gs_rcon_server.gd", &[]);
static STDIN: Stock = Stock::new("gs_stdin_console.gd", &[]);

#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimServerFrameNode {
    base: Base<Node>,
    runtime: Option<Gd<GSSimServerFrame>>,
}

#[godot_api]
impl INode for GSSimServerFrameNode {
    fn process(&mut self, delta: f64) {
        if Engine::singleton().is_editor_hint() {
            return;
        }
        let node = self.to_gd().upcast::<Object>();
        let runtime = self
            .runtime
            .get_or_insert_with(GSSimServerFrame::new_gd)
            .clone();
        let _free = self.base_mut();
        if SERVER.extends(&node) {
            GSSimServerFrame::server(runtime, node, delta);
        } else if CONSOLE.extends(&node) {
            GSSimServerFrame::console(runtime, node);
        } else if EVENTS.extends(&node) {
            GSSimServerFrame::events(runtime, node);
        } else if RCON.extends(&node) {
            GSSimServerFrame::rcon(runtime, node);
        } else if STDIN.extends(&node) {
            GSSimServerFrame::stdin(runtime, node, delta);
        }
    }
}

#[godot_api]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    fn _sweep_sessions(this: Gd<Self>) {
        super::sessions::sweep(&mut this.upcast::<Object>());
    }
    #[func(gd_self)]
    fn _broadcast_boards(this: Gd<Self>) {
        super::boards::broadcast(&mut this.upcast::<Object>());
    }
    #[func(gd_self)]
    fn _board_snapshot(this: Gd<Self>, session: Option<Obj>, trim: bool) -> VarDictionary {
        super::boards::snapshot(&mut this.upcast::<Object>(), session.as_ref(), trim)
    }
    #[func(gd_self)]
    fn _board_pages(this: Gd<Self>, session: Option<Obj>, seq: i64) -> Array<VarDictionary> {
        super::boards::pages(&mut this.upcast::<Object>(), session.as_ref(), seq)
    }
}
