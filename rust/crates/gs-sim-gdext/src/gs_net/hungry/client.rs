//! Hungario's clock, per-tick commands, local spectator focus and frame presentation.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{BRIDGE, Obj, WORLD, body, flag, monster, monsters, num, obj, whole};
use crate::hunger::body::GSSimHungerBody;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{INode2D, InputEvent, Node2D, Time};
use godot::prelude::*;

static CLIENT: Stock = Stock::new(
    "hungry_client.gd",
    &[
        "_watched",
        "_local_player",
        "_sample",
        "_tick_offline",
        "_watch_mass",
        "_watched_centre",
    ],
);
static MONSTER: Stock = Stock::new("hungry_monster.gd", &["centre", "mass", "piece_count"]);
static PRESENT: Stock = Stock::new(
    "hungry_presentation.gd",
    &[
        "present",
        "on_split",
        "on_eject",
        "on_fruit_eaten",
        "on_food_eaten",
        "on_pickup",
    ],
);
static PLATFORM: Stock = Stock::new("gs_game_client.gd", &["is_shown"]);
static VOICE: Stock = Stock::new("hungry_voice.gd", &["handle_event"]);
thread_local! {
 static MEASURE:Gd<GSSimHungerBody> = GSSimHungerBody::new_gd();
}
pub(super) fn centre(monster: &Obj) -> Vector2 {
    if MONSTER.own(monster) & 1 != 0 {
        return monster.clone().call("centre", &[]).to();
    }
    MEASURE.with(|measure| measure.bind().centre(monster.get("pieces").to()))
}
pub(super) fn local(client: &Obj) -> i64 {
    if CLIENT.own(client) & 2 != 0 {
        return client.clone().call("_local_player", &[]).to();
    }
    obj(client, "bridge").map_or(1, |bridge| whole(&bridge, "local_player_id"))
}
fn living(monster: &Obj) -> bool {
    flag(monster, "alive")
}
pub(super) fn watched(client: &Obj) -> Option<Obj> {
    if CLIENT.own(client) & 1 != 0 {
        return client.clone().call("_watched", &[]).try_to().ok();
    }
    let mut world = obj(client, "world")?;
    let mine = monster(&world, local(client));
    if mine.as_ref().is_some_and(living) {
        return mine;
    }
    if let Some(killer) = monster(&world, whole(client, "_watching")).filter(living) {
        return Some(killer);
    }
    let first = if WORLD.own(&world) & 16 != 0 {
        world
            .call("leaderboard", vslice![1i64])
            .try_to::<AnyArray>()
            .ok()
            .and_then(|rows| rows.get(0))
    } else if let Some((_, mut native)) = body(&world) {
        let all = monsters(&world);
        let order = native.bind_mut().leaders(all.clone(), 1);
        order.get(0).and_then(|at| all.get(at as usize))
    } else {
        None
    };
    first.and_then(|v| v.try_to().ok()).filter(living).or(mine)
}
pub(super) fn source(owner: &Obj) -> Option<Obj> {
    let hook = owner.get("monster_source").try_to::<Callable>().ok()?;
    let client = obj(owner, "_client");
    if let Some(client) = client.filter(|client| {
        hook.object().is_some_and(|host| &host == client) && CLIENT.extends(client)
    }) {
        return watched(&client);
    }
    if hook.is_valid() {
        return hook.call(&[]).try_to().ok();
    }
    None
}
fn sample(client: &mut Obj, delta: f64) -> Option<Obj> {
    if CLIENT.own(client) & 4 != 0 {
        return client.call("_sample", vslice![delta]).try_to().ok();
    }
    let command = super::input::sample(&obj(client, "sampler")?, delta)?;
    let buttons = whole(&command, "buttons");
    if buttons & 24 != 0 {
        let now = Time::singleton().get_ticks_msec() as i64;
        crate::any_dict::edit(client.get("_asked_at").to(), |asked| {
            for bit in [8i64, 16] {
                if buttons & bit != 0 {
                    asked.set(bit, now);
                }
            }
        });
    }
    Some(command)
}
fn offline(client: &mut Obj) {
    if CLIENT.own(client) & 8 != 0 {
        client.call("_tick_offline", vslice![0.0f64]);
        return;
    }
    let Some(mut platform) = obj(client, "platform") else {
        return;
    };
    let shown = if PLATFORM.extends(&platform) && PLATFORM.own(&platform) == 0 {
        obj(&platform, "gate").is_none_or(|gate| whole(&gate, "_state") == 2)
    } else {
        platform.call("is_shown", &[]).booleanize()
    };
    if !shown {
        return;
    }
    let Some(mut world) = obj(client, "world") else {
        return;
    };
    let tick = whole(client, "_tick") + 1;
    client.set("_tick", &tick.to_variant());
    let Some(command) = sample(client, 0.) else {
        return;
    };
    let mut commands = VarDictionary::new();
    commands.set(1i64, &command);
    let bots = client.get("_bot_commands").to::<AnyDictionary>();
    if !bots.is_empty() {
        drive(client, &world, &bots, tick);
        for (id, bot) in bots.iter_shared() {
            commands.set(&id, &bot);
        }
    }
    if WORLD.extends(&world) && WORLD.own(&world) & 1 == 0 {
        super::world::tick(&mut world, commands.upcast_any_dictionary());
    } else {
        world.call("tick", vslice![commands]);
    }
}
fn drive(client: &Obj, world: &Obj, bots: &AnyDictionary, tick: i64) {
    let Some(arena) = obj(world, "arena") else {
        return;
    };
    let Some(grid) = super::world::grid(world) else {
        return;
    };
    let Some(rules) = obj(world, "tunables").and_then(|tunables| obj(&tunables, "mass_rules"))
    else {
        return;
    };
    let Some(profile) = obj(client, "_bot_skill").and_then(|skill| obj(&skill, "profile")) else {
        return;
    };
    let Some(usual) = obj(client, "_bot_medium") else {
        return;
    };
    static RULES: Stock = Stock::new("gs_2d_mass_rules.gd", &["can_split"]);
    let asks = RULES.own(&rules) != 0;
    let mut batch = crate::hunger_bot::GSSimHungerBot::new_gd();
    let row = batch.bind().rules(
        rules,
        profile,
        usual,
        PackedFloat64Array::from(&[900., 180., 3.2, 700., 1.15, 3., 1200., 8., 1.][..]),
        asks,
    );
    batch.bind_mut().drive(
        grid,
        world.get("_monsters").to(),
        world.get("_pieces").to(),
        bots.clone(),
        arena.get("bounds").to(),
        tick,
        row,
    );
    if asks && let Some(mut script) = obj(client, "_bot_script") {
        script.call("_on_split_asked", vslice![*world, *bots]);
    }
}
fn physics(client: &mut Obj, delta: f64) {
    if obj(client, "world").is_none() {
        return;
    }
    if flag(client, "_offline") {
        offline(client);
        return;
    }
    let Some(net) = obj(client, "net").filter(crate::net_frame::running) else {
        return;
    };
    let Some(clock) = obj(&net, "clock") else {
        return;
    };
    let ticks = crate::net_clock_frame::advance(&clock, delta);
    let Some(mut bridge) = obj(client, "bridge") else {
        return;
    };
    for i in 0..ticks {
        if !crate::net_clock_frame::synced(&clock) {
            continue;
        }
        let tick = crate::net_clock_frame::input_tick(&clock) - (ticks - 1 - i);
        let command = sample(client, delta);
        if BRIDGE.extends(&bridge) && BRIDGE.own(&bridge) & 256 == 0 {
            super::client_tick(bridge.clone(), tick, command);
        } else {
            bridge.call("client_tick", vslice![tick, command]);
        }
    }
}
fn asked(client: &Obj, bit: i64) -> bool {
    client
        .get("_asked_at")
        .to::<AnyDictionary>()
        .get(bit)
        .is_some_and(|at| Time::singleton().get_ticks_msec() as i64 - at.to::<i64>() <= 750)
}
fn mass(client: &mut Obj) {
    if CLIENT.own(client) & 16 != 0 {
        client.call("_watch_mass", &[]);
        return;
    }
    if obj(client, "sound").is_none() {
        return;
    }
    let Some(monster) = obj(client, "world")
        .and_then(|world| monster(&world, local(client)))
        .filter(living)
    else {
        for field in ["_last_mass", "_last_pieces", "_last_carried"] {
            client.set(field, &0i64.to_variant());
        }
        return;
    };
    let pieces = monster.get("pieces").to::<AnyArray>();
    let count = if MONSTER.own(&monster) & 4 == 0 {
        pieces.len() as i64
    } else {
        monster.clone().call("piece_count", &[]).to()
    };
    let mass = if MONSTER.own(&monster) & 2 == 0 {
        MEASURE.with(|measure| measure.bind().mass(pieces))
    } else {
        monster.clone().call("mass", &[]).to()
    };
    let carried = crate::net_glue::len(&monster.get("carried"));
    let previous = num(client, "_last_mass");
    let added = count > whole(client, "_last_pieces");
    let pickup = carried > whole(client, "_last_carried");
    client.set("_last_mass", &mass.to_variant());
    client.set("_last_pieces", &count.to_variant());
    client.set("_last_carried", &carried.to_variant());
    if previous <= 0. {
        return;
    }
    let Some(mut presentation) = obj(client, "presentation") else {
        return;
    };
    let gained = mass - previous;
    if added && asked(client, 8) {
        super::cues::sound(&mut presentation, "on_split", "split");
    } else if !added && gained <= -19.2 && asked(client, 16) {
        super::cues::sound(&mut presentation, "on_eject", "eject");
    }
    if !added && gained >= 0.5 {
        let at = centre(&monster);
        if gained >= 72. {
            presentation.call("on_fruit_eaten", vslice![at]);
        } else {
            let tier = [0.58, 0.84, 0.96]
                .iter()
                .filter(|cut| gained / 30. >= **cut)
                .count() as i64;
            presentation.call("on_food_eaten", vslice![at, tier]);
        }
    }
    if pickup {
        super::cues::sound(&mut presentation, "on_pickup", "pickup");
    }
}
fn frame(client: &mut Obj, delta: f64) {
    let net = obj(client, "net").filter(crate::net_frame::running);
    if let Some(mut net) = net.clone() {
        crate::net_frame::interpolate_frame(&mut net);
    }
    let offline = flag(client, "_offline");
    let clock = net.filter(|_| !offline).and_then(|net| obj(&net, "clock"));
    if let Some(mut renderer) = obj(client, "renderer") {
        renderer.set("render_clock", &clock.to_variant());
        renderer.set("all_simulated_here", &offline.to_variant());
    }
    if let Some(mut camera) = obj(client, "camera") {
        camera.set("render_clock", &clock.to_variant());
    }
    mass(client);
    if let Some(mut presentation) = obj(client, "presentation") {
        let at = if CLIENT.own(client) & 32 != 0 {
            client.call("_watched_centre", &[]).to()
        } else {
            watched(client).as_ref().map_or(Vector2::ZERO, centre)
        };
        if PRESENT.extends(&presentation) && PRESENT.own(&presentation) & 1 == 0 {
            super::cues::present(&presentation, delta, at);
        } else {
            presentation.call("present", vslice![delta, at]);
        }
    }
    let elapsed = num(client, "_board_accum") + delta;
    if elapsed < 0.5 {
        client.set("_board_accum", &elapsed.to_variant());
        return;
    }
    client.set("_board_accum", &0.0f64.to_variant());
    if let Some(mut hud) = obj(client, "hud") {
        hud.call("refresh_leaderboard", &[]);
    }
    if let Some(mut board) = obj(client, "platform").and_then(|platform| obj(&platform, "board"))
        && board.call("is_open", &[]).booleanize()
    {
        board.call("redraw", &[]);
    }
}
#[derive(GodotClass)]
#[class(base=Node2D,init)]
pub struct GSSimHungryClientNode {
    base: Base<Node2D>,
}
#[godot_api]
impl INode2D for GSSimHungryClientNode {
    fn physics_process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        physics(&mut host, delta);
    }
    fn process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        frame(&mut host, delta);
    }
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let host = self.to_gd();
        let _free = self.base_mut();
        let Some(mut voice) = obj(&host.clone().upcast(), "voice") else {
            return;
        };
        let handled = if VOICE.extends(&voice) && VOICE.own(&voice) == 0 {
            if !event.is_class("InputEventKey")
                || event.is_echo()
                || !event.is_action("gs_voice_talk")
            {
                return;
            }
            crate::voice_port::game::talking(&mut voice, event.is_pressed());
            true
        } else {
            voice.call("handle_event", vslice![event]).booleanize()
        };
        if handled && let Some(mut viewport) = host.get_viewport() {
            viewport.set_input_as_handled();
        }
    }
}
#[godot_api]
impl GSSimHungryClientNode {
    #[func(gd_self)]
    fn _local_player(this: Gd<Self>) -> i64 {
        let _entered = crate::stock::entered(&this, "_local_player");
        local(&this.upcast())
    }
    #[func(gd_self)]
    fn _watched(this: Gd<Self>) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_watched");
        watched(&this.upcast())
    }
    #[func(gd_self)]
    fn _sample(this: Gd<Self>, #[opt(default = 0.)] delta: f64) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_sample");
        sample(&mut this.upcast(), delta)
    }
    #[func(gd_self)]
    fn _watch_mass(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_watch_mass");
        mass(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _tick_offline(this: Gd<Self>, _delta: f64) {
        let _entered = crate::stock::entered(&this, "_tick_offline");
        offline(&mut this.upcast());
    }
}
