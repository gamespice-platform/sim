//! Lane decisions and resident row refresh for a stock arsenal.
use super::{arsenal::GSSimArsenalTurn, idle_for, turn};
use crate::stock::Stock;
use godot::prelude::*;
#[cfg(feature = "weapon")]
use gs_sim_weapon::lanes;

type Obj = Gd<Object>;
static ARSENAL: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &["lane_for", "lane_refresh", "lane_push", "_table_is"],
);
static RIG: Stock = Stock::new("aw_weapon_rig.gd", &["lane_for"]);

pub(super) fn bump(mut box_: VarArray) {
    if box_.is_empty() {
        return;
    }
    box_.set(0, box_.at(0).to::<i64>() + 1);
    stale(box_);
}

fn stale(mut box_: VarArray) {
    if box_.len() < 4 || !box_.at(1).booleanize() {
        return;
    }
    box_.set(1, false);
    let Ok(mut table) = box_.at(2).try_to::<Obj>() else {
        return;
    };
    let slot = box_.at(3).to::<i64>();
    #[cfg(all(
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon"
    ))]
    if let Ok(mut native) = table
        .clone()
        .try_cast::<crate::player_state::GSSimPlayerState>()
    {
        native.bind_mut().lane_stale(slot);
        return;
    }
    if table.get_script().is_some_and(|script| {
        script
            .get_path()
            .to_string()
            .ends_with("/gs_weapon_native_world.gd")
    }) {
        super::seat::lane_stale(&mut table, slot);
    } else {
        table.call("lane_stale", vslice![slot]);
    }
}

fn revision(arsenal: &Obj) -> i64 {
    arsenal.get("_revision_box").to::<VarArray>().at(0).to()
}

pub(crate) fn refresh(arsenal: &mut Obj) -> PackedInt64Array {
    let mut row = arsenal.get("lane_row").to::<PackedInt64Array>();
    if row.len() < 15 {
        return row;
    }
    arsenal.set("_lane_dirty", &true.to_variant());
    row[10] = revision(arsenal);
    let columns = turn::with(arsenal.clone(), |turn| {
        let hand = turn.hand()?;
        Some([
            1,
            turn.mode(&hand),
            idle_for::posed_needs(&hand.behaviour),
            i64::from(turn.can_pay(&hand)),
        ])
    });
    row.as_mut_slice()[11..15].copy_from_slice(&columns.unwrap_or([0, 0, -1, 0]));
    if row.len() > 15 {
        row[15] = wait_until(arsenal);
    }
    arsenal.set("lane_row", &row.to_variant());
    row
}

/// The tick the running reload or switch is due (the earlier of the two), or -1 where the host's rig draws its ticks.
/// The timers' setters mark the row stale, so [`refresh`] reads them again.
fn wait_until(arsenal: &Obj) -> i64 {
    if !arsenal.get("clock_waits").booleanize() {
        return -1;
    }
    let at = |name: &str| arsenal.get(name).try_to_relaxed::<i64>().unwrap_or(-1);
    let due = if arsenal.get("_reloading").booleanize() {
        at("_reload_done_tick")
    } else {
        -1
    };
    let switch = at("_switch_done_tick");
    if switch >= 0 && (due < 0 || switch < due) {
        switch
    } else {
        due
    }
}

pub(crate) fn current(arsenal: &Obj) -> PackedInt64Array {
    let row = arsenal.get("lane_row").to::<PackedInt64Array>();
    if row.get(10) == Some(revision(arsenal)) {
        row
    } else {
        let mut arsenal = arsenal.clone();
        if ARSENAL.own(&arsenal) & 2 != 0 {
            arsenal.call("lane_refresh", &[]);
            return arsenal.get("lane_row").to();
        }
        refresh(&mut arsenal)
    }
}

pub(crate) fn table(arsenal: &mut Obj, table: &Variant, slot: i64) {
    if ARSENAL.own(arsenal) & 8 != 0 {
        arsenal.call("_table_is", &[table.clone(), slot.to_variant()]);
        return;
    }
    stock_table(arsenal, table, slot);
}

fn stock_table(arsenal: &mut Obj, table: &Variant, slot: i64) {
    let mut box_ = arsenal.get("_revision_box").to::<VarArray>();
    if box_.at(2) != *table {
        box_.set(2, table);
        let tells = table
            .try_to::<Obj>()
            .is_ok_and(|obj| obj.has_method("lane_stale"));
        arsenal.set("_lane_tells", &tells.to_variant());
    }
    box_.set(3, slot);
}

fn push(arsenal: &mut Obj, table_obj: &Obj, slot: i64, always: bool) -> bool {
    let row = current(arsenal);
    if !always && !arsenal.get("_lane_dirty").booleanize() {
        return false;
    }
    arsenal.set("_lane_dirty", &false.to_variant());
    table(arsenal, &table_obj.to_variant(), slot);
    let mut box_ = arsenal.get("_revision_box").to::<VarArray>();
    box_.set(1, &arsenal.get("_lane_tells"));
    #[cfg(all(
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon"
    ))]
    if let Ok(mut native) = table_obj
        .clone()
        .try_cast::<crate::player_state::GSSimPlayerState>()
    {
        return native.bind_mut().write_lane(slot, row);
    }
    table_obj
        .clone()
        .call("write_lane", vslice![slot, row])
        .booleanize()
}

