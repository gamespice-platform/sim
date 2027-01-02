//! Vehicle lock acquisition, guidance handoff and the mine and flare messages.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::builtin::AnyArray;
use godot::classes::{Control, Engine, IControl, Node3D, Time};
use godot::prelude::*;
use gs_sim_snapshot::Writer;

use super::{as_object, float, int, object, path};
use crate::flights::GSSimFlights;
use crate::net_bits::stream::GSSimNetReader;
use crate::seeker::GSSimSeeker;

const EXTENT: f64 = 4096.0;
const HOMING: i64 = 7;
const MINE_BLOWN: i64 = 8;
const FLARE: i64 = 9;
const LOCK_REQUEST: i64 = 9;

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcGadgets {}

fn flights(owner: &Gd<Object>) -> Option<Gd<GSSimFlights>> {
    owner.get("_native").try_to().ok()
}

fn hold(owner: &Gd<Object>, id: i64, instance: i64) {
    let Some(mut rows) = flights(owner) else {
        return;
    };
    let mark = if instance > 0 {
        path(owner, &["game", "vehicles"])
            .and_then(|mut vehicles| super::fleet::find(&mut vehicles, &instance.to_variant()))
            .and_then(|vehicle| object(&vehicle, "node"))
            .and_then(|node| node.try_cast::<Node3D>().ok())
    } else {
        None
    };
    rows.bind_mut().hold(id, mark);
}

fn flare(owner: &Gd<Object>, at: Vector3) {
    if let (Some(rows), Some(game)) = (
        flights(owner),
        object(owner, "game").and_then(|game| game.try_cast::<Node>().ok()),
    ) {
        rows.bind().flare(game, at, 18.0, 3.0, 25.0);
    }
}

fn mark(mut owner: Gd<Object>, id: i64, instance: i64) {
    if id <= 0 {
        return;
    }
    hold(&owner, id, instance);
    let mut writer = Writer::new();
    writer.write_varint(HOMING);
    writer.write_varint(id);
    writer.write_varint(instance);
    owner.emit_signal("said", &[PackedByteArray::from(writer.bytes).to_variant()]);
}

#[godot_api]
impl GSSimFcGadgets {
    #[func(gd_self)]
    fn _on_launched(this: Gd<Self>, spawn: Gd<Object>) {
        if spawn.get("id").to_string() != "claymore" {
            return;
        }
        let owner = this.upcast::<Object>();
        let Some(game) =
            object(&owner, "game").filter(|game| game.get("is_authority").booleanize())
        else {
            return;
        };
        if let Some(mut rows) = flights(&owner) {
            rows.bind_mut()
                .set_trip_state(super::table(&game).try_to().ok());
        }
    }

    #[func(gd_self)]
    fn _on_detonated(this: Gd<Self>, at: Vector3, spawn: Gd<Object>) {
        let mut owner = this.upcast::<Object>();
        if !object(&owner, "game").is_some_and(|game| game.get("is_authority").booleanize()) {
            return;
        }
        let id = spawn.get("id").to_string();
        let mine = id == "claymore";
        if !mine && id != "illum_round" {
            return;
        }
        let mut writer = Writer::new();
        writer.write_varint(if mine { MINE_BLOWN } else { FLARE });
        writer.write_varint(if mine {
            int(&spawn.get("owner_entity")).max(0)
        } else {
            0
        });
        writer.write_vec3_range([at.x, at.y, at.z], -EXTENT, EXTENT, 24);
        owner.emit_signal("said", &[PackedByteArray::from(writer.bytes).to_variant()]);
        if !mine {
            flare(&owner, at)
        }
    }

    #[func(gd_self)]
    pub(crate) fn asked(this: Gd<Self>, id: i64, mut reader: Gd<GSSimNetReader>) {
        let instance = reader.bind_mut().cursor(|r| r.read_varint()).max(0);
        mark(this.upcast(), id, instance);
    }

    #[func(gd_self)]
    pub(crate) fn receive(
        this: Gd<Self>,
        kind: i64,
        mut reader: Gd<GSSimNetReader>,
        projectiles: Gd<Object>,
    ) {
        let owner = this.upcast::<Object>();
        let id = reader.bind_mut().cursor(|r| r.read_varint());
        if kind == HOMING {
            let instance = reader.bind_mut().cursor(|r| r.read_varint());
            hold(&owner, id, instance);
        } else if kind == MINE_BLOWN || kind == FLARE && flights(&owner).is_some() {
            let [x, y, z] = reader
                .bind_mut()
                .cursor(|r| r.read_vec3_range(-EXTENT, EXTENT, 24));
            let at = Vector3::new(x, y, z);
            if kind == FLARE {
                flare(&owner, at)
            } else {
                blow(projectiles, id, at)
            }
        }
    }
}

