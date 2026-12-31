//! `GSParallel.resolve_workers`: how many threads a setting stands for.

use godot::classes::{Os, Script};
use godot::prelude::*;

/// gs-core's `GSParallel`, whose `auto_max` caps the automatic count.
const PARALLEL: &str = "res://addons/gs_core/core/gs_parallel.gd";

thread_local! {
    /// The processors, read once (the engine reads /sys for every call), and the script that holds the cap.
    static MACHINE: (i64, Option<Gd<Script>>) = (
        i64::from(Os::singleton().get_processor_count()).max(1),
        godot::tools::try_load::<Script>(PARALLEL).ok(),
    );
}

/// The threads `wanted` stands for: 0 is the calling one, a negative number as many as the machine can spare.
pub(crate) fn resolve(wanted: i64) -> i64 {
    if wanted == 0 || cfg!(target_family = "wasm") {
        return 0;
    }
    MACHINE.with(|(cores, parallel)| match (*cores, wanted) {
        (..=1, _) => 0,
        (_, 0..) => wanted,
        _ => {
            let most = parallel.as_ref().map_or(0, |script| {
                script
                    .get("auto_max")
                    .try_to_relaxed::<i64>()
                    .unwrap_or_default()
            });
            let spare = (cores - 1).max(1);
            if most == 0 { spare } else { spare.min(most) }
        }
    })
}
