//! Fatal Contact's own command (`fc_net_command.gd`: one movement and one weapon command side by side), read and
//! sanitised here for each one a peer sends, so no command costs a script call. A class that overrides `_write` or
//! `_sanitise` keeps its own.

use godot::builtin::math::ApproxEq;
use godot::global::wrapf;
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

/// `FcNetCommand` for its packing, and for its bounds.
static PACKED: Stock = Stock::new(
    "fc_net_command.gd",
    &[
        "_write",
        "_read",
        "_wire_layout",
        "_wire_names",
        "_neutralise",
    ],
);
static TPL: Stock = Stock::new(
    "tpl_command.gd",
    &[
        "_write",
        "_read",
        "_wire_layout",
        "_wire_names",
        "_neutralise",
        "_sanitise",
    ],
);
static LM: Stock = Stock::new(
    "lm_net_command.gd",
    &[
        "_write",
        "_read",
        "_wire_layout",
        "_wire_names",
        "_neutralise",
        "_sanitise",
    ],
);
static MM: Stock = Stock::new(
    "mm_net_command.gd",
    &[
        "_write",
        "_read",
        "_wire_layout",
        "_wire_names",
        "_neutralise",
        "_sanitise",
    ],
);
static HS: Stock = Stock::new(
    "hs_net_command.gd",
    &[
        "_write",
        "_read",
        "_wire_layout",
        "_wire_names",
        "_neutralise",
        "_sanitise",
    ],
);
static PH: Stock = Stock::new(
    "ph_net_command.gd",
    &[
        "_write",
        "_read",
        "_wire_layout",
        "_wire_names",
        "_neutralise",
        "_sanitise",
    ],
);
static HUNGRY: Stock = Stock::new(
    "hungry_net_command.gd",
    &[
        "_write",
        "_read",
        "_wire_layout",
        "_wire_names",
        "_neutralise",
        "_sanitise",
    ],
);
static ZOMBIE: Stock = Stock::new(
    "zz_net_command.gd",
    &[
        "_write",
        "_read",
        "_wire_layout",
        "_wire_names",
        "_neutralise",
        "_sanitise",
    ],
);
static PLAYLOT: Stock = Stock::new(
    "playlot_net_command.gd",
    &[
        "_write",
        "_read",
        "_wire_layout",
        "_wire_names",
        "_neutralise",
        "_sanitise",
    ],
);

static AIRDRIFT: Stock = Stock::new(
    "airdrift_net_command.gd",
    &[
        "_write",
        "_read",
        "_wire_layout",
        "_wire_names",
        "_neutralise",
        "_sanitise",
    ],
);

const COMMAND_HOOKS: &[&str] = &[
    "_write",
    "_read",
    "_wire_layout",
    "_wire_names",
    "_neutralise",
    "_sanitise",
];
static DR: Stock = Stock::new("dr_net_command.gd", COMMAND_HOOKS);
static SC: Stock = Stock::new("sc_net_command.gd", COMMAND_HOOKS);
static WO: Stock = Stock::new("wo_net_command.gd", COMMAND_HOOKS);
static BFH: Stock = Stock::new("bfh_net_command.gd", COMMAND_HOOKS);
fn arena_command(input: &Obj, mask: u32) -> bool {
    [&DR, &SC, &WO, &BFH]
        .iter()
        .any(|stock| stock.extends(input) && stock.own(input) & mask == 0)
}
/// A value of a stock command as its `_write` put it in [param bits]: lags, slots and spans clamped, action and button
/// masks cut. A negative lag or bracket stays -1, its flag's "none". A command that overrides `_write` keeps its value.
pub(crate) fn bounded_wire(input: &Obj, name: &GString, value: i64, bits: i64) -> i64 {
    let stock = [
        &LM, &MM, &HS, &PH, &HUNGRY, &ZOMBIE, &PLAYLOT, &AIRDRIFT, &DR, &SC, &WO, &BFH,
    ]
    .iter()
    .any(|stock| stock.extends(input) && stock.own(input) & 1 == 0);
    if !stock || !(1..63).contains(&bits) {
        return value;
    }
    let top = (1i64 << bits) - 1;
    match name.to_string().as_str() {
        "view_lag_q" | "view_back" | "hull_lag_q" | "hull_back" => value.clamp(-1, top),
        "slot" | "view_span" | "hull_span" => value.clamp(0, top),
        "actions" | "move:buttons" | "command:buttons" => value & top,
        _ => value,
    }
}

