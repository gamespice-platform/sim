//! `GSSimHullWorld`: where every player stands during a server's players' loop, so a motor tick
//! gathers the other players' standing hulls natively (`GSSimFpsBody` hulls mode 3) instead of
//! asking the game script once per player and tick.
//!
//! The answer is the script gather's to the bit (game-fatal-contact `_add_hulls_local`): the roster in
//! order, skipping the mover, a slot without a controller, one farther than the reach (the
//! squared distance in `f32`, as `Vector3.distance_squared_to`), a dead one and a pair the
//! pair callable lets pass; each box `AABB(feet - Vector3(r, 0, r), Vector3(r * 2, h, r * 2))`.
//!
//! It also files the players in FC's hull grid (`FcHullGrid`, [`hull_grid`]) for the script gathers
//! of lag-compensated movers: filed where each stood at `begin`, re-filed where its own turn left it
//! (`refile`, `turn`), never by a batch running a motor ahead; `near` is the grid's answer.
//!
//! On a server a lag-compensated mover's slot is given its view (`GSSimRosterReads.hulls` given
//! the lags): it stops at each player where the unlag ring had them then, as
//! [`crate::hull_rows::GSSimHullRows::lagged`] answers.
//!
//! A predicting client has no live positions for its mover: the game's own list for that tick (the lagged,
//! set-back boxes) is held for the slot instead ([`GSSimHullWorld::hold`]) and answered as it stands.

use std::collections::HashMap;

use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_motor::Vec3 as V3;
use gs_sim_motor::slide::Aabb as SlideBox;
use gs_sim_players::hull_grid;

/// Per slot in [`GSSimHullWorld::begin`]'s data: x, y, z, radius, stand height, flags.
const SLOT_LEN: usize = 6;
/// The slot has a controller and a state.
const PRESENT: i64 = 1;
/// The player is alive.
const ALIVE: i64 = 2;
/// The slot may gather natively (no lag compensation for this mover).
const NATIVE: i64 = 4;

/// A slot's controller state and its standing and crouched hull heights, so its own turn resizes it.
struct Tracked {
    state: Gd<Object>,
    fraction: StringName,
    stand: f64,
    low: f64,
}

/// Where the players stand during one players' loop, and this loop's pair answers.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHullWorld {
    live: bool,
    ids: Vec<i64>,
    feet: Vec<V3>,
    /// Where the game last said each stands: `feet` without a batch's ticks run ahead (`set_feet`).
    stood: Vec<V3>,
    radius: Vec<f64>,
    height: Vec<f64>,
    flags: Vec<i64>,
    reach_sq: f64,
    pair: Option<Callable>,
    /// Pair answers this loop, row-major by slot: 0 unasked, 1 blocks, 2 passes.
    memo: Vec<u8>,
    /// Each slot's side when the game filed them ([`Self::sides`]; 0 none), else empty.
    side: Vec<i64>,
    /// The number each side text got, kept from loop to loop ([`Self::sides_asked`]).
    side_ids: HashMap<String, i64>,
    #[init(val = StringName::from("team"))]
    team: StringName,
    /// The answers for a pair on one side and for any other pair, with `side` filed.
    same_blocks: bool,
    other_blocks: bool,
    /// Per slot what its player (or side) asked for, teammates then enemies: -1 nothing, 0 pass, 1 block. Empty: nobody did.
    wishes: Vec<[i64; 2]>,
    gathers: i64,
    pair_calls: i64,
    /// Per slot the hull grid cell it is filed in ([`hull_grid::UNFILED`]: not present).
    filed: Vec<i64>,
    near_buf: Vec<i64>,
    /// Per slot what [`Self::resize`] reads; an empty one keeps the height `begin` was given.
    tracked: Vec<Option<Tracked>>,
    /// The slot whose boxes are held, and the boxes ([`Self::hold`]).
    held: Option<i64>,
    held_boxes: Vec<SlideBox>,
    /// Per slot the view of a lag-compensated mover (`[at, older, span]`), for one loop.
    views: Vec<Option<[f64; 3]>>,
    /// Per slot whether the player was never sent: a lag-compensated mover walks through it.
    unsent: Vec<bool>,
    #[cfg(feature = "unlag")]
    ring: Option<Gd<crate::unlag::GSSimUnlagRing>>,
    /// The position extent, position bits and crouch bits the ring's samples are rounded as.
    wire: [f64; 3],
    /// The squared distance, by where they stand now, past which a lagged mover ignores a player.
    coarse_sq: f64,
}

