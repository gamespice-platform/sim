#![allow(clippy::collapsible_if, clippy::too_many_arguments)]
//! game-zombie-zone's box effects while they run. A stock box's tick, reach and touch run here; `on_tick`, `affect` and
//! `height` are hooks, called only on a handler that declares one again. `boxes` is the box framework, `fx` the running
//! effect.

#[cfg(all(
    feature = "survivors",
    feature = "zombie",
    feature = "present",
    feature = "figure",
    feature = "volumes"
))]
pub(crate) mod activate;
#[cfg(feature = "zombie")]
pub(crate) mod adjust;
#[cfg(all(feature = "survivors", feature = "zombie"))]
pub(crate) mod expiry;
#[cfg(feature = "zombie")]
pub(crate) mod summary;
#[cfg(all(
    feature = "survivors",
    feature = "zombie",
    feature = "present",
    feature = "figure",
    feature = "volumes"
))]
mod timing;
use crate::any_dict::AnySet as _;
use crate::stock::Stock;
use std::cell::RefCell;
use std::collections::HashMap;

use godot::builtin::{VarArray, VarDictionary};
use godot::global::{hash, randf, randf_range};
use godot::prelude::*;

use crate::zz_own::says_again;
use crate::zz_tick::name;

type Obj = Gd<Object>;

/// `ZzPlayer.Life.DEAD`, `ZzPlayer.WaterLevel.NONE` and `GSFpsState.Mode.AIR`.
const DEAD: i64 = 2;
const DRY: i64 = 0;
const AIR: i64 = 1;

/// The stock handler a box's script is or extends, by its file.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    None,
    NineLives,
    Area,
    Acid,
    Lava,
    Fire,
    Electric,
    BombsBelow,
    Burnt,
    Flashbang,
    Heal,
    Gym,
    Upgrade,
    Plague,
    Speed,
    TimeBomb,
}

fn kind_named(file: &str) -> Kind {
    match file {
        "zz_box_9_lives.gd" => Kind::NineLives,
        "zz_box_area.gd" => Kind::Area,
        "zz_box_acid.gd" => Kind::Acid,
        "zz_box_lava.gd" => Kind::Lava,
        "zz_box_fire.gd" => Kind::Fire,
        "zz_box_electric.gd" => Kind::Electric,
        "zz_box_bombs_below.gd" => Kind::BombsBelow,
        "zz_box_burnt.gd" => Kind::Burnt,
        "zz_box_flashbang.gd" => Kind::Flashbang,
        "zz_box_heal.gd" => Kind::Heal,
        "zz_box_hit_the_gym.gd" => Kind::Gym,
        "zz_box_im_the_upgrade.gd" => Kind::Upgrade,
        "zz_box_plague.gd" => Kind::Plague,
        "zz_box_speed.gd" => Kind::Speed,
        "zz_box_time_bomb.gd" => Kind::TimeBomb,
        _ => Kind::None,
    }
}

thread_local! {
    static KINDS: RefCell<HashMap<i64, Kind>> = RefCell::new(HashMap::new());
}

/// The nearest stock handler in `effect`'s base chain, looked up once a script.
fn kind_of(effect: &Obj) -> Kind {
    let Some(script) = effect.get_script() else {
        return Kind::None;
    };
    let id = script.instance_id().to_i64();
    if let Some(known) = KINDS.with(|kinds| kinds.borrow().get(&id).copied()) {
        return known;
    }
    let mut found = Kind::None;
    let mut at = Some(script);
    while let Some(script) = at {
        let path = script.get_path().to_string();
        found = kind_named(path.rsplit('/').next().unwrap_or_default());
        if found != Kind::None {
            break;
        }
        at = script.get_base_script();
    }
    KINDS.with(|kinds| kinds.borrow_mut().insert(id, found));
    found
}

/// One tick of one running effect: the handler's own `on_tick` when it declares one, else the stock box's.
pub(crate) fn run(effect: &Obj, boxes: &Obj, fx: &Variant, delta: f64) {
    if says_again(effect, &["on_tick"]) {
        let with = [boxes.to_variant(), fx.clone(), delta.to_variant()];
        effect.clone().call("on_tick", &with);
    } else if let Ok(fx) = fx.try_to::<VarDictionary>() {
        stock(effect.clone(), boxes.clone(), fx, delta);
    }
}

