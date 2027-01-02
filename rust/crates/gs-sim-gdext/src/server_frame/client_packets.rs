//! Keep the echo's transport timestamp and the latest complete or partial scoreboard.
use super::{
    Obj, num,
    packets::{GSSimServerClientLink, reply},
    services::{flag, number},
    whole,
};
use crate::game_frame::obj;
use godot::classes::Time;
use godot::prelude::*;
fn int(data: &VarDictionary, key: &str, fallback: i64) -> i64 {
    data.get(key)
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or(fallback)
}
fn reset(link: &mut Obj) {
    link.get("_sb_pages").to::<VarDictionary>().clear();
    link.get("_sb_head").to::<VarDictionary>().clear();
    link.set("_sb_epoch", &0i64.to_variant());
    link.set("scoreboard", &VarDictionary::new().to_variant());
}
fn deliver(link: &mut Obj, value: VarDictionary) {
    link.set("scoreboard", &value.to_variant());
    link.emit_signal("scoreboard_received", vslice![value]);
}
fn page(link: &mut Obj, packet: VarDictionary) {
    let index = int(&packet, "page", 0);
    let count = int(&packet, "pages", 1);
    let seq = int(&packet, "seq", 0);
    let epoch = int(&packet, "ep", 0);
    if index < 0 || index >= count {
        return;
    }
    if epoch != whole(link, "_sb_epoch") {
        reset(link);
        link.set("_sb_epoch", &epoch.to_variant())
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    let mut held = link.get("_sb_pages").to::<VarDictionary>();
    if held
        .get(index)
        .is_some_and(|entry| int(&entry.to(), "seq", 0) >= seq)
    {
        return;
    }
    let rows = packet
        .get("players")
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    held.set(
        index,
        &vdict! {"seq"=>seq,"pages"=>count,"rows"=>&rows,"t"=>now},
    );
    if index == 0 {
        let mut head = packet.duplicate_shallow();
        for key in ["players", "page", "pages", "v", "ep"] {
            head.remove(key);
        }
        link.set("_sb_head", &head.to_variant());
    }
    let newest = held
        .values_array()
        .iter_shared()
        .map(|v| int(&v.to(), "seq", 0))
        .max()
        .unwrap_or(0)
        .max(0);
    let mut board = link
        .get("_sb_head")
        .to::<VarDictionary>()
        .duplicate_shallow();
    if seq != newest || board.is_empty() {
        return;
    }
    let ttl = (num(link, "scoreboard_page_ttl_sec") * 1000.0) as i64;
    let mut parts = Vec::new();
    let mut fresh = VarDictionary::new();
    let mut partial = false;
    let mut keys = held
        .keys_array()
        .iter_shared()
        .filter_map(|key| key.try_to::<i64>().ok())
        .collect::<Vec<_>>();
    keys.sort_unstable();
    for key in keys {
        if key >= count {
            continue;
        }
        let entry = held.at(key).to::<VarDictionary>();
        if int(&entry, "pages", 0) != count {
            partial = true;
            continue;
        }
        let old = int(&entry, "seq", 0) != newest;
        let rows = entry.at("rows").to::<VarArray>();
        if old {
            partial = true;
            if int(&entry, "seq", 0) != newest - 1 || now - int(&entry, "t", 0) > ttl {
                continue;
            }
        } else {
            for row in rows.iter_shared() {
                if let Ok(row) = row.try_to::<VarDictionary>()
                    && let Some(id) = row.get("peer")
                {
                    fresh.set(&id, true)
                }
            }
        }
        parts.push((old, rows));
    }
    partial |= parts.len() as i64 != count;
    if partial && index != count - 1 {
        return;
    }
    let mut rows = VarArray::new();
    let mut seen = VarDictionary::new();
    for (old, part) in parts {
        for row in part.iter_shared() {
            if let Ok(entry) = row.try_to::<VarDictionary>()
                && let Some(id) = entry.get("peer").filter(|v| !v.is_nil())
            {
                if seen.contains_key(&id) || (old && fresh.contains_key(&id)) {
                    continue;
                }
                seen.set(&id, true);
            }
            rows.push(&row);
        }
    }
    for key in held.keys_array().iter_shared() {
        if key.try_to::<i64>().is_ok_and(|k| k >= count) {
            held.remove(&key);
        }
    }
    board.set("players", &rows);
    board.set("seq", newest);
    if partial {
        board.set("partial", true)
    }
    deliver(link, board);
}
fn meter(link: &mut Obj) -> Option<Obj> {
    let peer = link
        .clone()
        .try_cast::<godot::classes::Node>()
        .ok()?
        .get_multiplayer()?
        .get_multiplayer_peer()?;
    peer.is_class("GSSimMeteredPeer").then(|| peer.upcast())
}
#[godot_api(secondary)]
impl GSSimServerClientLink {
    #[func(gd_self)]
    fn _reset_scoreboard_state(this: Gd<Self>) {
        reset(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _on_scoreboard(this: Gd<Self>, _peer_id: i64, payload: VarDictionary) {
        let mut link = this.upcast::<Object>();
        if payload.contains_key("pages") {
            page(&mut link, payload);
            return;
        }
        let held = link.get("scoreboard").to::<VarDictionary>();
        if payload.contains_key("seq")
            && held.contains_key("seq")
            && int(&payload, "seq", 0) <= int(&held, "seq", 0)
        {
            return;
        }
        deliver(&mut link, payload);
    }
    #[func(gd_self)]
    fn _on_scoreboard_page(this: Gd<Self>, payload: VarDictionary) {
        page(&mut this.upcast(), payload)
    }
    #[func(gd_self)]
    fn _on_chat_line(this: Gd<Self>, _peer_id: i64, payload: VarDictionary) {
        this.upcast::<Object>()
            .emit_signal("chat_received", vslice![payload]);
    }
    #[func(gd_self)]
    fn _send_heartbeat(this: Gd<Self>) {
        let mut link = this.upcast::<Object>();
        if !link.get("_connected").booleanize() {
            return;
        }
        let now = Time::singleton().get_ticks_msec() as i64;
        link.set("_ping_sent_ms", &now.to_variant());
        link.set(
            "_ping_sent_usec",
            &(Time::singleton().get_ticks_usec() as i64).to_variant(),
        );
        if let Some(mut meter) = meter(&mut link) {
            meter.call("request_flush_stamp", &[]);
        }
        let after = num(&link, "heartbeat_reliable_after_sec");
        let reliable =
            after > 0.0 && (now - whole(&link, "_heartbeat_answered_ms")) as f64 > after * 1000.0;
        reply(
            &mut link,
            &StringName::from("heartbeat"),
            vdict! {"t"=>now},
            if reliable { 0 } else { 1 },
        );
        let early = whole(&link, "_early_heartbeats");
        if early > 0 {
            link.set("_early_heartbeats", &(early - 1).to_variant());
            if early == 1
                && let Some(mut timer) = obj(&link, "_heartbeat")
            {
                timer.set("wait_time", &link.get("heartbeat_interval_sec"))
            }
        }
    }
    #[func(gd_self)]
    fn _on_heartbeat_ack(this: Gd<Self>, _peer_id: i64, payload: VarDictionary) {
        let mut link = this.upcast::<Object>();
        let sent = number(&payload, "t", -1.0) as i64;
        if sent < 0 {
            return;
        }
        let now = Time::singleton().get_ticks_msec() as i64;
        link.set("_heartbeat_answered_ms", &now.to_variant());
        let meter = meter(&mut link);
        let mut rtt = (now - sent) as f64;
        if sent == whole(&link, "_ping_sent_ms") {
            let from = whole(&link, "_ping_sent_usec")
                .max(meter.as_ref().map_or(0, |m| whole(m, "flush_usec")));
            rtt = (Time::singleton().get_ticks_usec() as i64 - from) as f64 / 1000.0;
        }
        let ms = rtt.round() as i64;
        link.set("_ping_ms", &ms.to_variant());
        reply(&mut link, &StringName::from("ping"), vdict! {"ms"=>ms}, 1);
        if let Some(mut meter) = meter {
            if rtt >= 0.0 {
                let before = num(&meter, "rtt_ms");
                if before >= 0.0 {
                    let jitter = num(&meter, "rtt_jitter_ms");
                    meter.set(
                        "rtt_jitter_ms",
                        &(jitter + ((rtt - before).abs() - jitter) * 0.25).to_variant(),
                    );
                }
                meter.set("rtt_ms", &rtt.to_variant());
            }
            if let Some(remote) = payload
                .get("sv")
                .and_then(|v| v.try_to::<VarDictionary>().ok())
            {
                meter.set("remote", &remote.duplicate_deep().to_variant());
                meter.set("remote_at_ms", &now.to_variant());
            }
        }
    }
    #[func(gd_self)]
    fn _on_cvars(this: Gd<Self>, _peer_id: i64, payload: VarDictionary) {
        let mut link = this.upcast::<Object>();
        let Ok(values) = payload
            .get("values")
            .map_or_else(|| Ok(VarDictionary::new()), |v| v.try_to::<VarDictionary>())
        else {
            return;
        };
        let before = link.get("replicated_cvars").to::<VarDictionary>();
        let mut next = if flag(&payload, "full", false) {
            VarDictionary::new()
        } else {
            before.duplicate_shallow()
        };
        let limit = whole(&link, "max_replicated_cvars");
        let names = whole(&link, "max_cvar_name_bytes");
        let bytes = whole(&link, "max_cvar_value_bytes");
        let mut changed = Vec::new();
        let mut skipped = PackedStringArray::new();
        for (key, raw) in values.iter_shared() {
            if !matches!(
                key.get_type(),
                VariantType::STRING | VariantType::STRING_NAME
            ) {
                continue;
            }
            let name = key.stringify();
            let label = name.to_string();
            if limit > 0 && next.len() as i64 >= limit && !next.contains_key(&name) {
                skipped.push(&GString::from(&format!(
                    "{} (max_replicated_cvars {limit})",
                    label.chars().take(64).collect::<String>()
                )));
                continue;
            }
            if label.is_empty() {
                continue;
            }
            if names > 0 && label.len() as i64 > names {
                skipped.push(&GString::from(&format!(
                    "{}... (max_cvar_name_bytes {names})",
                    label.chars().take(32).collect::<String>()
                )));
                continue;
            }
            let value = raw.stringify();
            if bytes > 0 && value.to_string().len() as i64 > bytes {
                skipped.push(&GString::from(&format!(
                    "{label} (max_cvar_value_bytes {bytes})"
                )));
                continue;
            }
            if before.get(&name).is_none_or(|v| v.stringify() != value) {
                changed.push(name.clone())
            }
            next.set(&name, &value);
        }
        link.set("replicated_cvars", &next.to_variant());
        if !skipped.is_empty() {
            let first: VarArray = skipped
                .as_slice()
                .iter()
                .take(8)
                .map(|s| s.to_variant())
                .collect();
            crate::log_line::line(
                "warn",
                "client",
                "replicated cvars skipped past a limit (0 = unlimited)",
                &vdict! {"skipped"=>skipped.len() as i64,"first"=>&first},
            );
        }
        for name in changed {
            link.emit_signal("replicated_cvar_changed", vslice![name, next.at(&name)]);
        }
    }
}