#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
pub(crate) fn push_row(
    call: &Callable,
    table: &Gd<crate::player_state::GSSimPlayerState>,
    slot: i64,
) {
    if call
        .method_name()
        .is_some_and(|name| name == StringName::from("lane_push"))
        && let Some(mut arsenal) = call.object()
        && ARSENAL.extends(&arsenal)
    {
        if ARSENAL.own(&arsenal) & 4 != 0 {
            call.call(vslice![*table, slot, true]);
        } else {
            push(&mut arsenal, &table.clone().upcast(), slot, true);
        }
    } else {
        call.call(vslice![*table, slot, true]);
    }
}

#[cfg(feature = "weapon")]
pub(crate) fn rules(arsenal: &Obj) -> lanes::Rules {
    let wide = arsenal
        .get("_lane_config")
        .try_to::<Obj>()
        .is_ok_and(|s| s.get("wide_lanes").booleanize());
    lanes::Rules {
        attack: 1,
        refused: 0x11fe,
        charge: 3,
        burst: 2,
        auto: 1,
        hold: 4,
        wide,
    }
}

pub(crate) fn gate(arsenal: &Obj) -> bool {
    arsenal
        .get("_lane_gate")
        .try_to::<Obj>()
        .is_ok_and(|s| s.get("idle_gate").try_to_relaxed::<i64>().unwrap_or(1) != 0)
}

#[cfg(feature = "weapon")]
#[allow(clippy::too_many_arguments)]
fn answer(
    arsenal: &Obj,
    command: &Obj,
    previous: &Variant,
    tick: i64,
    sprinting: bool,
    blocks_fire: bool,
    cool_ok: bool,
    assume_posture: bool,
) -> i64 {
    if !gate(arsenal) {
        return 0;
    }
    let mut row = current(arsenal);
    if assume_posture && row.len() > lanes::POSTURE_VALID {
        // A copy of the packed row: the arsenal's own is untouched.
        row.as_mut_slice()[lanes::POSTURE_VALID] = 1;
    }
    let ask = lanes::Ask {
        revision: revision(arsenal),
        buttons: command.get("buttons").to(),
        slot: command.get("slot").to(),
        prev_buttons: previous
            .try_to::<Obj>()
            .map_or(-1, |p| p.get("buttons").to()),
        tick,
        sprinting,
        blocks_fire,
        cool_ok,
    };
    let lane = lanes::lane(&rules(arsenal), row.as_slice(), &ask);
    if lane == lanes::SCRIPT {
        return asked(arsenal, row.as_slice(), &ask);
    }
    lane
}

/// What the row cannot answer: the behaviour in hand asked for its needs, and a dry held trigger judged. The kernel
/// has already held every other condition of the lane it gave up on.
#[cfg(feature = "weapon")]
fn asked(arsenal: &Obj, row: &[i64], ask: &lanes::Ask) -> i64 {
    // A switch still pending rests like an idle tick (the wide lanes), whatever is pressed.
    let resting = ask.buttons == 0 || row.get(lanes::SWITCH_DONE).is_some_and(|&due| due >= 0);
    if row.len() < lanes::LEN {
        return lanes::NONE;
    }
    // A release is told to a behaviour that listens for one.
    if resting && ask.prev_buttons > 0 && row[lanes::NEEDS_POSED] < 0 {
        return lanes::NONE;
    }
    let posed = arsenal
        .get("idle_posture")
        .try_to::<Callable>()
        .is_ok_and(|c| c.is_valid());
    turn::with(arsenal.clone(), |t| {
        let Some(mut hand) = t.hand() else {
            return lanes::NONE;
        };
        if !resting {
            if !posed {
                return lanes::NONE;
            }
            let mode = row[lanes::MODE];
            let rules = rules(arsenal);
            if ask.tick >= row[lanes::NEXT_USE]
                && (mode == rules.auto || mode == rules.hold)
            {
                let reloading = arsenal.get("_reloading").booleanize();
                let done = arsenal
                    .get("_reload_done_tick")
                    .try_to_relaxed::<i64>()
                    .unwrap_or(-1);
                let refills = reloading && (done < 0 || ask.tick >= done);
                let magazine = hand
                    .def
                    .get("magazine")
                    .try_to_relaxed::<i64>()
                    .unwrap_or(0);
                let dry = if hand.def.get("auto_reload").booleanize() && magazine > 0 {
                    if reloading {
                        !refills
                    } else {
                        let pool = hand.def.get("ammo_type").to::<StringName>();
                        !pool.is_empty() && t.reserve(&pool) < 1
                    }
                } else {
                    !arsenal.get("auto_switch_on_empty").booleanize() && !refills
                };
                if !dry {
                    return lanes::NONE;
                }
            }
        }
        let needs = if posed {
            hand.behaviour
                .call("tick_needs_context_posed", &[])
                .booleanize()
        } else {
            idle_for::needs(arsenal, &hand.behaviour)
        };
        match (needs, resting) {
            (true, _) => lanes::NONE,
            (false, true) => lanes::IDLE,
            (false, false) => lanes::COOL,
        }
    })
}

