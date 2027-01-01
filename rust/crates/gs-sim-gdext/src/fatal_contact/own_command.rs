//! `GSSimFcOwnCommand`: the command this client makes for its own tick (`FcNetBridge._command_for`): how far behind it
//! drew the others, the snapshot pair it drew them between, the targets its shot names and the weapon it fires with.

use crate::names::{held, names, read, write};
use crate::net_clock_frame::{received, synced};
use crate::view_targets::GSSimViewRoster;
use godot::builtin::VarDictionary;
use godot::prelude::*;

type Obj = Gd<Object>;

/// `GSWeaponCommand.BUTTON_ATTACK`.
const ATTACK: i64 = 1;
/// `FcNetCommand.MAX_VIEW_LAG_Q`, `VIEW_BACK_BITS`, `VIEW_SPAN_BITS` and `EASE_PER_M`.
const MAX_LAG_Q: f64 = 1023.0;
const BACK_BITS: u32 = 7;
const SPAN_BITS: u32 = 5;
const EASE_PER_M: f64 = 1000.0;
/// `FcGame.COLLISION_LAG_MAX_SEC`.
const LAG_MAX_SEC: f64 = 0.485;
/// `FcNetBridge.SHOT_BRACKET_SLACK`.
const SLACK: f64 = 0.2;
/// How long the receive clock may walk past the last frame drawn before that frame stops being what the player is
/// looking at. A duration, not a tick count: a slow client still shows that frame, and measuring the shot against the
/// later receive tick rewound the target to where the screen had not yet drawn it.
const DRAWN_FRESH_SEC: f64 = 0.25;

names!(Keys {
    tick,
    delta,
    move_ = "move",
    fire,
    buttons,
    yaw,
    pitch,
    weapon,
    view_lag_q,
    view_back,
    view_span,
    view_targets,
    lag_always,
    clock,
    config,
    interpolator,
    tick_rate,
    max_extrapolation_sec,
    max_unlag_ms,
    shot_view_cone_deg,
    body_rules,
    solid,
    player,
    arsenal,
    id,
    delay_ticks,
    bracket_at,
    view_roster_targets,
    net_position,

    in_hand_by,

    drawn_tick = "_drawn_tick",
    drawn_received = "_drawn_received",
    drawn_newest = "_drawn_newest",
    lag_for_q = "_lag_for_q",
    back_for = "_back_for",
    span_for = "_span_for",
    shot_render_for = "_shot_render_for",
    targets_for = "_targets_for",
});

thread_local! { static KEYS: Keys = Keys::default(); }

/// What the last frame was drawn from.
struct Drawn {
    tick: f64,
    newest: i64,
    /// Whether that frame is still what the player is looking at.
    fresh: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcOwnCommand {
    #[init(val = -1)]
    tick: i64,
    #[init(val = -1)]
    lag_q: i64,
    #[init(val = -1)]
    back: i64,
    span: i64,
    /// The tick the frame on screen was drawn at, uncapped: where the server traces this tick's shot. -1 for none.
    #[init(val = -1.0)]
    render: f64,
    #[init(val = -1)]
    targets_tick: i64,
    targets: VarArray,
}

#[godot_api]
impl GSSimFcOwnCommand {
    #[constant]
    const API: i64 = 1;

