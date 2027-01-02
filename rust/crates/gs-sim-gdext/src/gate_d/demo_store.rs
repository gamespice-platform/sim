//! gs-bot-record's stores, one call a batch: stamp the ids, build the rows, read a file's rows back. The script's
//! `_new_id`, `file_for`, `_file` and `_save` stay the store's hooks.

use godot::classes::{Json, Marshalls, Script};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDemoStore {}

type Obj = Gd<Object>;

/// `item` as an object of `class` or of a script that extends it.
fn episode(item: &Variant, class: &Gd<Script>) -> Option<Obj> {
    let object = item.try_to::<Obj>().ok()?;
    let mut script = object.get_script();
    while let Some(found) = script {
        if found == *class {
            return Some(object);
        }
        script = found.get_base_script();
    }
    None
}

fn new_id(store: &mut Obj) -> Variant {
    store.call("_new_id", &[])
}

fn ok(result: &Variant) -> Option<Variant> {
    let result = result.try_to::<Obj>().ok()?;
    result.get("ok").booleanize().then(|| result.get("value"))
}

#[godot_api]
impl GSSimDemoStore {
    /// Numbers `batch` into the memory store. The index of the first item that is no episode, or -1.
    #[func]
    fn memory_append(mut store: Obj, batch: VarArray, class: Gd<Script>) -> i64 {
        crate::calls::hit("GSSimDemoStore.memory_append");
        let mut kept = store
            .get("episodes")
            .try_to::<VarArray>()
            .unwrap_or_default();
        let mut next = store.get("_next_id").try_to::<i64>().unwrap_or_default();
        let mut refused = -1;
        for (i, item) in batch.iter_shared().enumerate() {
            let Some(mut object) = episode(&item, &class) else {
                refused = i as i64;
                break;
            };
            object.set("id", &next.to_variant());
            next += 1;
            kept.push(&item);
        }
        store.set("_next_id", &next.to_variant());
        refused
    }

    /// Numbers `batch` into the files its episodes belong to and saves those. The failed `GSResult` of a file, the
    /// index of the first item that is no episode, or -1.
    #[func]
    fn json_append(mut store: Obj, batch: VarArray, class: Gd<Script>) -> Variant {
        crate::calls::hit("GSSimDemoStore.json_append");
        let mut touched = VarDictionary::new();
        for (i, item) in batch.iter_shared().enumerate() {
            let Some(mut object) = episode(&item, &class) else {
                return (i as i64).to_variant();
            };
            let names = ["map_id", "map_version", "kind"].map(|name| object.get(name));
            let path = store.call("file_for", &names);
            let loaded = store.call("_file", std::slice::from_ref(&path));
            let Some(list) = ok(&loaded) else {
                return loaded;
            };
            let id = new_id(&mut store);
            object.set("id", &id);
            if let Ok(mut list) = list.try_to::<VarArray>()
                && !list.contains(&item)
            {
                list.push(&item);
            }
            touched.set(&path, true);
        }
        for path in touched.keys_array().iter_shared() {
            let saved = store.call("_save", std::slice::from_ref(&path));
            if ok(&saved).is_none() {
                return saved;
            }
        }
        (-1_i64).to_variant()
    }

    /// The episodes of a file's `rows`; `class` reads each dictionary.
    #[func]
    fn read_rows(rows: VarArray, mut class: Gd<Script>) -> VarArray {
        crate::calls::hit("GSSimDemoStore.read_rows");
        rows.iter_shared()
            .filter(|row| row.get_type() == VariantType::DICTIONARY)
            .map(|row| class.call("from_dictionary", std::slice::from_ref(&row)))
            .collect()
    }

    /// The SQL driver's `[sql, params]` statements for `batch`, or the index of the first item that is no episode.
    #[func]
    fn sql_rows(mut store: Obj, batch: VarArray, class: Gd<Script>, sql: GString) -> Variant {
        crate::calls::hit("GSSimDemoStore.sql_rows");
        let mut statements = VarArray::new();
        for (i, item) in batch.iter_shared().enumerate() {
            let Some(mut e) = episode(&item, &class) else {
                return (i as i64).to_variant();
            };
            let id = new_id(&mut store);
            e.set("id", &id);
            let mut params = VarArray::new();
            for name in [
                "id",
                "map_id",
                "map_version",
                "schema_id",
                "kind",
                "key",
                "day",
                "rate",
                "frame_size",
                "outcome",
            ] {
                params.push(&e.get(name));
            }
            params.push(&i64::from(e.get("verified").booleanize()).to_variant());
            params.push(&e.get("score"));
            params.push(&Json::stringify(&e.get("start")).to_variant());
            let ticks = e.get("ticks").try_to::<PackedFloat32Array>();
            let bytes = ticks.unwrap_or_default().to_byte_array();
            params.push(&Marshalls::singleton().raw_to_base64(&bytes).to_variant());
            statements.push(&varray![&sql, &params].to_variant());
        }
        statements.to_variant()
    }
}
