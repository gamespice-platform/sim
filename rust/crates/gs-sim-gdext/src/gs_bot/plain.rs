//! A script reader's view of the thinks a mind answered alone: `GSBotBrain`'s `_row_sync`, `row_intent` and `_settle`.
//! Each is asked by name only of a brain whose own class replaces it.

use crate::bot_seats::GSSimBotSeat;
use crate::brain::GSSimBotMind;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::prelude::*;

static BRAIN: Stock = Stock::new(
    "gs_bot_brain.gd",
    &["_row_sync", "row_intent", "_settle", "roam_target"],
);
const SYNC: u32 = 1;
const INTENT: u32 = 1 << 1;
const SETTLE: u32 = 1 << 2;
const ROAM_TARGET: u32 = 1 << 3;

/// `GSBotBrain`'s P_* bits.
mod press {
    pub const FIRE: i64 = 1;
    pub const CROUCH: i64 = 2;
    pub const JUMP: i64 = 4;
    pub const WALK: i64 = 8;
    pub const AIR_JUMP: i64 = 16;
    pub const USE: i64 = 64;
}

/// `GSBotBrain.B_STATES`.
pub(crate) const STATES: [&str; 12] = [
    "roam",
    "fight",
    "retreat",
    "cover",
    "peek",
    "sneak",
    "reposition",
    "vantage",
    "rush",
    "search",
    "listen",
    "pickup",
];

names!(Names {
    air_jump,
    batch_picks = "_batch_picks",
    crouch,
    dest,
    fire,
    goal,
    jump,
    kind,
    last,
    new,
    pitch,
    roam_target,
    row_intent,
    state,
    stick = "move",
    target_id,
    using = "use",
    walk,
    waypoint = "_waypoint",
    yaw,
    row_kept = "_row_kept",
    row_mind = "_row_mind",
    row_out = "_row_out",
    row_owed = "_row_owed",
    row_plain = "_row_plain",
    row_seat = "_row_seat",
    row_sync = "_row_sync",
    settle = "_settle",
});

thread_local! {
    static NAMES: Names = Names::default();
    static STATE_NAMES: [StringName; STATES.len()] = STATES.map(StringName::from);
}

type Obj = Gd<Object>;

/// Learns of the plain thinks `brain` was not told of.
pub(crate) fn sync(brain: &mut Obj) {
    if BRAIN.own(brain) & SYNC != 0 {
        NAMES.with(|k| brain.call(&k.row_sync, &[]));
    } else {
        stock_sync(brain);
    }
}

/// The intent of the latest think when it was plain, else nil. The same object until the next think.
pub(crate) fn intent(brain: &mut Obj) -> Variant {
    if BRAIN.own(brain) & INTENT != 0 {
        NAMES.with(|k| brain.call(&k.row_intent, &[]))
    } else {
        stock_intent(brain)
    }
}

/// Brings the brain's fields up to the last plain think, and has the next think write a new row.
pub(crate) fn settle(brain: &mut Obj) {
    if BRAIN.own(brain) & SETTLE != 0 {
        NAMES.with(|k| brain.call(&k.settle, &[]));
    } else {
        stock_settle(brain);
    }
}

/// `GSBotBrain.roam_target`: where a free-roaming bot is walking to, infinite when it has none picked.
pub(crate) fn roam_target(brain: &mut Obj) -> Option<Vector3> {
    if !BRAIN.extends(brain) || BRAIN.own(brain) & ROAM_TARGET != 0 {
        return NAMES.with(|k| brain.call(&k.roam_target, &[]).try_to().ok());
    }
    sync(brain);
    NAMES.with(|k| {
        if read::<bool>(brain, &k.row_owed)
            && read::<bool>(brain, &k.batch_picks)
            && let Some(mind) = held::<GSSimBotMind>(brain, &k.row_mind)
        {
            return Some(mind.bind().row_goes_to());
        }
        Some(read(brain, &k.waypoint))
    })
}

/// [`sync`], then no plain intent left to read: a think begins.
pub(crate) fn begin(brain: &mut Obj) {
    sync(brain);
    NAMES.with(|k| {
        write(brain, &k.row_plain, false);
        brain.set(&k.row_out, &Variant::nil());
    });
}

/// `GSBotBrain._row_sync` itself.
pub(crate) fn stock_sync(brain: &mut Obj) {
    NAMES.with(|k| {
        if held::<GSSimBotSeat>(brain, &k.row_seat).is_none() {
            return;
        }
        let Some(mut mind) = held::<GSSimBotMind>(brain, &k.row_mind) else {
            return;
        };
        let untold = mind.bind_mut().plain_untold();
        if untold > 0 {
            write(brain, &k.row_owed, true);
            write(brain, &k.row_plain, true);
            brain.set(&k.row_out, &Variant::nil());
        }
    });
}

/// `GSBotBrain.row_intent` itself.
pub(crate) fn stock_intent(brain: &mut Obj) -> Variant {
    sync(brain);
    NAMES.with(|k| {
        let had = brain.get(&k.row_out);
        if had.object_id().is_some() || !read::<bool>(brain, &k.row_plain) {
            return had;
        }
        let made = make(k, brain).unwrap_or_default();
        if !made.is_nil() {
            brain.set(&k.row_out, &made);
            brain.set(&k.last, &made);
        }
        made
    })
}

/// A new `GSBotIntent` of the mind's answer.
fn make(k: &Names, brain: &Obj) -> Option<Variant> {
    let seat: Gd<GSSimBotSeat> = held(brain, &k.row_seat)?;
    let mind: Gd<GSSimBotMind> = held(brain, &k.row_mind)?;
    let (wish, state) = mind.bind().plain_wish()?;
    let mut script = seat.bind().intent.clone()?;
    let mut out: Obj = script.call(&k.new, &[]).try_to().ok()?;
    write(&mut out, &k.yaw, wish.yaw);
    write(&mut out, &k.pitch, wish.pitch);
    write(&mut out, &k.stick, wish.stick);
    for (name, bit) in [
        (&k.fire, press::FIRE),
        (&k.crouch, press::CROUCH),
        (&k.jump, press::JUMP),
        (&k.walk, press::WALK),
        (&k.air_jump, press::AIR_JUMP),
        (&k.using, press::USE),
    ] {
        write(&mut out, name, wish.buttons & bit != 0);
    }
    let goal = held::<Object>(brain, &k.goal)
        .filter(|goal| state == 0 && read::<Vector3>(goal, &k.dest) != Vector3::INF);
    let named = match goal {
        Some(goal) => goal.get(&k.kind),
        None => STATE_NAMES.with(|names| names.get(state).map(ToGodot::to_variant))?,
    };
    out.set(&k.state, &named);
    write(&mut out, &k.target_id, wish.target);
    Some(out.to_variant())
}

/// `GSBotBrain._settle` itself.
pub(crate) fn stock_settle(brain: &mut Obj) {
    sync(brain);
    NAMES.with(|k| {
        write(brain, &k.row_kept, false);
        if let Some(seat) = held::<GSSimBotSeat>(brain, &k.row_seat) {
            seat.bind().row_touch();
        }
        if !read::<bool>(brain, &k.row_owed) {
            return;
        }
        write(brain, &k.row_owed, false);
        if read::<bool>(brain, &k.row_plain) && brain.get(&k.row_out).object_id().is_none() {
            intent(brain); // `describe` reads it
        }
        if let Some(mind) = held::<GSSimBotMind>(brain, &k.row_mind) {
            GSSimBotMind::row_settle_into(mind, brain.clone());
        }
    });
}
