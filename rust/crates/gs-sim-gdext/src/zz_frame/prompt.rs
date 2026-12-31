//! Use-key targeting and the trader's proximity check.
use super::{GSSimZzFrame, Obj, flag, int, num, obj};
mod shop;
use crate::{zz_asks as game, zz_survivor as survivor};
use godot::classes::{InputMap, Node, Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

fn line(c: &mut Obj, key: Vector2i, template: &str, a: &str, b: &str, n: i64) -> GString {
    let action = StringName::from("zz_use");
    let binding = InputMap::singleton()
        .action_get_events(&action)
        .get(0)
        .map_or_else(|| GString::from("—"), |event| event.as_text());
    let mut lines = c.get("_prompt_lines").to::<VarDictionary>();
    if c.get("_prompt_key") != binding.to_variant() || lines.len() > 96 {
        lines.clear();
        c.set("_prompt_key", &binding.to_variant());
    }
    if let Some(words) = lines
        .get(key)
        .and_then(|v| v.try_to::<PackedStringArray>().ok())
    {
        if words.at(1) == GString::from(a) && words.at(2) == GString::from(b) {
            return words.at(0);
        }
    }
    let text = GString::from(
        &template
            .replace("{k}", &binding.to_string())
            .replace("{a}", a)
            .replace("{b}", b)
            .replace("{n}", &n.to_string()),
    );
    let mut words = PackedStringArray::new();
    words.push(&text);
    words.push(&GString::from(a));
    words.push(&GString::from(b));
    lines.set(key, words);
    text
}

fn prop_hint(game: &Obj, map: &Obj, eye: Vector3, aim: Vector3) -> Option<String> {
    let box_node = obj(map, "toys")?.try_cast::<Node3D>().ok()?;
    let toys = box_node.get("toys").try_to::<AnyArray>().ok()?;
    if !box_node.is_inside_tree() || toys.is_empty() {
        return None;
    }
    let carry = obj(game, "prop_carry")?;
    let native = carry
        .get("_native")
        .try_to::<Gd<crate::zz_prop_carry::GSSimZzPropCarry>>()
        .ok()?;
    let kinds = ["ball", "pin", "barrel", "crate", "tyre"]
        .into_iter()
        .map(StringName::from)
        .collect::<Array<StringName>>();
    if native.bind().at_hold(toys, eye + aim * 1.3, kinds.clone()) {
        return Some("put down".into());
    }
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_from(eye);
    query.set_to(eye + aim * 2.2);
    query.set_collision_mask(
        (game::world_mask(game) | int(&box_node.clone().upcast(), "loose_layer")) as u32,
    );
    query.set_collide_with_areas(false);
    let mut space = box_node.get_world_3d()?.get_direct_space_state()?;
    let found = space.intersect_ray(&query);
    let collider = found.get("collider")?.try_to::<Obj>().ok()?;
    if !collider.has_meta("gs_prop_toy") {
        return None;
    }
    let toy = collider.get_meta("gs_prop_toy").try_to::<Obj>().ok()?;
    let kind = toy.get("kind").try_to::<StringName>().ok()?;
    let def = game::dict(&toy, "def");
    let mass = def.get("mass").map_or(1.0, super::real);
    if !kinds.contains(&kind) || obj(&toy, "body").is_none() || mass > num(&carry, "max_mass") {
        return None;
    }
    Some(format!("pick up {kind}"))
}

fn target(c: &mut Obj) -> Option<GString> {
    let player = obj(c, "player")?;
    if !survivor::can_act(&player) {
        return None;
    }
    let game = obj(c, "game")?;
    let config = obj(&game, "config")?;
    let (_, eye) = survivor::stand(&player)?;
    let aim = survivor::aim(&player)?;
    let reach = num(&config, "use_reach");
    let prompts = crate::zz_prompt::GSSimZzPrompt {};
    let defib = if int(&player, "defibs") > 0 {
        num(&config, "defib_range")
    } else {
        -1.0
    };
    let hand = prompts.hand(
        game::survivors_array(&game),
        player,
        num(&config, "revive_range"),
        defib,
        1,
        2,
    );
    if let Some(other) = hand.get(1).and_then(|v| v.try_to::<Obj>().ok()) {
        let kind = hand.at(0).to::<i32>();
        let template = if kind == 1 {
            "{k} — pick up {a}"
        } else {
            "{k} — hold to shock {a} back"
        };
        let id = other.get("player_id").hash_u32() as i32;
        return Some(line(
            c,
            Vector2i::new(kind, id),
            template,
            &other.get("display_name").stringify().to_string(),
            "",
            0,
        ));
    }
    if let Some(world) = obj(c, "world_view") {
        let loot = game::dict(&world, "_loot");
        let id = prompts.loot(loot.clone(), eye, aim, reach + 0.3);
        if let Some(node) = loot.get(&id).and_then(|v| v.try_to::<Obj>().ok()) {
            let price = if node.has_meta("price") {
                node.get_meta("price").to::<i64>()
            } else {
                0
            };
            let label = if node.has_meta("label") {
                node.get_meta("label").stringify().to_string()
            } else {
                "pick up".into()
            };
            let template = if price > 0 {
                "{k} — {a} ({n} points)"
            } else {
                "{k} — {a}"
            };
            return Some(line(
                c,
                Vector2i::new(3 + price.max(0) as i32 * 4, id.to()),
                template,
                &label,
                "",
                price,
            ));
        }
    }
    let doc = game::dict(&game, "map_doc");
    let index = game::current_objective(&game);
    if index >= 0
        && game::list(&game, "objective_states")
            .get(index as usize)
            .is_some_and(|v| v.stringify() == "waiting")
    {
        let objectives = doc.get("objectives")?.try_to::<AnyArray>().ok()?;
        let entry = objectives
            .get(index as usize)?
            .try_to::<AnyDictionary>()
            .ok()?;
        let at = entry.get("at")?.try_to::<AnyArray>().ok()?;
        let point = Vector3::new(
            super::real(at.at(0)) as f32,
            super::real(at.at(1)) as f32,
            super::real(at.at(2)) as f32,
        );
        if entry.get("kind")?.stringify() == "use"
            && f64::from(eye.distance_to(point)) <= super::real(entry.get("radius")?) + 0.6
        {
            return Some(line(
                c,
                Vector2i::new(-4, index as i32),
                "{k} — {a}",
                &entry.get("label")?.stringify().to_string(),
                "",
                0,
            ));
        }
    }
    let map = obj(&game, "map")?;
    let listed = doc
        .get("barricades")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .unwrap_or_default();
    let held = game::dict(&game, "barricades");
    let mend = crate::zz_onlookers::GSSimZzOnlookers::to_mend(
        listed.clone(),
        held.clone(),
        game::dict(&map, "_barricades"),
        eye,
        reach + 0.6,
    );
    if mend >= 0 {
        let entry = listed.at(mend as usize).to::<AnyDictionary>();
        let id = entry.get("id")?.stringify();
        if let Some(row) = held
            .get(&id)
            .and_then(|v| v.try_to::<AnyDictionary>().ok())
            .filter(|r| !r.is_empty())
        {
            let share = (100.0 * super::real(row.get("health")?) / super::real(row.get("max")?))
                .round() as i64;
            let label = entry
                .get("label")
                .map_or_else(|| "the barricade".into(), |v| v.stringify().to_string());
            let action = if row.get("intact")?.booleanize() {
                "mend"
            } else {
                "rebuild"
            };
            return Some(line(
                c,
                Vector2i::new(5 + share as i32 * 4, mend as i32),
                "{k} — {b} {a} ({n}%)",
                &label,
                action,
                share,
            ));
        }
    }
    prop_hint(&game, &map, eye, aim)
        .map(|hint| line(c, Vector2i::new(-6, 0), "{k} — {a}", &hint, "", 0))
}

pub(crate) fn prompt(c: &mut Obj) -> GString {
    static CLIENT: crate::stock::Stock =
        crate::stock::Stock::new("zz_client_fitting.gd", &["_prompt"]);
    if CLIENT.own(c) != 0 {
        return c.call("_prompt", &[]).stringify();
    }
    target(c).unwrap_or_default()
}

impl GSSimZzFrame {
    pub(super) fn present_prompt(&self, c: &mut Obj) {
        let Some(mut hud) = obj(c, "hud") else { return };
        let shop = obj(c, "_shop_menu").filter(|m| flag(m, "visible"));
        let mut text = prompt(c);
        let near = self.near_trader(c.clone().cast::<Node>(), true);
        if text.is_empty() && near && shop.is_none() {
            text = line(c, Vector2i::new(-7, 0), "{k} — trade", "", "", 0);
        }
        static HUD: crate::stock::Stock =
            crate::stock::Stock::new("zz_hud_base.gd", &["set_prompt"]);
        if !HUD.extends(&hud) || HUD.own(&hud) != 0 {
            hud.call("set_prompt", &vslice![text]);
        }
        let Some(mut menu) = shop else { return };
        let state = game::dict(c, "shop_state");
        if !near {
            if !state.get("open").is_some_and(|v| v.booleanize()) {
                if let Some(why) = state
                    .get("closed_message")
                    .filter(|v| !v.stringify().is_empty())
                {
                    if let Some(mut game) = obj(c, "game") {
                        game.emit_signal("notice", &[why.stringify().to_variant()]);
                    }
                }
            }
            c.call("close_shop", &[]);
        } else if let Some(player) = obj(c, "player") {
            let items = state
                .get("items")
                .unwrap_or_else(|| VarArray::new().to_variant());
            shop::refresh(&mut menu, items, int(&player, "points"));
        }
    }
}
