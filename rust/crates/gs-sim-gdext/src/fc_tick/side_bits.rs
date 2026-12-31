//! Fatal Contact's small per-tick work: spawn sides, the tick's order, props, shot targets.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

use super::{as_object, float, int, object, who};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcSideBits {}

fn text(value: &str) -> Variant {
    StringName::from(value).to_variant()
}

fn invalid_direction(aim: Vector3) -> bool {
    !aim.is_finite() || aim.length_squared() < 0.000001
}

fn view_basis(aim: Vector3) -> Basis {
    if invalid_direction(aim) {
        return Basis::IDENTITY;
    }
    let dir = aim.normalized();
    let up = if dir.dot(Vector3::UP).abs() < 0.999 {
        Vector3::UP
    } else {
        Vector3::FORWARD
    };
    Basis::looking_at_ex(dir).up(up).done()
}

fn side_tag(entities: &AnyDictionary, game: &Gd<Object>, i: i64) -> StringName {
    match entities.get(i).as_ref().and_then(as_object) {
        Some(mut from) => match int(&from.call("side", &[])) {
            2 => StringName::from("red"),
            3 => StringName::from("blue"),
            _ => StringName::default(),
        },
        None => object(game, "map")
            .map(|mut map| map.call("spawn_tag", &[i.to_variant()]).to::<StringName>())
            .unwrap_or_default(),
    }
}

fn world_space(world: Option<Gd<Node3D>>) -> Variant {
    let Some(world) = world.filter(|w| w.is_inside_tree()) else {
        return Variant::nil();
    };
    world
        .get_world_3d()
        .and_then(|w| w.get_direct_space_state())
        .map_or_else(Variant::nil, |s| s.to_variant())
}

fn tool(guns: &mut VarDictionary, id: i64, script: &Variant, spawner: &Variant) -> Variant {
    if let Some(gun) = guns.get(id) {
        return gun;
    }
    let gun = as_object(script).map_or_else(Variant::nil, |mut s| s.call("new", &[]));
    if let Some(mut made) = as_object(&gun) {
        made.set("spawner", spawner);
        made.set("wielder", &text(&id.to_string()));
    }
    guns.set(id, &gun);
    gun
}

