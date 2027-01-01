//! Zombie Zone's people around its physics props, read straight off the players and [`GSSimHordeBodies`]: who pushes
//! which way, and the zombies that tear at a prop in their way as they do at a barricade.

use super::GSSimPropField;
use crate::horde_bodies::GSSimHordeBodies;
use crate::ribbons::v;
use crate::roster_tick::{field, put};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_props::Person;
use gs_sim_props::way::{Siege, Ways};
use std::collections::HashMap;

/// `ZzPlayerState.Life.DEAD`.
const DEAD: i64 = 2;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The members read and written here, made once.
        struct Names { $($n: StringName),* }
        impl Default for Names {
            fn default() -> Self { Self { $($n: StringName::from(stringify!($n).trim_start_matches("r#"))),* } }
        }
    };
}

names! {
    // A player.
    life, watching, controller, state, tunables, current_command, position, velocity, yaw, crouch_fraction, max_speed, r#move,
    walk_speed_scale, radius, stand_height, crouch_height,
    // A zombie's body.
    wish, speed_scale, bash_scale, at_prop,
}

#[derive(Default)]
pub(super) struct Crowd {
    k: Names,
    pub(super) people: Vec<Person>,
    ways: Ways,
    /// The zombies held up now, and what each multiplies the damage by.
    sieges: HashMap<InstanceId, (Siege, f64)>,
    /// Whether every zombie was told once that nothing bars it: props built again know nothing of who tore at the old ones.
    told: bool,
}

#[godot_api(secondary)]
impl GSSimPropField {
    /// Tells the next [method step] of Zombie Zone's `players` (the game's own dictionary): each one alive pushes the way
    /// they walk, held up by the prop or not.
    #[func]
    pub(crate) fn walkers(&mut self, players: VarDictionary) {
        crate::calls::hit("GSSimPropField.walkers");
        if self.client || self.rows.is_empty() {
            return;
        }
        let Crowd { k, people, .. } = &mut self.crowd;
        people.extend(
            players
                .values_array()
                .iter_shared()
                .filter_map(|p| walker(k, &p.try_to().ok()?)),
        );
    }

    /// Tells the next [method step] of the zombies near a prop, and lets those a prop holds up tear at it: `bash` damage a
    /// second times the body's `bash_scale`, and with each blow a shove that moves a prop of the push mass at `shove` m/s.
    /// The body's `at_prop` says that it does; [method GSSimHordeBodies.begin] then stands it there, swinging.
    #[func]
    pub(crate) fn crowd(
        &mut self,
        mut horde: Gd<GSSimHordeBodies>,
        delta: f64,
        bash: f64,
        shove: f64,
    ) {
        crate::calls::hit("GSSimPropField.crowd");
        if self.client {
            return;
        }
        if !std::mem::replace(&mut self.crowd.told, true) {
            let k = &self.crowd.k;
            horde
                .bind_mut()
                .each(|script, _, _, _, _| put(script, &k.at_prop, false));
        }
        if self.rows.is_empty() {
            return;
        }
        let rules = self.field.rules;
        let props = &mut self.field;
        let Crowd {
            k,
            people,
            ways,
            sieges,
            ..
        } = &mut self.crowd;
        ways.read(props);
        let mut old = std::mem::take(sieges);
        horde
            .bind_mut()
            .each(|script, body, radius, height, strike| {
                let who = body.instance_id();
                let had = old.remove(&who);
                let feet = v(body.get_global_position());
                let near = !ways.is_empty() && ways.touching(props, feet, radius, height).is_some();
                if !near && had.is_none() {
                    return;
                }
                let (mut siege, mut scale) = had.unwrap_or_default();
                let was = siege.on();
                let mut barred = None;
                if was.is_none() && near {
                    let wish: Vector3 = field(script, &k.wish).unwrap_or_default();
                    let pace: f64 = field(script, &k.speed_scale).unwrap_or(1.0);
                    let person = Person {
                        feet,
                        velocity: v(wish).scale(pace),
                        radius,
                        height,
                    };
                    barred = ways.barred(props, &person, v(body.get_velocity()));
                    people.push(person);
                }
                let there = near && was.is_none_or(|bar| !props.is_gone(bar.id));
                let blow = siege.tick(delta, barred, there);
                let now = siege.on();
                if let Some(bar) = now {
                    if blow {
                        scale = field(script, &k.bash_scale).unwrap_or(1.0);
                        let mass = props.def(bar.id).map_or(0.0, |d| d.mass);
                        props.let_go(bar.id);
                        if rules.push_mass_max <= 0.0 || mass <= rules.push_mass_max {
                            let impulse = shove * mass.min(rules.push_mass);
                            props.push(bar.id, bar.toward.scale(impulse), Vec3::default());
                        }
                    }
                    props.hurt(bar.id, bash * scale * delta, 0);
                }
                *strike = now.map(|b| b.at);
                if was.is_some() != now.is_some() {
                    put(script, &k.at_prop, now.is_some());
                }
                if near || now.is_some() || siege.remembers() {
                    sieges.insert(who, (siege, scale));
                }
            });
        self.carry_out();
    }
}

fn walker(k: &Names, player: &Gd<Object>) -> Option<Person> {
    if field::<i64>(player, &k.life)? == DEAD || field::<bool>(player, &k.watching)? {
        return None;
    }
    let controller: Gd<Object> = field(player, &k.controller)?;
    let state: Gd<Object> = field(&controller, &k.state)?;
    let tunables: Gd<Object> = field(&controller, &k.tunables)?;
    let size = |name| field::<f64>(&tunables, name);
    let low: f64 = crate::fps_state::field(&state, "crouch_fraction").unwrap_or(0.0);
    let (tall, crouched) = (size(&k.stand_height)?, size(&k.crouch_height)?);
    let mut velocity: Vector3 = crate::fps_state::field(&state, "velocity")?;
    // Flush against a prop the walk is stopped, so it is what they ask for that pushes.
    let asked = field::<Gd<Object>>(&controller, &k.current_command)
        .and_then(|c| field::<Vector2>(&c, &k.r#move))
        .unwrap_or_default();
    if asked.length_squared() > 0.01 {
        let yaw = crate::fps_state::field::<f64>(&state, "yaw")?.to_radians();
        let (sin, cos) = (yaw.sin() as f32, yaw.cos() as f32);
        let way = Vector3::new(
            asked.x * cos - asked.y * sin,
            0.0,
            -asked.x * sin - asked.y * cos,
        )
        .normalized_or_zero();
        let walk = size(&k.max_speed)? * size(&k.walk_speed_scale).unwrap_or(0.5);
        let pace = velocity.dot(way).max(walk as f32);
        velocity = Vector3::new(way.x * pace, velocity.y, way.z * pace);
    }
    Some(Person {
        feet: v(crate::fps_state::field(&state, "position")?),
        velocity: v(velocity),
        radius: size(&k.radius)?,
        height: tall + (crouched - tall) * low,
    })
}
