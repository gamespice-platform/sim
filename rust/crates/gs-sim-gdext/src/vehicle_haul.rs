//! `GSSimTrailerRoll`: a Dangerous Delivery trailer's drag, brakes and grip, as a child of the trailer.
//! `GSSimBridgeDecks`: every plank bridge of a route, as a child of the route: loads, sag, failure and what to send.
//!
//! A deck of another script than the stock `GSPropBridge` runs its own `step`, `strain` and `report`.

use std::rc::Rc;

use godot::builtin::{AnyArray, VarArray};
use godot::classes::{INode, Node3D, RigidBody3D, Script, VehicleWheel3D};
use godot::prelude::*;
use gs_sim_math::{Xform, maxf};
use gs_sim_vehicle::haul::{Deck, Rules, brake, drag, over, strain};

use crate::any_dict::element;
use crate::names::{held, names, read, write};
use crate::vehicle::{v3, vector, xf};

#[derive(GodotClass)]
#[class(base = Node)]
pub struct GSSimTrailerRoll {
    wheels: Vec<Gd<VehicleWheel3D>>,
    rolling: f64,
    area: f64,
    decel: f64,
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimTrailerRoll {
    fn init(base: Base<Node>) -> Self {
        Self {
            wheels: Vec::new(),
            rolling: 0.0,
            area: 0.0,
            decel: 0.0,
            base,
        }
    }

    fn physics_process(&mut self, _delta: f64) {
        let Some(mut body) = self.trailer().filter(|b| !b.is_freeze_enabled()) else {
            return;
        };
        let mass = f64::from(body.get_mass());
        if let Some(force) = drag(
            v3(body.get_linear_velocity()),
            mass,
            self.rolling,
            self.area,
        ) {
            body.apply_central_force(vector(force));
        }
    }
}

#[godot_api]
impl GSSimTrailerRoll {
    /// The trailer's rolling resistance, the area it drags through the air and how hard its brakes stop it.
    #[func]
    fn configure(&mut self, wheels: AnyArray, rolling: f64, area: f64, decel: f64) {
        crate::calls::hit("GSSimTrailerRoll.configure");
        self.wheels = wheels
            .iter_shared()
            .filter_map(|w| w.try_to().ok())
            .collect();
        (self.rolling, self.area, self.decel) = (rolling, area, decel);
    }

    #[func]
    pub(crate) fn set_braking(&mut self, fraction: f64, delta: f64) {
        crate::calls::hit("GSSimTrailerRoll.set_braking");
        let Some(body) = self.trailer() else {
            return;
        };
        let mass = f64::from(body.get_mass());
        let each = brake(fraction, mass, self.decel, delta, self.wheels.len());
        for wheel in self.wheels.iter_mut().filter(|w| w.is_instance_valid()) {
            wheel.set_brake(each as f32);
        }
    }

    #[func]
    pub(crate) fn set_grip(&mut self, grip: f64) {
        crate::calls::hit("GSSimTrailerRoll.set_grip");
        for wheel in self.wheels.iter_mut().filter(|w| w.is_instance_valid()) {
            wheel.set_friction_slip((3.0 * grip) as f32);
        }
    }
}

impl GSSimTrailerRoll {
    fn trailer(&self) -> Option<Gd<RigidBody3D>> {
        self.base().get_parent()?.try_cast().ok()
    }
}

names!(Keys {
    node,
    a,
    b,
    sent,
    rating,
    sag_max,
    hold,
    restore_after,
    state,
    sag,
    remote,
    _remote_sag,
    _deck,
    _rest,
    _peak,
    _over,
    _down,
    _fall,
    sagged,
    _collapse,
    _stand,
    step,
    is_standing,
    strain,
    report,
});

/// `GSPropBridge.State.COLLAPSED`.
const COLLAPSED: i64 = 1;

/// A route's decks, shared so a tick can hold them while a deck's signals run script that calls back in.
struct Decks {
    keys: Keys,
    stock: Option<Gd<Script>>,
    bridges: AnyArray,
    points: PackedVector3Array,
    sag_step: f64,
}

#[derive(GodotClass)]
#[class(base = Node)]
pub struct GSSimBridgeDecks {
    decks: Option<Rc<Decks>>,
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimBridgeDecks {
    fn init(base: Base<Node>) -> Self {
        Self { decks: None, base }
    }

    fn physics_process(&mut self, delta: f64) {
        let Some(decks) = self.decks.clone() else {
            return;
        };
        let _open = self.base_mut();
        decks.step(delta);
    }
}

#[godot_api]
impl GSSimBridgeDecks {
    /// `stock` is the script whose decks are worked here (any other runs its own), `bridges` and `points` a
    /// `DdRoute`'s, `sag_step` a sag step in metres.
    #[func]
    fn configure(
        &mut self,
        stock: Option<Gd<Script>>,
        bridges: AnyArray,
        points: PackedVector3Array,
        sag_step: f64,
    ) {
        crate::calls::hit("GSSimBridgeDecks.configure");
        self.decks = Some(Rc::new(Decks {
            keys: Keys::default(),
            stock,
            bridges,
            points,
            sag_step,
        }));
    }

