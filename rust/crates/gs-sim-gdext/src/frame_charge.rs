//! What native code charges to gs-core's `GSFrameCost`: `add_usec` without the script, so a tick never calls it.

use godot::obj::Inherits;
use godot::prelude::*;

/// Charges `usec` to `system` in `costs`, the `GSFrameCost` script; `what` names the worst call. A build without the
/// class behind the script's own tables has nowhere to keep it.
pub(crate) fn add_usec(
    costs: &Gd<impl Inherits<Object>>,
    system: &StringName,
    usec: i64,
    what: &str,
) {
    #[cfg(feature = "net_history")]
    crate::gs_core::frame_cost::add_usec(&costs.clone().upcast(), system, usec, what);
    #[cfg(not(feature = "net_history"))]
    let _ = (costs, system, usec, what);
}
