//! `GSSimShotPlayer`: `GSShotPlayer` in one call a shot. The player node keeps its settings (rules, room, manager,
//! jitter) and they are read at each shot, so a game may change them at any time; the queue, the clock, the last
//! variants and the tail voices are here.

pub(crate) mod register;
use crate::audio_desk::{GSSimAudioDesk, num};
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;
use gs_sim_audio::shot_plan::{self as plan, Heard, LAYERS, NAMES, Tails};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// A registered shot: its defs' ids by layer and variant, and the variant each layer played last.
struct Shot {
    ids: [Vec<StringName>; LAYERS],
    counts: [usize; LAYERS],
    last: [Option<usize>; LAYERS],
}

/// One layer to play.
struct Item {
    layer: usize,
    def_id: StringName,
    delay: f64,
    volume: f64,
    pitch: f64,
}

struct Due {
    at: Vector3,
    due: f64,
    item: Item,
}

/// Whether an object runs the stock script, kept while it is the same object with the same script.
#[derive(Default)]
struct Stock(Cell<Option<(InstanceId, InstanceId, bool)>>);

impl Stock {
    fn is(&self, object: &Gd<Object>, class: &str) -> bool {
        let Some(script) = object.get_script() else {
            return false;
        };
        let key = (object.instance_id(), script.instance_id());
        if let Some((o, s, yes)) = self.0.get()
            && (o, s) == key
        {
            return yes;
        }
        let yes = script.get_global_name() == class;
        self.0.set(Some((key.0, key.1, yes)));
        yes
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimShotPlayer {
    owner: RefCell<Option<Gd<Node>>>,
    rng: RefCell<Option<Gd<RandomNumberGenerator>>>,
    shots: RefCell<HashMap<StringName, Shot>>,
    queue: RefCell<Vec<Due>>,
    tails: RefCell<Tails>,
    clock: Cell<f64>,
    rules_stock: Stock,
    room_stock: Stock,
}

#[godot_api]
impl GSSimShotPlayer {
    /// Works for `owner` (a `GSShotPlayer`) with its own `rng`.
    #[func]
    fn bind(&self, owner: Gd<Node>, rng: Gd<RandomNumberGenerator>) {
        crate::calls::hit("GSSimShotPlayer.bind");
        *self.owner.borrow_mut() = Some(owner);
        *self.rng.borrow_mut() = Some(rng);
    }

    /// Registers a shot: how many variants each layer has, by layer name.
    #[func]
    fn add_shot(&self, id: StringName, layers: VarDictionary) {
        crate::calls::hit("GSSimShotPlayer.add_shot");
        let counts: [usize; LAYERS] = std::array::from_fn(|i| {
            let n = layers.get(&StringName::from(NAMES[i]));
            n.and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or(0)
                .max(0) as usize
        });
        let ids = std::array::from_fn(|i| {
            (0..counts[i])
                .map(|n| StringName::from(format!("{id}/{}/{n}", NAMES[i]).as_str()))
                .collect()
        });
        let mut shots = self.shots.borrow_mut();
        let last = shots.get(&id).map_or([None; LAYERS], |old| old.last);
        shots.insert(id, Shot { ids, counts, last });
    }

    /// `GSShotPlayer.plan`: `{layer, def_id, delay, volume, pitch}` a layer.
    #[func]
    fn plan(&self, id: StringName, at: Vector3, suppressed: bool, volume: f64) -> VarArray {
        crate::calls::hit("GSSimShotPlayer.plan");
        let mut out = VarArray::new();
        for i in self.items(&id, at, suppressed, volume).unwrap_or_default() {
            let mut row = VarDictionary::new();
            row.set("layer", &StringName::from(NAMES[i.layer]).to_variant());
            row.set("def_id", &i.def_id.to_variant());
            row.set("delay", i.delay);
            row.set("volume", i.volume);
            row.set("pitch", i.pitch);
            out.push(&row.to_variant());
        }
        out
    }

    /// `GSShotPlayer.fire`: the layers started or queued, or -1 for a shot it does not have.
    #[func]
    fn fire(&self, id: StringName, at: Vector3, suppressed: bool, volume: f64) -> i64 {
        crate::calls::hit("GSSimShotPlayer.fire");
        self.shoot(&id, at, suppressed, volume).unwrap_or(-1)
    }

    /// Plays the layers whose delay is up. False once nothing is queued and no tail sounds.
    #[func]
    fn advance(&self, delta: f64) -> bool {
        crate::calls::hit("GSSimShotPlayer.advance");
        let clock = self.clock.get() + delta;
        self.clock.set(clock);
        // Taken out first: a `played` listener may fire another shot.
        let due: Vec<Due> = self
            .queue
            .borrow_mut()
            .extract_if(.., |d| d.due <= clock)
            .collect();
        if !due.is_empty()
            && let Some(manager) = self.manager()
        {
            let desk = desk_of(&manager);
            for d in due {
                play(&manager, desk.as_ref(), &d.item, d.at);
            }
        }
        !self.queue.borrow().is_empty() || self.tails.borrow().sounding(clock) > 0
    }

    #[func]
    fn queued(&self) -> i64 {
        crate::calls::hit("GSSimShotPlayer.queued");
        self.queue.borrow().len() as i64
    }

    #[func]
    fn tail_voices(&self) -> i64 {
        crate::calls::hit("GSSimShotPlayer.tail_voices");
        self.tails.borrow().sounding(self.clock.get()) as i64
    }
}

impl GSSimShotPlayer {
    pub(crate) fn has(&self, id: &StringName) -> bool {
        self.shots.borrow().contains_key(id)
    }

    /// `fire` for the other natives: the caller wakes the player when this answers.
    pub(crate) fn shoot(
        &self,
        id: &StringName,
        at: Vector3,
        suppressed: bool,
        volume: f64,
    ) -> Option<i64> {
        let manager = self.manager()?;
        let items = self.items(id, at, suppressed, volume)?;
        let cap = self.rule("tail_voices").unwrap_or(0.0) as i64;
        let clock = self.clock.get();
        let desk = desk_of(&manager);
        // The tails take their voices before anything plays, as the script's two passes do.
        let kept: Vec<Item> = {
            let mut tails = self.tails.borrow_mut();
            items
                .into_iter()
                .filter(|i| {
                    !plan::is_tail(i.layer) || tails.take(clock, clock + i.delay, i.layer, cap)
                })
                .collect()
        };
        let n = kept.len() as i64;
        for item in kept {
            if item.delay <= 0.001 {
                play(&manager, desk.as_ref(), &item, at);
            } else {
                let due = clock + item.delay;
                self.queue.borrow_mut().push(Due { at, due, item });
            }
        }
        Some(n)
    }

    fn owner(&self) -> Option<Gd<Object>> {
        let owner = self.owner.borrow().clone()?;
        owner.is_instance_valid().then(|| owner.upcast())
    }

    fn manager(&self) -> Option<Gd<Node>> {
        let manager: Gd<Node> = self.owner()?.get("manager").try_to().ok()?;
        manager.is_instance_valid().then_some(manager)
    }

    fn rules(&self) -> Option<Gd<Object>> {
        self.owner()?.get("rules").try_to().ok()
    }

    fn rule(&self, name: &str) -> Option<f64> {
        self.rules().map(|r| num(&r, name))
    }

    fn items(
        &self,
        id: &StringName,
        at: Vector3,
        suppressed: bool,
        volume: f64,
    ) -> Option<Vec<Item>> {
        if !self.has(id) {
            return None;
        }
        let owner = self.owner()?;
        let mut rules = self.rules()?;
        let listener: Vector3 = self
            .manager()
            .and_then(|m| m.get("listener_position").try_to().ok())
            .unwrap_or_default();
        let metres = f64::from(listener.distance_to(at));
        let (weights, delay) = if self.rules_stock.is(&rules, "GSShotRules") {
            let near = num(&rules, "near_metres");
            let delays = rules.get("delay").try_to_relaxed().unwrap_or(false);
            (
                plan::distance_weights(metres, near, num(&rules, "far_metres")),
                if delays { plan::delay(metres) } else { 0.0 },
            )
        } else {
            let m = [metres.to_variant()];
            let w: Vector2 = rules.call("weights", &m).try_to().unwrap_or_default();
            let delay = rules.call("delay_for", &m).try_to_relaxed().unwrap_or(0.0);
            ((f64::from(w.x), f64::from(w.y)), delay)
        };
        let heard = self.heard(&owner, &rules);
        let loud = volume * heard.loud();
        let gain_db = num(&owner, "gain_jitter_db");
        let wobble = num(&owner, "pitch_jitter");
        let floor = num(&owner, "floor_weight");
        let mut rng = self.rng.borrow().clone()?;
        let mut shots = self.shots.borrow_mut();
        let shot = shots.get_mut(id)?;
        let picked = plan::layers(&shot.counts, weights, &heard, suppressed, floor);
        let items = picked.into_iter().map(|l| {
            let n = plan::pick(&mut shot.last[l.layer], shot.counts[l.layer], |top| {
                rng.randi_range(0, top as i32) as usize
            });
            let jitter = f64::from(rng.randf_range(-gain_db as f32, gain_db as f32));
            let bend = f64::from(rng.randf_range(-wobble as f32, wobble as f32));
            Item {
                layer: l.layer,
                def_id: shot.ids[l.layer][n].clone(),
                delay,
                volume: l.weight * loud * plan::db_to_linear(jitter),
                pitch: l.pitch * (1.0 + bend),
            }
        });
        Some(items.collect())
    }

    /// The room the listener is in; an enclosure of the game's own answers for itself.
    fn heard(&self, owner: &Gd<Object>, rules: &Gd<Object>) -> Heard {
        let on = rules.get("enclosure").try_to_relaxed().unwrap_or(false);
        let room = owner.get("enclosure").try_to::<Gd<Object>>().ok();
        let Some(mut room) = room.filter(|r| on && r.is_instance_valid()) else {
            return Heard::OUTDOOR;
        };
        if self.room_stock.is(&room, "GSAudioEnclosure") {
            return Heard::room(num(&room, "size"), num(&room, "openness"));
        }
        let by_name: VarDictionary = room.call("weights", &[]).try_to().unwrap_or_default();
        let weight = |i: usize| {
            let class = NAMES[plan::TAIL + i].trim_start_matches("tail_");
            let w = by_name.get(&StringName::from(class));
            w.and_then(|v| v.try_to_relaxed::<f64>().ok())
                .unwrap_or(0.0)
        };
        Heard {
            tails: std::array::from_fn(weight),
            tight: room.call("tight", &[]).try_to_relaxed().unwrap_or(0.0),
        }
    }
}

/// The manager's desk; none when the game overrides `play_at` or turned the native path off.
pub(crate) fn desk_of(manager: &Gd<Node>) -> Option<Gd<GSSimAudioDesk>> {
    let answer = manager.get("play_at_desk");
    answer.try_to::<Gd<GSSimAudioDesk>>().ok()
}

fn play(manager: &Gd<Node>, desk: Option<&Gd<GSSimAudioDesk>>, item: &Item, at: Vector3) {
    if let Some(desk) = desk {
        desk.bind()
            .play_at(&item.def_id, at, item.volume, item.pitch);
        return;
    }
    manager.clone().call(
        "play_at",
        &[
            item.def_id.to_variant(),
            at.to_variant(),
            item.volume.to_variant(),
            item.pitch.to_variant(),
        ],
    );
}
