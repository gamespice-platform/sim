//! What the TCP screen reads of a connection's first bytes, engine free.

use std::net::IpAddr;

pub const MAX_HEADER_BYTES: usize = 4096;
/// The first byte of a TLS record that opens a handshake.
pub const TLS_HANDSHAKE: u8 = 0x16;
const HTTP_GET_FIRST: u8 = b'G';
const HEADER_END: &[u8] = b"\r\n\r\n";
/// The header a reverse proxy names the real client in.
const PROXY_ADDRESS_HEADER: &str = "x-real-ip";

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The header is not complete yet.
    Wait,
    NotHttp,
    TooLarge,
    NotWebSocket,
    /// A handshake the engine will take; the header's text.
    WebSocket(String),
}

/// What `held`, a connection's bytes so far, is. The header is read whole because the engine raises an ERROR for any
/// request its own parser rejects.
pub fn judge(held: &[u8]) -> Verdict {
    match held.first() {
        None => return Verdict::Wait,
        Some(&HTTP_GET_FIRST) => {}
        Some(_) => return Verdict::NotHttp,
    }
    let Some(end) = held
        .windows(HEADER_END.len())
        .position(|at| at == HEADER_END)
    else {
        return if held.len() >= MAX_HEADER_BYTES {
            Verdict::TooLarge
        } else {
            Verdict::Wait
        };
    };
    if end + HEADER_END.len() > MAX_HEADER_BYTES {
        return Verdict::TooLarge;
    }
    let head = String::from_utf8_lossy(&held[..end]).into_owned();
    if is_websocket(&head) {
        Verdict::WebSocket(head)
    } else {
        Verdict::NotWebSocket
    }
}

/// The engine's server checks (wsl_peer.cpp): GET with HTTP/1.1, four lines, Upgrade websocket, Connection upgrade,
/// version 13 and a key. Looser lets a probe through to an engine ERROR; stricter refuses a real client.
fn is_websocket(head: &str) -> bool {
    let lines: Vec<&str> = head.split("\r\n").collect();
    if lines.len() < 4 {
        return false;
    }
    let request: Vec<&str> = lines[0].split(' ').collect();
    if request.len() != 3 || request[0] != "GET" || request[2] != "HTTP/1.1" {
        return false;
    }
    let (mut upgrade, mut connection, mut version, mut key) = (false, false, false, false);
    for line in &lines[1..] {
        let Some((name, value)) = field(line) else {
            return false;
        };
        // A repeated header counts as its last value.
        match name.as_str() {
            "upgrade" => upgrade = value.eq_ignore_ascii_case("websocket"),
            "connection" => connection = value.to_ascii_lowercase().contains("upgrade"),
            "sec-websocket-version" => version = value == "13",
            "sec-websocket-key" => key = !value.is_empty(),
            _ => {}
        }
    }
    upgrade && connection && version && key
}

fn field(line: &str) -> Option<(String, &str)> {
    let (name, value) = line.split_once(':')?;
    (!name.is_empty()).then(|| (name.trim().to_ascii_lowercase(), value.trim()))
}

/// The address a handshake is from: `host`, or the one a trusted proxy on this machine names. A missing, repeated or
/// malformed header leaves it at `host`.
pub fn client_address<'a>(host: &'a str, head: &'a str, trust_proxy: bool) -> &'a str {
    let plain = host.strip_prefix("::ffff:").unwrap_or(host);
    if !trust_proxy || !(host == "::1" || plain.starts_with("127.")) {
        return host;
    }
    let mut named = head
        .split("\r\n")
        .filter_map(field)
        .filter(|(name, _)| name == PROXY_ADDRESS_HEADER)
        .map(|(_, value)| value);
    match (named.next(), named.next()) {
        (Some(address), None) if address.parse::<IpAddr>().is_ok() => address,
        _ => host,
    }
}

/// The first line of a refused request, for the log.
pub fn first_line(held: &[u8]) -> String {
    let line = held.split(|&b| b == b'\r').next().unwrap_or_default();
    String::from_utf8_lossy(&line[..line.len().min(80)]).into_owned()
}

/// Whether a datagram is an ENet connect: its peer-id field is the unassigned id.
pub fn is_enet_connect(data: &[u8]) -> bool {
    data.len() >= 4 && u16::from_be_bytes([data[0], data[1]]) & 0x0FFF == 0x0FFF
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "GET / HTTP/1.1\r\nHost: a\r\nUpgrade: WebSocket\r\nConnection: keep-alive, Upgrade\r\n\
        Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: abc\r\n\r\n";

    #[test]
    fn a_whole_handshake_passes_and_a_part_waits() {
        assert!(matches!(judge(GOOD.as_bytes()), Verdict::WebSocket(_)));
        assert_eq!(judge(&GOOD.as_bytes()[..40]), Verdict::Wait);
    }

    #[test]
    fn anything_else_is_refused_by_name() {
        assert_eq!(judge(&[TLS_HANDSHAKE, 3, 1]), Verdict::NotHttp);
        assert_eq!(
            judge(b"GET / HTTP/1.1\r\nHost: a\r\n\r\n"),
            Verdict::NotWebSocket
        );
        assert_eq!(judge(&[b'G'; MAX_HEADER_BYTES]), Verdict::TooLarge);
    }

    #[test]
    fn a_proxy_is_believed_once_and_only_from_this_machine() {
        let head = "GET / HTTP/1.1\r\nX-Real-IP: 203.0.113.7";
        assert_eq!(client_address("127.0.0.1", head, true), "203.0.113.7");
        assert_eq!(
            client_address("::ffff:127.0.0.1", head, true),
            "203.0.113.7"
        );
        assert_eq!(client_address("127.0.0.1", head, false), "127.0.0.1");
        assert_eq!(client_address("198.51.100.2", head, true), "198.51.100.2");
        let twice = format!("{head}\r\nX-Real-IP: 203.0.113.8");
        assert_eq!(client_address("::1", &twice, true), "::1");
        assert_eq!(client_address("::1", "a\r\nX-Real-IP: nope", true), "::1");
    }

    #[test]
    fn an_enet_connect_has_the_unassigned_id() {
        assert!(is_enet_connect(&[0x8F, 0xFF, 0, 0]));
        assert!(!is_enet_connect(&[0x80, 0x01, 0, 0]));
        assert!(!is_enet_connect(&[0x8F, 0xFF]));
    }
}
