//! FC's network and local kill events share the body fall, voice and final killcam record.
use super::{GSSimFcRecoil, local};
use crate::any_dict::AnyPush as _;
mod award;
pub(crate) mod body;
mod feed;
use crate::fc_tick::{global, path, who};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{Node, Time};
use godot::prelude::*;

type Obj = Gd<Object>;

#[godot_api(secondary)]
impl GSSimFcRecoil {
    #[func]
    pub(crate) fn kill(&self, info: VarDictionary, mut client: Obj) {
        let (Some(mut game), Some(mut hud)) = (obj(&client, "game"), obj(&client, "hud")) else {
            return;
        };
        let killer_id = info.at("killer_id").to::<i64>();
        let victim_id = info.at("victim_id").to::<i64>();
        let weapon = info.at("weapon").stringify();
        let headshot = info.at("headshot").booleanize();
        let killer = who::player_of(&mut game, killer_id);
        let victim = who::player_of(&mut game, victim_id);
        let killer_name = name(killer.as_ref(), "the world");
        let victim_name = name(victim.as_ref(), "?");
        record(&client, killer_id, victim_id, &weapon, headshot);
        self.warm(&client, killer_id, victim_id);
        if let Some(mut entry) = entry() {
            let key = if killer_id == 0 {
                GString::new()
            } else {
                GString::from(&killer_id.to_string())
            };
            entry.set("killer_key", &key.to_variant());
            entry.set(
                "victim_key",
                &GString::from(&victim_id.to_string()).to_variant(),
            );
            entry.set("cause", &StringName::from(&weapon).to_variant());
            entry.set("headshot", &headshot.to_variant());
            entry.set("killer_name", &killer_name.to_variant());
            entry.set("victim_name", &victim_name.to_variant());
            feed::show(&mut hud, entry);
        }
        let own = obj(&client, "player").map_or(0, |p| p.get("player_id").to::<i64>());
        feed::note(&mut hud, &info, own, killer_name);
        if let Some(victim) = victim
            && let Some(death) = unpack(&info)
        {
            let critical = info.get("critical").is_some_and(|v| v.booleanize());
            fall(
                &mut client,
                victim,
                killer,
                killer_id,
                victim_id,
                critical,
                death,
            );
        }
    }

    #[func]
    pub(crate) fn solo_kill(&self, entry: Obj, mut client: Obj) {
        let Some(mut game) = obj(&client, "game") else {
            return;
        };
        let Ok(victim_id) = entry
            .get("victim_key")
            .stringify()
            .to_string()
            .parse::<i64>()
        else {
            return;
        };
        let id = entry
            .get("killer_key")
            .stringify()
            .to_string()
            .parse::<i64>()
            .ok();
        let killer_id = id.unwrap_or_default();
        let weapon = entry.get("cause").stringify();
        let killer = who::player_of(&mut game, killer_id);
        if id.is_some() {
            record(
                &client,
                killer_id,
                victim_id,
                &weapon,
                entry.get("headshot").booleanize(),
            );
            self.warm(&client, killer_id, victim_id);
            if let Some(mut solo) = obj(&client, "solo_killview") {
                let info = vdict! {"killer"=>&name(killer.as_ref(),""),"weapon"=>&weapon};
                note(&mut solo, &mut game, killer_id, victim_id, info);
            }
        }
        let Some(victim) = who::player_of(&mut game, victim_id) else {
            return;
        };
        let death = entry
            .get_meta_ex("death")
            .default(&Variant::nil())
            .done()
            .try_to::<Obj>()
            .ok()
            .or_else(blank);
        let critical = entry
            .get_meta_ex("critical")
            .default(&false.to_variant())
            .done()
            .booleanize();
        if let Some(death) = death {
            fall(
                &mut client,
                victim,
                killer,
                killer_id,
                victim_id,
                critical,
                death,
            );
        }
    }

    fn warm(&self, client: &Obj, killer: i64, victim: i64) {
        if killer == 0
            || !obj(client, "player").is_some_and(|p| p.get("player_id").to::<i64>() == victim)
        {
            return;
        }
        let Ok(node) = client.clone().try_cast::<Node>() else {
            return;
        };
        let Some(screen) = node
            .get_node_or_null("KillViewScreen")
            .filter(|s| s.has_method("prepare_killer_arms"))
        else {
            return;
        };
        if let Some(mut timer) = node
            .get_tree_or_null()
            .map(|mut tree| tree.create_timer(0.25))
        {
            let callback = screen
                .callable("prepare_killer_arms")
                .bindv(&varray![killer]);
            timer.connect("timeout", &callback);
        }
    }

    #[func]
    fn draw_fall(
        mut client: Obj,
        victim: Option<Obj>,
        killer: Option<Obj>,
        killer_id: i64,
        victim_id: i64,
        critical: bool,
        death: Obj,
    ) {
        if let Some(victim) = victim {
            fall(
                &mut client,
                victim,
                killer,
                killer_id,
                victim_id,
                critical,
                death,
            );
        }
    }