fn close(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < 1e-5 * a.abs().max(1.)
}
fn same_command(left: &Obj, right: &Obj, field: &str) -> bool {
    let (Some(mut first), Some(second)) = (
        crate::game_frame::obj(left, field),
        crate::game_frame::obj(right, field),
    ) else {
        return false;
    };
    static FPS: Stock = Stock::new("gs_fps_command.gd", &["equals"]);
    static GUN: Stock = Stock::new("gs_weapon_command.gd", &["equals"]);
    static PIECE: Stock = Stock::new("gs_2d_command.gd", &["equals"]);
    let stock = match field {
        "fire" => &GUN,
        "command" => &PIECE,
        _ => &FPS,
    };
    if !stock.extends(&first) || stock.own(&first) != 0 {
        return first.call("equals", vslice![second]).booleanize();
    }
    if first.get("buttons") != second.get("buttons") {
        return false;
    }
    let same_vec = |field: &str| {
        first
            .get(field)
            .to::<Vector2>()
            .approx_eq(&second.get(field).to::<Vector2>())
    };
    let same_number = |field: &str| close(first.get(field).to(), second.get(field).to());
    if field == "command" {
        return same_vec("move") && same_vec("aim") && same_number("reach");
    }
    let same = if field == "fire" {
        first.get("slot") == second.get("slot")
    } else {
        same_vec("move")
    };
    same && same_number("pitch") && same_number("yaw")
}
pub(crate) fn equal(a: &Obj, b: &Obj) -> bool {
    let exact = a.get_script() == b.get_script();
    if TPL.extends(a) {
        return exact
            && a.get("move")
                .to::<Vector2>()
                .approx_eq(&b.get("move").to::<Vector2>());
    }
    if HUNGRY.extends(a) {
        return HUNGRY.extends(b) && same_command(a, b, "command");
    }
    let fields: &[&str] = if PACKED.extends(a) && PACKED.extends(b) {
        if !same_command(a, b, "fire") {
            return false;
        }
        &[
            "view_lag_q",
            "view_back",
            "view_span",
            "view_targets",
            "weapon",
        ]
    } else if BFH.extends(a) && exact {
        &[]
    } else if WO.extends(a) && exact {
        &["slot", "grab"]
    } else if DR.extends(a) && DR.extends(b) {
        &["slot", "use", "aim", "view_lag_q", "view_back", "view_span"]
    } else if SC.extends(a) && SC.extends(b) {
        &["slot", "aim", "view_lag_q", "view_back", "view_span"]
    } else if PH.extends(a) && PH.extends(b) {
        &["slot", "aim"]
    } else if HS.extends(a) && HS.extends(b) {
        &["view_lag_q", "view_back", "view_span"]
    } else if PLAYLOT.extends(a) && PLAYLOT.extends(b) {
        &["aim", "view_lag_q", "view_back", "view_span"]
    } else if AIRDRIFT.extends(a) && AIRDRIFT.extends(b) {
        &["attack", "view_lag_q", "view_back", "view_span"]
    } else if MM.extends(a) && MM.extends(b) {
        &["view_lag_q", "hull_lag_q", "hull_back", "hull_span"]
    } else if ZOMBIE.extends(a) && ZOMBIE.extends(b) {
        &["slot", "actions"]
    } else {
        return false;
    };
    same_command(a, b, "move") && fields.iter().all(|field| a.get(*field) == b.get(*field))
}
fn lagged(input: &Obj, mask: u32) -> bool {
    [&PLAYLOT, &AIRDRIFT, &HS, &MM, &DR, &SC]
        .iter()
        .any(|stock| stock.extends(input) && stock.own(input) & mask == 0)
}

