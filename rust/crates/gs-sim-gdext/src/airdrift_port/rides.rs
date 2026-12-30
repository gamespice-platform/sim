//! Airdrift's bots, one tick (`airdrift_bots.gd`): where each stands, whether its ride is over, its command and what it
//! cost, for the whole list in one call. A script is called for a ride that ended, for a surf pilot's forecast, and for a
//! hook the game's own class overrides.
//!
//! Nothing here is borrowed while a script runs: a ride that ends teleports its player.

use std::time::Instant;

use godot::classes::{Node3D, PhysicsDirectSpaceState3D};
use godot::prelude::*;
use gs_sim_zones::EVENT_NONE;

use crate::names::{alive, held, names, read, read_array, read_dict, write};
use crate::route::GSSimRouteBots;
use crate::stock::Stock;
use crate::zones::GSSimRideBook;

type Obj = Gd<Object>;

static BOTS: Stock = Stock::new("airdrift_bots.gd", &["_wedged", "_finish"]);
const OWN_WEDGED: u32 = 1;
const OWN_FINISH: u32 = 2;

/// Columns of a player state's packed values, and `GSFpsState.Mode.GROUND`.
const VELOCITY: usize = 3;
const MODE: usize = 9;
const GROUND: i64 = 0;

names!(Keys {
    _book, _f, _finish, _native_routes, _on_ride_over, _pull, _riders, _wedged, air_accelerate, apply_command, buttons,
    command, controller, course, events_native, game, gravity, ids, max_air_wish_speed, max_slope_angle, max_speed,
    motion = "move", native, native_slot, pilot, pitch, players, route, slot, start, state, tick_rate, tunables, yaw,
});

/// One bot of this tick.
struct Row {
    player: Obj,
    rider: Obj,
    controller: Obj,
    slot: i64,
    at: Vector3,
    velocity: Vector3,
    grounded: bool,
}

impl Row {
    /// Where the player stands now.
    fn look(&mut self, k: &Keys) {
        let Some(state) = held::<Object>(&self.controller, &k.state) else {
            return;
        };
        let f: PackedFloat64Array = read(&state, &k._f);
        let f = f.as_slice();
        if f.len() <= MODE {
            return;
        }
        let three = |i: usize| Vector3::new(f[i] as f32, f[i + 1] as f32, f[i + 2] as f32);
        self.at = three(0);
        self.velocity = three(VELOCITY);
        self.grounded = f[MODE] as i64 == GROUND;
    }

    /// The rider's own command, written afresh: yaw, move and buttons.
    fn orders(&self, k: &Keys, yaw: f64, motion: Vector2, buttons: i64) -> Option<Obj> {
        let mut command = held::<Object>(&self.rider, &k.command)?;
        write(&mut command, &k.yaw, yaw);
        write(&mut command, &k.pitch, 0.0);
        write(&mut command, &k.motion, motion);
        write(&mut command, &k.buttons, buttons);
        Some(command)
    }
}

/// Route bots waiting for one call: those of one world under one set of tunables.
#[derive(Default)]
struct Batch {
    rows: Vec<Row>,
    slots: Vec<i32>,
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    tunables: Option<Obj>,
}

/// What every bot of a tick shares.
struct Tick<'a> {
    k: &'a Keys,
    bots: Obj,
    book: Gd<GSSimRideBook>,
    routes: Option<Gd<GSSimRouteBots>>,
    own: u32,
    step: f64,
    /// Bot ticks the route batch drove.
    driven: i64,
}

