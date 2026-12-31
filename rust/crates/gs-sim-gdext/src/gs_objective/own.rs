//! What a game's own objective scripts override, and the parts of `gs-objective`'s tick that ask them: which steps a
//! script runs itself, a flag with its own `touch`, and one objective ticked alone.

use super::Asked;
use crate::objective::{GSSimObjectives, Said};
use crate::stock::Stock;
use godot::classes::Script;
use godot::prelude::*;
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex, PoisonError};

const TOUCH: i64 = 1;
const TICK: i64 = 2;
const CAPTURE: i64 = 4;
const TEAMS: i64 = 8;
/// `GSObjectiveFlag.State.CARRIED`.
const CARRIED: i64 = 1;

/// An objective kind's hooks: one touch, three tick, three capture, one team, then those the native tick cannot ask.
const KIND_HOOKS: &[&str] = &[
    "touch",
    "advance",
    "_advance",
    "_on_not_live",
    "capture",
    "may_capture",
    "capture_area_for",
    "team_allowed",
    "_announce",
    "_maybe_start",
    "_total_for",
    "_handle_contest",
    "_break",
    "_actor_still_valid",
    "_arm",
    "_burn",
    "_defused",
    "_defended",
    "_latch",
    "_teams_running",
    "rate_for",
];
const KIND_CLOSED: u32 = !0xff;
const DEF_HOOKS: &[&str] = &["may_be_taken_by", "gradient_at", "path_length", "point_at"];
const DEF_CLOSED: u32 = !1;
const AREA_HOOKS: &[&str] = &["contains", "moved_to"];
const RULES_HOOKS: &[&str] = &["decay_per_tick", "payload_fraction"];

static KINDS: [Stock; 7] = [
    Stock::new("gs_objective_capture.gd", KIND_HOOKS),
    Stock::new("gs_objective_bomb.gd", KIND_HOOKS),
    Stock::new("gs_objective_payload.gd", KIND_HOOKS),
    Stock::new("gs_objective_flag.gd", KIND_HOOKS),
    Stock::new("gs_objective_rescue.gd", KIND_HOOKS),
    Stock::new("gs_objective_holdout.gd", KIND_HOOKS),
    Stock::new("gs_objective.gd", KIND_HOOKS),
];
pub(super) const FLAG: usize = 3;
pub(super) const HOLDOUT: usize = 5;
static DEF: Stock = Stock::new("gs_objective_def.gd", DEF_HOOKS);
static AREA: Stock = Stock::new("gs_objective_area.gd", AREA_HOOKS);
static RULES: Stock = Stock::new("gs_objective_rules.gd", RULES_HOOKS);

/// The scripts whose lost overrides have been said.
static TOLD: LazyLock<Mutex<HashSet<i64>>> = LazyLock::new(Mutex::default);

/// Says, once per script, which of its overrides the native tick never calls.
fn complain(of: &Gd<Object>, hooks: &[&str], lost: u32) {
    if lost == 0 {
        return;
    }
    let Some(script) = of.get_script() else {
        return;
    };
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    if !told.insert(script.instance_id().to_i64()) {
        return;
    }
    let methods: Vec<&str> = (0..hooks.len())
        .filter(|i| lost & (1 << i) != 0)
        .map(|i| hooks[i])
        .collect();
    godot_error!(
        "[objective] the native objective tick does not call these overrides: override advance or _advance ({}: {})",
        script.get_path(),
        methods.join(", ")
    );
}

pub(super) fn complain_rules(rules: &Gd<Object>) {
    complain(rules, RULES_HOOKS, RULES.own(rules));
}

/// The most derived kind in `of`'s script chain.
pub(super) fn kind(of: &Gd<Object>) -> usize {
    let mut at: Option<Gd<Script>> = of.get_script().and_then(|s| s.try_cast().ok());
    while let Some(script) = at {
        let path = script.get_path().to_string();
        let file = path.rsplit('/').next();
        if let Some(i) = KINDS.iter().position(|k| file == Some(k.file())) {
            return i;
        }
        at = script.get_base_script();
    }
    KINDS.len() - 1
}

fn object(of: &Gd<Object>, property: &str) -> Option<Gd<Object>> {
    of.get(property).try_to::<Gd<Object>>().ok()
}

/// Which steps of `objective` its script, or its definition's, overrides.
pub(super) fn own(objective: &Gd<Object>) -> i64 {
    let at = kind(objective);
    let bits = KINDS[at].own(objective);
    complain(objective, KIND_HOOKS, bits & KIND_CLOSED);
    let mut own = 0;
    if bits & 0b0000_1110 != 0 {
        own |= TICK;
    }
    if bits & 0b1000_0000 != 0 {
        own |= TEAMS;
    }
    if at == FLAG {
        if bits & 1 != 0 {
            own |= TOUCH;
        }
        if bits & 0b0111_0000 != 0 {
            own |= CAPTURE;
        }
    }
    let Some(def) = object(objective, "def") else {
        return own;
    };
    let bits = DEF.own(&def);
    complain(&def, DEF_HOOKS, bits & DEF_CLOSED);
    if bits & 1 != 0 {
        own |= TEAMS;
    }
    for property in ["area", "flag_capture_area", "rescue_area"] {
        if let Some(area) = object(&def, property) {
            complain(&area, AREA_HOOKS, AREA.own(&area));
        }
    }
    own
}

