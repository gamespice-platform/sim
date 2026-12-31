//! `GSSimPlaylotView`: what a Playlot client draws round the player each frame: the multi-tool on every hand, the
//! first-person arms, the player's own gun, the edit tool's box and the beams. The client's script opens and closes the
//! selector and builds a device; the rest is here.

use std::cell::RefCell;
use std::f32::consts::{PI, TAU};

use godot::builtin::AnyArray;
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{BoxMesh, Camera3D, GeometryInstance3D, MeshInstance3D, Node3D};
use godot::prelude::*;

use super::effects::facing;
use super::wrist::GSSimPlaylotWrist;
use super::{number, object};
use crate::names::{alive, held, names, read, read_dict, write};
use crate::stock::Stock;

names!(Keys {
    _arms_dressed_id,
    _arms_dressed_skins,
    _arms_down,
    _beams,
    _dress_view_arms,
    _holding,
    _make_multi_mount,
    _menu_is_open,
    _mode,
    _multi_cancel,
    _multi_held,
    _multi_held_for,
    _multi_hold_seconds,
    _multi_open,
    _multi_open_selector,
    _multi_temp,
    _pick,
    _prop_nets,
    _selection_box,
    _spawn_pick_name,
    _wrist,
    aim_direction,
    aim_fraction,
    arms_pivot,
    bridge,
    camera,
    carried,
    controller,
    def,
    detached_view,
    downed,
    edit_target,
    extent,
    eye_position,
    fx,
    game,
    grav_gun,
    hand_seat_offset,
    hands_fov,
    held,
    held_grip,
    held_props,
    is_grounded,
    is_scoped,
    kick,
    meta,
    multi_device,
    multi_fire,
    multi_mode,
    multi_mount_fire,
    multi_raised,
    node,
    on_arms,
    phys_gun,
    pitch,
    player,
    player_id,
    players,
    playlot,
    presentation,
    prop,
    samples_input,
    set_downed,
    set_mode,
    set_pick,
    set_raised,
    size_scale,
    skins,
    spawn,
    speed,
    state,
    tick,
    tint,
    tint_beam,
    tool,
    tool_beam,
    tool_mode,
    toy_view,
    velocity,
    view_arms,
    view_id,
    yaw,
    zee_view,
    zee_world,
});

/// The tool's modes in menu order (`PlaylotMultitool.MODES`) and their colours.
const MODES: [(&str, [f32; 3]); 6] = [
    ("phys", [0.25, 0.65, 1.0]),
    ("grav", [1.0, 0.55, 0.15]),
    ("impulse", [0.95, 0.9, 0.3]),
    ("spawn", [0.4, 1.0, 0.5]),
    ("remover", [1.0, 0.25, 0.25]),
    ("toolgun", [0.7, 0.45, 1.0]),
];
/// Seconds between looks for a mesh added late to the gun in hand.
const HELD_RESCAN: f64 = 0.5;
/// Where the eye's own beam starts, in the camera's frame.
const BEAM_OFFSET: Vector3 = Vector3::new(0.14, -0.16, -0.35);

/// zee's own first-person gun, whatever extends it.
static ZEE_VIEW: Stock = Stock::new("zee_view_model.gd", &[]);

type Obj = Gd<Object>;

/// The colour of mode `id`; one the tool does not have is pale blue.
fn colour(id: &str) -> Color {
    let [r, g, b] = MODES
        .iter()
        .find(|(mode, _)| *mode == id)
        .map_or([0.6, 0.8, 1.0], |(_, colour)| *colour);
    Color::from_rgb(r, g, b)
}

fn mode_index(id: &str) -> i64 {
    let at = MODES.iter().position(|(mode, _)| *mode == id);
    at.and_then(|at| i64::try_from(at).ok()).unwrap_or(-1)
}

fn mode_name(index: i64) -> Option<&'static str> {
    let at = usize::try_from(index).ok()?;
    MODES.get(at).map(|(mode, _)| *mode)
}

fn text(of: &Obj, name: &StringName) -> String {
    of.get(name).stringify().to_string()
}

fn wrist_of(device: &Gd<impl Inherits<Object>>, k: &Keys) -> Option<Gd<GSSimPlaylotWrist>> {
    held(device, &k._wrist)
}

