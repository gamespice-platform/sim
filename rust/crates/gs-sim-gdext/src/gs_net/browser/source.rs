//! Normalize a listing page into the existing typed target array. The
//! HTTP source owns pagination, while every page uses the same deduplication.
use super::{Obj, target};
use godot::{builtin::AnyArray, prelude::*};
fn port(value: Variant) -> i64 {
    match value.get_type() {
        VariantType::INT | VariantType::FLOAT => value.try_to_relaxed::<i64>().unwrap_or_default(),
        VariantType::STRING => value.stringify().to_string().parse().unwrap_or_default(),
        _ => 0,
    }
}
fn rows(doc: Variant) -> Option<AnyArray> {
    if let Ok(rows) = doc.try_to::<AnyArray>() {
        return Some(rows);
    }
    let fields = doc.try_to::<VarDictionary>().ok()?;
    ["data", "servers", "results", "items"]
        .into_iter()
        .find_map(|key| fields.get(key)?.try_to().ok())
}
fn collect(doc: Variant, out: AnyArray, mut seen: VarDictionary, mut script: Obj) {
    let Some(rows) = rows(doc) else { return };
    let mut list = out.to_variant();
    for value in rows.iter_shared() {
        let Ok(entry) = value.try_to::<VarDictionary>() else {
            continue;
        };
        let Some(address) = entry
            .get("host")
            .or_else(|| entry.get("address"))
            .or_else(|| entry.get("ip"))
        else {
            continue;
        };
        let address = address.stringify().to_string();
        let address = address.trim();
        if !target::plausible(address) {
            continue;
        }
        let game = port(entry.get("port").unwrap_or_default());
        if !(1..=65535).contains(&game) {
            continue;
        }
        let key = GString::from(format!("{address}:{game}").as_str());
        if seen.contains_key(&key) {
            continue;
        }
        let Ok(mut target) = script.call("new", &[]).try_to::<Obj>() else {
            continue;
        };
        target.set("address", &address.to_variant());
        target.set("port", &game.to_variant());
        let query = port(
            entry
                .get("queryPort")
                .or_else(|| entry.get("query_port"))
                .unwrap_or_default(),
        );
        if (1..=65535).contains(&query) && query != game {
            target.set("query_port", &query.to_variant());
        }
        target::protocols(&mut target, entry.get("protocols").unwrap_or_default());
        seen.set(&key, true);
        list.call("append", vslice![target]);
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBrowserSource {}
#[godot_api]
impl GSSimBrowserSource {
    #[func]
    fn _collect_listing(doc: Variant, out: AnyArray, seen: VarDictionary, factory: Obj) {
        collect(doc, out, seen, factory)
    }
    #[func]
    fn _total_pages(doc: Variant) -> i64 {
        doc.try_to::<VarDictionary>()
            .ok()
            .and_then(|row| row.get("pagination"))
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .and_then(|row| row.get("totalPages"))
            .map_or(1, |v| port(v).max(1))
    }
    #[func]
    fn _port(value: Variant) -> i64 {
        port(value)
    }
}
