//! Zombie Zone's one world event (`ZzEvents.Kind.WORLD`): a 2 bit part, then that part's body. The bullet parts
//! are `zz_bullet_wire`'s; a disaster record is the natural-disasters addon's dictionary as bytes, a weather one
//! `GSSimMatchWeather`'s snapshot. `GSSimZzBallistics` wires the server's side and hears them on a client.

use crate::zz_ballistics::GSSimZzBallistics;
use crate::zz_bullet_wire::{self, Heard};
use godot::global::{bytes_to_var, var_to_bytes};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

const DISASTER: i64 = 0;
const WEATHER: i64 = 3;
const DISASTER_BYTES: i64 = 1024;

/// A weather or disaster body. `None` for one too long to be heard.
fn write_part(part: i64, raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() as i64 > DISASTER_BYTES {
        return None;
    }
    let mut w = Writer::new();
    w.write_bits(part, 2);
    w.write_bytes(raw);
    Some(w.bytes)
}

/// The part and its bytes; `None` for a bullet's, or a short body.
fn read_part(body: &[u8]) -> Option<(i64, Vec<u8>)> {
    let mut r = Reader::new(body);
    let part = r.read_bits(2);
    if part != DISASTER && part != WEATHER {
        return None;
    }
    let raw = r.read_bytes(DISASTER_BYTES);
    (!r.exhausted).then_some((part, raw))
}

fn object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    of.get(name).try_to().ok()
}

fn snapshot(mut weather: Gd<Object>) -> Option<PackedByteArray> {
    #[cfg(feature = "weather")]
    if let Ok(native) = weather
        .clone()
        .try_cast::<crate::match_weather::GSSimMatchWeather>()
    {
        return Some(native.bind().snapshot());
    }
    weather.call("snapshot", &[]).try_to().ok()
}

fn link(source: &mut Gd<Object>, signal: &str, to: &Callable) {
    if !source.is_connected(signal, to) {
        source.connect(signal, to);
    }
}

/// The world event of `body`, to one peer or, without one, to everybody.
fn send(net: &mut Gd<Node>, peer: Option<i64>, kind: i64, body: &[u8]) {
    let body = PackedByteArray::from(body).to_variant();
    match peer {
        Some(peer) => net.call("_tell", &[peer.to_variant(), kind.to_variant(), body]),
        None => net.call("_broadcast", &[kind.to_variant(), body]),
    };
}

#[godot_api(secondary)]
impl GSSimZzBallistics {
    /// Server: the game's bullets, weather and disasters are told on the net bridge `net` as world events of
    /// `kind` (positions within `extent`), and what is running to whoever joins. `sky` is the script whose
    /// static `serve` wires the sky's shots.
    #[func]
    fn serve_world(&self, net: Gd<Node>, kind: i64, extent: f64, mut sky: Gd<Object>) {
        crate::calls::hit("GSSimZzBallistics.serve_world");
        sky.call("serve", &[net.to_variant()]);
        self.wire.replace(Some((net.clone(), kind, extent)));
        let this = self.to_gd();
        if let Some(mut bridge) = self
            .host
            .as_ref()
            .and_then(|h| h.get("bridge").try_to::<Gd<Object>>().ok())
        {
            link(
                &mut bridge,
                "bullet_spawned",
                &this.callable("send_spawned"),
            );
            if let Some(mut bullets) = object(&bridge, "bullets") {
                link(&mut bullets, "expired", &this.callable("send_ended"));
                link(&mut bullets, "hit", &this.callable("send_hit"));
            }
        }
        let mut admitted = net.clone().upcast::<Object>();
        link(&mut admitted, "peer_admitted", &this.callable("admit_peer"));
        let Some(game) = object(&admitted, "game") else {
            return;
        };
        if let Some(mut weather) = object(&game, "weather") {
            link(&mut weather, "changed", &this.callable("send_weather"));
        }
        if let Some(mut manager) = object(&game, "disasters").and_then(|d| object(&d, "manager")) {
            manager.set("send_fn", &this.callable("send_disaster").to_variant());
        }
    }

