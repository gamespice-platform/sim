//! game-zombie-zone's survivors as drawn: `ZzPlayer.present_body` and the loop of `ZzClient.present_frame`. The
//! figure and tag state is worked out here and written to the nodes; a method a game overrode is called instead.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::stock::Stock;
use godot::builtin::math::ApproxEq;
use godot::classes::{Node, Node3D, Script, Time};
use godot::prelude::*;

use crate::fitting_code::FittingNames;
#[cfg(feature = "survivors")]
use crate::player_present::crowd;

pub(crate) mod box_pose;
pub(crate) mod figure;
mod tags;
use figure::{Crowd, Mirrored, Posed};
use tags::TagRows;

/// `ZzPlayer.SCRIPT_HOOKS`, one bit each.
const OWN_BODY: i64 = 1;
const OWN_TAG: i64 = 1 << 1;
const OWN_HELD: i64 = 1 << 2;
const OWN_ATLAS: i64 = 1 << 3;
const OWN_ALIVE: i64 = 1 << 4;
const OWN_DOWN: i64 = 1 << 5;
const OWN_CRAWLING: i64 = 1 << 6;
const OWN_HOLSTERED: i64 = 1 << 7;
const OWN_HEALTH: i64 = 1 << 8;

const BEACON_PERIOD: f64 = 2.0;
static PLAYER: Stock = Stock::new(
    "zz_player.gd",
    &[
        "present_body",
        "present_tag",
        "_present_held",
        "_atlas",
        "is_alive",
        "is_down",
        "is_crawling",
        "is_holstered",
        "real_health",
        "is_up",
    ],
);
static MAKERS: Stock = Stock::new("zz_player.gd", &["_make_figure", "_make_tag"]);
fn child(player: &mut Gd<Object>, tag: bool) -> Option<Gd<Object>> {
    let (method, property, label, bit) = if tag {
        ("_make_tag", "_tag", "HealthTag", 2)
    } else {
        ("_make_figure", "figure", "Figure", 1)
    };
    if !MAKERS.extends(player) || MAKERS.own(player) & bit != 0 {
        return player.call(method, &[]).try_to().ok();
    }
    let mut class = if tag {
        try_load::<Script>("res://addons/gs_ui/hud/gs_health_tag.gd").ok()?
    } else {
        crate::stock::constant(player, "ZzFigure")?
            .try_to::<Gd<Script>>()
            .ok()?
    };
    let mut child = class.call("new", &[]).try_to::<Gd<Node>>().ok()?;
    player.set(property, &child.to_variant());
    child.set_name(label);
    player.clone().try_cast::<Node>().ok()?.add_child(&child);
    Some(child.upcast())
}

pub(crate) fn atlas_of(player: &Gd<Object>) -> Option<GString> {
    let class = crate::stock::constant(player, "ZzAvatars")?
        .try_to::<Gd<Script>>()
        .ok()?;
    let constants = class.get_script_constant_map();
    let skins = constants.get("SKINS")?.try_to::<Array<StringName>>().ok()?;
    let atlases = constants
        .get("SKIN_ATLASES")?
        .try_to::<Array<GString>>()
        .ok()?;
    let mut chosen = name(player, "class_skin");
    if chosen.is_empty()
        && let Some(avatar) = object(player, "avatar")
        && avatar.get("schema_id") == constants.get("SCHEMA_ID")?
        && let Ok(parts) = avatar.get("parts").try_to::<VarDictionary>()
    {
        chosen = parts
            .get(&constants.get("SLOT_SKIN")?)
            .and_then(|id| id.try_to().ok())
            .unwrap_or_default();
    }
    let index = skins
        .iter_shared()
        .position(|skin| skin == chosen)
        .unwrap_or_else(|| {
            let count = constants
                .get("STOCK_COUNT")
                .map_or(6, |n| n.to::<i64>())
                .max(1) as usize;
            (name(player, "player_id")
                .to_string()
                .to_variant()
                .hash_u32()
                & 0x7fffffff) as usize
                % count
        });
    atlases.get(index)
}

