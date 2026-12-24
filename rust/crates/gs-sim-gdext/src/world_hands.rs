//! [`GSSimWorld`]'s two per-player extras of a turn: the wall under a gun's barrel, and the flashlight.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_world::{Lamp, Site, Stance, Torch};

use crate::world::{Bodies, GSSimWorld};

/// The motor's rows, plus the script that knows where a wall turns a barrel.
pub(crate) struct Asking<'a> {
    pub(crate) bodies: Bodies<'a>,
    pub(crate) ask: Option<Callable>,
    /// Ids by table slot, read before the table is borrowed for the turns.
    pub(crate) ids: Vec<i64>,
    /// The hands that are measured here instead of asked for.
    #[cfg(all(feature = "arms", feature = "world_hold"))]
    pub(crate) hands: Option<std::cell::RefCell<crate::world_gun_walls::Measure>>,
}

impl Site for Asking<'_> {
    fn cols(&self, slot: usize) -> Option<&[f64]> {
        self.bodies.cols(slot)
    }

    fn barrel(&self, slot: usize, stance: &Stance) -> Option<Vec3> {
        let id = *self.ids.get(slot)?;
        #[cfg(all(feature = "arms", feature = "world_hold"))]
        if let Some(hands) = &self.hands
            && let Some(answer) = hands.borrow_mut().barrel(id, stance)
        {
            return answer;
        }
        let ask = self.ask.as_ref()?;
        let origin = stance.origin;
        let direction = stance.direction;
        let answer = ask.call(&[
            id.to_variant(),
            (stance.def as i64).to_variant(),
            Vector3::new(origin.x, origin.y, origin.z).to_variant(),
            Vector3::new(direction.x, direction.y, direction.z).to_variant(),
            stance.speed.to_variant(),
            stance.sights.to_variant(),
            stance.strafe.to_variant(),
        ]);
        let v = answer.try_to::<Vector3>().ok()?;
        (v != Vector3::ZERO).then(|| Vec3::new(v.x, v.y, v.z))
    }
}

#[godot_api(secondary)]
impl GSSimWorld {
    /// Who says where a wall turns a barrel, for the weapons whose handling asks: `ask(id, weapon, origin, direction,
    /// speed, sights, strafe)` returns the barrel in the view's space, or `Vector3.ZERO` for no wall. It runs inside
    /// [method turns] and must not call this object. An empty Callable detaches it.
    #[func]
    fn set_wall_barrel(&mut self, ask: Callable) {
        crate::calls::hit("GSSimWorld.set_wall_barrel");
        self.wall_barrel = ask.is_valid().then_some(ask);
    }

    /// The flashlight's rules: `enabled` (and allowed on this map), `battery`, its seconds, the recharge's seconds,
    /// the charge it takes to switch on again.
    #[func]
    fn set_flashlight_rules(
        &mut self,
        enabled: bool,
        battery: bool,
        battery_seconds: f64,
        recharge_seconds: f64,
        restart_charge: f64,
    ) {
        crate::calls::hit("GSSimWorld.set_flashlight_rules");
        self.lamp = Lamp {
            enabled,
            battery,
            battery_seconds,
            recharge_seconds,
            restart_charge,
        };
    }

    /// Seeds a player's flashlight, as at its first tick or after the script path ran it.
    #[func]
    fn set_flashlight(&mut self, id: i64, on: bool, charge: f64, held: bool) {
        crate::calls::hit("GSSimWorld.set_flashlight");
        self.torches.insert(id, Torch { on, held, charge });
    }

    /// One tick of the flashlights: `rows` of `id, pressed, alive`. Returns rows of `id, on, charge` for the same
    /// players in the same order. A player nobody seeded starts off and full.
    #[func]
    fn step_flashlights(&mut self, rows: PackedInt64Array, delta: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.step_flashlights");
        let rows = rows.as_slice();
        let mut out = Vec::with_capacity(rows.len());
        for row in rows.as_chunks::<3>().0 {
            let torch = self.torches.entry(row[0]).or_default();
            self.lamp.step(torch, row[1] != 0, row[2] != 0, delta);
            out.extend([row[0] as f64, f64::from(torch.on), torch.charge]);
        }
        PackedFloat64Array::from(out.as_slice())
    }
}
