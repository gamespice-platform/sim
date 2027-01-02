//! The idle positional voices of the shared game audio.

use godot::classes::AudioStreamPlayer3D;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVoicePool {}

#[godot_api]
impl GSSimVoicePool {
    /// Pops the last idle voice that is still alive and on no body, dropping the rest on the way; null when none is.
    #[func]
    fn take(mut idle: AnyArray) -> Variant {
        crate::calls::hit("GSSimVoicePool.take");
        while let Some(held) = idle.pop() {
            let voice = held.try_to::<Gd<AudioStreamPlayer3D>>().ok();
            if voice.is_some_and(|v| v.is_instance_valid() && v.get_parent().is_none()) {
                return held;
            }
        }
        Variant::nil()
    }
}
