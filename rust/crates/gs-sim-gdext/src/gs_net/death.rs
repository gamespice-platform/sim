//! GSPlayerDeath's optional trailing reaction in the player and zombie wires.
use crate::game_frame::{num, obj};
use crate::net_bits::stream::write_text;
use crate::net_glue::whole as int;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;

pub(crate) fn write_death(w: &mut Writer, death: &Obj) {
    write_text(w, &death.get("reaction").stringify().to_string(), 24);
    w.write_varint(int(death, "roll_seed"));
    w.write_varint((num(death, "damage").round() as i64).clamp(0, 10000));
    let dir = death
        .get("direction")
        .try_to::<Vector3>()
        .unwrap_or_default();
    let has_dir = dir.length_squared() > 0.0001;
    w.write_bits(i64::from(has_dir), 1);
    if has_dir {
        w.write_direction([dir.x, dir.y, dir.z], 10);
    }
    w.write_bits(i64::from(death.get("headshot").booleanize()), 1);
}

pub(crate) fn read_death(bridge: &Obj, r: &mut Reader) -> Variant {
    read_death_with(obj(bridge, "Death"), r)
}

/// The reaction, made with `factory`, the GSPlayerDeath script.
pub(crate) fn read_death_with(factory: Option<Obj>, r: &mut Reader) -> Variant {
    let reaction = PackedByteArray::from(r.read_bytes(24)).get_string_from_utf8();
    let seed = r.read_varint();
    let damage = r.read_varint() as f64;
    let dir = if r.read_bits(1) != 0 {
        let [x, y, z] = r.read_direction(10);
        Vector3::new(x, y, z)
    } else {
        Vector3::ZERO
    };
    let headshot = r.read_bits(1) != 0;
    let Some(mut factory) = factory else {
        return Variant::nil();
    };
    let Ok(mut death) = factory.call("new", &[]).try_to::<Obj>() else {
        return Variant::nil();
    };
    if !reaction.is_empty() {
        death.set("reaction", &StringName::from(&reaction).to_variant());
    }
    death.set("roll_seed", &seed.to_variant());
    death.set("damage", &damage.to_variant());
    death.set("direction", &dir.to_variant());
    death.set("headshot", &headshot.to_variant());
    death.to_variant()
}