    /// Fills `command` (its `tick`, `move` and `fire` are set) for `bridge` (`fc_net_bridge.gd`), whose last drawn frame
    /// it reads and whose view members it writes on a new tick. `game` may be null, and `mine`, this client's own player
    /// net, too. `weapons` is each weapon's place on the wire, `eye` the eye's height over the feet.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fill(
        &mut self,
        mut command: Obj,
        mut bridge: Obj,
        net: Obj,
        game: Option<Obj>,
        mine: Option<Obj>,
        roster: Option<Gd<GSSimViewRoster>>,
        weapons: VarDictionary,
        eye: f64,
    ) {
        crate::calls::hit("GSSimFcOwnCommand.fill");
        KEYS.with(|k| {
            let (Some(clock), Some(config)) = (
                held::<Object>(&net, &k.clock),
                held::<Object>(&net, &k.config),
            ) else {
                return;
            };
            let tick: i64 = read(&command, &k.tick);
            let rate = read::<i64>(&clock, &k.tick_rate) as f64;
            write(&mut command, &k.delta, 1.0 / rate);
            let interpolator: Option<Obj> = held(&net, &k.interpolator);
            let received = received(&clock);
            let config_rate = read::<i64>(&config, &k.tick_rate) as f64;
            let since = received - read::<i64>(&bridge, &k.drawn_received);
            let drawn_at: f64 = read(&bridge, &k.drawn_tick);
            let patience = ((DRAWN_FRESH_SEC * config_rate).ceil() as i64).max(4);
            let drawn = Drawn {
                tick: drawn_at,
                newest: read(&bridge, &k.drawn_newest),
                fresh: drawn_at >= 0.0 && since >= 0 && since <= patience,
            };
            // Measured once per tick: a snapshot read between the client's tick and its packet moved the receive clock,
            // the server kept one lag and the replay used the other, and bumps diverged.
            if tick != self.tick {
                self.tick = tick;
                self.measure(
                    k,
                    tick,
                    received,
                    &drawn,
                    &clock,
                    interpolator.clone(),
                    game.as_ref(),
                );
                write(&mut bridge, &k.lag_for_q, self.lag_q);
                write(&mut bridge, &k.back_for, self.back);
                write(&mut bridge, &k.span_for, self.span);
                write(&mut bridge, &k.shot_render_for, self.render);
            }
            write(&mut command, &k.view_lag_q, self.lag_q);
            write(&mut command, &k.view_back, self.back);
            write(&mut command, &k.view_span, self.span);
            let attack = held::<Object>(&command, &k.fire)
                .is_some_and(|f| read::<i64>(&f, &k.buttons) & ATTACK != 0);
            let player: Option<Obj> = mine.as_ref().and_then(|m| held(m, &k.player));
            if attack && self.render >= 0.0 {
                if self.targets_tick != tick {
                    self.targets_tick = tick;
                    let cap = read::<f64>(&config, &k.max_extrapolation_sec) * config_rate;
                    self.targets = match (interpolator, game.as_ref(), roster) {
                        (Some(i), Some(g), Some(r)) => self.named(
                            k,
                            tick,
                            &command,
                            &drawn,
                            i,
                            g,
                            player.as_ref(),
                            r,
                            eye,
                            cap,
                        ),
                        _ => VarArray::new(),
                    };
                    write(&mut bridge, &k.targets_for, self.targets.clone());
                }
                write(&mut command, &k.view_targets, self.targets.clone());
            }
            if attack {
                write(
                    &mut command,
                    &k.weapon,
                    in_hand(k, player.as_ref(), tick, &weapons),
                );
            }
            let solid = game
                .as_ref()
                .and_then(|g| held::<Object>(g, &k.body_rules))
                .is_some_and(|rules| read(&rules, &k.solid));
            write(&mut command, &k.lag_always, solid);
        });
    }
}

impl GSSimFcOwnCommand {
    /// How far behind `tick` this client is drawing everybody else, and the pair it draws them between.
    ///
    /// Remote players are drawn at the receive timeline less the interpolation delay; the command is for `tick`, ahead
    /// of the server by the input lead. A shot on it was aimed at players as they were drawn, so the difference is the
    /// whole of what the server has to undo: the lead, the flight time and the interpolation delay.
    #[allow(clippy::too_many_arguments)]
    fn measure(
        &mut self,
        k: &Keys,
        tick: i64,
        received: i64,
        drawn: &Drawn,
        clock: &Obj,
        interpolator: Option<Obj>,
        game: Option<&Obj>,
    ) {
        (self.lag_q, self.back, self.span, self.render) = (-1, -1, 0, -1.0);
        let Some(mut interpolator) = interpolator else {
            return;
        };
        if !synced(clock) {
            return;
        }
        // The click was aimed at the frame on screen, drawn a fraction into an earlier tick, not at the start of the tick
        // the receive clock has walked on to since: up to a tick of strafe between the body drawn and the one rewound.
        let at = if drawn.fresh {
            drawn.tick
        } else {
            let delay = crate::gs_net::buffer_calls::stock_interpolator(&interpolator, 1)
                .map_or_else(
                    || ask::<f64>(&mut interpolator, &k.delay_ticks, &[]),
                    |native| native.bind().delay_ticks(),
                );
            received as f64 - delay
        };
        self.lag_q = ((tick as f64 - at) * 4.0).round().clamp(0.0, MAX_LAG_Q) as i64;
        let view = self.lag_q as f64 * 0.25;
        let Some(game) = game else {
            return;
        };
        let unlag: f64 = read(game, &k.max_unlag_ms);
        if unlag <= 0.0 {
            return;
        }
        let game_rate = read::<i64>(game, &k.tick_rate) as f64;
        let lag = view.min((unlag * 0.001).min(LAG_MAX_SEC) * game_rate);
        self.render = tick as f64 - view;
        let at = tick as f64 - lag;
        let pair = crate::gs_net::buffer_calls::stock_interpolator(&interpolator, 2).map_or_else(
            || ask::<Vector2i>(&mut interpolator, &k.bracket_at, &[at.to_variant()]),
            |native| native.bind().bracket_at(at),
        );
        let (older, newer) = (i64::from(pair.x), i64::from(pair.y));
        if older >= 0 && tick - older < 1 << BACK_BITS && newer - older < 1 << SPAN_BITS {
            self.back = tick - older;
            self.span = newer - older;
        }
    }

