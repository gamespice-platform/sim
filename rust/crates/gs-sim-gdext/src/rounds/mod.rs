//! What the round games (Prop Hunt, Murder Mystery, Smash Copter, Wipeout) draw of their players every frame: every body, its
//! held weapon, its beacon and its torch in one call, and the final killcam's recorded frames.

mod bodies;
mod killcam;
mod lights;

use crate::roster_tick::field;
use godot::builtin::AnyArray;
use godot::classes::Node3D;
use godot::obj::InstanceId;
use godot::prelude::*;
use std::collections::HashMap;

pub(crate) type Obj = Gd<Object>;

/// A dead player who only watches is not drawn and holds no torch.
pub(crate) const WATCHERS: i64 = 1;
/// A player riding a vehicle is not drawn.
pub(crate) const RIDERS: i64 = 2;
/// A player may be drawn as a prop.
pub(crate) const PROPS: i64 = 4;
/// A figure holds what the weapon rig or the wire's mirror says.
pub(crate) const RIGS: i64 = 8;
/// A figure holds a hidden weapon it draws, strikes with and bleeds from.
pub(crate) const ARMED: i64 = 16;
/// The own beacon is drawn as the own one in every view, and its script call takes no period.
pub(crate) const OWN_BEACON: i64 = 32;
/// A player may carry a prop in both hands: their figure's `carrying` follows it.
pub(crate) const CARRIERS: i64 = 64;

/// How sides that are no team are coloured: a hue by the side's number.
pub(crate) struct Hues {
    pub(crate) step: f64,
    pub(crate) saturation: f64,
    pub(crate) value: f64,
    /// How many sides are teams and take the palette's colours.
    pub(crate) teams: i64,
}

macro_rules! names {
    ($($name:ident),* $(,)?) => {
        pub(crate) struct Names { $(pub(crate) $name: StringName,)* }
        impl Default for Names {
            fn default() -> Self {
                Self { $($name: stringify!($name).into(),)* }
            }
        }
    };
}

names! {
    // A player.
    player_id, display_name, controller, health, alive, watching, riding, avatar, shirt, figure, flashlight, beacon,
    marked, beacon_marker, build_figure, present_beacon, _present_prop, _motion, disguise, prop_model, _drawn_prop,
    weapons, mirrored, mirror_slot, mirror_switching, mirror_fired, mirror_fire_kind, dealt, _seen_fire_seq, has_gun,
    weapon_drawn, weapon_id, blood, attacks, _attacks_drawn, held_id, grab, carried, carrying,
    // Its controller and state.
    state, render_state, position, velocity, yaw, pitch, mode, crouch_fraction,
    // Its rig.
    arsenal, _slots, _current, _switch_done_tick, def, id, fire_seq, fire_kind,
    // Its figure and the person in it.
    person, _posed, _posed_frame, aim_pitch, _view_pitch, sprinting, downed, propped, seated, driving, hold, fired,
    strike, bleed,
    // A disguise.
    prop_id, size, roll, locked,
    // A beacon and the crowd's torches.
    local_view, advance, set_lit, beam_ids, place_beams,
    // The figures' batch.
    animate_all,
}