/// The player's own gun: its meshes, and how they were last drawn.
#[derive(Default)]
struct InHand {
    gun: Option<InstanceId>,
    whole: bool,
    look_in: f64,
    meshes: Vec<Gd<GeometryInstance3D>>,
}

impl InHand {
    /// In first person the view model is the gun, so the copy on the body only casts its shadow: drawn, its barrel
    /// showed under the view model as a second gun. Third person and everybody else see it whole.
    fn present(&mut self, gun: Option<Gd<Node3D>>, whole: bool, delta: f64) {
        let Some(gun) = gun else {
            *self = Self::default();
            return;
        };
        self.look_in -= delta;
        let id = Some(gun.instance_id());
        if self.gun != id || self.whole != whole || self.look_in <= 0.0 {
            self.gun = id;
            self.whole = whole;
            self.look_in = HELD_RESCAN;
            self.meshes = gun
                .find_children_ex("*")
                .type_("GeometryInstance3D")
                .owned(false)
                .done()
                .iter_shared()
                .filter_map(|mesh| mesh.try_cast().ok())
                .collect();
        }
        let mode = if whole {
            ShadowCastingSetting::ON
        } else {
            ShadowCastingSetting::SHADOWS_ONLY
        };
        for mesh in &mut self.meshes {
            if mesh.is_instance_valid() && mesh.get_cast_shadows_setting() != mode {
                mesh.set_cast_shadows_setting(mode);
            }
        }
    }
}

/// What the last frame left for the next.
#[derive(Default)]
struct Kept {
    look: Vector2,
    arms_fov: f64,
    gun: InHand,
}

/// One client's view, held by it as `_drawn_view`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotView {
    k: Keys,
    kept: RefCell<Kept>,
}

#[godot_api]
impl GSSimPlaylotView {
    /// Opens the selector once the key has been down for the threshold, and puts a borrowed bracelet away.
    #[func]
    pub(super) fn multi_tick(&self, mut client: Obj, delta: f64) {
        crate::calls::hit("GSSimPlaylotView.multi_tick");
        let k = &self.k;
        if read::<bool>(&client, &k._multi_held) {
            let down = read::<f64>(&client, &k._multi_held_for) + delta;
            write(&mut client, &k._multi_held_for, down);
            if super::client::menu(&client) {
                client.call(&k._multi_cancel, &[]);
                return;
            }
            let waiting = !read::<bool>(&client, &k._multi_open)
                && held::<Object>(&client, &k.player).is_some();
            if waiting {
                let hold = number(&client.call(&k._multi_hold_seconds, &[]));
                if hold.is_some_and(|hold| down >= hold) {
                    client.call(&k._multi_open_selector, &[]);
                }
            }
        }
        if text(&client, &k.tool) == "spawn"
            && let Some(mut toy) = alive::<Object>(&client, &k.toy_view)
        {
            let pick = client.get(&k._spawn_pick_name);
            if toy.get(&k._pick) != pick {
                toy.call(&k.set_pick, &[pick]);
            }
        }
        if let Some(mut borrowed) = alive::<Node>(&client, &k._multi_temp)
            && !read::<bool>(&client, &k._multi_open)
            && wrist_of(&borrowed, k).is_some_and(|w| w.bind().raise_amount() <= 0.0)
        {
            borrowed.queue_free();
            client.set(&k._multi_temp, &Variant::nil());
        }
    }

    /// The devices: the first-person one's sway, and the ones on wrists (everyone else's, and the player's own in third
    /// person) with their mode, raise and kick.
    #[func]
    pub(super) fn multi_present(&self, mut client: Obj, delta: f64) {
        crate::calls::hit("GSSimPlaylotView.multi_present");
        let k = &self.k;
        let Some(game) = alive::<Object>(&client, &k.playlot) else {
            return;
        };
        self.feed(&client, delta);
        let mine = alive::<Object>(&client, &k.player);
        // Offline there is no server to say which mode: this client's own tool is the answer.
        if held::<Object>(&client, &k.bridge).is_none()
            && let Some(mut mine) = mine.clone()
        {
            let mode = mode_index(&text(&client, &k.tool));
            if read::<i64>(&mine, &k.multi_mode) != mode {
                write(&mut mine, &k.multi_mode, mode);
            }
        }
        for (_, who) in super::rows(&read_dict(&game, &k.players)) {
            let Some(mut who) = object(&who) else {
                continue;
            };
            let own = mine.as_ref().is_some_and(|mine| *mine == who);
            self.mount(&mut client, &mut who, own);
        }
    }

