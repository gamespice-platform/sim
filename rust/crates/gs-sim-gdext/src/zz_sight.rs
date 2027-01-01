//! `GSSimZzSight`: every Zombie Zone stand-in's look at the crowd in one call a tick: who keeps the threat it has, the
//! ranking of the rest, the sight rays down it, and the answer written into the bots' memory.

use crate::crowd::GSSimCrowdGrid;
use crate::sight::{GSSimSightRay, SightQuery};
use crate::threat::{GSSimBotThreat, LOOKS, smoke, smoked};
use crate::zz_survivor::{memory, object, read, stand};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_seek::godot_string_hash;

/// The parts of the horde and the game's settings a look asks for.
struct Scene {
    threat: Gd<GSSimBotThreat>,
    grid: Gd<GSSimCrowdGrid>,
    /// The spawner's `_npcs`: instance id to zombie.
    zombies: VarDictionary,
    senses: Option<Gd<Object>>,
    sight: f64,
    calm_radius: f64,
}

/// `GSNpcInstance.is_alive`.
fn lives(npc: &Gd<Object>) -> bool {
    read::<bool>(npc, "alive")
        && object(npc.get("node")).is_some_and(|node| node.is_instance_valid())
}

/// Whether the answer a memory holds still stands. Nobody in sight is an answer too, kept as long as a sighting is.
fn keeps(memory: &VarDictionary, tick: i64) -> bool {
    let until = memory
        .get("threat_until")
        .and_then(|until| until.try_to_relaxed::<i64>().ok())
        .unwrap_or(0);
    if tick >= until {
        return false;
    }
    match memory.get("threat") {
        None => true,
        Some(held) if held.is_nil() => true,
        Some(held) => object(held).is_some_and(|npc| lives(&npc)),
    }
}

impl Scene {
    fn of(horde: &Gd<Object>, sight: f64, calm_radius: f64) -> Option<Self> {
        Some(Self {
            threat: horde.get("threat_native").try_to().ok()?,
            grid: horde.get("crowd").try_to().ok()?,
            zombies: object(horde.get("spawner"))?
                .get("_npcs")
                .try_to()
                .ok()?,
            senses: object(horde.get("senses")),
            sight,
            calm_radius,
        })
    }

    /// The first zombie `player` sees, best first, and whether none was close.
    fn first(
        &mut self,
        player: &Gd<Object>,
        mut sees: impl FnMut(&Gd<Object>, Vector3, Vector3, f64) -> bool,
    ) -> Option<(Option<Gd<Object>>, bool)> {
        let (feet, eye) = stand(player)?;
        // The borrow ends here: a hook may ask the same tables.
        let (ranked, calm) = {
            let mut threat = self.threat.bind_mut();
            threat.ranked(&self.grid, feet, eye, self.sight, self.calm_radius)
        };
        let seen = ranked.into_iter().find_map(|(row, at, height)| {
            // One gone since the grid was built is passed over.
            let id = self.grid.bind().grid.id_of(row);
            let npc = object(self.zombies.get(id)?).filter(lives)?;
            sees(&npc, eye, at, height).then_some(npc)
        });
        Some((seen, calm))
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzSight {
    query: SightQuery,
}

#[godot_api]
impl GSSimZzSight {
    /// The look of each of `team` at `tick`, into its entry of `memories` (`player_id -> memory`; one without an entry is
    /// skipped): `threat` (the zombie it would rather shoot among those it sees, or null), `threat_until` (the tick it
    /// looks again) and `calm_until` (nothing in sight and nobody within `calm_radius` until then). An answer is kept
    /// for three ticks or four while its zombie lives; a flashed survivor sees nothing.
    /// `ray` is bound to the world's walls. A valid `hook` (`func(player, npc) -> bool`) answers each sight line
    /// instead of the rays and the smoke, for a game that changed them.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn look(
        mut this: Gd<Self>,
        horde: Gd<Object>,
        team: AnyArray,
        memories: AnyDictionary,
        tick: i64,
        sight: f64,
        calm_radius: f64,
        ray: Option<Gd<GSSimSightRay>>,
        hook: Callable,
    ) {
        crate::calls::hit("GSSimZzSight.look");
        let Some(mut scene) = Scene::of(&horde, sight, calm_radius) else {
            return;
        };
        let clouds = smoke(scene.senses.clone());
        let conf = ray.map(|ray| ray.bind().conf());
        // Taken out, so that a hook may look too.
        let mut query = std::mem::take(&mut this.bind_mut().query);
        for player in team.iter_shared().filter_map(object) {
            let Some(mut memory) = memory(&player, &memories) else {
                continue;
            };
            if read::<bool>(&player, "flashed") {
                memory.set("threat", &Variant::nil());
                continue;
            }
            if keeps(&memory, tick) {
                continue;
            }
            let looked = scene.first(&player, |npc, eye, at, height| {
                if hook.is_valid() {
                    return hook
                        .call(&[player.to_variant(), npc.to_variant()])
                        .try_to_relaxed()
                        .unwrap_or(false);
                }
                let Some(conf) = &conf else { return false };
                LOOKS.iter().any(|share| {
                    let to = at + Vector3::new(0.0, (height * share) as f32, 0.0);
                    !clouds.iter().any(|&cloud| smoked(cloud, eye, to))
                        && conf.clear_to(&mut query, eye, to)
                })
            });
            let Some((seen, calm)) = looked else { continue };
            // Staggered by the stand-in's own seat, so a dozen do not all look on the same tick.
            let seat = godot_string_hash(&player.get("player_id").to_string());
            let until = tick + 3 + i64::from(seat & 1);
            memory.set("calm_until", if calm && seen.is_none() { until } else { 0 });
            memory.set("threat_until", until);
            memory.set("threat", &seen.to_variant());
        }
        this.bind_mut().query = query;
    }
}
