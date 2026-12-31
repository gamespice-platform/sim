//! The effects of a knife's contact, return or pickup.
use super::*;
use crate::gs_combat::direct;
use godot::classes::{BoxMesh, MeshInstance3D, SphereMesh, StandardMaterial3D};

static MANAGER: Stock = Stock::new(
    "gs_combat_manager.gd",
    &["entity_id_of", "_entity_id_of", "health_of"],
);
static ARSENAL: Stock = Stock::new("gs_weapon_arsenal.gd", &["current_slot", "slots"]);

pub(super) fn tell(layer: &mut Obj, knife: &Obj, k: &Names) {
    let motion = knife.get(if int(knife, &k.phase) == FLY {
        &k.velocity
    } else {
        &k.facing
    });
    layer.emit_signal(
        "changed",
        &vslice![
            knife.get(&k.id),
            knife.get(&k.owner),
            knife.get(&k.phase),
            knife.get(&k.victim),
            knife.get(&k.at),
            motion
        ],
    );
}

fn entity(combat: &mut Obj, node: &Obj) -> i64 {
    if !MANAGER.extends(combat) || MANAGER.own(combat) & 3 != 0 {
        return combat.call("entity_id_of", &vslice![node]).to();
    }
    combat
        .get("_owner_ids")
        .to::<VarDictionary>()
        .get(node.instance_id().to_i64())
        .map_or(0, |v| v.to())
}

fn health(combat: &mut Obj, id: i64) -> Option<Obj> {
    if !MANAGER.extends(combat) || MANAGER.own(combat) & 4 != 0 {
        return combat.call("health_of", &vslice![id]).try_to().ok();
    }
    combat
        .get("_healths")
        .to::<VarDictionary>()
        .get(id)?
        .try_to()
        .ok()
}

impl Pass<'_> {
    pub(super) fn kill_stock(&mut self, knife: &mut Obj, hit: &Obj) -> bool {
        let k = self.k;
        let Some(mut combat) = self
            .combat
            .clone()
            .filter(|c| c.get("is_authority").booleanize())
        else {
            return false;
        };
        let Ok(node) = hit.get("entity").try_to::<Obj>() else {
            return false;
        };
        let owner = int(knife, &k.owner);
        let victim = entity(&mut combat, &node);
        if victim == 0 || victim == owner {
            return false;
        }
        let Some(health) = health(&mut combat, victim).filter(|h| h.get("alive").booleanize())
        else {
            return false;
        };
        let kind = direct::kind(&mut combat, "strike".into());
        let Some(mut damage) = direct::make(owner, victim, self.rule("damage", 10000.0), kind)
        else {
            return false;
        };
        let point = vec(hit, &k.point);
        let facing = vec(knife, &k.velocity).normalized();
        damage.set("tick", &self.layer.get("_tick"));
        damage.set("point", &g(point).to_variant());
        damage.set("direction", &g(facing).to_variant());
        damage.set("weapon_id", &self.weapon_id);
        let mut context = VarDictionary::new();
        context.set("why", StringName::from("knife_throw"));
        damage.set("context", &context.to_variant());
        direct::apply(&mut combat, damage.clone());
        let alive = health.get("alive").booleanize();
        if damage.get("refused").booleanize() || (alive && !on(knife, &k.boomerang)) {
            return false;
        }
        put_vec(knife, &k.facing, facing);
        put(knife, &k.phase, STUCK);
        put(knife, &k.victim, victim);
        put_vec(knife, &k.at, point);
        put_vec(knife, &k.velocity, Vec3::ZERO);
        put(knife, &k.glide, false);
        put_vec(knife, &k.turn, Vec3::ZERO);
        if alive
            && self.player_for.is_valid()
            && let Some(player) = player_for(&self.player_for, victim)
            && let Some(feet) = self.feet(&player)
        {
            put(knife, &k.riding, true);
            put_vec(knife, &k.offset, point - feet);
        }
        self.tell(knife);
        true
    }

    pub(super) fn give_back(&mut self, player: &Obj, knife: &Obj) -> bool {
        if self.custom(8) {
            return self
                .layer
                .call(&self.k._give_back, &vslice![player, knife])
                .booleanize();
        }
        let Some(mut arsenal) = field::<Obj>(player, &self.k.arsenal) else {
            return false;
        };
        let result = inventory::give(&mut arsenal, &self.weapon_id.to(), true);
        if !result.get("ok").booleanize() {
            return false;
        }
        let state = knife.get(&self.k.state).to::<VarDictionary>();
        if state.contains_key("fit") {
            inventory::apply_dropped(&mut arsenal, &state)
        }
        true
    }

    pub(super) fn finish_stock(&mut self, knife: &Obj, to: i64, returning: bool) {
        if returning
            && let Some(player) = self.living(to)
            && self.wants(&player)
        {
            self.give_back(&player, knife);
        }
        let k = self.k;
        let mut knife = knife.clone();
        put(&mut knife, &k.phase, GONE);
        put(&mut knife, &k.victim, to);
        self.tell(&knife);
        if self.custom(128) {
            self.layer.call("_drop_view", &vslice![knife]);
        } else {
            drop_view(&mut knife, k)
        }
        self.layer
            .get(&k._knives)
            .to::<VarDictionary>()
            .remove(&knife.get(&k.id));
    }

    pub(super) fn end_bare_stock(&mut self, owner: i64) {
        self.layer
            .get(&self.k._empty_for)
            .to::<VarDictionary>()
            .remove(owner);
        let Some(player) = self.living(owner) else {
            return;
        };
        let Some(mut arsenal) = field::<Obj>(&player, &self.k.arsenal) else {
            return;
        };
        let stock = ARSENAL.extends(&arsenal) && ARSENAL.own(&arsenal) == 0;
        let current = if stock {
            arsenal.get("_current").to::<i64>()
        } else {
            arsenal.call("current_slot", &[]).to()
        };
        if current != 0 {
            return;
        }
        let first = if stock {
            arsenal
                .get("_slots")
                .to::<VarDictionary>()
                .keys_array()
                .iter_shared()
                .map(|v| v.to::<i64>())
                .min()
        } else {
            arsenal
                .call("slots", &[])
                .try_to::<AnyArray>()
                .ok()
                .and_then(|a| a.iter_shared().next())
                .map(|v| v.to())
        };
        if let Some(number) = first {
            inventory::bring_to_hand(&mut arsenal, number)
        }
    }
}