pub(crate) fn reads_view(input: &Obj) -> bool {
    lagged(input, 2)
}

pub(crate) fn clear_view(input: &mut Obj) {
    if MM.extends(input) {
        for (field, value) in [
            ("view_lag_q", -1i64),
            ("hull_lag_q", -1),
            ("hull_back", -1),
            ("hull_span", 0),
        ] {
            input.set(field, &value.to_variant());
        }
        return;
    }

    KEYS.with(|k| {
        write(input, &k.view_lag_q, -1i64);
        write(input, &k.view_back, -1i64);
        write(input, &k.view_span, 0i64);
    });
}

static BOUNDED: Stock = Stock::new("fc_net_command.gd", &["_sanitise"]);

/// `FcContent.WEAPON_INDEX_BITS`.
const WEAPON_BITS: i64 = 8;
/// `FcPlayer.MAX_SLOTS`.
const MAX_SLOTS: i64 = 5;
/// `GSWeaponCommand.BUTTON_ATTACK`.
const ATTACK: i64 = 1;

names!(Keys {
    tick,
    delta,
    move_ = "move",
    fire,
    yaw,
    pitch,
    buttons,
    slot,
    weapon,
    view_lag_q,
    view_back,
    view_span,
    view_targets,
    lag_always,
});

thread_local! { static KEYS: Keys = Keys::default(); }

/// Whether [param input] is Fatal Contact's command, packed as its own `_write` does.
pub(crate) fn packs(input: &Obj) -> bool {
    PACKED.extends(input) && PACKED.own(input) & 1 == 0
}

