//! gs-audio's whole ticks: `GSSimAudioSteps.slide_pass` is `GSAudioSlide`'s (and `GSAudioSurf`'s) physics tick and
//! `steps_pass` `GSAudioFootsteps`'. Each reads its settings from the node by name and calls the script only for what
//! happened: a loop to start, move to another surface or stop, a dropped body, a step an override plays.

use crate::audio::{GSSimAudioSteps, SLIDE_ROW};
use crate::audio_desk::GSSimAudioDesk;
use crate::audio_steps_play::{LANDING, StepPlay, float};
use godot::builtin::AnyArray;
use godot::obj::InstanceId;
use godot::prelude::*;

/// The surf rules a pass asks: the script's object, and its probe (a `GSSimSurfProbe`) or a `Callable(body) -> bool`.
#[derive(Default)]
struct Surf {
    rules: Option<Gd<Object>>,
    ask: Variant,
}

/// `GSAudioSlide.reach_squared()` as last asked, and what it was asked for.
#[derive(Default, PartialEq, Clone, Copy)]
struct ReachFor {
    reach: f64,
    margin: f64,
    catalogue: Option<InstanceId>,
    defs: usize,
}

/// What the whole ticks keep between two.
#[derive(Default)]
pub(crate) struct Passes {
    slide_surf: Surf,
    /// Whose curve shapes the loops: 0 the script's `_shape`, 1 the slide's own numbers, 2 the surf rules'.
    curve: i64,
    step_surf: Surf,
    reach_for: ReachFor,
    reach_left: i64,
    reach_sq: f64,
}

fn num(of: &Gd<impl Inherits<Object>>, key: &str) -> f64 {
    float(Some(of.upcast_ref::<Object>().get(key)), 0.0)
}

fn flag(of: &Gd<impl Inherits<Object>>, key: &str) -> bool {
    of.upcast_ref::<Object>().get(key).booleanize()
}

fn object(of: &Gd<impl Inherits<Object>>, key: &str) -> Option<Gd<Object>> {
    let o = of.upcast_ref::<Object>().get(key).try_to::<Gd<Object>>();
    o.ok().filter(Gd::is_instance_valid)
}

/// `GSSimSurfProbe`'s arguments, from a `GSAudioSurfRules`.
fn probe_args(rules: &Gd<Object>) -> PackedFloat64Array {
    PackedFloat64Array::from([
        num(rules, "probe"),
        num(rules, "mask"),
        num(rules, "min_normal_y"),
        num(rules, "max_normal_y"),
    ])
}

#[godot_api(secondary)]
impl GSSimAudioSteps {
    /// What the slide loops are asked with: the surf `rules` (null for a scrape) and their probe (null: each body's
    /// callable is asked), and whose curve shapes them (0 the script's `_shape`, 1 the slide's numbers, 2 the rules').
    #[func]
    fn slide_setup(&mut self, rules: Option<Gd<Object>>, probe: Variant, curve: i64) {
        crate::calls::hit("GSSimAudioSteps.slide_setup");
        self.passes.slide_surf = Surf { rules, ask: probe };
        self.passes.curve = curve;
    }

    /// The surf rules that silence steps (null: none), and their probe or a `Callable(body) -> bool`.
    #[func]
    fn steps_setup(&mut self, rules: Option<Gd<Object>>, ask: Variant) {
        crate::calls::hit("GSSimAudioSteps.steps_setup");
        self.passes.step_surf = Surf { rules, ask };
    }

    /// One physics tick of `owner` (a `GSAudioSlide`) over the loaded bodies. `_on_slide(body, code, pos, speed, curved,
    /// level, pitch) -> bool` is called for each body the script must handle (the codes of `slide_step`, `curved` when
    /// level and pitch are given) and answers whether it is still on.
    #[func(gd_self)]
    pub(crate) fn slide_pass(mut this: Gd<Self>, mut owner: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimAudioSteps.slide_pass");
        let manager = object(&owner, "manager");
        let reach_sq = Self::reach_kept(&mut this, &mut owner, manager.as_ref());
        let ear = manager.map_or(Vector3::ZERO, |m| {
            m.get("listener_position").try_to().unwrap_or_default()
        });
        let enabled = flag(&owner, "enabled");
        let volume = num(&owner, "volume");
        let (rules, probe, curve) = {
            let me = this.bind();
            let surf = &me.passes.slide_surf;
            (surf.rules.clone(), surf.ask.clone(), me.passes.curve)
        };
        let shape = match (curve, &rules) {
            (1, _) => PackedFloat64Array::from([
                num(&owner, "quiet_speed"),
                num(&owner, "full_speed"),
                num(&owner, "min_pitch_drop"),
                volume,
            ]),
            (2, Some(r)) => PackedFloat64Array::from([
                num(r, "quiet_speed"),
                num(r, "full_speed"),
                num(r, "pitch_low"),
                num(r, "pitch_high"),
                num(r, "volume"),
                volume,
            ]),
            _ => PackedFloat64Array::new(),
        };
        let curved = !shape.is_empty();
        let quiet = rules.as_ref().map_or(-1.0, |r| num(r, "quiet_speed"));
        let surf_on = rules.as_ref().is_none_or(|r| flag(r, "enabled"));
        let args = rules.as_ref().map(probe_args).unwrap_or_default();
        let rows = this.bind_mut().slide_step(
            delta, reach_sq, ear, enabled, quiet, probe, args, surf_on, shape,
        );
        if rows.is_empty() {
            return;
        }
        // The script's own array: it starts a new one when its bodies change, so these indexes stay good.
        let keys: VarArray = owner.get("_native_keys").try_to().unwrap_or_default();
        for row in rows.as_slice().as_chunks::<SLIDE_ROW>().0 {
            let i = row[0] as usize;
            let Some(body) = keys.get(i) else {
                continue;
            };
            let pos = Vector3::new(row[5] as f32, row[6] as f32, row[7] as f32);
            let on = owner.call(
                "_on_slide",
                &[
                    body,
                    (row[1] as i64).to_variant(),
                    pos.to_variant(),
                    row[2].to_variant(),
                    curved.to_variant(),
                    row[3].to_variant(),
                    row[4].to_variant(),
                ],
            );
            if let Some(b) = this.bind_mut().slides.get_mut(i) {
                b.on = on.booleanize();
            }
        }
    }