pub(super) fn drop_view(knife: &mut Obj, k: &Names) {
    if let Some(mut holder) = field::<Gd<Node3D>>(knife, &k.holder).filter(Gd::is_instance_valid) {
        holder.queue_free()
    }
    knife.set(&k.holder, &Variant::nil());
    knife.set(&k.part, &Variant::nil());
    put(knife, &k.settled, false);
}

#[godot_api(secondary)]
impl GSSimKnives {
    #[func]
    fn drop_view(&self, mut knife: Obj) {
        drop_view(&mut knife, &self.k)
    }

    #[func(gd_self)]
    fn finish(this: Gd<Self>, layer: Obj, knife: Obj, to: i64, returning: bool) {
        let k = this.bind().k.clone();
        Pass::new(layer, 0.0, &k).finish_stock(&knife, to, returning)
    }
}

pub(super) fn holder(layer: &mut Obj, k: &Names) -> Option<Gd<Node3D>> {
    let look = layer.get("look_of").to::<Callable>();
    let model = if look.is_valid() {
        look.call(&[layer.get(&k.weapon_id)])
            .try_to::<Gd<Node3D>>()
            .ok()
    } else {
        None
    };
    let model = model.unwrap_or_else(|| {
        let mut cube = BoxMesh::new_gd();
        cube.set_size(Vector3::new(0.02, 0.04, 0.3));
        let mut blade = MeshInstance3D::new_alloc();
        blade.set_mesh(&cube);
        blade.upcast()
    });
    let mut holder = Node3D::new_alloc();
    holder.set_name("Knife");
    holder.add_child(&model);
    layer.clone().try_cast::<Node>().ok()?.add_child(&holder);
    if layer.get(&k._model_box).to::<Aabb>().size == Vector3::ZERO {
        let inv = model.get_global_transform().affine_inverse();
        let mut stack = vec![model.upcast::<Node>()];
        let mut size = None;
        while let Some(node) = stack.pop() {
            if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>()
                && mesh.get_mesh().is_some()
            {
                let own = inv * mesh.get_global_transform() * mesh.get_aabb();
                size = Some(size.map_or(own, |old: Aabb| old.merge(own)));
            }
            stack.extend(node.get_children().iter_shared());
        }
        let size = size.unwrap_or_else(|| {
            Aabb::new(
                Vector3::new(-0.01, -0.02, -0.15),
                Vector3::new(0.02, 0.04, 0.3),
            )
        });
        put(layer, &k._model_box, size)
    }
    Some(holder)
}

pub(super) fn wound(layer: &Obj, knife: &mut Obj, holder: &mut Gd<Node3D>, k: &Names) {
    if holder.get_child_count() < 2 {
        let mut mesh = SphereMesh::new_gd();
        mesh.set_radius(0.055);
        mesh.set_height(0.11);
        let mut mat = StandardMaterial3D::new_gd();
        mat.set_albedo(Color::from_rgb(0.32, 0.01, 0.01));
        mat.set_roughness(0.25);
        mesh.set_material(&mat);
        let mut mark = MeshInstance3D::new_alloc();
        mark.set_mesh(&mesh);
        mark.set_scale(Vector3::new(1.0, 1.0, 0.35));
        holder.add_child(&mark);
    }
    if on(knife, &k.bled) {
        return;
    }
    put(knife, &k.bled, true);
    let Ok(mut blood) = layer.get("blood").try_to::<Obj>() else {
        return;
    };
    let at = g(vec(knife, &k.at));
    let facing = g(vec(knife, &k.facing));
    if blood.has_method("splat_behind") {
        blood.call("splat_behind", &vslice![at - facing * 0.5, at, 3.0, 0.8]);
    }
    if blood.has_method("splat_below") {
        blood.call("splat_below", &vslice![at, 3.0, 0.2, 0.7]);
    }
}
