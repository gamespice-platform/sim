//! Health signals can arrive inside a hit, a fall or a pin. Finish the life
//! transition synchronously so the next hit sees the new health and stance.
use crate::{
    game_frame::{num, obj},
    stock::Stock,
    zz_asks::{dict, list, now, player_for_entity, survivors},
    zz_modifiers::ZzModifiers,
    zz_survivor::{feet, is_alive, is_up},
    zz_tick::{GSSimZzTick, Obj, flag, int},
};
use godot::classes::Node;
use godot::prelude::*;

const UP: i64 = 0;
const DOWN: i64 = 1;
const DEAD: i64 = 2;
static GAME: Stock = Stock::new(
    "zz_game.gd",
    &[
        "_die",
        "_revive",
        "rescue",
        "cancel_use",
        "class_health",
        "respawn_delay_for",
        "_furthest_survivor",
        "survivors",
    ],
);
static PLAYER: Stock = Stock::new(
    "zz_player.gd",
    &["fit_hitboxes", "absorb_temp", "is_alive", "is_up", "feet"],
);
static HEALTH: Stock = Stock::new("gs_health.gd", &["revive"]);

fn override_of(game: &Obj, mask: u32) -> bool {
    !GAME.extends(game) || GAME.own(game) & mask != 0
}

fn team(game: &Obj) -> Vec<Obj> {
    if override_of(game, 128) {
        return game
            .clone()
            .call("survivors", &[])
            .to::<godot::builtin::AnyArray>()
            .iter_shared()
            .filter_map(|v| v.try_to().ok())
            .collect();
    }
    survivors(game)
}

fn furthest(game: &Obj, except: &StringName) -> Option<Obj> {
    let mut flow = obj(game, "horde")
        .and_then(|h| obj(&h, "director"))
        .and_then(|d| obj(&d, "flow"));
    let mut best = None;
    let mut distance = f64::NEG_INFINITY;
    for player in team(game) {
        if flag(&player, "watching")
            || player.get("player_id").to::<StringName>() == *except
            || !is_up(&player)
        {
            continue;
        }
        let f = flow.as_mut().map_or(0., |flow| {
            static FLOW: Stock = Stock::new("gs_npc_director_flow.gd", &["has_route", "flow_of"]);
            if !FLOW.extends(flow) || FLOW.own(flow) != 0 {
                if !flow.call("has_route", &[]).booleanize() {
                    return 0.;
                }
                return flow.call("flow_of", vslice![feet(&player)]).to();
            }
            let points = flow.get("points").to::<PackedVector3Array>();
            if points.len() < 2 {
                return 0.;
            }
            #[cfg(feature = "npc_director")]
            return crate::npc_director::route_flow(&points, &[feet(&player)])
                .get(0)
                .unwrap_or_default();
            #[cfg(not(feature = "npc_director"))]
            flow.call("flow_of", vslice![feet(&player)]).to()
        });
        if best.is_none() || f > distance {
            distance = f;
            best = Some(player);
        }
    }
    best
}

fn class_health(game: &Obj, player: &Obj) -> f64 {
    if override_of(game, 16) {
        return game.clone().call("class_health", vslice![*player]).to();
    }
    let max = obj(game, "config").map_or(0., |c| num(&c, "max_health"));
    obj(player, "class_def").map_or(max, |def| (max * num(&def, "max_health") / 100.).max(1.))
}

fn respawn_delay(game: &Obj, player: &Obj) -> f64 {
    let Some(cfg) = obj(game, "config") else {
        return 0.;
    };
    let mut seated = 0;
    let mut up = 0;
    for other in team(game) {
        if other == *player || flag(&other, "watching") {
            continue;
        }
        seated += 1;
        if is_alive(&other) {
            up += 1
        }
    }
    let wave = obj(game, "survival")
        .and_then(|s| obj(&s, "waves"))
        .map_or(1, |w| int(&w, "index"));
    let fraction = if seated == 0 {
        1.
    } else {
        up as f64 / seated as f64
    };
    let scarce = num(&cfg, "respawn_scarce_scale");
    let scale = scarce + (num(&cfg, "respawn_healthy_scale") - scarce) * fraction;
    let difficulty =
        (1. + num(&cfg, "respawn_difficulty_step") * (int(&cfg, "difficulty") - 1) as f64).max(0.1);
    let time = (num(&cfg, "respawn_base_seconds")
        + num(&cfg, "respawn_per_wave_seconds") * (wave - 1).max(0) as f64)
        * scale
        * difficulty;
    let min = num(&cfg, "respawn_min_seconds");
    time.clamp(min, num(&cfg, "respawn_max_seconds").max(min))
}

