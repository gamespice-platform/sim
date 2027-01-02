// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::classes::RefCounted;
use godot::prelude::*;
pub(super) fn uid(uid: &GString) -> GString {
    let raw = uid.to_string();
    let value = raw.trim();
    if value.is_empty() || value.starts_with("uid:") || value.starts_with("ip:") {
        return GString::from(value);
    }
    GString::from(&format!("uid:{value}"))
}
fn host(raw: &GString) -> GString {
    let value = raw.to_string();
    let value = value.trim();
    let value = value.strip_prefix("ip:").unwrap_or(value);
    #[cfg(feature = "net_history")]
    let host = crate::gs_core::transport::address(&GString::from(value), 0)
        .at("host")
        .stringify()
        .to_string();
    #[cfg(not(feature = "net_history"))]
    let host = {
        let address = value.split_once("://").map_or(value, |(_, h)| h);
        let address = address.split('/').next().unwrap_or_default();
        if let Some(host) = address.strip_prefix('[').and_then(|s| s.split_once(']')) {
            host.0.to_owned()
        } else if address.matches(':').count() == 1 {
            address.split(':').next().unwrap_or_default().to_owned()
        } else {
            address.to_owned()
        }
    };
    GString::from(&if host.is_empty() {
        value.to_lowercase()
    } else {
        host.to_lowercase()
    })
}
pub(super) fn address(address: &GString) -> GString {
    let host = host(address);
    if host.is_empty() {
        GString::new()
    } else {
        GString::from(&format!("ip:{host}"))
    }
}
pub(super) fn bannable(raw: &GString) -> bool {
    !matches!(
        host(raw).to_string().as_str(),
        "" | "unknown" | "127.0.0.1" | "::1" | "localhost"
    )
}
pub(super) fn describe(subject: &GString) -> GString {
    let value = subject.to_string();
    if let Some(uid) = value.strip_prefix("uid:") {
        GString::from(&format!("account {uid}"))
    } else if let Some(address) = value.strip_prefix("ip:") {
        GString::from(&format!("address {address}"))
    } else {
        subject.clone()
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimPunishmentSubject {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimPunishmentSubject {
    #[func]
    fn for_uid(value: GString) -> GString {
        uid(&value)
    }
    #[func]
    fn for_address(value: GString) -> GString {
        address(&value)
    }
    #[func]
    fn normalise_address(value: GString) -> GString {
        host(&value)
    }
    #[func]
    fn is_address(value: GString) -> bool {
        value.to_string().starts_with("ip:")
    }
    #[func]
    fn is_uid(value: GString) -> bool {
        value.to_string().starts_with("uid:")
    }
    #[func]
    fn is_bannable_address(value: GString) -> bool {
        bannable(&value)
    }
    #[func]
    fn describe(value: GString) -> GString {
        describe(&value)
    }
}