fn root_of(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

#[godot_api]
impl GSSimFcSideBits {
    /// fc_disasters.gd: the map's bounds, built from extent and wall height on a box map.
    #[func]
    fn bounds(&self, game: Option<Gd<Object>>) -> Aabb {
        crate::calls::hit("GSSimFcSideBits.bounds");
        let Some(map) = game.and_then(|g| object(&g, "map")) else {
            return Aabb::default();
        };
        let kept: Aabb = map.get("bounds").try_to().unwrap_or_default();
        if kept.size.x > 0.0 && kept.size.y > 0.0 && kept.size.z > 0.0 {
            return kept;
        }
        let extent = float(&map.get("extent")) as f32;
        let tall = (float(&map.get("wall_height")) as f32).max(4.0);
        Aabb::new(
            Vector3::new(-extent, float(&map.get("floor_y")) as f32, -extent),
            Vector3::new(extent * 2.0, tall, extent * 2.0),
        )
    }

    /// fc_disasters.gd: the living players, for the disasters' pushes and damage.
    #[func]
    fn living(&self, game: Option<Gd<Object>>) -> Array<Gd<Node3D>> {
        crate::calls::hit("GSSimFcSideBits.living");
        let mut out = Array::new();
        let players = game.and_then(|game| game.get("_players").try_to::<AnyDictionary>().ok());
        for (_, player) in players.iter().flat_map(|players| players.iter_shared()) {
            let Ok(player) = player.try_to::<Gd<Node3D>>() else {
                continue;
            };
            if super::alive(&player.clone().upcast()) {
                out.push(&player);
            }
        }
        out
    }

    /// fc_disasters.gd: a disaster throws a player.
    #[func]
    fn push(&self, player: Gd<Object>, dv: Vector3, _event: Variant) {
        crate::calls::hit("GSSimFcSideBits.push");
        if let Some(mut controller) = object(&player, "controller") {
            controller.call("apply_external_velocity", vslice![dv]);
        }
    }

    /// fc_disasters.gd: a disaster hurts a living player; props and monsters have no player id and are left alone.
    #[func]
    fn hurt(
        &self,
        target: Option<Gd<Object>>,
        amount: f64,
        at: Vector3,
        _event: Variant,
        game: Gd<Object>,
    ) {
        use crate::gs_combat::direct;
        crate::calls::hit("GSSimFcSideBits.hurt");
        let Some(mut target) = target.filter(|t| t.is_class("Node")) else {
            return;
        };
        let id = target.get("player_id");
        if id.is_nil() || !who::living(&mut target) {
            return;
        }
        let Some(mut combat) = object(&game, "combat") else {
            return;
        };
        let kind = direct::kind(&mut combat, "world".into());
        if let Some(mut damage) = direct::make(0, int(&id), amount, kind) {
            damage.set("point", &at.to_variant());
            direct::apply(&mut combat, damage);
        }
    }

    /// fc_killview_server.gd: a living player with a body to look out of.
    #[func]
    fn alive(&self, player: Gd<Object>) -> bool {
        crate::calls::hit("GSSimFcSideBits.alive");
        object(&player, "health").is_some_and(|h| h.get("alive").booleanize())
            && object(&player, "controller").is_some_and(|c| !c.get("state").is_nil())
    }

    /// fc_killview_server.gd: where a player's eye is and which way it looks.
    #[func]
    pub(super) fn eye_transform(&self, player: Gd<Object>, eye_height: f64) -> Transform3D {
        crate::calls::hit("GSSimFcSideBits.eye_transform");
        let Some(controller) = object(&player, "controller") else {
            return Transform3D::IDENTITY;
        };
        let Some(state) = object(&controller, "state") else {
            return Transform3D::IDENTITY;
        };
        let eye: Vector3 = match object(&controller, "motor") {
            Some(motor) => crate::script_answers::eye(&motor, &state).unwrap_or_default(),
            None => {
                state.get("position").to::<Vector3>() + Vector3::new(0.0, eye_height as f32, 0.0)
            }
        };
        let angles = Vector3::new(
            float(&state.get("pitch")).to_radians() as f32,
            float(&state.get("yaw")).to_radians() as f32,
            0.0,
        );
        Transform3D::new(Basis::from_euler(EulerOrder::YXZ, angles), eye)
    }

    /// fc_map_spawns.gd: give each spawn point to the side that owns it now. Answers the counts
    /// when a side would be left without one and nothing was changed, else null.
    #[func]
    fn apply_spawns(&self, spawns: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcSideBits.apply_spawns");
        let Some(game) = object(&spawns, "game") else {
            return Variant::nil();
        };
        let entities: AnyDictionary = spawns.get("_entities").to();
        let points: AnyArray = game.get("_spawn_points").to();
        let Some(map) = object(&game, "map") else {
            return Variant::nil();
        };
        let wanted = map.get("spawns").to::<AnyArray>().len();
        let team_mode = object(&game, "mode").is_some_and(|m| who::team_mode(&m));
        if object(&spawns, "stages").is_none()
            || entities.is_empty()
            || points.len() != wanted
            || !team_mode
        {
            return Variant::nil();
        }
        let red = StringName::from("red");
        let blue = StringName::from("blue");
        let (mut reds, mut blues) = (0_i64, 0_i64);
        for i in 0..points.len() {
            let tag = side_tag(&entities, &game, i as i64);
            reds += i64::from(tag == red);
            blues += i64::from(tag == blue);
        }
        if reds == 0 || blues == 0 {
            let mut left = VarDictionary::new();
            left.set(&red, reds);
            left.set(&blue, blues);
            return left.to_variant();
        }
        let mut stack = object(&game, "player_stack");
        let mut sites = VarDictionary::new();
        if let Some(mut list) = stack.as_ref().and_then(|s| object(s, "spawns")) {
            for site in list.call("sites", &[]).to::<AnyArray>().iter_shared() {
                if let Some(o) = as_object(&site) {
                    sites.set(&o.get("id"), &site);
                }
            }
        }
        for key in entities.keys_shared() {
            let i = int(&key);
            if i < 0 || i as usize >= points.len() {
                continue;
            }
            let Some(mut point) = points.get(i as usize).as_ref().and_then(as_object) else {
                continue;
            };
            let tag = side_tag(&entities, &game, i);
            let on = !tag.is_empty();
            point.set("enabled", &on.to_variant());
            let tags = point.get("tags");
            if on {
                let mut one: Array<StringName> = Array::new();
                one.push(&tag);
                tags.call("assign", &[one.to_variant()]);
            }
            let name = StringName::from(&point.get("name").stringify());
            let Some(mut site) = sites.get(&name.to_variant()).as_ref().and_then(as_object) else {
                continue;
            };
            site.set("enabled", &on.to_variant());
            if let Some(owner) = stack.as_mut() {
                let team = owner.call("_side_of_tags", &[tags]);
                site.set("team", &team);
            }
        }
        Variant::nil()
    }

    /// fc_native_lanes.gd: whether any reason already ends with this line.
    #[func]
    fn said(&self, why: AnyArray, line: GString) -> bool {
        crate::calls::hit("GSSimFcSideBits.said");
        why.iter_shared()
            .any(|said| said.stringify().to_string().ends_with(&line.to_string()))
    }

    /// fc_net_bridge_players.gd: the match's state to one peer, in ticks.
    #[func]
    pub(super) fn send_match_state(
        &self,
        mut bridge: Gd<Object>,
        peer: i64,
        _events: Variant,
        kind: i64,
    ) {
        crate::calls::hit("GSSimFcSideBits.send_match_state");
        let Some(mut node) = object(&bridge, "game").and_then(|g| object(&g, "match_node")) else {
            return;
        };
        let rate = object(&bridge, "net")
            .and_then(|n| object(&n, "config"))
            .map_or(0.0, |c| float(&c.get("tick_rate")));
        #[cfg(feature = "rank")]
        let left = crate::match_tick::seconds_remaining(&mut node);
        #[cfg(not(feature = "rank"))]
        let left = float(&node.call("seconds_remaining", &[]));
        let limit = object(&node, "rules").map_or(0, |r| int(&r.get("score_limit")));
        #[cfg(all(feature = "present", feature = "net_core"))]
        let body = crate::fatal_contact::event_wire::GSSimFcEventWire::write_match(
            int(&node.get("state")),
            (left * rate).round() as i64,
            int(&node.get("round_number")),
            limit,
        );
        #[cfg(not(all(feature = "present", feature = "net_core")))]
        let body = {
            let Some(mut events) = as_object(&_events) else {
                return;
            };
            let Ok(bytes) = events
                .call(
                    "write_match",
                    &[
                        int(&node.get("state")).to_variant(),
                        ((left * rate).round() as i64).to_variant(),
                        node.get("round_number"),
                        limit.to_variant(),
                    ],
                )
                .try_to::<PackedByteArray>()
            else {
                return;
            };
            bytes
        };
        crate::fatal_contact::send::event(&mut bridge, peer, kind, body);
    }

    /// fc_net_bridge_players.gd: the session a peer plays as, 0 for none.
    #[func]
    fn session_for_peer(&self, players_by_peer: AnyDictionary, peer: i64) -> i64 {
        crate::calls::hit("GSSimFcSideBits.session_for_peer");
        players_by_peer.get(peer).map_or(0, |v| int(&v))
    }

    /// fc_player_clip_rows.gd: whether the figure's script overrides no clip method, asked once.
    #[func]
    fn clip_figure_plain(&self, mut rows: Gd<Object>, hooks: Variant, methods: Variant) -> bool {
        crate::calls::hit("GSSimFcSideBits.clip_figure_plain");
        let Some(figure) = object(&rows, "figure") else {
            return true;
        };
        let id = figure.instance_id().to_i64();
        if int(&rows.get("_clip_figure")) != id {
            rows.set("_clip_figure", &id.to_variant());
            let mut base = figure.get("script");
            let wanted = StringName::from("GSHumanoidFigure");
            let mut found = None;
            while let Some(mut script) = as_object(&base) {
                if script.call("get_global_name", &[]).to::<StringName>() == wanted {
                    found = Some(base.clone());
                    break;
                }
                base = script.call("get_base_script", &[]);
            }
            let plain = match (found, as_object(&hooks)) {
                (Some(base), Some(mut hooks)) => !hooks
                    .call(
                        "overridden",
                        &[
                            figure.to_variant(),
                            base,
                            methods,
                            "remote clip rows".to_variant(),
                        ],
                    )
                    .booleanize(),
                _ => true,
            };
            rows.set("_clip_plain", &plain.to_variant());
        }
        rows.get("_clip_plain").booleanize()
    }

    /// fc_props.gd: the physics space the prop tools trace in, null without a world.
    #[func]
    fn space(&self, world: Option<Gd<Node3D>>) -> Variant {
        crate::calls::hit("GSSimFcSideBits.space");
        world_space(world)
    }

    /// fc_props.gd: a player's grab or gravity tool, made at first use.
    #[func]
    fn gun(&self, mut guns: VarDictionary, id: i64, script: Variant, spawner: Variant) -> Variant {
        crate::calls::hit("GSSimFcSideBits.gun");
        tool(&mut guns, id, &script, &spawner)
    }

    /// fc_props.gd: one prop tool request off the wire.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn act(
        &self,
        props: Gd<Object>,
        player: i64,
        action: i64,
        origin: Vector3,
        direction: Vector3,
        acts: AnyDictionary,
        phys: Variant,
        grav: Variant,
    ) -> bool {
        crate::calls::hit("GSSimFcSideBits.act");
        let Some(spawner) =
            object(&props, "spawner").filter(|s| s.get("authoritative").booleanize())
        else {
            return false;
        };
        let space = world_space(
            props
                .get("_world")
                .try_to::<Option<Gd<Node3D>>>()
                .ok()
                .flatten(),
        );
        if space.is_nil() {
            return false;
        }
        let is = |name: &str| acts.get(name).is_some_and(|v| int(&v) == action);
        let held = |map: &str, script: &Variant| {
            let mut guns: VarDictionary = props.get(map).to();
            as_object(&tool(&mut guns, player, script, &spawner.to_variant()))
        };
        let from = origin.to_variant();
        let along = direction.to_variant();
        let ok = |answer: Variant| as_object(&answer).is_some_and(|a| a.get("ok").booleanize());
        if is("GRAB") {
            let view = view_basis(direction).to_variant();
            held("_phys_guns", &phys)
                .is_some_and(|mut g| ok(g.call("grab", &[space, from, along, view])))
        } else if is("RELEASE") {
            held("_phys_guns", &phys).is_some_and(|mut g| !g.call("release", &[]).is_nil())
        } else if is("FREEZE") {
            held("_phys_guns", &phys).is_some_and(|mut g| ok(g.call("freeze_held", &[])))
        } else if is("PUNT") {
            held("_grav_guns", &grav)
                .is_some_and(|mut g| !g.call("punt", &[space, from, along]).is_nil())
        } else if is("PULL") {
            held("_grav_guns", &grav).is_some_and(|mut g| ok(g.call("pull", &[space, from, along])))
        } else {
            false
        }
    }

    /// fc_shot_targets.gd: file the living into the shot roster again when the roster changed.
    #[func]
    pub(crate) fn file_roster(
        &self,
        mut targets: Gd<Object>,
        mut registry: Gd<Object>,
        behaviours: AnyDictionary,
    ) {
        crate::calls::hit("GSSimFcSideBits.file_roster");
        if object(&targets, "_registry").map(|r| r.instance_id()) != Some(registry.instance_id()) {
            targets.set("_registry", &registry.to_variant());
            targets.set("_stale", &true.to_variant());
            let changed = Callable::from_object_method(&targets, "_on_roster_changed").to_variant();
            for (signal, unbound) in [("registered", 1), ("unregistered", 2)] {
                let call: Callable = changed.clone().call("unbind", &[unbound.to_variant()]).to();
                registry.connect(signal, &call);
            }
        }
        let count = behaviours.len() as i64;
        if !targets.get("_stale").booleanize() && int(&targets.get("_known")) == count {
            return;
        }
        let Some(mut roster) = object(&targets, "_roster") else {
            return;
        };
        let mut heard: VarDictionary = targets.get("_heard").to();
        for (health, call) in heard.iter_shared() {
            if let Some(mut health) = as_object(&health) {
                health.disconnect("alive_changed", &call.to::<Callable>());
            }
        }
        heard.clear();
        roster.call("clear", &[]);
        let living = Callable::from_object_method(&roster, "set_living").to_variant();
        let mut all = true;
        for behaviour in behaviours.values_shared() {
            let other = as_object(&behaviour);
            let identity = other.as_ref().and_then(|o| object(o, "identity"));
            let player = other.as_ref().and_then(|o| object(o, "player"));
            let (Some(identity), Some(player)) = (identity, player) else {
                all = false;
                continue;
            };
            if identity.get("predicted").booleanize() {
                continue;
            }
            let Some(mut health) = object(&player, "health") else {
                all = false;
                continue;
            };
            let net_id = identity.get("net_id");
            roster.call(
                "put",
                &[
                    net_id.clone(),
                    player.to_variant(),
                    behaviour.clone(),
                    health.get("alive"),
                ],
            );
            let call: Callable = living.clone().call("bind", &[net_id]).to();
            heard.set(&health.to_variant(), &call.to_variant());
            health.connect("alive_changed", &call);
        }
        targets.set("_stale", &(!all).to_variant());
        targets.set("_known", &count.to_variant());
    }

    /// maps/fc_map_survey.gd: which walkable patch each node is in, neighbours within a step joined.
    #[func]
    fn walk_parts(
        &self,
        n: i64,
        cell_nodes: AnyArray,
        heights: PackedFloat32Array,
        reach: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimFcSideBits.walk_parts");
        let heights = heights.as_slice();
        let mut parent: Vec<usize> = (0..heights.len()).collect();
        let n = n.max(0) as usize;
        let cells: Vec<Vec<usize>> = (0..cell_nodes.len())
            .map(|c| {
                let Some(list) = cell_nodes.get(c) else {
                    return Vec::new();
                };
                list.to::<AnyArray>()
                    .iter_shared()
                    .map(|v| int(&v) as usize)
                    .collect()
            })
            .collect();
        for cell in 0..(n * n).min(cells.len()) {
            let east = (cell % n + 1 < n).then_some(cell + 1);
            let south = (cell / n + 1 < n).then_some(cell + n);
            for other in [east, south].into_iter().flatten() {
                for &a in &cells[cell] {
                    for &b in cells.get(other).map_or(&[][..], Vec::as_slice) {
                        if (f64::from(heights[a]) - f64::from(heights[b])).abs() <= reach {
                            let ra = root_of(&mut parent, a);
                            let rb = root_of(&mut parent, b);
                            if ra != rb {
                                parent[ra] = rb;
                            }
                        }
                    }
                }
            }
        }
        (0..heights.len())
            .map(|i| root_of(&mut parent, i) as i32)
            .collect()
    }

    /// fc_rust_weapons.gd: true the first time a reason is seen.
    #[func]
    fn say_once(&self, mut said: VarDictionary, what: GString) -> bool {
        crate::calls::hit("GSSimFcSideBits.say_once");
        if said.contains_key(&what.to_variant()) {
            return false;
        }
        said.set(&what.to_variant(), true);
        true
    }
}