fn restore(health: &mut Obj, fraction: f64) {
    if !HEALTH.extends(health) || HEALTH.own(health) != 0 {
        health.call("revive", vslice![fraction]);
        return;
    }
    if flag(health, "alive") {
        return;
    }
    health.set("alive", &true.to_variant());
    let health_now = (num(health, "max_health") * fraction.clamp(0., 1.)).max(1.).to_variant();
    health.set(
        "health",
        &health_now,
    );
    health.set("last_fatal", &Variant::nil());
    health.emit_signal("revived", &[]);
}

fn fit(player: &mut Obj) {
    if !PLAYER.extends(player) || PLAYER.own(player) & 1 != 0 {
        player.call("fit_hitboxes", &[]);
        return;
    }
    let Some(boxes) = obj(player, "hitboxes").and_then(|b| b.try_cast::<Node>().ok()) else {
        return;
    };
    let down = int(player, "life") == DOWN;
    if let Some(mut chest) = boxes.get_node_or_null("Chest") {
        chest.set(
            "position",
            &Vector3::new(0., if down { 0.3 } else { 0.78 }, 0.).to_variant(),
        );
        chest.set("height", &(if down { 0.7 } else { 1.25 }).to_variant());
    }
    if let Some(mut head) = boxes.get_node_or_null("Head") {
        head.set(
            "position",
            &Vector3::new(0., if down { 0.4 } else { 1.6256 + 0.06 }, 0.).to_variant(),
        );
    }
}

fn modifier(player: &Obj, id: &str, on: bool) {
    if let Some(controller) = obj(player, "controller") {
        ZzModifiers::default().change(&controller, id, on);
    }
}

pub(crate) fn cancel(game: &mut Obj, player: &mut Obj) {
    if override_of(game, 8) {
        game.call("cancel_use", vslice![*player]);
        return;
    }
    let using = player.get("using").to_string();
    if using.is_empty() {
        return;
    }
    if matches!(using.as_str(), "revive" | "heal")
        && let Some(mut other) = player_for_entity(game, int(player, "use_target"))
    {
        other.set("helped_fraction", &0.0.to_variant());
    }
    player.set("using", &StringName::default().to_variant());
    player.set("use_target", &(-1i64).to_variant());
    player.set("use_fraction", &0.0.to_variant());
    if using != "deploy" {
        modifier(player, "zz_busy", false)
    }
}

fn drop_boxes(game: &mut Obj, player: &Obj) {
    let Some(mut boxes) = obj(game, "boxes") else {
        return;
    };
    static BOXES: Stock = Stock::new("zz_boxes.gd", &["drop_carried"]);
    if !BOXES.extends(&boxes) || BOXES.own(&boxes) != 0 {
        boxes.call("drop_carried", vslice![*player]);
    } else {
        let mut carried = list(player, "carried");
        for (i, id) in carried.iter_shared().enumerate() {
            let angle = i as f64 * 2.4;
            let at = feet(player) + Vector3::new(angle.cos() as f32, 0., angle.sin() as f32) * 0.7;
            super::loot::drop_box(&mut boxes, &id.to(), at);
        }
        carried.clear();
    }
    #[cfg(all(
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "hull_view",
        feature = "weapon"
    ))]
    if let Ok(roster) = game
        .get("player_rows")
        .try_to::<Gd<crate::zz_roster::GSSimZzRoster>>()
    {
        crate::zz_roster::GSSimZzRoster::carry_of(
            roster,
            game.clone(),
            player.clone(),
            int(game, "_tick"),
        );
        return;
    }
    game.call("_sync_carry", vslice![*player]);
}

