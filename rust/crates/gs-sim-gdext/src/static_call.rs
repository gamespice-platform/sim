//! `GSSimStatic`: a static of this library as a `Callable` a signal or a field can hold. Written out in a script,
//! `GSSimVoteTick.humans_of` names the class's script-side wrapper, which has no method of that name, so that callable
//! can be called but `is_valid()` is false: `connect` refuses it, and whoever asks before calling takes it for unset.

use std::fmt;

use godot::builtin::RustCallable;
use godot::classes::ClassDb;
use godot::prelude::*;

/// Two of the same method are equal, so `is_connected` and `disconnect` find the one that was connected.
#[derive(PartialEq, Hash)]
struct StaticCall {
    class: StringName,
    method: StringName,
}

impl fmt::Display for StaticCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.class, self.method)
    }
}

impl RustCallable for StaticCall {
    fn invoke(&mut self, args: &[&Variant]) -> Variant {
        let args: Vec<Variant> = args.iter().map(|arg| (*arg).clone()).collect();
        ClassDb::singleton().class_call_static(&self.class, &self.method, &args)
    }
}

/// Static maker of callables to this library's statics.
#[derive(GodotClass)]
#[class(base = Object, no_init)]
pub struct GSSimStatic;

#[godot_api]
impl GSSimStatic {
    /// The static [param method] of the native class [param class], valid wherever a callable is kept:
    /// `GSSimStatic.of(&"GSSimVoteTick", &"humans_of").bind(world.get_instance_id())`. Invalid when there is no such method.
    #[func]
    pub(crate) fn of(class: StringName, method: StringName) -> Callable {
        crate::calls::hit("GSSimStatic.of");
        if !ClassDb::singleton().class_has_method(&class, &method) {
            godot_error!("GSSimStatic: there is no {class}.{method}");
            return Callable::invalid();
        }
        Callable::from_custom(StaticCall { class, method })
    }
}