impl GSSimHullWorld {
    /// Until [`Self::release`], slot `slot` stops at exactly `boxes` (an Array of AABB), wherever it stands.
    pub(crate) fn hold(&mut self, slot: i64, boxes: &VarArray) {
        self.held_boxes.clear();
        for v in boxes.iter_shared() {
            let b = v.try_to::<Aabb>().unwrap_or_default();
            self.held_boxes.push(SlideBox {
                pos: V3::new(b.position.x, b.position.y, b.position.z),
                size: V3::new(b.size.x, b.size.y, b.size.z),
            });
        }
        self.held = Some(slot);
    }

    pub(crate) fn release(&mut self) {
        self.held = None;
    }

    /// Drops what the last loop tracked and the views it was given.
    pub(crate) fn untrack(&mut self) {
        self.tracked.clear();
        self.views.clear();
        self.unsent.clear();
    }

    /// What a lag-compensated mover is answered from: the unlag `ring` and the squared reach by present
    /// position `coarse_sq`. The samples are not rounded until [`Self::set_wire`] says how they are sent.
    #[cfg(feature = "unlag")]
    pub(crate) fn name_ring(&mut self, ring: Gd<crate::unlag::GSSimUnlagRing>, coarse_sq: f64) {
        (self.ring, self.wire, self.coarse_sq) = (Some(ring), [0.0; 3], coarse_sq);
    }

    /// Forgets the ring, so no view is filed.
    pub(crate) fn drop_ring(&mut self) {
        #[cfg(feature = "unlag")]
        {
            self.ring = None;
        }
    }

    /// `[position extent, position bits, crouch bits]` of the samples as sent, 0 bits: not rounded.
    pub(crate) fn set_wire(&mut self, wire: &[f64]) {
        if let Ok(wire) = <[f64; 3]>::try_from(wire) {
            self.wire = wire;
        }
    }

    /// Slot `slot`'s mover saw the others at `view` (`[at, older, span]`), for the loop about to begin.
    pub(crate) fn view(&mut self, slot: usize, view: [f64; 3]) {
        if self.views.len() <= slot {
            self.views.resize(slot + 1, None);
        }
        self.views[slot] = Some(view);
    }

    /// Slot `slot`'s player was never sent.
    pub(crate) fn mark_unsent(&mut self, slot: usize) {
        if self.unsent.len() <= slot {
            self.unsent.resize(slot + 1, false);
        }
        self.unsent[slot] = true;
    }

    /// Slot `slot`'s hull follows `state.fraction` between `stand` and `low` from its turn on.
    pub(crate) fn track(
        &mut self,
        slot: usize,
        state: Gd<Object>,
        fraction: StringName,
        stand: f64,
        low: f64,
    ) {
        if self.tracked.len() <= slot {
            self.tracked.resize_with(slot + 1, || None);
        }
        self.tracked[slot] = Some(Tracked {
            state,
            fraction,
            stand,
            low,
        });
    }

    /// Slot `slot`'s hull as tall as its player is crouched now, as the script gather reads it.
    fn resize(&mut self, slot: i64) {
        let Ok(s) = usize::try_from(slot) else {
            return;
        };
        let (Some(Some(t)), Some(height)) = (self.tracked.get(s), self.height.get_mut(s)) else {
            return;
        };
        let Ok(part) = t.state.get(&t.fraction).try_to::<f64>() else {
            return;
        };
        *height = if part > 0.0 {
            t.stand + (t.low - t.stand) * part
        } else {
            t.stand
        };
    }

