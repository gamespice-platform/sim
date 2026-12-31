//! What `AirdriftHullView` answers per hull: the view a mover's last command named, and on a client the feet the
//! interpolator drew. Read off the bridge's behaviours, with no call into script.

use godot::builtin::VarDictionary;
use godot::prelude::*;

use crate::game_frame::obj;
use crate::interp::GSSimInterpolator;
use crate::net_glue::whole;
use crate::stock::Stock;

type Obj = Gd<Object>;

/// `AirdriftHullView.TELEPORT_CUT`, metres.
const TELEPORT_CUT: f64 = 10.0;

static HULLS: Stock = Stock::new("airdrift_hull_view.gd", &[]);

/// Whether `owner` is this game's hull view.
pub(crate) fn ours(owner: &Gd<RefCounted>) -> bool {
    HULLS.extends(owner)
}

/// The session a player id names: `u12` is 12.
fn session(id: &Variant) -> i64 {
    let id = id.to_string();
    id.strip_prefix('u').unwrap_or(&id).parse().unwrap_or(0)
}

fn bridge(owner: &Gd<RefCounted>) -> Option<Obj> {
    obj(&owner.clone().upcast(), "_bridge")
}

fn behaviours(bridge: &Obj) -> VarDictionary {
    bridge.get("_behaviours").try_to().unwrap_or_default()
}

fn seated(rows: &VarDictionary, id: &Variant) -> Option<Obj> {
    let held = rows.get(session(id))?.try_to::<Obj>().ok()?;
    held.is_instance_valid().then_some(held)
}

/// `[lag_q, command_tick, back, span]` from `mover`'s last command; None for a player with no netcode.
pub(crate) fn sent(owner: &Gd<RefCounted>, mover: &Variant) -> Option<[i64; 4]> {
    let behaviour = seated(&behaviours(&bridge(owner)?), mover)?;
    Some(
        [
            "last_view_q",
            "last_view_tick",
            "last_view_back",
            "last_view_span",
        ]
        .map(|name| whole(&behaviour, name)),
    )
}

/// A client's behaviours and interpolator, read once a mover.
pub(crate) struct Seats {
    rows: VarDictionary,
    interpolator: Option<Gd<GSSimInterpolator>>,
}

impl Seats {
    pub(crate) fn of(owner: &Gd<RefCounted>) -> Self {
        let bridge = bridge(owner);
        Self {
            rows: bridge.as_ref().map(behaviours).unwrap_or_default(),
            interpolator: bridge
                .and_then(|bridge| obj(&bridge, "net"))
                .and_then(|net| obj(&net, "interpolator"))
                .and_then(|held| held.get("_native").try_to().ok()),
        }
    }

    /// `other`'s feet as the interpolator draws them at `render`, between the pair named (`older` >= 0) or the two
    /// samples around it; null when it holds none.
    pub(crate) fn drawn(&self, other: &Variant, older: i64, span: i64, render: f64) -> Variant {
        let (Some(held), Some(identity)) = (
            &self.interpolator,
            seated(&self.rows, other).and_then(|theirs| obj(&theirs, "identity")),
        ) else {
            return Variant::nil();
        };
        let id = whole(&identity, "net_id");
        let feet = StringName::from("net_position");
        let held = held.bind();
        if older >= 0 {
            held.value_between(id, feet, older, older + span, render, TELEPORT_CUT)
        } else {
            held.value_at(id, feet, render, TELEPORT_CUT)
        }
    }
}
