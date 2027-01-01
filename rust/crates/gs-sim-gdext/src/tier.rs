//! `GSSimThinkTier`: gs-bot's think-rate tiers (`GSBotThinkTier`) for one tick, natively.
//! The script keeps the settings and hands them over with [`GSSimThinkTier::configure`].

use godot::prelude::*;
use gs_sim_bots::Vec3 as V3;
use gs_sim_bots::tier::{Tier, TierConfig};

pub(crate) fn v3(p: &Vector3) -> V3 {
    V3::new(p.x, p.y, p.z)
}

/// The tiers of one tick: people's eyes and looks, the pinned bots, and the counts.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimThinkTier {
    tier: Tier,
    eyes: Vec<V3>,
    looks: Vec<V3>,
    ids: Vec<i64>,
    at: Vec<V3>,
}

impl GSSimThinkTier {
    /// This tick's tier, for the bot table.
    pub(crate) fn tier_mut(&mut self) -> &mut gs_sim_bots::tier::Tier {
        &mut self.tier
    }
}

#[godot_api]
impl GSSimThinkTier {
    /// The settings, in this order: above, near_every, far_every, far_range, close_range, nearest,
    /// engaged_far_every, engaged_range, idle_view_every, load_scale, view_range, view_cos,
    /// body_near_every, body_far_every, body_above, max_period (0: unlimited). Missing values keep their defaults.
    /// Returns false, with an error logged and the old settings kept, for a setting it refuses.
    #[func]
    fn configure(&mut self, values: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimThinkTier.configure");
        let v = values.as_slice();
        let d = TierConfig::default();
        let f = |i: usize, def: f64| v.get(i).copied().unwrap_or(def);
        let n = |i: usize, def: i64| v.get(i).map_or(def, |x| *x as i64);
        let config = TierConfig {
            above: n(0, d.above),
            near_every: n(1, d.near_every),
            far_every: n(2, d.far_every),
            far_range: f(3, d.far_range),
            close_range: f(4, d.close_range),
            nearest: n(5, d.nearest),
            engaged_far_every: n(6, d.engaged_far_every),
            engaged_range: f(7, d.engaged_range),
            idle_view_every: n(8, d.idle_view_every),
            load_scale: f(9, d.load_scale),
            view_range: f(10, d.view_range),
            view_cos: f(11, d.view_cos),
            body_near_every: n(12, d.body_near_every),
            body_far_every: n(13, d.body_far_every),
            body_above: n(14, d.body_above),
            max_period: n(15, d.max_period),
        };
        if let Err(e) = config.validate() {
            godot_error!("GSSimThinkTier.configure: {e}");
            return false;
        }
        self.tier.config = config;
        true
    }

    /// The longest period the tier takes (0: unlimited); its presence tells a script this library honours `max_period`.
    #[func]
    fn max_period(&self) -> i64 {
        crate::calls::hit("GSSimThinkTier.max_period");
        self.tier.config.max_period
    }

    /// Starts a tick (the script's `begin`); returns the bots pinned.
    #[func]
    fn begin(
        &mut self,
        players: i64,
        eyes: PackedVector3Array,
        looks: PackedVector3Array,
        bot_ids: PackedInt32Array,
        bot_positions: PackedVector3Array,
    ) -> i64 {
        crate::calls::hit("GSSimThinkTier.begin");
        self.eyes.clear();
        self.eyes.extend(eyes.as_slice().iter().map(v3));
        self.looks.clear();
        self.looks.extend(looks.as_slice().iter().map(v3));
        self.ids.clear();
        self.ids
            .extend(bot_ids.as_slice().iter().map(|i| i64::from(*i)));
        self.at.clear();
        self.at.extend(bot_positions.as_slice().iter().map(v3));
        self.tier
            .begin(players, &self.eyes, &self.looks, &self.ids, &self.at);
        self.tier.pinned_len() as i64
    }

    /// Whether the last begin turned tiers on.
    #[func]
    fn is_on(&self) -> bool {
        crate::calls::hit("GSSimThinkTier.is_on");
        self.tier.is_on()
    }

    /// The script's `period`, counted.
    #[func]
    fn period(&mut self, id: i64, position: Vector3, engaged: bool, idle: bool) -> i64 {
        crate::calls::hit("GSSimThinkTier.period");
        self.tier.period(id, v3(&position), engaged, idle)
    }

