//! `GSSimBarrelSmoke`: the heat of every gun barrel a client draws and the smoke off them, stepped and written to two
//! MultiMeshes in one call a frame. A shot is one call; the muzzles are read here.

use std::collections::HashMap;

use godot::classes::{Camera3D, MultiMesh, Node3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::barrel::{Barrels, Eye, Gun, STRIDE, Settings, Shot};

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// Figures per gun in `configure`.
const FIGURES: usize = 5;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBarrelSmoke {
    barrels: Barrels,
    guns: Vec<Gun>,
    /// Each hot gun model's muzzle in its own space.
    seats: HashMap<i64, Transform3D>,
    view: Option<Gd<MultiMesh>>,
    world: Option<Gd<MultiMesh>>,
    glow_view: Option<Gd<MultiMesh>>,
    glow_world: Option<Gd<MultiMesh>>,
    #[init(val = Settings { amount: 1.0, limit: 0 })]
    set: Settings,
    #[init(val = Vec3::new(0.0, 0.0, 0.0))]
    wind: Vec3,
    rows: Vec<f32>,
}

#[godot_api]
impl GSSimBarrelSmoke {
    /// The guns [method fired] names by index, five figures each: heat a shot adds, heat lost a second, the heat it
    /// smokes at (all of a barrel's 0 to 1), how thick its smoke is and the puff each shot leaves.
    #[func]
    fn configure(&mut self, figures: PackedFloat64Array) {
        crate::calls::hit("GSSimBarrelSmoke.configure");
        self.guns = figures
            .as_slice()
            .as_chunks::<FIGURES>()
            .0
            .iter()
            .map(|f| Gun {
                heat: f[0],
                cooling: f[1],
                smokes_at: f[2],
                smoke: f[3],
                puff: f[4],
            })
            .collect();
    }

    /// The meshes the view model's smoke and the world's are written to: 3D, with colours.
    #[func]
    fn bind(&mut self, view: Gd<MultiMesh>, world: Gd<MultiMesh>) {
        crate::calls::hit("GSSimBarrelSmoke.bind");
        self.view = Some(view);
        self.world = Some(world);
    }

    /// The meshes the red-hot barrels of the view model and the world are written to: 3D, with colours, drawn added.
    #[func]
    fn bind_glow(&mut self, view: Gd<MultiMesh>, world: Gd<MultiMesh>) {
        crate::calls::hit("GSSimBarrelSmoke.bind_glow");
        self.glow_view = Some(view);
        self.glow_world = Some(world);
    }

    /// A multiplier on all of it (0 draws none), the most puffs alive (0 for no limit) and the wind in m/s.
    #[func]
    pub(crate) fn tune(&mut self, amount: f64, limit: i64, wind: Vector3) {
        crate::calls::hit("GSSimBarrelSmoke.tune");
        self.set = Settings {
            amount: amount.max(0.0),
            limit: usize::try_from(limit).unwrap_or(0),
        };
        self.wind = v3(wind);
    }

    /// A shot of gun [param gun] from [param muzzle], looking down -Z. [param node] is the gun's model, which the barrel
    /// is remembered by and its smoke follows; with none only the shot's puff is left. [param seated] is false when
    /// [param muzzle] is not where the model's own is, as through a scope.
    #[func]
    pub(crate) fn fired(
        &mut self,
        node: Option<Gd<Node3D>>,
        muzzle: Transform3D,
        gun: i64,
        view: bool,
        size: f64,
        seated: bool,
    ) {
        crate::calls::hit("GSSimBarrelSmoke.fired");
        let Some(&figures) = usize::try_from(gun).ok().and_then(|i| self.guns.get(i)) else {
            return;
        };
        let shot = Shot {
            key: node.as_ref().map_or(0, |n| n.instance_id().to_i64()),
            muzzle: v3(muzzle.origin),
            forward: v3(ahead(&muzzle)),
            view,
            size: size as f32,
        };
        let Some(node) = node else {
            self.barrels.puff(shot, figures.puff * self.set.amount);
            return;
        };
        if seated && node.is_inside_tree() {
            let seat = node.get_global_transform().affine_inverse() * muzzle;
            self.seats.insert(shot.key, seat);
        }
        self.barrels.fired(shot, figures, self.set);
    }

    /// Steps it all by [param delta] and draws it for [param camera]. Returns 0 once nothing smokes and every barrel is
    /// cold: no call is owed until the next shot.
    #[func]
    pub(crate) fn frame(&mut self, delta: f64, camera: Option<Gd<Camera3D>>) -> i64 {
        crate::calls::hit("GSSimBarrelSmoke.frame");
        let seats = &self.seats;
        let left = self
            .barrels
            .step(delta, self.wind, self.set, |key| pose(seats, key));
        let barrels = &self.barrels;
        self.seats.retain(|key, _| barrels.heat(*key).is_some());
        if let Some(camera) = camera {
            let at = camera.get_camera_transform();
            let eye = Eye {
                pos: v3(at.origin),
                right: v3(at.basis.col_a()),
                up: v3(at.basis.col_b()),
                back: v3(at.basis.col_c()),
            };
            for (view, mesh) in [(true, &mut self.view), (false, &mut self.world)] {
                if let Some(mesh) = mesh {
                    self.barrels.draw(view, &eye, &mut self.rows);
                    write(mesh, &mut self.rows);
                }
            }
            let seats = &self.seats;
            for (view, mesh) in [(true, &mut self.glow_view), (false, &mut self.glow_world)] {
                if let Some(mesh) = mesh {
                    let at = |key| pose(seats, key);
                    self.barrels.glow(view, &eye, at, &mut self.rows);
                    write(mesh, &mut self.rows);
                }
            }
        }
        left as i64
    }

    /// The heat of [param node]'s barrel, 0 to 1, below zero while it smokes; 0 when it is cold.
    #[func]
    fn heat(&self, node: Gd<Node3D>) -> f64 {
        crate::calls::hit("GSSimBarrelSmoke.heat");
        match self.barrels.heat(node.instance_id().to_i64()) {
            Some((heat, true)) => -heat,
            Some((heat, false)) => heat,
            None => 0.0,
        }
    }

    /// Puffs alive on the view model's layer, or in the world.
    #[func]
    fn count(&self, view: bool) -> i64 {
        crate::calls::hit("GSSimBarrelSmoke.count");
        self.barrels.count(view) as i64
    }

    /// Forgets every barrel and puff, as on a map change.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimBarrelSmoke.clear");
        self.barrels.clear();
        self.seats.clear();
        let meshes = [
            &mut self.view,
            &mut self.world,
            &mut self.glow_view,
            &mut self.glow_world,
        ];
        for mesh in meshes.into_iter().flatten() {
            mesh.set_visible_instance_count(0);
        }
    }
}

