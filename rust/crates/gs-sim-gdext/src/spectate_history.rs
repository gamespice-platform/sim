//! `GSSimSpectateHistory`: where everybody was, recorded in one call a tick while spectators are delayed. The ring is
//! `gs_sim_players::pose_history`; GameSpice Spectate's `GSSpectatorHistory` is its script face.

use godot::builtin::VarDictionary;
use godot::prelude::*;
use gs_sim_players::pose_history::PoseHistory;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpectateHistory {
    #[init(val = PoseHistory::new(128))]
    ring: PoseHistory<GString, Transform3D>,
}

#[godot_api]
impl GSSimSpectateHistory {
    #[func]
    fn set_capacity(&mut self, frames: i64) {
        crate::calls::hit("GSSimSpectateHistory.set_capacity");
        self.ring
            .set_capacity(usize::try_from(frames).unwrap_or_default());
    }

    #[func]
    fn capacity(&self) -> i64 {
        crate::calls::hit("GSSimSpectateHistory.capacity");
        self.ring.capacity() as i64
    }

    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimSpectateHistory.size");
        self.ring.len() as i64
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimSpectateHistory.clear");
        self.ring.clear();
    }

    /// Records [param keys] on [param tick], each where [param pose] (`(key: String) -> Transform3D`, the game's hook)
    /// says. The ring is not held while the game answers.
    #[func(gd_self)]
    pub(crate) fn record_from(
        mut this: Gd<Self>,
        tick: i64,
        keys: PackedStringArray,
        pose: Callable,
    ) {
        crate::calls::hit("GSSimSpectateHistory.record_from");
        if !pose.is_valid() {
            this.bind_mut().ring.record(tick, std::iter::empty());
            return;
        }
        let poses: Vec<(GString, Transform3D)> = keys
            .as_slice()
            .iter()
            .filter_map(|key| {
                let at = crate::spectate_camera::host::pose(&pose, key)
                    .or_else(|| pose.call(&[key.to_variant()]).try_to().ok())?;
                Some((key.clone(), at))
            })
            .collect();
        this.bind_mut().ring.record(tick, poses.into_iter());
    }

    /// Records [param poses] (String to Transform3D) on [param tick].
    #[func]
    fn record(&mut self, tick: i64, poses: VarDictionary) {
        crate::calls::hit("GSSimSpectateHistory.record");
        let poses = poses
            .iter_shared()
            .filter_map(|(key, at)| Some((key.try_to().ok()?, at.try_to().ok()?)));
        self.ring.record(tick, poses);
    }

    /// Where [param key] was [param delay] ticks before [param tick], a Transform3D; null when nothing says.
    #[func]
    fn sample(&self, tick: i64, delay: i64, key: GString) -> Variant {
        crate::calls::hit("GSSimSpectateHistory.sample");
        self.ring
            .sample(tick - delay.max(0), &key)
            .map_or_else(Variant::nil, |at| at.to_variant())
    }
}

impl GSSimSpectateHistory {
    /// [method sample] for another module.
    pub(crate) fn at(&self, tick: i64, delay: i64, key: &GString) -> Option<Transform3D> {
        self.ring.sample(tick - delay.max(0), key)
    }
}