/// The movement command followed by the weapon, lag bracket and target tuples.
#[cfg(feature = "net_bits")]
pub(crate) fn layout(input: &Obj) -> Option<(PackedFloat64Array, PackedStringArray)> {
    if arena_command(input, 14) {
        let mut rows = vec![
            15., 10., -1., 1., 9., 12., 0., 0., 4., 9., -90., 90., 0., 8., 0., 0.,
        ];
        let mut names = vec!["move:move", "move:yaw", "move:pitch", "move:buttons"];
        if !BFH.extends(input) {
            rows.extend([0., 3., 0., 0., 1., 0., 0., 0.]);
            names.extend([
                "slot",
                if WO.extends(input) {
                    "grab"
                } else if DR.extends(input) {
                    "use"
                } else {
                    "aim"
                },
            ]);
        }
        if DR.extends(input) {
            rows.extend([1., 0., 0., 0.]);
            names.push("aim");
        }
        if DR.extends(input) || SC.extends(input) {
            rows.extend([
                14., 4., 0., 0., 0., 12., 0., 0., 14., 2., 0., 0., 0., 10., 0., 0., 0., 6., 0., 0.,
            ]);
            names.extend(["", "view_lag_q", "", "view_back", "view_span"]);
        }
        return Some((
            PackedFloat64Array::from(rows.as_slice()),
            names.into_iter().map(GString::from).collect(),
        ));
    }
    if TPL.extends(input) && TPL.own(input) & 14 == 0 {
        return Some((
            PackedFloat64Array::from([15., 8., -1., 1.]),
            PackedStringArray::from(&[GString::from("move")][..]),
        ));
    }
    if LM.extends(input) && LM.own(input) & 14 == 0 {
        let rows = PackedFloat64Array::from([
            15., 10., -1., 1., 9., 12., 0., 0., 4., 9., -90., 90., 0., 8., 0., 0.,
        ]);
        let names = ["move:move", "move:yaw", "move:pitch", "move:buttons"];
        return Some((rows, names.into_iter().map(GString::from).collect()));
    }
    if PH.extends(input) && PH.own(input) & 14 == 0 {
        let rows = PackedFloat64Array::from([
            15., 10., -1., 1., 9., 12., 0., 0., 4., 9., -90., 90., 0., 8., 0., 0., 0., 3., 0., 0.,
            1., 0., 0., 0.,
        ]);
        let names = [
            "move:move",
            "move:yaw",
            "move:pitch",
            "move:buttons",
            "slot",
            "aim",
        ];
        return Some((rows, names.into_iter().map(GString::from).collect()));
    }
    if HUNGRY.extends(input) && HUNGRY.own(input) & 14 == 0 {
        let rows = PackedFloat64Array::from([
            15., 9., -1., 1., 15., 10., -1., 1., 4., 10., 0., 1200., 0., 8., 0., 0.,
        ]);
        let names = [
            "command:move",
            "command:aim",
            "command:reach",
            "command:buttons",
        ];
        return Some((rows, names.into_iter().map(GString::from).collect()));
    }
    if MM.extends(input) && MM.own(input) & 14 == 0 {
        let rows = PackedFloat64Array::from([
            15., 10., -1., 1., 9., 12., 0., 0., 4., 9., -90., 90., 0., 8., 0., 0., 14., 1., 0., 0.,
            0., 10., 0., 0., 14., 4., 0., 0., 0., 12., 0., 0., 14., 2., 0., 0., 0., 10., 0., 0.,
            0., 6., 0., 0.,
        ]);
        let names = [
            "move:move",
            "move:yaw",
            "move:pitch",
            "move:buttons",
            "",
            "view_lag_q",
            "",
            "hull_lag_q",
            "",
            "hull_back",
            "hull_span",
        ];
        return Some((rows, names.into_iter().map(GString::from).collect()));
    }
    if HS.extends(input) && HS.own(input) & 14 == 0 {
        let rows = PackedFloat64Array::from([
            15., 10., -1., 1., 9., 12., 0., 0., 4., 9., -90., 90., 0., 8., 0., 0., 14., 4., 0., 0.,
            0., 12., 0., 0., 14., 2., 0., 0., 0., 10., 0., 0., 0., 6., 0., 0.,
        ]);
        let names = [
            "move:move",
            "move:yaw",
            "move:pitch",
            "move:buttons",
            "",
            "view_lag_q",
            "",
            "view_back",
            "view_span",
        ];
        return Some((rows, names.into_iter().map(GString::from).collect()));
    }
    if lagged(input, 14) {
        let rows = PackedFloat64Array::from([
            15., 10., -1., 1., 9., 12., 0., 0., 4., 9., -90., 90., 0., 8., 0., 0., 1., 0., 0., 0.,
            14., 4., 0., 0., 0., 12., 0., 0., 14., 2., 0., 0., 0., 10., 0., 0., 0., 6., 0., 0.,
        ]);
        let names = [
            "move:move",
            "move:yaw",
            "move:pitch",
            "move:buttons",
            if AIRDRIFT.extends(input) {
                "attack"
            } else {
                "aim"
            },
            "",
            "view_lag_q",
            "",
            "view_back",
            "view_span",
        ];
        return Some((rows, names.into_iter().map(GString::from).collect()));
    }
    if ZOMBIE.extends(input) && ZOMBIE.own(input) & 14 == 0 {
        let rows = PackedFloat64Array::from([
            15., 10., -1., 1., 9., 12., 0., 0., 4., 9., -90., 90., 0., 8., 0., 0., 0., 3., 0., 0.,
            0., 12., 0., 0.,
        ]);
        let names = [
            "move:move",
            "move:yaw",
            "move:pitch",
            "move:buttons",
            "slot",
            "actions",
        ];
        return Some((rows, names.into_iter().map(GString::from).collect()));
    }
    if !PACKED.extends(input) || PACKED.own(input) & 14 != 0 {
        return None;
    }
    let rows = PackedFloat64Array::from([
        15., 10., -1., 1., 9., 12., 0., 0., 4., 9., -90., 90., 0., 8., 0., 0., 0., 4., 0., 0., 0.,
        13., 0., 0., 16., 5., 1., 1., 9., 16., 0., 0., 4., 16., -90., 90., 0., 8., 0., 0., 14., 1.,
        0., 0., 15., 10., -3., 3., 14., 13., 0., 0., 0., 10., 0., 0., 14., 2., 0., 0., 0., 7., 0.,
        0., 0., 5., 0., 0., 14., 8., 0., 0., 17., 7., 1., 0., 2., 0., 0., 0., 2., 0., 0., 0., 2.,
        0., 0., 0., 14., 3., 0., 0., 3., 0., 0., 0., 3., 0., 0., 0., 3., 0., 0., 0.,
    ]);
    let names = [
        "move:move",
        "move:yaw",
        "move:pitch",
        "move:buttons",
        "fire:slot",
        "fire:buttons",
        "",
        "move:yaw",
        "move:pitch",
        "weapon",
        "",
        "fire:reticle",
        "",
        "view_lag_q",
        "",
        "view_back",
        "view_span",
        "",
        "view_targets",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
    ];
    Some((rows, names.into_iter().map(GString::from).collect()))
}

