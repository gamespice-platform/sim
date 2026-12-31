//! The limiter owns the same per-key buckets as GSRateLimiter, with a shared overflow
//! bucket. Challenges keep the established HMAC and constant-time equality implementation.
use super::*;
use godot::classes::ClassDb;

static LIMITER: Stock = Stock::new("gs_query_limiter.gd", &["allow"]);
static CHALLENGE: Stock = Stock::new(
    "gs_query_challenge.gd",
    &["issue", "verify", "issue_a2s", "verify_a2s"],
);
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
    if !table.contains_key(&key) && table.len() as i64 >= cap {
        if now - number(host, "_last_full_sweep_ms") >= 1000 {
            host.set("_last_full_sweep_ms", &now.to_variant());
            sweep(&mut table, now, rate, burst, i64::MAX);
        }
        if table.len() as i64 >= cap {
            bump(host, "_overflowed");
            key = (-1i64).to_variant();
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