    fn place(&mut self, slot: i64, at: V3) {
        if let Some(s) = usize::try_from(slot).ok().filter(|s| *s < self.feet.len()) {
            self.feet[s] = at;
            self.stood[s] = at;
        }
    }

    /// The roster of the loop under way, for a caller about to [`Self::file_sides`].
    pub(crate) fn slot_ids(&self) -> Option<Vec<i64>> {
        self.live.then(|| self.ids.clone())
    }

    /// Files each slot's side by its text (empty: none) and what it asked for (`wishes`, empty when nobody did), so
    /// the loop's pairs are answered here. False when the loop is not the one `ids` came from.
    pub(crate) fn file_sides(
        &mut self,
        ids: &[i64],
        texts: Vec<String>,
        wishes: Vec<[i64; 2]>,
        same: bool,
        other: bool,
    ) -> bool {
        self.side.clear();
        self.wishes.clear();
        if !self.live || self.ids != ids || texts.len() != ids.len() {
            return false;
        }
        for text in texts {
            let at = if text.is_empty() {
                0
            } else {
                let next = self.side_ids.len() as i64 + 1;
                *self.side_ids.entry(text).or_insert(next)
            };
            self.side.push(at);
        }
        self.wishes = wishes;
        self.same_blocks = same;
        self.other_blocks = other;
        true
    }

    /// Where slot `slot` stands now (the begin feet, or its last [`Self::moved`]), widened from f32.
    pub(crate) fn feet_at(&self, slot: usize) -> Option<[f64; 3]> {
        self.feet
            .get(slot)
            .map(|f| [f64::from(f.x), f64::from(f.y), f64::from(f.z)])
    }
}

/// Each player's side by a game's own rule, asked once per player: empty for none.
pub(crate) fn side_texts(side_fn: &Callable, ids: &[i64]) -> Vec<String> {
    if !side_fn.is_valid() {
        return vec![String::new(); ids.len()];
    }
    ids.iter()
        .map(|id| {
            let side = side_fn.call(&[id.to_variant()]);
            if side.is_nil() {
                String::new()
            } else {
                side.stringify().to_string()
            }
        })
        .collect()
}

#[godot_api]
impl GSSimHullWorld {
    /// Starts a players' loop: `ids` the roster in order, `data` per slot x, y, z, radius, stand
    /// height and flags (1 present, 2 alive, 4 may gather natively), `pair` the symmetric
    /// `(id, other_id) -> bool` blocks test (invalid: every pair blocks), `reach_sq` the squared
    /// reach. The pair answers of an earlier loop are dropped.
    #[func]
    pub(crate) fn begin(
        &mut self,
        ids: PackedInt64Array,
        data: PackedFloat64Array,
        pair: Callable,
        reach_sq: f64,
    ) {
        crate::calls::hit("GSSimHullWorld.begin");
        let (ids, d) = (ids.as_slice(), data.as_slice());
        let n = ids.len().min(d.len() / SLOT_LEN);
        self.ids.clear();
        self.feet.clear();
        self.stood.clear();
        self.radius.clear();
        self.height.clear();
        self.flags.clear();
        self.filed.clear();
        for (i, &id) in ids.iter().enumerate().take(n) {
            let s = &d[i * SLOT_LEN..(i + 1) * SLOT_LEN];
            self.ids.push(id);
            self.feet
                .push(V3::new(s[0] as f32, s[1] as f32, s[2] as f32));
            self.radius.push(s[3]);
            self.height.push(s[4]);
            self.flags.push(s[5] as i64);
            self.filed.push(if (s[5] as i64) & PRESENT != 0 {
                hull_grid::key_at(s[0] as f32, s[2] as f32)
            } else {
                hull_grid::UNFILED
            });
        }
        self.stood.extend_from_slice(&self.feet);
        self.memo.clear();
        self.memo.resize(n * n, 0);
        self.pair = pair.is_valid().then_some(pair);
        self.side.clear();
        self.wishes.clear();
        self.reach_sq = reach_sq;
        self.live = true;
    }