    /// The arms while the view is first person, on the camera's yaw, driven at the player's speed.
    #[func]
    pub(super) fn view_arms(&self, mut client: Obj, delta: f64) {
        crate::calls::hit("GSSimPlaylotView.view_arms");
        let k = &self.k;
        let (Some(mut arms), Some(mut player), Some(camera), Some(mut pivot)) = (
            alive::<Node3D>(&client, &k.view_arms),
            alive::<Object>(&client, &k.player),
            alive::<Camera3D>(&client, &k.camera),
            alive::<Node3D>(&client, &k.arms_pivot),
        ) else {
            return;
        };
        let view = super::client::mode(&player).to_string();
        let first = super::client::first(&client);
        // set_downed fits the held arms again every call, so only on a change.
        let down = first && read::<bool>(&player, &k.downed);
        if read::<bool>(&client, &k._arms_down) != down {
            write(&mut client, &k._arms_down, down);
            arms.call(&k.set_downed, &[down.to_variant()]);
        }
        let mut hands = alive::<Node3D>(&client, &k.zee_view).filter(|own| ZEE_VIEW.extends(own));
        if let Some(hands) = &mut hands
            && held::<Object>(&client, &k.held_grip).is_some()
        {
            // The weapon to the avatar's hand, not the hand to the weapon; sights up, the art's own aim hold.
            let aim = number(&hands.get("_aim_fraction")).unwrap_or(0.0);
            let seat: Vector3 = read(&client, &k.hand_seat_offset);
            hands.set_position(seat * (1.0 - aim) as f32);
        }
        let scoped = |hands: Gd<Node3D>| crate::gs_weapon::zee::aim::is_scoped(&hands.upcast());
        pivot.set_visible(first && !hands.is_some_and(scoped));
        // One transform write, not a position then a rotation (each derives the global transform again).
        let lens = camera.get_global_transform();
        let turned = Basis::from_axis_angle(Vector3::UP, lens.basis.get_euler().y);
        pivot.set_global_transform(Transform3D::new(turned, lens.origin));
        if player.get(&k.skins) != client.get(&k._arms_dressed_skins)
            || player.get(&k.player_id) != client.get(&k._arms_dressed_id)
        {
            client.call(&k._dress_view_arms, &[]);
        }
        let on_arms =
            |name| alive::<Node3D>(&client, name).filter(|device| read::<bool>(device, &k.on_arms));
        let own = on_arms(&k.toy_view);
        // Only the bracelet's own view goes through the arms' lens: a zee weapon in the hands is not lensed itself.
        self.arms_lens(&mut arms, own.as_ref());
        let speed = super::state_of(&player)
            .map_or(0.0, |state| crate::script_answers::stance(&state).speed)
            .to_variant();
        arms.call(&k.tick, &[speed, delta.to_variant()]);
        let worn = own.or_else(|| on_arms(&k._multi_temp));
        if let Some(mut wrist) = worn.and_then(|worn| wrist_of(&worn, k)) {
            wrist.bind_mut().wear(Some(arms));
        }
        let whole = !read::<bool>(&player, &k.samples_input)
            || view == "tp"
            || read::<bool>(&player, &k.detached_view);
        let gun = alive::<Node3D>(&player, &k.zee_world);
        self.kept.borrow_mut().gun.present(gun, whole, delta);
    }

    /// Sizes the edit tool's box to its target each frame, since a resize builds the mesh again (on a client, when the
    /// snapshot carrying the new size arrives, after the selection did).
    #[func]
    pub(super) fn selection_box(&self, mut client: Obj) {
        crate::calls::hit("GSSimPlaylotView.selection_box");
        let k = &self.k;
        if client.get(&k._selection_box).is_nil() {
            return;
        }
        let drawn = alive::<MeshInstance3D>(&client, &k._selection_box);
        let target = alive::<Node3D>(&client, &k.edit_target);
        let (Some(mut drawn), Some(target)) = (drawn, target) else {
            client.set(&k._selection_box, &Variant::nil());
            client.set(&k.edit_target, &Variant::nil());
            return;
        };
        if text(&client, &k.tool) != "toolgun" || text(&client, &k.tool_mode) != "edit" {
            drawn.queue_free();
            client.set(&k._selection_box, &Variant::nil());
            return;
        }
        self.fit_box(drawn, target);
    }

