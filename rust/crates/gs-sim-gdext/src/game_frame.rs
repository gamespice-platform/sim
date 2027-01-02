//! `GSSimGameFrame`: what GameSpice Game's own nodes do every frame or tick, whole in one call each. The state stays the
//! scripts' fields, and a script method runs only when something changed, fell due or is overridden.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::{Camera3D, Engine, INode, Input, InputMap, Node, Time};
use godot::global::Key;
#[path = "gs_net/game_runtime/pointer.rs"]
pub(crate) mod pointer;
#[cfg(feature = "audio")]
mod slides;
use godot::prelude::*;

use crate::any_dict::Opt;
use crate::game_fit::GSSimScreenFit;
use crate::hit_flinch::GSSimHitFlinch;
use crate::npc_lod_dials::GSSimNpcLodDials;
use crate::stock::Stock;

type Obj = Gd<Object>;

/// Whether `rows` (`gs_fps_roster_rows.gd`) can take the tick: the stock check with no script run, a class's own asked.
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "hull_view"
))]
#[allow(unused_imports)]
pub(crate) use crate::roster_lanes::stock_rows::ready as rows_ready;
#[cfg(not(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "hull_view"
)))]
#[allow(dead_code)]
pub(crate) fn rows_ready(rows: &Gd<Object>) -> bool {
    rows.clone().call("ready", &[]).booleanize()
}

static MODULE: Stock = Stock::new("gs_game_module.gd", &["_can_tick", "_game_tick"]);
const CAN_TICK: u32 = 1;
const GAME_TICK: u32 = 2;
static CLIENT: Stock = Stock::new(
    "gs_game_client.gd",
    &[
        "is_input_blocked",
        "is_shown",
        "is_menu_open",
        "_chat_typing",
        "_busy",
        "is_in_live_game",
    ],
);
const BLOCKED: u32 = 1;
const SHOWN: u32 = 2;
const MENU_OPEN: u32 = 4;
const TYPING: u32 = 8;
const BUSY: u32 = 16;
const LIVE: u32 = 32;
static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open"]);
static CHAT: Stock = Stock::new(
    "gs_game_chat_client.gd",
    &["is_typing", "_talk", "_send_voice_frame", "_on_voice"],
);
static LINK: Stock = Stock::new("gs_client_link_state.gd", &["is_connected_to_server"]);
static SEALED: Stock = Stock::new("gs_net_message_registry.gd", &["is_sealed"]);
/// Whether the client's load gate is open (or it has none), so the world is on the screen.
pub(crate) fn shown(client: &Obj) -> bool {
    obj(client, "gate").is_none_or(|mut gate| {
        if GATE.extends(&gate) && GATE.own(&gate) == 0 {
            int(&gate, "_state") == 2
        } else {
            told(&mut gate, "is_open")
        }
    })
}
fn chat_typing(chat: &Obj) -> bool {
    if CHAT.own(chat) & 1 != 0 {
        return told(&mut chat.clone(), "is_typing");
    }
    let Some(mut window) = obj(chat, "window") else {
        return false;
    };
    static WINDOW: Stock = Stock::new("gs_chat_window.gd", &["is_open"]);
    if WINDOW.extends(&window) && WINDOW.own(&window) == 0 {
        return flag(&window, "_open");
    }
    told(&mut window, "is_open")
}
static FEEL: Stock = Stock::new("gs_game_combat_feel.gd", &["drive"]);
static LOD: Stock = Stock::new("gs_game_npc_lod.gd", &["follow"]);

static SERVER: Stock = Stock::new(
    "gs_server_config.gd",
    &["net_snapshot_workers", "npc_workers", "resolved_workers"],
);

/// GameSpice Voice's push-to-talk action, when the game declared it.
const TALK_ACTION: &str = "gs_voice_talk";
/// `gs_game_sim_server.gd`: seconds alone before a hosted server ends, after a player and before the first.
const GONE_SEC: f64 = 5.0;
const NEVER_SEC: f64 = 120.0;
/// `gs_game_avatar_loadouts.gd`: seconds between two looks for a moved relay.
const MOVED_CHECK_SEC: f64 = 0.25;
/// `gs_game_avatar_action_client.gd`: seconds between two tries of what is not worn yet.
const WEAR_RETRY_SEC: f64 = 1.0;

pub(crate) fn obj(of: &Obj, name: &str) -> Option<Obj> {
    held(&of.get(name))
}
fn held(value: &Variant) -> Option<Obj> {
    let held = value.try_to::<Option<Obj>>().ok().flatten();
    held.filter(|o| o.is_instance_valid())
}
fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}
pub(crate) fn float(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to::<i64>().unwrap_or_default() as f64)
}
pub(crate) fn num(of: &Obj, name: &str) -> f64 {
    float(&of.get(name))
}
fn int(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to_relaxed::<i64>().unwrap_or_default()
}
fn put(of: &mut Obj, name: &str, value: f64) {
    of.set(name, &value.to_variant());
}
/// A hook's answer; None when the game set none.
fn asked(of: &Obj, name: &str) -> Option<Variant> {
    let asks = of.get(name).try_to::<Callable>().ok()?;
    asks.is_valid().then(|| asks.call(&[]))
}
fn told(of: &mut Obj, method: &str) -> bool {
    of.call(method, &[]).booleanize()
}

