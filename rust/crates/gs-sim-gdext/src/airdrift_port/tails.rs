//! The room tails of Airdrift's shots (`airdrift_presentation.gd`), each played a moment after its report.

use godot::prelude::*;

struct Tail {
    id: StringName,
    at: Vector3,
    left: f64,
}

/// Tails waiting to be heard.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftTails {
    waiting: Vec<Tail>,
}

#[godot_api]
impl GSSimAirdriftTails {
    /// The sound [param id] is played at [param at] in [param seconds].
    #[func]
    fn add(&mut self, id: StringName, at: Vector3, seconds: f64) {
        crate::calls::hit("GSSimAirdriftTails.add");
        self.waiting.push(Tail {
            id,
            at,
            left: seconds,
        });
    }

    /// One frame: what is due is played by [param audio] (a `GSAudioManager`) at [param gain], a linear volume.
    #[func(gd_self)]
    pub(crate) fn step(mut this: Gd<Self>, mut audio: Gd<Object>, gain: f64, delta: f64) {
        crate::calls::hit("GSSimAirdriftTails.step");
        let mut due = Vec::new();
        this.bind_mut().waiting.retain_mut(|tail| {
            tail.left -= delta;
            if tail.left > 0.0 {
                return true;
            }
            due.push((tail.id.clone(), tail.at));
            false
        });
        for (id, at) in due {
            audio.call(
                "play_at",
                &[id.to_variant(), at.to_variant(), gain.to_variant()],
            );
        }
    }
}