fn stock(effect: Obj, boxes: Obj, fx: VarDictionary, delta: f64) {
    type Rules = GSSimZzBoxRules;
    match kind_of(&effect) {
        Kind::None => {}
        Kind::NineLives => Rules::nine_lives(effect, boxes, fx, DEAD),
        Kind::Area | Kind::Acid | Kind::Lava | Kind::Electric => {
            Rules::area(effect, boxes, fx, delta);
        }
        Kind::Fire => {
            Rules::area(effect, boxes.clone(), fx.clone(), delta);
            Rules::ignite(boxes, fx);
        }
        Kind::BombsBelow => {
            Rules::bombs_below(boxes, fx, Vector3::new(0.0, 0.5, 0.0), 1.5, 1.0);
        }
        Kind::Burnt => Rules::burnt(boxes, fx, delta, 0.4, DRY, name("box_fire")),
        Kind::Flashbang => Rules::flashbang(boxes, fx),
        Kind::Heal => Rules::heal(boxes, fx),
        Kind::Gym => Rules::gym(boxes, fx),
        Kind::Upgrade => Rules::upgrade(boxes, fx),
        Kind::Plague => Rules::plague(boxes, fx, delta, 0.5, name("box_plague")),
        Kind::Speed => {
            let wanted = at(&fx, "params")
                .try_to::<VarDictionary>()
                .ok()
                .and_then(|params| params.get("modifier"));
            let crawl = wanted.is_some_and(|w| w.stringify() == "crawl");
            let id = if crawl {
                "zz_crawl_boost"
            } else {
                "zz_move_boost"
            };
            Rules::give_modifier(boxes, name(id));
        }
        Kind::TimeBomb => {
            Rules::time_bomb(effect, boxes, fx, name("ticking"), 0.3, AIR, 0.2, 1.5, 6.0);
        }
    }
}

/// How far above or below the floor a stock box still reaches.
fn reach_of(kind: Kind, fx: &VarDictionary) -> f64 {
    match kind {
        Kind::Fire => data_of(fx).get("height").map_or(2.8, |v| real(&v)),
        Kind::Electric => 3.0,
        _ => 0.9,
    }
}

/// One survivor inside a stock box's area for one tick.
fn touch(kind: Kind, boxes: &Obj, fx: &VarDictionary, player: Obj, delta: f64) {
    type Rules = GSSimZzBoxRules;
    let (boxes, fx) = (boxes.clone(), fx.clone());
    match kind {
        Kind::Acid => Rules::acid(boxes, fx, player, delta, name("box_acid")),
        Kind::Lava => Rules::lava(boxes, fx, player, delta, name("box_lava")),
        Kind::Fire => Rules::fire(boxes, fx, player, delta, 0.6, name("box_fire")),
        Kind::Electric => Rules::electric(boxes, fx, player, 0.4, name("box_electric")),
        _ => {}
    }
}