impl Tick<'_> {
    /// Applies `command` and books it.
    fn finish(&mut self, row: &mut Row, command: Option<Obj>, spent: i64) {
        let k = self.k;
        let Some(command) = command else {
            return;
        };
        if self.own & OWN_FINISH != 0 {
            self.bots.call(&k._pull, &[row.rider.to_variant()]);
            let told = [
                row.player.to_variant(),
                row.rider.to_variant(),
                command.to_variant(),
                spent.to_variant(),
            ];
            self.bots.call(&k._finish, &told);
            return;
        }
        row.controller
            .call(&k.apply_command, &[command.to_variant()]);
        self.book.bind_mut().drove_one(row.slot, row.at, spent);
    }

    /// Whether this ride is over for the course's `event`.
    fn over(&mut self, row: &Row, event: u8) -> bool {
        let wedged = (self.own & OWN_WEDGED != 0).then(|| {
            self.bots.call(&self.k._pull, &[row.rider.to_variant()]);
            let told = [row.at.to_variant(), row.rider.to_variant()];
            self.bots.call(&self.k._wedged, &told).booleanize()
        });
        self.book.bind_mut().over(row.slot, row.at, event, wedged)
    }

    /// Drives the waiting route bots in the order they were queued: their rays are cast in that order.
    fn flush(&mut self, batch: &mut Batch) {
        let k = self.k;
        let rows = std::mem::take(&mut batch.rows);
        let slots = std::mem::take(&mut batch.slots);
        let (Some(space), Some(t), Some(routes)) =
            (&batch.space, &batch.tunables, self.routes.as_mut())
        else {
            return;
        };
        if rows.is_empty() {
            return;
        }
        let limits = [
            &k.max_slope_angle,
            &k.gravity,
            &k.max_speed,
            &k.air_accelerate,
            &k.max_air_wish_speed,
        ]
        .map(|name| read::<f64>(t, name));
        let began = Instant::now();
        let out = routes.bind_mut().drive(
            PackedInt32Array::from(slots.as_slice()),
            rows.iter().map(|r| r.at).collect(),
            rows.iter().map(|r| r.velocity).collect(),
            rows.iter().map(|r| u8::from(r.grounded)).collect(),
            space.clone(),
            PackedFloat64Array::from(limits.as_slice()),
            self.step,
        );
        let each = began.elapsed().as_micros() as i64 / rows.len() as i64;
        let out = out.as_slice();
        let ok = out.len() == rows.len() * 4;
        if ok {
            self.driven += rows.len() as i64;
        }
        for (i, mut row) in rows.into_iter().enumerate() {
            let command = if ok {
                let c = &out[i * 4..i * 4 + 4];
                row.orders(k, c[0], Vector2::new(c[1] as f32, c[2] as f32), c[3] as i64)
            } else {
                held::<Object>(&row.rider, &k.command)
            };
            self.finish(&mut row, command, each);
        }
    }
}

/// Drives Airdrift's bots.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftRides {
    k: Keys,
}

