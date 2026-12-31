//! A confirmed hit updates both numbers and the marker before the next HUD frame.
use super::GSSimHudPiece;
use crate::game_frame::num;
use crate::stock::Stock;
use godot::classes::Control;
use godot::prelude::*;

static FLASH: Stock = Stock::new("gs_hit_marker.gd", &["flash"]);
static DAMAGE: Stock = Stock::new("gs_damage_numbers.gd", &["add", "_add"]);

pub(crate) fn flash(marker: &mut Gd<Control>, kill: bool, headshot: bool) {
    if !FLASH.extends(marker) || FLASH.own(marker) != 0 {
        marker.call("flash", vslice![kill, headshot]);
        return;
    }
    flash_stock(marker, kill, headshot);
}

fn flash_stock(marker: &mut Gd<Control>, kill: bool, headshot: bool) {
    if !kill
        && marker.get("kill").booleanize()
        && num(&marker.clone().upcast(), "age") < num(&marker.clone().upcast(), "life") * 0.5
    {
        return;
    }
    marker.set("kill", &kill.to_variant());
    marker.set("headshot", &headshot.to_variant());
    marker.set("age", &0.0f64.to_variant());
    let life = marker.get(if kill { "kill_sec" } else { "hit_sec" });
    marker.set("life", &life);
    marker.queue_redraw();
}

pub(crate) fn add(
    numbers: &mut Gd<Control>,
    victim: i64,
    amount: f64,
    point: Vector3,
    at: Vector2,
    headshot: bool,
) {
    if !DAMAGE.extends(numbers) || DAMAGE.own(numbers) & 1 != 0 {
        numbers.call("add", vslice![victim, amount, point, headshot]);
    } else if DAMAGE.own(numbers) & 2 != 0 {
        numbers.call("_add", vslice![victim, amount, point, at, headshot]);
    } else {
        add_stock(numbers, victim, amount, point, at, headshot);
    }
}

fn add_stock(
    numbers: &mut Gd<Control>,
    victim: i64,
    amount: f64,
    point: Vector3,
    at: Vector2,
    headshot: bool,
) {
    let mut entries = numbers.get("entries").to::<Array<VarDictionary>>();
    let merge = num(&numbers.clone().upcast(), "merge_sec");
    for mut entry in entries.iter_shared() {
        if entry.at("victim").to::<i64>() == victim && entry.at("age").to::<f64>() < merge {
            let total = entry.at("amount").to::<f64>() + amount;
            let head = entry.at("headshot").booleanize() || headshot;
            entry.set("amount", total);
            entry.set("headshot", head);
            entry.set("age", 0.0);
            numbers.queue_redraw();
            return;
        }
    }
    let seed = numbers.get("_seed").to::<i64>().wrapping_add(1);
    numbers.set("_seed", &seed.to_variant());
    let drift = ((seed.wrapping_mul(37) % 7 - 3) * 9) as f64;
    entries.push(&vdict! {
        "victim" => victim, "amount" => amount, "point" => point, "at" => at,
        "headshot" => headshot, "age" => 0.0, "drift" => drift,
    });
    numbers.queue_redraw();
}

#[godot_api(secondary)]
impl GSSimHudPiece {
    #[func(gd_self)]
    fn _flash_marker(this: Gd<Self>, kill: bool, headshot: bool) {
        flash_stock(&mut this.upcast(), kill, headshot);
    }

    #[func(gd_self)]
    fn _add_damage(
        this: Gd<Self>,
        victim: i64,
        amount: f64,
        point: Vector3,
        at: Vector2,
        headshot: bool,
    ) {
        add_stock(&mut this.upcast(), victim, amount, point, at, headshot);
    }
}
