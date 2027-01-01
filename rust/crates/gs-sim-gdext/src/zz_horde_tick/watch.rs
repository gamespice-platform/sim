//! The mover watch applies its verdicts immediately. Removing one NPC can
//! release a maker slot and invalidate that NPC's combat and AI indexes.
use crate::any_dict::AnyPush as _;
use super::{GSSimZzHordeTick, Obj, int, npc, num, obj};
use crate::{
    gs_npc::events,
    stock::Stock,
    zz_tick::{as_obj, flag, rows},
};
use godot::builtin::AnyArray;
use godot::classes::{CharacterBody3D, KinematicCollision3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

static WATCH: Stock = Stock::new("zz_watch_cull.gd", &["tidy_far", "_nudge", "_despawn"]);
static HORDE: Stock = Stock::new("zz_horde.gd", &["note_fallen"]);
static BODY: Stock = Stock::new("zz_zombie_body.gd", &[]);

pub(crate) fn nudge(mut body: Gd<CharacterBody3D>, direction: Vector3) -> bool {
    let flat = Vector3::new(direction.x, 0., direction.z);
    if flat.length() < 0.01 {
        return false;
    }
    let from = body.get_global_transform();
    let mut to = from;
    to.origin += flat.normalized() * 0.7;
    let lift = lift(&mut body, to);
    let mut lifted = to;
    lifted.origin.y += lift;
    if body.test_move(lifted, Vector3::ZERO) {
        return false;
    }
    if walled(&body, from.origin, to.origin, false) {
        return false;
    }
    if !body.test_move(lifted, Vector3::DOWN * 0.6) {
        return false;
    }
    body.set_global_transform(lifted);
    true
}

fn lift(body: &mut Gd<CharacterBody3D>, to: Transform3D) -> f32 {
    let collision = KinematicCollision3D::new_gd();
    if body
        .test_move_ex(to, Vector3::UP * 0.08)
        .collision(&collision)
        .done()
    {
        collision.get_travel().length() * 0.5
    } else {
        0.08
    }
}

fn walled(body: &Gd<CharacterBody3D>, from: Vector3, to: Vector3, furniture: bool) -> bool {
    let Some(mut space) = body.get_world_3d().and_then(|w| w.get_direct_space_state()) else {
        return true;
    };
    let mut skip = std::iter::once(body.get_rid()).collect::<Array<Rid>>();
    for height in [0.4, 1.2] {
        let high = Vector3::UP * height;
        let Some(mut query) = PhysicsRayQueryParameters3D::create_ex(from + high, to + high)
            .collision_mask(body.get_collision_mask())
            .exclude(&skip)
            .done()
        else {
            return true;
        };
        let hit = space.intersect_ray(&query);
        if hit.is_empty() {
            continue;
        }
        if !furniture
            || !hit
                .get("collider")
                .and_then(|v| v.try_to::<Gd<godot::classes::Node>>().ok())
                .is_some_and(|node| node.get_name() == "Furniture")
        {
            return true;
        }
        skip.push(hit.at("rid").to::<Rid>());
        query.set_exclude(&skip);
        if !space.intersect_ray(&query).is_empty() {
            return true;
        }
    }
    false
}

pub(crate) fn relocate(mut body: Gd<CharacterBody3D>, goal: Vector3, wedged: bool) -> bool {
    let from = body.get_global_transform();
    let here = from.origin;
    let mut best = Vector3::INF;
    let mut best_d = here.distance_to(goal) - 0.5;
    let mut out = Vector3::INF;
    let mut out_d = f32::INFINITY;
    for raise in [0.08, 0.45] {
        for radius in [1.5, 2.5, 3.5] {
            for i in 0..12 {
                let angle = std::f64::consts::TAU * f64::from(i) / 12.;
                let mut to = from;
                to.origin =
                    here + Vector3::new(angle.cos() as f32, 0., angle.sin() as f32) * radius;
                let base = to.origin;
                to.origin.y += if raise == 0.08 {
                    lift(&mut body, to)
                } else {
                    raise
                };
                if body.test_move(to, Vector3::ZERO)
                    || !body.test_move(to, Vector3::DOWN * 0.6)
                    || walled(&body, here, base, wedged)
                {
                    continue;
                }
                let distance = to.origin.distance_to(goal);
                if distance < best_d {
                    best_d = distance;
                    best = to.origin;
                }
                if distance < out_d {
                    out_d = distance;
                    out = to.origin;
                }
            }
        }
        if out != Vector3::INF {
            break;
        }
    }
    if best == Vector3::INF && wedged {
        best = out;
    }
    if best == Vector3::INF {
        return false;
    }
    body.set_global_position(best);
    true
}

fn victim(watch: &Obj, id: i64) -> Option<(Obj, Obj, Obj)> {
    let horde = obj(watch, "_horde")?;
    let spawner = obj(&horde, "spawner")?;
    let npc = npc::by_id(&spawner, id)?;
    Some((horde, spawner, npc))
}

fn step(watch: &Obj, id: i64, verdict: &Obj) {
    let Some((mut horde, _, npc)) = victim(watch, id) else {
        return;
    };
    let Some(body) = obj(&npc, "node")
        .filter(|body| BODY.extends(body) && !flag(body, "anchored"))
        .and_then(|body| body.try_cast::<CharacterBody3D>().ok())
    else {
        return;
    };
    let at = verdict.get("position").to::<Vector3>();
    let Some(toward) = super::places(&horde)
        .as_slice()
        .iter()
        .copied()
        .min_by(|a, b| a.distance_to(at).total_cmp(&b.distance_to(at)))
    else {
        return;
    };
    let from = body.get_global_position();
    if toward != Vector3::INF && nudge(body, toward - from) {
        let stuck_nudges = (int(&horde, "stuck_nudges") + 1).to_variant();
        horde.set(
            "stuck_nudges",
            &stuck_nudges,
        );
    }
}

fn fallen(horde: &mut Obj, npc: &Obj) {
    if HORDE.own(horde) != 0 {
        horde.call("note_fallen", vslice![*npc]);
        return;
    }
    let body = obj(npc, "node").filter(|body| BODY.extends(body));
    let from = body
        .as_ref()
        .map_or(Vector3::INF, |body| body.get("last_floor_at").to());
    let mut how = "walked".to_owned();
    if let Some(body) = body
        && int(&body, "ticks_since_leap") < 64 * 60
    {
        let id = obj(npc, "def").map_or_else(|| "?".to_owned(), |def| def.get("id").to_string());
        let mode = if flag(&body, "flying") {
            "flying"
        } else {
            "falling"
        };
        how = format!(
            "{id} {mode}, leapt {} ticks before",
            int(&body, "ticks_since_leap")
        );
    }
    let mut places = horde.get("fallen_from").to::<AnyArray>();
    // A packed array is read as a copy, so it is set back.
    let mut reasons = horde.get("fallen_how").to::<PackedStringArray>();
    places.push(&from.to_variant());
    reasons.push(how.as_str());
    let fallen_count = (int(horde, "fallen_count") + 1).to_variant();
    horde.set(
        "fallen_count",
        &fallen_count,
    );
    if places.len() > 16 {
        places.pop_front();
        if !reasons.is_empty() {
            reasons.remove(0);
        }
    }
    horde.set("fallen_how", &reasons.to_variant());
}

fn despawn(watch: &Obj, id: i64, verdict: &Obj) {
    let Some((mut horde, mut spawner, npc)) = victim(watch, id) else {
        return;
    };
    let category = int(verdict, "category");
    let label = match category {
        0 => "fell_out",
        1 => "stuck",
        2 => "off_nav",
        3 => "unreachable",
        4 => "far",
        _ => "unknown",
    };
    let mut removed = watch.get("removed").to::<VarDictionary>();
    let count = removed.get(label).map_or(0, |v| v.to::<i64>());
    removed.set(label, count + 1);
    if category == 0 {
        fallen(&mut horde, &npc);
    }
    if npc.get("owner_id").stringify() == "wave" {
        let refused_wave = (int(&horde, "refused_wave") + 1).to_variant();
        horde.set(
            "refused_wave",
            &refused_wave,
        );
    }
    events::remove(&mut spawner, id, StringName::from("cleanup"));
}

pub(super) fn tidy(wcull: &mut Obj, npcs: &[Obj]) -> i64 {
    if WATCH.own(wcull) & 1 != 0 {
        let mut typed = wcull
            .get("_horde")
            .try_to::<Obj>()
            .ok()
            .and_then(|mut horde| obj(&horde, "spawner"))
            .map(|mut spawner| spawner.call("all_npcs", &[]).to::<AnyArray>())
            .unwrap_or_else(crate::any_dict::no_array);
        typed.clear();
        for npc in npcs {
            typed.push(&npc.to_variant());
        }
        return wcull.call("tidy_far", vslice![typed]).to();
    }
    let (Some(watch), Some(mut cull)) = (obj(wcull, "watch"), obj(wcull, "cull")) else {
        return 0;
    };
    let far = obj(&watch, "rules").map_or(0., |rules| num(&rules, "far_sec"));
    let rows = npcs.iter().map(|npc| {
        let kind =
            obj(npc, "def").map_or_else(|| StringName::default().to_variant(), |def| def.get("id"));
        [
            npc.get("instance_id"),
            kind,
            4i64.to_variant(),
            far.to_variant(),
            npc::position(npc).to_variant(),
        ]
    });
    let verdicts = crate::spawn_watch::verdicts(&watch, rows);
    crate::spawn_watch::cull::run(&mut cull, verdicts)
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func]
    fn tidy_far(mut watch: Obj, npcs: AnyArray) -> i64 {
        let _entered = crate::stock::entered(&watch, "tidy_far");
        let npcs = rows(&npcs.to_variant())
            .iter()
            .filter_map(as_obj)
            .collect::<Vec<_>>();
        tidy(&mut watch, &npcs)
    }
    #[func]
    fn watch_nudge(&self, id: Variant, verdict: Obj, mut watch: Obj) {
        if WATCH.own(&watch) & 2 != 0 {
            watch.call("_nudge", vslice![id, verdict]);
        } else {
            step(&watch, id.to::<i64>(), &verdict);
        }
    }
    #[func]
    fn watch_despawn(&self, id: Variant, verdict: Obj, mut watch: Obj) {
        if WATCH.own(&watch) & 4 != 0 {
            watch.call("_despawn", vslice![id, verdict]);
        } else {
            despawn(&watch, id.to::<i64>(), &verdict);
        }
    }
    #[func]
    fn nudge(body: Option<Gd<CharacterBody3D>>, direction: Vector3) -> bool {
        body.is_some_and(|body| nudge(body, direction))
    }
}
