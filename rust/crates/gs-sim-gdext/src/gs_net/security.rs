//! The guard's hot path is a lookup, one window per rule and subject, and an
//! offence ladder with its own cooldown. Only a trip allocates a ledger record.
mod actions;
mod detectors;
mod manager;
mod rule;
mod subject;
mod watch;
mod window;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{Script, Time};
use godot::prelude::*;
type Obj = Gd<Object>;
fn int(o: &Obj, name: &str) -> i64 {
    o.get(name).try_to().unwrap_or_default()
}
fn table(o: &Obj, name: &str) -> VarDictionary {
    o.get(name).to()
}
fn now() -> i64 {
    Time::singleton().get_unix_time_from_system() as i64
}
fn ticks() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}
fn increment(o: &mut Obj, name: &str) {
    let raised = (int(o, name) + 1).to_variant();
    o.set(name, &raised)
}
fn build(factory: &Option<Gd<Script>>, args: &[Variant]) -> Option<Obj> {
    factory.as_ref()?.clone().call("new", args).try_to().ok()
}