    /// One physics tick of `owner` (a `GSAudioFootsteps`) over the loaded bodies. With `plays` every due sound is started
    /// here; else the script's hooks play them: `_on_splash(body, pos)` and `_on_step(body, loudness, ground, landed)`,
    /// `ground` null when the script names it.
    #[func(gd_self)]
    pub(crate) fn steps_pass(mut this: Gd<Self>, mut owner: Gd<Node>, delta: f64, plays: bool) {
        crate::calls::hit("GSSimAudioSteps.steps_pass");
        let tun = PackedFloat64Array::from([
            num(&owner, "quiet_speed"),
            num(&owner, "run_speed"),
            num(&owner, "stride_walk"),
            num(&owner, "stride_run"),
            num(&owner, "walk_loudness"),
            num(&owner, "landing_air_time"),
            1.0,
        ]);
        let (rules, mut surf) = {
            let me = this.bind();
            let surf = &me.passes.step_surf;
            (surf.rules.clone(), surf.ask.clone())
        };
        let muting = rules.filter(|r| flag(r, "mute_steps"));
        let args = muting.as_ref().map(probe_args).unwrap_or_default();
        if muting.is_none() {
            surf = Variant::nil();
        }
        let manager = object(&owner, "manager");
        let hear = manager
            .as_ref()
            .map_or(0.0, |_| num(&owner, "hear_distance"));
        if plays {
            let desk =
                manager.and_then(|m| m.get("play_at_desk").try_to::<Gd<GSSimAudioDesk>>().ok());
            Self::steps_run(this, owner, desk, delta, tun, hear, surf, args);
            return;
        }
        let play = StepPlay::new(owner.clone(), None);
        let (water, reach) = play.water();
        if !water.is_empty() {
            let splashed = this.bind_mut().splash_tick(water, reach);
            for i in (0..splashed.len()).step_by(2) {
                owner.call("_on_splash", &[splashed.at(i), splashed.at(i + 1)]);
            }
        }
        let (listener, probe, mask) = play.ear_and_ground();
        let rows = this
            .bind_mut()
            .steps_tick(delta, tun, listener, hear, surf, args, probe, mask);
        let named = this.bind().ground.ready();
        for i in (0..rows.len()).step_by(if named { 3 } else { 2 }) {
            let (key, loudness) = (rows.at(i), float(rows.get(i + 1), 0.0));
            #[allow(clippy::float_cmp)]
            let landed = loudness == LANDING;
            if loudness < 0.0 && !landed {
                play.forget(&play.bodies(), &key);
                continue;
            }
            let ground = if named {
                rows.at(i + 2)
            } else {
                Variant::nil()
            };
            owner.call(
                "_on_step",
                &[key, loudness.to_variant(), ground, landed.to_variant()],
            );
        }
    }
}

impl GSSimAudioSteps {
    /// The script's `reach_squared()`, asked again after `reach_every` ticks or when what it reads was swapped.
    fn reach_kept(this: &mut Gd<Self>, owner: &mut Gd<Node>, manager: Option<&Gd<Object>>) -> f64 {
        let catalogue = manager.and_then(|m| object(m, "catalogue"));
        let now = ReachFor {
            reach: num(owner, "reach"),
            margin: num(owner, "reach_margin"),
            defs: catalogue.as_ref().map_or(0, |c| {
                c.get("defs").try_to::<AnyArray>().map_or(0, |d| d.len())
            }),
            catalogue: catalogue.map(|c| c.instance_id()),
        };
        {
            let mut me = this.bind_mut();
            let kept = &mut me.passes;
            kept.reach_left -= 1;
            if kept.reach_left > 0 && kept.reach_for == now {
                return kept.reach_sq;
            }
            kept.reach_for = now;
        }
        let every = num(owner, "reach_every") as i64;
        let reach_sq = float(Some(owner.call("reach_squared", &[])), 0.0);
        let mut me = this.bind_mut();
        me.passes.reach_left = every;
        me.passes.reach_sq = reach_sq;
        reach_sq
    }
}
