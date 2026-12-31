mod manager;
mod record;
mod store;
mod subject;
use crate::{game_frame::obj, stock::Stock};
use godot::classes::{Script, Time};
use godot::prelude::*;
pub(crate) use manager::{admission, muted, subject_key};
type Obj = Gd<Object>;
fn field(o: &Obj, name: &str) -> i64 {
    o.get(name).try_to().unwrap_or_default()
}
fn now() -> i64 {
    Time::singleton().get_unix_time_from_system() as i64
}
fn table(o: &Obj, name: &str) -> VarDictionary {
    o.get(name).to()
}
thread_local! {
 static RESULT:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_result.gd").ok();
 static ERROR:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_error.gd").ok();
}
fn new(script: &Option<Gd<Script>>) -> Option<Obj> {
    script.as_ref()?.clone().call("new", &[]).try_to().ok()
}
pub(crate) fn success(value: Variant) -> Option<Obj> {
    let mut result = RESULT.with(new)?;
    result.set("ok", &true.to_variant());
    result.set("_value", &value);
    Some(result)
}
pub(crate) fn fail(code: &str, message: &str, detail: &str) -> Option<Obj> {
    let mut result = RESULT.with(new)?;
    let mut error = ERROR.with(new)?;
    error.set("code", &code.to_variant());
    error.set("message", &message.to_variant());
    error.set("detail", &detail.to_variant());
    result.set("error", &error.to_variant());
    Some(result)
}