pub(crate) fn neutralise(input: &mut Obj) -> bool {
    if arena_command(input, 16) {
        let Ok(mut steps) = input.get("move").try_to::<Obj>() else {
            return false;
        };
        steps.set("move", &Vector2::ZERO.to_variant());
        steps.set("buttons", &0i64.to_variant());
        if WO.extends(input) {
            input.set("grab", &false.to_variant());
        }
        if DR.extends(input) {
            input.set("use", &false.to_variant());
            clear_view(input);
        }
        return true;
    }
    if TPL.extends(input) && TPL.own(input) & 16 == 0 {
        input.set("move", &Vector2::ZERO.to_variant());
        return true;
    }

    #[cfg(all(feature = "motor2d", feature = "grid2d"))]
    if HUNGRY.extends(input)
        && HUNGRY.own(input) & 16 == 0
        && let Ok(mut command) = input.get("command").try_to::<Obj>()
    {
        crate::gs_2d::command::neutral(&mut command);
        return true;
    }
    if (PH.extends(input) && PH.own(input) & 16 == 0)
        || (LM.extends(input) && LM.own(input) & 16 == 0)
    {
        let Ok(mut steps) = input.get("move").try_to::<Obj>() else {
            return false;
        };
        steps.set("move", &Vector2::ZERO.to_variant());
        steps.set("buttons", &0i64.to_variant());
        return true;
    }
    if lagged(input, 16) {
        let Ok(mut steps) = input.get("move").try_to::<Obj>() else {
            return false;
        };
        steps.set("move", &Vector2::ZERO.to_variant());
        steps.set("buttons", &0i64.to_variant());
        if AIRDRIFT.extends(input) {
            input.set("attack", &false.to_variant());
        }
        clear_view(input);
        return true;
    }
    if ZOMBIE.extends(input) && ZOMBIE.own(input) & 16 == 0 {
        let Some(mut steps) = input.get("move").try_to::<Obj>().ok() else {
            return false;
        };
        steps.set("move", &Vector2::ZERO.to_variant());
        steps.set("buttons", &0.to_variant());
        input.set("actions", &0.to_variant());
        return true;
    }
    if !PACKED.extends(input) || PACKED.own(input) & 16 != 0 {
        return false;
    }
    KEYS.with(|k| {
        let (Some(mut steps), Some(mut fire)) = (
            held::<Object>(input, &k.move_),
            held::<Object>(input, &k.fire),
        ) else {
            return false;
        };
        write(&mut steps, &k.move_, Vector2::ZERO);
        write(&mut steps, &k.buttons, 0i64);
        write(&mut fire, &k.buttons, 0i64);
        true
    })
}