    /// Sizes `drawn`, a child of `target`, to the target's drawn mesh.
    #[func]
    fn fit_box(&self, mut drawn: Gd<MeshInstance3D>, target: Gd<Node3D>) {
        crate::calls::hit("GSSimPlaylotView.fit_box");
        let Some(mut cube) = drawn
            .get_mesh()
            .and_then(|mesh| mesh.try_cast::<BoxMesh>().ok())
        else {
            return;
        };
        let margin = Vector3::splat(0.08);
        if let Some(mesh) = target.try_get_node_as::<MeshInstance3D>("Mesh") {
            if mesh.get_mesh().is_some() {
                let bounds = mesh.get_aabb();
                cube.set_size(bounds.size * 1.08 + margin);
                let at = mesh.get_transform() * bounds.center();
                drawn.set_transform(Transform3D::new(Basis::IDENTITY, at));
            }
            return;
        }
        // A model prop's picture is a node tree, centred on the body: its catalogued extent (the box the hull was
        // fitted to) is the box to draw.
        if let Some(def) = held::<Object>(&target, &self.k.def) {
            let scale = number(&target.get(&self.k.size_scale)).unwrap_or(1.0) as f32;
            cube.set_size(self.extent_of(&def) * scale * 1.08 + margin);
            drawn.set_transform(Transform3D::IDENTITY);
        }
    }

    /// The beam to what is held, from the drawn camera. Offline the gun is local; connected, one per holder.
    #[func]
    pub(super) fn tool_beam(&self, client: Obj, eye: Vector3, forward: Vector3) {
        crate::calls::hit("GSSimPlaylotView.tool_beam");
        let k = &self.k;
        let Some(presentation) = held::<Object>(&client, &k.presentation) else {
            return;
        };
        let player = alive::<Node>(&client, &k.player);
        let toy = alive::<Node3D>(&client, &k.toy_view);
        if let Some(bridge) = held::<Object>(&client, &k.bridge) {
            self.beams(bridge, presentation, player, eye, forward, toy);
            return;
        }
        let Some(player) = player else {
            return;
        };
        let tool = text(&client, &k.tool);
        let carried = match tool.as_str() {
            "phys" if read::<bool>(&client, &k._holding) => {
                held::<Object>(&player, &k.phys_gun).and_then(|gun| held(&gun, &k.held))
            }
            "grav" => held::<Object>(&player, &k.grav_gun).and_then(|gun| held(&gun, &k.carried)),
            _ => None,
        };
        let body = carried
            .and_then(|prop: Obj| alive::<Node3D>(&prop, &k.node))
            .filter(|body| body.is_inside_tree());
        let Some(body) = body else {
            return;
        };
        let to = body.get_global_position();
        // The first-person device, or in third person the one on the body's wrist.
        let shown = |device: &Gd<Node3D>| device.is_visible();
        let device = toy.filter(shown).or_else(|| {
            let worn = alive::<Node3D>(&player, &k.multi_device);
            worn.filter(shown)
        });
        let from = self.palm(device.as_ref(), to);
        let from = from.unwrap_or_else(|| eye_start(eye, forward));
        let drawn = self.beam_from(presentation.clone(), from, to, 0);
        self.tint(presentation, drawn, colour(&tool));
    }