    /// After `begin`, for a pair test that only compares sides: `side` per slot (0 or less: none),
    /// `same` whether two of one side block, `other` whether any other two do. The loop's pairs are
    /// then answered here and the pair callable is not asked. False (the callable stays in use)
    /// when the world is not live or `side` is not one per slot.
    #[func]
    fn sides(&mut self, side: PackedInt64Array, same: bool, other: bool) -> bool {
        crate::calls::hit("GSSimHullWorld.sides");
        self.side.clear();
        if !self.live || side.len() != self.ids.len() {
            return false;
        }
        self.side.extend_from_slice(side.as_slice());
        self.same_blocks = same;
        self.other_blocks = other;
        true
    }

    /// [method sides] from a scoreboard's `records` (by the id as text; none is no side), each side a record's `team`.
    #[func]
    pub(crate) fn sides_from(&mut self, records: AnyDictionary, same: bool, other: bool) -> bool {
        crate::calls::hit("GSSimHullWorld.sides_from");
        self.side.clear();
        if !self.live {
            return false;
        }
        for id in &self.ids {
            let team = records
                .get(&id.to_variant().stringify())
                .and_then(|r| r.try_to::<Gd<Object>>().ok())
                .and_then(|r| r.get(&self.team).try_to::<i64>().ok());
            self.side.push(team.unwrap_or(0).max(0));
        }
        self.same_blocks = same;
        self.other_blocks = other;
        true
    }

    /// [method sides] by asking [param side_fn] (a game's own rule: a player id to its side, null or empty for none)
    /// once per slot. Nothing is held while it runs, so the rule may ask this world.
    #[func(gd_self)]
    pub(crate) fn sides_asked(
        mut this: Gd<Self>,
        side_fn: Callable,
        same: bool,
        other: bool,
    ) -> bool {
        crate::calls::hit("GSSimHullWorld.sides_asked");
        let Some(ids) = this.bind_mut().slot_ids() else {
            return false;
        };
        let texts = side_texts(&side_fn, &ids);
        this.bind_mut()
            .file_sides(&ids, texts, Vec::new(), same, other)
    }

    /// Slot `slot` has ticked: it now stands at `x, y, z`.
    #[func]
    pub(crate) fn moved(&mut self, slot: i64, x: f64, y: f64, z: f64) {
        crate::calls::hit("GSSimHullWorld.moved");
        self.place(slot, V3::new(x as f32, y as f32, z as f32));
        self.resize(slot);
    }

    /// Slot `slot` died (or came back) during the loop.
    #[func]
    pub(crate) fn set_alive(&mut self, slot: i64, alive: bool) {
        crate::calls::hit("GSSimHullWorld.set_alive");
        if let Some(f) = usize::try_from(slot)
            .ok()
            .and_then(|s| self.flags.get_mut(s))
        {
            *f = if alive { *f | ALIVE } else { *f & !ALIVE };
        }
    }

    /// Slot `slot`'s turn left it at `x, _, z`: re-filed in the hull grid (`FcHullGrid.moved`).
    #[func]
    pub(crate) fn refile(&mut self, slot: i64, x: f64, z: f64) {
        crate::calls::hit("GSSimHullWorld.refile");
        if let Some(k) = usize::try_from(slot)
            .ok()
            .and_then(|s| self.filed.get_mut(s))
        {
            *k = hull_grid::key_at(x as f32, z as f32);
        }
    }

    /// The end of slot `slot`'s turn in one call: re-filed at `x, y, z` (`refile`), standing there
    /// for the gathers when `move_feet` (`moved`), and not alive any more when `dead` (`set_alive`).
    #[func]
    pub(crate) fn turn(&mut self, slot: i64, x: f64, y: f64, z: f64, move_feet: bool, dead: bool) {
        crate::calls::hit("GSSimHullWorld.turn");
        self.refile(slot, x, z);
        if move_feet {
            self.place(slot, V3::new(x as f32, y as f32, z as f32));
        }
        self.resize(slot);
        if dead {
            self.set_alive(slot, false);
        }
    }

