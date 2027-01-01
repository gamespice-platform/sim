//! `GSSimNameTags`: the name and health tags over every remote body, one call a frame (Fatal Contact). It reads the
//! bodies, judges, hides, fades and places their tags; the script makes a tag and writes its text and bar when one of
//! them changed.

use crate::remote_render::{TagSlot, place_slot, rows_of};
use crate::roster_tick::field;
use crate::tag_judge::TagView;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_present::nametag::{Verdict, judge};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Seconds a team-mate's bar stays up after a hit, and an age past every hit and hover.
const HURT_SEC: f64 = 3.0;
const LONG_AGO: f64 = 999.0;
/// Health lost in one frame that counts as a hit.
const HIT: f64 = 0.01;

thread_local! {
    /// The script's rules were written since the tags last read them.
    static RULES_DUE: Cell<bool> = const { Cell::new(false) };
}

/// Has the next step read the script's rules again.
pub(crate) fn rules_changed() {
    RULES_DUE.set(true);
}

struct Names {
    health: StringName,
    alive: StringName,
    max_health: StringName,
    team: StringName,
    player_id: StringName,
    display_name: StringName,
    body_mesh: StringName,
    shown_fraction: StringName,
    trail_fraction: StringName,
    fade: StringName,
}

impl Default for Names {
    fn default() -> Self {
        Self {
            health: "health".into(),
            alive: "alive".into(),
            max_health: "max_health".into(),
            team: "team".into(),
            player_id: "player_id".into(),
            display_name: "display_name".into(),
            body_mesh: "body_mesh".into(),
            shown_fraction: "shown_fraction".into(),
            trail_fraction: "trail_fraction".into(),
            fade: "fade".into(),
        }
    }
}

/// What the script last wrote on a tag.
#[derive(Clone, PartialEq)]
struct Told {
    fraction: f64,
    bar: bool,
    named: bool,
    friend: bool,
    name: GString,
}

/// A tag to draw this frame.
struct Draw {
    told: Told,
    opacity: f64,
    scale: f64,
    at: Vector3,
}

struct Body {
    id: InstanceId,
    /// A body's own rules in script, asked in place of the ones here.
    own: Option<Callable>,
    tag: Option<Gd<Node3D>>,
    slot: TagSlot,
    /// Below 0 until read, and while nobody could see its bar.
    last_health: f64,
    hurt_age: f64,
    hover_age: f64,
    /// None while hidden.
    told: Option<Told>,
    opacity: f64,
    /// Its bar has not reached its mark.
    easing: bool,
}

impl Body {
    fn tag(&mut self) -> Option<&mut Gd<Node3D>> {
        if self.tag.as_ref().is_some_and(|t| !t.is_instance_valid()) {
            self.tag = None;
        }
        self.tag.as_mut()
    }

    fn hide(&mut self) {
        if self.told.take().is_some()
            && let Some(tag) = self.tag()
        {
            tag.set_visible(false);
        }
    }

    /// Ages the last look by a frame, or starts it over with the crosshair on the body.
    fn hover(&mut self, view: &mut TagView, node: &Gd<Node3D>, feet: Vector3, frame: &Frame) {
        if !view.rules.hovers() {
            return;
        }
        self.hover_age = if view.under_cursor(node, feet, frame.height) {
            0.0
        } else {
            self.hover_age + frame.delta
        };
    }

    /// Ages the last hit by a frame, and takes a new one.
    fn feel(&mut self, health: f64, delta: f64) {
        if self.last_health >= 0.0 && health < self.last_health - HIT {
            self.hurt_age = 0.0;
        }
        self.last_health = health;
        self.hurt_age += delta;
    }
}

/// Who is looking, for one frame.
struct Frame {
    delta: f64,
    viewer_id: i64,
    viewer_team: i64,
    height: f64,
}

/// Asks a rule override: the callable, two flags and a distance in, the answer and a distance out.
type Ask<'a> = dyn FnMut(&Callable, bool, bool, f64) -> (Answer, f64) + 'a;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNameTags {
    /// Shared with the step under way, which holds neither while it calls into script.
    view: Rc<RefCell<TagView>>,
    names: Rc<Names>,
    bodies: Vec<Body>,
    fc: Option<(Gd<Object>, Gd<Object>)>,
    /// The script's own hash of what else it writes on a tag (colours, the bar's size).
    look: i64,
    modes: PackedInt64Array,
    numbers: PackedFloat64Array,
    /// Seconds since the crosshair left the body whose own rules are being asked.
    asked_age: f64,
}

