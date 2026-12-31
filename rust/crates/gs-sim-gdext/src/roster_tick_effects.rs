//! The modifiers of a row's tick start (`GSSimRosterTick`): `_expire_modifiers`, `_rebuild_effects` and `_fill_values_into`
//! of gs-player-controller's motor for a player who holds some, held one, or whose aggregate was handed out. The aggregate is
//! made from the definitions every tick, as the script does, so a definition edited or replaced while held counts at once.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_motor::effects::{Effects, expired};

use crate::roster_tick::{CLEAN, GSSimRosterTick, field, put};

/// A modifier's effects; `None` for one that touches noclip.
pub(crate) type Definition = Option<Effects>;

/// The effects a tick start leaves in the motor.
pub(crate) struct Rebuilt {
    aggregate: Gd<Object>,
    effects: Effects,
    /// Indices of the entries that end on this tick, last first.
    ended: Vec<usize>,
    /// Whether nothing is held any more.
    pub(crate) clean: bool,
    pub(crate) force: bool,
    pub(crate) grant: bool,
}

impl GSSimRosterTick {
    /// The effects of the next tick. Noclip needs the full native motor path.
    pub(crate) fn rebuilt(&self, motor: &Gd<Object>, state: &Gd<Object>) -> Option<Rebuilt> {
        self.effects_at(motor, state, 1)
    }

    pub(crate) fn effects_at(
        &self,
        motor: &Gd<Object>,
        state: &Gd<Object>,
        ahead: i64,
    ) -> Option<Rebuilt> {
        let k = &self.k;
        let held: AnyArray = field(state, &k.modifiers)?;
        let tick = field::<i64>(state, &k.tick)? + ahead;
        let mut out = Rebuilt {
            aggregate: field(motor, &k._effects)?,
            effects: Effects::default(),
            ended: Vec::new(),
            clean: true,
            force: false,
            grant: false,
        };
        if held.is_empty() {
            return Some(out);
        }
        let order: AnyArray = field(motor, &k._modifier_order)?;
        let defs: AnyDictionary = field(motor, &k.modifier_defs)?;
        for i in 0..held.len() {
            let entry: Vector2i = held.at(i).try_to().ok()?;
            // `modifier_at`: an index nobody registered has no effect.
            let def = usize::try_from(entry.x)
                .ok()
                .filter(|&at| at < order.len())
                .and_then(|at| defs.get(&order.at(at)))
                .filter(|v| !v.is_nil());
            let def = match def {
                Some(v) => Some(v.try_to::<Gd<Object>>().ok()?),
                None => None,
            };

            if expired(i64::from(entry.y), tick) {
                out.ended.insert(0, i);
                continue;
            }
            out.clean = false;
            if let Some(d) = &def {
                let force = field::<bool>(d, &k.forces_noclip)?;
                let grant = field::<bool>(d, &k.grants_noclip)?;
                if ahead == 1 && (force || grant) {
                    return None;
                }
                out.force |= force;
                out.grant |= grant;
                out.effects.apply(&self.definition(d)??);
            }
        }
        Some(out)
    }

    /// The nine values `rebuilt` fills a row with. `kept` is `_fill_clean`, empty until a tick with nothing held filled it.
    pub(crate) fn effect_values(
        &self,
        rebuilt: &Rebuilt,
        kept: &[f64],
        tunables: &Gd<Object>,
    ) -> Option<PackedFloat64Array> {
        let k = &self.k;
        let base = if kept.len() == CLEAN {
            [kept[2], kept[6], kept[7], kept[8]]
        } else {
            let gravity: f64 = field(tunables, &k.gravity)?;
            let jump = crate::fps_rows::jump(tunables);
            [
                jump,
                field(tunables, &k.air_accelerate)?,
                gravity,
                gravity * field::<f64>(tunables, &k.wall_run_gravity_scale)?,
            ]
        };
        Some(PackedFloat64Array::from(&rebuilt.effects.values(base)[..]))
    }

    /// Writes what `_expire_modifiers` and `_rebuild_effects` would have.
    pub(crate) fn write_effects(&self, motor: &mut Gd<Object>, state: &Gd<Object>, r: Rebuilt) {
        let k = &self.k;
        if !r.ended.is_empty()
            && let Some(mut held) = field::<Array<Vector2i>>(state, &k.modifiers)
        {
            for i in r.ended {
                held.remove(i);
            }
        }
        let (mut a, e) = (r.aggregate, r.effects);
        put(&mut a, &k.max_speed, e.max_speed);
        put(&mut a, &k.accelerate, e.accelerate);
        put(&mut a, &k.air_accelerate, e.air_accelerate);
        put(&mut a, &k.friction, e.friction);
        put(&mut a, &k.gravity, e.gravity);
        put(&mut a, &k.jump, e.jump);
        put(&mut a, &k.deny_jump, e.deny_jump);
        put(&mut a, &k.deny_crouch, e.deny_crouch);
        put(&mut a, &k.deny_move, e.deny_move);
        put(&mut a, &k.force_noclip, r.force);
        put(&mut a, &k.grant_noclip, r.grant);
        put(motor, &k._effects_clean, r.clean);
    }

    /// `d`'s effects, read once a pass; the outer `None` for a field that is not what `GSFpsModifier` has.
    fn definition(&self, d: &Gd<Object>) -> Option<Definition> {
        let id = d.instance_id();
        if let Some((_, kept)) = self.definitions.borrow().iter().find(|(of, _)| *of == id) {
            return Some(*kept);
        }
        let k = &self.k;
        let read = Some(Effects {
            max_speed: field(d, &k.max_speed_scale)?,
            accelerate: field(d, &k.accelerate_scale)?,
            air_accelerate: field(d, &k.air_accelerate_scale)?,
            friction: field(d, &k.friction_scale)?,
            gravity: field(d, &k.gravity_scale)?,
            jump: field(d, &k.jump_scale)?,
            deny_jump: field(d, &k.deny_jump)?,
            deny_crouch: field(d, &k.deny_crouch)?,
            deny_move: field(d, &k.deny_move)?,
        });
        self.definitions.borrow_mut().push((id, read));
        Some(read)
    }
}
