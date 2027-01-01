//! What Airdrift's client hears and feels of its own frame (`airdrift_presentation.gd`): every shot and the room tail
//! that follows it, landings and jumps, the wind of the speed, the roof over the listener, and the width left to the chat.

use godot::classes::{Camera3D, Control, PhysicsDirectSpaceState3D, ResourceLoader, Script};
use godot::global::is_equal_approx;
use godot::prelude::*;

use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;

type Obj = Gd<Object>;

/// `GSWeaponSound`, whose `tail_picker` a game may set.
const WEAPON_SOUND: &str = "res://addons/gs_weapon/core/gs_weapon_sound.gd";
/// `GSWeaponSound.TAIL_DELAY`.
const TAIL_DELAY: f64 = 0.06;
/// Beyond this, a deagle is heard as its distant recording.
const FAR_METRES: f32 = 60.0;
/// `AirdriftUnits.UNITS_PER_METRE`.
const UNITS_PER_METRE: f64 = 1.0 / 0.01905;
/// `GSAudioAmbience.DEFAULT_LEVEL`.
const BED_LEVEL: f64 = 0.35;
/// The chat's width with nothing beside it, the narrowest it is squeezed to, and the gap it keeps from the timer's plate.
const CHAT_WIDTH: f64 = 460.0;
const CHAT_MIN_WIDTH: f64 = 240.0;
const CHAT_GAP: f64 = 12.0;

struct Tail {
    id: StringName,
    at: Vector3,
    left: f64,
}

/// Tails waiting to be heard.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftTails {
    waiting: Vec<Tail>,
    /// Whether the stock holds a distant deagle; asked once.
    recorded: Option<bool>,
}

/// Where the local player's camera is, `at` without one.
fn ear(client: &Obj, at: Vector3) -> Vector3 {
    let Some(rig) = obj(client, "player").and_then(|player| obj(&player, "camera")) else {
        return at;
    };
    let lens = if whole(&rig, "mode") == 1 {
        "third"
    } else {
        "first"
    };
    rig.get(lens)
        .try_to::<Gd<Camera3D>>()
        .map_or(at, |camera| camera.get_global_position())
}

#[godot_api]
impl GSSimAirdriftTails {
    /// The combat layer's `weapon_used`, connected with [param client] bound.
    #[func(gd_self)]
    fn used(this: Gd<Self>, _id: StringName, weapon: StringName, at: Vector3, client: Obj) {
        crate::calls::hit("GSSimAirdriftTails.used");
        if let Some(presentation) = obj(&client, "presentation") {
            Self::shot(this, presentation, weapon, at, ear(&client, at));
        }
    }

    /// The bridge's `shot_received`, connected with [param client] bound: everybody else's shots, since the local
    /// player's own is predicted by the combat layer here.
    #[func(gd_self)]
    fn heard(this: Gd<Self>, who: StringName, weapon: StringName, at: Vector3, client: Obj) {
        crate::calls::hit("GSSimAirdriftTails.heard");
        let own = obj(&client, "player")
            .is_some_and(|player| player.get("player_id") == who.to_variant());
        if own {
            return;
        }
        if let Some(presentation) = obj(&client, "presentation") {
            Self::shot(this, presentation, weapon, at, ear(&client, at));
        }
    }

    /// A weapon went off at [param at], heard from [param listener]. Positional, so a shot across a course has a
    /// direction; under a roof a deagle's report is followed by its distant recording.
    #[func(gd_self)]
    fn shot(
        mut this: Gd<Self>,
        presentation: Obj,
        weapon: StringName,
        at: Vector3,
        listener: Vector3,
    ) {
        crate::calls::hit("GSSimAirdriftTails.shot");
        let deagle = weapon == StringName::from("deagle");
        let sound = if deagle && listener.distance_to(at) > FAR_METRES {
            "weapon_magnum_far"
        } else if deagle {
            "weapon_magnum_fire"
        } else if weapon == StringName::from("knife") {
            "weapon_swing"
        } else {
            return;
        };
        let Some(mut audio) = obj(&presentation, "audio") else {
            return;
        };
        audio.call("play_at", vslice![StringName::from(sound), at]);
        if !deagle || !obj(&presentation, "shot_roof").is_some_and(|roof| flag(&roof, "roofed")) {
            return;
        }
        if Self::has_tail(&mut this) {
            this.bind_mut().waiting.push(Tail {
                id: StringName::from("weapon_magnum_far"),
                at,
                left: TAIL_DELAY,
            });
        }
    }

