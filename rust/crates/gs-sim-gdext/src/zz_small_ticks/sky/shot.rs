//! The flight and damage of a strike, driven by the same random number
//! stream as the shower clock. Only a game's own overrides go back to script.
use super::*;
use crate::any_dict::AnyPush as _;
#[cfg(all(feature = "figure", feature = "present"))]
use crate::zz::hazards::{explode, hazard_damage, survivors_within};

#[cfg(not(all(feature = "figure", feature = "present")))]
fn explode(
    game: &mut Obj,
    at: Vector3,
    radius: f64,
    amount: f64,
    owner: i64,
    kind: StringName,
    scale: f64,
    walled: bool,
) {
    game.call(
        "explode",
        vslice![at, radius, amount, owner, kind, scale, walled],
    );
}
#[cfg(not(all(feature = "figure", feature = "present")))]
fn hazard_damage(game: &mut Obj, player: &Obj, amount: f64, owner: i64, kind: &Variant) {
    game.call("hazard_damage", vslice![player, amount, owner, kind]);
}
#[cfg(not(all(feature = "figure", feature = "present")))]
fn survivors_within(game: &mut Obj, at: Vector3, radius: f64, reach: f64) -> AnyArray {
    game.call("survivors_within", vslice![at, radius, reach])
        .to()
}
use crate::zz_survivor;

static STRIKE: Stock = Stock::new("zz_airstrike.gd", &["_fly", "_release", "_impact"]);
static METEOR: Stock = Stock::new("zz_meteors.gd", &["_drop", "_impact"]);
static SKY: Stock = Stock::new(
    "zz_sky_field.gd",
    &[
        "around", "ground", "extent", "altitude", "run_end", "send", "draw",
    ],
);

struct Shot<'a> {
    field: Obj,
    game: Obj,
    rng: &'a mut Gd<RandomNumberGenerator>,
    params: VarDictionary,
    custom: u32,
}

