//! Reads over a weapon spawner's live items.

use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpawnerRead {}

#[godot_api]
impl GSSimSpawnerRead {
    /// Items in `live` (`instance -> {site, ..}`) at `site`, or all of them when `site` is empty.
    #[func]
    fn alive(live: VarDictionary, site: StringName) -> i64 {
        crate::calls::hit("GSSimSpawnerRead.alive");
        if site.is_empty() {
            return live.len() as i64;
        }
        live.values_array()
            .iter_shared()
            .filter_map(|item| item.try_to::<VarDictionary>().ok())
            .filter(|item| {
                let of = item.get_or_nil("site").try_to_relaxed::<StringName>();
                of.is_ok_and(|of| of == site)
            })
            .count() as i64
    }
}
