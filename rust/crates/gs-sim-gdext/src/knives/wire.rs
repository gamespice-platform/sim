//! The knife wire is appended to a game's own sub-kind, with an optional glide vector.
use crate::net_bits::stream::{GSSimNetReader, GSSimNetWriter};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(crate) fn write(
    w: &mut Writer,
    id: i64,
    owner: i64,
    phase: i64,
    victim: i64,
    at: Vector3,
    motion: Vector3,
    glide: bool,
    turn: Vector3,
) {
    w.write_varint(id);
    w.write_varint(owner.max(0));
    w.write_bits(phase.clamp(0, 3), 2);
    w.write_varint(victim.max(0));
    w.write_vec3_range([at.x, at.y, at.z], -4096., 4096., 20);
    w.write_vec3_range([motion.x, motion.y, motion.z], -64., 64., 12);
    w.write_bits(glide as i64, 1);
    if glide {
        let omega = turn.length();
        w.write_float32(f64::from(omega));
        if omega > 0. {
            w.write_direction([turn.x, turn.y, turn.z], 16);
        }
    }
}
pub(crate) fn read(reader: &mut Reader) -> VarDictionary {
    let id = reader.read_varint();
    let owner = reader.read_varint();
    let phase = reader.read_bits(2);
    let victim = reader.read_varint();
    let [x, y, z] = reader.read_vec3_range(-4096., 4096., 20);
    let at = Vector3::new(x, y, z);
    let [x, y, z] = reader.read_vec3_range(-64., 64., 12);
    let motion = Vector3::new(x, y, z);
    let glide = reader.read_bits(1) != 0;
    let mut turn = Vector3::ZERO;
    if glide {
        let omega = reader.read_float32() as f32;
        if omega > 0. {
            let [x, y, z] = reader.read_direction(16);
            turn = Vector3::new(x, y, z) * omega;
        }
    }
    vdict! {"id"=>id,"owner"=>owner,"phase"=>phase,"victim"=>victim,"at"=>at,"motion"=>motion,"glide"=>glide,"turn"=>turn,"ok"=>!reader.exhausted}
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimWeaponKnifeWire {}
#[godot_api]
impl GSSimWeaponKnifeWire {
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn write_knife(
        mut w: Gd<GSSimNetWriter>,
        id: i64,
        owner: i64,
        phase: i64,
        victim: i64,
        at: Vector3,
        motion: Vector3,
        #[opt(default = false)] glide: bool,
        #[opt(default=Vector3::ZERO)] turn: Vector3,
    ) {
        write(
            &mut w.bind_mut().bits,
            id,
            owner,
            phase,
            victim,
            at,
            motion,
            glide,
            turn,
        )
    }
    #[func]
    fn read_knife(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(read)
    }
}