fn damaged(game: &mut Obj, player: &mut Obj, damage: &Obj) {
    let lost = num(damage, "health_lost");
    if lost <= 0. {
        return;
    }
    if PLAYER.own(player) & 2 != 0 {
        player.call("absorb_temp", vslice![lost]);
    } else {
        let mut temp = (num(player, "temp_health") - lost).max(0.);
        if let Some(health) = obj(player, "health") {
            temp = temp.min(num(&health, "health"))
        }
        player.set("temp_health", &temp.to_variant());
    }
    let damage_taken_map = (num(player, "damage_taken_map") + lost).to_variant();
    player.set(
        "damage_taken_map",
        &damage_taken_map,
    );
    if let Some(mut attacker) = player_for_entity(game, int(damage, "attacker"))
        && attacker != *player
    {
        let friendly_damage = (num(&attacker, "friendly_damage") + lost).to_variant();
        attacker.set(
            "friendly_damage",
            &friendly_damage,
        );
    }
    if lost >= 5. && matches!(player.get("using").to_string().as_str(), "heal" | "defib") {
        cancel(game, player);
    }
}

fn blame(game: &mut Obj, damage: &Obj) -> StringName {
    let id = int(damage, "attacker");
    if let Some(attacker) = player_for_entity(game, id) {
        return attacker.get("player_id").to();
    }
    let Some(mut horde) = obj(game, "horde") else {
        return StringName::default();
    };
    static HORDE: Stock = Stock::new("zz_horde.gd", &["npc_for_entity"]);
    let npc = if !HORDE.extends(&horde) || HORDE.own(&horde) != 0 {
        horde.call("npc_for_entity", vslice![id])
    } else {
        dict(&horde, "_by_entity").get(id).unwrap_or_default()
    };
    crate::zz_tick::as_obj(&npc)
        .and_then(|n| obj(&n, "def"))
        .map_or_else(StringName::default, |def| {
            StringName::from(def.get("id").to_string().as_str())
        })
}

fn down(game: &mut Obj, player: &mut Obj, cfg: &Obj, by: StringName, why: StringName) {
    let Some(mut health) = obj(player, "health") else {
        return;
    };
    player.set("life", &DOWN.to_variant());
    let incaps = (int(player, "incaps") + 1).to_variant();
    player.set("incaps", &incaps);
    player.set("temp_health", &0.0.to_variant());
    health.set("max_health", &cfg.get("downed_health"));
    restore(&mut health, 1.);
    cancel(game, player);
    drop_boxes(game, player);
    modifier(player, "zz_down", true);
    modifier(player, "zz_limp", false);
    fit(player);
    #[cfg(feature = "weapon")]
    if let Some(mut arsenal) = obj(player, "weapons").and_then(|w| obj(&w, "arsenal"))
        && let Some(mut rules) = obj(game, "downed_rules")
    {
        let default = crate::zz_hands::resolve_for(player, player.get("downed_default").to());
        let slot = crate::zz_hands::downed_slot(&mut arsenal, &mut rules, default);
        if slot > 0 {
            crate::gs_weapon::turn::select(arsenal, slot, int(game, "_tick"));
            player.set("downed_slot", &slot.to_variant());
            player.set("wanted_slot", &slot.to_variant());
        }
    }
    let id = player.get("player_id");
    if let Some(mut progress) = obj(game, "progress") {
        super::progress::event(&mut progress, &id.to_variant(), 0);
    }
    game.emit_signal("player_downed", vslice![id, by, why]);
}