fn blow(layer: Gd<Object>, id: i64, at: Vector3) {
    let Ok(live) = layer.get("_live").try_to::<AnyArray>() else {
        return;
    };
    let mut nearest = None;
    let mut best = f32::INFINITY;
    for row in live.iter_shared() {
        let Some(flying) = as_object(&row) else {
            continue;
        };
        let Some(spawn) = object(&flying, "spawn") else {
            continue;
        };
        if spawn.get("id").to_string() != "claymore" || int(&spawn.get("owner_entity")) != id {
            continue;
        }
        let d = super::launch::position(&flying).distance_squared_to(at);
        if d < best {
            best = d;
            nearest = Some(flying)
        }
    }
    if let Some(mut flying) = nearest {
        if let Some(mut rows) =
            object(&flying, "rows").and_then(|r| r.try_cast::<GSSimFlights>().ok())
        {
            rows.bind_mut().set_position(int(&flying.get("row_id")), at);
        } else {
            flying.set("position", &at.to_variant());
        }
        live.to_variant().call("erase", &[flying.to_variant()]);
        super::world::detonate(&layer, &flying, at);
        super::launch::leave(&mut flying);
    }
}

#[cfg(all(feature = "vehicle", feature = "figure"))]
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimFcLockHud {
    base: Base<Control>,
}

#[cfg(all(feature = "vehicle", feature = "figure"))]
#[godot_api]
impl IControl for GSSimFcLockHud {
    fn draw(&mut self) {
        let mut p = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let progress = float(&p.get("_progress")) as f32;
        if progress <= 0. {
            return;
        }
        let locked = int(&p.get("_locked")) != 0;
        let centre = p.get_size() * 0.5;
        let tint = if locked {
            Color::from_rgb(1., 0.25, 0.2)
        } else {
            Color::from_rgb(1., 0.85, 0.3)
        };
        let start = -std::f32::consts::FRAC_PI_2;
        p.draw_arc_ex(
            centre,
            34.,
            start,
            start + std::f32::consts::TAU * progress,
            48,
            tint,
        )
        .width(3.)
        .antialiased(true)
        .done();
        if let Some(font) = p.get_theme_default_font() {
            let words = if locked { "LOCKED" } else { "LOCKING" };
            p.draw_string_ex(&font, centre + Vector2::new(-60., 58.), words)
                .alignment(godot::global::HorizontalAlignment::CENTER)
                .width(120.)
                .font_size(16)
                .modulate(tint)
                .done();
        }
    }
    fn physics_process(&mut self, _delta: f64) {
        let mut hud = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let Some(mut seeker) = hud.get("_seeker").try_to::<Gd<GSSimSeeker>>().ok() else {
            return;
        };
        let game = path(&hud.clone().upcast(), &["client", "game"]);
        let vehicles = game.as_ref().and_then(|game| object(game, "vehicles"));
        let player = path(&hud.clone().upcast(), &["hud", "player"]);
        let weapon = player
            .clone()
            .filter(|p| super::who::living(&mut p.clone()))
            .and_then(|p| object(&p, "arsenal"))
            .and_then(|a| as_object(&crate::held_slot::current_def(&a)))
            .map(|def| def.get("id").to_string());
        let (Some(game), Some(vehicles), Some(player), Some(weapon)) = (
            game,
            vehicles,
            player,
            weapon.filter(|id| matches!(id.as_str(), "javelin" | "stinger")),
        ) else {
            if float(&hud.get("_progress")) > 0.0 || int(&hud.get("_locked")) != 0 {
                seeker.bind_mut().forget(0);
                hud.set("_locked", &0i64.to_variant());
                hud.set("_progress", &0.0f64.to_variant());
                hud.queue_redraw();
            }
            return;
        };
        let Some(camera) = hud.get_viewport().and_then(|v| v.get_camera_3d()) else {
            return;
        };
        let id = int(&player.get("player_id"));
        let marks = crate::fc_vehicles::on_foot::GSSimFcVehicleFoot::marks(
            vehicles,
            game.clone(),
            id,
            weapon == "stinger",
        );
        let need = (1.5 * Engine::singleton().get_physics_ticks_per_second() as f64) as i64;
        let found = seeker.bind_mut().lock(
            0,
            camera.get_global_position(),
            -camera.get_global_basis().col_c(),
            0.9945,
            500.0,
            marks.at(1).to(),
            marks.at(0).to(),
            need,
        );
        let progress = seeker.bind().progress(0, need);
        let now = Time::singleton().get_ticks_msec() as i64;
        let instance = found.max(0);
        if instance != int(&hud.get("_locked"))
            || instance != 0 && now - int(&hud.get("_told_at")) >= 3000
        {
            hud.set("_locked", &instance.to_variant());
            hud.set("_told_at", &now.to_variant());
            if let Some(mut bridge) = path(&hud.clone().upcast(), &["client", "bridge"]) {
                let mut writer = Writer::new();
                writer.write_varint(instance);
                #[cfg(feature = "present")]
                crate::fatal_contact::send::request(
                    &mut bridge,
                    LOCK_REQUEST,
                    PackedByteArray::from(writer.bytes),
                );
            } else if game.get("is_authority").booleanize()
                && let Some(gadgets) = path(&game, &["projectiles", "gadgets"])
            {
                mark(gadgets, id, instance);
            }
        }
        if progress != float(&hud.get("_progress")) {
            hud.set("_progress", &progress.to_variant());
            hud.queue_redraw();
        }
    }
}
