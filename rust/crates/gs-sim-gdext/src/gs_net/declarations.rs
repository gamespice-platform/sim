//! Stock entity layouts are declared once, in their original wire order, when the registry
//! binds a behaviour. Each row is a GSNetVar so custom codecs and the prediction tables see
//! the same metadata as the snapshot writer.
use super::behaviour::replicate;
mod players;
use super::codec_state::GSSimNetBehaviourNode;
use crate::game_frame::obj;
use crate::net_glue::{at, int, len, prop};
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;
static PLAYER: Stock = Stock::new(
    "fc_player_net.gd",
    &[
        "_net_apply_input",
        "_net_simulate",
        "_assign_state_groups",
        "_register_movement_vars",
        "_register_combat_vars",
    ],
);
static TOYS: [Stock; 10] = [
    Stock::new("fc_toy_net.gd", &[]),
    Stock::new("gs_game_toy_net.gd", &[]),
    Stock::new("dr_toy_net.gd", &["_setup_mirror"]),
    Stock::new("mm_toy_net.gd", &[]),
    Stock::new("ph_toy_net.gd", &[]),
    Stock::new("playlot_toy_net.gd", &[]),
    Stock::new("zz_toy_net.gd", &[]),
    Stock::new("dd_toy_net.gd", &[]),
    Stock::new("sc_toy_net.gd", &[]),
    Stock::new("wo_toy_net.gd", &[]),
];
static NPCS: [Stock; 2] = [
    Stock::new("zz_npc_net.gd", &[]),
    Stock::new("airdrift_npc_net.gd", &[]),
];
static PROPS: [Stock; 6] = [
    Stock::new("playlot_npc_net.gd", &["_setup_mirror"]),
    Stock::new("playlot_prop_net.gd", &["_setup_mirror"]),
    Stock::new("sc_prop_net.gd", &["_setup_mirror"]),
    Stock::new("sc_platform_net.gd", &[]),
    Stock::new("wo_prop_net.gd", &[]),
    Stock::new("bfh_prop_net.gd", &["_setup_mirror"]),
];
static VEHICLES: [Stock; 5] = [
    Stock::new("dd_truck_net.gd", &[]),
    Stock::new("dd_body_net.gd", &[]),
    Stock::new("playlot_vehicle_net.gd", &["_setup_mirror"]),
    Stock::new("sc_copter_net.gd", &["_setup_mirror"]),
    Stock::new("bfh_bus_net.gd", &["_setup_mirror"]),
];
static NPC: Stock = Stock::new("fc_npc_net.gd", &[]);
static VEHICLE: Stock = Stock::new("fc_vehicle_net.gd", &["_declare"]);

