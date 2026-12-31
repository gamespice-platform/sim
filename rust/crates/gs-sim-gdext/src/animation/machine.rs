//! `GSSimAnimMachine`: the run time of `GSAnimationMachine`: the current state, the transition that leaves it and the
//! blend from the state it left. `drive` also plays the clip, for `GSAnimationPlayerView`.

use godot::builtin::{AnyDictionary, vdict};
use godot::classes::AnimationPlayer;
use godot::prelude::*;

use super::graph::{GSSimAnimGraph, State};
use crate::names::{names, read};

names!(Keys {
    enabled,
    max_step,
    trigger_seconds,
    blend_time,
    speed_scale,
    changed,
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAnimMachine {
    k: Keys,
    graph: Option<Gd<GSSimAnimGraph>>,
    at: usize,
    from: Option<usize>,
    time: f64,
    blend_len: f64,
    #[init(val = 1.0)]
    blend: f64,
    /// Triggers not used yet, and how long each has waited.
    triggers: Vec<(StringName, f64)>,
}

impl GSSimAnimMachine {
    fn read<T>(&self, get: impl FnOnce(&GSSimAnimGraph, &State) -> T) -> Option<T> {
        let graph = self.graph.as_ref()?.bind();
        let state = graph.states.get(self.at)?;
        Some(get(&graph, state))
    }

    /// One tick; the states it went from and to when it changed.
    fn advance(
        &mut self,
        config: &Gd<Object>,
        params: &AnyDictionary,
        delta: f64,
    ) -> Option<(StringName, StringName)> {
        let k = &self.k;
        if !read::<bool>(config, &k.enabled) {
            return None;
        }
        let graph = self.graph.clone()?;
        let graph = graph.bind();
        if self.at >= graph.states.len() {
            return None;
        }
        let max_step: f64 = read(config, &k.max_step);
        let dt = if max_step <= 0.0 {
            delta
        } else {
            delta.min(max_step)
        };
        self.time += dt;
        self.blend = if self.blend_len <= 0.0 {
            1.0
        } else {
            (self.blend + dt / self.blend_len).min(1.0)
        };

        let live = |name: &StringName| self.triggers.iter().any(|(t, _)| t == name);
        let mut change = None;
        if let Some(t) = graph.first_leaving(self.at, self.time, params, live) {
            let used: Vec<StringName> = t.triggers().cloned().collect();
            self.triggers.retain(|(name, _)| !used.contains(name));
            change = Some((
                graph.states[self.at].name.clone(),
                graph.states[t.to].name.clone(),
            ));
            self.from = Some(self.at);
            self.at = t.to;
            self.time = 0.0;
            self.blend_len = if t.blend >= 0.0 {
                t.blend
            } else {
                read(config, &k.blend_time)
            };
            self.blend = if self.blend_len > 0.0 { 0.0 } else { 1.0 };
        }
        let keep: f64 = read(config, &k.trigger_seconds);
        if keep > 0.0 {
            self.triggers.retain_mut(|(_, age)| {
                *age += dt;
                *age <= keep
            });
        }
        change
    }

    /// A tick, then the owner's `changed`, with nothing borrowed while its listeners run.
    fn step(
        this: &mut Gd<Self>,
        owner: &mut Gd<Object>,
        config: &Gd<Object>,
        params: &AnyDictionary,
        delta: f64,
    ) {
        let change = this.bind_mut().advance(config, params, delta);
        if let Some((from, to)) = change {
            let changed = this.bind().k.changed.clone();
            owner.emit_signal(&changed, &[from.to_variant(), to.to_variant()]);
        }
    }
}

#[godot_api]
impl GSSimAnimMachine {
    /// Starts in [param initial], a state of [param graph].
    #[func]
    fn setup(&mut self, graph: Gd<GSSimAnimGraph>, initial: StringName) {
        crate::calls::hit("GSSimAnimMachine.setup");
        self.at = graph.bind().find(&initial).unwrap_or(usize::MAX);
        self.graph = Some(graph);
    }

    /// Asks for every transition waiting on this trigger.
    #[func]
    pub(crate) fn trigger(&mut self, name: StringName) {
        crate::calls::hit("GSSimAnimMachine.trigger");
        match self.triggers.iter_mut().find(|(t, _)| *t == name) {
            Some((_, age)) => *age = 0.0,
            None => self.triggers.push((name, 0.0)),
        }
    }

    /// Advances by [param delta] seconds against [param params] and [param config] (a `GSAnimationConfig`, read as it
    /// is now); [param owner]'s `changed` goes out when the state does. Returns the current state.
    #[func(gd_self)]
    pub(crate) fn tick(
        mut this: Gd<Self>,
        mut owner: Gd<Object>,
        config: Gd<Object>,
        params: AnyDictionary,
        delta: f64,
    ) -> StringName {
        crate::calls::hit("GSSimAnimMachine.tick");
        Self::step(&mut this, &mut owner, &config, &params, delta);
        this.bind().state()
    }

    /// `tick`, then plays the state's clip on [param player] when it is not [param shown], and sets the speed. Returns
    /// the clip now playing: empty, with an error, when the player lacks it.
    #[func(gd_self)]
    pub(crate) fn drive(
        mut this: Gd<Self>,
        mut owner: Gd<Object>,
        config: Gd<Object>,
        mut player: Gd<AnimationPlayer>,
        shown: StringName,
        params: AnyDictionary,
        delta: f64,
    ) -> StringName {
        crate::calls::hit("GSSimAnimMachine.drive");
        Self::step(&mut this, &mut owner, &config, &params, delta);
        let (clip, speed, blend) = {
            let me = this.bind();
            let scale: f64 = read(&config, &me.k.speed_scale);
            let Some((clip, speed)) = me.read(|_, s| (s.clip.clone(), s.speed * scale)) else {
                return StringName::default();
            };
            (clip, speed as f32, read::<f64>(&config, &me.k.blend_time))
        };
        if clip != shown {
            if !player.has_animation(&clip) {
                godot_error!("GSAnimationPlayerView: AnimationPlayer has no clip '{clip}'");
                return StringName::default();
            }
            player
                .play_ex()
                .name(&clip)
                .custom_blend(blend)
                .custom_speed(speed)
                .done();
        }
        player.set_speed_scale(speed);
        clip
    }

    #[func]
    fn state(&self) -> StringName {
        crate::calls::hit("GSSimAnimMachine.state");
        self.read(|_, s| s.name.clone()).unwrap_or_default()
    }

    /// The state before this one; empty before the first change.
    #[func]
    fn previous(&self) -> StringName {
        crate::calls::hit("GSSimAnimMachine.previous");
        self.read(|g, _| self.from.map(|i| g.states[i].name.clone()))
            .flatten()
            .unwrap_or_default()
    }

    #[func]
    fn time_in_state(&self) -> f64 {
        crate::calls::hit("GSSimAnimMachine.time_in_state");
        self.time
    }

    /// 0 right after a change, 1 once the blend from the previous state is done.
    #[func]
    pub(crate) fn blend_weight(&self) -> f64 {
        crate::calls::hit("GSSimAnimMachine.blend_weight");
        self.blend
    }

    #[func]
    pub(crate) fn clip(&self) -> StringName {
        crate::calls::hit("GSSimAnimMachine.clip");
        self.read(|_, s| s.clip.clone()).unwrap_or_default()
    }

    /// The current state's own playback speed.
    #[func]
    pub(crate) fn speed(&self) -> f64 {
        crate::calls::hit("GSSimAnimMachine.speed");
        self.read(|_, s| s.speed).unwrap_or_default()
    }

    /// `{clip, from_clip, weight, speed, loop}`, the state's speed times [param scale].
    #[func]
    pub(crate) fn pose(&self, scale: f64) -> VarDictionary {
        crate::calls::hit("GSSimAnimMachine.pose");
        self.read(|g, s| {
            let from = self.from.filter(|_| self.blend < 1.0);
            vdict! {
                "clip" => &s.clip.clone(),
                "from_clip" => &from.map(|i| g.states[i].clip.clone()).unwrap_or_default(),
                "weight" => self.blend,
                "speed" => s.speed * scale,
                "loop" => s.looped,
            }
        })
        .unwrap_or_default()
    }
}