fn point(row: &VarDictionary, key: &str) -> Vector3 {
    row.get(key)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn number(row: &VarDictionary, key: &str) -> f64 {
    row.get(key).map_or(0., |v| float(&v))
}

impl<'a> Shot<'a> {
    fn new(
        owner: &Obj,
        rng: &'a mut Gd<RandomNumberGenerator>,
        run: &VarDictionary,
    ) -> Option<Self> {
        let field = obj(owner, "field")?;
        let game = obj(&field, "game")?;
        let params = run.get("params")?.try_to().ok()?;
        let custom = if SKY.extends(&field) {
            SKY.own(&field)
        } else {
            u32::MAX
        };
        Some(Self {
            field,
            game,
            rng,
            params,
            custom,
        })
    }

    fn draw(&mut self, key: &str, low: f32, high: f32) -> f64 {
        let range = span(&self.params, key, low, high);
        if self.custom & 64 != 0 {
            return float(&self.field.call("draw", vslice![range]));
        }
        draw(self.rng, range)
    }

    fn around(&mut self, centre: Vector3, radius: f64) -> Vector3 {
        if self.custom & 1 != 0 {
            return self.field.call("around", vslice![centre, radius]).to();
        }
        let angle = f64::from(self.rng.randf()) * std::f64::consts::TAU;
        let reach = f64::from(self.rng.randf()).sqrt() * radius;
        centre
            + Vector3::new(
                (angle.cos() * reach) as f32,
                0.,
                (angle.sin() * reach) as f32,
            )
    }

    fn ground(&mut self, at: Vector3) -> Vector3 {
        if self.custom & 2 != 0 {
            return self.field.call("ground", vslice![at]).to();
        }
        let high = Vector3::new(at.x, self.altitude().max(at.y + 4.), at.z);
        let low = at - Vector3::UP * 30.;
        let mut ray = Ray::new(self.game.clone());
        let mut hit = ray.hit(high, low);
        if hit == Vector3::INF || hit.y > at.y + 6. {
            hit = ray.hit(at + Vector3::UP * 2.5, low);
        }
        if hit == Vector3::INF { at } else { hit }
    }

    fn altitude(&mut self) -> f32 {
        if self.custom & 8 != 0 {
            return self.field.call("altitude", &[]).to();
        }
        detect(&mut self.field, &self.game);
        num(&self.field, "_altitude") as f32
    }

    fn end(&mut self, mid: Vector3, end: Vector3) -> Vector3 {
        if self.custom & 16 != 0 {
            return self.field.call("run_end", vslice![mid, end]).to();
        }
        let hidden = self.field.get("_hidden").to::<Array<Aabb>>();
        let hit = Ray::new(self.game.clone()).sight(&mut self.field, &hidden, mid, end);
        if hit == Vector3::INF {
            end
        } else {
            mid.move_toward(end, (mid.distance_to(hit) - 1.5).max(30.))
        }
    }

    fn send(&mut self, kind: i64, from: Vector3, to: Vector3, seconds: f64, size: f64) {
        if self.custom & 32 != 0 {
            self.field
                .call("send", vslice![kind, from, to, seconds, size]);
        } else {
            self.field
                .emit_signal("shot", vslice![kind, from, to, seconds, size]);
        }
    }
}

pub(in crate::zz_small_ticks) fn fly(
    owner: &mut Obj,
    rng: &mut Gd<RandomNumberGenerator>,
    run: &VarDictionary,
    plane: Variant,
    now: f64,
) {
    if !STRIKE.extends(owner) || STRIKE.own(owner) & 1 != 0 {
        owner.call("_fly", vslice![*run, plane, now]);
        return;
    }
    let (Some(mut shot), Ok(mut plane)) =
        (Shot::new(owner, rng, run), plane.try_to::<VarDictionary>())
    else {
        return;
    };
    let radius = number(run, "radius");
    let over = shot.around(point(run, "center"), radius);
    let heading = f64::from(shot.rng.randf()) * std::f64::consts::TAU;
    let dir = Vector3::new(heading.cos() as f32, 0., heading.sin() as f32);
    let extent = if shot.custom & 4 != 0 {
        shot.field.call("extent", &[]).to::<Aabb>()
    } else {
        detect(&mut shot.field, &shot.game);
        shot.field.get("_extent").to()
    };
    let half = (extent.size.x.max(extent.size.z) * 0.5)
        .max(radius as f32 + 25.)
        .min(140.);
    let height = shot.altitude() + shot.rng.randf_range(0., 2.);
    let mid = Vector3::new(over.x, height, over.z);
    let from = shot.end(mid, mid - dir * half);
    let to = shot.end(mid, mid + dir * half);
    let seconds = f64::from(from.distance_to(to)) / shot.draw("speed", 40., 70.).max(5.);
    plane.set("from", from);
    plane.set("to", to);
    plane.set("start", now);
    plane.set("seconds", seconds + shot.draw("pass_gap", 0.5, 2.));
    plane.set("flight", seconds);
    shot.send(0, from, to, seconds, 1.);
}

pub(in crate::zz_small_ticks) fn release(
    owner: &mut Obj,
    rng: &mut Gd<RandomNumberGenerator>,
    run: &VarDictionary,
    now: f64,
) {
    if !STRIKE.extends(owner) || STRIKE.own(owner) & 2 != 0 {
        owner.call("_release", vslice![*run, now]);
        return;
    }
    let Some(mut shot) = Shot::new(owner, rng, run) else {
        return;
    };
    let Some(planes) = run.get("planes").and_then(|v| v.try_to::<AnyArray>().ok()) else {
        return;
    };
    let flying: Vec<VarDictionary> = planes
        .iter_shared()
        .filter_map(|v| v.try_to::<VarDictionary>().ok())
        .filter(|p| p.contains_key("flight") && now - number(p, "start") < number(p, "flight"))
        .collect();
    let limit = shot.draw("max_live", 0., 0.).round() as i64;
    let Some(mut falling) = run.get("falling").and_then(|v| v.try_to::<AnyArray>().ok()) else {
        return;
    };
    if flying.is_empty() || (limit > 0 && falling.len() >= limit as usize) {
        return;
    }
    let plane = &flying[shot.rng.randi_range(0, flying.len() as i32 - 1) as usize];
    let from = point(plane, "from").lerp(
        point(plane, "to"),
        ((now - number(plane, "start")) / number(plane, "flight")) as f32,
    );
    let scatter = shot.draw("spread", 4., 18.).min(number(run, "radius"));
    let target = shot.around(point(run, "center"), scatter);
    let at = shot.ground(target);
    let missile = f64::from(shot.rng.randf()) < shot.draw("missiles", 0.6, 0.6);
    let seconds = if missile {
        f64::from(from.distance_to(at)) / shot.draw("missile_speed", 90., 130.).max(10.)
    } else {
        (2.0 * f64::from((from.y - at.y).max(1.)) / shot.draw("bomb_gravity", 18., 18.).max(1.))
            .sqrt()
    }
    .max(0.25);
    falling.push(&vdict! {"at"=>at,"at_time"=>now+seconds,"missile"=>missile}.to_variant());
    let (kind, size) = if missile { (1, 0.6) } else { (2, 1.) };
    shot.send(kind, from, at, seconds, size);
}

pub(in crate::zz_small_ticks) fn drop_rock(
    owner: &mut Obj,
    rng: &mut Gd<RandomNumberGenerator>,
    run: &VarDictionary,
    now: f64,
) {
    if !METEOR.extends(owner) || METEOR.own(owner) & 1 != 0 {
        owner.call("_drop", vslice![*run, now]);
        return;
    }
    let Some(mut shot) = Shot::new(owner, rng, run) else {
        return;
    };
    let limit = shot.draw("max_live", 0., 0.).round() as i64;
    let Some(mut falling) = run.get("falling").and_then(|v| v.try_to::<AnyArray>().ok()) else {
        return;
    };
    if limit > 0 && falling.len() >= limit as usize {
        return;
    }
    let target = shot.around(point(run, "center"), number(run, "radius"));
    let at = shot.ground(target);
    let size = shot.draw("size", 0.3, 1.8);
    let drift = shot.draw("drift", 4., 14.);
    let mut from = shot.around(at, drift);
    from.y = shot.altitude().max(at.y + 8.);
    let seconds =
        (f64::from(from.distance_to(at)) / shot.draw("fall_speed", 18., 30.).max(2.)).max(0.3);
    falling.push(&vdict! {"at"=>at,"at_time"=>now+seconds,"size"=>size}.to_variant());
    shot.send(3, from, at, seconds, size);
}

pub(in crate::zz_small_ticks) fn impact(
    owner: &mut Obj,
    rng: &mut Gd<RandomNumberGenerator>,
    run: &VarDictionary,
    piece: Variant,
    planes: bool,
) {
    let (stock, mask) = if planes { (&STRIKE, 4) } else { (&METEOR, 2) };
    if !stock.extends(owner) || stock.own(owner) & mask != 0 {
        owner.call("_impact", vslice![*run, piece]);
        return;
    }
    let (Some(mut shot), Ok(piece)) = (Shot::new(owner, rng, run), piece.try_to::<VarDictionary>())
    else {
        return;
    };
    let at = point(&piece, "at");
    let by = number(run, "owner") as i64;
    if planes {
        let scale = if piece.get("missile").is_some_and(|v| v.booleanize()) {
            0.6
        } else {
            1.0
        };
        let radius = shot.draw("blast_radius", 2., 5.) * scale;
        let damage = shot.draw("damage", 30., 90.) * scale;
        let survivors = shot.draw("survivor_scale", 1., 1.);
        explode(
            &mut shot.game,
            at + Vector3::UP * 0.3,
            radius,
            damage,
            by,
            "danger_close".into(),
            survivors,
            false,
        );
        return;
    }
    let size = number(&piece, "size");
    let weight =
        (size / f64::from(span(&shot.params, "size", 0.3, 1.8).y.max(0.01))).clamp(0.25, 1.);
    let reach = 0.5 + size * shot.draw("reach", 2.2, 2.2);
    let damage = shot.draw("damage", 20., 90.) * weight;
    let down_size = shot.draw("down_size", 1.2, 1.2);
    let zombie_damage = damage * shot.draw("zombie_scale", 3., 3.);
    let kind = StringName::from("meteor");
    explode(
        &mut shot.game,
        at + Vector3::UP * 0.3,
        reach,
        zombie_damage,
        by,
        kind.clone(),
        0.,
        false,
    );
    let near = survivors_within(&mut shot.game, at, reach, 2.5);
    for player in near.iter_shared().filter_map(|v| as_obj(&v)) {
        let distance = f64::from(zz_survivor::feet(&player).distance_to(at));
        let closeness = 0.35 + 0.65 * (1. - (distance / reach).clamp(0., 1.));
        let down = zz_survivor::is_down(&player);
        let large = size >= down_size && distance <= reach * 0.6;
        let amount = if down {
            damage * closeness * shot.draw("down_scale", 0.5, 0.5)
        } else if large {
            obj(&player, "health").map_or(0., |health| num(&health, "health")) + 1.
        } else {
            damage * closeness
        };
        hazard_damage(&mut shot.game, &player, amount, by, &kind.to_variant());
        if !down && !large {
            #[cfg(all(feature = "figure", feature = "present"))]
            crate::zz::hazards::hits::knock(&mut shot.game, &player.get("player_id"), at, 0., by);
            #[cfg(not(all(feature = "figure", feature = "present")))]
            shot.game.call(
                "knock_survivor",
                vslice![player.get("player_id"), at, 0., by],
            );
        }
    }
    if size >= shot.draw("fire_size", 1.1, 1.1)
        && let Some(mut hazards) = obj(&shot.game, "hazards")
    {
        let radius = size * shot.draw("fire_radius", 1.6, 1.6);
        let seconds = shot.draw("fire_seconds", 5., 12.);
        let dps = shot.draw("burn_dps", 4., 9.);
        #[cfg(all(feature = "figure", feature = "present"))]
        crate::zz::hazards::landing::add(
            &mut hazards,
            "fire".into(),
            at,
            radius,
            seconds,
            dps,
            by,
            0.,
        );
        #[cfg(not(all(feature = "figure", feature = "present")))]
        hazards.call(
            "add",
            vslice![StringName::from("fire"), at, radius, seconds, dps, by],
        );
    }
}