/// The script's own numbers, from the bind.
#[derive(Clone, Default)]
struct Bound {
    life_dead: i64,
    life_down: i64,
    mode_ground: i64,
    body_height: f64,
    crawl_speed_min: f64,
    pose_crawl: Variant,
    fire_wrap: i64,
    view_legs: i64,
    view_third: i64,
    near_eye: f64,
}

struct Atlas {
    skin: StringName,
    avatar: Variant,
    id: StringName,
    path: Variant,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzPresent {
    bound: Bound,
    // Borrowed only between calls into script, so a method a game overrode may call back in.
    hooks: RefCell<HashMap<InstanceId, i64>>,
    atlases: RefCell<HashMap<InstanceId, Atlas>>,
    /// Whether a figure's or a person's script is the one `figure` reads.
    stock: RefCell<HashMap<InstanceId, bool>>,
    figures: RefCell<HashMap<InstanceId, Posed>>,
    mirrored: RefCell<HashMap<InstanceId, Mirrored>>,
    #[init(val = FittingNames::new())]
    fittings: FittingNames,
}

fn int(of: &Gd<Object>, name: &str) -> i64 {
    of.get(name).try_to_relaxed::<i64>().unwrap_or(0)
}

fn number(of: &Gd<Object>, name: &str) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

fn flag(of: &Gd<Object>, name: &str) -> bool {
    of.get(name).booleanize()
}

fn name(of: &Gd<Object>, property: &str) -> StringName {
    of.get(property)
        .try_to_relaxed::<StringName>()
        .unwrap_or_default()
}

fn object(of: &Gd<Object>, property: &str) -> Option<Gd<Object>> {
    of.get(property)
        .try_to::<Gd<Object>>()
        .ok()
        .filter(|o| o.is_instance_valid())
}

fn ask(of: &mut Gd<Object>, method: &str, with: &[Variant]) -> bool {
    of.call(method, with).booleanize()
}

#[godot_api]
impl GSSimZzPresent {
    /// [param with]: life dead, life down, ground mode, body height, crawl speed, the crawl pose, the fire counter's
    /// wrap, the legs and third-person views, and how near an eye a body is not drawn.
    #[func]
    fn bind(&mut self, with: VarArray) {
        crate::calls::hit("GSSimZzPresent.bind");
        let at = |i: usize| with.get(i).unwrap_or_default();
        let whole = |i: usize| at(i).try_to_relaxed::<i64>().unwrap_or(0);
        let real = |i: usize| at(i).try_to_relaxed::<f64>().unwrap_or(0.0);
        self.bound = Bound {
            life_dead: whole(0),
            life_down: whole(1),
            mode_ground: whole(2),
            body_height: real(3),
            crawl_speed_min: real(4),
            pose_crawl: at(5),
            fire_wrap: whole(6),
            view_legs: whole(7),
            view_third: whole(8),
            near_eye: real(9),
        };
    }

    /// `ZzPlayer.present_body` of one survivor.
    #[func]
    pub(crate) fn body(
        &self,
        mut player: Gd<Object>,
        hidden: bool,
        at: Vector3,
        team_colour: Color,
        own_legs: bool,
        batch: Variant,
    ) -> bool {
        crate::calls::hit("GSSimZzPresent.body");
        let hooks = self.hooks(&mut player);
        self.draw(
            &mut player,
            hooks,
            hidden,
            at,
            team_colour,
            own_legs,
            &batch,
            None,
        )
    }

    /// `ZzPlayer.present_tag` of one survivor.
    #[func]
    fn tag(&self, mut player: Gd<Object>, shown: bool, at: Vector3, batch: Variant) {
        crate::calls::hit("GSSimZzPresent.tag");
        let hooks = self.hooks(&mut player);
        let mut tags = TagRows::default();
        self.label(&mut player, hooks, shown, at, &mut tags);
        tags.write(&batch);
    }