pub(crate) fn revive(game: &mut Obj, player: &mut Obj, by: Option<Obj>) {
    if override_of(game, 2) {
        game.call("_revive", vslice![*player, by]);
        return;
    }
    if int(player, "life") != DOWN {
        return;
    }
    let (Some(mut health), Some(cfg)) = (obj(player, "health"), obj(game, "config")) else {
        return;
    };
    player.set("life", &UP.to_variant());
    health.set("max_health", &class_health(game, player).to_variant());
    let hp = num(&cfg, "revive_health");
    health.set("health", &hp.to_variant());
    player.set("temp_health", &(hp - 1.).max(0.).to_variant());
    player.set("helped_fraction", &0.0.to_variant());
    modifier(player, "zz_down", false);
    fit(player);
    let mut from = StringName::default();
    if let Some(mut by) = by {
        let revives_done_now = (int(&by, "revives_done") + 1).to_variant();
        by.set("revives_done", &revives_done_now);
        let points_value = (int(&by, "points") + 3).to_variant();
        by.set("points", &points_value);
        from = by.get("player_id").to();
        if let Some(mut progress) = obj(game, "progress") {
            super::progress::event(&mut progress, &from.to_variant(), 1);
        }
    }
    game.emit_signal("player_revived", vslice![player.get("player_id"), from]);
}

pub(crate) fn die(
    game: &mut Obj,
    player: &mut Obj,
    by: StringName,
    why: StringName,
    damage: Option<Obj>,
) {
    if override_of(game, 1) {
        game.call("_die", vslice![*player, by, why, damage]);
        return;
    }
    if int(player, "life") == DEAD {
        return;
    }
    let (Some(mut health), Some(cfg)) = (obj(player, "health"), obj(game, "config")) else {
        return;
    };
    player.set("life", &DEAD.to_variant());
    health.set("health", &0.0.to_variant());
    health.set("alive", &false.to_variant());
    player.set("died_at", &now(game).to_variant());
    let respawn = if flag(&cfg, "timed_respawn") {
        let delay = if override_of(game, 32) {
            game.call("respawn_delay_for", vslice![*player]).to::<f64>()
        } else {
            respawn_delay(game, player)
        };
        now(game) + delay
    } else {
        -1.
    };
    player.set("respawn_at", &respawn.to_variant());
    player.set("temp_health", &0.0.to_variant());
    cancel(game, player);
    drop_boxes(game, player);
    #[cfg(all(feature = "weapon", feature = "npc_ai_world"))]
    crate::zz_arms::drop_dead(game, player);
    #[cfg(not(all(feature = "weapon", feature = "npc_ai_world")))]
    if let Some(mut layer) = obj(game, "weapon_layer") {
        layer.call("drop_dead", vslice![player]);
    }
    let id = player.get("player_id");
    if let Some(mut pins) = obj(game, "pins") {
        crate::zz_pins::release(&mut pins, &id, "died");
    }
    for key in ["zz_down", "zz_pinned", "zz_limp", "zz_busy"] {
        modifier(player, key, false);
    }
    let tick = int(game, "_tick");
    if flag(game, "authoritative")
        && let Some(mut spec) = obj(game, "spectate")
    {
        let height = obj(game, "map").map_or(0., |map| crate::zz_asks::kill_height(&map)) + 8.;
        #[cfg(all(feature = "motor", feature = "players"))]
        crate::spectate::zz_died(
            &mut spec,
            &id,
            &by,
            why.to_string() == "fell",
            feet(player),
            height,
            tick,
        );
        #[cfg(not(all(feature = "motor", feature = "players")))]
        spec.call(
            "on_died",
            vslice![
                id,
                by,
                why.to_string() == "fell",
                feet(player),
                height,
                tick
            ],
        );
    }
    if let Some(mut progress) = obj(game, "progress") {
        super::progress::event(&mut progress, &id.to_variant(), 2);
    }
    if let Some(mut node) = obj(game, "match_node") {
        #[cfg(feature = "rank")]
        crate::match_tick::score::report(
            &mut node,
            GString::from(by.to_string().as_str()),
            id.stringify(),
            why.clone(),
            tick,
            false,
        );
        #[cfg(not(feature = "rank"))]
        node.call(
            "report_kill",
            vslice![by.to_string(), id.to_string(), why, tick],
        );
    }
    let death = super::deaths::player_reaction(game, player, damage.as_ref());
    player.set("death", &death);
    player.set(
        "death_weapon",
        &damage.map_or_else(|| StringName::default().to_variant(), |d| d.get("weapon_id")),
    );
    game.emit_signal("player_died", vslice![id, by, why]);
}

