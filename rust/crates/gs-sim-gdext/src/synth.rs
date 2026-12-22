//! `GSSimSynth`: gs-audio's `GSAudioSynth._fill` sample loop, native (see `gs-sim-audio::synth`).

use godot::prelude::*;
use gs_sim_audio::synth::Voice;
use gs_sim_weapon::shot;

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
struct GSSimSynth;

#[godot_api]
impl GSSimSynth {
    /// Renders samples `start..end` of `frames` into a copy of `data` and returns `[data, phase]`,
    /// or an empty array when `recipe` is not six numbers. `salt` picks the noise, as in the script.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn fill(
        data: PackedByteArray,
        start: i64,
        end: i64,
        phase: f64,
        frames: i64,
        rate: i64,
        recipe: PackedFloat64Array,
        salt: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimSynth.fill");
        let Some(voice) = Voice::new(recipe.as_slice(), frames, rate as f64) else {
            return VarArray::new();
        };
        let (from_i, to_i) = voice.noise_key();
        let mut out = data;
        let reached = voice.fill(out.as_mut_slice(), start, end, phase, |index| {
            shot::unit_from(shot::mix4(index, salt, from_i, to_i))
        });
        varray![&out, reached]
    }
}
