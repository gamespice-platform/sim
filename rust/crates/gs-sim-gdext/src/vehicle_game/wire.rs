//! The authoritative pad list and the client mirror list on the same MORE envelope.
//! Entity construction waits for a new pad revision, map or a signon.

use super::object;
use crate::net_bits::stream::{GSSimNetReader, write_text};
use crate::net_glue::{flag, len, whole};
use crate::stock::Stock;
use godot::classes::ResourceLoader;
use godot::prelude::*;
use gs_sim_snapshot::Writer;

type Obj = Gd<Object>;
static SIDE: Stock = Stock::new(
    "fc_net_vehicles.gd",
    &["watch", "apply", "signon", "mirrored"],
);
static CATALOGUE: Stock = Stock::new("gs_vehicle_catalogue.gd", &["get_vehicle"]);
const PROVIDERS: &str = "res://addons/gs_vehicle/core/gs_vehicle_providers.gd";

fn definition(catalogue: &Obj, id: StringName) -> Option<Obj> {
    if CATALOGUE.extends(catalogue) && CATALOGUE.own(catalogue) == 0 {
        let table = catalogue.get("_by_id");
        if len(&table) == len(&catalogue.get("vehicles")) {
            return table.call("get", &[id.to_variant()]).try_to().ok();
        }
    }
    catalogue
        .clone()
        .call("get_vehicle", &[id.to_variant()])
        .try_to()
        .ok()
}

pub(crate) fn tell(side: Obj, peer: i64, body: PackedByteArray) {
    let Some(mut bridge) = object(&side, "bridge") else {
        return;
    };
    #[cfg(all(feature = "present", feature = "motor"))]
    crate::fatal_contact::send::event(&mut bridge, peer, 31, body);
    #[cfg(not(all(feature = "present", feature = "motor")))]
    bridge.call(
        "_send_event",
        &[peer.to_variant(), 31.to_variant(), body.to_variant()],
    );
}

fn watch_stock(mut side: Obj) {
    let Some(game) = object(&side, "bridge").and_then(|bridge| object(&bridge, "game")) else {
        return;
    };
    let vehicles = object(&game, "vehicles");
    let pads = vehicles
        .as_ref()
        .and_then(|vehicles| object(vehicles, "pads"))
        .filter(|_| flag(&game, "vehicles_on"));
    let map = object(&game, "map").map_or_else(StringName::default, |map| {
        map.get("id").try_to().unwrap_or_default()
    });
    let on = pads.is_some();
    let id = pads.as_ref().map_or(0, |pads| pads.instance_id().to_i64());
    let revision = pads
        .as_ref()
        .map_or_else(Variant::nil, |pads| pads.get("revision"));
    if on == flag(&side, "_on")
        && id == whole(&side, "_pads_id")
        && side.get("_map_id") == map.to_variant()
        && side.get("_revision") == revision
    {
        return;
    }
    side.set("_on", &on.to_variant());
    side.set("_pads_id", &id.to_variant());
    side.set("_map_id", &map.to_variant());
    side.set("_revision", &revision);
    side.call("release", &[]);
    let mut rows = Vec::new();
    if let Some(mut pads) = pads
        && let Some(catalogue) = vehicles.as_ref().and_then(|v| object(v, "catalogue"))
    {
        let listed = if SIDE.own(&side) & 8 != 0 {
            side.call("mirrored", &[pads.to_variant()])
        } else {
            let listed = pads.call("pads", &[]);
            if pads.has_method("strays") {
                listed.call("append_array", &[pads.call("strays", &[])]);
            }
            listed
        };
        if let Ok(listed) = listed.try_to::<AnyArray>() {
            for row in listed.iter_shared() {
                let Ok(pad) = row.try_to::<VarDictionary>() else {
                    continue;
                };
                let Some(def) = definition(
                    &catalogue,
                    StringName::from(&pad.get("vehicle").unwrap_or_default().stringify()),
                ) else {
                    continue;
                };
                let Ok(mut net) = side
                    .call(
                        "_entity",
                        &[def.to_variant(), Variant::nil(), 0.to_variant()],
                    )
                    .try_to::<Obj>()
                else {
                    continue;
                };
                net.set("pads", &pads.to_variant());
                net.set(
                    "pad_id",
                    &pad.get("id").unwrap_or_default().stringify().to_variant(),
                );
                net.set("owner_node", &vehicles.to_variant());
                let net_id =
                    object(&net, "identity").map_or(0, |identity| whole(&identity, "net_id"));
                let mounts = object(&net, "mounts").map_or(0, |mounts| len(&mounts.get("_ids")));
                rows.push((
                    net_id,
                    def.get("id").stringify(),
                    len(&def.get("seats")),
                    mounts,
                ));
            }
        }
    }
    let mut writer = Writer::new();
    writer.write_varint(3);
    write_text(&mut writer, &map.to_string(), 1024);
    writer.write_varint(rows.len() as i64);
    for (net_id, kind, _, _) in &rows {
        writer.write_varint(*net_id);
        write_text(&mut writer, &kind.to_string(), 1024);
    }
    for (_, _, seats, mounts) in rows {
        writer.write_varint(seats);
        writer.write_varint(mounts);
    }
    let body = PackedByteArray::from(writer.bytes);
    side.set("_body", &body.to_variant());
    tell(side, 0, body);
}