pub(crate) fn raise(
    game: &mut Obj,
    body: &mut Obj,
    config: &Obj,
    health: &mut Obj,
    fraction: f64,
    shield: Option<f64>,
) {
    body.set("life", &UP.to_variant());
    body.set("watching", &false.to_variant());
    body.set(
        "incaps",
        &(int(&config, "max_incaps") - 1).max(0).to_variant(),
    );
    body.set("died_at", &(-1f64).to_variant());
    body.set("respawn_at", &(-1f64).to_variant());
    body.set("temp_health", &0f64.to_variant());
    health.set("max_health", &class_health(game, body).to_variant());
    restore(health, fraction);
    if let Some(seconds) = shield {
        body.set("shield_until", &(now(game) + seconds).to_variant());
    }
    fit(body);
    #[cfg(feature = "weapon")]
    super::loot::equipment::equip(game, body, false);
    #[cfg(not(feature = "weapon"))]
    game.call("_equip", vslice![body, false]);
    let id = body.get("player_id");
    if let Some(mut spec) = obj(game, "spectate") {
        #[cfg(all(feature = "motor", feature = "players"))]
        crate::spectate::zz_spawned(&mut spec, &id);
        #[cfg(not(all(feature = "motor", feature = "players")))]
        spec.call("on_spawned", vslice![id]);
    }
}

pub(crate) fn defib(game: &mut Obj, body: &mut Obj, by: &mut Obj) {
    if int(body, "life") != DEAD {
        return;
    }
    let (Some(config), Some(mut health)) = (obj(game, "config"), obj(body, "health")) else {
        return;
    };
    if let Some(reason) = crate::zz_prop_carry::actions::defib_problem(game, by, body, &config) {
        game.emit_signal("refused", vslice![by.get("player_id"), reason]);
        return;
    }
    let at = now(game);
    let defibs = (int(by, "defibs") - 1).max(0).to_variant();
    by.set("defibs", &defibs);
    by.set(
        "defib_ready_at",
        &(at + num(&config, "defib_cooldown_seconds")).to_variant(),
    );
    raise(
        game,
        body,
        &config,
        &mut health,
        num(&config, "defib_revive_fraction"),
        Some(num(&config, "defib_invulnerable_seconds")),
    );
    let id = body.get("player_id");
    let revives_done = (int(by, "revives_done") + 1).to_variant();
    by.set("revives_done", &revives_done);
    let points_now = (int(by, "points") + 5).to_variant();
    by.set("points", &points_now);
    let user = by.get("player_id");
    if let Some(mut progress) = obj(game, "progress") {
        super::progress::event(&mut progress, &user, 1);
    }
    game.emit_signal("defibbed", vslice![id, user]);
    game.emit_signal(
        "notice",
        vslice![format!(
            "{} shocked {} back.",
            by.get("display_name"),
            body.get("display_name")
        )],
    );
}