/// What a body's own rules answered: bar 1 and name 2, the opacity, and what its distance leaves of it.
type Answer = Vector3;

impl GSSimNameTags {
    /// What the tag of `body` draws this frame; None hides it. `own` answers in place of the rules.
    fn judge(
        view: &RefCell<TagView>,
        names: &Names,
        body: &mut Body,
        frame: &Frame,
        ask: &mut Ask<'_>,
    ) -> Option<Draw> {
        let node: Gd<Node3D> = Gd::try_from_instance_id(body.id).ok()?;
        if !node.is_inside_tree() {
            return None;
        }
        let script = node.clone().upcast::<Object>();
        let team: i64 = field(&script, &names.team)?;
        let sided = frame.viewer_team > 0 && team == frame.viewer_team;
        let mesh: Option<Gd<Node3D>> = field(&script, &names.body_mesh);
        let root = node.get_global_position();
        let over = mesh.as_ref().map_or(root, |m| m.get_global_position());
        // Nearly every enemy is nowhere near the crosshair and asks nothing more of its script. The hits it takes
        // meanwhile are not for showing later.
        if !sided && body.own.is_none() {
            let mut view = view.borrow_mut();
            body.hover(&mut view, &node, over, frame);
            let shown = view.rules.enemy(body.hover_age);
            if !shown.bar && !shown.named {
                body.last_health = -1.0;
                return None;
            }
        }
        let id: i64 = field(&script, &names.player_id)?;
        let friend = sided && id != frame.viewer_id;
        let health: Gd<Object> = field(&script, &names.health)?;
        let now: f64 = field(&health, &names.health)?;
        body.feel(now, frame.delta);
        let most: f64 = field(&health, &names.max_health)?;
        if most <= 0.0
            || !field::<bool>(&health, &names.alive)?
            || mesh.is_some_and(|m| !m.is_visible_in_tree())
        {
            return None;
        }
        let (bar, named, opacity) = if let Some(own) = &body.own {
            let (said, age) = ask(own, friend, body.hurt_age < HURT_SEC, body.hover_age);
            body.hover_age = age;
            let bits = said.x as i64;
            let opacity = f64::from(said.y) * f64::from(said.z);
            (bits & 1 != 0, bits & 2 != 0, opacity)
        } else {
            let mut view = view.borrow_mut();
            // The viewer's own body, on their side but no team-mate of theirs, is judged as an enemy's.
            if sided && !friend {
                body.hover(&mut view, &node, over, frame);
            }
            let shown = if friend {
                view.rules.friend(body.hurt_age < HURT_SEC)
            } else {
                view.rules.enemy(body.hover_age)
            };
            let opacity = view.rules.faded(shown, friend, view.far(root))?;
            (shown.bar, shown.named, opacity)
        };
        if !(bar || named) || judge(true, opacity, opacity) == Verdict::Wake {
            return None;
        }
        let view = view.borrow();
        let lift = view.rules.lift(friend);
        let at = over + Vector3::new(lift.x, lift.y, lift.z);
        Some(Draw {
            told: Told {
                fraction: now / most,
                bar,
                named,
                friend,
                name: field(&script, &names.display_name)?,
            },
            opacity,
            scale: view.rules.look.scale(view.far(at)),
            at,
        })
    }
}

#[godot_api]
impl GSSimNameTags {
    #[func]
    fn configure_fc(&mut self, rules: Gd<Object>, tag_script: Gd<Object>) {
        crate::calls::hit("GSSimNameTags.configure_fc");
        self.fc = Some((rules, tag_script));
    }

    /// The rules every tag is judged by, as [method GSSimTagJudge.set_rules] takes them, and [param look], a hash of
    /// whatever else the script writes on a tag. A change has every shown tag told again. False on a list of another
    /// length.
    #[func]
    fn set_rules(
        &mut self,
        modes: PackedInt64Array,
        numbers: PackedFloat64Array,
        look: i64,
    ) -> bool {
        crate::calls::hit("GSSimNameTags.set_rules");
        if look == self.look && modes == self.modes && numbers == self.numbers {
            return true;
        }
        if !self
            .view
            .borrow_mut()
            .tell(modes.as_slice(), numbers.as_slice())
        {
            return false;
        }
        (self.look, self.modes, self.numbers) = (look, modes, numbers);
        for b in &mut self.bodies {
            b.easing = true;
            b.slot.placed = false;
        }
        true
    }

