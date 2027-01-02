//! Compute sort keys once per row. Favourites take precedence over the
//! selected ordering, and an address breaks ties across delivery orders.
use super::{Obj, Stock, entry, flag, obj, whole};
use godot::{builtin::AnyArray, classes::Resource, prelude::*};
static FILTER: Stock = Stock::new(
    "gs_browser_filter.gd",
    &["matches", "apply_sort", "_has_tag", "_best"],
);
static SAVED: Stock = Stock::new("gs_browser_favourites.gd", &["keys", "_ensure_loaded"]);
fn ping(ms: i64) -> f64 {
    if ms < 0 {
        0.25
    } else {
        (1. - ms as f64 / 300.).clamp(0., 1.)
    }
}
fn fill(players: i64, max: i64) -> f64 {
    if max <= 0 || players <= 0 {
        return 0.;
    }
    let ratio = (players as f64 / max as f64).clamp(0., 1.);
    if ratio <= 0.75 {
        ratio / 0.75
    } else {
        1. - 0.7 * (ratio - 0.75) / 0.25
    }
}
fn score(row: &Obj, friends: i64, party: i64, official: bool) -> f64 {
    if !entry::online(row) || entry::full(row) || entry::seats(row) < party.max(1) {
        return -1.;
    }
    0.35 * ping(whole(row, "ping_ms"))
        + 0.30 * fill(whole(row, "players"), whole(row, "max_players"))
        + 0.20 * friends.clamp(0, 3) as f64 / 3.
        + if official { 0.15 } else { 0. }
}
fn best(filter: &mut Obj, row: &Obj, key: &GString) -> f64 {
    if FILTER.own(filter) & 8 != 0 {
        return filter.call("_best", vslice![*row]).to();
    }
    let friends = filter
        .get("friend_counts")
        .to::<VarDictionary>()
        .get(key)
        .map_or(0, |v| v.to());
    let official = filter
        .get("official_keys")
        .to::<VarDictionary>()
        .contains_key(key);
    score(row, friends, whole(filter, "party_size"), official)
}
fn tag(filter: &mut Obj, row: &Obj, name: &GString) -> bool {
    if FILTER.own(filter) & 4 != 0 {
        return filter.call("_has_tag", vslice![*row, *name]).booleanize();
    }
    let wanted = name.to_string().to_lowercase();
    row.get("tags")
        .to::<PackedStringArray>()
        .as_slice()
        .iter()
        .any(|held| held.to_string().to_lowercase() == wanted)
}
fn matches(filter: &mut Obj, row: &Obj, saved: bool) -> bool {
    if !FILTER.extends(filter) || FILTER.own(filter) & 1 != 0 {
        return filter.call("matches", vslice![*row, saved]).booleanize();
    }
    if flag(filter, "online_only") && !entry::online(row) {
        return false;
    }
    let text = filter.get("text").stringify().to_string();
    if !text.is_empty() {
        let haystack = format!(
            "{} {} {}",
            row.get("name").stringify(),
            row.get("map").stringify(),
            row.get("game").stringify()
        );
        if !haystack.to_lowercase().contains(&text.to_lowercase()) {
            return false;
        }
    }
    let map = filter.get("map").stringify();
    if !map.is_empty()
        && map.to_string().to_lowercase() != row.get("map").stringify().to_string().to_lowercase()
    {
        return false;
    }
    for field in ["game_id", "version"] {
        let wanted = filter.get(field).stringify();
        if !wanted.is_empty() && wanted != row.get(field).stringify() {
            return false;
        }
    }
    let players = whole(row, "players");
    let max_ping = whole(filter, "max_ping");
    let ping = whole(row, "ping_ms");
    if players < whole(filter, "min_players")
        || flag(filter, "hide_empty") && players <= 0
        || flag(filter, "hide_full") && entry::full(row)
        || flag(filter, "hide_password") && entry::password(row)
        || max_ping > 0 && ping > max_ping
    {
        return false;
    }
    if !filter
        .get("tags_all")
        .to::<PackedStringArray>()
        .as_slice()
        .iter()
        .all(|name| tag(filter, row, name))
    {
        return false;
    }
    let any = filter.get("tags_any").to::<PackedStringArray>();
    any.is_empty() || any.as_slice().iter().any(|name| tag(filter, row, name))
}
struct Rank {
    row: Variant,
    key: String,
    favourite: bool,
    number: i64,
    text: String,
    score: f64,
}
fn sort(filter: &mut Obj, entries: AnyArray, saved: &VarDictionary) {
    if !FILTER.extends(filter) || FILTER.own(filter) & 2 != 0 {
        filter.call("apply_sort", vslice![entries, *saved]);
        return;
    }
    let mode = whole(filter, "sort");
    let first = flag(filter, "favourites_first") && !saved.is_empty();
    let mut ranks = Vec::with_capacity(entries.len());
    for value in entries.iter_shared() {
        let Ok(row) = value.try_to::<Obj>() else {
            return;
        };
        let key = entry::key(&row);
        let favourite = first && saved.contains_key(&key);
        let number = match mode {
            0 => {
                let n = whole(&row, "ping_ms");
                if n < 0 { 1 << 30 } else { n }
            }
            1 => -whole(&row, "players"),
            2 => whole(&row, "players"),
            5 => -entry::seats(&row),
            _ => 0,
        };
        let text = if matches!(mode, 3 | 4) {
            row.get(if mode == 3 { "name" } else { "map" })
                .stringify()
                .to_string()
                .to_lowercase()
        } else {
            String::new()
        };
        let score = if mode == 6 {
            best(filter, &row, &key)
        } else {
            0.
        };
        ranks.push(Rank {
            row: value,
            key: key.to_string(),
            favourite,
            number,
            text,
            score,
        });
    }
    ranks.sort_by(|a, b| {
        // Near-equal scores tie. Steps keep the order total, which sort_by needs.
        let step = |score: f64| (score * 1e5).round();
        let points = step(b.score).total_cmp(&step(a.score));
        b.favourite
            .cmp(&a.favourite)
            .then(a.number.cmp(&b.number))
            .then(a.text.cmp(&b.text))
            .then(points)
            .then(a.key.cmp(&b.key))
    });
    let mut out = entries.to_variant();
    for (index, rank) in ranks.into_iter().enumerate() {
        out.call("set", vslice![index as i64, rank.row]);
    }
}
pub(super) fn filtered(browser: &Obj) -> AnyArray {
    let Some(mut filter) = obj(browser, "filter") else {
        return crate::any_dict::no_array();
    };
    let Some(mut saved) = obj(browser, "favourites") else {
        return crate::any_dict::no_array();
    };
    if !flag(&saved, "_loaded") || SAVED.own(&saved) != 0 {
        saved.call("_ensure_loaded", &[]);
    }
    let keys = if SAVED.own(&saved) & 1 != 0 {
        saved.call("keys", &[]).to::<VarDictionary>()
    } else {
        saved.get("_favourites").to::<VarDictionary>()
    };
    let entries = browser.get("_entries").to::<VarDictionary>();
    let mut rows = browser.get("_ordered_rows");
    rows.call("clear", &[]);
    for key in browser.get("_order").to::<Array<GString>>().iter_shared() {
        let Some(row) = entries.get(&key).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        if matches(&mut filter, &row, keys.contains_key(&key)) {
            rows.call("append", vslice![row]);
        }
    }
    let out = rows.call("duplicate", &[]).to::<AnyArray>();
    sort(&mut filter, out.clone(), &keys);
    out
}
#[derive(GodotClass)]
#[class(base=Resource,init,tool)]
pub struct GSSimBrowserFilter {}
#[godot_api]
impl GSSimBrowserFilter {
    #[func(gd_self)]
    fn matches(this: Gd<Self>, entry: Obj, #[opt(default = false)] is_favourite: bool) -> bool {
        let _entered = crate::stock::entered(&this, "matches");
        matches(&mut this.upcast(), &entry, is_favourite)
    }
    #[func(gd_self)]
    fn apply_sort(
        this: Gd<Self>,
        entries: AnyArray,
        #[opt(default=crate::any_dict::Opt(VarDictionary::new()))] favourites: crate::any_dict::Opt<
            VarDictionary,
        >,
    ) {
        let _entered = crate::stock::entered(&this, "apply_sort");
        sort(&mut this.upcast(), entries, &favourites.0)
    }
    #[func(gd_self)]
    fn _has_tag(this: Gd<Self>, entry: Obj, name: GString) -> bool {
        let _entered = crate::stock::entered(&this, "_has_tag");
        tag(&mut this.upcast(), &entry, &name)
    }
    #[func(gd_self)]
    fn _best(this: Gd<Self>, entry: Obj) -> f64 {
        let _entered = crate::stock::entered(&this, "_best");
        best(&mut this.upcast(), &entry, &entry::key(&entry))
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimBrowserScore {}
#[godot_api]
impl GSSimBrowserScore {
    #[func]
    fn score(
        entry: Obj,
        #[opt(default = 0)] friends: i64,
        #[opt(default = 1)] party_size: i64,
        #[opt(default = false)] official: bool,
    ) -> f64 {
        score(&entry, friends, party_size, official)
    }
    #[func]
    fn ping_part(ping_ms: i64) -> f64 {
        ping(ping_ms)
    }
    #[func]
    fn fill_part(players: i64, max_players: i64) -> f64 {
        fill(players, max_players)
    }
}
