//! The final killcam: what a frame records of every player, and the frame it puts back.

use super::bodies::Stance;
use super::{GSSimRoundFrame, Moved, Obj, PROPS, live};
use crate::roster_tick::field;
use godot::builtin::{AnyArray, Basis, EulerOrder};
use godot::classes::Node3D;
use godot::obj::InstanceId;
use godot::prelude::*;
use std::collections::HashMap;

/// How far above the feet a camera aims at the one who died.
const CHEST: f32 = 1.2;
/// Where the extra values of a row start.
const EXTRA: usize = 7;

/// One moment between two recorded frames.
pub(super) struct Scene {
    pub(super) players: AnyArray,
    pub(super) from: VarDictionary,
    pub(super) to: VarDictionary,
    pub(super) alpha: f64,
    pub(super) subject: GString,
    pub(super) victim: GString,
    pub(super) behind: bool,
    pub(super) colour: Callable,
    pub(super) delta: f64,
}

/// A recorded player: feet, yaw, pitch, alive, speed, and in Prop Hunt the eye's height and whether they were a prop.
struct Row {
    feet: Vector3,
    yaw: f64,
    pitch: f64,
    alive: bool,
    speed: f64,
    eye: f64,
    prop: bool,
}

impl GSSimRoundFrame {
    pub(super) fn record(
        &self,
        players: &AnyArray,
        networked: bool,
        own: Option<InstanceId>,
    ) -> VarDictionary {
        let mut shot = VarDictionary::new();
        for body in live(players) {
            let Some(state) = self.state_of(&body) else {
                continue;
            };
            let velocity: Vector3 = field(&state, &self.n.velocity).unwrap_or(Vector3::ZERO);
            let speed = f64::from(Vector2::new(velocity.x, velocity.z).length());
            let feet = self.drawn_at(&body, networked && own != Some(body.instance_id()));
            let mut row = VarArray::new();
            row.push(&feet.to_variant());
            row.push(&state.get(&self.n.yaw));
            row.push(&state.get(&self.n.pitch));
            row.push(&self.is_alive(&body).to_variant());
            row.push(&speed.to_variant());
            if self.has(PROPS) {
                let held = self.held(&body);
                let aux = if held.is_empty() {
                    0.0
                } else {
                    (GString::from(&held).hash_u32() & 0x00FF_FFFF) as f64
                };
                row.push(&self.eye_height(&body, &state).to_variant());
                row.push(&self.disguise_of(&body).is_some().to_variant());
                row.push(&aux.to_variant());
            }
            let id = body.get(&self.n.player_id).stringify();
            shot.set(&id, &row.to_variant());
        }
        shot
    }

    pub(super) fn place(
        &mut self,
        scene: &Scene,
        mut touched: VarDictionary,
        moved: &mut Moved,
    ) -> VarArray {
        let bodies: HashMap<String, Obj> = live(&scene.players)
            .into_iter()
            .map(|body| (body.get(&self.n.player_id).stringify().to_string(), body))
            .collect();
        let subject = scene.subject.to_string();
        let mut seen = false;
        let mut eye = Transform3D::IDENTITY;
        let mut target = Variant::nil();
        let mut extra = PackedFloat32Array::new();
        for (id, to) in scene.to.iter_shared() {
            let name = id.stringify().to_string();
            let (Some(body), Ok(to)) = (bodies.get(&name), to.try_to::<VarArray>()) else {
                continue;
            };
            let from = scene
                .from
                .get(&id)
                .and_then(|row| row.try_to::<VarArray>().ok())
                .unwrap_or_else(|| to.clone());
            let row = self.between(&from, &to, scene.alpha);
            if name != subject {
                if !scene.victim.is_empty()
                    && body.get(&self.n.display_name).stringify() == scene.victim
                {
                    target = (row.feet + Vector3::new(0.0, CHEST, 0.0)).to_variant();
                }
                self.stand(body, &row, scene, &mut touched, moved);
                continue;
            }
            seen = true;
            let turn = Vector3::new(
                row.pitch.to_radians() as f32,
                row.yaw.to_radians() as f32,
                0.0,
            );
            eye = Transform3D::new(
                Basis::from_euler(EulerOrder::YXZ, turn),
                row.feet + Vector3::new(0.0, row.eye as f32, 0.0),
            );
            extra = (EXTRA..to.len()).map(|at| number(&to, at) as f32).collect();
            let own = if scene.behind {
                row
            } else {
                Row {
                    alive: false,
                    prop: false,
                    ..row
                }
            };
            self.stand(body, &own, scene, &mut touched, moved);
        }
        let mut answer = VarArray::new();
        answer.push(&seen.to_variant());
        answer.push(&eye.to_variant());
        answer.push(&target);
        answer.push(&extra.to_variant());
        answer
    }