/// Where the muzzle of the gun model `key` is and which way it looks, while it is drawn.
fn pose(seats: &HashMap<i64, Transform3D>, key: i64) -> Option<(Vec3, Vec3)> {
    let node = Gd::<Node3D>::try_from_instance_id(InstanceId::try_from_i64(key)?).ok()?;
    if !node.is_inside_tree() || !node.is_visible_in_tree() {
        return None;
    }
    let at = node.get_global_transform() * *seats.get(&key)?;
    Some((v3(at.origin), v3(ahead(&at))))
}

fn ahead(at: &Transform3D) -> Vector3 {
    (-at.basis.col_c()).normalized_or_zero()
}

/// `rows` into `mesh`, which only grows: the rest of its rows are blank and not drawn.
fn write(mesh: &mut Gd<MultiMesh>, rows: &mut Vec<f32>) {
    let count = rows.len() / STRIDE;
    if count > 0 {
        let mut room = mesh.get_instance_count().max(0) as usize;
        if count > room {
            room = count.next_power_of_two().max(32);
            mesh.set_instance_count(room as i32);
        }
        rows.resize(room * STRIDE, 0.0);
        mesh.set_buffer(&PackedFloat32Array::from(rows.as_slice()));
    }
    if mesh.get_visible_instance_count() != count as i32 {
        mesh.set_visible_instance_count(count as i32);
    }
}