/// What a body was last drawn with, so a script is only called when it changed.
#[derive(Default)]
pub(crate) struct Mem {
    pub(crate) figure: Option<InstanceId>,
    pub(crate) avatar: Option<InstanceId>,
    pub(crate) colour: Option<Color>,
    pub(crate) held: Option<(StringName, bool)>,
    pub(crate) armed: Option<(i64, StringName)>,
    pub(crate) blood: Option<i64>,
    pub(crate) carrying: Option<bool>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoundFrame {
    pub(crate) n: Names,
    pub(crate) flags: i64,
    pub(crate) eye: f64,
    pub(crate) crouch_eye: f64,
    pub(crate) aim_limit: f64,
    pub(crate) wrap: i64,
    pub(crate) palette: Vec<Color>,
    pub(crate) plain: Color,
    pub(crate) hues: Option<Hues>,
    pub(crate) painted: VarDictionary,
    pub(crate) slots: HashMap<StringName, i64>,
    pub(crate) seen: HashMap<InstanceId, Mem>,
    pub(crate) lit: HashMap<InstanceId, bool>,
    pub(crate) beams: Vec<InstanceId>,
    pub(crate) beam_ids: Variant,
    pub(crate) crowd: Option<InstanceId>,
}

/// The figures one frame moves, handed to gs-player-char in one call.
#[derive(Default)]
pub(crate) struct Moved {
    pub(crate) persons: VarArray,
    pub(crate) speeds: Vec<f64>,
    pub(crate) deltas: Vec<f64>,
}

#[godot_api]
impl GSSimRoundFrame {
    /// Tells the frame which game it draws: its [param flags], a standing and a crouched eye's height, how far a
    /// figure's head turns up in radians, how many shots the wire counts before it starts over, the colours of sides
    /// 1 and up (or of the shirts), the colour of a player with no side, and each weapon's slot.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn setup(
        &mut self,
        flags: i64,
        eyes: Vector2,
        aim_limit: f64,
        wrap: i64,
        palette: PackedColorArray,
        plain: Color,
        slots: VarDictionary,
    ) {
        crate::calls::hit("GSSimRoundFrame.setup");
        self.flags = flags;
        self.eye = f64::from(eyes.x);
        self.crouch_eye = f64::from(eyes.y);
        self.aim_limit = aim_limit;
        self.wrap = wrap.max(1);
        self.palette = palette.to_vec();
        self.plain = plain;
        self.slots = slots
            .iter_shared()
            .filter_map(|(id, slot)| {
                Some((
                    id.try_to_relaxed::<StringName>().ok()?,
                    slot.try_to::<i64>().ok()?,
                ))
            })
            .collect();
    }

    /// Colours a side past the first [param teams] by a hue of its own number, [param step] of the wheel apart, instead
    /// of by the palette.
    #[func]
    pub(crate) fn solo_hues(&mut self, step: f64, saturation: f64, value: f64, teams: i64) {
        crate::calls::hit("GSSimRoundFrame.solo_hues");
        self.hues = Some(Hues {
            step,
            saturation,
            value,
            teams,
        });
    }

    /// The colours a developer's own rule gives, by player id: they go before the palette's. Empty for the stock rule.
    #[func]
    pub(crate) fn paint(&mut self, colours: VarDictionary) {
        crate::calls::hit("GSSimRoundFrame.paint");
        self.painted = colours;
    }