/// What a server config's worker counts are made of, and for whom: the counts are asked again only when this moved.
#[derive(PartialEq, Clone, Copy)]
pub(crate) struct Workers {
    of: InstanceId,
    to: InstanceId,
    on: bool,
    count: i64,
    most: i64,
}

impl Workers {
    /// [param switch] is the config's `threads_*` flag for this use.
    pub(crate) fn read(config: &Obj, to: &Obj, switch: &str) -> Self {
        Self {
            of: config.instance_id(),
            to: to.instance_id(),
            on: flag(config, switch),
            count: int(config, "worker_threads"),
            most: int(config, "worker_threads_auto_max"),
        }
    }

    /// Whether [param was] still holds. Never for a config class with worker counts of its own.
    pub(crate) fn stands(self, was: Option<Self>, config: &Obj) -> bool {
        was == Some(self) && SERVER.own(config) == 0
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimGameFrame {
    /// The server worker settings a module's net config last followed.
    workers: Option<Workers>,
}

#[godot_api]
impl GSSimGameFrame {
    /// One authoritative tick of [param module], a `GSGameModule`: the loading seats, the tick counter, the worker counts,
    /// the NPC dials, the net bridge, then the game's own `_game_tick`.
    #[func(gd_self)]
    fn module(mut this: Gd<Self>, mut module: Obj, delta: f64) {
        crate::calls::hit("GSSimGameFrame.module");
        if !flag(&module, "loaded") || Engine::singleton().is_editor_hint() {
            return;
        }
        // Before the tick gate: a timeout is wall-clock.
        if let Some(roster) = obj(&module, "roster") {
            Self::seats(roster);
        }
        let own = MODULE.own(&module);
        #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
        if !crate::gs_net::hungry::module::can_tick(&module) {
            return;
        }
        if own & CAN_TICK != 0 && !told(&mut module, "_can_tick") {
            return;
        }
        let tick = (int(&module, "tick") + 1).to_variant();
        module.set("tick", &tick);

        // The cvars are live; the game's own net config is left alone.
        let server = obj(&module, "server").and_then(|server| obj(&server, "config"));
        let net = obj(&module, "net").and_then(|net| obj(&net, "config"));
        if let (Some(server), Some(net)) = (server, net) {
            let now = Workers::read(&server, &net, "threads_net");
            let was = this.bind().workers;
            if !now.stands(was, &server) {
                this.bind_mut().workers = Some(now);
                module.call("_follow_server_threads", &[]);
            }
        }
        if let Some(mut lod) = obj(&module, "npc_lod") {
            let dials = lod.get("_dials").try_to::<Option<Gd<GSSimNpcLodDials>>>();
            match dials.ok().flatten() {
                Some(dials) if LOD.extends(&lod) && LOD.own(&lod) == 0 => {
                    GSSimNpcLodDials::follow(dials, lod, delta);
                }
                _ => {
                    lod.call("follow", &[delta.to_variant()]);
                }
            }
        }
        if let Some(mut bridge) = obj(&module, "bridge")
            && bridge.has_method("server_tick")
        {
            #[cfg(all(
                feature = "course",
                feature = "hazards",
                feature = "net_bits",
                feature = "snapshot",
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            let handled = crate::wipeout::net::server_tick(&mut bridge, tick.to::<i64>());
            #[cfg(not(all(
                feature = "course",
                feature = "hazards",
                feature = "net_bits",
                feature = "snapshot",
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present",
                feature = "net_pack",
                feature = "weapon_net"
            )))]
            let handled = false;
            #[cfg(all(
                feature = "net_core",
                feature = "net_bits",
                feature = "snapshot",
                feature = "coin_grab"
            ))]
            let handled = handled || crate::gs_net::template::server(&bridge, tick.to::<i64>());
            #[cfg(feature = "net_bits")]
            let handled =
                handled || crate::zz_ticks::net::server_tick(&mut bridge, tick.to::<i64>());
            #[cfg(all(feature = "playlot", feature = "net_bits"))]
            let handled = handled || crate::gs_net::playlot::server_tick(&bridge, tick.to::<i64>());
            #[cfg(all(feature = "airdrift", feature = "net_bits"))]
            let handled =
                handled || crate::gs_net::airdrift::server_tick(&bridge, tick.to::<i64>());
            #[cfg(all(feature = "net_core", feature = "net_bits"))]
            let handled = handled || {
                static DELIVERY: Stock = Stock::new("dd_net_bridge.gd", &["server_tick"]);
                let stock = DELIVERY.extends(&bridge) && DELIVERY.own(&bridge) == 0;
                if stock {
                    crate::delivery::net::server_tick(&mut bridge, tick.to::<i64>());
                }
                stock
            };
            #[cfg(all(feature = "net_bits", feature = "hunger", feature = "motor2d"))]
            let handled = handled || crate::gs_net::hungry::server_tick(&bridge, tick.to::<i64>());
            #[cfg(all(feature = "seek", feature = "brain", feature = "net_bits"))]
            let handled =
                handled || crate::gs_net::prop_hunt::server_tick(&bridge, tick.to::<i64>());
            #[cfg(all(
                feature = "brain",
                feature = "decks",
                feature = "motor",
                feature = "volumes",
                feature = "players",
                feature = "weapon",
                feature = "killview",
                feature = "events",
                feature = "present",
                feature = "hull_view",
                feature = "rank",
                feature = "doors",
                feature = "crowd",
                feature = "net_core",
                feature = "net_bits",
                feature = "snapshot",
                feature = "net_pack",
                feature = "weapon_net",
                feature = "interp"
            ))]
            let handled = handled || crate::smash::net::server_tick(&mut bridge, tick.to::<i64>());
            #[cfg(all(
                feature = "deathrun",
                feature = "doors",
                feature = "crowd",
                feature = "net_bits"
            ))]
            let handled =
                handled || crate::hide_seek_port::net::server_tick(&bridge, tick.to::<i64>());
            #[cfg(all(
                feature = "brain",
                feature = "doors",
                feature = "crowd",
                feature = "net_bits"
            ))]
            let handled = handled || crate::murder::net::server_tick(&bridge, tick.to::<i64>());
            #[cfg(all(feature = "witches", feature = "net_bits", feature = "net_core"))]
            let handled = handled || crate::lm_port::net::server(&bridge, tick.to::<i64>());
            #[cfg(all(
                feature = "buses",
                feature = "vehicle",
                feature = "playlot",
                feature = "motor",
                feature = "volumes",
                feature = "events",
                feature = "players",
                feature = "weapon",
                feature = "present",
                feature = "killview",
                feature = "hull_view",
                feature = "rank",
                feature = "net_bits",
                feature = "net_core",
                feature = "snapshot",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            let handled = handled || crate::buses_port::net::server_tick(&bridge, tick.to::<i64>());
            #[cfg(all(
                feature = "deathrun",
                feature = "net_bits",
                feature = "motor",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            let handled = handled || crate::deathrun_port::net::server(&bridge, tick.to::<i64>());
            if !handled {
                bridge.call("server_tick", std::slice::from_ref(&tick));
            }
        }
        #[cfg(feature = "survivors")]
        if crate::round_module::tick(&module, delta) {
            return;
        }
        #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
        if crate::gs_net::hungry::module::tick(&mut module) {
            return;
        }
        if crate::vote_tick::module(&module, delta) {
            return;
        }
        #[cfg(all(
            feature = "brain",
            feature = "decks",
            feature = "motor",
            feature = "volumes",
            feature = "players",
            feature = "weapon",
            feature = "killview",
            feature = "events",
            feature = "present",
            feature = "hull_view",
            feature = "rank",
            feature = "doors",
            feature = "crowd",
            feature = "net_core",
            feature = "net_bits",
            feature = "snapshot",
            feature = "net_pack",
            feature = "weapon_net",
            feature = "interp"
        ))]
        if crate::smash::module::tick(&mut module, delta) {
            return;
        }
        #[cfg(all(
            feature = "buses",
            feature = "vehicle",
            feature = "playlot",
            feature = "motor",
            feature = "volumes",
            feature = "events",
            feature = "players",
            feature = "weapon",
            feature = "present",
            feature = "killview",
            feature = "hull_view",
            feature = "rank"
        ))]
        if crate::buses_port::module::tick(&mut module, delta) {
            return;
        }
        if crate::delivery::module::tick(&mut module, delta) {
            return;
        }
        #[cfg(all(feature = "course", feature = "hazards", feature = "survivors"))]
        if crate::wipeout::module::tick(&mut module, delta) {
            return;
        }
        #[cfg(feature = "survivors")]
        if crate::zz_rules::module_tick(&mut module, delta) {
            return;
        }
        if own & GAME_TICK != 0 {
            module.call("_game_tick", &[tick, delta.to_variant()]);
        }
    }

    /// One frame of [param client], a `GSGameClient`: the screen fit, combat feel, hit flinch, whether input is blocked
    /// and the page's leave prompt.
    #[func(gd_self)]
    fn client(_this: Gd<Self>, mut client: Obj) {
        crate::calls::hit("GSSimGameFrame.client");
        if let Some(fit) = obj(&client, "screen_fit") {
            GSSimScreenFit::follow(fit);
        }
        Self::feel(&mut client);
        if let Some(flinch) = obj(&client, "_hit_flinch") {
            Self::flinch(&flinch);
        }
        // Polled as well as signalled: busy_fn is the game's and says nothing when it changes.
        Self::refresh_blocked(&mut client);
        if flag(&client, "_guard_installed") {
            let want = flag(&client, "offline") || Self::live_of(&mut client);
            if want != flag(&client, "_guard_armed") {
                client.call("_guard_changed", &[want.to_variant()]);
            }
        }
    }

    /// Opens [param crosshair] to the cone of [param arsenal]'s weapon; nothing when [param feel]'s spread is off.
    #[func(gd_self)]
    fn crosshair(_this: Gd<Self>, feel: Obj, crosshair: Variant, arsenal: Variant, fov: f64) {
        crate::calls::hit("GSSimGameFrame.crosshair");
        Self::open_crosshair(&feel, held(&crosshair), held(&arsenal), fov);
    }

    /// Re-reads whether [param client]'s input is blocked and emits `input_blocked_changed` on a change.
    #[func(gd_self)]
    fn refresh(_this: Gd<Self>, mut client: Obj) {
        crate::calls::hit("GSSimGameFrame.refresh");
        Self::refresh_blocked(&mut client);
    }

    /// Whether [param client]'s input should be off: covered, a menu open, typing, or busy.
    #[func(gd_self, rename = blocked)]
    fn blocked_call(_this: Gd<Self>, mut client: Obj) -> bool {
        crate::calls::hit("GSSimGameFrame.blocked");
        Self::blocks(&mut client)
    }

    /// Whether [param client]'s Escape menu, one of its screens or the console is open.
    #[func(gd_self)]
    fn menu_open(_this: Gd<Self>, client: Obj) -> bool {
        crate::calls::hit("GSSimGameFrame.menu_open");
        Self::menu(&client)
    }

    /// Whether [param client]'s chat box has the keyboard.
    #[func(gd_self)]
    fn typing(_this: Gd<Self>, client: Obj) -> bool {
        crate::calls::hit("GSSimGameFrame.typing");
        Self::types(&client)
    }

    /// Whether something of [param client] or its game holds the pointer.
    #[func(gd_self)]
    fn busy(_this: Gd<Self>, client: Obj) -> bool {
        crate::calls::hit("GSSimGameFrame.busy");
        Self::holds(&client)
    }

    /// Whether [param client] is online with its link connected.
    #[func(gd_self)]
    fn live(_this: Gd<Self>, client: Obj) -> bool {
        crate::calls::hit("GSSimGameFrame.live");
        Self::connected(&client)
    }

    /// One frame of [param node], the loadout server: a moved relay four times a second, and every peer's loadout again
    /// each `auto_refresh_sec`.
    #[func(gd_self)]
    fn loadouts(_this: Gd<Self>, mut node: Obj, delta: f64) {
        crate::calls::hit("GSSimGameFrame.loadouts");
        let wait = num(&node, "_moved_wait") - delta;
        let due = wait <= 0.0;
        put(
            &mut node,
            "_moved_wait",
            if due { MOVED_CHECK_SEC } else { wait },
        );
        if due
            && let Some(mut relay) = obj(&node, "relay")
            && relay.has_method("drop_moved")
        {
            #[cfg(feature = "net_core")]
            crate::gs_net::game_runtime::avatar::drop_moved(&mut relay);
            #[cfg(not(feature = "net_core"))]
            relay.call("drop_moved", &[]);
        }
        let every = num(&node, "auto_refresh_sec");
        if every <= 0.0 || !node.get("_peers").booleanize() {
            return;
        }
        let idle = num(&node, "_idle") + delta;
        put(&mut node, "_idle", if idle < every { idle } else { 0.0 });
        if idle >= every {
            #[cfg(feature = "net_core")]
            crate::gs_net::game_runtime::avatar::refresh_all(&mut node);
            #[cfg(not(feature = "net_core"))]
            node.call("_refresh_all", &[]);
        }
    }

    /// One frame of [param node], a hosted server's process: once a second it looks whether a player is still there, and
    /// it ends itself when none was for a while. (A process cannot ask after its parent.)
    #[func(gd_self)]
    fn sim_host(_this: Gd<Self>, node: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimGameFrame.sim_host");
        let mut host = node.clone().upcast::<Object>();
        let since = num(&host, "_since_check") + delta;
        put(&mut host, "_since_check", since);
        if since < 1.0 {
            return;
        }
        let Some(server) = obj(&host, "_server") else {
            return;
        };
        let remote = crate::session_list::all(&server)
            .iter()
            .any(|session| !flag(session, "local"));
        let alone = if remote {
            0.0
        } else {
            num(&host, "_alone_sec") + since
        };
        put(&mut host, "_alone_sec", alone);
        put(&mut host, "_since_check", 0.0);
        let joined = flag(&host, "_joined") || alone == 0.0;
        host.set("_joined", &joined.to_variant());
        if alone >= if joined { GONE_SEC } else { NEVER_SEC } {
            node.get_tree().quit();
        }
    }

    /// One frame of [param node], the avatar action client: the loadout ask while nothing answered, the action keys off
    /// while input is blocked, and once a second another try at what is not worn yet.
    #[func(gd_self)]
    fn actions(_this: Gd<Self>, mut node: Obj, delta: f64) {
        crate::calls::hit("GSSimGameFrame.actions");
        if int(&node, "_ask_tries") > 0 {
            match obj(&node, "net") {
                Some(net) => {
                    let messages = obj(&net, "messages");
                    if messages.is_some_and(|mut all| {
                        if SEALED.extends(&all) && SEALED.own(&all) == 0 {
                            flag(&all, "_sealed")
                        } else {
                            told(&mut all, "is_sealed")
                        }
                    }) {
                        let wait = num(&node, "_ask_wait") - delta;
                        put(&mut node, "_ask_wait", wait);
                        if wait <= 0.0 {
                            #[cfg(feature = "net_core")]
                            crate::gs_net::game_runtime::avatar::ask(&mut node);
                            #[cfg(not(feature = "net_core"))]
                            node.call("_ask", &[]);
                        }
                    }
                }
                None => {
                    // Lets go of a manager its owner freed.
                    #[cfg(feature = "net_core")]
                    crate::gs_net::game_runtime::avatar::live_net(&mut node);
                    #[cfg(not(feature = "net_core"))]
                    node.call("_live_net", &[]);
                }
            }
        }
        if let Some(mut input) = obj(&node, "input")
            && let Some(blocked) = asked(&node, "blocked_fn")
        {
            // Written when it changes: the flag flips a few times a match.
            let enabled = i64::from(!blocked.booleanize());
            if enabled != int(&node, "_told_enabled") {
                node.set("_told_enabled", &enabled.to_variant());
                input.set("enabled", &(enabled == 1).to_variant());
            }
        }
        let wait = num(&node, "_wear_wait") - delta;
        put(&mut node, "_wear_wait", wait);
        if wait > 0.0 {
            return;
        }
        let models = obj(&node, "models").is_some_and(|m| m.get("ids").booleanize());
        if models || node.get("worn").booleanize() || node.get("_waiting").booleanize() {
            put(&mut node, "_wear_wait", WEAR_RETRY_SEC);
            #[cfg(feature = "net_core")]
            crate::gs_net::game_runtime::avatar::retry(&mut node);
            #[cfg(not(feature = "net_core"))]
            node.call("_wear_again", &[]);
        }
    }

    /// One frame of [param chat], the chat client: whether the talk key is held. Polled, not evented: what matters is
    /// whether the key is down now.
    #[func(gd_self)]
    fn talk(_this: Gd<Self>, mut chat: Obj) {
        crate::calls::hit("GSSimGameFrame.talk");
        if obj(&chat, "voice").is_none() {
            return;
        }
        let key = chat.get("talk_key").try_to::<Key>().unwrap_or(Key::NONE);
        if key == Key::NONE {
            return;
        }
        let action = StringName::from(TALK_ACTION);
        let held = if InputMap::singleton().has_action(&action) {
            Input::singleton().is_action_pressed(&action)
        } else {
            Input::singleton().is_physical_key_pressed(key)
        };
        let wanted = held && !chat_typing(&chat);
        if wanted != flag(&chat, "_talking") {
            if CHAT.own(&chat) & 2 != 0 {
                chat.call("_talk", &[wanted.to_variant()]);
            } else {
                crate::voice_port::route::talk(&mut chat, wanted);
            }
        }
    }

    /// One frame of [param node], the slide sounds: the link and settings it follows, the server's switch, and the
    /// followed bodies after a controller came or went.
    #[func(gd_self)]
    fn slides(_this: Gd<Self>, mut node: Obj) {
        crate::calls::hit("GSSimGameFrame.slides");
        let Some(mut slide) = obj(&node, "slide") else {
            return;
        };
        for (hook, bound, bind) in [
            ("link_fn", "_bound_link", "_bind_link"),
            ("settings_fn", "_bound_settings", "_bind_settings"),
        ] {
            if let Some(now) = asked(&node, hook).and_then(|now| held(&now))
                && obj(&node, bound).as_ref() != Some(&now)
            {
                #[cfg(feature = "audio")]
                slides::bind(&mut node, now, bind == "_bind_link");
                #[cfg(not(feature = "audio"))]
                if node.has_method(bind) {
                    node.call(bind, &[now.to_variant()]);
                }
            }
        }
        let on = node.get("enabled");
        if slide.get("enabled") != on {
            slide.set("enabled", &on);
        }
        // The followed set only changes when a controller enters or leaves the tree: walked and kept then.
        if flag(&node, "_followed_dirty")
            || obj(&node, "_kept_slide").as_ref() != Some(&slide)
            || obj(&node, "_kept_surf") != obj(&node, "surf")
        {
            #[cfg(feature = "audio")]
            slides::keep(&mut node, &mut slide);
            #[cfg(not(feature = "audio"))]
            if node.has_method("_keep_followed") {
                node.call("_keep_followed", &[]);
            }
        }
    }
}