    /// Reads the rules from the statics of the script [method configure_fc] was given; an unchanged set costs nothing
    /// further.
    #[func]
    fn follow_rules(&mut self) -> bool {
        crate::calls::hit("GSSimNameTags.follow_rules");
        let Some((rules, _)) = &self.fc else {
            return false;
        };
        let of = |name: &str| rules.get(name);
        let int = |name: &str| of(name).try_to_relaxed::<i64>().unwrap_or(0);
        let num = |name: &str| of(name).try_to_relaxed::<f64>().unwrap_or(0.0);
        let on = |name: &str| of(name).booleanize();
        let walls = on("client_through_walls") && on("server_through_walls");
        let modes = [
            int("client_bars"),
            int("server_bars"),
            int("client_names"),
            int("server_names"),
            int("enemy_bar_mode"),
            int("enemy_name_mode"),
            i64::from(on("show_team_names")),
            int("occluder_mask"),
        ];
        let floor = if walls {
            num("WALLS_OPACITY_FLOOR")
        } else {
            0.0
        };
        let numbers = [
            num("hover_hold"),
            num("hover_fade"),
            num("hover_range"),
            num("tag_height"),
            num("team_offset_y"),
            floor,
            num("tag_scale"),
            num("screen_scale_min"),
            num("screen_scale_max"),
            num("fade_start"),
            num("fade_end"),
        ];
        let look = varray![
            &of("bar_colour_mode"),
            &of("enemy_colour"),
            &of("team_bar_width"),
            &of("team_bar_height"),
            &of("team_bar_style"),
            walls
        ];
        let look = i64::from(look.to_variant().hash_u32());
        self.set_rules(
            PackedInt64Array::from(modes),
            PackedFloat64Array::from(numbers),
            look,
        )
    }

    /// Watches the tag of [param body] from the next [method step] on. A body whose script replaces a rule passes
    /// [param own], called as `(friend: bool, delta: float) -> Vector3(1 for a bar + 2 for a name, opacity, what its
    /// distance leaves of it)`; an invalid Callable is none.
    #[func]
    fn add(&mut self, body: Gd<Node3D>, own: Callable) {
        crate::calls::hit("GSSimNameTags.add");
        let id = body.instance_id();
        if self.bodies.iter().any(|b| b.id == id) {
            return;
        }
        self.bodies.push(Body {
            id,
            own: own.is_valid().then_some(own),
            tag: None,
            slot: TagSlot::default(),
            last_health: -1.0,
            hurt_age: LONG_AGO,
            hover_age: LONG_AGO,
            told: None,
            opacity: 0.0,
            easing: false,
        });
    }

    /// Stops watching [param body] and hides its tag.
    #[func]
    fn remove(&mut self, body: Gd<Node3D>) {
        crate::calls::hit("GSSimNameTags.remove");
        let id = body.instance_id();
        if let Some(i) = self.bodies.iter().position(|b| b.id == id) {
            self.bodies.swap_remove(i).hide();
        }
    }

