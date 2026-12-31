//! `GSSimBotMlp`: the behaviour-cloning net's forward pass, for GameSpice Bot's `GSBotMlp`.

use godot::prelude::*;
use gs_sim_bots::mlp::Mlp;

/// [method load] once, then [method forward] each think.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotMlp {
    net: Mlp,
}

#[godot_api]
impl GSSimBotMlp {
    #[constant]
    const API: i64 = 1;

    /// Takes a net [code]GSBotMlp[/code] has already checked; false, holding none, when its parts do not fit.
    #[func]
    fn load(
        &mut self,
        sizes: PackedInt32Array,
        activations: PackedInt32Array,
        scales: PackedFloat32Array,
        weights: PackedFloat32Array,
    ) -> bool {
        crate::calls::hit("GSSimBotMlp.load");
        let net = Mlp::new(
            sizes.as_slice(),
            activations.as_slice(),
            scales.as_slice(),
            weights.as_slice(),
        );
        let fits = net.is_some();
        self.net = net.unwrap_or_default();
        fits
    }

    /// The net's answer to a raw observation; empty for one of the wrong size.
    #[func]
    pub(crate) fn forward(&mut self, obs: PackedFloat32Array) -> PackedFloat32Array {
        crate::calls::hit("GSSimBotMlp.forward");
        self.net
            .forward(obs.as_slice())
            .map(PackedFloat32Array::from)
            .unwrap_or_default()
    }
}