#[cfg(feature = "net_bits")]
pub(crate) fn clear_optional(input: &mut Obj) {
    KEYS.with(|k| {
        write(input, &k.view_lag_q, -1i64);
        write(input, &k.view_back, -1i64);
        write(input, &k.view_span, 0i64);
        write(input, &k.view_targets, VarArray::new());
        write(input, &k.weapon, 0i64);
        if let Some(mut fire) = held::<Object>(input, &k.fire) {
            fire.set("reticle", &Vector2::ZERO.to_variant());
        }
    });
}

#[cfg(feature = "net_bits")]
pub(crate) fn finish_read(input: &mut Obj) {
    KEYS.with(|k| {
        if let (Some(steps), Some(mut fire)) = (
            held::<Object>(input, &k.move_),
            held::<Object>(input, &k.fire),
        ) {
            fire.set(&k.yaw, &steps.get(&k.yaw));
            fire.set(&k.pitch, &steps.get(&k.pitch));
        }
    });
}

fn whole(v: Option<Variant>) -> i64 {
    v.map_or(0, |v| {
        v.try_to::<i64>()
            .or_else(|_| v.try_to::<f64>().map(|f| f as i64))
            .unwrap_or(0)
    })
}

/// The command as `FpsCommand::from_row` takes it, and its targets as seven whole numbers each.
pub(crate) fn row(input: &Obj) -> Option<([f64; 15], Vec<i64>)> {
    KEYS.with(|k| {
        let steps: Obj = held(input, &k.move_)?;
        let fire: Obj = held(input, &k.fire)?;
        let int = |of: &Obj, name| read::<i64>(of, name) as f64;
        let along: Vector2 = read(&steps, &k.move_);
        let row = [
            int(input, &k.tick),
            read(input, &k.delta),
            f64::from(along.x),
            f64::from(along.y),
            read(&steps, &k.yaw),
            read(&steps, &k.pitch),
            int(&steps, &k.buttons),
            int(&fire, &k.slot),
            int(&fire, &k.buttons),
            int(input, &k.weapon),
            int(input, &k.view_lag_q),
            int(input, &k.view_back),
            int(input, &k.view_span),
            f64::from(u8::from(read::<bool>(input, &k.lag_always))),
            WEAPON_BITS as f64,
        ];
        let mut targets = Vec::new();
        if let Ok(list) = input.get(&k.view_targets).try_to::<AnyArray>() {
            targets.reserve(list.len() * 7);
            for entry in list.iter_shared() {
                let Ok(e) = entry.try_to::<AnyArray>() else {
                    continue;
                };
                let eased = e.len() == 6;
                targets.extend((0..3).map(|i| whole(e.get(i))));
                targets.push(i64::from(eased));
                targets.extend((3..6).map(|i| if eased { whole(e.get(i)) } else { 0 }));
            }
        }
        Some((row, targets))
    })
}

/// A view target the rewind could use: three or six numbers, an id, and a span that goes on.
fn sound(entry: &Variant) -> bool {
    entry.try_to::<AnyArray>().is_ok_and(|e| {
        matches!(e.len(), 3 | 6)
            && whole(e.get(0)) > 0
            && whole(e.get(1)) >= 0
            && whole(e.get(2)) > 0
    })
}

