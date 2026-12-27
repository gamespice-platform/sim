//! Zombie Zone's flown bullets on the wire: the body of its world event (`ZzEvents.Kind.WORLD`), a 2 bit part and
//! then the bullet, as `GSNetWriter` packs it. The server writes one as a bullet takes off and one as it ends.

use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

/// The parts of the world message these are (see `zz_world_wire`).
pub const BULLET: i64 = 1;
pub const BULLET_END: i64 = 2;
const ID_BYTES: i64 = 64;
const SPEED: f64 = 1500.0;
const SPEED_BITS: i64 = 16;
const POS_BITS: i64 = 24;

pub struct Spawned {
    pub id: i64,
    pub owner: i64,
    pub weapon: String,
    pub origin: Vector3,
    pub velocity: Vector3,
}

pub enum Heard {
    Spawned(Spawned),
    Ended(i64),
}

/// A position component's limit is the game's `WORLD_EXTENT`.
pub fn write_spawned(b: &Spawned, extent: f64) -> Vec<u8> {
    let mut w = Writer::new();
    w.write_bits(BULLET, 2);
    w.write_varint(b.id);
    w.write_varint(b.owner);
    let mut end = b.weapon.len().min(ID_BYTES as usize);
    while !b.weapon.is_char_boundary(end) {
        end -= 1;
    }
    w.write_bytes(&b.weapon.as_bytes()[..end]);
    w.write_vec3_range(
        [b.origin.x, b.origin.y, b.origin.z],
        -extent,
        extent,
        POS_BITS,
    );
    w.write_vec3_range(
        [b.velocity.x, b.velocity.y, b.velocity.z],
        -SPEED,
        SPEED,
        SPEED_BITS,
    );
    w.bytes
}

pub fn write_ended(id: i64) -> Vec<u8> {
    let mut w = Writer::new();
    w.write_bits(BULLET_END, 2);
    w.write_varint(id);
    w.bytes
}

/// `None` for a short or other body.
pub fn read(body: &[u8], extent: f64) -> Option<Heard> {
    let mut r = Reader::new(body);
    let heard = match r.read_bits(2) {
        BULLET => {
            let id = r.read_varint();
            let owner = r.read_varint();
            let weapon = String::from_utf8_lossy(&r.read_bytes(ID_BYTES)).into_owned();
            let origin = r.read_vec3_range(-extent, extent, POS_BITS);
            let velocity = r.read_vec3_range(-SPEED, SPEED, SPEED_BITS);
            Heard::Spawned(Spawned {
                id,
                owner,
                weapon,
                origin: Vector3::new(origin[0], origin[1], origin[2]),
                velocity: Vector3::new(velocity[0], velocity[1], velocity[2]),
            })
        }
        BULLET_END => Heard::Ended(r.read_varint()),
        _ => return None,
    };
    (!r.exhausted).then_some(heard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bullet_and_its_end_read_back() {
        let b = Spawned {
            id: 300,
            owner: 7,
            weapon: "rifle".into(),
            origin: Vector3::new(1.0, 2.0, -3.0),
            velocity: Vector3::new(700.0, 0.0, -1.0),
        };
        let Some(Heard::Spawned(got)) = read(&write_spawned(&b, 4096.0), 4096.0) else {
            panic!("no bullet");
        };
        assert_eq!((got.id, got.owner, got.weapon.as_str()), (300, 7, "rifle"));
        assert!((got.origin - b.origin).length() < 0.01);
        assert!((got.velocity - b.velocity).length() < 0.1);
        assert!(matches!(
            read(&write_ended(300), 4096.0),
            Some(Heard::Ended(300))
        ));
        assert!(read(&write_ended(300)[..1], 4096.0).is_none());
    }
}
