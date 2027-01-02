//! `GSSimRosterStep`: the start of everybody's movement tick, for the games whose rows need who moves and at what pace
//! (Prop Hunt's `PhRows`, Smash Copter's `ScRows`). One call a tick; the walk is gs-player-controller's roster rows.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node;
use godot::prelude::*;

use crate::names::{held, names, read};
use crate::stock::Stock;

type Obj = Gd<Object>;

names!(Keys {
    ads_move = "_ads_move",
    ads_move_scale,
    aim_scale,
    alive,
    before_tick,
    disguise,
    health,
    is_alive,
    is_disguised,
    last_view_back,
    last_view_q,
    last_view_span,
    last_view_tick,
    locked,
    pace_scale,
    prop_id,
    riding,
    sampler,
    refit,
    tick,
    views,
    on,
    scales,
    after_rows,
    watching,
    weapons,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const BEFORE: u32 = 1;
const PACE: u32 = 2;
const ALIVE: u32 = 4;
const DISGUISED: u32 = 8;
const REFIT: u32 = 16;
static PROPS: Stock = Stock::new(
    "ph_player.gd",
    &[
        "before_tick",
        "aim_scale",
        "is_alive",
        "is_disguised",
        "refit",
    ],
);
static CREW: Stock = Stock::new("sc_player.gd", &["before_tick", "pace_scale"]);

/// The rows' `After` value of a player whose hitboxes follow their move.
const AFTER_ALWAYS: u8 = 1;
/// The least of their speed an aimed gun leaves.
const SLOWEST: f64 = 0.05;
/// No view named: the hulls stand where they are.
const NO_VIEW: [i64; 4] = [-1, 0, 0, 0];

fn object(value: &Variant) -> Option<Obj> {
    value.try_to::<Obj>().ok().filter(Gd::is_instance_valid)
}

/// Whether the load gate lets this body run.
fn runs(player: &Obj) -> bool {
    player
        .clone()
        .try_cast::<Node>()
        .map_or(true, |node| !node.is_inside_tree() || node.can_process())
}

/// `before_tick`: asked in script where a person's keys are read or a class has its own.
fn goes(k: &Keys, player: &mut Obj, own: bool, delta: f64) -> Option<bool> {
    (own || held::<Object>(player, &k.sampler).is_some()).then(|| {
        player
            .call(&k.before_tick, &[delta.to_variant()])
            .booleanize()
    })
}

/// The share of its speed the gun it aims leaves a player.
fn pace(k: &Keys, player: &Obj) -> f64 {
    let rig = held::<Object>(player, &k.weapons).or_else(|| {
        let node = player.clone().try_cast::<Node>().ok()?;
        Some(node.get_node_or_null("Weapons")?.upcast())
    });
    let Some(mut rig) = rig else {
        return 1.0;
    };
    rig.get(&k.ads_move)
        .try_to_relaxed::<f64>()
        .ok()
        .or_else(|| rig.call(&k.ads_move_scale, &[]).try_to_relaxed().ok())
        .unwrap_or(1.0)
        .clamp(SLOWEST, 1.0)
}

pub(crate) fn crew_pace(player: &Obj) -> f64 {
    KEYS.with(|k| pace(k, player))
}

fn number(value: &Variant) -> f64 {
    value.try_to::<f64>().unwrap_or(1.0)
}

fn view_of(k: &Keys, behaviours: &AnyDictionary, id: &Variant) -> [i64; 4] {
    let peer = id.to_string();
    let peer = GString::from(peer.strip_prefix('u').unwrap_or(&peer)).to_int();
    let Some(from) = behaviours.get(&peer.to_variant()).and_then(|b| object(&b)) else {
        return NO_VIEW;
    };
    [
        &k.last_view_q,
        &k.last_view_tick,
        &k.last_view_back,
        &k.last_view_span,
    ]
    .map(|name| read(&from, name))
}

/// The gathered columns onto the roster rows, then their one walk; the rows due their after-move.
fn walk(rows: &mut Obj, gathered: &VarArray, tick: i64, delta: f64) -> PackedInt64Array {
    let due = KEYS.with(|k| {
        for (name, column) in [&k.on, &k.scales, &k.after_rows, &k.views]
            .into_iter()
            .zip(gathered.iter_shared())
        {
            rows.set(name, &column);
        }
        rows.call(&k.tick, &[tick.to_variant(), delta.to_variant()])
    });
    due.try_to().unwrap_or_default()
}

/// Whether a Prop Hunt body moves this tick, its keys read on the way.
fn prop_goes(k: &Keys, player: &mut Obj, own: bool, delta: f64) -> bool {
    #[cfg(all(feature = "seek", feature = "brain"))]
    if !own && PROPS.extends(player) {
        return crate::prophunt::world::player::before(player, delta);
    }
    goes(k, player, own, delta).unwrap_or_else(|| runs(player))
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRosterStep {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimRosterStep {
    /// Prop Hunt's whole movement tick: [`Self::props`], the walk of `rows` (gs-player-controller's roster rows), then
    /// `refit` on whoever's hitboxes follow their move.
    #[func]
    pub(crate) fn run_props(&self, mut rows: Gd<Object>, seated: AnyArray, tick: i64, delta: f64) {
        crate::calls::hit("GSSimRosterStep.run_props");
        let gathered = self.props(seated.clone(), delta);
        for row in walk(&mut rows, &gathered, tick, delta).as_slice() {
            let player = usize::try_from(*row).ok().and_then(|at| seated.get(at));
            if let Some(mut player) = player.and_then(|p| object(&p)) {
                #[cfg(all(feature = "seek", feature = "brain"))]
                if PROPS.extends(&player) && PROPS.own(&player) & REFIT == 0 {
                    crate::prophunt::world::requests::hitboxes(&mut player);
                    continue;
                }
                KEYS.with(|k| player.call(&k.refit, &[]));
            }
        }
    }

    /// Smash Copter's movement tick: [`Self::crew`], then the walk of `rows`. Answers the rows to carry.
    #[func]
    fn run_crew(
        &self,
        mut rows: Gd<Object>,
        seated: AnyArray,
        ids: AnyArray,
        tick: i64,
        delta: f64,
        behaviours: Variant,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRosterStep.run_crew");
        let mut gathered = self.crew(seated, ids, delta, behaviours.clone());
        if behaviours.is_nil() {
            gathered.resize(3, &Variant::nil());
        }
        walk(&mut rows, &gathered, tick, delta)
    }

    /// Prop Hunt, one row each of `seated`: `[on, scales, after]`. Who is up and in play and moves, at the aimed gun's pace;
    /// `after` asks for whoever wears a prop that turns with their view, whose hitboxes follow the move.
    #[func]
    fn props(&self, seated: AnyArray, delta: f64) -> VarArray {
        crate::calls::hit("GSSimRosterStep.props");
        KEYS.with(|k| {
            let mut on = PackedByteArray::new();
            let mut scales = PackedFloat64Array::new();
            let mut after = PackedByteArray::new();
            for player in seated.iter_shared() {
                let (mut moves, mut scale, mut follows) = (false, 1.0, 0);
                if let Some(mut player) = object(&player) {
                    let own = PROPS.own(&player);
                    let up = if own & ALIVE != 0 {
                        player.call(&k.is_alive, &[]).booleanize()
                    } else {
                        held::<Object>(&player, &k.health)
                            .is_none_or(|health| read(&health, &k.alive))
                    };
                    moves = up
                        && !read::<bool>(&player, &k.watching)
                        && prop_goes(k, &mut player, own & BEFORE != 0, delta);
                    if moves {
                        scale = if own & PACE != 0 {
                            number(&player.call(&k.aim_scale, &[]))
                        } else {
                            pace(k, &player)
                        };
                    }
                    if let Some(disguise) = held::<Object>(&player, &k.disguise) {
                        let worn = if own & DISGUISED != 0 {
                            player.call(&k.is_disguised, &[]).booleanize()
                        } else {
                            !read::<StringName>(&disguise, &k.prop_id).is_empty()
                        };
                        if worn && !read::<bool>(&disguise, &k.locked) {
                            follows = AFTER_ALWAYS;
                        }
                    }
                }
                on.push(u8::from(moves));
                scales.push(scale);
                after.push(follows);
            }
            varray![&on, &scales, &after]
        })
    }

    /// Smash Copter, one row each of `seated` (their `ids` in the same order): `[on, scales, after, views]`. Who moves
    /// themselves (nobody riding does), at the aimed gun's pace; everybody asks to be carried after. `views` is four
    /// numbers a row from `behaviours` (peer to player behaviour), empty when that is null.
    #[func]
    pub(crate) fn crew(
        &self,
        seated: AnyArray,
        ids: AnyArray,
        delta: f64,
        behaviours: Variant,
    ) -> VarArray {
        crate::calls::hit("GSSimRosterStep.crew");
        let behaviours = behaviours.try_to::<AnyDictionary>().ok();
        KEYS.with(|k| {
            let mut on = PackedByteArray::new();
            let mut scales = PackedFloat64Array::new();
            let mut after = PackedByteArray::new();
            let mut views = PackedInt64Array::new();
            for player in seated.iter_shared() {
                let (mut moves, mut scale) = (false, 1.0);
                if let Some(mut player) = object(&player) {
                    let own = CREW.own(&player);
                    #[cfg(all(
                        feature = "brain",
                        feature = "decks",
                        feature = "volumes",
                        feature = "motor",
                        feature = "players",
                        feature = "weapon",
                        feature = "killview",
                        feature = "events",
                        feature = "present",
                        feature = "hull_view",
                        feature = "rank",
                        feature = "doors",
                        feature = "crowd"
                    ))]
                    if own & BEFORE == 0
                        && CREW.extends(&player)
                        && held::<Object>(&player, &k.sampler).is_some()
                    {
                        moves = crate::smash::walk::before(&player, delta);
                    } else {
                        moves = goes(k, &mut player, own & BEFORE != 0, delta)
                            .unwrap_or_else(|| runs(&player) && !read::<bool>(&player, &k.riding));
                    }
                    #[cfg(not(all(
                        feature = "brain",
                        feature = "decks",
                        feature = "volumes",
                        feature = "motor",
                        feature = "players",
                        feature = "weapon",
                        feature = "killview",
                        feature = "events",
                        feature = "present",
                        feature = "hull_view",
                        feature = "rank",
                        feature = "doors",
                        feature = "crowd"
                    )))]
                    {
                        moves = goes(k, &mut player, own & BEFORE != 0, delta)
                            .unwrap_or_else(|| runs(&player) && !read::<bool>(&player, &k.riding));
                    }
                    scale = if own & PACE != 0 {
                        number(&player.call(&k.pace_scale, &[]))
                    } else {
                        pace(k, &player)
                    };
                }
                on.push(u8::from(moves));
                scales.push(scale);
                after.push(AFTER_ALWAYS);
            }
            if let Some(behaviours) = &behaviours {
                for id in ids.iter_shared() {
                    for n in view_of(k, behaviours, &id) {
                        views.push(n);
                    }
                }
            }
            varray![&on, &scales, &after, &views]
        })
    }
}