struct Layout<'a> {
    net: &'a mut Obj,
    types: VarDictionary,
    groups: PackedByteArray,
}
impl<'a> Layout<'a> {
    fn new(net: &'a mut Obj) -> Self {
        let types = net.get("_field_types").try_to().unwrap_or_default();
        Self {
            net,
            types,
            groups: PackedByteArray::new(),
        }
    }
    #[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
    fn field(
        &mut self,
        name: StringName,
        kind: &str,
        bits: i64,
        interpolated: bool,
        owner: bool,
        server: bool,
        group: u8,
    ) -> Option<Obj> {
        let number = self.types.get(kind)?.to::<i64>();
        let mut decl = replicate(self.net, name, number).try_to::<Obj>().ok()?;
        if bits > 0 {
            decl.set("bit_width", &bits.clamp(1, 64).to_variant());
        }
        if interpolated {
            decl.set("interpolate", &true.to_variant());
        }
        if owner {
            decl.set("audience", &1.to_variant());
        }
        if server {
            decl.set("client_predicts", &false.to_variant());
        }
        self.groups.push(group);
        Some(decl)
    }
    fn rows(&mut self, source: &str, method: &str, group: u8, rewind: bool) {
        let Some(mut script) = obj(self.net, source) else {
            return;
        };
        let rows = if method == "fire_mode_specs" {
            script.call(method, &[false.to_variant()])
        } else {
            script.call(method, &[])
        };
        for i in 0..len(&rows) {
            let spec = at(&rows, i);
            let property = prop(&spec, "property").to::<StringName>();
            let kind = prop(&spec, "type").stringify().to_string();
            let name = property.to_string();
            let bits = int(&prop(&spec, "bits"));
            let owner = rewind || prop(&spec, "owner_only").booleanize();
            let server = matches!(
                name.as_str(),
                "net_fire_seq" | "net_fire_kind" | "net_charge"
            );
            let interpolated = prop(&spec, "interpolated").booleanize();
            if let Some(mut decl) =
                self.field(property, &kind, bits, interpolated, owner, server, group)
            {
                if name == "net_crouch" {
                    decl.set("min_value", &0.0.to_variant());
                    decl.set("max_value", &1.0.to_variant());
                }
                if matches!(name.as_str(), "net_velocity" | "net_yaw" | "net_pitch") {
                    self.net.set(
                        &StringName::from(&format!("_{}_var", &name[4..])),
                        &decl.to_variant(),
                    );
                }
            }
        }
    }
    fn player(&mut self) {
        let hooks = PLAYER.own(self.net);
        if hooks & 3 == 0 {
            let net_work = self.net.get("_work");
            self.net.set("net_work", &net_work);
        } else {
            self.net.set("net_work", &Variant::nil());
        }
        if hooks & 8 != 0 {
            self.net.call("_register_movement_vars", &[]);
        } else {
            self.rows("_fps_specs", "state_specs", 0, false);
            self.rows("_fps_specs", "rewind_specs2", 0, true);
        }
        if hooks & 16 != 0 {
            self.net.call("_register_combat_vars", &[]);
        } else {
            self.rows("_combat_specs", "specs", 1, false);
            self.rows("_pack_specs", "all_specs", 2, false);
            self.rows("_pack_specs", "charge_specs", 2, false);
            self.rows("_weapon_specs", "fire_mode_specs", 2, false);
            self.rows("_weapon_specs", "fitting_specs", 2, false);
        }
        if let Some(mut exact) = self.field(
            "net_exact".into(),
            "PACKED_FLOAT32",
            0,
            false,
            true,
            false,
            0,
        ) {
            exact.set("length", &self.net.get("_exact_floats"));
        }
        for (name, kind, bits, owner, server, group) in [
            ("net_blind", "BOOL", 0, true, false, 3),
            ("net_challenge", "UINT", 7, true, false, 3),
            ("net_challenge_value", "UINT", 16, true, true, 3),
            ("net_beacon", "BOOL", 0, false, false, 3),
            ("net_flashlight", "BOOL", 0, false, false, 3),
            ("net_protected", "BOOL", 0, false, false, 3),
            ("net_invulnerable", "BOOL", 0, false, false, 3),
            ("net_weapon", "UINT", 8, false, false, 2),
            ("net_carry", "UINT", 63, true, false, 2),
            ("net_app_points_on", "BOOL", 0, true, true, 3),
            ("net_app_points", "VARINT", 0, true, true, 3),
            ("net_carry_hi", "UINT", 63, true, false, 2),
            ("net_chute", "BOOL", 0, true, true, 3),
            ("net_aiming", "BOOL", 0, false, false, 3),
        ] {
            self.field(name.into(), kind, bits, false, owner, server, group);
        }
        if hooks & 4 != 0 {
            self.net.call("_assign_state_groups", &[]);
        } else if len(&self.net.get("net_vars")) == self.groups.len() as i64 {
            self.net.set("state_groups", &self.groups.to_variant());
        }
    }
    fn mirror(&mut self, stock: &str, shape: &str) {
        crate::body_mirror::GSSimBodyMirror::new_gd().bind().bind(
            self.net.clone(),
            stock.into(),
            shape.into(),
        );
    }
    fn body_field(
        &mut self,
        name: &str,
        kind: i64,
        bits: i64,
        interpolated: bool,
        range: Option<(f64, f64)>,
        server: bool,
    ) {
        let Ok(mut row) = replicate(self.net, name.into(), kind).try_to::<Obj>() else {
            return;
        };
        if bits > 0 {
            row.set("bit_width", &bits.to_variant());
        }
        if interpolated {
            row.set("interpolate", &true.to_variant());
        }
        if server {
            row.set("client_predicts", &false.to_variant());
        }
        if let Some((min, max)) = range {
            row.set("min_value", &min.to_variant());
            row.set("max_value", &max.to_variant());
        }
    }
    fn pose(&mut self, server: bool) {
        self.body_field("net_position", 6, 0, true, None, server);
        self.body_field("net_rotation", 10, 9, true, None, server);
    }
    fn toy(&mut self, stock: &Stock) {
        if stock.own(self.net) & 1 != 0 {
            self.net.call("_setup_mirror", &[]);
        } else {
            self.mirror(stock.file(), "toy");
        }
        let server = stock.file() == "dd_toy_net.gd";
        self.pose(server);
        self.body_field("net_on", 0, 0, false, None, server);
        self.body_field("net_count", 1, 8, false, None, server);
    }
    fn npc(&mut self, stock: &Stock) {
        let zz = stock.file() == "zz_npc_net.gd";
        self.mirror(stock.file(), if zz { "zz_npc" } else { "npc" });
        for name in ["net_x", "net_y", "net_z"] {
            self.body_field(name, 4, 0, true, None, false);
        }
        self.body_field("net_yaw", 1, 9, true, None, false);
        self.body_field("net_health", 1, 7, false, None, false);
        self.body_field("net_state", 1, 4, false, None, false);
        if zz {
            self.body_field("net_limbs", 1, 8, false, None, false);
            for name in ["net_anim", "net_flags", "net_hit"] {
                self.body_field(name, 1, 5, false, None, false);
            }
        }
    }
    fn prop(&mut self, stock: &Stock) {
        let file = stock.file();
        let shape = match file {
            "playlot_prop_net.gd" => "playlot_prop",
            "playlot_npc_net.gd" => "playlot_npc",
            "sc_platform_net.gd" => "platform",
            _ => "prop",
        };
        if stock.own(self.net) & 1 != 0 {
            self.net
                .call("_setup_mirror", vslice![StringName::from(shape), file]);
        } else {
            self.mirror(file, shape);
        }
        if shape == "platform" {
            for name in ["net_lean_x", "net_lean_y"] {
                self.body_field(name, 5, 11, true, Some((-0.5, 0.5)), false);
            }
            self.body_field("net_sink", 5, 14, true, Some((-64., 4.)), false);
            self.body_field("net_state", 1, 2, false, None, false);
            return;
        }
        self.pose(false);
        if shape == "prop" {
            return;
        }
        self.body_field("net_frozen", 0, 0, false, None, false);
        self.body_field("net_scale", 5, 10, false, Some((0.25, 4.)), false);
        self.body_field("net_tint", 1, 32, false, None, false);
        for slot in ["net_rope", "net_rope1", "net_rope2"] {
            self.body_field(&format!("{slot}_peer"), 2, 32, false, None, false);
            self.body_field(&format!("{slot}_a"), 8, 12, false, Some((-16., 16.)), false);
            self.body_field(&format!("{slot}_b"), 6, 0, false, None, false);
            self.body_field(
                &format!("{slot}_length"),
                5,
                10,
                false,
                Some((0., 64.)),
                false,
            );
        }
        if shape == "playlot_npc" {
            self.body_field("net_weapon", 12, 0, false, None, false);
            self.body_field("net_fire_seq", 1, 4, false, None, false);
            self.body_field("net_fire_kind", 1, 3, false, None, false);
            self.body_field("net_reloading", 0, 1, false, None, false);
            self.body_field("net_switching", 0, 1, false, None, false);
        }
    }
    fn transport(&mut self, stock: &Stock) {
        let file = stock.file();
        let shape = match file {
            "dd_truck_net.gd" => "truck",
            "dd_body_net.gd" => "body",
            "playlot_vehicle_net.gd" => "wheeled",
            "bfh_bus_net.gd" => "bus",
            _ => "vehicle",
        };
        if stock.own(self.net) & 1 != 0 {
            self.net
                .call("_setup_mirror", vslice![StringName::from(shape), file]);
        } else {
            self.mirror(file, shape);
        }
        if matches!(shape, "truck" | "body") {
            self.body_field("net_position", 6, 0, true, None, true);
            self.body_field("net_rotation", 10, 10, true, None, true);
            if shape == "truck" {
                self.body_field("net_steering", 2, 8, false, None, true);
                self.body_field("net_speed", 2, 10, false, None, true);
            }
            return;
        }
        for name in ["net_x", "net_y", "net_z"] {
            self.body_field(name, 4, 0, true, None, false);
        }
        self.body_field("net_orientation", 10, 0, true, None, false);
        self.body_field("net_speed", 1, 12, true, None, false);
        self.body_field("net_steering", 2, 8, true, None, false);
        self.body_field("net_health", 1, 7, false, None, false);
        self.body_field("net_occupancy", 1, 16, false, None, false);
    }
    fn vehicle_field(&mut self, name: StringName, kind: &str, bits: i64, interpolated: bool) {
        if VEHICLE.own(self.net) != 0 {
            let spec =
                vdict! {"property"=>&name,"type"=>kind,"bits"=>bits,"interpolated"=>interpolated};
            self.net.call("_declare", &[spec.to_variant()]);
            return;
        }
        let start = match kind {
            "BOOL" => false.to_variant(),
            "FLOAT" => 0.0.to_variant(),
            "VECTOR3_POSITION" => Vector3::ZERO.to_variant(),
            "QUATERNION" => Quaternion::IDENTITY.to_variant(),
            _ => 0.to_variant(),
        };
        self.net
            .get("values")
            .call("set", &[name.to_variant(), start]);
        self.field(name, kind, bits, interpolated, false, false, 0);
    }
    fn vehicle(&mut self) {
        self.vehicle_field("net_present".into(), "BOOL", 0, false);
        let sync_now = self.net.get("_sync_type");
        self.net.set("_sync", &sync_now);
        self.vehicle_field("net_position".into(), "VECTOR3_POSITION", 0, true);
        for source in ["_sync", "mounts"] {
            let Some(mut sync) = obj(self.net, source) else {
                continue;
            };
            let rows = sync.call("specs", &[]);
            for i in 0..len(&rows) {
                let row = at(&rows, i);
                let name = prop(&row, "property").to::<StringName>();
                if source == "_sync"
                    && matches!(name.to_string().as_str(), "net_x" | "net_y" | "net_z")
                {
                    continue;
                }
                self.vehicle_field(
                    name,
                    &prop(&row, "type").stringify().to_string(),
                    int(&prop(&row, "bits")),
                    prop(&row, "interpolated").booleanize(),
                );
            }
        }
        let count = obj(self.net, "vehicle")
            .and_then(|vehicle| obj(&vehicle, "def"))
            .map_or(0, |def| len(&def.get("seats")));
        let riders = self.net.get("riders");
        for i in 0..count {
            let name = StringName::from(&format!("net_rider_{i}"));
            riders.call("append", &[name.to_variant()]);
            self.vehicle_field(name, "UINT", 32, false);
        }
        let mut seen = PackedInt64Array::new();
        seen.resize(len(&riders) as usize);
        self.net.set("seen", &seen.to_variant());
        self.vehicle_field("net_horn".into(), "UINT", 8, false);
    }
}
pub(super) fn register(behaviour: &mut Obj) {
    if players::register(behaviour) {
        return;
    }
    if PLAYER.extends(behaviour) {
        Layout::new(behaviour).player();
    } else if let Some(stock) = TOYS.iter().find(|s| s.extends(behaviour)) {
        Layout::new(behaviour).toy(stock);
    } else if let Some(stock) = NPCS.iter().find(|s| s.extends(behaviour)) {
        Layout::new(behaviour).npc(stock);
    } else if let Some(stock) = VEHICLES.iter().find(|s| s.extends(behaviour)) {
        Layout::new(behaviour).transport(stock);
    } else if let Some(stock) = PROPS.iter().find(|s| s.extends(behaviour)) {
        Layout::new(behaviour).prop(stock);
    } else if NPC.extends(behaviour) {
        let mut layout = Layout::new(behaviour);
        layout.mirror("fc_npc_net.gd", "npc");
        layout.rows("_npc_specs", "specs", 0, false);
    } else if VEHICLE.extends(behaviour) {
        Layout::new(behaviour).vehicle();
    }
}

