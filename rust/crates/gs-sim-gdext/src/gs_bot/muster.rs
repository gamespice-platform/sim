//! `GSSimBotMuster`: `GSBotMuster.update`, one call for every contact.

use godot::prelude::*;

/// `GSBotMuster`'s constants (a subclass cannot redeclare them).
const RADIUS: f64 = 14.0;
const SHARE: f64 = 0.7;
const WAIT: f64 = 20.0;
const WINDOW: f64 = 6.0;
/// `GSBotObjective`'s values.
const HOME: i32 = 0;
const CARRIED: i32 = 1;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotMuster {}

/// What `GSBotObjective.role_of` and `carrying` read, fetched once an update.
struct Jobs {
    roles: VarDictionary,
    known: PackedByteArray,
    state: PackedInt32Array,
    carrier: PackedInt64Array,
    attack: Variant,
}

impl Jobs {
    fn read(objective: &Gd<Object>) -> Option<Self> {
        Some(Self {
            roles: objective.get("_roles").try_to().ok()?,
            known: objective.get("_known").try_to().ok()?,
            state: objective.get("_state").try_to().ok()?,
            carrier: objective.get("_carrier").try_to().ok()?,
            attack: StringName::from("attack").to_variant(),
        })
    }

    fn attacks_empty_handed(&self, id: &Variant) -> bool {
        if self.roles.get(id.clone()) != Some(self.attack.clone()) {
            return false;
        }
        let Ok(id) = id.try_to::<i64>() else {
            return false;
        };
        let (known, state, carrier) = (
            self.known.as_slice(),
            self.state.as_slice(),
            self.carrier.as_slice(),
        );
        !(0..known.len()).any(|t| {
            known[t] == 1 && state.get(t) == Some(&CARRIED) && carrier.get(t) == Some(&id)
        })
    }
}

fn flat(a: Vector3, b: Vector3) -> f64 {
    Vector2::new(a.x - b.x, a.z - b.z).length() as f64
}

#[godot_api]
impl GSSimBotMuster {
    /// One tick of an enabled `muster`: `_ready`, `_since` and `_launched` are written in place. `ask_jobs` calls the
    /// objective's `role_of` and `carrying` (a game overrides one), `ask_stage` the muster's `before_stage` and `_flat`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn update(
        &mut self,
        mut muster: Gd<Object>,
        mut objective: Gd<Object>,
        contacts: VarArray,
        now: f64,
        ask_jobs: bool,
        ask_stage: bool,
    ) {
        crate::calls::hit("GSSimBotMuster.update");
        let (Ok(mut ready), Ok(mut since), Ok(mut launched)) = (
            muster.get("_ready").try_to::<VarDictionary>(),
            muster.get("_since").try_to::<VarDictionary>(),
            muster.get("_launched").try_to::<VarDictionary>(),
        ) else {
            return;
        };
        let jobs = if ask_jobs {
            None
        } else {
            let Some(jobs) = Jobs::read(&objective) else {
                return;
            };
            Some(jobs)
        };
        let Ok(teams) = objective
            .call("flag_teams", &[])
            .try_to::<PackedInt32Array>()
        else {
            return;
        };
        for &team in teams.as_slice() {
            let key = (team as i64).to_variant();
            let obj = objective.to_variant();
            let Ok(stage) = muster
                .call("stage_of", &[obj.clone(), key.clone()])
                .try_to::<Vector3>()
            else {
                continue;
            };
            let home_of = |o: &mut Gd<Object>, t: &Variant| {
                o.call("home_of", std::slice::from_ref(t))
            };
            let own = home_of(&mut objective, &key);
            let enemy = objective.call("enemy_of", &[key.clone(), own]);
            let away = objective
                .call("state_of", std::slice::from_ref(&enemy))
                .try_to::<i32>()
                .is_ok_and(|s| s != HOME);
            if !stage.x.is_finite() || away {
                ready.set(key.clone(), true);
                since.remove(key);
                continue;
            }
            let Ok(foe) = home_of(&mut objective, &enemy).try_to::<Vector3>() else {
                continue;
            };
            let line = flat(stage, foe);
            let (mut total, mut near) = (0_u32, 0_u32);
            for contact in contacts.iter_shared() {
                let Ok(c) = contact.try_to::<Gd<Object>>() else {
                    continue;
                };
                if !c.get("alive").booleanize() || c.get("team").try_to::<i64>() != Ok(team as i64)
                {
                    continue;
                }
                let id = c.get("id");
                let attacking = match &jobs {
                    Some(j) => j.attacks_empty_handed(&id),
                    None => {
                        objective
                            .call("role_of", std::slice::from_ref(&id))
                            .stringify()
                            == GString::from("attack")
                            && objective
                                .call("carrying", std::slice::from_ref(&id))
                                .try_to::<i64>()
                                .is_ok_and(|t| t < 0)
                    }
                };
                if !attacking {
                    continue;
                }
                let Ok(at) = c.get("position").try_to::<Vector3>() else {
                    continue;
                };
                if ask_stage {
                    let at = at.to_variant();
                    if !muster
                        .call("before_stage", &[obj.clone(), key.clone(), at.clone()])
                        .booleanize()
                    {
                        continue;
                    }
                    total += 1;
                    let off = muster.call("_flat", &[at, stage.to_variant()]);
                    if off.try_to::<f64>().is_ok_and(|d| d <= RADIUS) {
                        near += 1;
                    }
                } else if flat(at, foe) > line {
                    total += 1;
                    if flat(at, stage) <= RADIUS {
                        near += 1;
                    }
                }
            }
            let at_or = |d: &VarDictionary, other: f64| {
                d.get(key.clone())
                    .and_then(|v| v.try_to::<f64>().ok())
                    .unwrap_or(other)
            };
            let mut go = now - at_or(&launched, f64::NEG_INFINITY) < WINDOW;
            if near > 0 && !go {
                let first = at_or(&since, now);
                since.set(key.clone(), first);
                go = near as f64 >= SHARE * total as f64 || now - first >= WAIT;
                if go {
                    launched.set(key.clone(), now);
                }
            }
            if near == 0 || go {
                since.remove(key.clone());
            }
            ready.set(key, go || total == 0);
        }
    }
}
