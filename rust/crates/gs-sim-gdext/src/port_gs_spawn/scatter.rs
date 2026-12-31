//! The `scatter` strategy: a weighted draw over every site, damped near recent picks and enemies, redrawn while seen.
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;
use gs_sim_spawn::{Rest, Scatter};

use super::scene::{Scene, callable, point};
use crate::game_frame::num;
use crate::net_glue::whole;

type Obj = Gd<Object>;

/// Reports in the context: `scatter_info`, and `scatter_all_seen` when no clear site was found.
pub(super) fn pick(
    rules: &Obj,
    recent: &[[f32; 3]],
    pool: &[Obj],
    scene: &Scene,
    rng: &mut Gd<RandomNumberGenerator>,
) -> Option<Obj> {
    let mut context = scene.context.clone();
    let mut info = VarDictionary::new();
    info.set("all_seen", false);
    info.set("relaxed_gap", -1.0);
    info.set("draws", 0);
    context.set("scatter_info", &info.to_variant());

    let min_gap = num(rules, "scatter_min_gap");
    let mut places: Vec<Vector3> = pool.iter().map(|s| s.get("position").to()).collect();
    let mut at: Vec<[f32; 3]> = places.iter().map(|p| point(*p)).collect();
    let mut own: Vec<f64> = pool.iter().map(|s| num(s, "weight")).collect();
    let mut sites: Vec<&Obj> = pool.iter().collect();
    // Sites beside a living friend are out of the draw while another stands clear.
    let kept = gs_sim_spawn::clear_of(&at, &own, &scene.friends, min_gap);
    if !kept.is_empty() {
        sites = kept.iter().map(|&i| sites[i]).collect();
        places = kept.iter().map(|&i| places[i]).collect();
        at = kept.iter().map(|&i| at[i]).collect();
        own = kept.iter().map(|&i| own[i]).collect();
    }
    let used: Vec<i64> = sites.iter().map(|s| whole(s, "last_used_tick")).collect();
    let mut weights = gs_sim_spawn::scatter_field(
        &Scatter {
            min_gap,
            radius: num(rules, "scatter_radius"),
            enemy_radius: num(rules, "scatter_enemy_radius"),
        },
        &Rest {
            sec: num(rules, "scatter_rest_sec"),
            floor: num(rules, "scatter_rest_floor"),
            tick: scene.tick,
            tick_rate: scene.tick_rate,
        },
        &at,
        &own,
        &used,
        recent,
        &scene.enemies,
    );
    // A weight per site, then their sum, then the gap they were loosened to.
    let total = weights[sites.len()];
    info.set("relaxed_gap", weights[sites.len() + 1]);
    weights.truncate(sites.len());
    if total <= 0.0 {
        return None;
    }

    let mut blind = num(rules, "scatter_seen_factor");
    if num(rules, "protection_sec") > 0.0 {
        blind += (1.0 - blind) * num(rules, "scatter_protection_relief");
    }
    // Rolled once per pick, not per draw, which would let a fully seen map through after a few dozen draws.
    let checks = scene.sighted() && !scene.enemies.is_empty() && f64::from(rng.randf()) >= blind;
    if !checks {
        let index = if total > 1e-12 {
            gs_sim_spawn::draw_site(&weights, f64::from(rng.randf()) * total)
        } else {
            -1
        };
        let site = usize::try_from(index).ok().map(|i| sites[i].clone());
        if site.is_none() {
            context.set("scatter_all_seen", false);
        }
        return site;
    }

    let budget = whole(rules, "scatter_draws");
    // The game's own draw, every sight question in one call. An empty answer leaves it to the loop below.
    if let Some(ahead) = context.get("scatter_draw").as_ref().and_then(callable) {
        let found = ahead.call(&[
            PackedFloat64Array::from(weights.as_slice()).to_variant(),
            total.to_variant(),
            PackedVector3Array::from(places.as_slice()).to_variant(),
            packed(&scene.enemies).to_variant(),
            budget.to_variant(),
            rng.to_variant(),
        ]);
        let found = found.try_to::<PackedFloat64Array>().unwrap_or_default();
        if let &[index, draws, seen, ..] = found.as_slice() {
            let all_seen = seen != 0.0;
            info.set("draws", draws as i64);
            info.set("all_seen", all_seen);
            if index < 0.0 || all_seen {
                context.set("scatter_all_seen", all_seen);
            }
            return (index >= 0.0)
                .then(|| sites.get(index as usize).map(|s| (*s).clone()))
                .flatten();
        }
    }
    let drawn = gs_sim_spawn::draw_clear(
        &mut weights,
        total,
        budget,
        || f64::from(rng.randf()),
        |i| scene.seen(places[i]),
        |i| gs_sim_spawn::nearest(at[i], &scene.enemies),
    );
    info.set("draws", drawn.draws);
    info.set("all_seen", drawn.all_seen);
    if drawn.site.is_none() || drawn.all_seen {
        context.set("scatter_all_seen", drawn.all_seen);
    }
    drawn.site.map(|i| sites[i].clone())
}

fn packed(points: &[[f32; 3]]) -> PackedVector3Array {
    points
        .iter()
        .map(|p| Vector3::new(p[0], p[1], p[2]))
        .collect()
}