    fn between(&self, from: &VarArray, to: &VarArray, alpha: f64) -> Row {
        let feet = |row: &VarArray| {
            row.get(0)
                .and_then(|feet| feet.try_to::<Vector3>().ok())
                .unwrap_or(Vector3::ZERO)
        };
        let mix = |at: usize| number(from, at) + (number(to, at) - number(from, at)) * alpha;
        let turn = (number(to, 1) - number(from, 1) + 180.0).rem_euclid(360.0) - 180.0;
        let props = self.has(PROPS);
        Row {
            feet: feet(from).lerp(feet(to), alpha as f32),
            yaw: number(from, 1) + turn * alpha,
            pitch: mix(2),
            alive: truth(if alpha >= 0.5 { to } else { from }, 3),
            speed: mix(4),
            eye: if props { number(to, 5) } else { self.eye },
            prop: props && truth(to, 6),
        }
    }

    /// Puts one player where the row says, as a figure or as a prop.
    fn stand(
        &mut self,
        body: &Obj,
        row: &Row,
        scene: &Scene,
        touched: &mut VarDictionary,
        moved: &mut Moved,
    ) {
        let mut figure = self.figure_of(body);
        if self.has(PROPS) {
            if row.alive && row.prop {
                if let Some(figure) = &mut figure {
                    figure.set_visible(false);
                }
                if let Some(disguise) = field::<Obj>(body, &self.n.disguise) {
                    self.prop(body, &disguise, true, row.feet);
                }
                return;
            }
            if let Some(mut model) = field::<Gd<Node3D>>(body, &self.n.prop_model) {
                model.set_visible(false);
            }
        }
        if figure.is_none() && row.alive {
            let colour = scene
                .colour
                .call(&[body.to_variant()])
                .try_to::<Color>()
                .unwrap_or(self.plain);
            self.body(
                body,
                colour,
                false,
                row.feet,
                scene.delta,
                &mut Moved::default(),
            );
            figure = self.figure_of(body);
        }
        let Some(mut figure) = figure else {
            return;
        };
        let key = body.to_variant();
        if !touched.contains_key(&key) {
            let mut before = VarArray::new();
            before.push(&figure.get_transform().to_variant());
            before.push(&figure.is_visible().to_variant());
            touched.set(&key, &before.to_variant());
        }
        figure.set_visible(row.alive);
        if !row.alive {
            return;
        }
        let mut motion = VarDictionary::new();
        motion.set("on_floor", true);
        motion.set("aim", row.pitch.to_radians());
        let stance = Stance {
            at: row.feet,
            yaw: row.yaw,
            pitch: row.pitch,
            speed: row.speed,
            motion,
        };
        self.pose(&mut figure, &stance, scene.delta, moved);
    }
}

fn number(row: &VarArray, at: usize) -> f64 {
    let Some(value) = row.get(at) else {
        return 0.0;
    };
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|whole| whole as f64))
        .unwrap_or(0.0)
}

fn truth(row: &VarArray, at: usize) -> bool {
    row.get(at)
        .is_some_and(|value| value.try_to_relaxed::<bool>().unwrap_or(false))
}
