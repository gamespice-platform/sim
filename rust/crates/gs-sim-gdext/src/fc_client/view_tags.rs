//! What the client's view tells others each frame: who is looking, for the name tags, and which sky walls a drawn shot
//! passes while an aircraft is out of the box; and whether the view is another player's.

use crate::fc_tick::who;
use crate::names::{alive, names, read, read_dict, write};
use crate::tag_declutter::GSSimTagDeclutter;
use godot::classes::{CollisionObject3D, Engine, Node, Time};
use godot::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

names!(Names {
    // The client.
    player, tag_rules = "TagRules",
    // The game, its mode and its spectators.
    _players, vehicles, displayed_mode, team_count, spectate, manager, _views, mode,
    // The players and the tags' rules.
    player_id, health, alive, viewer_id, viewer_team, occluder_mask,
    // The sky, and the effects of a gun.
    sky_open, _air, _copy, _world, exclude, collision_mask,
});

type Script = Gd<Object>;

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::default());
}

/// Frames between two reads of the tags' settings, which change seldom.
const SYNC_FRAMES: u64 = 15;

/// Milliseconds between two sweeps that keep a crowd's tags off each other; the tags fade between them.
const SWEEP_MSEC: u64 = 100;

/// Calls between two looks at the other bodies' guns while the sky is open: one may have been armed since.
const SKY_WAIT: i64 = 30;

/// The physics layer of the world copy that has no sky walls, `LAYER` of `fc_air_space.gd`.
const SKYLESS: i64 = 1 << 22;

/// Whether `player` looks through somebody else's eyes: dead, or a spectator.
pub(super) fn watching_other(game: &Script, player: &Script) -> bool {
    let k = NAMES.with(Rc::clone);
    if !alive::<Object>(player, &k.health).is_some_and(|h| read(&h, &k.alive)) {
        return true;
    }
    let Some(spectate) = alive::<Object>(game, &k.spectate) else {
        return false;
    };
    let id = GString::from(&read::<i64>(player, &k.player_id).to_string());
    crate::spectate_camera::host::watching(&spectate, &id).0 != 0
}

/// The aircraft map's stand-in for the world, once it has its copy without sky walls.
fn skyless(vehicles: &Script, k: &Names) -> Option<Script> {
    let air = alive::<Object>(vehicles, &k._air)?;
    alive::<Object>(&air, &k._copy).map(|_| air)
}

/// Lets `shot_fx`'s drawn shots meet the copy without sky walls, or the world again.
fn pass_sky(air: &Script, shot_fx: &mut Script, open: bool, k: &Names) {
    let Some(world) = alive::<CollisionObject3D>(air, &k._world) else {
        return;
    };
    // Older effects have no list of bodies to leave out.
    let Ok(mut without) = shot_fx.get(&k.exclude).try_to::<Array<Rid>>() else {
        return;
    };
    let world = world.get_rid();
    if open {
        if !without.contains(world) {
            without.push(world);
        }
        let mask = read::<i64>(shot_fx, &k.collision_mask) | SKYLESS;
        write(shot_fx, &k.collision_mask, mask);
    } else if without.contains(world) {
        without.erase(world);
    }
}

/// What the last frames told the tags and the guns.
#[derive(Default)]
pub(super) struct Told {
    synced: Cell<Option<u64>>,
    swept_msec: Cell<u64>,
    declutter: RefCell<Option<Gd<GSSimTagDeclutter>>>,
    sky_drawn: Cell<bool>,
    sky_wait: Cell<i64>,
}

impl Told {
    /// Tells the name tags who is looking, copies the settings and the server's rules now and then, and keeps the tags off each
    /// other.
    pub(super) fn tags(&self, client: &Script, game: &Script, world_mask: i64) {
        let k = NAMES.with(Rc::clone);
        let frame = Engine::singleton().get_process_frames();
        let due = match self.synced.get() {
            Some(was) => frame < was || frame - was >= SYNC_FRAMES,
            None => true,
        };
        if due {
            self.synced.set(Some(frame));
            super::tag_rules::sync(client);
        }
        self.sweep(client);
        let Ok(mut rules) = client.get(&k.tag_rules).try_to::<Script>() else {
            return;
        };
        let mut game = game.clone();
        let viewer = alive::<Object>(client, &k.player).map(|p| read::<i64>(&p, &k.player_id));
        let sided = viewer.is_some()
            && game
                .call(&k.displayed_mode, &[])
                .try_to::<Script>()
                .is_ok_and(|mode| read::<i64>(&mode, &k.team_count) >= 2)
            && who::has_sides(&mut game);
        let team = match viewer {
            Some(id) if sided => who::side(&mut game, id),
            _ => -1,
        };
        write(&mut rules, &k.viewer_id, viewer.unwrap_or(-1));
        write(&mut rules, &k.viewer_team, team);
        write(&mut rules, &k.occluder_mask, world_mask);
    }

    fn sweep(&self, client: &Script) {
        let now = Time::singleton().get_ticks_msec();
        if now < self.swept_msec.get() + SWEEP_MSEC {
            return;
        }
        self.swept_msec.set(now);
        let camera = client
            .clone()
            .try_cast::<Node>()
            .ok()
            .and_then(|c| c.get_viewport())
            .and_then(|v| v.get_camera_3d());
        let mut by = self
            .declutter
            .borrow_mut()
            .get_or_insert_with(GSSimTagDeclutter::new_gd)
            .clone();
        super::tag_rules::sweep(client, camera, &mut by);
    }

    /// Tracers and sparks pass the sky walls while an aircraft is out of the box: the player's own every call, the
    /// other bodies' when that changes and now and then after.
    pub(super) fn sky(&self, client: &Script, game: &Script, own: &mut Script) {
        let k = NAMES.with(Rc::clone);
        let Some(vehicles) = alive::<Object>(game, &k.vehicles) else {
            return;
        };
        let open: bool = read(&vehicles, &k.sky_open);
        let air = skyless(&vehicles, &k);
        if let Some(air) = &air {
            pass_sky(air, own, open, &k);
        }
        self.sky_wait.set(self.sky_wait.get() - 1);
        if open == self.sky_drawn.get() && (!open || self.sky_wait.get() > 0) {
            return;
        }
        self.sky_drawn.set(open);
        self.sky_wait.set(SKY_WAIT);
        let Some(air) = air else {
            return;
        };
        let me = client.get(&k.player);
        let players = read_dict(game, &k._players);
        for other in players.values_array().iter_shared() {
            if other == me {
                continue;
            }
            let Ok(body) = other.try_to::<Gd<Node>>() else {
                continue;
            };
            // A remote gun's effects are its world model's, a node of its own under the body.
            if let Some(fx) = body.find_child_ex("ShotFx").owned(false).done() {
                pass_sky(&air, &mut fx.upcast::<Object>(), open, &k);
            }
        }
    }
}
