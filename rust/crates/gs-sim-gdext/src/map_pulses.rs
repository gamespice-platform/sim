//! `GSSimMapPulses`: who a map's hurt volumes or resupply lockers pulse this tick, off the server's resident player table.
//! The script hears only of a pulse that is due, and deals the damage or the supplies.

use crate::player_state::GSSimPlayerState;
use godot::global::is_same;
use godot::prelude::*;
use gs_sim_players::pulses::{Hull, Pulses, Stands};

/// `GSFpsState.Mode.NOCLIP`.
const NOCLIP: i64 = 2;

/// One kind of volume; [method set_volumes] and [method set_rules] come first.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapPulses {
    held: Pulses,
    /// The volume list and the hull and tick rate last handed over to `prepare`.
    from: Option<Variant>,
    hull: Option<(Vector3, i64)>,
}

#[godot_api]
impl GSSimMapPulses {
    /// The volumes, seven floats each: position, size, the side it serves (0 = both). With [param shared] a player waits
    /// after a pulse from any of them, else after each volume's own.
    #[func]
    fn set_volumes(&mut self, rows: PackedFloat32Array, shared: bool) {
        crate::calls::hit("GSSimMapPulses.set_volumes");
        self.held.set(rows.as_slice(), shared);
    }

    /// Takes the [param volumes] (`box`, `team`) and the hull (radius, standing, crouched) when either changed. A new
    /// tick rate keeps the [param seconds] each player still waits.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn prepare(
        &mut self,
        volumes: Array<VarDictionary>,
        tick: i64,
        rate: i64,
        hull: Vector3,
        below: f64,
        seconds: f64,
        shared: bool,
    ) {
        crate::calls::hit("GSSimMapPulses.prepare");
        let list = volumes.to_variant();
        if !self.from.as_ref().is_some_and(|from| is_same(from, &list)) {
            self.from = Some(list);
            let mut rows = Vec::with_capacity(volumes.len() * 7);
            for volume in volumes.iter_shared() {
                let area: Aabb = volume
                    .get("box")
                    .and_then(|v| v.try_to().ok())
                    .unwrap_or_default();
                let team: f64 = volume
                    .get("team")
                    .and_then(|v| v.try_to_relaxed::<i64>().ok())
                    .unwrap_or(0) as f64;
                rows.extend([area.position.x, area.position.y, area.position.z]);
                rows.extend([area.size.x, area.size.y, area.size.z, team as f32]);
            }
            self.held.set(&rows, shared);
        }
        if self.hull != Some((hull, rate)) {
            if let Some((_, was)) = self.hull
                && was > 0
                && was != rate
            {
                self.held.rescale(tick, rate as f64 / was as f64);
            }
            self.hull = Some((hull, rate));
            let interval = ((seconds * rate as f64).round() as i64).max(1);
            self.held.set_rules(
                Hull {
                    radius: hull.x as f64,
                    below,
                    stand: hull.y as f64,
                    crouch: hull.z as f64,
                },
                interval,
            );
        }
    }

    /// The players' hull in metres ([param below]: under the feet) and the ticks between two pulses.
    #[func]
    fn set_rules(&mut self, radius: f64, below: f64, stand: f64, crouch: f64, interval: i64) {
        crate::calls::hit("GSSimMapPulses.set_rules");
        let hull = Hull {
            radius,
            below,
            stand,
            crouch,
        };
        self.held.set_rules(hull, interval);
    }

    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimMapPulses.reset");
        self.held.reset();
    }

    /// The tick rate changed at tick [param now] by [param ratio]: every wait keeps its seconds.
    #[func]
    fn rescale(&mut self, now: i64, ratio: f64) {
        crate::calls::hit("GSSimMapPulses.rescale");
        self.held.rescale(now, ratio);
    }

    /// (player id, volume) of every pulse due at [param tick] over the living players of [param state]'s roster, their
    /// waits started. Volume -1 is a player whose motor row the script changed since: ask [method pulse_at].
    #[func]
    pub(crate) fn pulses(&mut self, state: Gd<GSSimPlayerState>, tick: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimMapPulses.pulses");
        let mut out = Vec::new();
        if self.held.is_empty() {
            return PackedInt64Array::new();
        }
        self.held.sweep(tick);
        let table = state.bind();
        let motor = table.motor.as_ref().map(|m| m.bind());
        let states = table.states();
        for &row in states.roster() {
            let held = motor.as_ref().map(|m| (m, m.keyed_slot(row)));
            let cols = held.and_then(|(m, slot)| m.resident_cols(slot));
            let Some(s) = states.sense(row, cols).filter(|s| s.alive) else {
                continue;
            };
            if !(s.motor && held.is_some_and(|(m, slot)| m.is_current(slot))) {
                out.extend([s.id, -1]);
            } else if s.mode != NOCLIP {
                let who = Stands {
                    id: s.id,
                    team: s.team,
                    feet: s.position,
                    crouch: s.crouch,
                };
                self.held.at(&who, tick, |v| out.extend([who.id, v]));
            }
        }
        out.into()
    }

    /// The volumes that pulse one player standing at [param feet], their waits started.
    #[func]
    pub(crate) fn pulse_at(
        &mut self,
        id: i64,
        team: i64,
        feet: Vector3,
        crouch: f64,
        tick: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimMapPulses.pulse_at");
        let who = Stands {
            id,
            team,
            feet: [feet.x, feet.y, feet.z].map(f64::from),
            crouch,
        };
        let mut out = Vec::new();
        self.held.at(&who, tick, |v| out.push(v));
        out.into()
    }
}
