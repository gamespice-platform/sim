//! Landing impulse goes to the platform before the prop and neighbouring players.
//! A bridge sends its leverage to the standing supports under its lips.
use super::game::{GAME, Obj, flag, int};
use crate::copter::GSSimCopter;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{CollisionShape3D, Node};
use godot::prelude::*;

static FIELD: Stock = Stock::new(
    "sc_platforms.gd",
    &[
        "index_at",
        "is_on",
        "report_impact",
        "_collapse",
        "_finish_fall",
        "_park",
        "_park_deck",
        "_park_pillar",
    ],
);

static PROGRESS: Stock = Stock::new("sc_progress.gd", &["on_platform_struck"]);
/// `ScPlatforms.Impact.WOBBLE`.
const WOBBLE: i64 = 1;

fn support(deck: &mut Obj, arm: Vector2, impulse: f64, config: &Obj) {
    let inertia = num(config, "platform_inertia");
    let torque = arm * (impulse * num(config, "platform_impact_gain") / inertia.max(1.0)) as f32;
    let lean = deck.get("lean_velocity").to::<Vector2>() + torque;
    deck.set("lean_velocity", &lean.to_variant());
    let sink = num(deck, "sink_velocity") - impulse / (inertia * 4.0).max(1.0);
    deck.set("sink_velocity", &sink.to_variant());
}

fn report(field: &mut Obj, index: i64, kilos: f64, speed: f64, at: Vector3) -> i64 {
    let decks = field.get("decks").to::<AnyArray>();
    let Some(mut deck) = decks
        .get(usize::try_from(index).unwrap_or(i32::MAX as usize))
        .and_then(|d| d.try_to::<Obj>().ok())
    else {
        return 0;
    };
    let Some(config) = obj(field, "config") else {
        return 0;
    };
    let impulse = kilos.abs() * speed.abs();
    if int(&deck, "state") != 0 || impulse <= 0.0 {
        return 0;
    }
    let centre = deck.get("centre").to::<Vector3>();
    let mut offset = Vector2::new(at.x - centre.x, at.z - centre.z);
    let minimum = num(&deck, "half") as f32 * 0.25;
    if offset.length() < minimum {
        offset = if offset.length() > 0.01 {
            offset.normalized()
        } else {
            Vector2::RIGHT
        } * minimum;
    }
    let ends = deck.get("supports").to::<Vector2i>();
    if flag(&deck, "is_bridge") && ends.x >= 0 && ends.y >= 0 {
        let lips = deck.get("lips").to::<Vector2>();
        let length = lips.y - lips.x;
        let share = if length.abs() > 0.001 {
            f64::from((at.z - lips.x) / length).clamp(0., 1.)
        } else {
            0.5
        };
        for (end, z, weight) in [(ends.x, lips.x, 1.0 - share), (ends.y, lips.y, share)] {
            let Some(mut footing) = decks.get(end as usize).and_then(|d| d.try_to::<Obj>().ok())
            else {
                continue;
            };
            if int(&footing, "state") != 0 {
                continue;
            }
            let centre = footing.get("centre").to::<Vector3>();
            support(
                &mut footing,
                Vector2::new(at.x - centre.x, z - centre.z),
                impulse * weight,
                &config,
            );
        }
    } else {
        support(&mut deck, offset, impulse, &config)
    }
    let outcome = if impulse >= num(&config, "platform_shatter_impulse") {
        3i64
    } else {
        let health = num(&deck, "health") - impulse / num(&config, "platform_toughness").max(1.0);
        deck.set("health", &health.to_variant());
        if health <= 0.0 { 2 } else { 1 }
    };
    field.emit_signal("struck", vslice![index, at, impulse, outcome]);
    if outcome >= 2 {
        let why = StringName::from(if outcome == 3 { "shattered" } else { "broken" });
        collapse(field, index, deck, why);
    }
    outcome
}

/// The first deck still there whose footprint holds the point, and -1 for none.
fn under(field: &mut Obj, x: f32, z: f32) -> i64 {
    let decks = field.get("decks").to::<AnyArray>();
    for (i, d) in decks.iter_shared().enumerate() {
        let Ok(deck) = d.try_to::<Obj>() else {
            continue;
        };
        if int(&deck, "state") == 2 {
            continue;
        }
        let centre = deck.get("centre").to::<Vector3>();
        let mut size = deck.get("footprint").to::<Vector2>();
        if size.x < 0.0 {
            size = field.call("_footprint", vslice![deck]).to();
        }
        if (x - centre.x).abs() <= size.x && (z - centre.z).abs() <= size.y {
            return i as i64;
        }
    }
    -1
}