pub(crate) fn watch(mut side: Obj) {
    if !SIDE.extends(&side) || SIDE.own(&side) & 1 != 0 {
        side.call("watch", &[]);
    } else {
        watch_stock(side);
    }
}

fn report(side: &Obj, context: &str, name: &str, value: Variant) {
    if let Some(mut log) = object(side, "_vehicle_log") {
        let mut detail = VarDictionary::new();
        detail.set(name, &value);
        log.call("error", vslice!["vehicle", context, detail]);
    }
}

fn apply_stock(mut side: Obj, mut reader: Gd<GSSimNetReader>) {
    let Some(mut game) = object(&side, "bridge").and_then(|bridge| object(&bridge, "game")) else {
        return;
    };
    let count = reader.bind_mut().cursor(|r| {
        r.read_bytes(1024);
        r.read_varint()
    });
    if reader.bind().exhausted || !(0..=4096).contains(&count) {
        return;
    }
    side.call("release", &[]);
    if (count > 0) != flag(&game, "vehicles_on") {
        game.set("vehicles_on", &(count > 0).to_variant());
        game.call("sync_vehicles", &[]);
    }
    if count == 0 {
        return;
    }
    let loader = ResourceLoader::singleton();
    let Some(mut vehicles) = object(&game, "vehicles").filter(|_| loader.clone().exists(PROVIDERS))
    else {
        report(
            &side,
            "the server has vehicles and this build cannot show them",
            "count",
            count.to_variant(),
        );
        return;
    };
    if object(&vehicles, "catalogue").is_none()
        && let Some(mut providers) = loader.clone().load(PROVIDERS)
    {
        vehicles.set("catalogue", &providers.call("catalogue", &[]));
    }
    let Some(catalogue) = object(&vehicles, "catalogue") else {
        return;
    };
    let rows = reader.bind_mut().cursor(|r| {
        let mut rows = Vec::new();
        for _ in 0..count {
            let net_id = r.read_varint();
            let name = PackedByteArray::from(r.read_bytes(1024)).get_string_from_utf8();
            rows.push((net_id, StringName::from(&name), 0, 0));
        }
        for row in &mut rows {
            row.2 = r.read_varint();
            row.3 = r.read_varint();
        }
        rows
    });
    let sized = !reader.bind().exhausted;
    for (id, name, seats, mounts) in rows {
        if let Some(def) = definition(&catalogue, name.clone()) {
            let mirror = side.call("_mirror_node", &[def.to_variant()]);
            side.call("_entity", &[def.to_variant(), mirror, id.to_variant()]);
            continue;
        }
        report(
            &side,
            "the server has a vehicle this build does not",
            "id",
            name.to_variant(),
        );
        if sized && (0..=63).contains(&seats) && (0..=63).contains(&mounts) {
            let stand = side.call(
                "stand_in",
                &[name.to_variant(), seats.to_variant(), mounts.to_variant()],
            );
            side.call("_entity", &[stand, Variant::nil(), id.to_variant()]);
        }
    }
}

pub(crate) fn apply(side: Obj, reader: Gd<GSSimNetReader>) -> bool {
    if !SIDE.extends(&side) || SIDE.own(&side) & 2 != 0 {
        return false;
    }
    apply_stock(side, reader);
    true
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimVehicleTransport {}

#[godot_api]
impl GSSimVehicleTransport {
    #[func(gd_self)]
    fn _draw(this: Gd<Self>, from: Obj) {
        super::GSSimVehicleWire::mirror(from, this.upcast());
    }

    #[func(gd_self)]
    fn watch(this: Gd<Self>) {
        watch_stock(this.upcast());
    }

    #[func(gd_self)]
    fn apply(this: Gd<Self>, reader: Gd<GSSimNetReader>) {
        apply_stock(this.upcast(), reader);
    }

    #[func(gd_self)]
    fn signon(this: Gd<Self>, peer_id: i64) {
        let side = this.upcast::<Object>();
        if let Ok(body) = side.get("_body").try_to::<PackedByteArray>()
            && !body.is_empty()
        {
            tell(side, peer_id, body);
        }
    }
}
