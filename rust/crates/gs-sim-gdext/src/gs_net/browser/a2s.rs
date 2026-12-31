//! A2S response readers keep exhaustion sticky and retain valid rows from
//! a truncated roster. The header is checked before every field is read.
use super::{Obj, fail, success};
use godot::{builtin::AnyArray, prelude::*};
pub(super) fn request(kind: u8, challenge: i64) -> PackedByteArray {
    let mut raw = vec![255, 255, 255, 255, kind];
    if kind == 0x54 {
        raw.extend_from_slice(b"Source Engine Query\0");
    }
    if kind != 0x54 || challenge != -1 {
        raw.extend_from_slice(&(challenge as u32).to_le_bytes());
    }
    PackedByteArray::from(raw)
}
pub(super) fn kind(data: &PackedByteArray) -> i64 {
    let raw = data.as_slice();
    if raw.len() < 5 || !raw.starts_with(&[255; 4]) {
        -1
    } else {
        i64::from(raw[4])
    }
}
pub(super) fn challenge(data: &PackedByteArray) -> i64 {
    if kind(data) != 0x41 || data.len() < 9 {
        return -1;
    }
    i64::from(u32::from_le_bytes(
        data.as_slice()[5..9].try_into().unwrap(),
    ))
}
pub(super) fn split(data: &PackedByteArray) -> Option<(i64, usize, usize)> {
    let raw = data.as_slice();
    if raw.len() < 12 || !raw.starts_with(&[254, 255, 255, 255]) {
        return None;
    }
    Some((
        i64::from(u32::from_le_bytes(raw[4..8].try_into().unwrap())),
        usize::from(raw[8]),
        usize::from(raw[9]),
    ))
}
pub(super) fn join(packets: AnyArray) -> Option<Obj> {
    if packets.is_empty() {
        return fail("parse", "No packets.", "");
    }
    let first = packets.at(0).to::<PackedByteArray>();
    let Some((id, total, _)) = split(&first) else {
        return fail("parse", "Not a split A2S packet.", "");
    };
    if !(1..=8).contains(&total) {
        return fail(
            "invalid",
            &format!("A split response claimed {total} packets; the ceiling is 8."),
            "",
        );
    }
    let mut chunks = vec![None; total];
    for packet in packets.iter_shared() {
        let Ok(bytes) = packet.try_to::<PackedByteArray>() else {
            continue;
        };
        let Some((part, n, index)) = split(&bytes) else {
            continue;
        };
        if part == id && n == total && index < total {
            chunks[index] = Some(PackedByteArray::from(&bytes.as_slice()[12..]));
        }
    }
    let count = chunks.iter().flatten().count();
    if count != total {
        return fail(
            "timeout",
            &format!("Incomplete split response: {count} of {total}."),
            "",
        );
    }
    let mut raw = PackedByteArray::new();
    for bytes in chunks.into_iter().flatten() {
        raw.extend_array(&bytes);
    }
    success(raw.to_variant())
}
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    ok: bool,
}
impl<'a> Reader<'a> {
    fn new(data: &'a PackedByteArray) -> Self {
        Self {
            data: data.as_slice(),
            at: 5,
            ok: true,
        }
    }
    fn take(&mut self, n: usize) -> &'a [u8] {
        if !self.ok || self.at + n > self.data.len() {
            self.ok = false;
            return &[];
        }
        let start = self.at;
        self.at += n;
        &self.data[start..self.at]
    }
    fn byte(&mut self) -> u8 {
        self.take(1).first().copied().unwrap_or_default()
    }
    fn word(&mut self) -> u16 {
        u16::from_le_bytes(self.take(2).try_into().unwrap_or_default())
    }
    fn four(&mut self) -> [u8; 4] {
        self.take(4).try_into().unwrap_or_default()
    }
    fn text(&mut self) -> GString {
        if !self.ok {
            return GString::new();
        }
        let Some(n) = self.data[self.at..].iter().position(|v| *v == 0) else {
            self.ok = false;
            return GString::new();
        };
        let raw = self.take(n + 1);
        GString::from(String::from_utf8_lossy(&raw[..n]).as_ref())
    }
}
pub(super) fn info(data: &PackedByteArray) -> Option<Obj> {
    if kind(data) != 0x49 {
        return fail("parse", "Not an A2S_INFO response.", "");
    }
    let mut r = Reader::new(data);
    let mut row = vdict! {"protocol"=>i64::from(r.byte()),"name"=>&r.text(),"map"=>&r.text(),"folder"=>&r.text(),"game"=>&r.text()};
    let app = r.word();
    let total = r.byte();
    let max = r.byte();
    let bots = r.byte();
    let server = r.byte();
    let os = r.byte();
    let password = r.byte();
    let secure = r.byte();
    row.set("version", &r.text());
    if !r.ok {
        return fail("parse", "The A2S_INFO response ended early.", "");
    }
    row.set("bots", i64::from(bots));
    row.set("players", i64::from(total.saturating_sub(bots)));
    row.set("max_players", i64::from(max));
    row.set("app_id", i64::from(app));
    row.set(
        "server_type",
        if server == 0x64 {
            "dedicated"
        } else {
            "listen"
        },
    );
    row.set(
        "os",
        match os {
            0x6c => "linux",
            0x77 => "windows",
            0x6d | 0x6f => "macos",
            _ => "unknown",
        },
    );
    row.set(
        "visibility",
        if password == 1 { "password" } else { "public" },
    );
    row.set("secure", secure == 1);
    let flags = r.byte();
    if flags & 128 != 0 {
        row.set("port", i64::from(r.word()));
    }
    if flags & 16 != 0 {
        r.take(8);
    }
    if flags & 64 != 0 {
        r.take(2);
        r.text();
    }
    if flags & 32 != 0 {
        let keywords = r.text();
        let mut tags = PackedStringArray::new();
        let mut dqp = None;
        for tag in keywords
            .to_string()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(value) = tag.strip_prefix("dqp:") {
                if dqp.is_none() {
                    dqp = Some(value.parse::<i64>().unwrap_or_default());
                }
            } else {
                tags.push(tag);
            }
        }
        row.set("keywords", &keywords);
        row.set("tags", &tags);
        if let Some(port) = dqp.filter(|port| *port > 0) {
            row.set("dqp_port", port);
        }
    }
    success(row.to_variant())
}
pub(super) fn players(data: &PackedByteArray) -> Option<Obj> {
    if kind(data) != 0x44 {
        return fail("parse", "Not an A2S_PLAYER response.", "");
    }
    let mut r = Reader::new(data);
    let mut rows = Array::<VarDictionary>::new();
    for _ in 0..r.byte() {
        r.byte();
        let name = r.text();
        let score = i64::from(i32::from_le_bytes(r.four()));
        let duration = f64::from(f32::from_le_bytes(r.four()));
        if !r.ok {
            break;
        }
        rows.push(&vdict! {"name"=>&name,"score"=>score,"duration"=>duration});
    }
    success(rows.to_variant())
}
fn rules(data: &PackedByteArray) -> Option<Obj> {
    if kind(data) != 0x45 {
        return fail("parse", "Not an A2S_RULES response.", "");
    }
    let mut r = Reader::new(data);
    let mut rules = VarDictionary::new();
    for _ in 0..r.word() {
        let key = r.text();
        let value = r.text();
        if !r.ok {
            break;
        }
        rules.set(&key, &value);
    }
    success(rules.to_variant())
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBrowserA2s {}
#[godot_api]
impl GSSimBrowserA2s {
    #[func]
    fn build_info(#[opt(default=-1)] challenge: i64) -> PackedByteArray {
        request(0x54, challenge)
    }
    #[func]
    fn build_player(challenge: i64) -> PackedByteArray {
        request(0x55, challenge)
    }
    #[func]
    fn build_rules(challenge: i64) -> PackedByteArray {
        request(0x56, challenge)
    }
    #[func]
    fn build_ping() -> PackedByteArray {
        PackedByteArray::from(&[255u8, 255, 255, 255, 0x69][..])
    }
    #[func]
    fn _challenged(kind: i64, challenge: i64) -> PackedByteArray {
        request(kind as u8, challenge)
    }
    #[func]
    fn is_single(data: PackedByteArray) -> bool {
        kind(&data) >= 0
    }
    #[func]
    fn is_split(data: PackedByteArray) -> bool {
        split(&data).is_some()
    }
    #[func]
    fn response_type(data: PackedByteArray) -> i64 {
        kind(&data)
    }
    #[func]
    fn challenge_of(data: PackedByteArray) -> i64 {
        challenge(&data)
    }
    #[func]
    fn parse_split_header(data: PackedByteArray) -> VarDictionary {
        let Some((id, total, index)) = split(&data) else {
            return VarDictionary::new();
        };
        let raw = data.as_slice();
        vdict! {"id"=>id,"total"=>total as i64,"index"=>index as i64,"size"=>i64::from(u16::from_le_bytes([raw[10],raw[11]])),"payload"=>&PackedByteArray::from(&raw[12..])}
    }
    #[func]
    fn reassemble_split(packets: AnyArray) -> Option<Obj> {
        join(packets)
    }
    #[func]
    fn parse_info(data: PackedByteArray) -> Option<Obj> {
        info(&data)
    }
    #[func]
    fn parse_players(data: PackedByteArray) -> Option<Obj> {
        players(&data)
    }
    #[func]
    fn parse_rules(data: PackedByteArray) -> Option<Obj> {
        rules(&data)
    }
}