#[cfg(feature = "weapon")]
pub(crate) fn rig_lane(
    rig: &mut Obj,
    command: &Obj,
    tick: i64,
    sprinting: bool,
    blocks_fire: bool,
    cool_ok: bool,
) -> i64 {
    if !RIG.extends(rig) || RIG.own(rig) != 0 {
        return rig
            .call(
                "lane_for",
                vslice![*command, tick, sprinting, blocks_fire, cool_ok],
            )
            .to();
    }
    stock_rig(rig, command, tick, sprinting, blocks_fire, cool_ok)
}

#[cfg(feature = "weapon")]
fn stock_rig(
    rig: &Obj,
    command: &Obj,
    tick: i64,
    sprinting: bool,
    blocks_fire: bool,
    cool_ok: bool,
) -> i64 {
    if !rig.get("_ready_for_use").booleanize() {
        return 0;
    }
    let Ok(mut arsenal) = rig.get("arsenal").try_to::<Obj>() else {
        return 0;
    };
    let previous = rig.get("_previous_command");
    let cool = cool_ok
        && rig.get("role").to::<i64>() == 2
        && command.get("buttons").to::<i64>() & rig.get("ads_button").to::<i64>() == 0;
    if ARSENAL.own(&arsenal) & 1 != 0 {
        return arsenal
            .call(
                "lane_for",
                vslice![*command, previous, tick, sprinting, blocks_fire, cool],
            )
            .to();
    }
    answer(
        &arsenal,
        command,
        &previous,
        tick,
        sprinting,
        blocks_fire,
        cool,
        false,
    )
}

#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
pub(crate) fn set_rules(arsenal: &Obj, state: &Gd<crate::player_state::GSSimPlayerState>) {
    let mut state = state.clone();
    state.bind_mut().hands.rules = Some(rules(arsenal));
}

#[godot_api(secondary)]
impl GSSimArsenalTurn {
    #[func]
    fn revision_changed(&self, mut arsenal: Obj) {
        bump(arsenal.get("_revision_box").to());
        arsenal.emit_signal("held_changed", &[]);
    }

    #[func]
    fn stale_lane(box_: VarArray) {
        stale(box_);
    }

    #[func]
    fn advance_revision(box_: VarArray) {
        bump(box_);
    }

    #[cfg(feature = "weapon")]
    #[func]
    fn is_idle_for(arsenal: Obj, command: Obj, previous: Variant, tick: i64) -> bool {
        let posed = arsenal
            .get("idle_posture")
            .try_to::<Callable>()
            .is_ok_and(|c| c.is_valid());
        // With no posture to ask, the lane is judged as though there were one and the behaviour
        // must then need none.
        let lane = answer(
            &arsenal, &command, &previous, tick, false, false, false, !posed,
        );
        if lane != lanes::IDLE {
            return false;
        }
        posed
            || turn::with(arsenal.clone(), |turn| {
                turn.hand()
                    .is_some_and(|hand| !idle_for::needs(&arsenal, &hand.behaviour))
            })
    }

    #[func]
    fn is_cooling_for(arsenal: Obj, command: Obj, ctx: Obj) -> bool {
        idle_for::stock_cooling(&arsenal, &command, &ctx)
    }

    #[func]
    fn refresh_lane(mut arsenal: Obj) {
        refresh(&mut arsenal);
    }

    #[func]
    fn push_lane(mut arsenal: Obj, table: Obj, slot: i64, always: bool) -> bool {
        push(&mut arsenal, &table, slot, always)
    }

    #[func]
    fn lane_table(mut arsenal: Obj, table_obj: Variant, slot: i64) {
        stock_table(&mut arsenal, &table_obj, slot);
    }

    #[cfg(feature = "weapon")]
    #[func]
    fn lane_for(
        arsenal: Obj,
        command: Obj,
        previous: Variant,
        tick: i64,
        sprinting: bool,
        blocks_fire: bool,
        cool_ok: bool,
    ) -> i64 {
        answer(
            &arsenal,
            &command,
            &previous,
            tick,
            sprinting,
            blocks_fire,
            cool_ok,
            false,
        )
    }

    #[cfg(feature = "weapon")]
    #[func]
    fn rig_lane_for(
        rig: Obj,
        command: Obj,
        tick: i64,
        sprinting: bool,
        blocks_fire: bool,
        cool_ok: bool,
    ) -> i64 {
        stock_rig(&rig, &command, tick, sprinting, blocks_fire, cool_ok)
    }
}