#[godot_api(secondary)]
impl GSSimNetBehaviourNode {
    #[func]
    fn pull_list(nets: godot::builtin::AnyArray) {
        crate::body_mirror::GSSimBodyMirror::new_gd()
            .bind()
            .pull_list(nets);
    }
    #[func(gd_self)]
    fn replicated_position(this: Gd<Self>) -> Vector3 {
        let net = this.upcast::<Object>();
        if VEHICLES[3].extends(&net) || VEHICLES[4].extends(&net) {
            return Vector3::new(
                net.get("net_x").to::<f64>() as f32,
                net.get("net_y").to::<f64>() as f32,
                net.get("net_z").to::<f64>() as f32,
            );
        }
        net.get("net_position").to()
    }
    #[func(gd_self)]
    fn _drawable(this: Gd<Self>) -> bool {
        obj(&this.upcast(), "prop")
            .and_then(|prop| prop.try_cast::<godot::classes::Node3D>().ok())
            .is_some_and(|prop| prop.is_inside_tree())
    }
    #[func(gd_self)]
    fn _on_weapon_state(this: Gd<Self>) {
        crate::body_mirror::playlot_prop::weapon_state(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _draw(this: Gd<Self>) {
        crate::body_mirror::GSSimBodyMirror::new_gd()
            .bind()
            .draw(this.upcast());
    }
    #[func(gd_self)]
    fn _register_net_vars(this: Gd<Self>) {
        register(&mut this.upcast());
    }
}