    /// One beam for each holder `bridge` knows, `mine` being this client's own player. How many.
    #[func]
    fn beams(
        &self,
        bridge: Obj,
        presentation: Obj,
        mine: Option<Gd<Node>>,
        eye: Vector3,
        forward: Vector3,
        mine_device: Option<Gd<Node3D>>,
    ) -> i64 {
        crate::calls::hit("GSSimPlaylotView.beams");
        let k = &self.k;
        let Some(game) = held::<Object>(&bridge, &k.game) else {
            return 0;
        };
        let held_props = super::rows(&read_dict(&bridge, &k.held_props));
        if held_props.is_empty() {
            return 0;
        }
        let players = crate::any_dict::read(read_dict(&game, &k.players));
        let nets = crate::any_dict::read(read_dict(&bridge, &k._prop_nets));
        let mut drawn = 0;
        for (session, net) in held_props {
            let key = StringName::from(&format!("u{session}"));
            let who = players.get(&key).and_then(|who| object(&who));
            let prop = nets
                .get(&net)
                .and_then(|net| object(&net))
                .and_then(|net| alive::<Node3D>(&net, &k.prop));
            let (Some(who), Some(prop)) = (who, prop) else {
                continue;
            };
            let to = prop.get_global_position();
            let own = mine
                .as_ref()
                .is_some_and(|mine| mine.instance_id() == who.instance_id());
            let device = if own {
                mine_device.clone()
            } else {
                alive(&who, &k.multi_device)
            };
            let device = device.filter(|d| d.is_instance_valid() && d.is_visible());
            // Every beam leaves the palm emitter of the tool that fires it, when that is on screen.
            let from = match self.palm(device.as_ref(), to) {
                Some(from) => from,
                None if own => eye_start(eye, forward),
                None => {
                    let at = super::hands::sight_line(&who).map_or(Vector3::ZERO, |(eye, _)| eye);
                    eye_start(at, to - at)
                }
            };
            let id = if own { 1 } else { who.instance_id().to_i64() };
            let beam = self.beam_from(presentation.clone(), from, to, id);
            // The holder's mode colours it: blue for the physics gun, orange for the gravity gun's carry.
            let mode = number(&who.get(&k.multi_mode)).map_or(-1, |mode| mode as i64);
            let mode = mode_name(mode).unwrap_or("phys");
            self.tint(presentation.clone(), beam, colour(mode));
            drawn += 1;
        }
        drawn
    }

    /// The beam `key` of `presentation` from `from` to `to` this frame. One node moved every frame, not one spawned:
    /// it lives 100 ms, and a spawn a frame would stack beams.
    #[func]
    fn beam_from(
        &self,
        presentation: Obj,
        from: Vector3,
        to: Vector3,
        key: i64,
    ) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimPlaylotView.beam_from");
        let k = &self.k;
        let mut fx = held::<Object>(&presentation, &k.fx)?;
        let along = to - from;
        let mut at = facing(from, along);
        // A metre down -Z, stretched: only Z, so the beam is as thin at thirty metres as at one.
        at.basis = at.basis * Basis::from_scale(Vector3::new(1.0, 1.0, along.length().max(0.001)));
        let mut kept = crate::any_dict::read(read_dict(&presentation, &k._beams));
        let live = kept
            .get(key)
            .and_then(|beam| object(&beam))
            .and_then(|beam| beam.try_cast::<Node3D>().ok())
            .filter(|beam| !beam.is_queued_for_deletion());
        if let Some(mut beam) = live {
            beam.set_global_transform(at);
            return Some(beam);
        }
        let with = [k.tool_beam.to_variant(), at.to_variant()];
        let fresh = fx.call(&k.spawn, &with);
        kept.set(key, &fresh);
        object(&fresh)?.try_cast().ok()
    }

    /// The beam from in front of the eye.
    #[func]
    fn beam_from_eye(
        &self,
        presentation: Obj,
        eye: Vector3,
        aim: Vector3,
        to: Vector3,
        key: i64,
    ) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimPlaylotView.beam_from_eye");
        self.beam_from(presentation, eye_start(eye, aim), to, key)
    }
}

/// Where a beam starts in front of an eye at `eye` looking along `aim`.
fn eye_start(eye: Vector3, aim: Vector3) -> Vector3 {
    facing(eye, aim) * BEAM_OFFSET
}

impl GSSimPlaylotView {
    /// The first-person device's sway from the player's own motion state.
    fn feed(&self, client: &Obj, delta: f64) {
        let k = &self.k;
        let state = alive::<Object>(client, &k.player)
            .and_then(|player| held::<Object>(&player, &k.controller))
            .and_then(|controller| held::<Object>(&controller, &k.state));
        let wrist = alive::<Object>(client, &k.toy_view).and_then(|toy| wrist_of(&toy, k));
        let (Some(state), Some(mut wrist)) = (state, wrist) else {
            return;
        };
        let radians =
            |name| number(&state.get(name)).map_or(0.0, |degrees| degrees.to_radians() as f32);
        let look = Vector2::new(radians(&k.yaw), radians(&k.pitch));
        let velocity: Vector3 = read(&state, &k.velocity);
        let grounded = crate::script_answers::stance(&state).grounded;
        let last = std::mem::replace(&mut self.kept.borrow_mut().look, look);
        let turned = (look.x - last.x + PI).rem_euclid(TAU) - PI;
        let turn = Vector2::new(turned, look.y - last.y);
        let local = Basis::from_axis_angle(Vector3::UP, -look.x) * velocity;
        wrist.bind_mut().feed(local, grounded, turn, delta);
    }