    /// The script's `body_period`, counted above 1.
    #[func]
    fn body_period(&mut self, id: i64, position: Vector3, engaged: bool, idle: bool) -> i64 {
        crate::calls::hit("GSSimThinkTier.body_period");
        self.tier.body_period(id, v3(&position), engaged, idle)
    }

    /// One think's schedule: (ticks to the next beat, body period), from one classification.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn schedule(
        &mut self,
        id: i64,
        position: Vector3,
        engaged: bool,
        idle: bool,
        tick: i64,
        seed: i64,
        floor: i64,
        coastable: bool,
    ) -> Vector2i {
        crate::calls::hit("GSSimThinkTier.schedule");
        let s = self.tier.schedule(
            id,
            v3(&position),
            engaged,
            idle,
            tick,
            seed,
            floor,
            coastable,
        );
        Vector2i::new(s.every as i32, s.body as i32)
    }

    /// The counts since the last call, then zeroed: off, engaged, pinned, close, view, idle_view,
    /// engaged_far, near, far, then body near and far.
    #[func]
    fn take_counts(&mut self) -> PackedInt64Array {
        crate::calls::hit("GSSimThinkTier.take_counts");
        PackedInt64Array::from(&self.tier.take_counts()[..])
    }
}

pub(crate) fn begin_stock(
    tiers: &mut Gd<Object>,
    players: i64,
    eyes: PackedVector3Array,
    looks: PackedVector3Array,
    ids: PackedInt32Array,
    positions: PackedVector3Array,
) {
    use crate::stock::Stock;
    static HOOKS: Stock = Stock::new("gs_bot_think_tier.gd", &["applies", "_flush"]);
    let above = tiers.get("above").to::<i64>();
    let on = if HOOKS.own(tiers) & 1 != 0 {
        tiers.call("applies", vslice![players]).booleanize()
    } else {
        above >= 0
            && players > above
            && tiers
                .get("near_every")
                .to::<i64>()
                .max(tiers.get("far_every").to::<i64>())
                > 1
    };
    tiers.set("_on", &on.to_variant());
    tiers.set("_people", &(eyes.len() as i64).to_variant());
    let Ok(mut native) = tiers.get("_native").try_to::<Gd<GSSimThinkTier>>() else {
        return;
    };
    if HOOKS.own(tiers) & 2 != 0 {
        tiers.call("_flush", &[]);
    } else {
        let counts = native.bind_mut().take_counts();
        let mut table = tiers.get("counts").to::<VarDictionary>();
        let mut body = tiers.get("body_counts").to::<VarDictionary>();
        for (i, name) in [
            "off",
            "engaged",
            "pinned",
            "close",
            "view",
            "idle_view",
            "engaged_far",
            "near",
            "far",
            "near",
            "far",
        ]
        .iter()
        .enumerate()
        {
            let count = counts.as_slice()[i];
            if count == 0 {
                continue;
            }
            let rows = if i < 9 { &mut table } else { &mut body };
            let key = StringName::from(*name);
            let prior = rows.get(&key).map_or(0, |v| v.to::<i64>());
            rows.set(&key, prior + count);
        }
    }
    let period = tiers.get("max_period").to::<i64>();
    if period < 0 && !tiers.get("_warned").booleanize() {
        tiers.set("_warned", &true.to_variant());
        godot_error!("GSBotThinkTier.max_period {period} is negative (0 is unlimited)");
    }
    let mut cfg = PackedFloat64Array::new();
    for key in [
        "above",
        "near_every",
        "far_every",
        "far_range",
        "close_range",
        "nearest",
        "engaged_far_every",
        "engaged_range",
        "idle_view_every",
        "load_scale",
        "view_range",
        "_view_cos",
        "body_near_every",
        "body_far_every",
        "body_above",
    ] {
        cfg.push(crate::game_frame::num(tiers, key));
    }
    cfg.push(period.max(0) as f64);
    tiers.set("_config", &cfg.to_variant());
    let mut native = native.bind_mut();
    native.configure(cfg);
    let pinned = native.begin(players, eyes, looks, ids, positions);
    tiers.set("_native_pinned", &pinned.to_variant());
}
#[godot_api(secondary)]
impl GSSimThinkTier {
    #[func]
    fn begin_tier(
        mut tiers: Gd<Object>,
        players: i64,
        eyes: PackedVector3Array,
        looks: PackedVector3Array,
        ids: PackedInt32Array,
        positions: PackedVector3Array,
    ) {
        crate::calls::hit("GSSimThinkTier.begin_tier");
        begin_stock(&mut tiers, players, eyes, looks, ids, positions);
    }
}