impl GSSimGameFrame {
    /// `GSGameRoster.poll_loading`, whose clock is asked only while a seat is loading.
    fn seats(roster: Obj) {
        let loading = roster.get("_loading");
        if !loading.booleanize() {
            return;
        }
        let now = asked(&roster, "now_fn").unwrap_or_else(|| {
            let msec = Time::singleton().get_ticks_msec();
            i64::try_from(msec).unwrap_or(i64::MAX).to_variant()
        });
        #[cfg(feature = "timer")]
        if let Ok(due) = roster
            .get("_due")
            .try_to::<Gd<crate::deadlines::GSSimDeadlines>>()
        {
            crate::deadlines::GSSimDeadlines::poll(due, roster, loading.to(), now.to());
        }
        #[cfg(not(feature = "timer"))]
        if let Some(mut due) = obj(&roster, "_due") {
            due.call("poll", &[roster.to_variant(), loading, now]);
        }
    }

    /// The combat feel's frame: its console once there is one, then the crosshair opened to the weapon's cone.
    fn feel(client: &mut Obj) {
        let Some(mut feel) = obj(client, "_feel") else {
            return;
        };
        let arsenal_fn = client.get("_feel_arsenal_fn").try_to::<Callable>();
        let Some(arsenal_fn) = arsenal_fn.ok().filter(Callable::is_valid) else {
            return;
        };
        let crosshair = client.get("_feel_crosshair");
        if !flag(client, "_feel_console_bound")
            && let Some(console) = obj(client, "console")
        {
            let bound = feel.call("bind_console", &[console.to_variant(), crosshair.clone()]);
            client.set("_feel_console_bound", &bound);
        }
        let camera = asked(client, "_feel_camera_fn").and_then(|camera| held(&camera));
        let camera = camera.and_then(|camera| camera.try_cast::<Camera3D>().ok());
        let fov = camera.map_or(75.0, |camera| f64::from(camera.get_fov()));
        let arsenal = arsenal_fn.call(&[]);
        if FEEL.own(&feel) != 0 {
            feel.call("drive", &[crosshair, arsenal, fov.to_variant()]);
        } else {
            Self::open_crosshair(&feel, held(&crosshair), held(&arsenal), fov);
        }
    }