    /// A load of `mass` at `speed` and `position` (the route's frame) on whichever deck it is over.
    #[func]
    pub(crate) fn bridge_report(&self, position: Vector3, mass: f64, speed: f64) {
        crate::calls::hit("GSSimBridgeDecks.bridge_report");
        if let Some(decks) = &self.decks {
            decks.report(position, mass, speed);
        }
    }

    /// `[index, down, sag steps]` of each deck that moved a sag step or fell or stood since it was last sent, now
    /// marked as sent.
    #[func]
    pub(crate) fn bridge_changes(&self) -> VarArray {
        crate::calls::hit("GSSimBridgeDecks.bridge_changes");
        self.decks
            .as_ref()
            .map_or_else(VarArray::new, |decks| decks.changes())
    }

    /// The fastest a load of `mass` may take the decks between here (`d` along the road) and `lookahead` further on;
    /// INF with none standing there.
    #[func]
    pub(crate) fn safe_speed(&self, d: f64, mass: f64, lookahead: f64) -> f64 {
        crate::calls::hit("GSSimBridgeDecks.safe_speed");
        self.decks
            .as_ref()
            .map_or(f64::INFINITY, |decks| decks.safe_speed(d, mass, lookahead))
    }
}

impl Decks {
    /// One tick of every deck.
    fn step(&self, delta: f64) {
        for entry in self.bridges.iter_shared() {
            let Some(mut node) = self.deck(&element(&entry)) else {
                continue;
            };
            if self.is_stock(&node) {
                self.tick(&mut node, delta);
            } else {
                node.call(&self.keys.step, &[delta.to_variant()]);
            }
        }
    }

    fn report(&self, position: Vector3, mass: f64, speed: f64) {
        let k = &self.keys;
        for entry in self.bridges.iter_shared() {
            let entry = element(&entry);
            let end = |key: &StringName| {
                let i: i64 = entry.get(key)?.try_to().ok()?;
                self.points.get(usize::try_from(i).ok()?)
            };
            let (Some(mut node), Some(a), Some(b)) = (self.deck(&entry), end(&k.a), end(&k.b))
            else {
                continue;
            };
            if !self.standing(&mut node) || !over(v3(position), v3(a), v3(b)) {
                continue;
            }
            if self.is_stock(&node) {
                let peak: f64 = read(&node, &k._peak);
                write(&mut node, &k._peak, maxf(peak, strain(mass, speed.abs())));
            } else {
                let load = node.call(&k.strain, &[mass.to_variant(), speed.abs().to_variant()]);
                node.call(&k.report, &[load]);
            }
        }
    }

    pub(crate) fn safe_speed(&self, d: f64, mass: f64, lookahead: f64) -> f64 {
        let mut best = f64::INFINITY;
        let share = maxf(mass / (mass + 8000.0), 0.01);
        for entry in self.bridges.iter_shared() {
            let entry = element(&entry);
            let number = |key: &str| {
                let v = entry.get(key)?;
                v.try_to::<f64>()
                    .ok()
                    .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
            };
            let (Some(mut node), Some(at), Some(length)) =
                (self.deck(&entry), number("d"), number("length"))
            else {
                continue;
            };
            let half = length * 0.5;
            if d < at - half - lookahead || d > at + half + 4.0 || !self.standing(&mut node) {
                continue;
            }
            let rating = node.get("rating");
            let rating = rating.try_to_relaxed::<f64>().unwrap_or_default();
            best = best.min(7.0 * maxf(rating * 0.7 / share - 1.0, 0.1).sqrt());
        }
        best
    }