    #[func]
    fn ragdoll_sound(&self, id: StringName, at: Vector3, volume: f64, client: Obj) {
        if let Some(view) = obj(&client, "presentation") {
            positional(&view, id, at, volume.clamp(0.3, 1.0), 1.0);
        }
    }
}

fn name(player: Option<&Obj>, fallback: &str) -> GString {
    player.map_or_else(
        || GString::from(fallback),
        |p| p.get("display_name").stringify(),
    )
}

fn entry() -> Option<Obj> {
    let feed = global("GSKillFeed")?
        .try_cast::<godot::classes::Script>()
        .ok()?;
    let mut class = feed
        .get_script_constant_map()
        .get("Entry")?
        .try_to::<Obj>()
        .ok()?;
    class.call("new", &[]).try_to().ok()
}

fn blank() -> Option<Obj> {
    global("GSPlayerDeath")?.call("new", &[]).try_to().ok()
}

fn unpack(info: &VarDictionary) -> Option<Obj> {
    let mut death = blank()?;
    if let Some(name) = info
        .get("death_reaction")
        .map(|v| v.stringify())
        .filter(|n| !n.is_empty())
    {
        death.set("reaction", &StringName::from(&name).to_variant());
    }
    for (src, dest) in [
        ("death_seed", "roll_seed"),
        ("death_damage", "damage"),
        ("headshot", "headshot"),
        ("death_parts", "parts"),
    ] {
        if let Some(value) = info.get(src) {
            death.set(dest, &value);
        }
    }
    if let Some(direction) = info
        .get("death_dir")
        .and_then(|v| v.try_to::<Vector3>().ok())
    {
        death.set("direction", &direction.to_variant());
    }
    Some(death)
}

fn record(client: &Obj, killer: i64, victim: i64, weapon: &GString, headshot: bool) {
    let Some(mut host) = obj(client, "killcam") else {
        return;
    };
    static HOST: Stock = Stock::new("gs_killcam_host.gd", &["note_kill"]);
    if !HOST.extends(&host) || HOST.own(&host) != 0 {
        host.call("note_kill", vslice![killer, victim, *weapon, headshot]);
        return;
    }
    let Some(mut ring) = path(&host, &["buffer", "_ring"])
        .and_then(|r| r.try_cast::<crate::killcam_stage::GSSimKillcamRing>().ok())
    else {
        return;
    };
    let at = host
        .get("now_fn")
        .try_to::<Callable>()
        .ok()
        .map_or(0.0, |f| f.call(&[]).to::<f64>());
    ring.bind_mut().note(
        at,
        StringName::from("kill"),
        vdict! {"killer"=>killer,"victim"=>victim,"weapon"=>weapon,"headshot"=>headshot},
    );
}

fn note(solo: &mut Obj, game: &mut Obj, killer: i64, victim: i64, info: VarDictionary) {
    static SOLO: Stock = Stock::new("gs_killview_solo.gd", &["note_kill"]);
    static RING: Stock = Stock::new("gs_killview_ring.gd", &["note_kill"]);
    let ring = path(solo, &["server", "ring"]);
    if !SOLO.extends(solo)
        || SOLO.own(solo) != 0
        || ring
            .as_ref()
            .is_none_or(|r| !RING.extends(r) || RING.own(r) != 0)
    {
        solo.call("note_kill", vslice![killer, victim, info]);
        return;
    }
    let Some(ring) = ring else { return };
    if killer == victim
        || !obj(&ring, "rules").is_some_and(|r| r.get("enabled").booleanize())
        || !ring
            .get("_tracks")
            .to::<VarDictionary>()
            .contains_key(killer)
    {
        return;
    }
    let Some(server) = obj(solo, "server") else {
        return;
    };
    let at = who::tick(game) as f64 / num(&server, "tick_rate");
    ring.get("_pending")
        .to::<godot::builtin::AnyArray>()
        .push(&vdict! {"killer"=>killer,"victim"=>victim,"time"=>at,"info"=>&info}.to_variant());
}

pub(super) fn positional(view: &Obj, id: StringName, at: Vector3, volume: f64, pitch: f64) {
    let Some(mut audio) = obj(view, "audio") else {
        return;
    };
    #[cfg(feature = "audio")]
    if let Ok(node) = audio.clone().try_cast::<Node>()
        && let Some(desk) = crate::shot_player::desk_of(&node)
    {
        desk.bind().play_at(&id, at, volume, pitch);
        return;
    }
    audio.call("play_at", vslice![id, at, volume, pitch]);
}