    fn open_crosshair(feel: &Obj, crosshair: Option<Obj>, arsenal: Option<Obj>, fov: f64) {
        let (Some(mut crosshair), Some(arsenal)) = (crosshair, arsenal) else {
            return;
        };
        if !obj(feel, "spread").is_some_and(|spread| flag(&spread, "enabled"))
            || !crosshair.has_method("set_spread")
        {
            return;
        }
        put(&mut crosshair, "fov_degrees", fov.clamp(10.0, 170.0));
        if arsenal.has_method("crosshair_scale") {
            let scale = crate::script_answers::crosshair_scale(&arsenal);
            put(&mut crosshair, "gap_scale", scale.clamp(0.1, 4.0));
        }
        let spread = crate::script_answers::spread_now(&arsenal);
        crate::script_answers::open_crosshair(&mut crosshair, spread);
    }

    fn flinch(flinch: &Obj) {
        let Some(aim_break) = obj(flinch, "_aim_break") else {
            return;
        };
        let sim = flinch.get("_sim").try_to::<Option<Gd<GSSimHitFlinch>>>();
        if let Some(mut sim) = sim.ok().flatten() {
            let hook = |name: &str| {
                let hook = flinch.get(name).try_to::<Callable>();
                hook.unwrap_or_else(|_| Callable::invalid())
            };
            let (sampler, camera, aim) = (hook("sampler_fn"), hook("camera_fn"), hook("aim_fn"));
            sim.bind_mut().drive_with(aim_break, sampler, camera, aim);
        }
    }