fn floor(field: &mut Obj, at: Vector3) -> Option<i64> {
    let index = if FIELD.own(field) & 1 != 0 {
        field.call("index_at", vslice![at.x, at.z]).to::<i64>()
    } else {
        under(field, at.x, at.z)
    };
    (index >= 0).then_some(index)
}

/// Whether a point is just above (or a little into) a deck's leaning surface.
fn on(field: &Obj, index: i64, at: Vector3, reach: f64) -> bool {
    let Some(deck) = usize::try_from(index)
        .ok()
        .and_then(|i| field.get("decks").to::<AnyArray>().get(i))
        .and_then(|d| d.try_to::<Obj>().ok())
        .filter(|deck| int(deck, "state") != 2)
    else {
        return false;
    };
    let centre = deck.get("centre").to::<Vector3>();
    let lean = deck.get("lean").to::<Vector2>();
    let surface = centre.y + num(&deck, "sink") as f32
        - lean.x.sin() * (at.x - centre.x)
        - lean.y.sin() * (at.z - centre.z);
    at.y >= surface - 0.6 && at.y <= surface + reach as f32
}

fn platform(field: &mut Obj, at: Vector3) -> Option<i64> {
    let index = floor(field, at)?;
    let standing = if FIELD.own(field) & 2 != 0 {
        field.call("is_on", vslice![index, at, 2.2]).booleanize()
    } else {
        on(field, index, at, 2.2)
    };
    standing.then_some(index)
}

pub(super) fn land(game: &mut Obj, prop: &Obj, at: Vector3, speed: f64) {
    let Some(def) = obj(prop, "def") else { return };
    let mass = num(&def, "mass");
    if let Some(mut field) = obj(game, "platforms")
        && let Some(index) = platform(&mut field, at)
    {
        let outcome = if FIELD.own(&field) & 4 != 0 {
            field
                .call("report_impact", vslice![index, mass, speed, at])
                .to::<i64>()
        } else {
            report(&mut field, index, mass, speed, at)
        };
        if outcome == 0 {
            return;
        }
    }
    if let Some(mut damage) = obj(game, "prop_damage") {
        crate::gs_props::impact(
            &mut damage,
            int(prop, "instance_id"),
            Some(speed),
            &StringName::from("world"),
        );
    }
    if GAME.own(game) & (1 << 17) != 0 {
        game.call("_crush_nearby", vslice![at, mass * speed]);
    } else {
        super::world::crush(game, at, mass * speed)
    }
}

fn park(field: &mut Obj, body: &mut Gd<Node>, pool: &str) {
    if !body.is_instance_valid() || body.is_queued_for_deletion() {
        return;
    }
    for mut child in body.get_children().iter_shared() {
        if !matches!(
            child.get_name().to_string().as_str(),
            "Collision" | "Mesh" | "Rim0" | "Rim1" | "Rim2" | "Rim3" | "Rail"
        ) {
            body.remove_child(&child);
            child.queue_free();
        }
    }
    if let Some(mut parent) = body.get_parent() {
        parent.remove_child(&*body)
    }
    field.get(pool).call("append", vslice![*body]);
}

pub(crate) fn transition(field: &mut Obj, deck: &mut Obj, state: i64) {
    deck.set("state", &state.to_variant());
    if let Ok(mut body) = deck.get("body").try_to::<Gd<Node>>()
        && body.is_instance_valid()
    {
        if let Some(mut collider) = body
            .get_node_or_null(&NodePath::from("Collision"))
            .and_then(|n| n.try_cast::<CollisionShape3D>().ok())
        {
            collider.set_disabled(state != 0);
        }
        if state != 0 {
            field
                .get("_by_body")
                .to::<VarDictionary>()
                .remove(body.instance_id().to_i64());
        }
        if state == 2 {
            let pool = if flag(deck, "is_tower") {
                "_spare_towers"
            } else {
                "_spare_decks"
            };
            park(field, &mut body, pool);
            deck.set("body", &Variant::nil());
        }
    }
}

pub(super) fn collapse(field: &mut Obj, index: i64, deck: Obj, why: StringName) {
    if FIELD.own(field) & 8 != 0 {
        field.call("_collapse", vslice![index, deck, why]);
        return;
    }
    collapse_native(field, index, deck, why)
}

