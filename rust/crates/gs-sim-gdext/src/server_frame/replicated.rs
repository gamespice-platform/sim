use super::{Obj, nodes::GSSimServerFrameNode, packets, sessions, whole};
use crate::{game_frame::obj, stock::Stock};
use godot::prelude::*;
static CONSOLE: Stock = Stock::new("gs_console_registry.gd", &["replicated_values"]);
static CVAR: Stock = Stock::new("gs_convar.gd", &["has_flag", "get_string"]);
static WIRE: Stock = Stock::new("gs_server_wire.gd", &["_broadcast_replicated_cvar"]);
fn replicated(c: &mut Obj) -> bool {
    if CVAR.own(c) & 1 != 0 {
        return c.call("has_flag", vslice![4i64]).booleanize()
            && !c.call("has_flag", vslice![16i64]).booleanize();
    }
    whole(c, "flags") & 20 == 4
}
fn value(c: &mut Obj) -> GString {
    if CVAR.own(c) & 2 != 0 {
        c.call("get_string", &[]).stringify()
    } else {
        c.get("_value").stringify()
    }
}
fn values(console: &mut Obj) -> VarDictionary {
    if CONSOLE.own(console) & 1 != 0 {
        return console.call("replicated_values", &[]).to();
    }
    let mut data = VarDictionary::new();
    for row in console
        .get("_cvars")
        .to::<VarDictionary>()
        .values_array()
        .iter_shared()
    {
        if let Ok(mut c) = row.try_to::<Obj>()
            && replicated(&mut c)
        {
            data.set(&c.get("name"), &value(&mut c));
        }
    }
    data
}
fn publish(server: &mut Obj, mut c: Obj) {
    if !replicated(&mut c) {
        return;
    }
    let name = c.get("name").stringify();
    let value = value(&mut c);
    let mut values = VarDictionary::new();
    values.set(&name, &value);
    let payload = vdict! {"values"=>&values,"full"=>false};
    let mut sent = 0i64;
    for session in sessions::sessions(server, false) {
        if matches!(whole(&session, "state"), 3 | 4)
            && packets::send(
                server,
                whole(&session, "peer_id"),
                &StringName::from("cvars"),
                payload.clone(),
                0,
            )
        {
            sent += 1
        }
    }
    crate::log_line::line(
        "debug",
        "server",
        "replicated cvar sent",
        &vdict! {"cvar"=>name.to_string(),"value"=>value.to_string(),"clients"=>sent},
    );
}
fn change(server: &mut Obj, c: Obj) {
    if WIRE.own(server) & 1 != 0 {
        server.call("_broadcast_replicated_cvar", vslice![c]);
    } else {
        publish(server, c)
    }
}
pub(super) fn send(server: &mut Obj, session: Option<Obj>) -> bool {
    let (Some(session), Some(mut console)) = (session, obj(server, "console")) else {
        return false;
    };
    packets::send(
        server,
        whole(&session, "peer_id"),
        &StringName::from("cvars"),
        vdict! {"full"=>true,"values"=>&values(&mut console)},
        0,
    )
}
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    fn _send_replicated_cvars(this: Gd<Self>, session: Option<Obj>) -> bool {
        send(&mut this.upcast(), session)
    }
    #[func(gd_self)]
    fn _on_replicated_cvar_changed(this: Gd<Self>, c: Obj, _old_value: GString) {
        change(&mut this.upcast(), c)
    }
    #[func(gd_self)]
    fn _on_replicated_cvar_registered(this: Gd<Self>, c: Obj) {
        change(&mut this.upcast(), c)
    }
    #[func(gd_self)]
    fn _broadcast_replicated_cvar(this: Gd<Self>, c: Obj) {
        publish(&mut this.upcast(), c)
    }
}