    /// `is_input_blocked` as a frame asks it: the game's own override, or [`Self::blocks`].
    pub(crate) fn blocked(client: &mut Obj) -> bool {
        if CLIENT.own(client) & BLOCKED != 0 || !CLIENT.extends(client) {
            told(client, "is_input_blocked")
        } else {
            Self::blocks(client)
        }
    }

    /// [`Self::blocked`] for the platform `host` runs on; false without one.
    pub(crate) fn platform_blocked(host: &Obj) -> bool {
        obj(host, "platform").is_some_and(|mut platform| Self::blocked(&mut platform))
    }

    fn refresh_blocked(client: &mut Obj) {
        let now = Self::blocked(client);
        if now != flag(client, "_blocked") {
            client.set("_blocked", &now.to_variant());
            client.emit_signal("input_blocked_changed", &[now.to_variant()]);
        }
    }

    /// `GSGameClient.is_input_blocked`, each part by the game's own class where it overrides one.
    pub(crate) fn blocks(client: &mut Obj) -> bool {
        let own = CLIENT.own(client);
        let shown = if own & SHOWN != 0 {
            told(client, "is_shown")
        } else {
            shown(client)
        };
        if !shown {
            return true;
        }
        let menu = if own & MENU_OPEN != 0 {
            told(client, "is_menu_open")
        } else {
            Self::menu(client)
        };
        if menu {
            return true;
        }
        let typing = if own & TYPING != 0 {
            told(client, "_chat_typing")
        } else {
            Self::types(client)
        };
        if typing {
            return true;
        }
        if own & BUSY != 0 {
            told(client, "_busy")
        } else {
            Self::holds(client)
        }
    }