    /// The weather's `changed`.
    #[func]
    fn send_weather(&self, snapshot: PackedByteArray) {
        crate::calls::hit("GSSimZzBallistics.send_weather");
        if let Some(body) = write_part(WEATHER, snapshot.as_slice()) {
            self.tell(body);
        }
    }

    /// The disasters' `send_fn`.
    #[func]
    fn send_disaster(&self, msg: Variant) {
        crate::calls::hit("GSSimZzBallistics.send_disaster");
        if let Some(body) = write_part(DISASTER, var_to_bytes(&msg).as_slice()) {
            self.tell(body);
        }
    }

    #[func]
    fn tell_disaster(&self, msg: Variant, peer: i64) {
        crate::calls::hit("GSSimZzBallistics.tell_disaster");
        let Some((mut net, kind, _)) = self.wire.borrow().clone() else {
            return;
        };
        if let Some(body) = write_part(DISASTER, var_to_bytes(&msg).as_slice()) {
            send(&mut net, Some(peer), kind, &body);
        }
    }

    /// The net bridge's `peer_admitted`: the weather now and the disasters running.
    #[func]
    fn admit_peer(&self, peer: i64) {
        crate::calls::hit("GSSimZzBallistics.admit_peer");
        let Some((mut net, kind, _)) = self.wire.borrow().clone() else {
            return;
        };
        let Some(game) = net.get("game").try_to::<Gd<Object>>().ok() else {
            return;
        };
        if let Some(snapshot) = object(&game, "weather").and_then(snapshot)
            && let Some(body) = write_part(WEATHER, snapshot.as_slice())
        {
            send(&mut net, Some(peer), kind, &body);
        }
        if let Some(mut manager) = object(&game, "disasters").and_then(|d| object(&d, "manager")) {
            let to = self.to_gd().callable("tell_disaster").bindv(&varray![peer]);
            manager.call("send_snapshot", &[to.to_variant()]);
        }
    }

    /// Client: one world event's body.
    #[func]
    pub(crate) fn hear_world(&self, body: PackedByteArray, extent: f64) {
        crate::calls::hit("GSSimZzBallistics.hear_world");
        match zz_bullet_wire::read(body.as_slice(), extent) {
            Some(Heard::Spawned(b)) => self.mirror(
                b.id,
                StringName::from(&b.weapon),
                b.origin,
                b.velocity,
                b.owner,
            ),
            Some(Heard::Ended(id)) => self.end_mirror(id),
            None => self.hear_part(body.as_slice()),
        }
    }
}

impl GSSimZzBallistics {
    fn hear_part(&self, body: &[u8]) {
        let Some((part, raw)) = read_part(body) else {
            return;
        };
        let Some(game) = self
            .host
            .as_ref()
            .and_then(|h| h.get("game").try_to::<Gd<Object>>().ok())
        else {
            return;
        };
        let raw = PackedByteArray::from(raw.as_slice());
        if part == WEATHER {
            if let Some(mut weather) = object(&game, "weather") {
                #[cfg(feature = "weather")]
                if let Ok(mut native) = weather
                    .clone()
                    .try_cast::<crate::match_weather::GSSimMatchWeather>()
                {
                    native.bind_mut().hear(raw);
                    return;
                }
                weather.call("hear", &[raw.to_variant()]);
            }
        } else if let Some(mut manager) =
            object(&game, "disasters").and_then(|d| object(&d, "manager"))
        {
            let msg = bytes_to_var(&raw);
            if msg.get_type() == VariantType::DICTIONARY {
                manager.call("receive", &[msg]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_reads_back() {
        let body = write_part(WEATHER, &[1, 2, 3]).unwrap();
        assert_eq!(read_part(&body), Some((WEATHER, vec![1, 2, 3])));
        assert_eq!(read_part(&body[..body.len() - 1]), None);
        assert!(write_part(DISASTER, &[0; 1025]).is_none());
        assert_eq!(read_part(&zz_bullet_wire::write_ended(3)), None);
    }
}