    /// One frame of every tag, seen from [param camera] (null fades none and hovers on none) by player
    /// [param viewer_id] of [param viewer_team]; without [param live] (a replay) all hide. Bodies stand
    /// as tall as the game's tunables say. [param tell] is called for a tag that must be made or written, as `(body: Node3D,
    /// fraction: float, bar: bool, named: bool, friend: bool, opacity: float, scale: float, delta: float)`, and
    /// returns the tag.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        mut this: Gd<Self>,
        delta: f64,
        camera: Option<Gd<Node3D>>,
        live: bool,
        viewer_id: i64,
        viewer_team: i64,
        tell: Callable,
    ) {
        crate::calls::hit("GSSimNameTags.step");
        if RULES_DUE.get() && this.bind().fc.is_some() {
            RULES_DUE.set(false);
            this.bind_mut().follow_rules();
        }
        // Taken out for the frame: the calls into script below may come back to this object.
        let (mut bodies, view, names) = {
            let mut me = this.bind_mut();
            (
                std::mem::take(&mut me.bodies),
                me.view.clone(),
                me.names.clone(),
            )
        };
        let seen = camera.map(|c| c.get_global_transform());
        {
            let mut view = view.borrow_mut();
            view.eye = seen.map(|t| t.origin);
            view.forward = seen.map_or(Vector3::FORWARD, |t| -t.basis.col_c());
        }
        let screen = seen.map(|t| (t.origin, rows_of(&t.basis.orthonormalized())));
        let frame = Frame {
            delta,
            viewer_id,
            viewer_team,
            height: crate::fc_tick::who::body()[1],
        };
        bodies.retain(|b| Gd::<Node3D>::try_from_instance_id(b.id).is_ok());
        let fc = this.bind().fc.clone();
        let shared = this.clone();
        let mut ask = |own: &Callable, friend: bool, hurt: bool, age: f64| {
            let mut me = shared.clone();
            me.bind_mut().asked_age = age;
            let said = own.call(&[friend.to_variant(), delta.to_variant(), hurt.to_variant()]);
            let age = me.bind().asked_age;
            (said.try_to().unwrap_or(Vector3::ZERO), age)
        };
        for b in &mut bodies {
            let draw = live.then(|| Self::judge(&view, &names, b, &frame, &mut ask));
            let Some(Draw {
                told,
                opacity,
                scale,
                at,
            }) = draw.flatten()
            else {
                b.hide();
                continue;
            };
            if b.tag().is_none() || b.easing || b.told.as_ref() != Some(&told) {
                let Ok(node) = Gd::<Node3D>::try_from_instance_id(b.id) else {
                    continue;
                };
                let tag = if let Some((rules, script)) = &fc {
                    draw_fc(node, rules, script, &told, opacity, scale, delta)
                } else {
                    tell.call(&[
                        node.to_variant(),
                        told.fraction.to_variant(),
                        told.bar.to_variant(),
                        told.named.to_variant(),
                        told.friend.to_variant(),
                        opacity.to_variant(),
                        scale.to_variant(),
                        delta.to_variant(),
                    ])
                    .try_to()
                    .ok()
                };
                let Some(tag) = tag else { continue };
                let object = tag.clone().upcast::<Object>();
                let shown: f64 = field(&object, &names.shown_fraction).unwrap_or(told.fraction);
                let trail: f64 = field(&object, &names.trail_fraction).unwrap_or(shown);
                b.easing = shown != told.fraction.clamp(0.0, 1.0) || trail != shown;
                b.tag = Some(tag);
                // The script wrote its scale.
                b.slot.placed = false;
                b.told = Some(told);
                b.opacity = opacity;
            } else if let Verdict::Fade(now) = judge(true, b.opacity, opacity) {
                b.opacity = now;
                if let Some(tag) = &mut b.tag {
                    if let Some(native) = health_tag(tag, 2) {
                        native.bind().fade(tag.clone(), now);
                    } else {
                        tag.call(&names.fade, &[now.to_variant()]);
                    }
                }
            }
            if let Some(tag) = &mut b.tag {
                match &screen {
                    Some((eye, rows)) => {
                        place_slot(&mut b.slot, tag, at, scale, (*eye, rows));
                    }
                    None => {
                        tag.set_global_position(at);
                        b.slot.placed = false;
                    }
                }
            }
        }
        let mut me = this.bind_mut();
        // A body added by a call into script waits behind the others.
        bodies.append(&mut me.bodies);
        me.bodies = bodies;
    }

    /// For a body's own rules, asked by [method step]: what the rules here show of it, x 1 for a bar + 2 for a name and
    /// y the opacity, [param hovered] with the crosshair on it.
    #[func]
    fn shown(&mut self, friend: bool, hurt: bool, hovered: bool, delta: f64) -> Vector2 {
        crate::calls::hit("GSSimNameTags.shown");
        let view = self.view.borrow();
        let shown = if friend {
            view.rules.friend(hurt)
        } else {
            if view.rules.hovers() {
                self.asked_age = if hovered { 0.0 } else { self.asked_age + delta };
            }
            view.rules.enemy(self.asked_age)
        };
        let bits = i64::from(shown.bar) + 2 * i64::from(shown.named);
        Vector2::new(bits as f32, shown.opacity as f32)
    }

    /// Whether the crosshair of the last [method step] is on [param body], drawn standing at [param feet],
    /// with no wall between.
    #[func]
    fn under_cursor(&mut self, body: Gd<Node3D>, feet: Vector3) -> bool {
        crate::calls::hit("GSSimNameTags.under_cursor");
        let height = crate::fc_tick::who::body()[1];
        self.view.borrow_mut().under_cursor(&body, feet, height)
    }

    /// What the distance from the eye of the last [method step] leaves of the tag of [param body].
    #[func]
    fn distance_fade(&self, body: Gd<Node3D>, friend: bool) -> f64 {
        crate::calls::hit("GSSimNameTags.distance_fade");
        let view = self.view.borrow();
        if view.eye.is_none() || view.rules.look.fade_end <= 0.0 {
            return 1.0;
        }
        let floor = if friend { view.rules.team_floor } else { 0.0 };
        let far = view.far(body.get_global_position());
        view.rules.look.opacity_floored(far, floor)
    }

    /// How the tag of [param body] was last drawn: opacity (0 while hidden), bar, name, friend, health fraction.
    /// Empty for a body not watched.
    #[func]
    fn state_of(&self, body: Gd<Node3D>) -> PackedFloat64Array {
        crate::calls::hit("GSSimNameTags.state_of");
        let id = body.instance_id();
        let Some(b) = self.bodies.iter().find(|b| b.id == id) else {
            return PackedFloat64Array::new();
        };
        let Some(t) = &b.told else {
            return PackedFloat64Array::from([0.0; 5]);
        };
        let flag = |on: bool| f64::from(u8::from(on));
        PackedFloat64Array::from([
            b.opacity,
            flag(t.bar),
            flag(t.named),
            flag(t.friend),
            t.fraction,
        ])
    }
}

