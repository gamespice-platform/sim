//! The list key uses the game port. The query endpoint may move independently.
use super::{Obj, Stock, error, flag, obj, whole};
use godot::{
    classes::{Engine, Os},
    prelude::*,
};
static TARGET: Stock = Stock::new(
    "gs_browser_target.gd",
    &[
        "key",
        "effective_query_port",
        "query_host",
        "may_speak_dqp",
        "join_address",
    ],
);
pub(super) fn key(target: &Obj) -> GString {
    if TARGET.own(target) & 1 != 0 {
        return target.clone().call("key", &[]).to();
    }
    GString::from(
        format!(
            "{}:{}",
            target.get("address").stringify(),
            whole(target, "port")
        )
        .as_str(),
    )
}
pub(super) fn port(target: &Obj) -> i64 {
    if TARGET.own(target) & 2 != 0 {
        return target.clone().call("effective_query_port", &[]).to();
    }
    let port = whole(target, "query_port");
    if port > 0 {
        port
    } else {
        whole(target, "port")
    }
}
fn host(target: &Obj) -> GString {
    if TARGET.own(target) & 4 != 0 {
        return target.clone().call("query_host", &[]).to();
    }
    let url = target.get("websocket_url").stringify().to_string();
    if url.is_empty() {
        return target.get("address").to();
    }
    let host = url
        .split_once("://")
        .map_or(url.as_str(), |(_, s)| s)
        .split('/')
        .next()
        .unwrap_or_default();
    if let Some(rest) = host.strip_prefix('[') {
        return GString::from(rest.split_once(']').map_or("", |(s, _)| s));
    }
    GString::from(if host.matches(':').count() == 1 {
        host.split_once(':').unwrap().0
    } else {
        host
    })
}
pub(super) fn address(target: &Obj) -> GString {
    if TARGET.own(target) & 16 != 0 {
        return target.clone().call("join_address", &[]).to();
    }
    let address = target.get("address").stringify().to_string();
    if address.contains(':') {
        GString::from(format!("[{address}]:{}", whole(target, "port")).as_str())
    } else {
        key(target)
    }
}
fn may_speak(target: &Obj) -> bool {
    if TARGET.own(target) & 8 != 0 {
        return target.clone().call("may_speak_dqp", &[]).booleanize();
    }
    let names = target.get("protocols").to::<PackedStringArray>();
    names.is_empty()
        || names.as_slice().iter().any(|name| {
            matches!(
                name.to_string().as_str(),
                "dqp" | "dqp_web" | "dqp-ws" | "dqp_ws" | "ws" | "websocket"
            )
        })
}
pub(super) fn plausible(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && !host.starts_with(['.', '-'])
        && !host.ends_with('.')
        && host.bytes().any(|b| b.is_ascii_alphanumeric())
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':' | b'%'))
}
pub(super) fn protocols(target: &mut Obj, names: Variant) {
    let values = if let Ok(array) = names.try_to::<godot::builtin::AnyArray>() {
        array
            .iter_shared()
            .filter(|v| matches!(v.get_type(), VariantType::STRING | VariantType::STRING_NAME))
            .map(|v| v.stringify())
            .collect::<Vec<_>>()
    } else if let Ok(array) = names.try_to::<PackedStringArray>() {
        array.as_slice().to_vec()
    } else {
        Vec::new()
    };
    let mut held = PackedStringArray::new();
    for name in values {
        let name = GString::from(name.to_string().trim().to_lowercase().as_str());
        if !name.is_empty() && !held.as_slice().contains(&name) {
            held.push(&name);
        }
    }
    target.set("protocols", &held.to_variant());
}
pub(super) fn loopback(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    let host = host.strip_prefix('[').unwrap_or(&host);
    let host = host.strip_suffix(']').unwrap_or(host);
    matches!(host, "localhost" | "::1" | "0.0.0.0")
        || host.ends_with(".localhost")
        || host.starts_with("127.")
}
pub(super) fn location(field: &str) -> GString {
    if !Os::singleton().has_feature("web") {
        return GString::new();
    }
    let Some(mut bridge) = Engine::singleton().get_singleton("JavaScriptBridge") else {
        return GString::new();
    };
    let Ok(location) = bridge
        .call("get_interface", vslice!["location"])
        .try_to::<Obj>()
    else {
        return GString::new();
    };
    location.get(field).try_to().unwrap_or_default()
}
pub(super) fn page_host(_browser: &Obj) -> GString {
    location("hostname")
}
pub(super) fn refusal(target: Option<&Obj>, has_udp: bool, page: &GString) -> Option<Obj> {
    let Some(target) = target else {
        return error("invalid", "No target.", "");
    };
    if !has_udp && target.get("websocket_url").stringify().is_empty() && !may_speak(target) {
        let names = target
            .get("protocols")
            .to::<PackedStringArray>()
            .as_slice()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("/")
            .to_uppercase();
        return error(
            "unsupported",
            &format!(
                "This server answers only {names}, which needs UDP this platform does not have."
            ),
            "",
        );
    }
    if !page.is_empty()
        && !loopback(&page.to_string())
        && loopback(&host(target).to_string())
        && !flag(target, "typed")
    {
        return error(
            "unsupported",
            "A loopback address is this visitor's own machine, not a server this page lists.",
            "",
        );
    }
    None
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBrowserTarget {}
#[godot_api]
impl GSSimBrowserTarget {
    #[func(gd_self)]
    fn key(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "key");
        key(&this.upcast())
    }
    #[func(gd_self)]
    fn query_host(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "query_host");
        host(&this.upcast())
    }
    #[func(gd_self)]
    fn effective_query_port(this: Gd<Self>) -> i64 {
        let _entered = crate::stock::entered(&this, "effective_query_port");
        port(&this.upcast())
    }
    #[func(gd_self)]
    fn may_speak_dqp(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "may_speak_dqp");
        may_speak(&this.upcast())
    }
    #[func(gd_self)]
    fn join_address(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "join_address");
        address(&this.upcast())
    }
    #[func]
    fn is_plausible_host(host: GString) -> bool {
        plausible(&host.to_string())
    }
    #[func(gd_self)]
    fn set_protocols(this: Gd<Self>, names: Variant) {
        protocols(&mut this.upcast(), names)
    }
    #[func]
    fn is_loopback_host(host: GString) -> bool {
        loopback(&host.to_string())
    }
}
