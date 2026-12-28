//! Handing the bots' beat state between their minds (fc_bot_beat.gd) and gs-sim's bot table (fc_bot_state.gd).

use godot::prelude::*;

use super::bots::{GSSimFcBotTick, at, size};
use super::{as_object, int};
use crate::bot_table::GSSimBotTable;
use crate::names::{held, names, read, write};

/// A tick no tick follows, so the next one hands every bot over again.
const NO_TICK: i64 = -2;

/// The values of one bot's row in GSSimBotTable.import_row and export_bot.
const ROW: usize = 17;

names!(Names {
    brain,
    buttons,
    coasting,
    commands = "_commands",
    every,
    held,
    held_id,
    last_fire,
    last_move,
    last_think_tick,
    minds = "_minds",
    move_ = "move",
    native = "_native",
    on = "_on",
    pitch,
    player_id,
    players = "_players",
    recoil_comp,
    ride,
    slot,
    synced,
    table = "_table",
    takes,
    takes_seen = "_takes",
    throw_stage,
    tick = "_tick",
    tier_on = "_tier_on",
    tiers,
    view_from,
    view_to,
    yaw,
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// The fields a table takes over; with `may_coast` false the bot thinks every tick.
fn beat_state(k: &Names, mind: &Gd<Object>, may_coast: bool) -> PackedFloat64Array {
    let mut s = [0.0_f64; ROW];
    let walk = held::<Object>(mind, &k.last_move);
    if may_coast && walk.is_some() && read::<bool>(mind, &k.coasting) {
        s[0] = read::<i64>(mind, &k.every) as f64;
    }
    s[1] = read::<i64>(mind, &k.last_think_tick) as f64;
    let mut pair = |at: usize, v: Vector2| {
        s[at] = v.x as f64;
        s[at + 1] = v.y as f64;
    };
    pair(2, read(mind, &k.view_from));
    pair(4, read(mind, &k.view_to));
    pair(15, read(mind, &k.recoil_comp));
    if let Some(walk) = &walk {
        pair(6, read(walk, &k.move_));
        s[8] = read(walk, &k.yaw);
        s[9] = read(walk, &k.pitch);
        s[10] = read::<i64>(walk, &k.buttons) as f64;
    }
    if let Some(fire) = held::<Object>(mind, &k.last_fire) {
        s[11] = read::<i64>(&fire, &k.slot) as f64;
        s[12] = read::<i64>(&fire, &k.buttons) as f64;
        s[13] = read(&fire, &k.yaw);
        s[14] = read(&fire, &k.pitch);
    }
    PackedFloat64Array::from(s.as_slice())
}

impl GSSimFcBotTick {
    /// The command in `mind`'s `field`, made of `script` when it has none.
    fn command(
        &self,
        mind: &mut Gd<Object>,
        field: &StringName,
        script: &str,
    ) -> Option<Gd<Object>> {
        held::<Object>(mind, field).or_else(|| {
            let made = self.script(script).call("new", &[]);
            mind.set(field, &made);
            as_object(&made)
        })
    }

    /// Script asks for one bot's state back between ticks (a tick rate change).
    pub(super) fn take_back_one(&self, mind: &mut Gd<Object>) {
        NAMES.with(|k| self.put_back(k, mind));
    }

    /// The state the table holding `mind` has for it back in the mind's fields, and none held.
    fn put_back(&self, k: &Names, mind: &mut Gd<Object>) {
        let row = held::<GSSimBotTable>(mind, &k.held)
            .map(|table| table.bind().export_bot(read(mind, &k.held_id)))
            .unwrap_or_default();
        mind.set(&k.held, &Variant::nil());
        let mut minds = self.script("mind");
        let takes = read::<i64>(&minds, &k.takes) + 1;
        write(&mut minds, &k.takes, takes);
        let s = row.as_slice();
        if s.len() != ROW {
            return;
        }
        let pair = |at: usize| Vector2::new(s[at] as f32, s[at + 1] as f32);
        write(mind, &k.last_think_tick, s[1] as i64);
        write(mind, &k.view_from, pair(2));
        write(mind, &k.view_to, pair(4));
        write(mind, &k.recoil_comp, pair(15));
        if (s[1] as i64) < 0 {
            return;
        }
        if let Some(mut walk) = self.command(mind, &k.last_move, "move_command") {
            write(&mut walk, &k.move_, pair(6));
            write(&mut walk, &k.yaw, s[8]);
            write(&mut walk, &k.pitch, s[9]);
            write(&mut walk, &k.buttons, s[10] as i64);
        }
        if let Some(mut fire) = self.command(mind, &k.last_fire, "fire_command") {
            write(&mut fire, &k.slot, s[11] as i64);
            write(&mut fire, &k.buttons, s[12] as i64);
            write(&mut fire, &k.yaw, s[13]);
            write(&mut fire, &k.pitch, s[14]);
        }
    }

    /// Every bot's state back in its mind, and none held: the next tick hands them over again.
    pub(super) fn let_go(&self, state: &mut Gd<Object>) {
        NAMES.with(|k| {
            let table = held::<Object>(state, &k.table);
            let minds = state.get(&k.minds);
            for i in 0..size(&minds) {
                if let Some(mut mind) = as_object(&at(&minds, i))
                    && held::<Object>(&mind, &k.held) == table
                {
                    self.put_back(k, &mut mind);
                }
            }
            minds.call("clear", &[]);
            state.get(&k.players).call("clear", &[]);
            write(state, &k.tick, NO_TICK);
        });
    }

    /// Every bot's state from its mind into the table: on the first tick, and when the bots or the tick jumped.
    pub(super) fn hand_over(&self, state: &mut Gd<Object>, players: &Variant, minds: &Variant) {
        self.let_go(state);
        NAMES.with(|k| {
            if let Some(mut commands) = held::<Object>(state, &k.commands) {
                write(&mut commands, &k.synced, false);
            }
            state
                .get(&k.players)
                .call("assign", std::slice::from_ref(players));
            state
                .get(&k.minds)
                .call("assign", std::slice::from_ref(minds));
            let Some(mut table) = held::<GSSimBotTable>(state, &k.table) else {
                return;
            };
            let ids: Vec<i32> = (0..size(players))
                .map(|i| {
                    as_object(&at(players, i))
                        .map_or(-1, |bot| read::<i64>(&bot, &k.player_id) as i32)
                })
                .collect();
            table
                .bind_mut()
                .roster(PackedInt32Array::from(ids.as_slice()));
            for i in 0..size(minds) {
                if as_object(&at(players, i)).is_none() {
                    continue;
                }
                let Some(mut mind) = as_object(&at(minds, i)) else {
                    continue;
                };
                // A mind another game's table still has.
                if held::<Object>(&mind, &k.held).is_some() {
                    self.put_back(k, &mut mind);
                }
                self.script("bots").call("pair_of", &[mind.to_variant()]);
                let free = held::<Object>(&mind, &k.brain).is_some()
                    && held::<Object>(&mind, &k.ride).is_none()
                    && read::<i64>(&mind, &k.throw_stage) == 0;
                let row = beat_state(k, &mind, free);
                if table.bind_mut().import_row(i, row) {
                    mind.set(&k.held, &table.to_variant());
                    write(&mut mind, &k.held_id, ids[i as usize] as i64);
                }
            }
            let takes = int(&self.script("mind").get(&k.takes));
            write(state, &k.takes_seen, takes);
        });
    }

    /// The gs-sim tier this tick's beats may come from, for the bot table; nil when tiers are off.
    pub(super) fn native_tiers(&self) -> Variant {
        NAMES.with(|k| {
            let bots = self.script("bots");
            if !read::<bool>(&bots, &k.tier_on) {
                return Variant::nil();
            }
            held::<Object>(&bots, &k.tiers)
                .filter(|tiers| read::<bool>(tiers, &k.on))
                .map_or(Variant::nil(), |tiers| tiers.get(&k.native))
        })
    }
}
