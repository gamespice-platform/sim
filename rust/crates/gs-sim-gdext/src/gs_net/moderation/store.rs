//! File and shared-cache wire formats. A layered store's asynchronous local and
//! remote calls still resume through its await points.
use super::{Obj, Script, Stock, fail, field, now, obj, record, success, table};
use godot::classes::{DirAccess, FileAccess, Json, RefCounted};
use godot::prelude::*;
static FILE: Stock = Stock::new("gs_punishment_store_file.gd", &["_flush", "_set_aside"]);
static LAYER: Stock = Stock::new(
    "gs_punishment_store_layered.gd",
    &[
        "_restore",
        "_save",
        "_cache_file",
        "_cache_text",
        "_read_records",
        "_is_remote_only",
        "_refuse",
    ],
);
thread_local! {
 static PATHS:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_paths.gd").ok();
 static WEB:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_web.gd").ok();
}
fn text(data: &VarDictionary) -> GString {
    Json::stringify_ex(&data.to_variant()).indent("  ").done()
}
fn write(path: &GString, data: &GString) -> Option<Obj> {
    PATHS.with(|s| {
        s.as_ref()?
            .clone()
            .call("write_text", vslice![*path, *data])
            .try_to()
            .ok()
    })
}
fn sync() {
    WEB.with(|s| {
        if let Some(web) = s {
            web.clone().call("sync_filesystem", &[]);
        }
    })
}
fn set_aside(store: &mut Obj) -> Option<Obj> {
    if !store.get("_unread").booleanize() {
        return success(true.to_variant());
    }
    let path = store.get("path").stringify();
    let copy = GString::from(&format!("{path}.unreadable-{}", now()));
    let error = DirAccess::copy_absolute(&path, &copy);
    if error.ord() != 0 {
        return fail(
            "io",
            "Refusing to write over a moderation file that could not be read or copied.",
            &godot::global::error_string(i64::from(error.ord())).to_string(),
        );
    }
    store.set("_unread", &false.to_variant());
    store.call("_log_unreadable", vslice![copy]);
    success(true.to_variant())
}
fn records(store: &Obj, key: &str) -> VarArray {
    let mut out = VarArray::new();
    for value in table(store, key).values_array().iter_shared() {
        if let Ok(record) = value.try_to::<Obj>() {
            out.push(&record::encode(&record).to_variant())
        }
    }
    out
}
fn flush(store: &mut Obj) -> Option<Obj> {
    let kept = if FILE.own(store) & 2 != 0 {
        store.call("_set_aside", &[]).try_to().ok()?
    } else {
        set_aside(store)?
    };
    if !kept.get("ok").booleanize() {
        return Some(kept);
    }
    let data = vdict! {"format_version"=>1i64,"written_at"=>now(),"punishments"=>&records(store,"_records")};
    let mut written = write(&store.get("path").stringify(), &text(&data))?;
    if !written.get("ok").booleanize() {
        return written
            .call("wrap", vslice!["Could not write the moderation file."])
            .try_to()
            .ok();
    }
    let writes = (field(store, "writes") + 1).to_variant();
    store.set("writes", &writes);
    sync();
    success((table(store, "_records").len() as i64).to_variant())
}
fn cache(store: &mut Obj) -> GString {
    if LAYER.own(store) & 4 != 0 {
        return store.call("_cache_file", &[]).stringify();
    }
    let path = store.get("cache_path").stringify();
    if !path.is_empty() {
        return path;
    }
    if let Some(local) = obj(store, "local")
        && FILE.extends(&local)
    {
        return GString::from(&format!(
            "{}.shared.json",
            local.get("path").stringify().get_basename()
        ));
    }
    GString::from("user://moderation.shared.json")
}
fn cache_text(store: &mut Obj) -> GString {
    if LAYER.own(store) & 8 != 0 {
        return store.call("_cache_text", &[]).stringify();
    }
    text(&vdict! {"remote"=>&records(store,"_remote"),"pending"=>&records(store,"_pending")})
}
fn load_records(value: &Variant, mut into: VarDictionary) {
    let Ok(entries) = value.try_to::<godot::builtin::AnyArray>() else {
        return;
    };
    for entry in entries.iter_shared() {
        let Ok(data) = entry.try_to::<VarDictionary>() else {
            continue;
        };
        let Some(record) = record::decode(&data) else {
            continue;
        };
        if record::validate(&record).is_some_and(|v| v.get("ok").booleanize()) {
            into.set(&record.get("id"), &record)
        }
    }
}
fn restore(store: &mut Obj) {
    if store.get("_restored").booleanize() || obj(store, "remote").is_none() {
        return;
    }
    store.set("_restored", &true.to_variant());
    let file = cache(store);
    if !FileAccess::file_exists(&file) {
        return;
    }
    let result = PATHS.with(|path| {
        path.as_ref()?
            .clone()
            .call("read_text", vslice![file])
            .try_to::<Obj>()
            .ok()
    });
    let parsed = result.filter(|r| r.get("ok").booleanize()).and_then(|r| {
        Json::parse_string(&r.get("_value").stringify())
            .try_to::<VarDictionary>()
            .ok()
    });
    let Some(parsed) = parsed else {
        store.call(
            "_log_cache",
            vslice![
                "the kept copy of the shared list is unreadable",
                vdict! {"path"=>&file}
            ],
        );
        return;
    };
    for (from, to) in [("remote", "_remote"), ("pending", "_pending")] {
        let value = parsed.get(from).unwrap_or_default();
        let target = table(store, to);
        if LAYER.own(store) & 16 != 0 {
            store.call("_read_records", vslice![value, target]);
        } else {
            load_records(&value, target)
        }
    }
    let text = cache_text(store);
    store.set("_saved", &text.to_variant());
}
fn save(store: &mut Obj) {
    if !store.get("_restored").booleanize() {
        return;
    }
    let text = cache_text(store);
    if store.get("_saved").stringify() == text {
        return;
    }
    let Some(result) = write(&cache(store), &text) else {
        return;
    };
    if !result.get("ok").booleanize() {
        let why = obj(&result, "error")
            .map(|error| error.get("message"))
            .unwrap_or_default();
        store.call(
            "_log_cache",
            vslice![
                "the shared list could not be kept for the next start",
                vdict! {"why"=>&why}
            ],
        );
        return;
    }
    store.set("_saved", &text.to_variant());
    sync()
}
fn remote_only(store: &Obj, id: &GString) -> bool {
    let prefix = store.get("remote_id_prefix").stringify();
    !prefix.is_empty() && id.to_string().starts_with(&prefix.to_string())
}
fn refusal() -> Option<Obj> {
    fail(
        "forbidden",
        "That was issued on the shared list, so it is changed there.",
        "",
    )
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimPunishmentStore {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimPunishmentStore {
    #[func(gd_self)]
    fn _put_file(this: Gd<Self>, punishment: Option<Obj>) -> Option<Obj> {
        let Some(item) = punishment else {
            return fail("invalid", "No punishment to store.", "");
        };
        let valid = record::validate(&item)?;
        if !valid.get("ok").booleanize() {
            return Some(valid);
        }
        let mut store = this.upcast::<Object>();
        let mut map = table(&store, "_records");
        let key = item.get("id");
        let previous = map.get(&key);
        map.set(&key, &item);
        let result = if FILE.own(&store) & 1 != 0 {
            store.call("_flush", &[]).try_to().ok()
        } else {
            flush(&mut store)
        };
        if !result.as_ref().is_some_and(|r| r.get("ok").booleanize()) {
            if let Some(previous) = previous {
                map.set(&key, &previous)
            } else {
                map.remove(&key);
            }
        }
        result
    }
    #[func(gd_self)]
    fn _set_aside(this: Gd<Self>) -> Option<Obj> {
        set_aside(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _flush(this: Gd<Self>) -> Option<Obj> {
        flush(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _cache_file(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "_cache_file");
        cache(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _restore(this: Gd<Self>) {
        restore(&mut this.upcast())
    }
    #[func]
    fn _read_records(&self, entries: Variant, into: VarDictionary) {
        load_records(&entries, into)
    }
    #[func(gd_self)]
    fn _cache_text(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "_cache_text");
        cache_text(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _save(this: Gd<Self>) {
        save(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _is_remote_only(this: Gd<Self>, id: GString) -> bool {
        remote_only(&this.upcast(), &id)
    }
    #[func]
    fn _refuse(&self) -> Option<Obj> {
        refusal()
    }
    #[func(gd_self)]
    fn _check_put(this: Gd<Self>, punishment: Option<Obj>) -> Option<Obj> {
        let Some(item) = punishment else {
            return fail("invalid", "No punishment to store.", "");
        };
        let mut store = this.upcast::<Object>();
        let id = item.get("id").stringify();
        let hooks = LAYER.own(&store);
        let remote = if hooks & 32 != 0 {
            store.call("_is_remote_only", vslice![id]).booleanize()
        } else {
            remote_only(&store, &id)
        };
        if remote {
            return if hooks & 64 != 0 {
                store.call("_refuse", &[]).try_to().ok()
            } else {
                refusal()
            };
        }
        if obj(&store, "local").is_none() {
            return fail("state", "A layered punishment store needs a local one.", "");
        }
        if hooks & 1 != 0 {
            store.call("_restore", &[]);
        } else {
            restore(&mut store)
        }
        None
    }
    #[func(gd_self)]
    fn _offer_copy(this: Gd<Self>, punishment: Obj) -> Option<Obj> {
        let store = this.upcast::<Object>();
        let mut remote = obj(&store, "remote")?;
        if !remote.call("is_writable", &[]).booleanize() {
            return None;
        }
        let mut subject = punishment.get("subject").stringify();
        if let Ok(callback) = store.get("to_remote").try_to::<Callable>()
            && callback.is_valid()
        {
            subject = callback.call(vslice![subject]).stringify()
        }
        if subject.is_empty() {
            table(&store, "_pending").remove(&punishment.get("id"));
            return None;
        }
        let mut copy = record::decode(&record::encode(&punishment))?;
        copy.set("subject", &subject.to_variant());
        Some(copy)
    }
    #[func(gd_self)]
    fn _finish_offer(this: Gd<Self>, punishment: Obj, sent: Obj) {
        let mut store = this.upcast::<Object>();
        let id = punishment.get("id");
        if sent.get("ok").booleanize() {
            table(&store, "_pending").remove(&id);
            table(&store, "_remote").set(&id, &punishment);
            return;
        }
        let remote_failures = (field(&store, "remote_failures") + 1).to_variant();
        store.set(
            "remote_failures",
            &remote_failures,
        );
        table(&store, "_pending").set(&id, &punishment);
        let why = obj(&sent, "error")
            .map(|e| e.get("message"))
            .unwrap_or_default();
        store.call(
            "_log_cache",
            vslice![
                "a punishment was kept here but the shared list did not take it",
                vdict! {"id"=>&id,"why"=>&why}
            ],
        );
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimPunishmentSchema {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimPunishmentSchema {
    #[func]
    fn to_row(punishment: Obj) -> VarArray {
        let evidence = table(&punishment, "evidence");
        let extra = if evidence.is_empty() {
            GString::new()
        } else {
            Json::stringify(&evidence.to_variant())
        };
        varray![
            &punishment.get("id"),
            record::token(field(&punishment, "kind")),
            &punishment.get("subject"),
            &punishment.get("reason"),
            &punishment.get("issuer"),
            &punishment.get("issued_at"),
            &punishment.get("expires_at"),
            &punishment.get("scope"),
            &punishment.get("issuer_immunity"),
            i64::from(punishment.get("revoked").booleanize()),
            &punishment.get("revoked_by"),
            &punishment.get("revoked_at"),
            &punishment.get("revoke_reason"),
            &extra
        ]
    }
}