fn collapse_native(field: &mut Obj, index: i64, mut deck: Obj, why: StringName) {
    deck.set("falling_for", &0.0f64.to_variant());
    let sink_velocity = num(&deck, "sink_velocity").min(-0.4).to_variant();
    deck.set("sink_velocity", &sink_velocity);
    deck.set("health", &0.0f64.to_variant());
    transition(field, &mut deck, 1);
    field.emit_signal("collapsed", vslice![index, why]);
}

pub(super) fn finish(field: &mut Obj, index: i64, deck: Obj) {
    if FIELD.own(field) & 240 != 0 {
        field.call("_finish_fall", vslice![index, deck]);
        return;
    }
    finish_native(field, index, deck)
}

fn finish_native(field: &mut Obj, index: i64, mut deck: Obj) {
    transition(field, &mut deck, 2);
    if obj(field, "config").is_some_and(|config| flag(&config, "pillar_falls_with_platform"))
        && let Ok(mut pillar) = deck.get("pillar").try_to::<Gd<Node>>()
    {
        park(field, &mut pillar, "_spare_pillars");
        deck.set("pillar", &Variant::nil());
    }
    field.emit_signal("removed", vslice![index]);
}

fn blast(game: &mut Obj, at: Vector3, radius: f64, amount: f64, force: f64, by: StringName) {
    game.emit_signal("blast", vslice![at, radius]);
    let players = super::game::players(game);
    let attacker = players
        .get(&by)
        .and_then(|v| v.try_to::<Obj>().ok())
        .map_or(0, |p| int(&p, "entity_id"));
    if let Some(mut field) = obj(game, "platforms")
        && let Some(index) = floor(&mut field, at)
    {
        let point = at + Vector3::UP * 0.5;
        if FIELD.own(&field) & 4 != 0 {
            field.call("report_impact", vslice![index, amount, radius * 0.5, point]);
        } else {
            report(&mut field, index, amount, radius * 0.5, point);
        }
    }
    let Some(mut combat) = obj(game, "combat") else {
        return;
    };
    for player in players
        .values_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
    {
        if !super::world::alive(&player) || flag(&player, "riding") {
            continue;
        }
        let Some(mut state) =
            obj(&player, "controller").and_then(|controller| obj(&controller, "state"))
        else {
            continue;
        };
        let point = state.get("position").to::<Vector3>();
        let offset = point - at;
        let distance = f64::from(offset.length());
        if distance > radius {
            continue;
        }
        let falloff = 1.0 - distance / radius;
        let direction = if distance > 0.01 {
            offset.normalized()
        } else {
            Vector3::UP
        };
        let Some(mut damage) = crate::gs_combat::direct::make(
            attacker,
            int(&player, "entity_id"),
            amount * falloff,
            Variant::nil(),
        ) else {
            continue;
        };
        damage.set("point", &point.to_variant());
        damage.set("direction", &direction.to_variant());
        damage.set("tick", &game.get("_tick"));
        damage.set(
            "context",
            &vdict! {"why" => &StringName::from("blast")}.to_variant(),
        );
        crate::gs_combat::direct::apply(&mut combat, damage);
        let velocity = state.get("velocity").to::<Vector3>()
            + direction * (force * falloff * 0.0035) as f32
            + Vector3::UP * (falloff * 4.5) as f32;
        state.set("velocity", &velocity.to_variant());
    }
}