    fn changes(&self) -> VarArray {
        let k = &self.keys;
        let mut moved = VarArray::new();
        for (i, entry) in self.bridges.iter_shared().enumerate() {
            let mut entry = element(&entry);
            let Some(mut node) = self.deck(&entry) else {
                continue;
            };
            let down = !self.standing(&mut node);
            let steps = (read::<f64>(&node, &k.sag) / self.sag_step).round() as i64;
            let sent: VarArray = entry
                .get(&k.sent)
                .and_then(|s| s.try_to().ok())
                .unwrap_or_else(|| varray![false, 0]);
            if sent == varray![down, steps] {
                continue;
            }
            entry.set(&k.sent, &varray![down, steps]);
            moved.push(&varray![i as i64, down, steps].to_variant());
        }
        moved
    }

    fn deck(&self, entry: &VarDictionary) -> Option<Gd<Node3D>> {
        entry.get(&self.keys.node)?.try_to().ok()
    }

    fn is_stock(&self, node: &Gd<Node3D>) -> bool {
        self.stock.is_some() && node.get_script() == self.stock
    }

    fn standing(&self, node: &mut Gd<Node3D>) -> bool {
        if self.is_stock(node) {
            read::<i64>(node, &self.keys.state) != COLLAPSED
        } else {
            node.call(&self.keys.is_standing, &[]).booleanize()
        }
    }

    /// `GSPropBridge.step`, its events going to the deck's own script.
    fn tick(&self, node: &mut Gd<Node3D>, delta: f64) {
        let k = &self.keys;
        let Some(mut planks) = held::<Node3D>(node, &k._deck) else {
            return;
        };
        let rest = xf(&read(node, &k._rest));
        let down = read::<i64>(node, &k.state) == COLLAPSED;
        let mut deck = Deck {
            sag: read(node, &k.sag),
            peak: read(node, &k._peak),
            over: read(node, &k._over),
            down: read(node, &k._down),
            fall: read(node, &k._fall),
        };
        let was = deck;
        if read(node, &k.remote) {
            deck.mirror(down, read(node, &k._remote_sag), delta);
            self.keep(node, &was, &deck);
            self.place(&mut planks, &deck, &rest, down);
            return;
        }
        let rules = Rules {
            rating: read(node, &k.rating),
            sag_max: read(node, &k.sag_max),
            hold: read(node, &k.hold),
            restore_after: read(node, &k.restore_after),
        };
        let event = if down {
            deck.lie(&rules, delta)
        } else {
            deck.stand(&rules, delta)
        };
        self.keep(node, &was, &deck);
        self.place(&mut planks, &deck, &rest, down);
        if event.sagged {
            node.emit_signal(&k.sagged, &[deck.sag.to_variant()]);
        }
        if event.collapse {
            node.call(&k._collapse, &[]);
        }
        if event.stand {
            node.call(&k._stand, &[]);
        }
    }

    /// Writes the numbers that changed, so a deck at rest costs no writes.
    fn keep(&self, node: &mut Gd<Node3D>, was: &Deck, now: &Deck) {
        let k = &self.keys;
        for (name, before, after) in [
            (&k.sag, was.sag, now.sag),
            (&k._peak, was.peak, now.peak),
            (&k._over, was.over, now.over),
            (&k._down, was.down, now.down),
            (&k._fall, was.fall, now.fall),
        ] {
            if before.to_bits() != after.to_bits() {
                write(node, name, after);
            }
        }
    }

    fn place(&self, planks: &mut Gd<Node3D>, deck: &Deck, rest: &Xform, down: bool) {
        let at = deck.at(rest, down);
        planks.set_global_transform(Transform3D::new(
            Basis {
                rows: at.rows.map(vector),
            },
            vector(at.origin),
        ));
    }
}
