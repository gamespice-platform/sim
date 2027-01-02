//! The animation sidecar writer's per-frame loops: pad every recorded track to the clip's length and round its values.

use godot::global::snappedf;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAnimSidecar {}

fn snapped_all(values: &VarArray, precision: f64) -> VarArray {
    values
        .iter_shared()
        .map(|v| snappedf(crate::game_frame::float(&v), precision).to_variant())
        .collect()
}

/// A track that stopped reporting holds its last `width` values; a visible track is hidden.
fn pad(values: &mut VarArray, hidden: bool, width: usize, length: usize) {
    while values.len() < length {
        if hidden {
            values.push(&0.0.to_variant());
            continue;
        }
        let Some(from) = values.len().checked_sub(width).filter(|_| width > 0) else {
            return;
        };
        for i in from..from + width {
            let held = values.at(i);
            values.push(&held);
        }
    }
}

#[godot_api]
impl GSSimAnimSidecar {
    #[func]
    fn rounded(values: VarArray, precision: f64) -> VarArray {
        crate::calls::hit("GSSimAnimSidecar.rounded");
        snapped_all(&values, precision)
    }

    /// The finished tracks `{target, path, values}` of `tracks` (`key -> {path, values}`), padded to `frames`.
    #[func]
    fn finished(
        tracks: VarDictionary,
        widths: VarDictionary,
        frames: i64,
        precision: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimAnimSidecar.finished");
        let mut out = VarArray::new();
        for (key, track) in tracks.iter_shared() {
            let Ok(track) = track.try_to::<VarDictionary>() else {
                continue;
            };
            let path = track.get_or_nil("path");
            let Ok(mut values) = track.get_or_nil("values").try_to::<VarArray>() else {
                continue;
            };
            let width = widths.get(&path).and_then(|w| w.try_to::<i64>().ok());
            let width = usize::try_from(width.unwrap_or_default()).unwrap_or_default();
            let length = width * usize::try_from(frames).unwrap_or_default();
            pad(&mut values, path.stringify() == "visible", width, length);
            let mut row = VarDictionary::new();
            row.set("target", &key);
            row.set("path", &path);
            row.set("values", &snapped_all(&values, precision));
            out.push(&row.to_variant());
        }
        out
    }
}