    /// The rest of `ZzFigure.show_box` once it has built the crate.
    #[func]
    fn pose_box(mut figure: Gd<Object>, carrying: i64, deploying: f64, out: bool) {
        crate::calls::hit("GSSimZzPresent.pose_box");
        box_pose::pose(&mut figure, carrying, deploying, out);
    }

    /// Every survivor of [param players] for one frame; the caller flushes the two batches. Returns how many were drawn.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn frame(
        &self,
        players: VarDictionary,
        own: Option<Gd<Object>>,
        first_person: bool,
        delta: f64,
        watched: Option<Gd<Object>>,
        own_legs: bool,
        networked: bool,
        team_colour: Color,
        camera: bool,
        batch: Variant,
        tag_batch: Variant,
    ) -> i64 {
        crate::calls::hit("GSSimZzPresent.frame");
        let own_id = own.as_ref().map(|o| o.instance_id());
        let watched_id = watched.as_ref().map(|o| o.instance_id());
        let eye = own
            .as_ref()
            .filter(|_| first_person)
            .and_then(|o| o.clone().try_cast::<Node3D>().ok())
            .filter(|o| o.is_inside_tree())
            .map(|o| o.get_global_position());
        let mut shown = 0;
        let mut crowd = Crowd::default();
        let mut tags = TagRows::default();
        for value in players.values_array().iter_shared() {
            let Ok(node) = value.try_to::<Gd<Node3D>>() else {
                continue;
            };
            if !node.is_instance_valid() || !node.is_inside_tree() {
                continue;
            }
            let id = node.instance_id();
            let mine = own_id == Some(id);
            let followed = watched_id == Some(id);
            let remote = networked && !mine;
            let mut player = node.clone().upcast::<Object>();
            let hooks = self.hooks(&mut player);
            // Your own body is drawn at the clock's render position, the others where their nodes stand.
            let at = match object(&player, "controller").filter(|_| !remote) {
                #[cfg(all(
                    feature = "killview",
                    feature = "motor",
                    feature = "players",
                    feature = "events",
                    feature = "weapon",
                    feature = "present"
                ))]
                Some(controller) => {
                    crate::player_controller::controller_draw::render_position(controller)
                }
                #[cfg(not(all(
                    feature = "killview",
                    feature = "motor",
                    feature = "players",
                    feature = "events",
                    feature = "weapon",
                    feature = "present"
                )))]
                Some(mut controller) => controller
                    .call("render_position", &[])
                    .try_to::<Vector3>()
                    .unwrap_or_else(|_| node.get_global_position()),
                None => node.get_global_position(),
            };
            let legs =
                mine && first_person && own_legs && !followed && self.alive(&mut player, hooks);
            let mut hidden = (mine && first_person && !legs) || followed;
            // A body standing in your head is not drawn: from the eye it is a wall of skin and hair.
            if let Some(eye) = eye.filter(|_| !mine) {
                let flat = Vector2::new(at.x - eye.x, at.z - eye.z);
                if f64::from(flat.length()) < self.bound.near_eye {
                    hidden = true;
                }
            }
            let drawn = if hooks & OWN_BODY != 0 {
                let with = [
                    hidden.to_variant(),
                    at.to_variant(),
                    team_colour.to_variant(),
                    legs.to_variant(),
                    batch.clone(),
                ];
                ask(&mut player, "present_body", &with)
            } else {
                self.draw(
                    &mut player,
                    hooks,
                    hidden,
                    at,
                    team_colour,
                    legs,
                    &batch,
                    Some(&mut crowd),
                )
            };
            shown += i64::from(drawn);
            // The others' names and health over their heads; your own, never.
            let named = drawn && !mine && !followed && camera;
            if hooks & OWN_TAG != 0 {
                player.call(
                    "present_tag",
                    &[named.to_variant(), at.to_variant(), tag_batch.clone()],
                );
            } else {
                self.label(&mut player, hooks, named, at, &mut tags);
            }
            // A beacon is an admin's rare flag: nothing to do without one, or a marker to take away.
            if flag(&player, "beacon") || object(&player, "beacon_marker").is_some() {
                self.beacon(&mut player, hooks, delta, at, mine && first_person);
            }
        }
        crowd.animate(&batch);
        tags.write(&tag_batch);
        shown
    }
}

