//! What the stand-ins' driver is told at the top of a tick, read from the world's own objects.

use super::*;
use crate::names::{names, read, read_dict};

names!(Keys {
    _tick,
    tick_rate,
    round_number,
    players,
    sides,
    config,
    bot_trap_delay,
    bot_fumble_chance,
    random,
    run_speed,
    gravity,
    jump_height,
    air_accelerate,
    button_reach,
    reaction,
});

/// `GSBotProfile`'s numbers in the order [`GSSimDeathrunDrive::set_fight`] takes them, the eye's height after them.
const FIGHT: [&str; 17] = [
    "prediction",
    "track_lag",
    "overshoot",
    "aim_floor",
    "aim_settle",
    "fire_cone",
    "turn_smooth",
    "turn_rate",
    "max_range",
    "burst_range",
    "burst",
    "burst_pause",
    "memory",
    "reaction",
    "react_jitter",
    "notice",
    "aim_error",
];

thread_local! {
    static KEYS: Keys = Keys::default();
    static PROFILE: [StringName; 17] = FIGHT.map(StringName::from);
}

#[godot_api(secondary)]
impl GSSimDeathrunDrive {
    /// [`Self::set_fight`] and [`Self::begin`] from `world` (a `DrGame`) and the difficulty `profile` it plays on: its
    /// tick, players, sides and movement rules. An activator's delay is the operator's, scaled by how quickly the
    /// profile reacts against `usual`. Rays are cast in the world's own space.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin_for(
        &mut self,
        world: Gd<Node3D>,
        profile: Gd<Object>,
        usual: f64,
        eye: f64,
        route: Option<Gd<GSSimTraps>>,
        fired: PackedInt32Array,
        mask: i64,
    ) {
        crate::calls::hit("GSSimDeathrunDrive.begin_for");
        KEYS.with(|k| {
            let Some(config) = crate::names::held::<Object>(&world, &k.config) else {
                return;
            };
            let mut fight: PackedFloat64Array =
                PROFILE.with(|names| names.iter().map(|name| number(&profile, name)).collect());
            fight.push(eye);
            self.set_fight(fight, read(&world, &k.round_number));
            self.chance = crate::names::held::<Object>(&world, &k.random).map(|random| {
                (
                    random,
                    read(&world, &k.round_number),
                    number(&config, &k.bot_fumble_chance),
                )
            });
            let rate: i64 = read(&world, &k.tick_rate);
            let reacts = number(&profile, &k.reaction) / usual;
            let delay = number(&config, &k.bot_trap_delay) * reacts * rate as f64;
            let rules = [
                &k.run_speed,
                &k.gravity,
                &k.jump_height,
                &k.air_accelerate,
                &k.button_reach,
            ]
            .map(|name| number(&config, name));
            let space = world
                .get_world_3d()
                .and_then(|w| w.get_direct_space_state());
            self.begin(
                read_dict(&world, &k.players),
                read_dict(&world, &k.sides),
                route,
                fired,
                Vector3i::new(
                    read::<i64>(&world, &k._tick) as i32,
                    rate as i32,
                    delay as i32,
                ),
                PackedFloat64Array::from(rules),
                mask,
                space,
            );
        });
    }
}

/// A number property, whole or not.
fn number(of: &Gd<Object>, name: &StringName) -> f64 {
    crate::game_frame::float(&of.get(name))
}
