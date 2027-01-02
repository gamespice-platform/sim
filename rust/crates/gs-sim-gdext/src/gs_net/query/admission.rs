//! The limiter owns the same per-key buckets as GSRateLimiter. IPv6 addresses share one
//! bucket per /64, and a full table drops its oldest entry for a newcomer. Challenges keep the established HMAC and constant-time equality implementation.
use super::*;
use godot::classes::ClassDb;
use std::net::IpAddr;

static LIMITER: Stock = Stock::new("gs_query_limiter.gd", &["allow"]);
static CHALLENGE: Stock = Stock::new(
    "gs_query_challenge.gd",
    &["issue", "verify", "issue_a2s", "verify_a2s"],
);
/// The key an address is counted under: an IPv6 /64 is one allocation, so it is one key.
/// IPv4, mapped IPv4 and anything that is not an address are kept as they are.
pub(super) fn network(address: &str) -> String {
    let bare = address.split_once('%').map_or(address, |(name, _)| name);
    match bare.parse::<IpAddr>() {
        Ok(IpAddr::V6(ip)) if ip.to_ipv4_mapped().is_none() => {
            let s = ip.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
        _ => address.to_string(),
    }
}
/// Loopback and private addresses, which are usually a proxy standing in for many callers.
pub(super) fn local(address: &str) -> bool {
    let Ok(ip) = address.parse::<IpAddr>() else {
        return false;
    };
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.segments()[0] & 0xfe00 == 0xfc00,
    }
}
/// Whether this address already holds its share of the connections held. 0 turns the
/// limit off.
pub(super) fn crowded(held: impl Iterator<Item = String>, address: &str, limit: i64) -> bool {
    if limit <= 0 || local(address) {
        return false;
    }
    let key = network(address);
    held.filter(|other| network(other) == key).count() as i64 >= limit
}
fn bucket(entry: &Variant, now: i64, rate: f64, burst: f64) -> (f64, i64) {
    let row = entry.to::<VarArray>();
    let stamp = row.at(1).to::<i64>();
    let tokens = (float(&row.at(0)) + (now - stamp) as f64 * 0.001 * rate).min(burst);
    (tokens, stamp)
}
fn sweep(table: &mut VarDictionary, now: i64, rate: f64, burst: f64, cutoff: i64) {
    let dead: Vec<Variant> = table
        .iter_shared()
        .filter_map(|(key, value)| {
            let (tokens, last) = bucket(&value, now, rate, burst);
            (last < cutoff && tokens >= burst - 0.001).then_some(key)
        })
        .collect();
    for key in dead {
        table.remove(&key);
    }
}
fn spend(host: &mut Obj, mut key: Variant, cost: f64) -> bool {
    let mut table = host.get("_buckets").to::<VarDictionary>();
    let now = millis();
    let (rate, burst) = (num(host, "rate"), num(host, "burst"));
    let cap = number(host, "max_tracked");
    if key.get_type() == VariantType::STRING {
        key = network(&key.stringify().to_string()).to_variant();
    }
    if cap > 0 && !table.contains_key(&key) && table.len() as i64 >= cap {
        if now - number(host, "_last_full_sweep_ms") >= 1000 {
            host.set("_last_full_sweep_ms", &now.to_variant());
            sweep(&mut table, now, rate, burst, i64::MAX);
        }
        if table.len() as i64 >= cap {
            bump(host, "_overflowed");
            let oldest = table.iter_shared().next().map(|(key, _)| key);
            if let Some(oldest) = oldest {
                table.remove(&oldest);
            }
        }
    }
    if now - number(host, "_last_sweep_ms") >= number(host, "sweep_interval_ms") {
        host.set("_last_sweep_ms", &now.to_variant());
        let cutoff = now - (num(host, "idle_eviction_sec") * 1000.) as i64;
        sweep(&mut table, now, rate, burst, cutoff);
    }
    let tokens = table
        .get(&key)
        .map_or(burst, |row| bucket(&row, now, rate, burst).0);
    let enough = tokens >= cost;
    table.set(
        &key,
        &varray![if enough { tokens - cost } else { tokens }, now],
    );
    enough
}
pub(super) fn allow(host: &mut Obj, key: Variant, cost: f64) -> bool {
    if !LIMITER.extends(host) || LIMITER.own(host) != 0 {
        return host.call("allow", vslice![key, cost]).booleanize();
    }
    spend(host, key, cost)
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimQueryAdmission {}
#[godot_api]
impl GSSimQueryAdmission {
    #[func]
    fn allow(mut limiter: Obj, key: Variant, cost: f64) -> bool {
        spend(&mut limiter, key, cost)
    }
}
fn crypto() -> Option<Obj> {
    ClassDb::singleton().instantiate("Crypto").try_to().ok()
}
fn epoch(host: &Obj) -> i64 {
    (Time::singleton().get_unix_time_from_system().floor() / num(host, "ttl_sec").max(1.)) as i64
}
fn mac(crypto: &mut Obj, secret: &PackedByteArray, message: &str) -> PackedByteArray {
    let bytes = PackedByteArray::from(message.as_bytes());
    crypto
        .call("hmac_digest", vslice![2i64, *secret, bytes])
        .try_to()
        .unwrap_or_default()
}
fn cookie(
    crypto: &mut Obj,
    host: &Obj,
    address: &GString,
    port: i64,
    bucket: i64,
    width: usize,
) -> PackedByteArray {
    let secret = host.get("_secret").to::<PackedByteArray>();
    let message = format!("{}|{port}|{bucket}|{width}", normalise(address));
    let raw = mac(crypto, &secret, &message);
    if raw.len() < width {
        return PackedByteArray::new();
    }
    let mut cookie = PackedByteArray::from(&raw.as_slice()[..width]);
    cookie.as_mut_slice()[width - 1] &= 0x7f;
    cookie
}
fn issue(host: &Obj, address: &GString, port: i64, width: usize) -> i64 {
    let Some(mut crypto) = crypto() else { return 0 };
    let bytes = cookie(&mut crypto, host, address, port, epoch(host), width);
    let mut raw = [0; 8];
    if bytes.len() != width {
        return 0;
    }
    raw[..width].copy_from_slice(bytes.as_slice());
    i64::from_le_bytes(raw)
}
fn verify(host: &Obj, address: &GString, port: i64, value: i64, width: usize) -> bool {
    if value <= 0 {
        return false;
    }
    let Some(mut crypto) = crypto() else {
        return false;
    };
    let presented = PackedByteArray::from(&value.to_le_bytes()[..width]);
    let current = epoch(host);
    let mut found = false;
    for bucket in [current, current - 1] {
        let expected = cookie(&mut crypto, host, address, port, bucket, width);
        found |= crypto
            .call("constant_time_compare", vslice![expected, presented])
            .booleanize();
    }
    found
}
pub(super) fn challenge(host: &Obj, address: &GString, port: i64, width: usize) -> i64 {
    let Some(mut challenge) = obj(host, "challenge") else {
        return 0;
    };
    let (bit, name) = if width == 4 {
        (4, "issue_a2s")
    } else {
        (1, "issue")
    };
    if !CHALLENGE.extends(&challenge) || CHALLENGE.own(&challenge) & bit != 0 {
        return challenge.call(name, vslice![*address, port]).to();
    }
    issue(&challenge, address, port, width)
}
pub(super) fn valid(host: &Obj, address: &GString, port: i64, value: i64, width: usize) -> bool {
    let Some(mut challenge) = obj(host, "challenge") else {
        return false;
    };
    let (bit, name) = if width == 4 {
        (8, "verify_a2s")
    } else {
        (2, "verify")
    };
    if !CHALLENGE.extends(&challenge) || CHALLENGE.own(&challenge) & bit != 0 {
        return challenge
            .call(name, vslice![*address, port, value])
            .booleanize();
    }
    verify(&challenge, address, port, value, width)
}
pub(super) fn sign(secret: &GString, mut body: VarDictionary) -> VarDictionary {
    if secret.is_empty() {
        return body;
    }
    let Some(mut crypto) = crypto() else {
        return body;
    };
    let ts = Time::singleton().get_unix_time_from_system() as i64;
    let nonce = crypto
        .call("generate_random_bytes", vslice![8i64])
        .call("hex_encode", &[]);
    let payload = format!(
        "{ts}.{}.{}",
        nonce.stringify(),
        godot::classes::Json::stringify(&body.to_variant())
    );
    let sig = mac(
        &mut crypto,
        &PackedByteArray::from(secret.to_string().as_bytes()),
        &payload,
    )
    .to_variant()
    .call("hex_encode", &[]);
    body.set("auth", &vdict! {"ts"=>ts,"nonce"=>&nonce,"sig"=>&sig});
    body
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimQueryChallenge {}
#[godot_api]
impl GSSimQueryChallenge {
    #[func(gd_self)]
    fn issue(this: Gd<Self>, address: GString, port: i64) -> i64 {
        issue(&this.upcast(), &address, port, 8)
    }
    #[func(gd_self)]
    fn verify(this: Gd<Self>, address: GString, port: i64, value: i64) -> bool {
        verify(&this.upcast(), &address, port, value, 8)
    }
    #[func(gd_self)]
    fn issue_a2s(this: Gd<Self>, address: GString, port: i64) -> i64 {
        issue(&this.upcast(), &address, port, 4)
    }
    #[func(gd_self)]
    fn verify_a2s(this: Gd<Self>, address: GString, port: i64, value: i64) -> bool {
        verify(&this.upcast(), &address, port, value, 4)
    }
}
#[cfg(test)]
mod tests {
    use super::{crowded, local, network};

    #[test]
    fn one_network_holds_only_its_share_of_connections() {
        let held = || {
            [
                "2001:db8:0:1::1",
                "2001:db8:0:1::2",
                "127.0.0.1",
                "127.0.0.1",
            ]
            .into_iter()
            .map(String::from)
        };
        assert!(crowded(held(), "2001:db8:0:1::3", 2));
        assert!(!crowded(held(), "2001:db8:0:2::1", 2));
        assert!(!crowded(held(), "2001:db8:0:1::3", 0));
        assert!(!crowded(held(), "127.0.0.1", 2));
    }

    #[test]
    fn an_ipv6_slash_64_is_one_key() {
        assert_eq!(network("2001:db8:0:1::2"), network("2001:0db8:0:1:0:0:0:1"));
        assert_ne!(network("2001:db8:0:1::2"), network("2001:db8:0:2::2"));
        assert_eq!(network("203.0.113.7"), "203.0.113.7");
        assert_eq!(network("::ffff:203.0.113.7"), "::ffff:203.0.113.7");
    }

    #[test]
    fn only_loopback_and_private_addresses_are_local() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.20.0.1",
            "192.168.1.1",
            "::1",
            "::ffff:10.0.0.1",
        ] {
            assert!(local(ip), "{ip}");
        }
        for ip in ["203.0.113.7", "172.32.0.1", "2001:db8::1", "not an address"] {
            assert!(!local(ip), "{ip}");
        }
    }
}