pub(crate) fn rescue(game: &mut Obj, player: &mut Obj) -> bool {
    if override_of(game, 4) {
        return game.call("rescue", vslice![*player]).booleanize();
    }
    if int(player, "life") != DEAD || int(game, "phase") == 0 {
        return false;
    }
    let id = player.get("player_id");
    let buddy = if override_of(game, 64) {
        crate::zz_tick::as_obj(&game.call("_furthest_survivor", vslice![id]))
    } else {
        furthest(game, &id.to())
    };
    let (Some(buddy), Some(mut health), Some(cfg)) =
        (buddy, obj(player, "health"), obj(game, "config"))
    else {
        return false;
    };
    player.set("life", &UP.to_variant());
    player.set("watching", &false.to_variant());
    player.set("incaps", &0i64.to_variant());
    player.set("died_at", &(-1.0).to_variant());
    health.set("max_health", &class_health(game, player).to_variant());
    restore(&mut health, 0.5);
    player.set("temp_health", &0.0.to_variant());
    fit(player);
    let yaw = obj(&buddy, "controller")
        .and_then(|c| obj(&c, "state"))
        .map_or(0., |s| crate::fps_state::value::<f64>(&s, "yaw"));
    super::volume_contacts::warp_player(player, feet(&buddy) + Vector3::new(0.5, 0.2, 0.5), yaw);
    #[cfg(feature = "weapon")]
    super::loot::equipment::equip(game, player, false);
    #[cfg(not(feature = "weapon"))]
    game.call("_equip", vslice![player, false]);
    if let Some(mut spec) = obj(game, "spectate") {
        #[cfg(all(feature = "motor", feature = "players"))]
        crate::spectate::zz_spawned(&mut spec, &id);
        #[cfg(not(all(feature = "motor", feature = "players")))]
        spec.call("on_spawned", vslice![id]);
    }
    let protect = num(&cfg, "respawn_protect_seconds");
    if flag(&cfg, "timed_respawn") && protect > 0. {
        player.set("protected_until", &(now(game) + protect).to_variant());
        health.set("invulnerable", &true.to_variant());
    }
    player.set("respawn_at", &(-1.0).to_variant());
    game.emit_signal("player_rescued", vslice![id]);
    let message = format!("{} was rescued.", player.get("display_name"));
    game.emit_signal("notice", vslice![message]);
    true
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func(gd_self)]
    fn connect_life(this: Gd<Self>, game: Obj, player: Obj, mut health: Obj) {
        let args = varray![&game, &player];
        health.connect("died", &this.callable("zero_health").bindv(&args));
        health.connect("damaged", &this.callable("lost_health").bindv(&args));
    }

    #[func]
    fn lost_health(&self, damage: Obj, mut game: Obj, mut player: Obj) {
        damaged(&mut game, &mut player, &damage);
    }

    #[func]
    fn zero_health(&self, damage: Obj, mut game: Obj, mut player: Obj) {
        let why = dict(&damage, "context")
            .get("why")
            .and_then(|v| v.try_to().ok())
            .unwrap_or_else(|| StringName::from("zombie"));
        let by = blame(&mut game, &damage);
        let Some(cfg) = obj(&game, "config") else {
            return;
        };
        if int(&player, "life") == UP
            && int(&player, "incaps") < int(&cfg, "max_incaps")
            && why.to_string() != "fell"
        {
            down(&mut game, &mut player, &cfg, by, why);
        } else {
            die(&mut game, &mut player, by, why, Some(damage));
        }
    }

    /// Puts a standing player on the floor, whatever their health.
    #[func]
    fn go_down(&self, mut game: Obj, mut player: Obj, by: StringName, why: StringName) {
        if let Some(cfg) = obj(&game, "config") {
            down(&mut game, &mut player, &cfg, by, why);
        }
    }

    #[func]
    fn die(
        &self,
        mut game: Obj,
        mut player: Obj,
        by: StringName,
        why: StringName,
        damage: Option<Obj>,
    ) {
        let _entered = crate::stock::entered(&game, "_die");
        die(&mut game, &mut player, by, why, damage);
    }

    #[func]
    fn revive(&self, mut game: Obj, player: Option<Obj>, by: Option<Obj>) {
        let _entered = crate::stock::entered(&game, "_revive");
        if let Some(mut player) = player {
            revive(&mut game, &mut player, by);
        }
    }

    #[func]
    fn rescue(&self, mut game: Obj, player: Option<Obj>) -> bool {
        let _entered = crate::stock::entered(&game, "rescue");
        player.is_some_and(|mut player| rescue(&mut game, &mut player))
    }

    #[func]
    fn cancel_use(&self, mut game: Obj, mut player: Obj) {
        let _entered = crate::stock::entered(&game, "cancel_use");
        cancel(&mut game, &mut player);
    }

    #[func]
    fn furthest_survivor(&self, game: Obj, except: StringName) -> Option<Obj> {
        furthest(&game, &except)
    }

    #[func]
    fn class_health(&self, game: Obj, player: Obj) -> f64 {
        let max = obj(&game, "config").map_or(0., |c| num(&c, "max_health"));
        obj(&player, "class_def").map_or(max, |def| (max * num(&def, "max_health") / 100.).max(1.))
    }

    #[func]
    fn respawn_delay(&self, game: Obj, player: Obj) -> f64 {
        respawn_delay(&game, &player)
    }
}