fn fall(
    client: &mut Obj,
    mut victim: Obj,
    killer: Option<Obj>,
    killer_id: i64,
    victim_id: i64,
    critical: bool,
    mut death: Obj,
) {
    let Some(mut game) = obj(client, "game") else {
        return;
    };
    let player = obj(client, "player");
    let own = player.as_ref() == Some(&victim);
    let at = victim.get("global_position").to::<Vector3>();
    let mut away = killer.map_or(Vector3::ZERO, |p| {
        at - p.get("global_position").to::<Vector3>()
    });
    away.y = 0.0;
    let head = death.get("headshot").booleanize();
    let view = obj(client, "presentation");
    if own {
        if let Some(mut eyes) = obj(client, "_death_eyes") {
            crate::death_eyes::anchor::stop(&mut eyes);
            client.set("_death_eyes", &Variant::nil());
            if let Some(mut hud) = obj(client, "hud") {
                hud.set("blood_dead", &0.0.to_variant());
            }
        }
        if head && let Some(view) = &view {
            local::sound(view, "helmet_headshot", 1.0, 1.0);
        }
    }
    let camera = player.and_then(|p| obj(&p, "camera"));
    let eyes = own
        && camera.is_some()
        && obj(&game, "hurt_rules").is_some_and(|r| r.get("death_eyes").booleanize());
    let mut look = if eyes {
        global("res://game/fc_death_eyes.gd")
            .and_then(|mut class| class.call("new", &[]).try_to::<Obj>().ok())
    } else {
        None
    };
    if let Some(look) = &mut look {
        crate::death_eyes::anchor::ready(look, &mut victim);
    }
    let rules = break_rules(&mut game);
    let seed = victim_id.wrapping_mul(7919).wrapping_add(killer_id);
    let broke = body::break_body(
        &mut victim,
        rules,
        away,
        seed,
        critical,
        death.get("parts").to(),
    );
    if death.get("direction").to::<Vector3>() == Vector3::ZERO && away != Vector3::ZERO {
        death.set("direction", &away.normalized().to_variant());
    }
    victim.set_meta("last_death", &death.to_variant());
    let drop_prop = !dropped(&mut game);
    let fell = body::fall_body(&mut victim, client.get("ragdolls"), &death, drop_prop);
    if let Some(view) = &view {
        let reaction = death.get("reaction").to::<StringName>();
        let id = if head || reaction == "crumple" || reaction == "headshot_launch" {
            "death_short"
        } else if reaction == "power_launch" {
            "death_long"
        } else {
            "death_mid"
        };
        positional(view, StringName::from(id), at + Vector3::UP * 1.5, 1.0, 0.9);
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    client.set("_last_kill_ms", &now.to_variant());
    let spectate = obj(client, "FcSpectate");
    if let Some(mut buffer) = path(client, &["killcam", "buffer"]) {
        let seconds = spectate.as_ref().map_or(0.0, |s| num(s, "finalkill_delay"));
        buffer.set("window_seconds", &(seconds + 5.0).max(8.0).to_variant());
    }
    if own {
        client.set("_died_at_ms", &now.to_variant());
    }
    if let Some(mut look) = look {
        let duration = (spectate.map_or(0.0, |s| num(&s, "killview_delay")) + 0.25).max(1.0);
        if crate::death_eyes::anchor::start(
            &mut look,
            camera.and_then(|v| v.try_cast().ok()),
            broke.try_to().ok(),
            fell.try_to().ok(),
            duration,
            head,
        ) {
            client.set("_death_eyes", &look.to_variant());
        }
    }
}

fn break_rules(game: &mut Obj) -> Variant {
    static GAME: Stock = Stock::new("fc_game.gd", &["break_rules", "rule"]);
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return game.call("break_rules", &[]);
    }
    let Some(mut rules) = global("res://addons/gs_player_char/core/gs_player_break_rules.gd")
        .and_then(|mut class| class.call("new", &[]).try_to::<Obj>().ok())
    else {
        return Variant::nil();
    };
    let values = game.get("movement_rules").to::<VarDictionary>();
    let number = |key: &str, default: f64| {
        values
            .get(key)
            .map_or(default, |v| crate::game_frame::float(&v))
    };
    rules.set(
        "mode",
        &(number("break_mode", 1.) as i64).clamp(0, 2).to_variant(),
    );
    rules.set(
        "limbs",
        &(number("break_limbs", 1.) as i64).max(1).to_variant(),
    );
    rules.set(
        "criticals_only",
        &(number("break_criticals_only", 0.) != 0.).to_variant(),
    );
    rules.set("min_power", &number("break_min_power", 0.6).to_variant());
    rules.to_variant()
}
fn dropped(game: &mut Obj) -> bool {
    static GAME: Stock = Stock::new(
        "fc_game_state.gd",
        &["drops_weapon_on_death", "weapon_drops_allowed"],
    );
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return game.call("drops_weapon_on_death", &[]).booleanize();
    }
    !game.get("weapon_drops").is_nil()
        && crate::fc_tick::input::drops_allowed(game)
        && obj(game, "weapon_drop_rules").is_some_and(|rules| rules.get("on_death").booleanize())
}
