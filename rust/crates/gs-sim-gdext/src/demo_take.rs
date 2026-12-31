//! `GSSimDemoTake`: one open episode of gs-bot-record's `GSBotDemoRecorder`. The folding is [`gs_sim_demo_take`]'s.

pub(crate) mod recorder;
use godot::prelude::*;
use gs_sim_demo_take::{Offer, Take};

/// An episode being recorded.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDemoTake {
    take: Take,
}

#[godot_api]
impl GSSimDemoTake {
    /// Starts an episode: [param discrete] has a 1 per action value kept by its most frequent value instead of its mean,
    /// and a frame is kept every [param stride] ticks.
    #[func]
    pub(crate) fn open(&mut self, discrete: PackedByteArray, observation_size: i64, stride: i64) {
        crate::calls::hit("GSSimDemoTake.open");
        let discrete: Vec<bool> = discrete.as_slice().iter().map(|&d| d == 1).collect();
        let stride = stride.clamp(1, i64::from(u32::MAX)) as u32;
        self.take = Take::new(&discrete, observation_size.max(0) as usize, stride);
    }

    /// Offers one tick: 1 when a frame was kept, 0 when it was counted (or [param tick] was offered already), -1 when the
    /// sizes are wrong. A negative [param tick] is never a repeat.
    #[func]
    pub(crate) fn offer(
        &mut self,
        observation: PackedFloat32Array,
        action: PackedFloat32Array,
        tick: i64,
    ) -> i64 {
        crate::calls::hit("GSSimDemoTake.offer");
        match self
            .take
            .offer(observation.as_slice(), action.as_slice(), tick)
        {
            Offer::Bad => -1,
            Offer::Held => 0,
            Offer::Kept => 1,
        }
    }

    /// Ends the episode and returns its frames, a gap still open included.
    #[func]
    pub(crate) fn finish(&mut self) -> PackedFloat32Array {
        crate::calls::hit("GSSimDemoTake.finish");
        PackedFloat32Array::from(self.take.finish())
    }
}