    /// The hull grid's answer for an asker at `x, _, z` (`FcHullGrid.near`): every filed slot in a
    /// cell the square of half side `sqrt(reach_sq)` touches, ascending.
    #[func]
    pub(crate) fn near(&mut self, x: f64, z: f64, reach_sq: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimHullWorld.near");
        let mut buf = std::mem::take(&mut self.near_buf);
        hull_grid::near(&self.filed, x as f32, z as f32, reach_sq, &mut buf);
        let out = PackedInt64Array::from(&buf[..]);
        self.near_buf = buf;
        out
    }

    /// The loop is over: a motor tick asking from now on gets no answer and gathers by script.
    #[func]
    pub(crate) fn end(&mut self) {
        crate::calls::hit("GSSimHullWorld.end");
        self.live = false;
        self.drop_ring();
        // The next loop tracks again when its reads are native; a script loop must find no heights.
        self.untrack();
    }

    #[func]
    fn is_live(&self) -> bool {
        crate::calls::hit("GSSimHullWorld.is_live");
        self.live
    }

    /// The boxes slot `slot` standing at `x, y, z` stops at, as an Array of AABB, whether or not
    /// the slot may gather natively (a test's check against the script gather); empty when the
    /// world is not live.
    #[func]
    pub(crate) fn gather(&mut self, slot: i64, x: f64, y: f64, z: f64) -> VarArray {
        crate::calls::hit("GSSimHullWorld.gather");
        let mut boxes = Vec::new();
        let me = V3::new(x as f32, y as f32, z as f32);
        let mut out = VarArray::new();
        if self.fill(slot, me, true, &mut boxes) {
            for b in boxes {
                let aabb = Aabb::new(
                    Vector3::new(b.pos.x, b.pos.y, b.pos.z),
                    Vector3::new(b.size.x, b.size.y, b.size.z),
                );
                out.push(&aabb.to_variant());
            }
        }
        out
    }

    /// Native gathers and pair-callable calls since the last reset.
    #[func]
    fn counters(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimHullWorld.counters");
        PackedInt64Array::from(&[self.gathers, self.pair_calls][..])
    }

    #[func]
    fn reset_counters(&mut self) {
        crate::calls::hit("GSSimHullWorld.reset_counters");
        self.gathers = 0;
        self.pair_calls = 0;
    }
}

impl GSSimHullWorld {
    /// Where slot `slot` stands, for a batch that moves it and may have to put it back.
    pub fn feet(&self, slot: i64) -> Option<V3> {
        usize::try_from(slot)
            .ok()
            .and_then(|s| self.feet.get(s))
            .copied()
    }

    pub fn set_feet(&mut self, slot: i64, at: V3) {
        if let Some(f) = usize::try_from(slot)
            .ok()
            .and_then(|s| self.feet.get_mut(s))
        {
            *f = at;
        }
    }

    /// Fills `out` with the boxes slot `slot`, standing at `me`, stops at. False (nothing
    /// written) when the world is not live or, unless `any`, the slot may not gather natively.
    pub fn fill(&mut self, slot: i64, me: V3, any: bool, out: &mut Vec<SlideBox>) -> bool {
        self.fill_at(slot, me, any, false, out)
    }

    /// [`Self::fill`] in slot `slot`'s own turn after its motor (a push volume's slide): the slots
    /// after it have not had theirs, so they stand where the game last said, whatever a batch ran ahead.
    pub fn fill_in_turn(&mut self, slot: i64, me: V3, out: &mut Vec<SlideBox>) -> bool {
        self.fill_at(slot, me, false, true, out)
    }