    fn menu(client: &Obj) -> bool {
        let menu = obj(client, "menu");
        let said = flag(client, "_menu_open");
        let Some(settings) = obj(client, "settings") else {
            // A menu adopted without settings: its own answer, else what its signal last said.
            return menu.map_or(said, |menu| Self::menu_answer(menu, said));
        };
        if !settings.has_method("is_open") {
            return said;
        }
        if crate::input_gates::open(settings.clone()) {
            return true;
        }
        let own = obj(&settings, "menu");
        menu.filter(|menu| Some(menu) != own.as_ref())
            .is_some_and(|menu| Self::menu_answer(menu, false))
    }

    fn menu_answer(menu: Obj, fallback: bool) -> bool {
        if menu.has_method("any_open") {
            crate::input_gates::screens(menu)
        } else if menu.has_method("is_open") {
            crate::input_gates::open(menu)
        } else {
            fallback
        }
    }

    fn types(client: &Obj) -> bool {
        let Some(mut chat) = obj(client, "chat") else {
            return false;
        };
        if CHAT.extends(&chat) {
            return chat_typing(&chat);
        }
        for method in ["is_typing", "is_open"] {
            if chat.has_method(method) {
                return told(&mut chat, method);
            }
        }
        false
    }

    fn holds(client: &Obj) -> bool {
        client.get("_pointer_holds").booleanize()
            || obj(client, "map_packs").is_some_and(|packs| flag(&packs, "asking"))
            || asked(client, "busy_fn").is_some_and(|busy| busy.booleanize())
    }