#[cfg(feature = "interp")]
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcShotTargets {}

#[cfg(feature = "interp")]
pub(crate) fn shot_roster(
    targets: &Gd<Object>,
    registry: Gd<Object>,
    behaviours: AnyDictionary,
) -> Variant {
    static TARGETS: crate::stock::Stock =
        crate::stock::Stock::new("fc_shot_targets.gd", &["roster", "_file"]);
    let hooks = TARGETS.own(targets);
    if !TARGETS.extends(targets) || hooks & 1 != 0 {
        return targets
            .clone()
            .call("roster", &[registry.to_variant(), behaviours.to_variant()]);
    }
    if hooks & 2 != 0 {
        targets
            .clone()
            .call("_file", &[registry.to_variant(), behaviours.to_variant()]);
    } else {
        GSSimFcSideBits {}.file_roster(targets.clone(), registry, behaviours);
    }
    targets.get("_roster")
}

#[cfg(feature = "interp")]
#[godot_api]
impl GSSimFcShotTargets {
    #[func(gd_self)]
    fn _on_roster_changed(this: Gd<Self>) {
        this.upcast::<Object>().set("_stale", &true.to_variant());
    }

    #[func(gd_self)]
    fn _file(this: Gd<Self>, registry: Gd<Object>, behaviours: AnyDictionary) {
        GSSimFcSideBits {}.file_roster(this.upcast(), registry, behaviours);
    }

