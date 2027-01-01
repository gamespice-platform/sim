//! Everybody's walk in one call: who moves, the roster rows' walk of them, and what the course does to them after.

use super::*;
use crate::names::read_dict;

names!(RowKeys {
    config,
    native_walk,
    body_rules,
    solid,
    unlag,
    hull_view,
    view,
    is_server,
    _behaviours,
    players,
    stage,
    asks_moves,
    pose_at,
    after_players,
    ready,
    rules,
    bodies,
    on,
    scales,
    views,
    tick,
});

/// What a course may do itself. The table declares neither.
static STAGE: Stock = Stock::new("dr_course_table.gd", &["asks_moves", "after_players"]);

thread_local! {
    static KEYS: RowKeys = RowKeys::default();
}

/// `game`'s course, while there is one.
fn course_of(game: &Obj, k: &RowKeys) -> Option<Obj> {
    held::<Object>(game, &k.stage).filter(|stage| stage.is_instance_valid())
}

#[godot_api(secondary)]
impl GSSimDeathrunTick {
    /// Whether `rows` (gs-player-controller's roster rows) can walk everybody of `game` (a `DrGame`) this tick; they are
    /// told its body rules, hull view and players. Not with the native walk switched off, on a client that bumps
    /// others in their own view, or on a course whose script moves players itself.
    #[func]
    pub(crate) fn can_step(&self, game: Gd<Object>, rows: Gd<Object>) -> bool {
        crate::calls::hit("GSSimDeathrunTick.can_step");
        let mut rows = rows;
        KEYS.with(|k| {
            let on = held::<Object>(&game, &k.config).is_some_and(|c| read(&c, &k.native_walk));
            let Some(rules) = held::<Object>(&game, &k.body_rules).filter(|_| on) else {
                return false;
            };
            let view = held::<Object>(&game, &k.hull_view)
                .and_then(|hulls| held::<Object>(&hulls, &k.view));
            let unlagged = read::<bool>(&rules, &k.solid) && read::<bool>(&rules, &k.unlag);
            if unlagged
                && view
                    .as_ref()
                    .is_some_and(|view| !read::<bool>(view, &k.is_server))
            {
                return false;
            }
            rows.set(&k.rules, &rules.to_variant());
            rows.set(&k.view, &view.to_variant());
            rows.set(&k.bodies, &game.get(&k.players));
            rows.call(&k.ready, &[]).booleanize()
                && !course_of(&game, k).is_some_and(|mut stage| {
                    let own = STAGE.own(&stage);
                    let table = STAGE.extends(&stage);
                    let asks = if own & 1 != 0 {
                        stage.call(&k.asks_moves, &[]).booleanize()
                    } else {
                        table
                            && (stage.get("_own_moves").booleanize()
                                || stage.get("_own_pads").booleanize())
                    };
                    // A course of another kind that takes no batch has its players one by one.
                    asks || (!table && own & 2 == 0)
                })
        })
    }

    /// One tick for everybody of `game`, after [`Self::can_step`] said yes: the course is posed, [`Self::gather`] says who
    /// of `ids` (the rows' order) moves, `rows` walks them, and the course answers for where they came to rest.
    #[func(gd_self)]
    pub(crate) fn step_rows(
        this: Gd<Self>,
        game: Gd<Object>,
        rows: Gd<Object>,
        ids: AnyArray,
        tick: i64,
        delta: f64,
    ) {
        crate::calls::hit("GSSimDeathrunTick.step_rows");
        let mut rows = rows;
        KEYS.with(|k| {
            let stage = course_of(&game, k);
            if let Some(mut stage) = stage.clone() {
                #[cfg(all(
                    feature = "motor",
                    feature = "rank",
                    feature = "present",
                    feature = "players",
                    feature = "survivors"
                ))]
                super::super::world::pose(&mut stage, tick);
                #[cfg(not(all(
                    feature = "motor",
                    feature = "rank",
                    feature = "present",
                    feature = "players",
                    feature = "survivors"
                )))]
                stage.call(&k.pose_at, &[tick.to_variant()]);
            }
            let unlagged = held::<Object>(&game, &k.body_rules)
                .is_some_and(|rules| read(&rules, &k.solid) && read(&rules, &k.unlag));
            let behaviours = held::<Object>(&game, &k.hull_view)
                .filter(|_| unlagged)
                .map_or_else(Variant::nil, |hulls| hulls.get(&k._behaviours));
            let seen = !behaviours.is_nil();
            let players = read_dict(&game, &k.players);
            let gathered = this.bind().gather(players, ids.clone(), behaviours, delta);
            let on = gathered.at(0);
            rows.set(&k.on, &on);
            rows.set(&k.scales, &gathered.at(1));
            if seen {
                rows.set(&k.views, &gathered.at(2));
            }
            rows.call(&k.tick, &[tick.to_variant(), delta.to_variant()]);
            if let Some(mut stage) = stage {
                if STAGE.own(&stage) & 2 == 0 {
                    if !STAGE.extends(&stage) {
                        return;
                    }
                    this.bind().after_all(
                        read_dict(&game, &k.players),
                        ids,
                        on.to(),
                        stage.get("_pose_table").try_to().ok(),
                        stage.get("_zone_table").try_to().ok(),
                        stage.get("_sent").to(),
                        stage.get("fired").to(),
                        Vector2i::new(tick as i32, stage.get("tick_rate").to::<i32>().max(1)),
                    );
                    return;
                }
                stage.call(
                    &k.after_players,
                    &[
                        this.to_variant(),
                        game.get(&k.players),
                        ids.to_variant(),
                        on,
                        tick.to_variant(),
                    ],
                );
            }
        });
    }
}
