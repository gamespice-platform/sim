//! Logic waves and end-of-round outputs use the same clock as the map's
//! other inputs. Flush once after all matching entities have fired.
use super::{GSSimZzMechanics, Obj, Stock, int, key, obj, origin};
use crate::{
    map_entities::{event, output},
    zz_tick::{as_obj, flag, rows},
};
use godot::prelude::*;

static MECHANICS: Stock = Stock::new(
    "zz_mechanics.gd",
    &["wave_changed", "announcer_off", "round_decided"],
);
static WAVES: Stock = Stock::new(
    "zz_logic_waves.gd",
    &["wave_started", "wave_ended", "key_float"],
);
static END: Stock = Stock::new("gs_map_win_lose.gd", &["decided"]);
static BEATS: Stock = Stock::new("gs_map_beats.gd", &["announcer_off", "flag"]);
static IO: Stock = Stock::new("gs_map_io.gd", &["settle"]);

fn entities(io: &Obj) -> Vec<Obj> {
    rows(&io.get("entities"))
        .iter()
        .filter_map(as_obj)
        .collect()
}

fn settle(io: &mut Obj) {
    if IO.own(io) != 0 {
        io.call("settle", &[]);
    } else {
        crate::map_io::settle(io);
    }
}

pub(crate) fn wave(owner: &mut Obj, number: i64, ended: bool) {
    if MECHANICS.own(owner) & 1 != 0 {
        owner.call("wave_changed", vslice![number, ended]);
        return;
    }
    let Some(mut io) = obj(owner, "_logic") else {
        return;
    };
    super::super::clock(owner, int(owner, "_last_tick"));
    for mut node in entities(&io) {
        if !WAVES.extends(&node) || !flag(&node, "alive") {
            continue;
        }
        let method = if ended { "wave_ended" } else { "wave_started" };
        if WAVES.own(&node) != 0 {
            node.call(method, vslice![io, number]);
            continue;
        }
        if flag(&node, "enabled") && key(&node, "wave").to_float() as i64 == number {
            output(
                &mut io,
                &node,
                if ended { "OnWaveEnd" } else { "OnWaveStart" },
                Variant::nil(),
                GString::new(),
            );
        }
    }
    settle(&mut io);
}

pub(crate) fn silent(owner: &mut Obj) -> bool {
    if MECHANICS.own(owner) & 2 != 0 {
        return owner.call("announcer_off", &[]).booleanize();
    }
    let Some(io) = obj(owner, "_logic") else {
        return false;
    };
    entities(&io).into_iter().any(|mut node| {
        if !BEATS.extends(&node) {
            return false;
        }
        if BEATS.own(&node) != 0 {
            return node.call("announcer_off", &[]).booleanize();
        }
        flag(&node, "enabled") && key(&node, "disableannoucner").to_float() != 0.
    })
}

pub(crate) fn decided(owner: &mut Obj, won: bool) {
    if MECHANICS.own(owner) & 4 != 0 {
        owner.call("round_decided", vslice![won]);
        return;
    }
    let Some(mut io) = obj(owner, "_logic") else {
        return;
    };
    super::super::clock(owner, int(owner, "_last_tick"));
    for mut node in entities(&io) {
        if !END.extends(&node) || !flag(&node, "alive") {
            continue;
        }
        if END.own(&node) != 0 {
            node.call("decided", vslice![io, won]);
            continue;
        }
        output(
            &mut io,
            &node,
            if won { "OnWin" } else { "OnLose" },
            Variant::nil(),
            GString::new(),
        );
        let camera = if key(&node, "origin").is_empty() {
            Variant::nil()
        } else {
            origin(&mut node, &io).to_variant()
        };
        event(
            &mut io,
            "round_end",
            vdict! {"entity"=>int(&node,"index"),"won"=>won,"time_scale"=>&node.get("_scale"),"seconds"=>&node.get("_seconds"),"camera"=>&camera},
        );
    }
    settle(&mut io);
}

#[godot_api(secondary)]
impl GSSimZzMechanics {
    #[func]
    fn wave_changed(mut owner: Obj, number: i64, ended: bool) {
        let _entered = crate::stock::entered(&owner, "wave_changed");
        wave(&mut owner, number, ended)
    }
    #[func]
    fn announcer_off(mut owner: Obj) -> bool {
        let _entered = crate::stock::entered(&owner, "announcer_off");
        silent(&mut owner)
    }
    #[func]
    fn round_decided(mut owner: Obj, won: bool) {
        let _entered = crate::stock::entered(&owner, "round_decided");
        decided(&mut owner, won)
    }
}