/// `GSNetInput.sanitise` of Fatal Contact's command at [param rate] ticks a second. False, with nothing changed, for
/// another command or a class with its own `_sanitise`.
pub(crate) fn sanitise(input: &mut Obj, rate: i64) -> bool {
    #[cfg(all(feature = "motor2d", feature = "grid2d"))]
    if HUNGRY.extends(input)
        && HUNGRY.own(input) & 32 == 0
        && let Ok(mut command) = input.get("command").try_to::<Obj>()
    {
        let delta = input
            .get("delta")
            .to::<f64>()
            .clamp(0., 2. / rate.max(1) as f64);
        input.set("delta", &delta.to_variant());
        crate::gs_2d::command::sanitise(&mut command, 1200.);
        return true;
    }
    if arena_command(input, 32) {
        return KEYS.with(|k| {
            let Some(mut steps) = held::<Object>(input, &k.move_) else {
                return false;
            };
            let delta = read::<f64>(input, &k.delta).clamp(0., 2. / rate.max(1) as f64);
            write(input, &k.delta, delta);
            movement(k, &mut steps);
            if !BFH.extends(input) {
                let slot = read::<i64>(input, &k.slot).clamp(0, 7);
                write(input, &k.slot, slot);
            }
            if DR.extends(input) || SC.extends(input) {
                for (name, min, max) in [
                    (&k.view_lag_q, -1, 4095),
                    (&k.view_back, -1, 1023),
                    (&k.view_span, 0, 63),
                ] {
                    let value = read::<i64>(input, name).clamp(min, max);
                    write(input, name, value);
                }
            }
            true
        });
    }
    if TPL.extends(input) && TPL.own(input) & 32 == 0 {
        let delta = input
            .get("delta")
            .to::<f64>()
            .clamp(0., 2. / rate.max(1) as f64);
        input.set("delta", &delta.to_variant());
        let movement = input.get("move").to::<Vector2>();
        input.set("move", &movement.limit_length(Some(1.0)).to_variant());
        return true;
    }
    if LM.extends(input) && LM.own(input) & 32 == 0 {
        return KEYS.with(|k| {
            let Some(mut steps) = held::<Object>(input, &k.move_) else {
                return false;
            };
            let dt = read::<f64>(input, &k.delta).clamp(0., 2. / rate.max(1) as f64);
            write(input, &k.delta, dt);
            movement(k, &mut steps);
            true
        });
    }
    if PH.extends(input) && PH.own(input) & 32 == 0 {
        return KEYS.with(|k| {
            let Some(mut steps) = held::<Object>(input, &k.move_) else {
                return false;
            };
            let delta = read::<f64>(input, &k.delta).clamp(0., 2. / rate.max(1) as f64);
            write(input, &k.delta, delta);
            movement(k, &mut steps);
            let slot = input.get("slot").to::<i64>().clamp(0, 7);
            input.set("slot", &slot.to_variant());
            true
        });
    }
    if MM.extends(input) && MM.own(input) & 32 == 0 {
        return KEYS.with(|k| {
            let Some(mut steps) = held::<Object>(input, &k.move_) else {
                return false;
            };
            let delta = read::<f64>(input, &k.delta).clamp(0., 2. / rate.max(1) as f64);
            write(input, &k.delta, delta);
            movement(k, &mut steps);
            for (field, min, max) in [
                ("view_lag_q", -1, 1023),
                ("hull_lag_q", -1, 4095),
                ("hull_back", -1, 1023),
                ("hull_span", 0, 63),
            ] {
                let value = input.get(field).to::<i64>().clamp(min, max);
                input.set(field, &value.to_variant());
            }
            true
        });
    }
    if lagged(input, 32) {
        return KEYS.with(|k| {
            let Some(mut steps) = held::<Object>(input, &k.move_) else {
                return false;
            };
            let delta: f64 = read(input, &k.delta);
            write(input, &k.delta, delta.clamp(0., 2.0 / rate.max(1) as f64));
            movement(k, &mut steps);
            for (name, min, max) in [
                (&k.view_lag_q, -1, 4095),
                (&k.view_back, -1, 1023),
                (&k.view_span, 0, 63),
            ] {
                let value = read::<i64>(input, name).clamp(min, max);
                write(input, name, value);
            }
            true
        });
    }
    if ZOMBIE.extends(input) && ZOMBIE.own(input) & 32 == 0 {
        return KEYS.with(|k| {
            let Some(mut steps) = held::<Object>(input, &k.move_) else {
                return false;
            };
            let delta: f64 = read(input, &k.delta);
            write(input, &k.delta, delta.clamp(0.0, 2.0 / rate.max(1) as f64));
            movement(k, &mut steps);
            let slot = read::<i64>(input, &k.slot).clamp(0, 7);
            write(input, &k.slot, slot);
            let actions = input.get("actions").to::<i64>() & 4095;
            input.set("actions", &actions.to_variant());
            true
        });
    }
    if !BOUNDED.extends(input) || BOUNDED.own(input) != 0 {
        return false;
    }
    KEYS.with(|k| {
        let (Some(mut steps), Some(mut fire)) = (
            held::<Object>(input, &k.move_),
            held::<Object>(input, &k.fire),
        ) else {
            return false;
        };
        let delta: f64 = read(input, &k.delta);
        write(input, &k.delta, delta.clamp(0.0, 2.0 / rate.max(1) as f64));
        own(k, input, &mut steps, &mut fire);
        true
    })
}

