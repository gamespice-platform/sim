// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, Stock, int, now, num, obj, subject, table};
use godot::classes::Node;
use godot::prelude::*;
static GUARD: Stock = Stock::new("gs_security_manager.gd", &["report_address"]);
fn report(watch: &Obj, name: &str, address: GString, detail: VarDictionary) {
    let Some(mut manager) = obj(watch, "guard") else {
        return;
    };
    if GUARD.own(&manager) != 0 {
        manager.call(
            "report_address",
            vslice![StringName::from(name), address, 1., detail],
        );
    } else {
        super::manager::report_address(&mut manager, name, address, detail)
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimSecurityWatch {
    base: Base<Node>,
}
#[godot_api]
impl GSSimSecurityWatch {
    #[func(gd_self)]
    fn _on_client_disconnected(this: Gd<Self>, session: Option<Obj>, _reason: GString) {
        crate::calls::hit("GSSimSecurityWatch._on_client_disconnected");
        let Some(session) = session else { return };
        let watch = this.upcast::<Object>();
        let raw = session.get("address").stringify();
        let address = subject::normalise(&raw);
        let mut connections = table(&watch, "_connected_at");
        let began = connections.get(&address).map_or(0, |v| v.to::<i64>());
        connections.remove(&address);
        if began <= 0 {
            return;
        }
        let duration = now() - began;
        let Some(config) = obj(&watch, "guard").and_then(|guard| obj(&guard, "config")) else {
            return;
        };
        if duration as f64 <= num(&config, "churn_window_sec") && int(&session, "spawned_at") <= 0 {
            report(
                &watch,
                "connect.churn",
                raw,
                vdict! {"lasted_sec"=>duration},
            )
        }
    }
    #[func(gd_self)]
    fn _on_rcon_auth_failed(this: Gd<Self>, address: GString, attempts: i64) {
        crate::calls::hit("GSSimSecurityWatch._on_rcon_auth_failed");
        report(
            &this.upcast(),
            "rcon.auth_failed",
            address,
            vdict! {"attempts"=>attempts},
        )
    }
    #[func(gd_self)]
    fn _on_rcon_command(this: Gd<Self>, address: GString, command: GString) {
        crate::calls::hit("GSSimSecurityWatch._on_rcon_command");
        report(
            &this.upcast(),
            "rcon.command",
            address,
            vdict! {"command"=>&command},
        )
    }
}