    fn fill_at(
        &mut self,
        slot: i64,
        me: V3,
        any: bool,
        in_turn: bool,
        out: &mut Vec<SlideBox>,
    ) -> bool {
        if self.held == Some(slot) {
            out.clear();
            out.extend_from_slice(&self.held_boxes);
            self.gathers += 1;
            return true;
        }
        let n = self.ids.len();
        let Ok(me_i) = usize::try_from(slot) else {
            return false;
        };
        if !self.live || me_i >= n || (!any && self.flags[me_i] & NATIVE == 0) {
            return false;
        }
        out.clear();
        self.gathers += 1;
        #[cfg(feature = "unlag")]
        if let Some(&Some(view)) = self.views.get(me_i) {
            self.fill_lagged(me_i, me, view, in_turn, out);
            return true;
        }
        for i in 0..n {
            if i == me_i || self.flags[i] & PRESENT == 0 {
                continue;
            }
            let f = if in_turn && i > me_i {
                self.stood[i]
            } else {
                self.feet[i]
            };
            let (dx, dy, dz) = (me.x - f.x, me.y - f.y, me.z - f.z);
            let d2 = dx * dx + dy * dy + dz * dz;
            if d2 as f64 > self.reach_sq || self.flags[i] & ALIVE == 0 {
                continue;
            }
            if !self.blocks(me_i, i) {
                continue;
            }
            let r = self.radius[i];
            let rf = r as f32;
            let w = (r * 2.0) as f32;
            out.push(SlideBox {
                pos: V3::new(f.x - rf, f.y - 0.0, f.z - rf),
                size: V3::new(w, self.height[i] as f32, w),
            });
        }
        true
    }

    /// Whether slot `me` and slot `other` block each other, asked once per pair and loop.
    fn blocks(&mut self, me: usize, other: usize) -> bool {
        if !self.side.is_empty() {
            let one_side = self.side[me] > 0 && self.side[me] == self.side[other];
            let base = if one_side {
                self.same_blocks
            } else {
                self.other_blocks
            };
            let (Some(a), Some(b)) = (self.wishes.get(me), self.wishes.get(other)) else {
                return base;
            };
            let rel = usize::from(!one_side);
            return crate::port_gs_team::settle(base, a[rel], b[rel]);
        }
        let Some(pair) = &self.pair else {
            return true;
        };
        let n = self.ids.len();
        let mut known = self.memo[me * n + other];
        if known == 0 {
            self.pair_calls += 1;
            let v = pair.call(&[self.ids[me].to_variant(), self.ids[other].to_variant()]);
            known = if v.booleanize() { 1 } else { 2 };
            self.memo[me * n + other] = known;
            self.memo[other * n + me] = known;
        }
        known == 1
    }

    /// [`Self::fill_at`] for a mover with a view: `GSSimHullRows.lagged` over the whole loop's slots.
    #[cfg(feature = "unlag")]
    fn fill_lagged(
        &mut self,
        me_i: usize,
        me: V3,
        view: [f64; 3],
        in_turn: bool,
        out: &mut Vec<SlideBox>,
    ) {
        let Some(ring) = self.ring.clone() else {
            return;
        };
        let ring = ring.bind();
        let me = Vector3::new(me.x, me.y, me.z);
        for i in 0..self.ids.len() {
            if i == me_i
                || self.flags[i] & PRESENT == 0
                || self.unsent.get(i).copied().unwrap_or(false)
            {
                continue;
            }
            let f = if in_turn && i > me_i {
                self.stood[i]
            } else {
                self.feet[i]
            };
            let now = Vector3::new(f.x, f.y, f.z);
            if f64::from(now.distance_squared_to(me)) > self.coarse_sq
                || self.flags[i] & ALIVE == 0
                || !self.blocks(me_i, i)
            {
                continue;
            }
            let (then, part) = crate::hull_rows::seen(&ring.rings, self.ids[i], view, self.wire);
            let feet = then.map_or(now, |p| Vector3::new(p[0], p[1], p[2]));
            if f64::from(feet.distance_squared_to(me)) > self.reach_sq {
                continue;
            }
            let tracked = self.tracked.get(i).and_then(Option::as_ref);
            let height = match (part, tracked) {
                (Some(part), Some(t)) => t.stand + (t.low - t.stand) * part,
                _ => self.height[i],
            };
            let crouch = tracked.map_or(self.height[i], |t| t.low);
            let hull = crate::hull_rows::hull_against(feet, height, self.radius[i], crouch, me);
            let (pos, size) = (hull.position, hull.size);
            out.push(SlideBox {
                pos: V3::new(pos.x, pos.y, pos.z),
                size: V3::new(size.x, size.y, size.z),
            });
        }
    }
}