/// `FcNetCommand._sanitise`: the game's own half.
pub(crate) fn sanitise_own(input: &mut Obj) {
    KEYS.with(|k| {
        if let (Some(mut steps), Some(mut fire)) = (
            held::<Object>(input, &k.move_),
            held::<Object>(input, &k.fire),
        ) {
            own(k, input, &mut steps, &mut fire);
        }
    });
}

/// Quantisation bounds each field alone; the length of a move, (1, 1) being 1.41, is bounded here.
fn movement(k: &Keys, steps: &mut Obj) {
    let along: Vector2 = read(steps, &k.move_);
    let along = if along.x.is_finite() && along.y.is_finite() {
        along.limit_length(Some(1.0))
    } else {
        Vector2::ZERO
    };
    let yaw: f64 = read(steps, &k.yaw);
    let yaw = if yaw.is_finite() {
        wrapf(yaw, -180.0, 180.0)
    } else {
        0.0
    };
    let pitch: f64 = read(steps, &k.pitch);
    let pitch = if pitch.is_finite() {
        pitch.clamp(-89.0, 89.0)
    } else {
        0.0
    };
    write(steps, &k.move_, along);
    write(steps, &k.yaw, yaw);
    write(steps, &k.pitch, pitch);
    let held_down = read::<i64>(steps, &k.buttons) & 0xff;
    write(steps, &k.buttons, held_down);
}

fn own(k: &Keys, input: &mut Obj, steps: &mut Obj, fire: &mut Obj) {
    movement(k, steps);
    let buttons = read::<i64>(fire, &k.buttons) & 0x1fff;
    let slot = read::<i64>(fire, &k.slot).clamp(0, MAX_SLOTS);
    write(fire, &k.slot, slot);
    write(fire, &k.buttons, buttons);
    // The movement's clamped angles, moved by the reticle: the shot, from a view already bounded.
    let (aim_yaw, aim_pitch) = crate::shot_aim::aimed_along(steps, &fire.to_variant());
    write(fire, &k.yaw, aim_yaw);
    write(fire, &k.pitch, aim_pitch);

    let bounded =
        |name: &StringName, least: i64, most: i64| read::<i64>(input, name).clamp(least, most);
    let lag = bounded(&k.view_lag_q, -1, 1023);
    let back = bounded(&k.view_back, -1, 127);
    let span = bounded(&k.view_span, 0, 31);
    let weapon = if buttons & ATTACK != 0 {
        bounded(&k.weapon, 0, (1 << WEAPON_BITS) - 1)
    } else {
        0
    };
    write(input, &k.view_lag_q, lag);
    write(input, &k.view_back, back);
    write(input, &k.view_span, span);
    write(input, &k.weapon, weapon);
    // The server's rewind judges a pair; one that cannot be a pair is dropped.
    let targets: VarArray = read(input, &k.view_targets);
    if !targets.is_empty() {
        let kept: VarArray = targets.iter_shared().filter(sound).collect();
        write(input, &k.view_targets, kept);
    }
}

#[cfg(feature = "net_bits")]
pub(crate) fn shot_lag(input: &Obj) -> bool {
    MM.extends(input) && MM.own(input) & 1 == 0
}
