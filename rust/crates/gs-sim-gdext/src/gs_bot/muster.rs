//! `GSSimBotMuster`: `GSBotMuster.update`, one call for every contact.

use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static MUSTER: Stock = Stock::new(
    "gs_bot_muster.gd",
    &["ready", "stage_of", "before_stage", "_flat", "update"],
);
static OBJECTIVE: Stock = Stock::new(
    "gs_bot_objective.gd",
    &[
        "flag_teams",
        "home_of",
        "enemy_of",
        "state_of",
        "has_flag",
        "cap_scale",
        "role_of",
        "carrying",
        "set_flag",
        "clear_flags",
    ],
);

pub(crate) fn ready(m: &Obj, team: i64) -> bool {
    if MUSTER.own(m) & 1 != 0 {
        return m.clone().call("ready", &[team.to_variant()]).booleanize();
    }
    !m.get("enabled").booleanize()
        || m.get("_ready")
            .to::<VarDictionary>()
            .get(team)
            .is_none_or(|v| v.booleanize())
}

pub(crate) fn publish(muster: &mut Obj, objective: &Obj, contacts: Variant, now: f64) {
    let hooks = MUSTER.own(muster);
    if hooks & 16 != 0 {
        muster.call("update", vslice![*objective, contacts, now]);
        return;
    }
    if !muster.get("enabled").booleanize() {
        for field in ["_ready", "_since", "_launched"] {
            muster.get(field).to::<VarDictionary>().clear();
        }
        return;
    }
    let Some(contacts) = contacts.try_to::<godot::builtin::AnyArray>().ok() else {
        return;
    };
    let mut native = GSSimBotMuster::new_gd();
    native.bind_mut().update(
        muster.clone(),
        objective.clone(),
        crate::any_dict::array(contacts),
        now,
        OBJECTIVE.own(objective) & 192 != 0,
        hooks & 12 != 0,
    );
}

pub(crate) fn flag(
    o: &mut Obj,
    team: i64,
    home: Vector3,
    at: Vector3,
    carrier: i64,
    state: i64,
    capture: Vector3,
) {
    if team < 0 {
        return;
    }
    if OBJECTIVE.own(o) & 256 != 0 {
        o.call(
            "set_flag",
            vslice![team, home, at, carrier, state, capture],
        );
        return;
    }
    let i = team as usize;
    let mut known = o.get("_known").to::<PackedByteArray>();
    let mut homes = o.get("_home").to::<PackedVector3Array>();
    let mut flags = o.get("_flag").to::<PackedVector3Array>();
    let mut captures = o.get("_capture").to::<PackedVector3Array>();
    let mut states = o.get("_state").to::<PackedInt32Array>();
    let mut carriers = o.get("_carrier").to::<PackedInt64Array>();
    if known.len() <= i {
        known.resize(i + 1);
        homes.resize(i + 1);
        flags.resize(i + 1);
        captures.resize(i + 1);
        states.resize(i + 1);
        carriers.resize(i + 1);
    }
    known[i] = 1;
    homes[i] = home;
    flags[i] = at;
    captures[i] = capture;
    states[i] = state as i32;
    carriers[i] = carrier;
    o.set("_known", &known.to_variant());
    o.set("_home", &homes.to_variant());
    o.set("_flag", &flags.to_variant());
    o.set("_capture", &captures.to_variant());
    o.set("_state", &states.to_variant());
    o.set("_carrier", &carriers.to_variant());
    o.set("active", &true.to_variant());
}

pub(crate) fn clear(o: &mut Obj) {
    if OBJECTIVE.own(o) & 512 != 0 {
        o.call("clear_flags", &[]);
        return;
    }
    let mut known = o.get("_known").to::<PackedByteArray>();
    known.as_mut_slice().fill(0);
    o.set("_known", &known.to_variant());
    o.set("point", &Vector3::INF.to_variant());
    o.set("active", &false.to_variant());
}