impl GSSimZzPresent {
    fn hooks(&self, player: &mut Gd<Object>) -> i64 {
        let Some(script) = player.get_script() else {
            return 0;
        };
        let key = script.instance_id();
        if let Some(found) = self.hooks.borrow().get(&key) {
            return *found;
        }
        let found = if PLAYER.extends(player) {
            i64::from(PLAYER.own(player))
        } else {
            player
                .call("_script_hooks", &[])
                .try_to_relaxed()
                .unwrap_or(0)
        };
        self.hooks.borrow_mut().insert(key, found);
        found
    }

    /// The ring and column of a marked survivor. A game's own `present_beacon` is called instead.
    fn beacon(
        &self,
        player: &mut Gd<Object>,
        hooks: i64,
        delta: f64,
        at: Vector3,
        local_view: bool,
    ) {
        if player.has_method("present_beacon") {
            let with = [
                delta.to_variant(),
                at.to_variant(),
                local_view.to_variant(),
                BEACON_PERIOD.to_variant(),
            ];
            player.call("present_beacon", &with);
            return;
        }
        #[cfg(feature = "survivors")]
        {
            let on = flag(player, "beacon") && self.alive(player, hooks);
            if let Some(mut marker) = crowd::marker(player, on, &[]) {
                crowd::beacon(&mut marker, at, local_view, delta);
            }
        }
    }

    fn alive(&self, player: &mut Gd<Object>, hooks: i64) -> bool {
        if hooks & OWN_ALIVE != 0 {
            return ask(player, "is_alive", &[]);
        }
        int(player, "life") != self.bound.life_dead
            && object(player, "health").is_none_or(|h| flag(&h, "alive"))
    }

    fn down(&self, player: &mut Gd<Object>, hooks: i64) -> bool {
        if hooks & OWN_DOWN != 0 {
            return ask(player, "is_down", &[]);
        }
        int(player, "life") == self.bound.life_down
    }

    fn crawling(&self, player: &mut Gd<Object>, hooks: i64) -> bool {
        if hooks & OWN_CRAWLING != 0 {
            return ask(player, "is_crawling", &[]);
        }
        let now = Time::singleton().get_ticks_msec() as i64;
        self.down(player, hooks)
            && (int(player, "_crawl_ticks") > 0 || now < int(player, "_seen_moving_until"))
            && crate::zz_own::can_crawl_now(player)
    }

    fn holstered(&self, player: &mut Gd<Object>, hooks: i64) -> bool {
        if hooks & OWN_HOLSTERED != 0 {
            return ask(player, "is_holstered", &[]);
        }
        let Some(mut rules) = object(player, "downed_rules") else {
            return false;
        };
        self.crawling(player, hooks)
            && ask(
                &mut rules,
                "holstered",
                std::slice::from_ref(&self.bound.pose_crawl),
            )
    }

