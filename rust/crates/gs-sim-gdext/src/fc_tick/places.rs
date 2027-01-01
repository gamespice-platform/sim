//! The same FC volume rows feed the motor batch, roster turns and individual prediction.
use crate::stock::Stock;
use crate::volumes::GSSimVolumes;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;
type Rows = PackedFloat64Array;
const UNIT: f64 = 0.01905;
const BRUSH: i64 = 1;
const LADDER: i64 = 2;
const WATER: i64 = 4;
const PIT: i64 = 8;

fn list(obj: &Obj, key: &str) -> AnyArray {
    obj.get(key)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

fn number(obj: &Obj, key: &str) -> f64 {
    super::float(&obj.get(key))
}

fn bounds(row: &Variant) -> Option<Aabb> {
    row.try_to::<AnyDictionary>()
        .ok()?
        .get("box")?
        .try_to()
        .ok()
}

fn vector(out: &mut Rows, v: Vector3) {
    out.extend([v.x as f64, v.y as f64, v.z as f64]);
}

fn add_box(out: &mut Rows, area: Aabb) {
    vector(out, area.position);
    vector(out, area.size);
}

pub(super) fn build(pre: &mut Obj, map: &Obj) -> bool {
    static MAP: Stock = Stock::new("fc_map.gd", &["pit_at"]);
    static MECH: Stock = Stock::new("fc_map_mechanics.gd", &["simulate", "acts", "hull_at"]);
    let mechanics = super::object(map, "mechanics");
    let own_pits = MAP.own(map) != 0;
    let own_mech = mechanics.as_ref().is_some_and(|m| MECH.own(m) != 0);
    pre.set("_map_id", &map.instance_id().to_i64().to_variant());
    pre.set(
        "_mech_id",
        &mechanics
            .as_ref()
            .map_or(0, |m| m.instance_id().to_i64())
            .to_variant(),
    );
    pre.set("_own_pits", &own_pits.to_variant());
    pre.set("_own_mech", &own_mech.to_variant());
    let mut boxes = Vec::new();
    if let Some(mech) = mechanics {
        for (name, mask) in [
            ("pushes", BRUSH),
            ("gravity", BRUSH),
            ("conveyors", BRUSH),
            ("water", WATER),
            ("ladders", LADDER),
        ] {
            let rows = list(&mech, name);
            pre.set(
                &StringName::from(format!("_{name}").as_str()),
                &(rows.len() as i64).to_variant(),
            );
            for row in rows.iter_shared() {
                let area = if mask == BRUSH {
                    bounds(&row)
                } else {
                    row.try_to().ok()
                };
                if let Some(area) = area {
                    boxes.push((area, mask));
                }
            }
        }
    }
    let pits = list(map, "pits");
    pre.set("_pits", &(pits.len() as i64).to_variant());
    boxes.extend(
        pits.iter_shared()
            .filter_map(|row| bounds(&row).map(|area| (area, PIT))),
    );
    pre.set("_boxes", &(boxes.len() as i64).to_variant());
    let builds = (super::int(&pre.get("_builds")) + 1).to_variant();
    pre.set(
        "_builds",
        &builds,
    );
    let usable = !own_pits && !own_mech;
    pre.set("_usable", &usable.to_variant());
    if usable {
        let mut volumes = pre
            .get("_native")
            .try_to::<Gd<crate::volumes::GSSimVolumes>>()
            .unwrap_or_else(|_| {
                let made = crate::volumes::GSSimVolumes::new_gd();
                pre.set("_native", &made.to_variant());
                made
            });
        let mut volumes = volumes.bind_mut();
        volumes.clear();
        for (area, mask) in boxes {
            volumes.add_masked(area, mask);
        }
    }
    usable
}

struct Places {
    rules: Rows,
    pushes: Rows,
    gravities: Rows,
    conveyors: Rows,
    pits: Rows,
    climb: Rows,
    swim: Rows,
}

impl Places {
    fn new(map: &Obj, gravity: f64, own: bool) -> Self {
        let mut places = Self {
            rules: Rows::from(
                &[
                    UNIT * 2.0,
                    UNIT * 3.0,
                    gravity,
                    0.0,
                    f64::NEG_INFINITY,
                    0.0,
                    0.0,
                ][..],
            ),
            pushes: Rows::new(),
            gravities: Rows::new(),
            conveyors: Rows::new(),
            pits: Rows::new(),
            climb: Rows::new(),
            swim: Rows::new(),
        };
        if !own && let Some(mech) = super::object(map, "mechanics") {
            for (key, out) in [
                ("pushes", &mut places.pushes),
                ("gravity", &mut places.gravities),
                ("conveyors", &mut places.conveyors),
            ] {
                for row in list(&mech, key).iter_shared() {
                    let Ok(entry) = row.try_to::<AnyDictionary>() else {
                        continue;
                    };
                    let Some(area) = bounds(&row) else {
                        continue;
                    };
                    add_box(out, area);
                    if key == "gravity" {
                        out.push(super::float(&entry.get("scale").unwrap_or_default()));
                    } else {
                        vector(out, entry.get("push").unwrap_or_default().to());
                        if key == "pushes" {
                            out.push(if entry.get("once").is_some_and(|v| v.booleanize()) {
                                1.0
                            } else {
                                0.0
                            });
                        }
                    }
                }
            }
        }
        places
    }

    fn modes(&mut self, ladder: &Obj, swim: &Obj, tun: &Obj, state: &Obj) {
        self.rules[5] = UNIT * 10.0;
        self.rules[6] = 32.0;
        let pitch = number(state, "pitch");
        let stand = number(tun, "stand_height");
        let height = stand
            + (number(tun, "crouch_height") - stand)
                * crate::fps_state::value::<f64>(state, "crouch_fraction").clamp(0.0, 1.0);
        let climb = list(ladder, "volumes");
        self.climb.extend([
            2.0,
            number(ladder, "mode_id"),
            number(ladder, "climb_speed"),
            number(ladder, "jump_off_speed"),
            number(ladder, "reach"),
            1.0,
            1.0,
            number(tun, "radius"),
            height,
            pitch,
            climb.len() as f64,
        ]);
        for area in climb.iter_shared() {
            add_box(&mut self.climb, area.to());
        }
        let water = list(swim, "volumes");
        self.swim.extend([
            1.0,
            number(swim, "mode_id"),
            number(swim, "swim_speed"),
            number(swim, "accelerate"),
            number(swim, "waist"),
            number(swim, "float_depth"),
            number(swim, "exit_speed"),
            number(swim, "exit_reach"),
            number(swim, "idle_sink_speed"),
            number(swim, "friction"),
            pitch,
            water.len() as f64,
        ]);
        for area in water.iter_shared() {
            add_box(&mut self.swim, area.to());
        }
    }
}

pub(super) fn batch(pre: &mut Obj, native: &Obj, map: &Obj, gravity: f64) -> bool {
    let Ok(mut batch) = native.clone().try_cast::<crate::batch::GSSimMotorBatch>() else {
        return pre
            .call("_tell_batch", vslice![*native, *map, gravity])
            .booleanize();
    };
    let p = Places::new(map, gravity, false);
    let ok = batch.bind_mut().set_places(
        p.rules,
        p.pushes,
        p.gravities,
        p.conveyors,
        p.pits,
        p.climb,
        p.swim,
    );
    pre.set("_told_batch", &native.instance_id().to_i64().to_variant());
    let told_build = pre.get("_builds");
    pre.set("_told_build", &told_build);
    pre.set("_told_gravity", &gravity.to_variant());
    pre.set("_told", &ok.to_variant());
    ok
}

pub(super) fn modes(turns: &Obj, map: &Obj, player: &Obj, gravity: f64) -> Option<()> {
    let mut turn = turns
        .clone()
        .try_cast::<crate::roster_turn::GSSimRosterTurn>()
        .ok()?;
    let controller = super::object(player, "controller")?;
    let tunables = super::path(&controller, &["motor", "tunables"])?;
    let state = super::object(&controller, "state")?;
    let ladder = super::object(player, "ladder")?;
    let swim = super::object(player, "swim")?;
    let stock = |o: &Obj, file: &str| {
        o.get_script()
            .is_some_and(|s| s.get_path().to_string().ends_with(file))
    };
    let mut p = Places::new(map, gravity, false);
    if stock(&ladder, "/fc_ladder_mode.gd") && stock(&swim, "/gs_fps_swim_mode.gd") {
        p.modes(&ladder, &swim, &tunables, &state);
    }
    turn.bind_mut()
        .modes(p.rules, p.pushes, p.gravities, p.conveyors, p.climb, p.swim);
    Some(())
}

pub(crate) fn visit(
    pre: &Obj,
    map: &Obj,
    motor: &Obj,
    state: &Obj,
    ladder: &Obj,
    swim: &Obj,
    stock: bool,
) -> Option<()> {
    let tun = super::object(motor, "tunables")?;
    let mut p = Places::new(
        map,
        number(&tun, "gravity"),
        pre.get("_own_mech").booleanize(),
    );
    if stock {
        p.modes(ladder, swim, &tun, state);
    }
    p.rules[3] = 1.8;
    p.rules[5] = UNIT * 10.0;
    p.rules[6] = 32.0;
    for row in list(map, "pits").iter_shared() {
        add_box(&mut p.pits, bounds(&row)?);
    }
    let mut visit = super::object(pre, "_visit")?;
    let mut native = visit
        .get("_native")
        .try_to::<Gd<crate::map_places::GSSimMapPlaces>>()
        .ok()?;
    let ok = native.bind_mut().set_places(
        p.rules,
        p.pushes,
        p.gravities,
        p.conveyors,
        p.pits,
        p.climb,
        p.swim,
    );
    visit.set("_on", &ok.to_variant());
    Some(())
}

fn pit(map: &Obj, index: i64, tick: i64) -> Option<AnyDictionary> {
    let Some(mut jail) = super::object(map, "jail") else {
        return list(map, "pits")
            .get(usize::try_from(index).ok()?)?
            .try_to()
            .ok();
    };
    static JAIL: Stock = Stock::new("fc_jail.gd", &["resolve", "cell", "cell_yaw", "is_open"]);
    if !JAIL.extends(&jail) || JAIL.own(&jail) != 0 {
        return jail.call("resolve", vslice![index, tick]).try_to().ok();
    }
    let roles = crate::any_dict::element(&jail.get("roles"));
    let role = if jail.get("enabled").booleanize() {
        roles.get(index).map_or(0, |v| super::int(&v))
    } else {
        0
    };
    let opened = super::int(&jail.get("opened_at"));
    let open = opened >= 0 && tick >= opened && tick < opened + super::int(&jail.get("open_ticks"));
    let at = match role {
        2 => return None,
        1 => super::int(&jail.get("button_index")),
        3 if !open => super::int(&jail.get("button_index")),
        _ => index,
    };
    list(&jail, "_pits")
        .get(usize::try_from(at).ok()?)?
        .try_to()
        .ok()
}

pub(crate) fn send(
    pre: &Obj,
    player: &Obj,
    map: &Obj,
    index: i64,
    feet: Vector3,
    tick: i64,
) -> bool {
    let destination = if pre.get("_own_pits").booleanize() {
        map.clone()
            .call("pit_at", vslice![feet, tick])
            .try_to::<AnyDictionary>()
            .ok()
    } else {
        pit(map, index, tick)
    };
    let Some(row) = destination else {
        return false;
    };
    let Some(to) = row.get("to").and_then(|v| v.try_to::<Vector3>().ok()) else {
        return false;
    };
    let yaw = super::float(&row.get("yaw").unwrap_or_default());
    crate::map_warp::landing(&mut player.clone(), to, yaw);
    true
}

#[godot_api(secondary)]
impl GSSimVolumes {
    #[func]
    fn build_fc(mut pre: Obj, map: Obj) -> bool {
        build(&mut pre, &map)
    }

    #[func]
    fn tell_batch_fc(mut pre: Obj, native: Obj, map: Obj, gravity: f64) -> bool {
        batch(&mut pre, &native, &map, gravity)
    }

    #[func]
    fn tell_visit_fc(pre: Obj, map: Obj, motor: Obj, state: Obj, ladder: Obj, swim: Obj) {
        let stock = pre.get("_visit_stock").booleanize();
        visit(&pre, &map, &motor, &state, &ladder, &swim, stock);
    }

    #[func]
    fn send_fc(pre: Obj, player: Obj, out: Rows, map: Obj, feet: Vector3, tick: i64) -> bool {
        send(
            &pre,
            &player,
            &map,
            out.get(1).unwrap_or(-1.0) as i64,
            feet,
            tick,
        )
    }

    #[func]
    fn tell_modes_fc(turn: Obj, map: Obj, player: Obj, gravity: f64) {
        modes(&turn, &map, &player, gravity);
    }
}