fn stages(muster: &mut Obj, objective: &mut Obj) -> Vec<(i32, Vector3, Vector3, bool)> {
    let known = objective.get("_known").to::<PackedByteArray>();
    let homes = objective.get("_home").to::<PackedVector3Array>();
    let flags = objective.get("_flag").to::<PackedVector3Array>();
    let states = objective.get("_state").to::<PackedInt32Array>();
    let own = OBJECTIVE.own(objective);
    let teams: Vec<i32> = if own & 1 != 0 {
        objective
            .call("flag_teams", &[])
            .to::<PackedInt32Array>()
            .to_vec()
    } else {
        known
            .as_slice()
            .iter()
            .enumerate()
            .filter(|(_, known)| **known == 1)
            .map(|(i, _)| i as i32)
            .collect()
    };
    let stock_stage = MUSTER.own(muster) & 2 == 0 && own & 0x30 == 0;
    let long =
        known.get(1) == Some(1) && known.get(2) == Some(1) && homes[1].distance_to(homes[2]) > 60.0;
    let mut rows = Vec::with_capacity(teams.len());
    for &team in &teams {
        let home = |o: &mut Obj, t: i32| {
            if own & 2 != 0 {
                o.call("home_of", &[t.to_variant()]).to()
            } else {
                homes.get(t as usize).unwrap_or(Vector3::INF)
            }
        };
        let here = home(objective, team);
        let enemy = if own & 4 != 0 {
            objective.call("enemy_of", vslice![team, here]).to::<i32>()
        } else {
            let mut best = f32::INFINITY;
            let mut other = -1;
            for &t in &teams {
                if t == team {
                    continue;
                }
                let d = here.distance_squared_to(flags[t as usize]);
                if d < best {
                    best = d;
                    other = t;
                }
            }
            other
        };
        let foe = home(objective, enemy);
        let stage = if stock_stage {
            if long && enemy >= 0 {
                here.lerp(foe, 0.3)
            } else {
                Vector3::INF
            }
        } else {
            muster.call("stage_of", vslice![*objective, team]).to()
        };
        let away = if own & 8 != 0 {
            objective
                .call("state_of", &[enemy.to_variant()])
                .to::<i32>()
                != HOME
        } else {
            states.get(enemy as usize).unwrap_or(HOME) != HOME
        };
        rows.push((team, stage, foe, away));
    }
    rows
}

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
        if self.roles.get(id) != Some(self.attack.clone()) {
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
        !(0..known.len())
            .any(|t| known[t] == 1 && state.get(t) == Some(&CARRIED) && carrier.get(t) == Some(&id))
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
        for (team, stage, foe, away) in stages(&mut muster, &mut objective) {
            let key = (team as i64).to_variant();
            let obj = objective.to_variant();
            if !stage.x.is_finite() || away {
                ready.set(&key, true);
                since.remove(&key);
                continue;
            }
            let line = flat(stage, foe);
            let (mut total, mut near) = (0_u32, 0_u32);
            for contact in contacts.iter_shared() {
                let Ok(c) = contact.try_to::<Gd<Object>>() else {
                    continue;
                };
                if !c.get("alive").booleanize()
                    || c.get("team").try_to::<i64>().ok() != Some(team as i64)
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
                            == "attack"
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
                    if off.try_to_relaxed::<f64>().is_ok_and(|d| d <= RADIUS) {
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
                d.get(&key)
                    .and_then(|v| v.try_to_relaxed::<f64>().ok())
                    .unwrap_or(other)
            };
            let mut go = now - at_or(&launched, f64::NEG_INFINITY) < WINDOW;
            if near > 0 && !go {
                let first = at_or(&since, now);
                since.set(&key, first);
                go = near as f64 >= SHARE * total as f64 || now - first >= WAIT;
                if go {
                    launched.set(&key, now);
                }
            }
            if near == 0 || go {
                since.remove(&key);
            }
            ready.set(&key, go || total == 0);
        }
    }
}