    /// The skin's atlas, asked of the script again only when what picks it changed.
    fn atlas(&self, player: &mut Gd<Object>, hooks: i64) -> Variant {
        if hooks & OWN_ATLAS != 0 {
            return player.call("_atlas", &[]);
        }
        let skin = name(player, "class_skin");
        let avatar = player.get("avatar");
        let id = name(player, "player_id");
        if let Some(a) = self.atlases.borrow().get(&player.instance_id())
            && a.skin == skin
            && a.avatar == avatar
            && a.id == id
        {
            return a.path.clone();
        }
        let path = atlas_of(player).map(|p| p.to_variant()).unwrap_or_default();
        self.atlases.borrow_mut().insert(
            player.instance_id(),
            Atlas {
                skin,
                avatar,
                id,
                path: path.clone(),
            },
        );
        path
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        player: &mut Gd<Object>,
        hooks: i64,
        hidden: bool,
        at: Vector3,
        team_colour: Color,
        own_legs: bool,
        batch: &Variant,
        crowd: Option<&mut Crowd>,
    ) -> bool {
        let shown = !hidden && self.alive(player, hooks) && !flag(player, "watching");
        let mut figure = match object(player, "figure") {
            Some(figure) => figure,
            None => {
                if !shown {
                    return false;
                }
                let Some(figure) = child(player, false) else {
                    return false;
                };
                figure
            }
        };

        let atlas = self.atlas(player, hooks);
        let colour = figure
            .get("team_colour")
            .try_to::<Color>()
            .unwrap_or_default();
        if figure.get("atlas") != atlas || !colour.approx_eq(&team_colour) {
            let seed = godot::global::hash(&player.get("player_id"));
            figure.set("look_seed", &seed.to_variant());
            let with = [
                self.bound.body_height.to_variant(),
                atlas,
                team_colour.to_variant(),
            ];
            figure.call("build", &with);
        }

        figure.set("visible", &shown.to_variant());
        if !shown {
            return false;
        }

        // Your own legs in first person (cl_legs): the figure shrinks head and torso away.
        if let Some(mut person) = object(&figure, "person") {
            let view = if own_legs {
                self.bound.view_legs
            } else {
                self.bound.view_third
            };
            person.set("first_person", &view.to_variant());
        }
        if hooks & OWN_HELD != 0 {
            player.call("_present_held", &[]);
        } else {
            self.held(player, hooks, &mut figure, own_legs);
        }
        if own_legs && let Some(mut held) = object(&figure, "held") {
            held.set("visible", &false.to_variant());
        }

        let Some(controller) = object(player, "controller") else {
            return true;
        };
        let Some(state) = object(&controller, "state") else {
            return true;
        };
        let velocity = state
            .get("velocity")
            .try_to::<Vector3>()
            .unwrap_or(Vector3::ZERO);
        let speed = f64::from(Vector2::new(velocity.x, velocity.z).length());
        let down = self.down(player, hooks);

        // A body nobody simulates here shows its crawl from the speed it is drawn at.
        if down && speed > self.bound.crawl_speed_min {
            let until = Time::singleton().get_ticks_msec() as i64 + 250;
            player.set("_seen_moving_until", &until.to_variant());
        }

        let Ok(mut motion) = player
            .get("_motion")
            .try_to::<Dictionary<GString, Variant>>()
        else {
            return true;
        };
        let mut state_call = state.clone();
        let sliding = !down && ask(&mut state_call, "is_sliding", &[]);
        let crawling = down && self.crawling(player, hooks);
        let mut put = |key: &str, value: Variant| {
            motion.set(&GString::from(key), &value);
        };
        put(
            "on_floor",
            (crate::fps_state::value::<i64>(&state, "mode") == self.bound.mode_ground).to_variant(),
        );
        put("vertical", f64::from(velocity.y).to_variant());
        put(
            "crouched",
            (crate::fps_state::value::<f64>(&state, "crouch_fraction") > 0.5).to_variant(),
        );
        put("sliding", sliding.to_variant());
        put("downed", down.to_variant());
        put("propped", (down && !crawling).to_variant());
        put(
            "sprinting",
            (!down && flag(&state, "sprinting")).to_variant(),
        );
        // The view's pitch bends the figure's spine and gun arm.
        put("aim", number(&state, "pitch").to_radians().to_variant());

        self.set_motion(&mut figure, &motion);
        let yaw = crate::fps_state::value::<f64>(&state, "yaw").to_radians();
        self.pose(&mut figure, at, yaw, speed, batch, crowd);

        let using = name(player, "using");
        let defib = using == "defib";
        if defib || object(&figure, "_defib").is_some() {
            self.show_defib(&mut figure, defib);
        }
        let carried = int(player, "carried_count");
        if carried > 0 || object(&figure, "_pack").is_some() {
            let fraction = if using == "deploy" {
                number(player, "use_fraction")
            } else {
                0.0
            };
            self.show_box(&mut figure, carried, fraction, player.get("box_out"));
        }
        true
    }

