//! `GSSimUnlagRing`: FC's lag-compensation history (`fc_game_unlag.gd`) held natively, recorded
//! for every player in one call a tick. See [`gs_sim_unlag`] for the rules; this class only moves
//! packed arrays across.

use godot::prelude::*;
use gs_sim_unlag::Rings;

/// Every player's position ring.
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimUnlagRing {
    pub(crate) rings: Rings,
    #[cfg(all(feature = "motor", feature = "players", feature = "events"))]
    names: crate::script_player::ScriptPlayers,
}

#[godot_api]
impl IRefCounted for GSSimUnlagRing {
    fn init(_base: Base<RefCounted>) -> Self {
        GSSimUnlagRing {
            rings: Rings::new(1),
            #[cfg(all(feature = "motor", feature = "players", feature = "events"))]
            names: Default::default(),
        }
    }
}

#[godot_api]
impl GSSimUnlagRing {
    /// The slots a ring made from now on gets (at least 1); existing rings keep theirs.
    #[func]
    pub(crate) fn set_history(&mut self, slots: i64) {
        crate::calls::hit("GSSimUnlagRing.set_history");
        self.rings.set_len(slots.max(1) as usize);
    }

    /// Records tick [param tick] for players [param ids]: feet [param positions] and crouch
    /// fractions [param crouches], row for row. A player whose previous tick lies more than
    /// [param cut] away has its ring cleared first. False (nothing recorded) when the rows differ in length.
    #[func]
    fn record(
        &mut self,
        tick: i64,
        ids: PackedInt64Array,
        positions: PackedVector3Array,
        crouches: PackedFloat32Array,
        cut: f64,
    ) -> bool {
        crate::calls::hit("GSSimUnlagRing.record");
        let (ids, pos, crouch) = (ids.as_slice(), positions.as_slice(), crouches.as_slice());
        if pos.len() != ids.len() || crouch.len() != ids.len() || tick < 0 {
            return false;
        }
        for i in 0..ids.len() {
            let p = pos[i];
            self.rings
                .record(tick, ids[i], [p.x, p.y, p.z], crouch[i], cut);
        }
        true
    }

    /// Records tick [param tick] for everybody of [param state]'s roster, off their resident motor rows. Returns the ids
    /// whose row is missing or out of date: the caller owes [method record] for them.
    #[cfg(all(feature = "motor", feature = "players", feature = "events"))]
    #[func]
    fn record_state(
        &mut self,
        tick: i64,
        state: Gd<crate::player_state::GSSimPlayerState>,
        cut: f64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimUnlagRing.record_state");
        let mut owed = PackedInt64Array::new();
        state.bind().each_current(|s, current| {
            if current && tick >= 0 {
                let feet = s.position.map(|v| v as f32);
                self.rings.record(tick, s.id, feet, s.crouch as f32, cut);
            } else {
                owed.push(s.id);
            }
        });
        owed
    }

    /// Records tick [param tick] for everybody: off [param state]'s resident rows, and off [param players] (the game's
    /// {id: player}) for those out of date there, or for all of them while it is null (the roster is changing).
    #[cfg(all(feature = "motor", feature = "players", feature = "events"))]
    #[func]
    pub(crate) fn record_all(
        &mut self,
        tick: i64,
        state: Option<Gd<crate::player_state::GSSimPlayerState>>,
        players: godot::builtin::AnyDictionary,
        cut: f64,
    ) {
        crate::calls::hit("GSSimUnlagRing.record_all");
        if tick < 0 {
            return;
        }
        let mut owed = Vec::new();
        match &state {
            Some(state) => state.bind().each_current(|s, current| {
                if current {
                    let feet = s.position.map(|v| v as f32);
                    self.rings.record(tick, s.id, feet, s.crouch as f32, cut);
                } else {
                    owed.push(s.id);
                }
            }),
            None => owed.extend(crate::script_player::ids(&players)),
        }
        for id in owed {
            if let Some((feet, crouch)) = self.names.stand(&players, id) {
                self.rings
                    .record(tick, id, feet.to_array(), crouch as f32, cut);
            }
        }
    }

    /// Records tick [param tick] for everybody in [param players], whatever the game keys them by, under their
    /// `entity_id`; standing, since a game that asks only for a position needs no crouch.
    #[func]
    pub(crate) fn record_seated(
        &mut self,
        tick: i64,
        players: godot::builtin::AnyDictionary,
        cut: f64,
    ) {
        crate::calls::hit("GSSimUnlagRing.record_seated");
        let seat = [
            StringName::from("entity_id"),
            StringName::from("controller"),
            StringName::from("state"),
            StringName::from("position"),
        ];
        for player in players.values_shared() {
            let Ok(player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            let Ok(id) = player.get(&seat[0]).try_to::<i64>() else {
                continue;
            };
            let feet = player
                .get(&seat[1])
                .try_to::<Gd<Object>>()
                .and_then(|c| c.get(&seat[2]).try_to::<Gd<Object>>())
                .and_then(|s| s.get(&seat[3]).try_to::<Vector3>());
            if let Ok(feet) = feet {
                self.rings.record(tick, id, feet.to_array(), 0.0, cut);
            }
        }
    }

    /// Where player [param id] was at fractional tick [param at]; null when not recorded.
    #[func]
    fn position_at(&self, id: i64, at: f64) -> Variant {
        crate::calls::hit("GSSimUnlagRing.position_at");
        match self.rings.position_at(id, at) {
            Some(p) => Vector3::new(p[0], p[1], p[2]).to_variant(),
            None => Variant::nil(),
        }
    }

    /// Player [param id]'s crouch fraction at [param at]; -1 when not recorded.
    #[func]
    fn crouch_at(&self, id: i64, at: f64) -> f64 {
        crate::calls::hit("GSSimUnlagRing.crouch_at");
        self.rings.crouch_at(id, at)
    }

    /// `[centres, radii]`, one sphere per player recorded since [param oldest]: every position [method position_at] can
    /// answer from that tick on, moved by [param offset] and widened by [param pad] metres (feet to body, and the body's
    /// own size). What `GSSimBulletFlight.rewound` takes.
    #[func]
    fn swept(&self, oldest: f64, offset: Vector3, pad: f64) -> VarArray {
        crate::calls::hit("GSSimUnlagRing.swept");
        let (mut centres, mut radii) = (PackedVector3Array::new(), PackedFloat64Array::new());
        for (c, r) in self.rings.swept(oldest) {
            centres.push(Vector3::new(c[0], c[1], c[2]) + offset);
            radii.push(r + pad);
        }
        varray![&centres, &radii]
    }

    /// Whether player [param id] has a ring.
    #[func]
    fn has(&self, id: i64) -> bool {
        crate::calls::hit("GSSimUnlagRing.has");
        self.rings.has(id)
    }

    /// Drops player [param id]'s ring (a player who left).
    #[func]
    fn forget(&mut self, id: i64) {
        crate::calls::hit("GSSimUnlagRing.forget");
        self.rings.forget(id);
    }

    /// Drops every ring.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimUnlagRing.clear");
        self.rings.clear();
    }
}