    /// One frame: what is due is played by [param audio] (a `GSAudioManager`) at [param gain], a linear volume.
    #[func(gd_self)]
    pub(crate) fn step(mut this: Gd<Self>, mut audio: Gd<Object>, gain: f64, delta: f64) {
        crate::calls::hit("GSSimAirdriftTails.step");
        let mut due = Vec::new();
        this.bind_mut().waiting.retain_mut(|tail| {
            tail.left -= delta;
            if tail.left > 0.0 {
                return true;
            }
            due.push((tail.id.clone(), tail.at));
            false
        });
        for (id, at) in due {
            audio.call(
                "play_at",
                &[id.to_variant(), at.to_variant(), gain.to_variant()],
            );
        }
    }

    /// The local player's movement as of this frame. Watched rather than listened for: a landing fires on the
    /// authority, which on a netted client is somewhere else, and the player's own feet arrive either way.
    #[func]
    pub(crate) fn movement(mut presentation: Obj, grounded: bool, speed: f64, at: Vector3) {
        crate::calls::hit("GSSimAirdriftTails.movement");
        let was = flag(&presentation, "_was_grounded");
        if grounded != was {
            presentation.set("_was_grounded", &grounded.to_variant());
            if let Some(mut audio) = obj(&presentation, "audio") {
                if grounded {
                    // The pitch is the speed: a runner cannot see their own velocity while looking at a ramp.
                    let pitch = (0.75 + speed / 2000.0).clamp(0.6, 1.6);
                    audio.call(
                        "play_at",
                        vslice![StringName::from("land"), at, 1.0, pitch],
                    );
                } else {
                    audio.call("play", vslice![StringName::from("jump")]);
                }
            }
            if grounded && let Some(mut fx) = obj(&presentation, "fx") {
                fx.call(
                    "spawn",
                    vslice![StringName::from("land_shake"), Transform3D::IDENTITY],
                );
            }
        }
        presentation.set("_last_at", &at.to_variant());
        if let (Some(mut bed), Some(settings)) = (
            obj(&presentation, "ambience"),
            obj(&presentation, "settings"),
        ) {
            let asked = |name: &str, fallback: f64| {
                crate::game_frame::float(&crate::settings::read(
                    &settings,
                    &StringName::from(name),
                    fallback.to_variant(),
                    "get_float",
                ))
            };
            let level = Self::wind_level(
                speed * UNITS_PER_METRE,
                asked("snd_wind_min", 0.3),
                asked("snd_wind_max", 1.1),
                asked("snd_wind_full_speed", 1500.0),
            );
            bed.set("drive", &(level / BED_LEVEL).to_variant());
        }
    }

    /// The bed's level for a horizontal speed in genre units a second.
    #[func]
    fn wind_level(units_per_second: f64, level_min: f64, level_max: f64, full_speed: f64) -> f64 {
        let way = (units_per_second / full_speed.max(1.0)).clamp(0.0, 1.0);
        level_min + (level_max - level_min) * way
    }

    /// Whether the ground is under [param body], a player, by its controller's own answer. The footsteps' `grounded`.
    #[func]
    fn grounded(&self, body: Variant) -> bool {
        body.try_to::<Obj>()
            .ok()
            .and_then(|body| obj(&body, "controller"))
            .and_then(|controller| obj(&controller, "state"))
            .is_some_and(|state| crate::script_answers::stance(&state).grounded)
    }