    /// Draws every player for a frame of [param delta] seconds and answers how many bodies are seen. [param sides] is
    /// the side of each player's id; [param own] is the player at this screen and [param watched] the one whose eyes
    /// the camera is behind.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn frame(
        &mut self,
        players: AnyArray,
        sides: VarDictionary,
        own: Option<Obj>,
        watched: Option<Obj>,
        networked: bool,
        first_person: bool,
        delta: f64,
        period: f64,
        batch: Option<Obj>,
    ) -> i64 {
        crate::calls::hit("GSSimRoundFrame.frame");
        let view = bodies::View {
            own: own.map(|own| own.instance_id()),
            watched: watched.map(|watched| watched.instance_id()),
            networked,
            first_person,
            delta,
            period,
        };
        let mut moved = Moved::default();
        let mut shown = 0;
        let bodies = live(&players);
        for body in &bodies {
            let colour = self.colour(body, &sides);
            shown += i64::from(self.draw(body, colour, &view, &mut moved));
        }
        if self.seen.len() > bodies.len() {
            let here: Vec<InstanceId> = bodies.iter().map(Gd::instance_id).collect();
            self.seen.retain(|id, _| here.contains(id));
        }
        self.animate(batch, moved);
        shown
    }

    /// Draws one body at [param at], for a test, a picture or a killcam that meets a player nobody has seen yet.
    #[func]
    fn one(
        &mut self,
        body: Obj,
        hidden: bool,
        at: Vector3,
        colour: Color,
        delta: f64,
        batch: Option<Obj>,
    ) -> bool {
        crate::calls::hit("GSSimRoundFrame.one");
        let mut moved = Moved::default();
        let shown = self.body(&body, colour, hidden, at, delta, &mut moved);
        self.animate(batch, moved);
        shown
    }

    /// Where every player stands, by id, for the hulls a debug view draws.
    #[func]
    pub(crate) fn feet_of(&self, players: VarDictionary) -> VarDictionary {
        crate::calls::hit("GSSimRoundFrame.feet_of");
        let mut feet = VarDictionary::new();
        for (key, body) in players.iter_shared() {
            let Ok(body) = body.try_to::<Obj>() else {
                continue;
            };
            if let Some(at) = field::<Obj>(&body, &self.n.controller)
                .and_then(|controller| field::<Obj>(&controller, &self.n.state))
                .and_then(|state| crate::fps_state::field::<Vector3>(&state, "position"))
            {
                feet.set(&key, &at.to_variant());
            }
        }
        feet
    }

    /// Puts the torch of every player but the own one onto the [param crowd] of beams. [param allowed] is whether this
    /// map lets anybody carry one, and [param own_eye] whether the camera is the own player's eye.
    #[func]
    pub(crate) fn lights(
        &mut self,
        players: VarDictionary,
        own: Option<Obj>,
        own_eye: bool,
        allowed: bool,
        crowd: Obj,
    ) {
        crate::calls::hit("GSSimRoundFrame.lights");
        self.shine(
            &players,
            own.map(|own| own.instance_id()),
            own_eye,
            allowed,
            crowd,
        );
    }

    /// One recorded frame of the killcam: a row for each player by its id as text.
    #[func]
    pub(crate) fn shot(
        &self,
        players: AnyArray,
        networked: bool,
        own: Option<Obj>,
    ) -> VarDictionary {
        crate::calls::hit("GSSimRoundFrame.shot");
        self.record(&players, networked, own.map(|own| own.instance_id()))
    }

    /// Puts every recorded player where they were, [param alpha] of the way from [param from] to [param to]. The
    /// [param subject]'s own body is drawn only from [param behind]. A figure's first own place is kept in
    /// [param touched]. [param colour] gives the colour of a player with no figure yet. Answers whether the subject was
    /// there, its eye, the [param victim]'s chest or null, and what else the subject's row carried.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn replay(
        &mut self,
        players: AnyArray,
        from: VarDictionary,
        to: VarDictionary,
        alpha: f64,
        subject: GString,
        victim: GString,
        behind: bool,
        touched: VarDictionary,
        colour: Callable,
        delta: f64,
        batch: Option<Obj>,
    ) -> VarArray {
        crate::calls::hit("GSSimRoundFrame.replay");
        let mut moved = Moved::default();
        let seen = self.place(
            &killcam::Scene {
                players,
                from,
                to,
                alpha,
                subject,
                victim,
                behind,
                colour,
                delta,
            },
            touched,
            &mut moved,
        );
        self.animate(batch, moved);
        seen
    }
}

impl GSSimRoundFrame {
    pub(crate) fn has(&self, flag: i64) -> bool {
        self.flags & flag != 0
    }

    pub(crate) fn is_alive(&self, body: &Obj) -> bool {
        field::<Obj>(body, &self.n.health)
            .is_none_or(|health| field(&health, &self.n.alive).unwrap_or(true))
    }

    pub(crate) fn state_of(&self, body: &Obj) -> Option<Obj> {
        field::<Obj>(body, &self.n.controller)
            .and_then(|controller| field::<Obj>(&controller, &self.n.state))
    }

    /// Where a body is drawn: the network's place for somebody else's, or between two ticks of its own controller.
    pub(crate) fn drawn_at(&self, body: &Obj, copied: bool) -> Vector3 {
        let riding = self.has(RIDERS) && field(body, &self.n.riding).unwrap_or(false);
        if !copied
            && !riding
            && let Some(controller) = field::<Obj>(body, &self.n.controller)
            && let Ok(drawn) = render_state(controller, &self.n.render_state).try_to::<Obj>()
            && let Some(at) = field::<Vector3>(&drawn, &self.n.position)
        {
            return at;
        }
        body.clone()
            .try_cast::<Node3D>()
            .map(|node| node.get_global_position())
            .unwrap_or(Vector3::ZERO)
    }
}

pub(crate) fn render_state(mut controller: Obj, method: &StringName) -> Variant {
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    ))]
    return crate::player_controller::controller_draw::render_state(controller);
    #[cfg(not(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    )))]
    controller.call(method, &[])
}

/// The players that are in the scene.
pub(crate) fn live(players: &AnyArray) -> Vec<Obj> {
    players
        .iter_shared()
        .filter_map(|body| body.try_to::<Obj>().ok())
        .filter(|body| {
            body.clone()
                .try_cast::<Node>()
                .is_ok_and(|node| node.is_inside_tree())
        })
        .collect()
}
