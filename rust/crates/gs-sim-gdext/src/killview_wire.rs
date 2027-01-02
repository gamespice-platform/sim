//! The kill view message body, as `GSKillViewClip.pack` and `unpack` (gs-replay):
//! `var_to_bytes({"clip": clip, "info": info})`. Never decodes objects.

use godot::prelude::*;

/// Floats per sample row, as `GSKillViewRing.STRIDE`.
const STRIDE: usize = 23;

/// A body of at most `limit` bytes; a long clip is thinned (every other row, again), not refused.
pub(crate) fn pack(clip: Variant, info: Variant, limit: i64) -> PackedByteArray {
    let mut thin = clip
        .try_to::<VarDictionary>()
        .unwrap_or_default()
        .duplicate_shallow();
    let mut flat = thin
        .get("f")
        .and_then(|f| f.try_to::<PackedFloat32Array>().ok())
        .unwrap_or_default();
    loop {
        let bytes = godot::global::var_to_bytes(
            &vdict! {"clip" => &thin.clone(),"info" => &info.clone()}.to_variant(),
        );
        if bytes.len() as i64 <= limit || flat.len() / STRIDE <= 4 {
            return bytes;
        }
        let mut kept = PackedFloat32Array::new();
        for row in flat.as_slice().as_chunks::<STRIDE>().0.iter().step_by(2) {
            kept.extend(row.iter().copied());
        }
        flat = kept;
        thin.set("f", &flat);
    }
}

/// The clip and info of a body; `None` for anything that is not one.
pub(crate) fn unpack(body: &PackedByteArray) -> Option<(VarDictionary, VarDictionary)> {
    if body.is_empty() {
        return None;
    }
    let value = godot::global::bytes_to_var(body)
        .try_to::<VarDictionary>()
        .ok()?;
    let clip = value.get("clip")?.try_to::<VarDictionary>().ok()?;
    let info = value
        .get("info")
        .and_then(|info| info.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    Some((clip, info))
}
