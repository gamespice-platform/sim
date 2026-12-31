//! `GSSimFcServerModule`: the server module's tick (`game/fc_module_build.gd`): the timed server tick, the once-a-second
//! bot count and interest rings, the hitscan-rewind log, the map and vote clocks, the match clock's message and the NPC
//! level of detail.

use std::cell::{Cell, RefCell};

use godot::builtin::AnyDictionary;
use godot::classes::performance::Monitor;
use godot::classes::{Performance, Time};
use godot::prelude::*;

use crate::deadlines::GSSimDeadlines;
use crate::fc_tick::probe::Probe;
use crate::fc_tick::{float, global, int, object, path};
use crate::stock::Stock;

const CHECK_SEC: f64 = 1.0;

/// The rewind counts that mean a shot was not stood where its shooter drew the target.
const SHOT_FALLBACKS: [&str; 8] = [
    "ring",
    "held",
    "refused_span",
    "refused_view",
    "unrecorded",
    "target_held",
    "refused_ease",
    "late_dropped",
];

static ROSTER: Stock = Stock::new("gs_game_roster.gd", &["poll_loading", "_now"]);

/// `GSGameRoster.poll_loading`: the loading seats that are due by the roster's clock.
fn poll_loading(mut roster: Gd<Object>) {
    let due = roster.get("_due").try_to::<Gd<GSSimDeadlines>>();
    let loading = roster.get("_loading").try_to::<VarDictionary>();
    if ROSTER.own(&roster) != 0 || !ROSTER.extends(&roster) {
        roster.call("poll_loading", &[]);
        return;
    }
    let (Ok(due), Ok(loading)) = (due, loading) else {
        roster.call("poll_loading", &[]);
        return;
    };
    if loading.is_empty() {
        return;
    }
    let clock = roster.get("now_fn").try_to::<Callable>();
    let now = match clock {
        Ok(clock) if clock.is_valid() => int(&clock.call(&[])),
        _ => Time::singleton().get_ticks_msec() as i64,
    };
    GSSimDeadlines::poll(due, roster, loading, now);
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcServerModule {
    costs: RefCell<Vec<i32>>,
    check_sec: Cell<f64>,
    shot_sec: Cell<f64>,
    shots_told: Cell<[i64; 8]>,
}

fn objects_made() -> f64 {
    Performance::singleton().get_monitor(Monitor::OBJECT_COUNT)
}

/// The interest rings on or off for the current player count.
fn rings(module: &mut Gd<Object>) -> Option<()> {
    let mut aoi = object(module, "net_aoi")?;
    let interest = path(module, &["net", "interest"])?;
    let game = object(module, "game")?;
    let players = game.get("_players").call("size", &[]);
    if aoi
        .call("refresh", &[interest.to_variant(), players.clone()])
        .booleanize()
    {
        let mut told = VarDictionary::new();
        told.set("on", &aoi.get("active"));
        told.set("players", &players);
        module.call(
            "log_info",
            &["net relevance rings".to_variant(), told.to_variant()],
        );
    }
    Some(())
}

/// The horde's spawner drives the level of detail; a new spawner gets its own attachment.
fn follow_npcs(module: &mut Gd<Object>, delta: f64) -> Option<()> {
    let spawner = path(module, &["game", "horde", "spawner"])?;
    object(module, "console")?;
    let held = object(module, "_npc_lod").and_then(|lod| object(&lod, "spawner"));
    if held.as_ref() != Some(&spawner) {
        module.call("_attach_npc_lod", &[spawner.to_variant()]);
    }
    object(module, "_npc_lod")?.call("follow", &[delta.to_variant()]);
    Some(())
}

impl GSSimFcServerModule {
    fn once_a_second(&self, module: &mut Gd<Object>, probe: &mut Option<Probe>, delta: f64) {
        self.check_sec.set(self.check_sec.get() + delta);
        if self.check_sec.get() < CHECK_SEC {
            return;
        }
        self.check_sec.set(0.0);
        let since = Probe::now();
        module.call("_keep_bots", &[]);
        if let Some(probe) = probe {
            probe.add("srv_keep_bots", since);
        }
        let since = Probe::now();
        rings(module);
        if let Some(probe) = probe {
            probe.add("srv_aoi", since);
        }
    }

    /// Logs every hitscan rewind count once `sv_shot_rewind_log_sec` has passed and a fallback grew since the last line.
    fn log_rewinds(&self, module: &mut Gd<Object>, delta: f64) -> Option<()> {
        let game = object(module, "game")?;
        let every = float(&game.get("shot_rewind_log_sec"));
        if every <= 0.0 {
            return None;
        }
        self.shot_sec.set(self.shot_sec.get() + delta);
        if self.shot_sec.get() < every {
            return None;
        }
        self.shot_sec.set(0.0);
        let counts = game
            .get("shot_rewind_counts")
            .try_to::<AnyDictionary>()
            .ok()?;
        let now =
            SHOT_FALLBACKS.map(|key| int(&counts.get(StringName::from(key)).unwrap_or_default()));
        let told = self.shots_told.get();
        if now.iter().zip(told).any(|(now, told)| *now > told) {
            self.shots_told.set(now);
            let copy = counts.to_variant().call("duplicate", &[]);
            module.call(
                "log_warn",
                &["hitscan rewinds fell back".to_variant(), copy],
            );
        }
        Some(())
    }

    fn run(&self, module: &mut Gd<Object>, delta: f64) -> Option<()> {
        if let Some(loading) = object(module, "loading") {
            poll_loading(loading);
        }
        let mut bridge = object(module, "bridge")?;
        let tick = module.get("_tick");
        let since = Probe::now();
        crate::fc_tick::bridge::advance(bridge.clone(), int(&tick));
        if module.get("keep_tick_costs").booleanize() {
            let spent = (Probe::now() - since) as i32;
            self.costs.borrow_mut().push(spent);
        }
        let mut probe = global("FcFrameProbe").map(Probe::new);
        self.once_a_second(module, &mut probe, delta);
        self.log_rewinds(module, delta);
        // One clock, and it is the vote's when there is a vote: two would open a second ballot over a chosen winner.
        // Simulated time: a stalled server does not lose it off its map.
        if let Some(mut vote) = object(module, "vote") {
            super::vote::advance(&mut vote, delta);
        } else if let Some(session) = path(module, &["maps", "session"]) {
            crate::map_clock::advance(&session, delta);
        }
        // The vote may have ended the map and freed the game. The match clock goes out once a second: state changes
        // cover the transitions, not the time inside one.
        let game = object(module, "game")?;
        if int(&tick) % int(&game.get("tick_rate")).max(1) == 0 {
            crate::fc_tick::bridge::announce(&mut bridge);
        }
        follow_npcs(module, delta)
    }
}

#[godot_api]
impl GSSimFcServerModule {
    /// One authoritative tick of [param module]; nothing while it is unloaded or its game is gone.
    #[func]
    pub(super) fn tick(&self, mut module: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcServerModule.tick");
        if !module.get("loaded").booleanize()
            || object(&module, "bridge").is_none()
            || object(&module, "game").is_none()
        {
            return;
        }
        let tick = int(&module.get("_tick")) + 1;
        module.set("_tick", &tick.to_variant());
        let script = global("FcFrameProbe");
        let limit = script.as_ref().map_or(0, |s| int(&s.get("slow_tick_usec")));
        let Some(mut script) = script.filter(|_| limit > 0) else {
            self.run(&mut module, delta);
            return;
        };
        // The slow-tick dump (`--sim_slow_tick`): this whole call is one tick's record.
        script.call("tick_begin", &[]);
        let objects = objects_made();
        let since = Probe::now();
        self.run(&mut module, delta);
        let spent = Probe::now() - since;
        if spent < limit || !module.is_instance_valid() {
            return;
        }
        if let Ok(report) = module.get("slow_tick_report").try_to::<Callable>()
            && report.is_valid()
        {
            let made = (objects_made() - objects) as i64;
            report.call(&[tick.to_variant(), spent.to_variant(), made.to_variant()]);
        }
    }

    /// The interest rings now, without waiting for the second.
    #[func]
    fn refresh_rings(&self, mut module: Gd<Object>) {
        crate::calls::hit("GSSimFcServerModule.refresh_rings");
        rings(&mut module);
    }

    /// What each server tick took (usec) since the last clear, kept while the module's `keep_tick_costs` is on.
    #[func]
    fn costs(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimFcServerModule.costs");
        PackedInt32Array::from(self.costs.borrow().as_slice())
    }

    #[func]
    fn clear_costs(&self) {
        crate::calls::hit("GSSimFcServerModule.clear_costs");
        self.costs.borrow_mut().clear();
    }
}

impl GSSimFcServerModule {
    /// The costs from index `seen` on (all of them after a clear), and how many there are now.
    pub(super) fn fresh_costs(&self, seen: usize) -> (Vec<i32>, usize) {
        let costs = self.costs.borrow();
        let from = if seen > costs.len() { 0 } else { seen };
        (costs[from..].to_vec(), costs.len())
    }
}