    /// `ZzPlayer._present_held`: what is in the hands, from the rig this machine runs or the mirrored fields.
    fn held(&self, player: &mut Gd<Object>, hooks: i64, figure: &mut Gd<Object>, own_legs: bool) {
        let rig = object(player, "weapons").or_else(|| {
            let node = player.clone().try_cast::<Node>().ok()?;
            node.get_node_or_null("Weapons")
                .map(|n| n.upcast::<Object>())
        });
        let arsenal = rig.as_ref().and_then(|r| object(r, "arsenal"));

        let mut id = StringName::default();
        let mut switching = false;
        let mut reloading = false;
        let mut fired = 0;
        let mut kind = 0;
        let mut fitted = 0;
        if let (Some(rig), Some(arsenal)) = (rig.as_ref(), arsenal) {
            if let Ok(def) = crate::held_slot::current_def(&arsenal).try_to::<Gd<Object>>() {
                id = name(&def, "id");
            }
            switching = crate::held_slot::is_switching(&arsenal);
            reloading = crate::held_slot::is_reloading(&arsenal);
            if id != StringName::default() && object(&arsenal, "attachments").is_some() {
                fitted = self.fitted_code(player, &arsenal, &id);
            }
            let wrap = self.bound.fire_wrap.max(1);
            let seq = int(rig, "fire_seq") % wrap;
            let seen = int(player, "_seen_fire_seq");
            fired = if seen >= 0 {
                (seq - seen).rem_euclid(wrap)
            } else {
                0
            };
            if seq != seen {
                player.set("_seen_fire_seq", &seq.to_variant());
            }
            kind = int(rig, "fire_kind");
        } else if flag(player, "mirrored") {
            let slot = int(player, "mirror_slot");
            id = self.held_by_slot(player, slot);
            switching = flag(player, "mirror_switching");
            reloading = flag(player, "mirror_reloading");
            fired = int(player, "mirror_fired");
            kind = int(player, "mirror_fire_kind");
            fitted = int(player, "mirror_fitted");
        }

        if int(player, "mirror_fired") != 0 {
            player.set("mirror_fired", &0i64.to_variant());
        }
        let held = if self.holstered(player, hooks) {
            StringName::default()
        } else {
            id
        };
        self.hold(figure, held, switching, reloading, own_legs);
        self.fitted(figure, fitted);
        if fired > 0 {
            self.fired(figure, fired, kind);
        }
    }

    /// `ZzPlayer.present_tag`: the name and health pill over a drawn body.
    fn label(
        &self,
        player: &mut Gd<Object>,
        hooks: i64,
        shown: bool,
        at: Vector3,
        tags: &mut TagRows,
    ) {
        let tag = object(player, "_tag");
        if !shown {
            if let Some(mut tag) = tag {
                tag.set("visible", &false.to_variant());
            }
            return;
        }
        let tag = match tag {
            Some(tag) => tag,
            None => {
                let Some(tag) = child(player, true) else {
                    return;
                };
                tag
            }
        };
        let health = object(player, "health");
        let real = if hooks & OWN_HEALTH != 0 {
            player
                .call("real_health", &[])
                .try_to_relaxed::<f64>()
                .unwrap_or(0.0)
        } else {
            (health.as_ref().map_or(0.0, |h| number(h, "health")) - number(player, "temp_health"))
                .max(0.0)
        };
        let fraction = real / health.map_or(1.0, |h| number(&h, "max_health")).max(1.0);
        let above = at + Vector3::new(0.0, self.bound.body_height as f32 + 0.35, 0.0);
        tags.push(
            tag.to_variant(),
            above,
            fraction,
            player.get("display_name"),
        );
    }
}