fn obj(of: &Obj, name: &str) -> Option<Obj> {
    as_obj(&of.get(name))
}
fn as_obj(v: &Variant) -> Option<Obj> {
    v.try_to::<Option<Obj>>()
        .ok()
        .flatten()
        .filter(|o| o.is_instance_valid())
}
fn real(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to_relaxed::<i64>().unwrap_or_default() as f64)
}
fn int(v: &Variant) -> i64 {
    v.try_to::<i64>()
        .unwrap_or_else(|_| v.try_to::<f64>().unwrap_or_default() as i64)
}
fn at(dict: &VarDictionary, key: &str) -> Variant {
    dict.get(key).unwrap_or_default()
}
fn put(dict: &mut VarDictionary, key: &str, value: impl ToGodot) {
    dict.set(key, &value.to_variant());
}
fn data_of(fx: &VarDictionary) -> VarDictionary {
    at(fx, "data").try_to().unwrap_or_default()
}
fn name_of(v: &Variant) -> Variant {
    StringName::from(v.to_string().as_str()).to_variant()
}
fn items(list: &Variant) -> Vec<Variant> {
    if let Ok(array) = list.try_to::<godot::builtin::AnyArray>() {
        return array.iter_shared().collect();
    }
    let count = int(&list.call("size", &[]));
    (0..count)
        .map(|i| list.call("get", &[i.to_variant()]))
        .collect()
}
fn now(game: &mut Obj) -> f64 {
    crate::zz_asks::now(game)
}
fn player_of(game: &mut Obj, id: &Variant) -> Option<Obj> {
    crate::zz_asks::player(game, id)
}
fn alive(player: &mut Obj) -> bool {
    crate::zz_survivor::is_alive(player)
}
fn number(boxes: &mut Obj, box_id: &Variant, key: &str, range: &[f64]) -> f64 {
    #[cfg(all(
        feature = "survivors",
        feature = "zombie",
        feature = "present",
        feature = "figure",
        feature = "volumes"
    ))]
    if !says_again(boxes, &["number", "span", "_draw"]) {
        let id = StringName::from(&box_id.stringify());
        return activate::number(
            boxes,
            &id,
            key,
            range.first().copied().unwrap_or(0.),
            range.get(1).copied().unwrap_or(-1.),
        );
    }
    let mut args = vec![box_id.clone(), GString::from(key).to_variant()];
    args.extend(range.iter().map(|v| v.to_variant()));
    real(&boxes.call("number", &args))
}
/// The survivors within a spot, asked of the native lane with a list gathered once.
fn within(
    game: &Obj,
    survivors: &Variant,
    centre: Vector3,
    radius: f64,
    height: f64,
) -> Vec<Variant> {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors"
    ))]
    return crate::zz::hazards::survivors_within(&mut game.clone(), centre, radius, height)
        .iter_shared()
        .collect();
    #[cfg(not(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors"
    )))]
    let Some(mut lane) = obj(game, "survivors_lane") else {
        return Vec::new();
    };
    #[cfg(not(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors"
    )))]
    items(&lane.call(
        "within",
        &[
            survivors.clone(),
            centre.to_variant(),
            radius.to_variant(),
            height.to_variant(),
        ],
    ))
}
fn spots(fx: &VarDictionary) -> Vec<Vector4> {
    let list = data_of(fx).get("spots").unwrap_or_default();
    if list.is_nil() {
        return Vec::new();
    }
    items(&list)
        .iter()
        .filter_map(|v| v.try_to::<Vector4>().ok())
        .collect()
}
fn slow_down(player: &Obj, fx: &VarDictionary) {
    if let Some(mut controller) = obj(player, "controller") {
        #[cfg(feature = "survivors")]
        crate::zz_modifiers::ZzModifiers::default()
            .goo_slow(&controller, real(&at(&data_of(fx), "slow")));
        #[cfg(not(feature = "survivors"))]
        controller.call("goo_slow", &[at(&data_of(fx), "slow")]);
    }
}
fn hurt(game: &mut Obj, player: &Obj, amount: f64, kind: &Variant) {
    #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
    crate::zz::hazards::hazard_damage(game, player, amount, 0, kind);
    #[cfg(not(all(feature = "zombie", feature = "figure", feature = "present")))]
    game.call(
        "hazard_damage",
        &[
            player.to_variant(),
            amount.to_variant(),
            0.to_variant(),
            kind.clone(),
        ],
    );
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzBoxRules {}

#[godot_api]
impl GSSimZzBoxRules {
    /// `ZzBoxEffect.on_tick`: the stock box's tick, for a handler's `super` call.
    #[func]
    fn tick(effect: Obj, boxes: Obj, fx: VarDictionary, delta: f64) {
        crate::calls::hit("GSSimZzBoxRules.tick");
        stock(effect, boxes, fx, delta);
    }

    /// `ZzBoxArea.height`: how far above or below the floor the stock box still reaches.
    #[func]
    fn reach(effect: Obj, fx: VarDictionary) -> f64 {
        crate::calls::hit("GSSimZzBoxRules.reach");
        reach_of(kind_of(&effect), &fx)
    }

    /// `ZzBoxArea.affect`: one survivor inside the stock box's area for one tick.
    #[func]
    fn touch(effect: Obj, boxes: Obj, fx: VarDictionary, player: Obj, delta: f64) {
        crate::calls::hit("GSSimZzBoxRules.touch");
        touch(kind_of(&effect), &boxes, &fx, player, delta);
    }

    #[func]
    fn nine_lives(mut effect: Obj, mut boxes: Obj, mut fx: VarDictionary, dead: i64) {
        crate::calls::hit("GSSimZzBoxRules.nine_lives");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let player = player_of(&mut game, &name_of(&at(&fx, "who")));
        let mut data = data_of(&fx);
        let stacks = int(&at(&fx, "stacks"));
        let mut player = match player {
            Some(p) if int(&p.get("life")) == dead && stacks > 0 => p,
            _ => {
                let _ = data.remove("due");
                return;
            }
        };
        let time = now(&mut game);
        let box_id = name_of(&at(&fx, "box"));
        if !data.contains_key("due") {
            let due = time + number(&mut boxes, &box_id, "delay", &[2.0]);
            put(&mut data, "due", due);
        }
        if time < real(&at(&data, "due")) {
            return;
        }
        #[cfg(all(
            feature = "survivors",
            feature = "zombie",
            feature = "present",
            feature = "figure",
            feature = "volumes"
        ))]
        let rescued = crate::zz::life::rescue(&mut game, &mut player);
        #[cfg(not(all(
            feature = "survivors",
            feature = "zombie",
            feature = "present",
            feature = "figure",
            feature = "volumes"
        )))]
        let rescued = game.call("rescue", vslice![player]).booleanize();
        if !rescued {
            return;
        }
        data.remove("due");
        #[cfg(all(
            feature = "survivors",
            feature = "zombie",
            feature = "present",
            feature = "figure",
            feature = "volumes"
        ))]
        if !says_again(&effect, &["_scatter"]) {
            timing::scatter(&mut boxes, &game, &box_id, &mut player);
        } else {
            effect.call("_scatter", vslice![boxes, box_id, player]);
        }
        #[cfg(not(all(
            feature = "survivors",
            feature = "zombie",
            feature = "present",
            feature = "figure",
            feature = "volumes"
        )))]
        effect.call("_scatter", vslice![boxes, box_id, player]);
        put(&mut fx, "stacks", stacks - 1);
        if stacks <= 1 {
            put(&mut fx, "until", time);
        }
        boxes.emit_signal("effects_changed", &[]);
    }

    /// Each survivor on any spot once.
    #[func]
    fn area(mut effect: Obj, boxes: Obj, fx: VarDictionary, delta: f64) {
        crate::calls::hit("GSSimZzBoxRules.area");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let kind = kind_of(&effect);
        let reach = if says_again(&effect, &["height"]) {
            real(&effect.call("height", &[boxes.to_variant(), fx.to_variant()]))
        } else {
            reach_of(kind, &fx)
        };
        let hooked = says_again(&effect, &["affect"]);
        let only = at(&fx, "who").to_string();
        let survivors = crate::zz_asks::survivors_array(&game).to_variant();
        let mut done: Vec<Variant> = Vec::new();
        for spot in spots(&fx) {
            let centre = Vector3::new(spot.x, spot.y, spot.z);
            for player in within(&game, &survivors, centre, spot.w as f64, reach) {
                let Some(body) = as_obj(&player) else {
                    continue;
                };
                if (only.is_empty() || body.get("player_id").to_string() == only)
                    && !done.contains(&player)
                {
                    done.push(player.clone());
                    if !hooked {
                        touch(kind, &boxes, &fx, body, delta);
                        continue;
                    }
                    effect.call(
                        "affect",
                        &[
                            boxes.to_variant(),
                            fx.to_variant(),
                            player,
                            delta.to_variant(),
                        ],
                    );
                }
            }
        }
    }

    /// Fire also lights the zombies on its spots.
    #[func]
    fn ignite(boxes: Obj, fx: VarDictionary) {
        crate::calls::hit("GSSimZzBoxRules.ignite");
        let Some(game) = obj(&boxes, "game") else {
            return;
        };
        let (Some(mut horde), Some(mut hazards)) = (obj(&game, "horde"), obj(&game, "hazards"))
        else {
            return;
        };
        for spot in spots(&fx) {
            let centre = Vector3::new(spot.x, spot.y, spot.z);
            let near =
                crate::zz_asks::zombies_near(&mut horde, centre, f64::from(spot.w)).to_variant();
            for npc in items(&near) {
                if crate::zz_own::says_again(&hazards, &["ignite", "_cfg"]) {
                    hazards.call("ignite", &[npc]);
                } else if let Some(npc) = as_obj(&npc)
                    && crate::gs_npc_ai::npc::is_alive(&npc)
                    && let Some(config) = obj(&game, "config")
                {
                    let mut burning = crate::zz_asks::dict(&hazards, "_burning");
                    let id = npc.get("instance_id");
                    let until =
                        crate::zz_asks::now(&game) + real(&config.get("hazard_afterburn_seconds"));
                    burning.set(&id, burning.get(&id).map_or(until, |v| real(&v).max(until)));
                }
            }
        }
    }

    #[func]
    fn bombs_below(mut boxes: Obj, fx: VarDictionary, muzzle: Vector3, lift: f64, min_slide: f64) {
        crate::calls::hit("GSSimZzBoxRules.bombs_below");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let mut data = data_of(&fx);
        let time = now(&mut game);
        let left = int(&at(&data, "left"));
        if left <= 0 || time < real(&at(&data, "next")) {
            return;
        }
        let id = at(&fx, "box");
        put(&mut data, "left", left - 1);
        let next = time + real(&at(&data, "gap"));
        put(&mut data, "next", next);
        let slide = number(&mut boxes, &id, "blast_interval", &[0.6, 1.5]);
        let boom = (real(&at(&data, "boom")) + slide).max(time + min_slide);
        put(&mut data, "boom", boom);
        let angle = real(&at(&data, "turn"))
            + real(&at(&data, "step")) * ((left - 1) as f64 + randf_range(-0.3, 0.3));
        let speed = number(&mut boxes, &id, "speed", &[4.0, 9.0]);
        let velocity = Vector3::new(
            (angle.sin() * speed) as f32,
            lift as f32,
            (angle.cos() * speed) as f32,
        );
        let from = at(&fx, "at").try_to::<Vector3>().unwrap_or_default() + muzzle;
        let radius = number(&mut boxes, &id, "blast_radius", &[2.5, 4.0]);
        let damage = number(&mut boxes, &id, "damage", &[40.0, 90.0]);
        if let Some(mut crates) = obj(&game, "crates") {
            #[cfg(all(
                feature = "survivors",
                feature = "zombie",
                feature = "present",
                feature = "figure",
                feature = "volumes"
            ))]
            crate::zz_ticks::crates::bomb(
                &mut crates,
                from,
                velocity,
                boom - time,
                radius,
                damage,
                int(&at(&data, "owner")),
            );
            #[cfg(not(all(
                feature = "survivors",
                feature = "zombie",
                feature = "present",
                feature = "figure",
                feature = "volumes"
            )))]
            crates.call(
                "bomb",
                &[
                    from.to_variant(),
                    velocity.to_variant(),
                    (boom - time).to_variant(),
                    radius.to_variant(),
                    damage.to_variant(),
                    int(&at(&data, "owner")).to_variant(),
                ],
            );
        }
    }

    #[func]
    fn burnt(boxes: Obj, mut fx: VarDictionary, delta: f64, linger: f64, dry: i64, kind: Variant) {
        crate::calls::hit("GSSimZzBoxRules.burnt");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let player = player_of(&mut game, &name_of(&at(&fx, "who")));
        let time = now(&mut game);
        let mut player = match player.map(|mut p| (alive(&mut p), p)) {
            Some((true, p)) => p,
            _ => {
                put(&mut fx, "until", time);
                return;
            }
        };
        if int(&player.get("water_level")) != dry {
            put(&mut fx, "until", time);
            player.set("burning_until", &(-1.0f64).to_variant());
            return;
        }
        let until = real(&player.get("burning_until")).max(time + linger);
        player.set("burning_until", &until.to_variant());
        slow_down(&player, &fx);
        let dps = real(&at(&data_of(&fx), "dps"));
        hurt(&mut game, &player, dps * delta, &kind);
    }

    #[func]
    fn flashbang(boxes: Obj, fx: VarDictionary) {
        crate::calls::hit("GSSimZzBoxRules.flashbang");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let Some(stunned) = data_of(&fx).get("stunned") else {
            return;
        };
        for id in items(&stunned) {
            if let Some(player) = player_of(&mut game, &id) {
                if now(&mut game) < real(&player.get("flash_until")) {
                    slow_down(&player, &fx);
                }
            }
        }
    }

    #[func]
    fn heal(mut boxes: Obj, mut fx: VarDictionary) {
        crate::calls::hit("GSSimZzBoxRules.heal");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let mut data = data_of(&fx);
        let time = now(&mut game);
        let left = int(&at(&data, "left"));
        if left <= 0 || time < real(&at(&data, "next")) {
            return;
        }
        if let Some(mut player) = player_of(&mut game, &name_of(&at(&fx, "who"))) {
            if crate::zz_survivor::is_down(&player) {
                #[cfg(all(
                    feature = "survivors",
                    feature = "zombie",
                    feature = "figure",
                    feature = "present",
                    feature = "volumes"
                ))]
                if !crate::zz_own::says_again(&game, &["stand_up", "_revive"]) {
                    crate::zz::life::revive(&mut game, &mut player, None);
                } else {
                    game.call("stand_up", vslice![player]);
                }
                #[cfg(not(all(
                    feature = "survivors",
                    feature = "zombie",
                    feature = "figure",
                    feature = "present",
                    feature = "volumes"
                )))]
                game.call("stand_up", &[player.to_variant()]);
            }
            if crate::zz_survivor::is_up(&player) {
                if let Some(mut health) = obj(&player, "health") {
                    let max = health.get("max_health");
                    if crate::zz_own::says_again(&player, &["heal_real"]) {
                        player.call("heal_real", &[max]);
                    } else if real(&max) > 0. {
                        player.set("temp_health", &0.0f64.to_variant());
                        health.set("health", &max);
                    }
                }
            }
        }
        put(&mut data, "left", left - 1);
        let box_id = name_of(&at(&fx, "box"));
        let next = time + number(&mut boxes, &box_id, "pulse_delay", &[0.5, 1.5]);
        put(&mut data, "next", next);
        if left <= 1 {
            put(&mut fx, "until", time);
        }
    }

    #[func]
    fn gym(boxes: Obj, fx: VarDictionary) {
        crate::calls::hit("GSSimZzBoxRules.gym");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let Some(mut player) = player_of(&mut game, &name_of(&at(&fx, "who"))) else {
            return;
        };
        let Some(mut arsenal) = obj(&player, "weapons").and_then(|w| obj(&w, "arsenal")) else {
            return;
        };
        let mut data = data_of(&fx);
        let (Some(shared), Some(mut own)) = (
            obj(&game, "carry").and_then(|c| obj(&c, "carry")),
            as_obj(&at(&data, "carry")),
        ) else {
            return;
        };
        const COPIED: [&str; 7] = [
            "enabled",
            "base_limit",
            "multiplier",
            "slot_capacity",
            "over_limit",
            "slow_floor",
            "backpack_tiers",
        ];
        let mut seen = VarArray::new();
        for name in COPIED {
            seen.push(&shared.get(name));
        }
        let mods = shared.get("_mods");
        seen.push(&mods);
        let rules = hash(&seen.to_variant());
        if rules != int(&at(&data, "rules")) {
            put(&mut data, "rules", rules);
            for name in COPIED {
                own.set(name, &shared.get(name));
            }
            let mut mods = mods.to::<VarDictionary>().duplicate_shallow();
            if !says_again(&own, &["set_modifier"]) {
                let key = StringName::from("gym");
                let modifier =
                    vdict! {"weight"=>1.,"limit"=>real(&at(&data,"factor")).max(0.),"add"=>0.};
                let changed = mods.get(&key).is_none_or(|v| v != modifier.to_variant());
                mods.set(&key, &modifier);
                own.set("_mods", &mods.to_variant());
                if changed {
                    own.emit_signal("changed", &[]);
                }
            } else {
                own.set("_mods", &mods.to_variant());
                own.call(
                    "set_modifier",
                    &[
                        StringName::from("gym").to_variant(),
                        1.0.to_variant(),
                        at(&data, "factor"),
                        0.0.to_variant(),
                    ],
                );
            }
            player.set("carry_dirty", &true.to_variant());
        }
        if as_obj(&arsenal.get("carry")).map(|c| c.instance_id()) != Some(own.instance_id()) {
            arsenal.set("carry", &own.to_variant());
            player.set("carry_dirty", &true.to_variant());
        }
    }

    #[func]
    fn upgrade(boxes: Obj, fx: VarDictionary) {
        crate::calls::hit("GSSimZzBoxRules.upgrade");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let Some(mut player) = player_of(&mut game, &name_of(&at(&fx, "who"))) else {
            return;
        };
        let Some(mut controller) = obj(&player, "controller") else {
            return;
        };
        if !alive(&mut player) {
            return;
        }
        let mut data = data_of(&fx);
        let id = at(&data, "move");
        if !id.to_string().is_empty() {
            #[cfg(feature = "survivors")]
            crate::zz_modifiers::ZzModifiers::default().change(&controller, &id.to_string(), true);
            #[cfg(not(feature = "survivors"))]
            if !controller
                .call("has_modifier", std::slice::from_ref(&id))
                .booleanize()
            {
                controller.call("add_modifier", &[id]);
            }
        }
        let started = real(&player.get("use_started"));
        if player.get("using").to_string() == "revive"
            && data.get("sped").map_or(-1.0, |v| real(&v)) != started
        {
            put(&mut data, "sped", started);
            let needs = real(&player.get("use_needs")) / real(&at(&data, "revive"));
            player.set("use_needs", &needs.to_variant());
        }
    }

    #[func]
    fn plague(boxes: Obj, mut fx: VarDictionary, delta: f64, linger: f64, kind: Variant) {
        crate::calls::hit("GSSimZzBoxRules.plague");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let data = data_of(&fx);
        let mut carriers = at(&data, "carriers").to::<Array<StringName>>();
        let radius = real(&at(&data, "radius"));
        let contagion = real(&at(&data, "contagion")) * delta;
        let survivors = crate::zz_asks::survivors_array(&game).to_variant();
        let mut sick: Vec<Variant> = Vec::new();
        let mut i = carriers.len();
        while i > 0 {
            i -= 1;
            let id = carriers.at(i).to_variant();
            let mut carrier = match player_of(&mut game, &id).map(|mut p| (alive(&mut p), p)) {
                Some((true, p)) => p,
                _ => {
                    carriers.remove(i);
                    continue;
                }
            };
            let body = carrier.to_variant();
            if !sick.contains(&body) {
                sick.push(body);
            }
            let until = now(&mut game) + linger;
            carrier.set("plague_until", &until.to_variant());
            let feet = crate::zz_survivor::feet(&carrier);
            for near in within(&game, &survivors, feet, radius, 2.0) {
                let Some(mut other) = as_obj(&near) else {
                    continue;
                };
                if sick.contains(&near) || !alive(&mut other) {
                    continue;
                }
                sick.push(near);
                let other_id = other.get("player_id").to::<StringName>();
                if !carriers.contains(&other_id) && randf() < contagion {
                    carriers.push(&other_id);
                }
            }
        }
        let damage = real(&at(&data, "dps")) * delta;
        for player in sick.iter().filter_map(as_obj) {
            hurt(&mut game, &player, damage, &kind);
        }
        if carriers.is_empty() {
            let time = now(&mut game);
            put(&mut fx, "until", time);
        }
    }

    /// Whoever joined, was rescued or came back gets the movement modifier.
    #[func]
    fn give_modifier(boxes: Obj, id: Variant) {
        crate::calls::hit("GSSimZzBoxRules.give_modifier");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let survivors = crate::zz_asks::survivors_array(&game).to_variant();
        for mut player in items(&survivors).iter().filter_map(as_obj) {
            if let Some(mut controller) = obj(&player, "controller") {
                if alive(&mut player) {
                    #[cfg(feature = "survivors")]
                    crate::zz_modifiers::ZzModifiers::default().change(
                        &controller,
                        &id.to_string(),
                        true,
                    );
                    #[cfg(not(feature = "survivors"))]
                    if !controller
                        .call("has_modifier", std::slice::from_ref(&id))
                        .booleanize()
                    {
                        controller.call("add_modifier", std::slice::from_ref(&id));
                    }
                }
            }
        }
    }

    #[func]
    fn time_bomb(
        mut handler: Obj,
        boxes: Obj,
        mut fx: VarDictionary,
        ticking: Variant,
        reach: f64,
        air: i64,
        off_ground: f64,
        fire_gap: f64,
        max_flight: f64,
    ) {
        crate::calls::hit("GSSimZzBoxRules.time_bomb");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let mut data = data_of(&fx);
        let time = now(&mut game);
        let player =
            match player_of(&mut game, &at(&data, "player")).map(|mut p| (alive(&mut p), p)) {
                Some((true, p)) => p,
                _ => {
                    put(&mut fx, "until", time);
                    return;
                }
            };
        let feet = crate::zz_survivor::feet(&player);
        let flying = real(&at(&data, "flying"));
        #[cfg(all(
            feature = "survivors",
            feature = "zombie",
            feature = "present",
            feature = "figure",
            feature = "volumes"
        ))]
        if !says_again(&handler, &["_patch", "_rearm", "_explode", "_silence"]) {
            timing::fuse(
                &mut boxes.clone(),
                &mut game,
                &mut fx,
                &mut data,
                &player,
                time,
                ticking,
                reach,
                air,
                off_ground,
                fire_gap,
                max_flight,
            );
            return;
        }
        let args = |rest: &[Variant]| {
            let mut all = vec![boxes.to_variant(), fx.to_variant()];
            all.extend_from_slice(rest);
            all
        };
        if flying >= 0.0 {
            let airtime = time - flying;
            let landed = airtime > off_ground
                && obj(&player, "controller")
                    .and_then(|c| obj(&c, "state"))
                    .is_some_and(|s| int(&crate::fps_state::get(&s, "mode")) != air);
            let last = at(&data, "last").try_to::<Vector3>().unwrap_or_default();
            if feet.distance_squared_to(last) as f64 >= fire_gap * fire_gap {
                handler.call(
                    "_patch",
                    &args(&[feet.to_variant(), player.get("entity_id")]),
                );
            }
            if landed || airtime >= max_flight {
                put(&mut data, "flying", -1.0);
                handler.call("_rearm", &args(&[time.to_variant()]));
            }
            return;
        }
        if time >= real(&at(&data, "boom")) {
            handler.call("_explode", &args(&[player.to_variant(), time.to_variant()]));
            return;
        }
        let area = int(&at(&data, "area"));
        let Some(mut hazards) = obj(&game, "hazards") else {
            return;
        };
        if area == 0 {
            let made = hazards.call(
                "add",
                &[
                    ticking,
                    feet.to_variant(),
                    reach.to_variant(),
                    (real(&at(&data, "boom")) - time).to_variant(),
                    0.0.to_variant(),
                    player.get("entity_id"),
                ],
            );
            data.set("area", &made);
        } else if let Ok(areas) = hazards.get("areas").try_to::<VarDictionary>() {
            if let Some(mut live) = areas
                .get(area)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
            {
                live.set("at", &feet.to_variant());
            }
        }
    }

    #[func]
    fn acid(boxes: Obj, fx: VarDictionary, player: Obj, delta: f64, kind: Variant) {
        crate::calls::hit("GSSimZzBoxRules.acid");
        if let Some(mut game) = obj(&boxes, "game") {
            let dps = real(&at(&data_of(&fx), "dps"));
            hurt(&mut game, &player, dps * delta, &kind);
        }
    }

    #[func]
    fn lava(boxes: Obj, fx: VarDictionary, player: Obj, delta: f64, kind: Variant) {
        crate::calls::hit("GSSimZzBoxRules.lava");
        if let Some(mut game) = obj(&boxes, "game") {
            slow_down(&player, &fx);
            let dps = real(&at(&data_of(&fx), "dps"));
            hurt(&mut game, &player, dps * delta, &kind);
        }
    }

    #[func]
    fn fire(
        boxes: Obj,
        fx: VarDictionary,
        mut player: Obj,
        delta: f64,
        linger: f64,
        kind: Variant,
    ) {
        crate::calls::hit("GSSimZzBoxRules.fire");
        if let Some(mut game) = obj(&boxes, "game") {
            let until = real(&player.get("burning_until")).max(now(&mut game) + linger);
            player.set("burning_until", &until.to_variant());
            let dps = real(&at(&data_of(&fx), "dps"));
            hurt(&mut game, &player, dps * delta, &kind);
        }
    }

    /// Zaps a survivor on a live floor who moves, fires or switches weapon.
    #[func]
    fn electric(mut boxes: Obj, fx: VarDictionary, mut player: Obj, linger: f64, kind: Variant) {
        crate::calls::hit("GSSimZzBoxRules.electric");
        let Some(mut game) = obj(&boxes, "game") else {
            return;
        };
        let Some(controller) = obj(&player, "controller") else {
            return;
        };
        if !alive(&mut player) {
            return;
        }
        let data = data_of(&fx);
        let held = if says_again(&player, &["held_id", "_rig"]) {
            player.call("held_id", &[])
        } else {
            let rig = obj(&player, "weapons").or_else(|| {
                player
                    .clone()
                    .try_cast::<godot::classes::Node>()
                    .ok()
                    .and_then(|n| n.get_node_or_null("Weapons"))
                    .map(|n| n.upcast())
            });
            rig.and_then(|rig| obj(&rig, "arsenal"))
                .and_then(|mut arsenal| {
                    if says_again(&arsenal, &["current_def", "current"]) {
                        return as_obj(&arsenal.call("current_def", &[]));
                    }
                    let slot = arsenal
                        .get("_slots")
                        .to::<VarDictionary>()
                        .get(&arsenal.get("_current"))?;
                    obj(&as_obj(&slot)?, "def")
                })
                .map_or_else(|| StringName::default().to_variant(), |def| def.get("id"))
        };
        let id = player.get("player_id");
        let Ok(mut seen) = at(&data, "held").try_to::<VarDictionary>() else {
            return;
        };
        let switched = seen.get(&id).is_some_and(|before| before != held);
        seen.set(&id, &held);
        let moving = obj(&controller, "state").is_some_and(|state| {
            let velocity = state
                .get("velocity")
                .try_to::<Vector3>()
                .unwrap_or_default();
            velocity.length() as f64 > real(&at(&data, "still_speed"))
        });
        if !(switched || player.get("previous_fire").booleanize() || moving) {
            return;
        }
        let time = now(&mut game);
        player.set("zapped_until", &(time + linger).to_variant());
        let Ok(mut next) = at(&data, "next").try_to::<VarDictionary>() else {
            return;
        };
        if time < next.get(&id).map_or(0.0, |v| real(&v)) {
            return;
        }
        let box_id = name_of(&at(&fx, "box"));
        let wait = number(&mut boxes, &box_id, "interval", &[0.5]);
        next.set(&id, &(time + wait).to_variant());
        let damage = number(&mut boxes, &box_id, "damage", &[12.0]);
        hurt(&mut game, &player, damage, &kind);
    }
}
