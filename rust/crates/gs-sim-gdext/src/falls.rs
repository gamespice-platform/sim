//! `GSSimFalls`: how fast each living player of the server's resident table fell as the tick began, for Fatal Contact's
//! `_resolve_stomps`, and whose head is under them.

use crate::player_state::GSSimPlayerState;
use crate::script_player::{ScriptPlayers, ids};
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_players::falls::{Falls, Landing};
use gs_sim_players::state::Sense;
use gs_sim_players::stomps::{Body, Rules, Stomps};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFalls {
    falls: Falls,
    stomps: Stomps,
    rules: Rules,
    /// The shared hull: radius, standing and crouched height.
    hull: [f64; 3],
    names: ScriptPlayers,
}

/// The players of `table` as the tick has them, or of `players` alone while the table is being rebuilt; None for one
/// whose row the script's own objects answer for.
fn rows(
    table: Option<&Gd<GSSimPlayerState>>,
    players: &AnyDictionary,
) -> Vec<(i64, Option<Sense>)> {
    let Some(table) = table else {
        return ids(players).map(|id| (id, None)).collect();
    };
    let mut out = Vec::new();
    table
        .bind()
        .each_current(|s, current| out.push((s.id, current.then_some(s))));
    out
}

impl GSSimFalls {
    fn landings(
        &mut self,
        state: Option<&Gd<GSSimPlayerState>>,
        players: &AnyDictionary,
        least: f64,
        sides: bool,
        tick: i64,
    ) -> Vec<(i64, i64, f64)> {
        if self.falls.at_least(least).next().is_none() {
            return Vec::new();
        }
        let [radius, stand, crouched] = self.hull;
        let mut bodies = Vec::new();
        for (id, sense) in rows(state, players) {
            let (alive, team, feet, crouch) = match sense {
                Some(s) => (s.alive, s.team, s.position.map(|v| v as f32), s.crouch),
                None => match self.names.read(players, id) {
                    Some(p) => (p.alive, p.team, p.feet.to_array(), p.crouch),
                    None => continue,
                },
            };
            if alive {
                bodies.push(Body {
                    id,
                    team: if sides { team } else { -1 },
                    feet,
                    height: stand + (crouched - stand) * crouch,
                    radius,
                });
            }
        }
        bodies.sort_unstable_by_key(|b| b.id);
        let falls = self.falls.at_least(least);
        self.stomps.find(&self.rules, falls, &bodies, tick)
    }
}

#[godot_api]
impl GSSimFalls {
    /// 2: the whole tick (`note_all`, `set_stomps`, `land`), out-of-date players read here off `players`.
    #[constant]
    const API: i64 = 2;

    /// Starts a tick: how fast every living player falls. [param state] is the resident table, or null while the roster
    /// changes; [param players] is the game's {id: player}, read only for whom the table cannot answer.
    #[func]
    pub(crate) fn note_all(&mut self, state: Option<Gd<GSSimPlayerState>>, players: AnyDictionary) {
        crate::calls::hit("GSSimFalls.note_all");
        self.falls.clear();
        let rows = rows(state.as_ref(), &players);
        self.stomps
            .keep(|id| rows.iter().any(|(here, _)| *here == id));
        for (id, sense) in rows {
            let up = match sense {
                Some(s) => s.alive.then_some(s.velocity[1] as f32),
                None => {
                    let read = self.names.read(&players, id).filter(|p| p.alive);
                    read.map(|p| p.velocity.y)
                }
            };
            if let Some(up) = up {
                self.falls.note(id, Some(f64::from(up)));
            }
        }
    }

    /// The rules [method land] judges by: the head gap allowed, the wait in ticks, whether a team mate counts, and the
    /// hull everybody shares.
    #[func]
    pub(crate) fn set_stomps(
        &mut self,
        tolerance: f64,
        wait: i64,
        same_team: bool,
        radius: f64,
        stand: f64,
        crouched: f64,
    ) {
        crate::calls::hit("GSSimFalls.set_stomps");
        self.rules = Rules {
            head_tolerance: tolerance,
            cooldown_ticks: wait,
            same_team,
        };
        self.hull = [radius, stand, crouched];
    }

    /// Calls [param landed] with (the faller, the one landed on, the speed) for everybody noted falling at [param least]
    /// or faster who came down on a living player's head. [param sides] is whether the match has teams.
    #[func(gd_self)]
    pub(crate) fn land(
        mut this: Gd<Self>,
        state: Option<Gd<GSSimPlayerState>>,
        players: AnyDictionary,
        least: f64,
        sides: bool,
        tick: i64,
        landed: Callable,
    ) {
        crate::calls::hit("GSSimFalls.land");
        let found = this
            .bind_mut()
            .landings(state.as_ref(), &players, least, sides, tick);
        // No borrow is held: a kill's own listeners may call back into this object.
        for (id, victim, fall) in found {
            landed.call(&[id.to_variant(), victim.to_variant(), fall.to_variant()]);
        }
    }

    /// Starts a tick: the vertical speed of every living player of [param state]'s roster, off their resident motor
    /// rows. Returns the ids whose row is missing or out of date: the caller owes [method tell] for each.
    #[func]
    fn note(&mut self, state: Gd<GSSimPlayerState>) -> PackedInt64Array {
        crate::calls::hit("GSSimFalls.note");
        let mut owed = PackedInt64Array::new();
        self.falls.clear();
        state.bind().each_current(|s, current| {
            if !s.alive {
                return;
            }
            // The script's velocity is a Vector3: rounded to f32 once, as it reads it.
            let up = current.then(|| f64::from(s.velocity[1] as f32));
            self.falls.note(s.id, up);
            if up.is_none() {
                owed.push(s.id);
            }
        });
        owed
    }

    /// The vertical speed of a player [method note] could not read; they keep their place in the order.
    #[func]
    fn tell(&mut self, id: i64, up: f64) -> bool {
        crate::calls::hit("GSSimFalls.tell");
        self.falls.tell(id, up)
    }

    /// Who fell at [param least] metres a second or faster, in the roster's order.
    #[func]
    fn fallers(&self, least: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimFalls.fallers");
        self.falls.at_least(least).map(|(id, _)| id).collect()
    }

    /// The speeds of [method fallers], row for row.
    #[func]
    fn speeds(&self, least: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimFalls.speeds");
        self.falls.at_least(least).map(|(_, fall)| fall).collect()
    }

    /// The ids, ascending, of the living players of [param state]'s roster but [param attacker] whose head may be under
    /// [param feet]: [param body] is the shared hull's radius and standing height, then the head gap allowed. A player
    /// whose motor row is missing or out of date is named too: the script's own test follows for each.
    #[func]
    fn under(
        &self,
        state: Gd<GSSimPlayerState>,
        attacker: i64,
        feet: Vector3,
        body: Vector3,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimFalls.under");
        let landing = Landing {
            feet: [feet.x, feet.y, feet.z].map(f64::from),
            radius: f64::from(body.x),
            height: f64::from(body.y),
            tolerance: f64::from(body.z),
        };
        let mut ids = Vec::new();
        state.bind().each_current(|s, current| {
            if s.alive && s.id != attacker && (!current || landing.over(s.position)) {
                ids.push(s.id);
            }
        });
        ids.sort_unstable();
        ids.into()
    }
}
