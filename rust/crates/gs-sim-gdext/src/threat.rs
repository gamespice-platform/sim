//! `GSSimBotThreat`: Zombie Zone's stand-in survivors' look at the crowd (`zz_bots.gd` `_threat` and
//! `_crowd_within`) off the crowd grid, with no script call per zombie. The horde registers each zombie's
//! height and kind once when it spawns ([method register]); [method rank] then answers which crowd indices
//! the bot would rather shoot, [method commons] how many commons stand within reach. [method pick] is the
//! whole look: the ranking, then the sight rays down it in order, in one call.
//!
//! Positions are the grid's (this tick's rebuild); the script read each zombie's live position.

use crate::crowd::GSSimCrowdGrid;
#[cfg(feature = "brain")]
use crate::sight::{GSSimSightRay, SightQuery};
use godot::prelude::*;
use gs_sim_bots::Vec3 as V3;
use gs_sim_bots::threat::{self, Cand, Table};

fn v3(p: Vector3) -> V3 {
    V3::new(p.x, p.y, p.z)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotThreat {
    table: Table,
    near: Vec<i32>,
    cands: Vec<Cand>,
    top: Vec<i32>,
    calm: bool,
    /// The ray query [method pick] reuses.
    #[cfg(feature = "brain")]
    query: SightQuery,
}

/// Where on a zombie `height` metres tall a look is tried: the chest, then the head.
#[cfg(feature = "brain")]
pub(crate) const LOOKS: [f64; 2] = [0.72, 0.9];

/// One smoke cloud: its centre and radius (`f64`, as script squares it).
#[cfg(feature = "brain")]
pub(crate) type Smoke = (Vector3, f64);

/// The blockers of a `GSNpcSenses` still live at its clock.
#[cfg(feature = "brain")]
pub(crate) fn smoke(senses: Option<Gd<Object>>) -> Vec<Smoke> {
    let Some(senses) = senses else {
        return Vec::new();
    };
    let now: f64 = senses.get("now").try_to_relaxed().unwrap_or(0.0);
    let blockers: VarArray = senses.get("_blockers").try_to().unwrap_or_default();
    blockers
        .iter_shared()
        .filter_map(|b| {
            let b: VarDictionary = b.try_to().ok()?;
            let until: f64 = b.get("until")?.try_to_relaxed().ok()?;
            let centre: Vector3 = b.get("center")?.try_to().ok()?;
            let radius: f64 = b.get("radius")?.try_to_relaxed().ok()?;
            (now < until).then_some((centre, radius))
        })
        .collect()
}

/// `GSNpcSenses.sight_blocked` for one cloud, to the bit: `f32` vectors, `f64` scalars.
#[cfg(feature = "brain")]
pub(crate) fn smoked((centre, radius): Smoke, from: Vector3, to: Vector3) -> bool {
    let d = to - from;
    let len2 = f64::from(d.length_squared());
    let t = if len2 < 0.000001 {
        0.0
    } else {
        (f64::from((centre - from).dot(d)) / len2).clamp(0.0, 1.0)
    };
    f64::from((from + d * t as f32).distance_squared_to(centre)) <= radius * radius
}

#[godot_api]
impl GSSimBotThreat {
    /// Flag bit: a plain common.
    #[constant]
    pub(crate) const COMMON: i64 = threat::COMMON as i64;
    /// Flag bit: any kind but the common.
    #[constant]
    pub(crate) const SPECIAL: i64 = threat::SPECIAL as i64;
    /// Flag bit: a sleeper still sitting.
    #[constant]
    const SITTING: i64 = threat::SITTING as i64;

    /// Notes zombie [param id]: its body [param height] in metres and its [param flags].
    #[func]
    pub(crate) fn register(&mut self, id: i64, height: f64, flags: i64) {
        crate::calls::hit("GSSimBotThreat.register");
        self.table.set(id, height, flags as u8);
    }

    #[func]
    pub(crate) fn forget(&mut self, id: i64) {
        crate::calls::hit("GSSimBotThreat.forget");
        self.table.remove(id);
    }

    /// Sets or clears the sitting flag of [param id] (a sleeper); false when it is not registered.
    #[func]
    fn set_sitting(&mut self, id: i64, on: bool) -> bool {
        crate::calls::hit("GSSimBotThreat.set_sitting");
        self.table.set_sitting(id, on)
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimBotThreat.clear");
        self.table.clear();
    }

    #[func]
    fn registered(&self) -> i32 {
        crate::calls::hit("GSSimBotThreat.registered");
        self.table.len() as i32
    }

    /// The crowd indices of the (at most ten) zombies a bot at [param feet], eyes at [param eye], would
    /// rather shoot among those within [param radius] of its feet, best first. A special counts twelve
    /// metres closer, a sitting sleeper never. [method calm] then says whether nobody is within
    /// [param calm_radius].
    #[func]
    fn rank(
        &mut self,
        grid: Gd<GSSimCrowdGrid>,
        feet: Vector3,
        eye: Vector3,
        radius: f64,
        calm_radius: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimBotThreat.rank");
        self.order(&grid, feet, eye, radius, calm_radius);
        PackedInt32Array::from(self.top.as_slice())
    }

    /// [method rank], then the first of the ranked that [param ray] (bound to the world's walls) has a clear
    /// line to from [param eye], chest then head, past no live smoke of [param senses] (a `GSNpcSenses`, or
    /// null): its crowd index, -1 when none is in sight. [method calm] answers as after [method rank].
    #[cfg(feature = "brain")]
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn pick(
        &mut self,
        grid: Gd<GSSimCrowdGrid>,
        feet: Vector3,
        eye: Vector3,
        radius: f64,
        calm_radius: f64,
        ray: Gd<GSSimSightRay>,
        senses: Option<Gd<Object>>,
    ) -> i64 {
        crate::calls::hit("GSSimBotThreat.pick");
        let (ranked, _) = self.ranked(&grid, feet, eye, radius, calm_radius);
        if ranked.is_empty() {
            return -1;
        }
        let clouds = smoke(senses);
        let conf = ray.bind().conf();
        for (row, at, height) in ranked {
            for share in LOOKS {
                let to = at + Vector3::new(0.0, (height * share) as f32, 0.0);
                if !clouds.iter().any(|&c| smoked(c, eye, to))
                    && conf.clear_to(&mut self.query, eye, to)
                {
                    return i64::from(row);
                }
            }
        }
        -1
    }

    /// Whether the last [method rank] found no zombie within its calm radius.
    #[func]
    fn calm(&self) -> bool {
        crate::calls::hit("GSSimBotThreat.calm");
        self.calm
    }

    /// How many commons stand within [param reach] of [param point].
    #[func]
    pub(crate) fn commons(&mut self, grid: Gd<GSSimCrowdGrid>, point: Vector3, reach: f64) -> i32 {
        crate::calls::hit("GSSimBotThreat.commons");
        let g = &grid.bind().grid;
        g.near(v3(point), reach, &mut self.near);
        threat::commons(self.near.iter().filter_map(|&i| self.table.get(g.id_of(i))))
    }
}

impl GSSimBotThreat {
    /// [method rank] as (crowd index, feet, height), and whether nobody is within `calm_radius`.
    #[cfg(feature = "brain")]
    pub(crate) fn ranked(
        &mut self,
        grid: &Gd<GSSimCrowdGrid>,
        feet: Vector3,
        eye: Vector3,
        radius: f64,
        calm_radius: f64,
    ) -> (Vec<(i32, Vector3, f64)>, bool) {
        self.order(grid, feet, eye, radius, calm_radius);
        let g = &grid.bind().grid;
        let ranked = self
            .top
            .iter()
            .filter_map(|&i| {
                let info = self.table.get(g.id_of(i))?;
                let p = g.position_of(i);
                Some((i, Vector3::new(p.x, p.y, p.z), info.height))
            })
            .collect();
        (ranked, self.calm)
    }

    /// The ranking behind [method rank] and [method pick], into `top` and `calm`.
    fn order(
        &mut self,
        grid: &Gd<GSSimCrowdGrid>,
        feet: Vector3,
        eye: Vector3,
        radius: f64,
        calm_radius: f64,
    ) {
        let g = &grid.bind().grid;
        g.near(v3(feet), radius, &mut self.near);
        self.cands.clear();
        for &i in &self.near {
            // A zombie nobody registered is no threat the script could rank.
            if let Some(info) = self.table.get(g.id_of(i)) {
                self.cands.push(Cand {
                    index: i,
                    at: g.position_of(i),
                    info,
                });
            }
        }
        self.calm = threat::rank(&self.cands, v3(feet), v3(eye), calm_radius, &mut self.top);
    }
}

impl GSSimBotThreat {
    /// Sets or clears the sitting flag of `id`; one not registered is left.
    pub(crate) fn seat(&mut self, id: i64, on: bool) {
        self.table.set_sitting(id, on);
    }
}
