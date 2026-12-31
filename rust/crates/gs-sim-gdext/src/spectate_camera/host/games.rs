//! Stock spectator callbacks. Keep each game’s roster keys and eye offsets.
use super::{GSSimSpectatorHost, Obj};
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node;
use godot::prelude::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Game {
    Fc,
    Air,
    Playlot,
    Ph,
    Hs,
    Mm,
    Dr,
}
const METHODS: &[&str] = &[
    "_participants",
    "_is_alive",
    "_team_of",
    "_name_of",
    "_pose_of",
    "_current_tick",
    "_body_of",
    "_plain_players",
    "eye_pose",
];
static FC: Stock = Stock::new("fc_spectate.gd", METHODS);
static AIR: Stock = Stock::new("airdrift_spectate.gd", METHODS);
static PLAYLOT: Stock = Stock::new("playlot_spectate.gd", METHODS);
static PH: Stock = Stock::new("ph_spectate.gd", METHODS);
static HS: Stock = Stock::new("hs_spectate.gd", METHODS);
static MM: Stock = Stock::new("mm_spectate.gd", METHODS);
static DR: Stock = Stock::new("dr_spectate.gd", METHODS);
static BASE: Stock = Stock::new("gs_spectator_host.gd", METHODS);
fn game(host: &Obj, method: &str) -> Option<Game> {
    let bit = 1 << METHODS.iter().position(|m| *m == method)?;
    for (game, stock) in [
        (Game::Fc, &FC),
        (Game::Air, &AIR),
        (Game::Playlot, &PLAYLOT),
        (Game::Ph, &PH),
        (Game::Hs, &HS),
        (Game::Mm, &MM),
        (Game::Dr, &DR),
    ] {
        if stock.extends(host) && stock.own(host) & bit == 0 {
            return Some(game);
        }
    }
    None
}
pub(super) fn hook(hook: &Callable, method: &str) -> Option<(Game, Obj)> {
    if !hook.is_valid() || hook.method_name().is_none_or(|name| name != method) {
        return None;
    }
    let host = hook.object()?;
    Some((game(&host, method)?, host))
}
fn players(game: Game, host: &Obj) -> Option<AnyDictionary> {
    let owner = match game {
        Game::Air | Game::Playlot | Game::Fc => obj(host, "game")?,
        _ => host.clone(),
    };
    owner
        .get(if game == Game::Fc {
            "_players"
        } else {
            "players"
        })
        .try_to()
        .ok()
}
pub(super) fn player(game: Game, host: &Obj, key: &GString) -> Option<Obj> {
    let roster = players(game, host)?;
    let value = if game == Game::Fc {
        roster.get(key.to_int())?
    } else {
        roster.get(&StringName::from(key))?
    };
    value.try_to::<Obj>().ok().filter(Gd::is_instance_valid)
}
pub(super) fn participants(game: Game, host: &Obj) -> PackedStringArray {
    let mut keys = PackedStringArray::new();
    if game == Game::Fc {
        let Some(mut owner) = obj(host, "game") else {
            return keys;
        };
        #[cfg(feature = "motor")]
        let ids = crate::fc_tick::who::ids(&mut owner);
        #[cfg(not(feature = "motor"))]
        let ids = owner.call("player_ids", &[]);
        let Ok(ids) = ids.try_to::<Array<i64>>() else {
            return keys;
        };
        let cache = host.get("_participant_keys").to::<PackedStringArray>();
        if host.get("_participant_ids") == ids.to_variant() && cache.len() == ids.len() {
            return cache;
        }
        for id in ids.iter_shared() {
            keys.push(&GString::from(&id.to_string()));
        }
        let mut host = host.clone();
        host.set("_participant_ids", &ids.to_variant());
        host.set("_participant_keys", &keys.to_variant());
        return keys;
    }
    let Some(players) = players(game, host) else {
        return keys;
    };
    let ids = players.keys_array();
    if game == Game::Playlot {
        ids.to_variant().call("sort", &[]);
    }
    for key in ids.iter_shared() {
        keys.push(&key.stringify());
    }
    if game == Game::Air {
        keys.sort();
    }
    keys
}
fn team(game: Game, host: &Obj, key: &GString) -> i64 {
    if game == Game::Fc {
        let Some(mut owner) = obj(host, "game") else {
            return 0;
        };
        #[cfg(feature = "motor")]
        return crate::fc_tick::who::side(&mut owner, key.to_int());
        #[cfg(not(feature = "motor"))]
        return owner.call("team_of", vslice![key.to_int()]).to();
    }
    if matches!(game, Game::Air | Game::Playlot) {
        let Some(mut stack) = obj(host, "game").and_then(|g| obj(&g, "player_stack")) else {
            return 0;
        };
        static AIR: Stock = Stock::new("airdrift_player_stack.gd", &["team_index_of"]);
        static PLAY: Stock = Stock::new("playlot_player_stack.gd", &["team_index_of"]);
        static ROSTER: Stock = Stock::new("gs_team_roster.gd", &["team_of"]);
        static SET: Stock = Stock::new(
            "gs_team_set.gd",
            &["is_playing", "playing_ids", "playing_teams"],
        );
        let Some(roster) = obj(&stack, "teams") else {
            return 0;
        };
        let Some(set) = obj(&roster, "teams") else {
            return 0;
        };
        let stock = if game == Game::Air { &AIR } else { &PLAY };
        if stock.own(&stack) != 0 || ROSTER.own(&roster) != 0 || SET.own(&set) != 0 {
            return stack.call("team_index_of", vslice![*key]).to();
        }
        let Some(side) = roster.get("_team_of").to::<AnyDictionary>().get(key) else {
            return 0;
        };
        if side.stringify().is_empty() {
            return 0;
        }
        let mut index = 0;
        for team in set
            .get("teams")
            .to::<AnyArray>()
            .iter_shared()
            .filter_map(|v| v.try_to::<Obj>().ok())
        {
            if team.get("playing").booleanize() {
                index += 1;
                if team.get("id") == side {
                    return index;
                }
            }
        }
        return 0;
    }
    host.get("sides")
        .to::<AnyDictionary>()
        .get(&StringName::from(key))
        .map_or(0, |v| v.to())
}
fn living(game: Game, host: &Obj, key: &GString) -> bool {
    if matches!(game, Game::Air | Game::Playlot) {
        if game == Game::Air && player(game, host, key).is_none() {
            return false;
        }
        let combat = if game == Game::Air {
            obj(host, "game").and_then(|g| obj(&g, "combat"))
        } else {
            obj(host, "arena")
        };
        let Some(combat) = combat.filter(|c| c.get("enabled").booleanize()) else {
            return true;
        };
        let id = StringName::from(key);
        let health = if game == Game::Air {
            combat
                .get("_kit")
                .to::<AnyDictionary>()
                .get(&id)
                .and_then(|v| v.try_to::<AnyDictionary>().ok())
                .and_then(|d| d.get("health"))
        } else {
            combat.get("_health").to::<AnyDictionary>().get(&id)
        };
        return health
            .and_then(|v| v.try_to::<Obj>().ok())
            .is_none_or(|h| h.get("alive").booleanize());
    }
    let Some(mut body) = player(game, host, key) else {
        return false;
    };
    if game != Game::Fc && body.get("watching").booleanize() {
        return false;
    }
    static FC: Stock = Stock::new("fc_player.gd", &["is_alive"]);
    static PH: Stock = Stock::new("ph_player.gd", &["is_alive"]);
    static HS: Stock = Stock::new("hs_player.gd", &["is_alive"]);
    static MM: Stock = Stock::new("mm_player.gd", &["is_alive"]);
    static DR: Stock = Stock::new("dr_player.gd", &["is_alive"]);
    let stock = match game {
        Game::Fc => &FC,
        Game::Ph => &PH,
        Game::Hs => &HS,
        Game::Mm => &MM,
        _ => &DR,
    };
    if stock.own(&body) != 0 {
        return body.call("is_alive", &[]).booleanize();
    }
    obj(&body, "health").map_or(game != Game::Fc, |h| h.get("alive").booleanize())
}
pub(super) fn answer(game: Game, host: &Obj, method: &str, key: &GString) -> Option<Variant> {
    match method {
        "_team_of" => Some(team(game, host, key).to_variant()),
        "_is_alive" => Some(living(game, host, key).to_variant()),
        "_name_of" if matches!(game, Game::Hs | Game::Mm | Game::Ph | Game::Dr) => Some(
            player(game, host, key).map_or_else(|| key.to_variant(), |p| p.get("display_name")),
        ),
        _ => None,
    }
}
fn eye(position: Vector3, pitch: f64, yaw: f64) -> Transform3D {
    let basis = Basis::from_euler(
        godot::builtin::EulerOrder::YXZ,
        Vector3::new(pitch.to_radians() as f32, yaw.to_radians() as f32, 0.0),
    );
    Transform3D::new(basis, position)
}
fn prop_height(body: &Obj) -> f32 {
    let Some(prop) = obj(body, "disguise").filter(|p| !p.get("prop_id").stringify().is_empty())
    else {
        return 1.6;
    };
    let size = prop.get("size").to::<Vector3>();
    let angle = |field: &str| prop.get(field).to::<f64>().to_radians() as f32;
    let basis = Basis::from_euler(
        godot::builtin::EulerOrder::YXZ,
        Vector3::new(angle("pitch"), 0.0, angle("roll")),
    );
    let row = Vector3::new(basis.col_a().y, basis.col_b().y, basis.col_c().y);
    (row.abs().dot(size) * 0.8).clamp(0.2, 2.0)
}
pub(super) fn pose(game: Game, host: &Obj, key: &GString) -> Transform3D {
    let Some(body) = player(game, host, key) else {
        return Transform3D::IDENTITY;
    };
    let Some(controller) = obj(&body, "controller") else {
        return Transform3D::IDENTITY;
    };
    let Some(state) = obj(&controller, "state") else {
        return Transform3D::IDENTITY;
    };
    let mut at = state.get("position").to::<Vector3>();
    let pitch = state.get("pitch").to::<f64>();
    let yaw = state.get("yaw").to::<f64>();
    if game == Game::Air {
        let position = obj(&controller, "motor")
            .and_then(|motor| crate::script_answers::eye(&motor, &state))
            .unwrap_or(at);
        return eye(position, pitch, yaw);
    }
    if !matches!(game, Game::Fc | Game::Playlot) {
        at = body.get("global_position").to();
        if host.get("authoritative").booleanize() {
            #[cfg(all(
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present"
            ))]
            {
                at = crate::player_controller::controller_draw::render_position(controller);
            }
            #[cfg(not(all(
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present"
            )))]
            {
                at = controller
                    .clone()
                    .call("render_state", &[])
                    .to::<Obj>()
                    .get("position")
                    .to();
            }
        }
    }
    let height = match game {
        Game::Ph => prop_height(&body),
        Game::Mm | Game::Hs => 1.6 - 0.8 * state.get("crouch_fraction").to::<f64>() as f32,
        _ => host.get("eye_height").to::<f64>() as f32,
    };
    if matches!(
        game,
        Game::Fc | Game::Playlot | Game::Ph | Game::Mm | Game::Dr
    ) && game_stock_eye(host)
    {
        let base = at + Vector3::UP * (height - host.get("eye_height").to::<f64>() as f32);
        return host
            .clone()
            .call("eye_pose", vslice![base, pitch, yaw])
            .to();
    }
    eye(at + Vector3::UP * height, pitch, yaw)
}
fn game_stock_eye(host: &Obj) -> bool {
    let Some(stock) = game(host, "_pose_of") else {
        return true;
    };
    let stock = match stock {
        Game::Fc => &FC,
        Game::Air => &AIR,
        Game::Playlot => &PLAYLOT,
        Game::Ph => &PH,
        Game::Mm => &MM,
        Game::Hs => &HS,
        Game::Dr => &DR,
    };
    stock.own(host) & 256 != 0
}
fn clock(game: Game, host: &Obj) -> i64 {
    match game {
        Game::Mm => host.get("_tick").to(),
        Game::Fc | Game::Air | Game::Playlot => {
            obj(host, "game").map_or(0, |g| g.get("_tick").to())
        }
        _ => 0,
    }
}
pub(super) fn tick(host: &mut Obj) -> i64 {
    if MM.extends(host) && MM.own(host) & 32 == 0 {
        return host.get("_tick").to();
    }
    if let Some(game) = game(host, "_current_tick") {
        return clock(game, host);
    }
    if BASE.own(host) & 32 != 0 {
        return host.call("_current_tick", &[]).to();
    }
    0
}
fn centre(host: &Obj, key: &GString) -> Vector3 {
    let Some(mut player) = player(Game::Fc, host, key) else {
        return Vector3::INF;
    };
    static BODY: Stock = Stock::new("fc_player.gd", &["body_spot"]);
    if BODY.own(&player) != 0 {
        return player.call("body_spot", vslice![]).to();
    }
    let Some(mut rag) = obj(&player, "_ragdoll").filter(|r| r.is_instance_valid()) else {
        return Vector3::INF;
    };
    if !rag.clone().cast::<Node>().is_inside_tree() {
        return Vector3::INF;
    }
    static RAG: Stock = Stock::new("gs_player_ragdoll.gd", &["centre", "_part", "_part_centre"]);
    if !RAG.extends(&rag) || RAG.own(&rag) != 0 {
        return rag.call("centre", &[]).to();
    }
    for part in rag
        .get("_parts")
        .to::<AnyArray>()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
    {
        if part.get("role").to::<i64>() == 0
            && let Some(body) = obj(&part, "body")
        {
            let world = body.get("global_transform").to::<Transform3D>();
            return world * part.get("local_centre").to::<Vector3>();
        }
    }
    rag.get("global_position").to()
}
pub(crate) fn body(hook: &Callable, key: &GString) -> Option<Vector3> {
    let (game, host) = self::hook(hook, "_body_of")?;
    Some(if game == Game::Fc {
        centre(&host, key)
    } else {
        Vector3::INF
    })
}
fn players_for_walk(host: &Obj) -> Variant {
    if FC.own(host) & 2 != 0 {
        return Variant::nil();
    }
    obj(host, "game").map_or_else(Variant::nil, |g| g.get("_players"))
}
pub(crate) fn plain_player(hook: &Callable, player: &Obj) -> Option<bool> {
    static PLAYER: Stock = Stock::new("fc_player.gd", &["head_gate", "use_hull_world", "is_alive"]);
    if hook.method_name().is_none_or(|m| m != "is_plain") {
        return None;
    }
    let script = hook.object()?.try_cast::<godot::classes::Script>().ok()?;
    if !script
        .get_path()
        .to_string()
        .ends_with("/fc_roster_reads.gd")
    {
        return None;
    }
    Some(PLAYER.extends(player) && PLAYER.own(player) == 0)
}
pub(crate) fn plain(hook: &Callable) -> Option<Variant> {
    let (Game::Fc, host) = self::hook(hook, "_plain_players")? else {
        return None;
    };
    Some(players_for_walk(&host))
}
#[godot_api(secondary)]
impl GSSimSpectatorHost {
    #[func(gd_self)]
    fn _participants(this: Gd<Self>) -> PackedStringArray {
        let host = this.upcast();
        game(&host, "_participants")
            .map_or_else(PackedStringArray::new, |game| participants(game, &host))
    }
    #[func(gd_self)]
    fn _is_alive(this: Gd<Self>, key: GString) -> bool {
        let host = this.upcast();
        game(&host, "_is_alive").is_none_or(|g| living(g, &host, &key))
    }
    #[func(gd_self)]
    fn _team_of(this: Gd<Self>, key: GString) -> i64 {
        let host = this.upcast();
        game(&host, "_team_of").map_or(0, |g| team(g, &host, &key))
    }
    #[func(gd_self)]
    fn _pose_of(this: Gd<Self>, key: GString) -> Transform3D {
        let host = this.upcast();
        game(&host, "_pose_of").map_or(Transform3D::IDENTITY, |g| pose(g, &host, &key))
    }
    #[func(gd_self)]
    fn _body_of(this: Gd<Self>, key: GString) -> Vector3 {
        let host = this.upcast();
        if FC.extends(&host) {
            centre(&host, &key)
        } else {
            Vector3::INF
        }
    }
    #[func(gd_self)]
    fn _current_tick(this: Gd<Self>) -> i64 {
        let host = this.upcast();
        game(&host, "_current_tick").map_or(0, |g| clock(g, &host))
    }
    #[func(gd_self)]
    fn _plain_players(this: Gd<Self>) -> Variant {
        players_for_walk(&this.upcast())
    }
    #[func(gd_self)]
    fn _name_of(this: Gd<Self>, key: GString) -> GString {
        let host = this.upcast();
        if let Some(game) = game(&host, "_name_of")
            && let Some(name) = answer(game, &host, "_name_of", &key)
        {
            return name.stringify();
        }
        super::call(&host, "name_fn", &key).map_or(key, |v| v.stringify())
    }
    #[func(gd_self)]
    fn eye_pose(this: Gd<Self>, position: Vector3, pitch_deg: f64, yaw_deg: f64) -> Transform3D {
        let height = this.upcast::<Object>().get("eye_height").to::<f64>();
        eye(position + Vector3::UP * height as f32, pitch_deg, yaw_deg)
    }
}