    fn live_of(client: &mut Obj) -> bool {
        if CLIENT.own(client) & LIVE != 0 {
            return told(client, "is_in_live_game");
        }
        Self::connected(client)
    }

    fn connected(client: &Obj) -> bool {
        !flag(client, "offline")
            && obj(client, "link").is_some_and(|mut link| {
                if LINK.extends(&link) && LINK.own(&link) == 0 {
                    flag(&link, "_connected")
                } else {
                    link.has_method("is_connected_to_server")
                        && told(&mut link, "is_connected_to_server")
                }
            })
    }
}

/// The module base also serves plugins outside gs-game. Only game modules
/// have a world and the shared network clock.
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimGameModuleNode {
    #[init(val=GSSimGameFrame::new_gd())]
    frame: Gd<GSSimGameFrame>,
    base: Base<Node>,
}

#[godot_api]
impl GSSimGameModuleNode {
    /// One physics tick's work with the caller's own delta (a suite that steps the clock).
    #[func(gd_self)]
    fn step_frame(this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimGameModuleNode.step_frame");
        let frame = this.bind().frame.clone();
        let module = this.upcast::<Object>();
        if MODULE.extends(&module) {
            GSSimGameFrame::module(frame, module, delta);
        }
    }
}
#[godot_api]
impl INode for GSSimGameModuleNode {
    fn physics_process(&mut self, delta: f64) {
        let module = self.to_gd().upcast::<Object>();
        if MODULE.extends(&module) {
            let frame = self.frame.clone();
            let _free = self.base_mut();
            GSSimGameFrame::module(frame, module, delta);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimGameClientNode {
    #[init(val=GSSimGameFrame::new_gd())]
    frame: Gd<GSSimGameFrame>,
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimGameClientNode {
    fn input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let node = self.to_gd().upcast::<Node>();
        let mut client = node.clone().upcast::<Object>();
        let _free = self.base_mut();
        if CLIENT.extends(&client)
            && pointer::input(&mut client, event)
            && let Some(mut viewport) = node.get_viewport()
        {
            viewport.set_input_as_handled();
        }
    }
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if CLIENT.extends(&client) {
            pointer::click(&mut client, event);
        }
    }
    fn process(&mut self, _delta: f64) {
        let client = self.to_gd().upcast::<Object>();
        if CLIENT.extends(&client) {
            let frame = self.frame.clone();
            let _free = self.base_mut();
            GSSimGameFrame::client(frame, client);
        }
    }
}
#[godot_api]
impl GSSimGameClientNode {
    /// One frame's work at once (a suite that steps the clock).
    #[func(gd_self)]
    fn step_frame(this: Gd<Self>, _delta: f64) {
        crate::calls::hit("GSSimGameClientNode.step_frame");
        let frame = this.bind().frame.clone();
        let client = this.upcast::<Object>();
        if CLIENT.extends(&client) {
            GSSimGameFrame::client(frame, client);
        }
    }
    #[func(gd_self)]
    fn is_input_blocked(this: Gd<Self>) -> bool {
        GSSimGameFrame::blocks(&mut this.upcast())
    }
    #[func(gd_self)]
    fn is_shown(this: Gd<Self>) -> bool {
        shown(&this.upcast())
    }
    #[func(gd_self)]
    fn is_menu_open(this: Gd<Self>) -> bool {
        GSSimGameFrame::menu(&this.upcast())
    }
    #[func(gd_self)]
    fn _chat_typing(this: Gd<Self>) -> bool {
        GSSimGameFrame::types(&this.upcast())
    }
    #[func(gd_self)]
    fn _busy(this: Gd<Self>) -> bool {
        GSSimGameFrame::holds(&this.upcast())
    }
    #[func(gd_self)]
    fn is_in_live_game(this: Gd<Self>) -> bool {
        GSSimGameFrame::connected(&this.upcast())
    }
    #[func(gd_self)]
    fn _refresh_blocked(this: Gd<Self>, #[opt(default=Opt(Variant::nil()))] _unused: Opt<Variant>) {
        GSSimGameFrame::refresh_blocked(&mut this.upcast());
    }
}

/// These nodes each have one process callback, selected from their stock
/// script the first time they enter the tree.
#[derive(Clone, Copy)]
enum Loop {
    Loadouts,
    Actions,
    Chat,
    Slides,
    Host,
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimGameFrameNode {
    #[init(val=GSSimGameFrame::new_gd())]
    frame: Gd<GSSimGameFrame>,
    process: Option<Loop>,
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimGameFrameNode {
    fn enter_tree(&mut self) {
        static LOADOUTS: Stock = Stock::new("gs_game_avatar_loadouts.gd", &[]);
        static ACTIONS: Stock = Stock::new("gs_game_avatar_action_client.gd", &[]);
        static SLIDES: Stock = Stock::new("gs_game_slide_sounds.gd", &[]);
        static HOST: Stock = Stock::new("gs_game_sim_server.gd", &[]);
        let node = self.to_gd().upcast::<Object>();
        self.process = [
            (&LOADOUTS, Loop::Loadouts),
            (&ACTIONS, Loop::Actions),
            (&CHAT, Loop::Chat),
            (&SLIDES, Loop::Slides),
            (&HOST, Loop::Host),
        ]
        .into_iter()
        .find_map(|(script, kind)| script.extends(&node).then_some(kind));
    }
    fn process(&mut self, delta: f64) {
        let Some(kind) = self.process else {
            return;
        };
        let frame = self.frame.clone();
        let node = self.to_gd();
        match kind {
            Loop::Loadouts => GSSimGameFrame::loadouts(frame, node.upcast(), delta),
            Loop::Actions => GSSimGameFrame::actions(frame, node.upcast(), delta),
            Loop::Chat => GSSimGameFrame::talk(frame, node.upcast()),
            Loop::Slides => GSSimGameFrame::slides(frame, node.upcast()),
            Loop::Host => GSSimGameFrame::sim_host(frame, node.upcast(), delta),
        }
    }
}
#[godot_api]
impl GSSimGameFrameNode {
    /// One frame's work with the caller's own delta (a suite that steps the clock).
    #[func(gd_self)]
    fn step_frame(this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimGameFrameNode.step_frame");
        let (frame, kind) = {
            let node = this.bind();
            (node.frame.clone(), node.process)
        };
        match kind {
            Some(Loop::Loadouts) => GSSimGameFrame::loadouts(frame, this.upcast(), delta),
            Some(Loop::Actions) => GSSimGameFrame::actions(frame, this.upcast(), delta),
            Some(Loop::Chat) => GSSimGameFrame::talk(frame, this.upcast()),
            Some(Loop::Slides) => GSSimGameFrame::slides(frame, this.upcast()),
            Some(Loop::Host) => GSSimGameFrame::sim_host(frame, this.upcast(), delta),
            None => {}
        }
    }
    #[func(gd_self)]
    fn _talk(this: Gd<Self>, wanted: bool) {
        crate::voice_port::route::talk(&mut this.upcast(), wanted);
    }
    #[func(gd_self)]
    fn _send_voice_frame(this: Gd<Self>, bytes: PackedByteArray) {
        crate::voice_port::route::capture_frame(&this.upcast(), bytes);
    }
    #[func(gd_self)]
    fn _on_voice(this: Gd<Self>, payload: PackedByteArray) {
        if let Some(mut voice) = obj(&this.upcast(), "voice") {
            crate::voice_port::manager::receive(&mut voice, payload);
        }
    }
    #[func(gd_self)]
    fn is_typing(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "is_typing");
        let node = this.upcast::<Object>();
        CHAT.extends(&node) && chat_typing(&node)
    }
    /// Whether the slide sounds' `body` slides: asked only for a body whose state was not bound to the slide node.
    #[func(gd_self)]
    fn _sliding(this: Gd<Self>, body: Variant) -> bool {
        this.get("_states")
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|states| states.get(&body))
            .and_then(|state| state.try_to::<Gd<Object>>().ok())
            .is_some_and(|mut state| state.call("is_sliding", &[]).booleanize())
    }
}