static TAG: crate::stock::Stock =
    crate::stock::Stock::new("gs_health_tag.gd", &["update", "fade", "configure"]);
static BODY: crate::stock::Stock =
    crate::stock::Stock::new("fc_nameplate_view.gd", &["_draw_tag", "make_health_tag"]);

fn health_tag(tag: &Gd<Node3D>, method: u32) -> Option<Gd<crate::health_tag::GSSimHealthTag>> {
    if !TAG.extends(tag) || TAG.own(tag) & method != 0 {
        return None;
    }
    tag.get("_drawn").try_to().ok()
}

fn draw_fc(
    mut body: Gd<Node3D>,
    rules: &Gd<Object>,
    script: &Gd<Object>,
    told: &Told,
    opacity: f64,
    scale: f64,
    delta: f64,
) -> Option<Gd<Node3D>> {
    let hooks = BODY.own(&body);
    if hooks & 1 != 0 {
        return body
            .call(
                "_draw_tag",
                &[
                    told.fraction.to_variant(),
                    told.bar.to_variant(),
                    told.named.to_variant(),
                    told.friend.to_variant(),
                    opacity.to_variant(),
                    scale.to_variant(),
                    delta.to_variant(),
                ],
            )
            .try_to()
            .ok();
    }
    if body.get("_health_tag").is_nil() {
        if hooks & 2 != 0 {
            body.call("make_health_tag", &[]);
        } else {
            let tag = script
                .clone()
                .call("new", &[])
                .try_to::<Gd<Node3D>>()
                .ok()?;
            body.set("_health_tag", &tag.to_variant());
            body.add_child(&tag);
        }
    }
    let mut tag = body.get("_health_tag").try_to::<Gd<Node3D>>().ok()?;
    if TAG.extends(&tag) && tag.has_method("configure") {
        let walls = rules.get("client_through_walls").booleanize()
            && rules.get("server_through_walls").booleanize();
        tag.set("friend_through_walls", &walls.to_variant());
    }
    if tag.has_method("configure") {
        let width = rules.get("team_bar_width").try_to::<f64>().ok()?;
        let height = rules.get("team_bar_height").try_to::<f64>().ok()?;
        let modern = rules.get("team_bar_style").try_to::<i64>().ok() == Some(1);
        if TAG.extends(&tag) && TAG.own(&tag) & 4 == 0 {
            crate::health_tag::configure(&mut tag, width, height, modern);
        } else {
            tag.call(
                "configure",
                &[width.to_variant(), height.to_variant(), modern.to_variant()],
            );
        }
    }
    let enemy = rules.get("enemy_colour");
    tag.set("enemy_plate", &enemy);
    let tone = if rules.get("bar_colour_mode").to_string() != "team" {
        Color::from_rgba(0.0, 0.0, 0.0, 0.0)
    } else if told.friend {
        rules.get("FRIEND_COLOUR").try_to().ok()?
    } else {
        enemy.try_to().ok()?
    };
    if let Some(native) = health_tag(&tag, 1) {
        native.bind().update(
            tag.clone(),
            told.fraction,
            told.bar,
            told.named,
            told.name.clone(),
            told.friend,
            delta,
            tone,
            scale,
            opacity,
        );
    } else {
        tag.call(
            "update",
            &[
                told.fraction.to_variant(),
                told.bar.to_variant(),
                told.named.to_variant(),
                told.name.to_variant(),
                told.friend.to_variant(),
                delta.to_variant(),
                tone.to_variant(),
                scale.to_variant(),
                opacity.to_variant(),
            ],
        );
    }
    Some(tag)
}
