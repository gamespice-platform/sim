use crate::game_frame::num;
use crate::stock::Stock;
use godot::classes::Control;
use godot::prelude::*;

static VITALS: Stock = Stock::new(
    "gs_vitals.gd",
    &["advance", "fraction", "armour_fraction", "streak_fraction"],
);
static DAMAGE: Stock = Stock::new("gs_damage_numbers.gd", &["advance"]);
static HIT: Stock = Stock::new("gs_hit_marker.gd", &["advance"]);
static SLOTS: Stock = Stock::new("gs_loadout_bar.gd", &[]);

pub(super) fn frame(piece: &mut Gd<Control>, delta: f64, editor: bool) {
    if SLOTS.extends(piece) {
        loadout(piece, delta);
        #[cfg(all(
            feature = "figure",
            feature = "motor",
            feature = "present",
            feature = "world_hold"
        ))]
        if piece.get("_icons_pending").booleanize() && piece.has_method("weapon_slot_layout") {
            crate::fc_hud::loadout::refresh(piece);
        }
    } else if !editor {
        if VITALS.extends(piece) {
            if VITALS.own(piece) & 1 != 0 {
                piece.call("advance", &[delta.to_variant()]);
            } else {
                vitals(piece, delta);
            }
        } else if DAMAGE.extends(piece) {
            if DAMAGE.own(piece) != 0 {
                piece.call("advance", &[delta.to_variant()]);
            } else {
                damage(piece, delta);
            }
        } else if HIT.extends(piece) {
            if HIT.own(piece) != 0 {
                piece.call("advance", &[delta.to_variant()]);
            } else {
                hit(piece, delta);
            }
        }
    }
}

pub(super) fn vitals(piece: &mut Gd<Control>, delta: f64) {
    let hooks = VITALS.own(piece);
    let since = num(&piece.clone().upcast(), "_since_streak");
    let ease = num(&piece.clone().upcast(), "ease_sec");
    let mut changed = since < 0.3;
    piece.set("_since_streak", &(since + delta).to_variant());
    let step = if ease <= 0.0 {
        1.0
    } else {
        1.0 - (-delta * 3.0 / ease).exp()
    };
    for (field, amount, total, method, mask) in [
        ("_shown", "health", "max_health", "fraction", 2),
        (
            "_shown_armour",
            "armour",
            "max_armour",
            "armour_fraction",
            4,
        ),
        (
            "_shown_streak",
            "streak",
            "streak_full",
            "streak_fraction",
            8,
        ),
    ] {
        let target = if hooks & mask != 0 {
            piece.call(method, &[]).to::<f64>()
        } else {
            let hud = &piece.clone().upcast();
            let maximum = if mask == 8 {
                num(hud, total).max(1.0)
            } else {
                num(hud, total)
            };
            (num(hud, amount) / maximum).clamp(0.0, 1.0)
        };
        let before = num(&piece.clone().upcast(), field);
        let next = before + (target - before) * step;
        let after = if ease <= 0.0 || (next - target).abs() < 0.001 {
            target
        } else {
            next
        };
        if before != after {
            piece.set(field, &after.to_variant());
            changed = true;
        }
    }
    if changed {
        piece.queue_redraw();
    }
}

pub(super) fn damage(piece: &mut Gd<Control>, delta: f64) {
    let mut entries = piece.get("entries").to::<Array<VarDictionary>>();
    if entries.is_empty() {
        return;
    }
    let life = num(&piece.clone().upcast(), "life_sec");
    for i in (0..entries.len()).rev() {
        let mut entry = entries.at(i);
        let age = entry.at("age").to::<f64>() + delta;
        if age >= life {
            entries.remove(i);
        } else {
            entry.set("age", age);
        }
    }
    piece.queue_redraw();
}

pub(super) fn hit(piece: &mut Gd<Control>, delta: f64) {
    let age = num(&piece.clone().upcast(), "age");
    if age <= num(&piece.clone().upcast(), "life") {
        piece.set("age", &(age + delta).to_variant());
        piece.queue_redraw();
    }
}

fn loadout(piece: &mut Gd<Control>, delta: f64) {
    let mut moving = false;
    let step = 1.0 - (-14.0 * delta).exp();
    let mut lift = piece.get("_lift").to::<Array<f64>>();
    let slots = piece.get("_slots").to::<VarArray>();
    for (i, slot) in slots.iter_shared().enumerate().take(lift.len()) {
        let selected = slot
            .to::<VarDictionary>()
            .get("selected")
            .is_some_and(|v| v.booleanize());
        let goal = if selected { 1.0 } else { 0.0 };
        let before = lift.at(i);
        if (before - goal).abs() > 0.002 {
            lift.set(i, before + (goal - before) * step);
            moving = true;
        }
    }
    let hud = &piece.clone().upcast();
    let share = if piece.get("_weight_on").booleanize() {
        (num(hud, "_carried") / num(hud, "_limit")).min(1.0)
    } else {
        0.0
    };
    let old = num(hud, "_shown_share");
    if (old - share).abs() > 0.002 {
        piece.set("_shown_share", &(old + (share - old) * step).to_variant());
        moving = true;
    }
    if moving {
        piece.queue_redraw();
    }
}