/// Something landed on a platform and only leaned it: everybody on it that it missed has dodged it.
fn dodged(progress: &mut Obj, index: i64, at: Vector3) {
    let radius = num(progress, "hurt_radius");
    let mut missed: Vec<Variant> = Vec::new();
    for (id, player) in progress.get("players").to::<AnyDictionary>().iter_shared() {
        let Ok(player) = player.try_to::<Obj>() else {
            continue;
        };
        if !super::world::alive(&player)
            || flag(&player, "riding")
            || int(&player, "standing_on") != index
        {
            continue;
        }
        let Some(state) = obj(&player, "controller").and_then(|c| obj(&c, "state")) else {
            continue;
        };
        let offset = state.get("position").to::<Vector3>() + Vector3::UP * 0.9 - at;
        if f64::from(offset.length()) > radius {
            missed.push(id);
        }
    }
    for id in missed {
        progress.call(
            "record",
            &[id, StringName::from("sc.props_dodged").to_variant()],
        );
    }
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn collapse_deck(mut field: Obj, index: i64, deck: Obj, why: StringName) {
        collapse_native(&mut field, index, deck, why)
    }
    #[func]
    fn adopt_deck(mut field: Obj, index: i64, lean: Vector2, sink: f64, state: i64) {
        crate::body_mirror::platform::adopt(&mut field, index, lean, sink, state)
    }
    #[func]
    fn deck_under(mut field: Obj, x: f64, z: f64) -> i64 {
        under(&mut field, x as f32, z as f32)
    }
    #[func]
    fn on_deck(field: Obj, index: i64, at: Vector3, reach: f64) -> bool {
        on(&field, index, at, reach)
    }
    #[func]
    fn finish_deck(mut field: Obj, index: i64, deck: Obj) {
        finish_native(&mut field, index, deck)
    }
    #[func(gd_self)]
    fn connect_impacts(this: Gd<Self>, game: Obj) {
        let bound = varray![&game];
        if let Some(mut damage) = obj(&game, "prop_damage") {
            damage.connect("exploded", &this.callable("prop_blast").bindv(&bound));
            damage.connect("broken", &this.callable("prop_broken").bindv(&bound));
        }
        if let Some(mut props) = obj(&game, "props") {
            props.connect(
                "removed",
                &this.callable("impact_prop_removed").bindv(&bound),
            );
        }
        if let Some(mut field) = obj(&game, "platforms") {
            field.connect(
                "collapsed",
                &this.callable("platform_collapsed").bindv(&bound),
            );
            field.connect("struck", &this.callable("platform_struck").bindv(&bound));
        }
    }
    #[func]
    fn impact_prop_removed(&self, prop: Obj, _reason: StringName, game: Obj) {
        let id = int(&prop, "instance_id");
        game.get("_prop_velocity")
            .to::<godot::builtin::AnyDictionary>()
            .remove(id);
        if let Some(mut cannon) = obj(&game, "cannon") {
            static CANNON: Stock = Stock::new("sc_cannon.gd", &["forget"]);
            if CANNON.own(&cannon) != 0 {
                cannon.call("forget", vslice![id]);
            } else {
                cannon
                    .get("_ages")
                    .to::<godot::builtin::AnyDictionary>()
                    .remove(id);
            }
        }
    }
    #[func]
    fn prop_broken(&self, prop: Obj, at: Vector3, _by: StringName, mut game: Obj) {
        let Some(def) = obj(&prop, "def") else { return };
        let material = match def.get("id").to_string().as_str() {
            "crate" => 0i64,
            "cone" => 1,
            _ => return,
        };
        game.emit_signal("shattered", vslice![at, material]);
    }
    #[func]
    fn prop_blast(
        &self,
        at: Vector3,
        radius: f64,
        amount: f64,
        force: f64,
        by: StringName,
        mut game: Obj,
    ) {
        blast(&mut game, at, radius, amount, force, by)
    }
    #[func]
    fn platform_collapsed(&self, index: i64, why: StringName, mut game: Obj) {
        if let Some(mut progress) = obj(&game, "progress") {
            progress.call("on_platform_collapsed", vslice![index, why]);
        }
        game.emit_signal("platform_collapsed", vslice![index, why]);
    }
    #[func]
    fn platform_struck(&self, index: i64, at: Vector3, impulse: f64, outcome: i64, mut game: Obj) {
        if let Some(mut progress) = obj(&game, "progress") {
            if !PROGRESS.extends(&progress) || PROGRESS.own(&progress) & 1 != 0 {
                if progress.has_method("on_platform_struck") {
                    progress.call("on_platform_struck", vslice![index, at, outcome]);
                }
            } else if outcome == WOBBLE {
                dodged(&mut progress, index, at);
            }
        }
        game.emit_signal("platform_struck", vslice![index, at, impulse, outcome]);
    }
    /// `ScGame._kill_by_fall`.
    #[func]
    fn kill_by_fall(game: Obj, player: Obj, at: Vector3) {
        super::world::fell(&game, &player, at)
    }
    /// The damage resolver's `adjust`, bound to the game.
    #[func]
    fn harm_gate(mut damage: Obj, mut game: Obj) {
        super::world::harm_gate(&mut damage, &mut game)
    }
    /// The damage resolver's `team_of`, bound to the game.
    #[func]
    fn side_of(entity: i64, mut game: Obj) -> i64 {
        super::world::side_of(entity, &mut game)
    }
    #[func]
    fn report_impact(mut field: Obj, index: i64, kilos: f64, speed: f64, at: Vector3) -> i64 {
        report(&mut field, index, kilos, speed, at)
    }
    #[func]
    fn land(mut game: Obj, prop: Obj, at: Vector3, speed: f64) {
        land(&mut game, &prop, at, speed)
    }
}
