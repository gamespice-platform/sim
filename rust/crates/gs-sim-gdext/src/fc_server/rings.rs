//! `GSSimFcNetRings`: Fatal Contact's relevance rings on or off for the room's player count (`game/fc_net_aoi.gd` holds
//! the settings and the cvars; gs-net's interest object carries the rings).

use godot::prelude::*;

use crate::fc_tick::{float, int, object};
use crate::game_frame::obj;
use crate::stock::Stock;

type Obj = Gd<Object>;

/// Players under the limit before rings that are on go off again.
const OFF_MARGIN: i64 = 2;
/// The first-seen radius of an interest object that has none.
const NO_RADIUS: f64 = -1.0;

const INTS: [&str; 3] = ["min_players", "far_every", "far_tiers"];
const FLOATS: [&str; 3] = ["radius", "far_distance", "aim_cone_deg"];
const COHERENT: &str = "far_coherent";
/// The ring settings every interest object has; the cone and the radius are asked for.
const RINGS: [&str; 4] = ["far_every", "far_distance", "far_tiers", COHERENT];

static DISTANCE: Stock = Stock::new("gs_net_interest_distance.gd", &[]);
static CVAR: Stock = Stock::new("gs_convar.gd", &["get_bool", "get_int", "get_float"]);

fn number(cvar: &mut Obj, method: &str, bit: u32, whole: bool) -> Variant {
    if !CVAR.extends(cvar) || CVAR.own(cvar) & bit != 0 {
        return cvar.call(method, &[]);
    }
    let text = cvar.get("_value").to_string();
    let text = text.trim();
    let value = text.parse::<f64>().unwrap_or_default();
    if whole {
        text.parse::<i64>()
            .unwrap_or(value as i64)
            .to_variant()
    } else {
        value.to_variant()
    }
}

fn truth(cvar: &mut Obj) -> Variant {
    if !CVAR.extends(cvar) || CVAR.own(cvar) & 1 != 0 {
        return cvar.call("get_bool", &[]);
    }
    let text = cvar.get("_value").to_string().trim().to_ascii_lowercase();
    text.parse::<f64>()
        .map_or_else(
            |_| matches!(text.as_str(), "true" | "yes" | "on" | "enabled"),
            |n| n != 0.0,
        )
        .to_variant()
}

/// The bound cvars into the settings; settings with no cvar stay as they are.
fn pull(aoi: &mut Obj) {
    let Ok(cvars) = aoi.get("_cvars").try_to::<VarDictionary>() else {
        return;
    };
    let bound = |name: &str| cvars.get(name).and_then(|c| c.try_to::<Obj>().ok());
    for name in INTS {
        if let Some(mut cvar) = bound(name) {
            aoi.set(name, &number(&mut cvar, "get_int", 2, true));
        }
    }
    for name in FLOATS {
        if let Some(mut cvar) = bound(name) {
            aoi.set(name, &number(&mut cvar, "get_float", 4, false));
        }
    }
    if let Some(mut cvar) = bound(COHERENT) {
        aoi.set(COHERENT, &truth(&mut cvar));
    }
}

/// What `interest` held before the first refresh, put back when the rings go off.
fn base(aoi: &mut Obj, interest: &Obj) -> VarDictionary {
    let kept = aoi
        .get("_base")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    if !kept.is_empty() {
        return kept;
    }
    let mut kept = VarDictionary::new();
    for name in RINGS {
        kept.set(name, &interest.get(name));
    }
    let cone = interest.get("aim_cone_deg");
    kept.set("aim_cone_deg", if cone.is_nil() { 0.0 } else { float(&cone) });
    let radius = if DISTANCE.extends(interest) {
        float(&interest.get("radius"))
    } else {
        NO_RADIUS
    };
    kept.set("radius", radius);
    aoi.set("_base", &kept.to_variant());
    kept
}

/// Puts the rings of `aoi` on `interest`, or lifts them, for a room of `players`. Whether that changed.
pub(super) fn refresh(aoi: &mut Obj, interest: &mut Obj, players: i64) -> bool {
    pull(aoi);
    let first = base(aoi, interest);
    let was = aoi.get("active").booleanize();
    let limit = int(&aoi.get("min_players"));
    let on = players > if was { limit - OFF_MARGIN } else { limit };
    aoi.set("active", &on.to_variant());
    let of = |name: &str| {
        if on {
            aoi.get(name)
        } else {
            first.get(name).unwrap_or_default()
        }
    };
    for name in RINGS {
        interest.set(name, &of(name));
    }
    // gs-net before API 22 has no aim cone: the rings then go without it.
    if !interest.get("aim_cone_deg").is_nil() {
        interest.set("aim_cone_deg", &of("aim_cone_deg"));
    }
    let radius = of("radius");
    if DISTANCE.extends(interest) && (on || float(&radius) != NO_RADIUS) {
        interest.set("radius", &radius);
    }
    on != was
}

/// The server module's once-a-second look at the player count.
pub(super) fn follow(module: &mut Obj) -> Option<()> {
    let mut aoi = object(module, "net_aoi")?;
    let mut interest = obj(&object(module, "net")?, "interest")?;
    let game = object(module, "game")?;
    let players = int(&game.get("_players").call("size", &[]));
    if refresh(&mut aoi, &mut interest, players) {
        let mut told = VarDictionary::new();
        told.set("on", &aoi.get("active"));
        told.set("players", players);
        module.call(
            "log_info",
            &["net relevance rings".to_variant(), told.to_variant()],
        );
    }
    Some(())
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcNetRings {}

#[godot_api]
impl GSSimFcNetRings {
    /// The rings of `aoi` (`fc_net_aoi.gd`) on `interest` for `players`; whether they went on or off.
    #[func]
    fn refresh(mut aoi: Gd<Object>, interest: Option<Gd<Object>>, players: i64) -> bool {
        crate::calls::hit("GSSimFcNetRings.refresh");
        interest.is_some_and(|mut interest| refresh(&mut aoi, &mut interest, players))
    }
}