    /// The remote players within the view cone of the command's aim that the interpolator drew across a sample pair of
    /// their own other than the shared one, or ran on past their newest sample. Asked at the shot's view, not the
    /// collision's capped one: a client drawing more than the cap behind named pairs the server's view tick sat ticks
    /// before, and every target fell to the ring.
    #[allow(clippy::too_many_arguments)]
    fn named(
        &self,
        k: &Keys,
        tick: i64,
        command: &Obj,
        drawn: &Drawn,
        mut interpolator: Obj,
        game: &Obj,
        player: Option<&Obj>,
        roster: Gd<GSSimViewRoster>,
        eye: f64,
        cap: f64,
    ) -> VarArray {
        let Some(steps) = held::<Object>(command, &k.move_) else {
            return VarArray::new();
        };
        let yaw = read::<f64>(&steps, &k.yaw).to_radians();
        let pitch = read::<f64>(&steps, &k.pitch).to_radians();
        let aim = Vector3::new(
            (-yaw.sin() * pitch.cos()) as f32,
            pitch.sin() as f32,
            (-yaw.cos() * pitch.cos()) as f32,
        );
        let feet = player
            .and_then(|p| p.clone().try_cast::<Node3D>().ok())
            .map(|p| p.get_global_position());
        let width: f64 = read(game, &k.shot_view_cone_deg);
        let cone = if width > 0.0 && feet.is_some() {
            width.to_radians().cos()
        } else {
            -2.0
        };
        let from = feet.map_or(Vector3::splat(f32::INFINITY), |f| {
            f + Vector3::new(0.0, eye as f32, 0.0)
        });
        let room = if self.back >= 0 {
            (tick - self.back, tick - self.back + self.span)
        } else {
            (-1, -1)
        };
        // The frame on screen was drawn before any snapshot read since: its samples, not newer ones.
        let newest = if drawn.fresh { drawn.newest } else { 1 << 62 };
        let shot = PackedFloat64Array::from([
            tick as f64,
            cone,
            self.render,
            newest as f64,
            f64::from(u8::from(drawn.fresh)),
            room.0 as f64,
            room.1 as f64,
            SLACK,
            cap,
            EASE_PER_M,
        ]);
        if let Some(native) = crate::gs_net::buffer_calls::stock_interpolator(&interpolator, 4) {
            return native.bind().view_roster_targets(
                roster,
                k.net_position.clone(),
                from,
                aim,
                shot,
            );
        }
        ask(
            &mut interpolator,
            &k.view_roster_targets,
            &[
                roster.to_variant(),
                k.net_position.to_variant(),
                from.to_variant(),
                aim.to_variant(),
                shot.to_variant(),
            ],
        )
    }
}

/// The predicted player's weapon in hand by its place on the wire, 0 with none or while a switch is pending (the server's
/// own switch decides then), bar a deploy ending at `tick`: that shot is the new weapon's. Read before the tick predicts.
fn in_hand(k: &Keys, player: Option<&Obj>, tick: i64, weapons: &VarDictionary) -> i64 {
    let Some(mut arsenal) = player.and_then(|p| held::<Object>(p, &k.arsenal)) else {
        return 0;
    };
    if crate::held_slot::is_switching(&arsenal)
        && !(arsenal.has_method(&k.in_hand_by)
            && ask::<bool>(&mut arsenal, &k.in_hand_by, &[tick.to_variant()]))
    {
        return 0;
    }
    let def = crate::held_slot::current_def(&arsenal)
        .try_to::<Option<Obj>>()
        .ok()
        .flatten();
    let Some(def) = def else {
        return 0;
    };
    let id: StringName = read(&def, &k.id);
    if id.is_empty() {
        return 0;
    }
    weapons
        .get(&id)
        .and_then(|at| at.try_to::<i64>().ok())
        .map_or(0, |at| at + 1)
}

fn ask<T: FromGodot + Default>(of: &mut Obj, method: &StringName, args: &[Variant]) -> T {
    of.call(method, args).try_to_relaxed().unwrap_or_default()
}
