//! Source-style queries. The byte count includes the single header, even when the
//! payload has to be split. The player list is sized before the count is written.
use super::*;
const LIMIT: usize = 1248;
const CHUNK: usize = 1236;
const MAX: usize = 16;
const INFO: &[u8] = b"Source Engine Query";
static HOST: Stock = Stock::new(
    "gs_a2s_server.gd",
    &[
        "handle_datagram",
        "is_answering",
        "_info_response",
        "_player_response",
        "_rules_response",
        "_split",
    ],
);

pub(super) fn claims(data: &PackedByteArray) -> bool {
    data.len() >= 5 && data.as_slice().starts_with(&[255; 4])
}
fn word(body: &mut Vec<u8>, value: i64) {
    body.extend_from_slice(&(value as u16).to_le_bytes());
}
fn integer(body: &mut Vec<u8>, value: i64) {
    body.extend_from_slice(&(value as i32).to_le_bytes());
}
fn string(body: &mut Vec<u8>, value: &str) {
    let mut len = value.len().min(255);
    while !value.is_char_boundary(len) {
        len -= 1;
    }
    body.extend_from_slice(&value.as_bytes()[..len]);
    body.push(0);
}
fn text(row: &VarDictionary, name: &str, default: &str) -> String {
    row.get(name)
        .map_or_else(|| default.into(), |v| v.stringify().to_string())
}
fn value(row: &VarDictionary, name: &str) -> i64 {
    row.get(name).map_or(0, |v| float(&v) as i64)
}
fn config(host: &Obj) -> Option<Obj> {
    obj(host, "server").and_then(|s| obj(&s, "config"))
}
fn special(app: i64) -> bool {
    (2400..=2412).contains(&app)
}
fn tags(config: &Obj, info: &VarDictionary) -> String {
    let mut tags = Vec::new();
    let values = config.get("tags");
    for i in 0..values.call("size", &[]).to::<i64>() {
        tags.push(
            values
                .call("get", &[i.to_variant()])
                .stringify()
                .to_string(),
        );
    }
    if let Some(query) = info
        .get("query")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        tags.push(format!("dqp:{}", value(&query, "port")));
    }
    let port = value(info, "enet_port");
    if port > 0 {
        tags.push(format!("udp:{port}"));
    }
    tags.join(",")
}
fn info(host: &Obj) -> Vec<u8> {
    let (Some(snap), Some(config)) = (source::snapshot(host), config(host)) else {
        return Vec::new();
    };
    let info = snap.get("info").to::<VarDictionary>();
    let mut out = vec![0x49, 17];
    for (name, fallback) in [("name", ""), ("map", ""), ("folder", "dot"), ("game", "")] {
        string(&mut out, &text(&info, name, fallback));
    }
    let app = number(&config, "a2s_app_id");
    word(&mut out, app);
    let bots = value(&info, "bots");
    for count in [
        value(&info, "players") + bots,
        value(&info, "max_players"),
        bots,
    ] {
        out.push(count.clamp(0, 255) as u8);
    }
    out.push(if text(&info, "server_type", "") == "dedicated" {
        b'd'
    } else {
        b'l'
    });
    out.push(match text(&info, "os", "linux").as_str() {
        "windows" => b'w',
        "macos" => b'm',
        _ => b'l',
    });
    out.push((text(&info, "visibility", "") == "password") as u8);
    out.push(info.get("secure").is_some_and(|s| s.booleanize()) as u8);
    if special(app) {
        for key in ["extra_mode", "extra_witnesses", "extra_duration"] {
            out.push(number(host, key) as u8);
        }
    }
    let game = text(&info, "game_version", "");
    let version = if game.is_empty() {
        text(&info, "version", "")
    } else {
        game
    };
    string(&mut out, &version);
    let tags = tags(&config, &info);
    let steam = number(host, "steam_id");
    let spectator = number(host, "spectator_port");
    let game = number(host, "game_id");
    let mut flags = 0x80;
    if steam != 0 {
        flags |= 0x10;
    }
    if spectator > 0 {
        flags |= 0x40;
    }
    if !tags.is_empty() {
        flags |= 0x20;
    }
    if game != 0 {
        flags |= 1;
    }
    out.push(flags);
    word(&mut out, number(&config, "port"));
    if steam != 0 {
        out.extend_from_slice(&steam.to_le_bytes());
    }
    if spectator > 0 {
        word(&mut out, spectator);
        string(
            &mut out,
            &host.get("spectator_name").stringify().to_string(),
        );
    }
    if !tags.is_empty() {
        string(&mut out, &tags);
    }
    if game != 0 {
        out.extend_from_slice(&game.to_le_bytes());
    }
    out
}
fn players(host: &mut Obj) -> Vec<u8> {
    let Some(snap) = source::snapshot(host) else {
        return Vec::new();
    };
    let all = snap.get("players").to::<AnyArray>();
    let extra = config(host).is_some_and(|c| special(number(&c, "a2s_app_id")));
    let mut out = vec![0x44, 0];
    let mut tail = Vec::new();
    for player in all.iter_shared().take(255) {
        let Ok(row) = player.try_to::<VarDictionary>() else {
            continue;
        };
        let name = text(&row, "name", "");
        let bytes = name.len().min(255) + 10 + if extra { 8 } else { 0 };
        if 4 + out.len() + tail.len() + bytes > MAX * CHUNK {
            host.set("_warned_player_trim", &true.to_variant());
            break;
        }
        let index = out[1];
        out.push(index);
        out[1] += 1;
        string(&mut out, &name);
        integer(&mut out, value(&row, "score"));
        let seconds = row.get("duration").map_or(0., |v| float(&v)) as f32;
        out.extend_from_slice(&seconds.to_le_bytes());
        if extra {
            integer(&mut tail, value(&row, "deaths"));
            integer(&mut tail, value(&row, "money"));
        }
    }
    out.extend_from_slice(&tail);
    out
}
fn rules(host: &Obj) -> Vec<u8> {
    let Some(snap) = source::snapshot(host) else {
        return Vec::new();
    };
    let rules = snap.get("rules").to::<VarDictionary>();
    let mut out = vec![0x45, 0, 0];
    // The split reply holds MAX * CHUNK bytes with its 4-byte header. Only whole rules
    // that fit are written, and the count is the number written.
    let room = MAX * CHUNK - 4;
    let mut count = 0u16;
    for (name, value) in rules.iter_shared() {
        let mut row = Vec::new();
        string(&mut row, &name.stringify().to_string());
        string(&mut row, &value.stringify().to_string());
        if out.len() + row.len() > room || count == u16::MAX {
            break;
        }
        out.append(&mut row);
        count += 1;
    }
    out[1..3].copy_from_slice(&count.to_le_bytes());
    out
}
fn split(host: &mut Obj, body: &[u8]) -> Packets {
    let mut whole = Vec::with_capacity(body.len() + 4);
    whole.extend_from_slice(&[255; 4]);
    whole.extend_from_slice(body);
    let mut packets = Packets::new();
    if whole.len() <= LIMIT {
        packets.push(&PackedByteArray::from(whole));
        return packets;
    }
    let total = whole.len().div_ceil(CHUNK).min(MAX);
    let id = bump(host, "_next_split_id");
    for (index, chunk) in whole.chunks(CHUNK).take(total).enumerate() {
        let mut packet = Vec::with_capacity(chunk.len() + 12);
        packet.extend_from_slice(&[254, 255, 255, 255]);
        integer(&mut packet, id);
        packet.extend_from_slice(&[total as u8, index as u8]);
        word(&mut packet, LIMIT as i64);
        packet.extend_from_slice(chunk);
        packets.push(&PackedByteArray::from(packet));
    }
    packets
}
fn challenge(host: &mut Obj, address: &GString, port: i64) -> Packets {
    bump(host, "_challenged");
    let value = admission::challenge(host, address, port, 4);
    let mut out = vec![0x41];
    integer(&mut out, value);
    split(host, &out)
}
fn reply(host: &mut Obj, data: PackedByteArray, address: GString, port: i64) -> Packets {
    let hooks = HOST.own(host);
    let enabled = if hooks & 2 != 0 {
        host.call("is_answering", &[]).booleanize()
    } else {
        answering(host, "sv_a2s")
    };
    if !enabled || data.len() > 512 || !claims(&data) || !credits(host, &address) {
        return Packets::new();
    }
    let raw = data.as_slice();
    let kind = raw[4];
    let offset = match kind {
        b'i' => return split(host, b"j00000000000000\0"),
        b'W' => return challenge(host, &address, port),
        b'T' if raw.len() >= 6 + INFO.len() && raw[5..].starts_with(INFO) => 6 + INFO.len(),
        b'U' | b'V' => 5,
        _ => return Packets::new(),
    };
    let valid = raw.get(offset..offset + 4).is_some_and(|value| {
        let token = i64::from(u32::from_le_bytes(value.try_into().unwrap()));
        admission::valid(host, &address, port, token, 4)
    });
    if !valid {
        return challenge(host, &address, port);
    }
    bump(host, "_answered");
    host.emit_signal("query_answered", vslice![address, i64::from(kind)]);
    let (method, bit) = match kind {
        b'T' => ("_info_response", 4),
        b'U' => ("_player_response", 8),
        _ => ("_rules_response", 16),
    };
    let out = if hooks & bit != 0 {
        host.call(method, &[])
            .to::<PackedByteArray>()
            .as_slice()
            .to_vec()
    } else {
        match kind {
            b'T' => info(host),
            b'U' => players(host),
            _ => rules(host),
        }
    };
    if hooks & 32 != 0 {
        host.call("_split", vslice![PackedByteArray::from(out)])
            .to()
    } else {
        split(host, &out)
    }
}
pub(super) fn handle(
    host: &mut Obj,
    data: PackedByteArray,
    address: GString,
    port: i64,
) -> Packets {
    if HOST.own(host) & 1 != 0 {
        host.call("handle_datagram", vslice![data, address, port])
            .to()
    } else {
        reply(host, data, address, port)
    }
}
#[godot_api(secondary)]
impl GSSimA2sServer {
    #[func(gd_self)]
    fn _info_response(this: Gd<Self>) -> PackedByteArray {
        PackedByteArray::from(info(&this.upcast()))
    }
    #[func(gd_self)]
    fn _player_response(this: Gd<Self>) -> PackedByteArray {
        PackedByteArray::from(players(&mut this.upcast()))
    }
    #[func(gd_self)]
    fn _rules_response(this: Gd<Self>) -> PackedByteArray {
        PackedByteArray::from(rules(&this.upcast()))
    }
    #[func(gd_self)]
    fn _split(this: Gd<Self>, body: PackedByteArray) -> Packets {
        split(&mut this.upcast(), body.as_slice())
    }
    #[func(gd_self)]
    fn _single(this: Gd<Self>, body: PackedByteArray) -> Packets {
        split(&mut this.upcast(), body.as_slice())
    }
    #[func]
    fn _has_extra_block(app_id: i64) -> bool {
        special(app_id)
    }
}