    #[func(gd_self)]
    fn roster(this: Gd<Self>, registry: Gd<Object>, behaviours: AnyDictionary) -> Variant {
        let targets = this.upcast::<Object>();
        GSSimFcSideBits {}.file_roster(targets.clone(), registry, behaviours);
        targets.get("_roster")
    }

    #[func(gd_self)]
    fn ask(
        this: Gd<Self>,
        net: Gd<Object>,
        behaviours: AnyDictionary,
        eye: Vector3,
        aim: Vector3,
        shot: PackedFloat64Array,
    ) -> VarArray {
        let targets = this.upcast::<Object>();
        let (Some(registry), Some(mut interp)) =
            (object(&net, "registry"), object(&net, "interpolator"))
        else {
            return VarArray::new();
        };
        let Ok(roster) = shot_roster(&targets, registry, behaviours)
            .try_to::<Gd<crate::view_targets::GSSimViewRoster>>()
        else {
            return VarArray::new();
        };
        let property = StringName::from("net_position");
        #[cfg(feature = "net_core")]
        if let Some(native) = crate::gs_net::buffer_calls::stock_interpolator(&interp, 4) {
            return native
                .bind()
                .view_roster_targets(roster, property, eye, aim, shot);
        }
        interp
            .call(
                "view_roster_targets",
                &vslice![roster, property, eye, aim, shot],
            )
            .try_to()
            .unwrap_or_default()
    }
}