/// Offers a flag whose script has its own `touch` to everybody in reach who carries none, until one is let.
pub(super) fn offer(mut flag: Gd<Object>, presence: Gd<Object>, flags: &AnyArray) {
    let script = presence
        .get_script()
        .and_then(|s| s.try_cast::<Script>().ok());
    let own = script.is_some_and(|s| {
        !s.get_path()
            .to_string()
            .ends_with("/gs_objective_presence.gd")
    });
    let (keys, at) = Asked {
        presence: presence.clone(),
        own,
    }
    .living();
    let carriers: Vec<GString> = flags
        .iter_shared()
        .filter_map(|f| f.try_to::<Gd<Object>>().ok())
        .filter(|f| f.get("state").try_to::<i64>().ok() == Some(CARRIED))
        .map(|f| f.get("carrier").to::<GString>())
        .collect();
    let stands = flag.get("at").try_to::<Vector3>().unwrap_or(Vector3::ZERO);
    let radius = object(&flag, "def")
        .and_then(|d| d.get("flag_touch_radius").try_to_relaxed::<f64>().ok())
        .unwrap_or_default();
    for (key, at) in keys.as_slice().iter().zip(at.as_slice()) {
        if f64::from(at.distance_to(stands)) > radius || carriers.contains(key) {
            continue;
        }
        let answer = flag.call("touch", &[key.to_variant(), presence.to_variant()]);
        let ok = answer
            .try_to::<Gd<Object>>()
            .is_ok_and(|a| a.get("ok").booleanize());
        if ok {
            return;
        }
    }
}

/// Says that a tick was not run.
pub(super) fn unread(count: usize) {
    godot_error!("[objective] GameSpice Sim could not read the objectives ({count})");
}

/// One objective's own tick, with the point a holdout follows ticked into the set but not advanced: the objects read, and
/// what was said. `None` when nothing ran.
pub(super) fn alone(
    sim: &Gd<GSSimObjectives>,
    objective: &Gd<Object>,
    presence: &Gd<Object>,
    rules: Gd<Object>,
    tick: i64,
) -> Option<(AnyArray, Vec<Said>)> {
    let mut all = VarArray::new();
    if kind(objective) == HOLDOUT
        && let Some(linked) = object(objective, "linked")
    {
        all.push(&linked.to_variant());
    }
    all.push(&objective.to_variant());
    let own_bytes: PackedByteArray = all
        .iter_shared()
        .map(|o| {
            let teams = o.try_to::<Gd<Object>>().map_or(0, |o| own(&o) & TEAMS);
            (teams | CAPTURE) as u8
        })
        .collect();
    if !sim
        .clone()
        .bind_mut()
        .define(all.clone().upcast_any_array())
    {
        return None;
    }
    let script = presence
        .get_script()
        .and_then(|s| s.try_cast::<Script>().ok());
    let presence_own = script.is_some_and(|s| {
        !s.get_path()
            .to_string()
            .ends_with("/gs_objective_presence.gd")
    });
    let step = all.len() as i64 * 2 - 1;
    let next = GSSimObjectives::run_tick(
        sim.clone(),
        all.clone().upcast_any_array(),
        presence.clone(),
        presence_own,
        rules,
        own_bytes,
        VarArray::new().upcast_any_array(),
        step,
        tick,
    );
    if next == super::FAILED {
        unread(all.len());
    }
    if next < 0 {
        return None;
    }
    let said = sim.clone().bind_mut().said();
    Some((all.upcast_any_array(), said))
}

#[godot_api(secondary)]
impl GSSimObjectives {
    /// Which steps of `objective` a game overrides, as [method run_tick]'s `own` reads them.
    #[func]
    fn own_of(objective: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimObjectives.own_of");
        own(&objective)
    }

    /// Says which of a `GSObjectiveRules` script's overrides the native tick never calls.
    #[func]
    fn check_rules(rules: Gd<Object>) {
        crate::calls::hit("GSSimObjectives.check_rules");
        complain_rules(&rules);
    }

    /// [method set_defs] with every objective's `def`.
    #[func]
    pub(crate) fn define(&mut self, objects: AnyArray) -> bool {
        crate::calls::hit("GSSimObjectives.define");
        let defs: VarArray = objects
            .iter_shared()
            .map(|o| {
                o.try_to::<Gd<Object>>()
                    .map_or_else(|_| Variant::nil(), |o| o.get("def"))
            })
            .collect();
        self.set_defs(defs.upcast_any_array())
    }

    /// Offers a flag whose script has its own `touch` to everybody in reach who carries none, until one is let.
    #[func]
    fn offer_touch(flag: Gd<Object>, presence: Gd<Object>, flags: AnyArray) {
        crate::calls::hit("GSSimObjectives.offer_touch");
        offer(flag, presence, &flags);
    }

    /// One objective's own tick. Each thing said is handed to `say(objective, event, presence, captured)`: for a
    /// gs-objective older than `GSSimObjectiveTick`, which says it itself.
    #[func(gd_self)]
    fn run_alone(
        this: Gd<Self>,
        objective: Gd<Object>,
        presence: Gd<Object>,
        rules: Gd<Object>,
        tick: i64,
        say: Callable,
    ) {
        crate::calls::hit("GSSimObjectives.run_alone");
        let Some((all, said)) = alone(&this, &objective, &presence, rules, tick) else {
            return;
        };
        let mut captured = false;
        for one in &said {
            captured |= one.what == "captured";
            if let Some(obj) = all.get(one.objective) {
                say.callv(&varray![
                    &obj,
                    &one.dictionary().to_variant(),
                    &presence.to_variant(),
                    &captured.to_variant()
                ]);
            }
        }
    }
}