    /// The width a chat box may have beside [param plate] on a screen [param screen_height] tall. Snapped to 16 pixels,
    /// so a plate that grows a digit does not re-wrap the log every frame.
    #[func]
    fn chat_width(plate: Rect2, window: Obj, screen_height: f64) -> f64 {
        if plate.size.x <= 0.0 {
            return CHAT_WIDTH;
        }
        let of = |name: &str| num(&window, name);
        let log_top = screen_height
            - (of("margin_bottom")
                + of("entry_height")
                + of("max_lines") * (of("line_height") + of("line_gap")));
        let (left, margin) = (f64::from(plate.position.x), of("margin_left"));
        if f64::from(plate.end().y) <= log_top || left <= margin {
            return CHAT_WIDTH;
        }
        let room = ((left - margin - CHAT_GAP) / 16.0).floor() * 16.0;
        room.clamp(CHAT_MIN_WIDTH, CHAT_WIDTH)
    }

    /// Narrows the chat so a full log stays left of the timer's plate. Bottom left is not free at every width: the
    /// plate is bottom centre, and moves with the player's placement setting and the interface scale.
    #[func]
    pub(crate) fn fit_chat(presentation: Obj, plate: Rect2) {
        let Some(mut window) = obj(&presentation, "chat_window") else {
            return;
        };
        let Ok(on_screen) = window.clone().try_cast::<Control>() else {
            return;
        };
        if !on_screen.is_inside_tree() {
            return;
        }
        let height = f64::from(on_screen.get_viewport_rect().size.y);
        let width = Self::chat_width(plate, window.clone(), height);
        if !is_equal_approx(width, num(&window, "width")) {
            window.set("width", &width.to_variant());
            let right = num(&window, "margin_left") + width;
            window.set("offset_right", &right.to_variant());
        }
    }
}

impl GSSimAirdriftTails {
    /// Whether a deagle's shot under a roof has a tail. A game's `tail_picker` is asked every time; the stock's answer
    /// does not change.
    fn has_tail(this: &mut Gd<Self>) -> bool {
        let known = this.bind().recorded;
        let Some(mut sounds) = ResourceLoader::singleton()
            .load(WEAPON_SOUND)
            .and_then(|script| script.try_cast::<Script>().ok())
        else {
            return false;
        };
        let picked = sounds
            .get("tail_picker")
            .try_to::<Callable>()
            .is_ok_and(|picker| picker.is_valid());
        if !picked && let Some(known) = known {
            return known;
        }
        let found = !sounds
            .call("pick_tail", vslice![StringName::from("magnum"), true])
            .is_nil();
        if !picked {
            this.bind_mut().recorded = Some(found);
        }
        found
    }
}

/// The listener's roof, once a frame: the one a shot's tail asks, and the ambience's own when a map has moods.
pub(super) fn roof(
    presentation: &Obj,
    delta: f64,
    eye: Vector3,
    space: &Option<Gd<PhysicsDirectSpaceState3D>>,
    mask: i64,
) {
    if let Some(mut roof) = obj(presentation, "shot_roof") {
        roof.set("mask", &mask.to_variant());
        crate::audio_ear::roof_step(&mut roof, delta, eye, space);
    }
    static DIRECTOR: Stock =
        Stock::new("gs_ambience_director.gd", &["follow_roof", "has_moods"]);
    let Some(mut ambient) = obj(presentation, "ambient") else {
        return;
    };
    if DIRECTOR.extends(&ambient) && DIRECTOR.own(&ambient) == 0 {
        // Without a mood there is no indoor bed to cross to.
        let moods = obj(&ambient, "ambient").is_some_and(|bed| {
            bed.get("_moods")
                .try_to::<godot::builtin::AnyDictionary>()
                .is_ok_and(|moods| !moods.is_empty())
        });
        if moods {
            crate::audio_ear::follow_roof(&ambient, delta, eye, space, mask);
        }
    } else if ambient.call("has_moods", &[]).booleanize() {
        ambient.call("follow_roof", vslice![delta, eye, space.clone(), mask]);
    }
}