    fn mount(&self, client: &mut Obj, who: &mut Obj, own: bool) {
        let k = &self.k;
        let device = alive::<Node3D>(who, &k.multi_device);
        let mode = mode_name(read(who, &k.multi_mode));
        // Only those with the tool out, or with one to put away.
        if mode.is_none() && device.is_none() {
            return;
        }
        let mode = mode.filter(|_| !own || !super::client::first(client));
        let device = device.or_else(|| {
            mode?;
            client.call(&k._make_multi_mount, &[who.to_variant()]);
            alive(who, &k.multi_device)
        });
        let Some(mut device) = device else {
            return;
        };
        if device.is_visible() != mode.is_some() {
            device.set_visible(mode.is_some());
        }
        let Some(mode) = mode else {
            return;
        };
        if device.get(&k._mode).stringify().to_string() != mode {
            device.call(&k.set_mode, &[StringName::from(mode).to_variant()]);
        }
        let up: bool = read(who, &k.multi_raised);
        if wrist_of(&device, k).is_some_and(|wrist| wrist.bind().is_raised() != up) {
            device.call(&k.set_raised, &[up.to_variant()]);
        }
        let fired: i64 = read(who, &k.multi_fire);
        if fired != read::<i64>(who, &k.multi_mount_fire) {
            write(who, &k.multi_mount_fire, fired);
            let aim = super::hands::sight_line(who)
                .map_or(Vector3::ZERO, |(_, aim)| aim)
                .to_variant();
            device.call(&k.kick, &[aim]);
        }
    }

    /// Hands the arms the bracelet's field of view when it changed.
    fn arms_lens(&self, arms: &mut Gd<Node3D>, own: Option<&Gd<Node3D>>) {
        let k = &self.k;
        let fov = own.map_or(0.0, |own| read::<f64>(own, &k.hands_fov));
        let last = std::mem::replace(&mut self.kept.borrow_mut().arms_fov, fov);
        // Arms of a game's own may have no lens to set: nothing takes the write then.
        if (fov - last).abs() > 0.00001 {
            arms.set(&k.hands_fov, &fov.to_variant());
        }
    }

    /// The mouth of `device`'s emitter, its hold ring lit for a prop at `to`.
    fn palm(&self, device: Option<&Gd<Node3D>>, to: Vector3) -> Option<Vector3> {
        let device = device?;
        let mut wrist = wrist_of(device, &self.k)?;
        let mode = device.get(&self.k._mode).stringify().to_string();
        let tint = if mode_index(&mode) < 0 {
            Color::WHITE
        } else {
            colour(&mode)
        };
        wrist.bind_mut().hold_to(to, tint);
        let from = wrist.bind().muzzle();
        from
    }

    /// Colours `beam` through the script when it is not that colour already: its own materials are made there.
    fn tint(&self, mut presentation: Obj, beam: Option<Gd<Node3D>>, colour: Color) {
        let k = &self.k;
        let Some(beam) = beam else {
            return;
        };
        let same =
            beam.has_meta(&k.tint) && beam.get_meta(&k.tint).try_to::<Color>().ok() == Some(colour);
        if !same {
            let with = [beam.to_variant(), colour.to_variant()];
            presentation.call(&k.tint_beam, &with);
        }
    }

    /// A catalogued prop's box. No side is under 5 cm: the numbers come from a file an operator wrote.
    fn extent_of(&self, def: &Obj) -> Vector3 {
        let meta = read_dict(def, &self.k.meta);
        let sides = crate::any_dict::read(meta).get(&self.k.extent);
        let sides: Vec<f32> = sides
            .and_then(|sides| sides.try_to::<AnyArray>().ok())
            .map(crate::any_dict::array)
            .into_iter()
            .flat_map(|sides| sides.iter_shared().collect::<Vec<_>>())
            .map(|side| number(&side).unwrap_or(0.0).max(0.05) as f32)
            .collect();
        match sides[..] {
            [x, y, z] => Vector3::new(x, y, z),
            _ => Vector3::ONE,
        }
    }
}