#[godot_api]
impl GSSimAirdriftRides {
    /// This tick's command for every bot of [param bots] (`airdrift_bots.gd`), before the game moves anybody. A ride ends
    /// after [param ride_seconds], or after [param settle_seconds] within [param settle_radius] metres of one spot.
    /// Returns how many were driven by the route batch.
    #[func]
    fn drive(
        &self,
        bots: Gd<Object>,
        step: f64,
        ride_seconds: f64,
        settle_seconds: f64,
        settle_radius: f64,
    ) -> i64 {
        crate::calls::hit("GSSimAirdriftRides.drive");
        let k = &self.k;
        let (Some(game), Some(mut book)) = (
            held::<Object>(&bots, &k.game),
            held::<GSSimRideBook>(&bots, &k._book),
        ) else {
            return 0;
        };
        let mut rows = self.gather(&bots, &game);
        let Some(mut course) = held::<Object>(&bots, &k.course) else {
            for row in &mut rows {
                if let Some(command) = row.orders(k, 0.0, Vector2::ZERO, 0) {
                    row.controller
                        .call(&k.apply_command, &[command.to_variant()]);
                }
            }
            return 0;
        };
        let rate: i64 = read(&game, &k.tick_rate);
        book.bind_mut().begin(
            read(&course, &k.start),
            (ride_seconds * rate as f64) as i64,
            (settle_seconds * rate as f64) as i64,
            settle_radius,
            rate,
        );
        let mut tick = Tick {
            k,
            own: BOTS.own(&bots),
            routes: held(&bots, &k._native_routes),
            bots,
            book,
            step,
            driven: 0,
        };
        for row in &mut rows {
            if row.slot < 0 {
                row.slot = tick.book.bind_mut().add();
                write(&mut row.rider, &k.slot, row.slot);
                tick.bots.call("_push", &[row.rider.to_variant()]);
            }
        }
        let places: PackedVector3Array = rows.iter().map(|r| r.at).collect();
        let speeds: PackedVector3Array = rows.iter().map(|r| r.velocity).collect();
        let events: PackedByteArray = course
            .call(
                &k.events_native,
                &[places.to_variant(), speeds.to_variant()],
            )
            .try_to()
            .unwrap_or_default();
        // Every bot is judged before any is driven: only a ride that ended moves one here, and that one was judged.
        let over: Vec<bool> = rows
            .iter()
            .enumerate()
            .map(|(i, row)| tick.over(row, events.get(i).unwrap_or(EVENT_NONE)))
            .collect();
        let mut batch = Batch::default();
        for (mut row, over) in rows.into_iter().zip(over) {
            if over {
                // The rays queued so far see the world before this teleport.
                tick.flush(&mut batch);
                tick.bots.call(
                    &k._on_ride_over,
                    &[row.player.to_variant(), row.rider.to_variant()],
                );
                row.look(k);
            }
            if !row.player.is_instance_valid() {
                continue;
            }
            if let Some(mut pilot) = held::<Object>(&row.rider, &k.pilot) {
                let began = Instant::now();
                let state = row.controller.get(&k.state);
                let command = pilot.call(&k.command, &[state]).try_to().ok();
                tick.finish(&mut row, command, began.elapsed().as_micros() as i64);
                continue;
            }
            if let Some(slot) = route_slot(k, &row, tick.routes.as_ref()) {
                let space = row
                    .player
                    .clone()
                    .try_cast::<Node3D>()
                    .ok()
                    .and_then(|p| p.get_world_3d())
                    .and_then(|mut w| w.get_direct_space_state());
                let tunables = held::<Object>(&row.controller, &k.tunables);
                if space != batch.space || tunables != batch.tunables {
                    tick.flush(&mut batch);
                    batch.space = space;
                    batch.tunables = tunables;
                }
                batch.rows.push(row);
                batch.slots.push(slot);
                continue;
            }
            let command = row.orders(k, 0.0, Vector2::ZERO, 0);
            tick.finish(&mut row, command, 0);
        }
        tick.flush(&mut batch);
        tick.driven
    }
}

impl GSSimAirdriftRides {
    /// Every bot that has a player, oldest first.
    fn gather(&self, bots: &Obj, game: &Obj) -> Vec<Row> {
        let k = &self.k;
        let (players, riders) = (read_dict(game, &k.players), read_dict(bots, &k._riders));
        read_array(bots, &k.ids)
            .iter_shared()
            .filter_map(|id| {
                let player: Obj = players.get(&id)?.try_to().ok()?;
                let rider: Obj = riders.get(&id)?.try_to().ok()?;
                let mut row = Row {
                    controller: alive(&player, &k.controller)?,
                    slot: read(&rider, &k.slot),
                    player,
                    rider,
                    at: Vector3::ZERO,
                    velocity: Vector3::ZERO,
                    grounded: false,
                };
                row.look(k);
                Some(row)
            })
            .collect()
    }
}

/// The slot of a bot whose route is one of `routes`.
fn route_slot(k: &Keys, row: &Row, routes: Option<&Gd<GSSimRouteBots>>) -> Option<i32> {
    let route = held::<Object>(&row.rider, &k.route)?;
    let native = held::<Object>(&route, &k.native)?;
    (native.instance_id() == routes?.instance_id()).then(|| read(&route, &k.native_slot))
}
