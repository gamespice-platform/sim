//! `GSSimStatsBoard`: the base class of `GSGameStatsBoard`. It makes every seat's Tab board stats from the tracker's
//! own tables. The script keeps the feed and the lifetime baselines, which arrive once per join.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use crate::game_frame::{float, obj};
use crate::net_glue::whole;
use crate::stock::Stock;
use godot::builtin::VariantOperator;
use godot::classes::{Engine, Script};
use godot::prelude::*;

type Obj = Gd<Object>;

static MODULE: Stock = Stock::new(
    "gs_game_module.gd",
    &["_game_board_fields", "_game_board_extra"],
);
static FEED: Stock = Stock::new(
    "gs_game_stats_feed.gd",
    &["key_for", "active_tracker", "_tracker"],
);
#[cfg(feature = "rank")]
static TRACKER: Stock = Stock::new("gs_stats_tracker.gd", &["has_player", "session_values"]);
static SCHEMA: Stock = Stock::new("gs_stats_schema.gd", &["ids", "find", "_reindex"]);
static VALUES: Stock = Stock::new(
    "gs_stats_values.gd",
    &["has", "get_value", "merge_from", "duplicate_values"],
);
static DEF: Stock = Stock::new("gs_stats_def.gd", &["format_value", "merge"]);

thread_local! {
    static REGISTRY: Option<Gd<Script>> =
        try_load::<Script>("res://addons/gs_core/core/gs_registry.gd").ok();
}

/// One stat a player may see.
struct Column {
    def: Obj,
    id: StringName,
    /// The stock definition's own text and merge rule; None asks the definition.
    stock: Option<Text>,
}

struct Text {
    format: GString,
    unit: GString,
    kind: i64,
}

/// The listed stats, read once per frame however many seats the board has.
#[derive(Default)]
struct Listed {
    of: Option<(InstanceId, u64)>,
    columns: Vec<Column>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimStatsBoard {
    /// The module whose `_game_board_*` hooks go first, by instance id: it owns this board. 0 for none.
    #[var]
    module_id: i64,
    listed: Listed,
    base: Base<RefCounted>,
}

fn stock(rule: &Stock, of: &Obj) -> bool {
    rule.extends(of) && rule.own(of) == 0
}

fn entry(table: &Variant, key: &Variant) -> Option<Variant> {
    if table.is_nil() {
        return None;
    }
    let found = table.call("get", std::slice::from_ref(key));
    (!found.is_nil()).then_some(found)
}

fn tracker_of(feed: &mut Obj) -> Option<Obj> {
    if !FEED.extends(feed) || FEED.own(feed) & 6 != 0 {
        return feed.call("active_tracker", &[]).try_to().ok();
    }
    let found = obj(feed, "tracker").or_else(|| {
        let services = REGISTRY.with(|script| Some(script.as_ref()?.get("_services")))?;
        entry(
            &services,
            &StringName::from("gs_stats_tracker").to_variant(),
        )?
        .try_to::<Obj>()
        .ok()
        .filter(|service| service.is_instance_valid())
    })?;
    (found.has_method("begin") && found.has_method("end")).then_some(found)
}

fn key_of(feed: &mut Obj, session: &Obj) -> StringName {
    let asked = feed
        .get("player_key_fn")
        .try_to::<Callable>()
        .is_ok_and(|key| key.is_valid());
    if !asked
        && FEED.extends(feed)
        && FEED.own(feed) & 1 == 0
        && let Some(known) = entry(&feed.get("_keys"), &session.get("userid"))
    {
        return StringName::from(&known.stringify());
    }
    // A stock feed only forwards to its callable, so a native one is reached without a script call.
    if asked
        && FEED.extends(feed)
        && FEED.own(feed) & 1 == 0
        && let Ok(ask) = feed.get("player_key_fn").try_to::<Callable>()
    {
        return StringName::from(&ask.call(&[session.to_variant()]).stringify());
    }
    StringName::from(&feed.call("key_for", &[session.to_variant()]).stringify())
}

/// The seat's set for this game; None when the tracker has no such player.
fn values_of(tracker: &mut Obj, key: &StringName) -> Option<Obj> {
    #[cfg(feature = "rank")]
    if stock(&TRACKER, tracker) {
        entry(&tracker.get("_players"), &key.to_variant())?;
        crate::stat_tally::tracker::settle(tracker, key);
        let row = entry(&tracker.get("_players"), &key.to_variant())?;
        return entry(&row, &"session".to_variant())?.try_to().ok();
    }
    if !tracker.call("has_player", &[key.to_variant()]).booleanize() {
        return None;
    }
    tracker
        .call("session_values", &[key.to_variant()])
        .try_to()
        .ok()
}

/// A set's figure for `id`; None when it has none.
fn figure(set: &mut Obj, id: &StringName) -> Option<f64> {
    if stock(&VALUES, set) {
        return entry(&set.get("values"), &id.to_variant()).map(|v| float(&v));
    }
    set.call("has", &[id.to_variant()])
        .booleanize()
        .then(|| float(&set.call("get_value", &[id.to_variant()])))
}

fn defs(schema: &mut Obj) -> Vec<Obj> {
    if stock(&SCHEMA, schema) {
        let stats = schema.get("stats");
        return (0..crate::net_glue::len(&stats))
            .filter_map(|i| crate::net_glue::at(&stats, i).try_to().ok())
            .collect();
    }
    let ids = schema.call("ids", &[]);
    (0..crate::net_glue::len(&ids))
        .filter_map(|i| {
            let id = StringName::from(&crate::net_glue::at(&ids, i).stringify());
            schema.call("find", &[id.to_variant()]).try_to().ok()
        })
        .collect()
}

impl Column {
    fn read(def: Obj) -> Option<Self> {
        let hidden = !def.get("visible").booleanize()
            || !def.get("derived").is_nil()
            || def.get("column").stringify() == "hidden";
        if hidden {
            return None;
        }
        let stock = stock(&DEF, &def).then(|| Text {
            format: GString::from(&format!("%.{}f", whole(&def, "decimals"))),
            unit: def.get("unit").stringify(),
            kind: whole(&def, "kind"),
        });
        Some(Self {
            id: StringName::from(&def.get("id").stringify()),
            stock,
            def,
        })
    }

    fn text(&mut self, value: f64) -> Variant {
        let Some(stock) = &self.stock else {
            return self.def.call("format_value", &[value.to_variant()]);
        };
        // The engine's own `%`, so a figure reads as it does everywhere else.
        let text = stock
            .format
            .to_variant()
            .evaluate(&value.to_variant(), VariantOperator::MODULO)
            .map(|text| text.stringify())
            .unwrap_or_default();
        if stock.unit.is_empty() {
            text.to_variant()
        } else {
            GString::from(&format!("{text} {}", stock.unit)).to_variant()
        }
    }

    /// The lifetime figure once this game's is on top of it.
    fn merge(&mut self, held: f64, new: f64) -> f64 {
        let Some(stock) = &self.stock else {
            return float(&self.def.call("merge", vslice![held, new, true]));
        };
        match stock.kind {
            0 => held + new,
            2 => held.max(new),
            3 => held.min(new),
            _ => new,
        }
    }
}

#[godot_api]
impl GSSimStatsBoard {
    /// The snapshot keys for one seat, `st_<id>` and `lt_<id>`; empty when there is no tracker or session.
    #[func]
    fn fields(&mut self, session: Gd<Object>) -> VarDictionary {
        crate::calls::hit("GSSimStatsBoard.fields");
        let mut out = VarDictionary::new();
        let Some(mut feed) = self.feed() else {
            return out;
        };
        let Some(mut tracker) = tracker_of(&mut feed) else {
            return out;
        };
        let Some(mut schema) = obj(&tracker, "schema") else {
            return out;
        };
        let key = key_of(&mut feed, &session);
        let Some(mut mine) = values_of(&mut tracker, &key) else {
            return out;
        };
        let mut before = entry(&self.base().get("_baseline"), &session.get("userid"))
            .and_then(|set| set.try_to::<Obj>().ok());
        // A set with its own merge rule is asked for the merged set; the stock one is merged figure by figure.
        let mut merged = None;
        if let Some(set) = before.as_mut().filter(|set| !stock(&VALUES, set)) {
            let mut whole_life = set.call("duplicate_values", &[]).to::<Obj>();
            whole_life.call("merge_from", vslice![mine, schema]);
            merged = Some(whole_life);
        }
        self.list(&mut schema);
        for column in &mut self.listed.columns {
            let now = figure(&mut mine, &column.id);
            let life = if let Some(set) = merged.as_mut() {
                figure(set, &column.id)
            } else {
                match (before.as_mut().and_then(|set| figure(set, &column.id)), now) {
                    (Some(held), Some(new)) => Some(column.merge(held, new)),
                    (held, new) => held.or(new),
                }
            };
            if now.is_none() && (before.is_none() || life.is_none()) {
                continue;
            }
            let id = column.id.clone();
            out.set(
                &GString::from(&format!("st_{id}")),
                &column.text(now.unwrap_or(0.0)),
            );
            if before.is_some() {
                out.set(
                    &GString::from(&format!("lt_{id}")),
                    &column.text(life.unwrap_or(0.0)),
                );
            }
        }
        out
    }

    /// `{"stat_columns": [{key, title, column}]}` for the snapshot, or empty.
    #[func]
    fn extra(&mut self) -> VarDictionary {
        crate::calls::hit("GSSimStatsBoard.extra");
        let schema = self
            .feed()
            .and_then(|mut feed| tracker_of(&mut feed))
            .and_then(|tracker| obj(&tracker, "schema"));
        let Some(mut schema) = schema else {
            return VarDictionary::new();
        };
        self.list(&mut schema);
        if self.listed.columns.is_empty() {
            return VarDictionary::new();
        }
        let mut listed = VarArray::new();
        for Column { def, id, .. } in &self.listed.columns {
            listed.push(
                &vdict! {
                    "key" => &GString::from(&id.to_string()),
                    "title" => &def.get("display_name").stringify(),
                    "column" => &def.get("column").stringify()
                }
                .to_variant(),
            );
        }
        vdict! { "stat_columns" => &listed }
    }

    /// GameSpice Server's `scoreboard_fields`: the game's own columns first, then the stats it did not name itself.
    // On the Gd, not a borrow: the game's hook may read this board.
    #[func(gd_self)]
    fn row(mut this: Gd<Self>, session: Gd<Object>) -> VarDictionary {
        let module = this.bind().module_id;
        let mut own = hook(module, 1, &[session.to_variant()]);
        if !session.get("userid").is_nil() {
            let stats = this.bind_mut().fields(session);
            own.extend_dictionary(&stats, false);
        }
        own
    }

    /// What `GSGameModule._game_board_fields` answers when a module does not declare it, or calls `super`.
    #[func]
    fn columns(module: Gd<Object>, session: Option<Gd<Object>>) -> VarDictionary {
        crate::calls::hit("GSSimStatsBoard.columns");
        session.map_or_else(VarDictionary::new, |session| {
            super::columns::of(&module, &session)
        })
    }

    /// GameSpice Server's `scoreboard_extra`, the same way.
    #[func(gd_self)]
    fn head(mut this: Gd<Self>) -> VarDictionary {
        let module = this.bind().module_id;
        let mut own = hook(module, 2, &[]);
        let stats = this.bind_mut().extra();
        own.extend_dictionary(&stats, false);
        own
    }
}

/// The module's hook, asked only when the game has one. No borrow of the board is held meanwhile.
fn hook(module: i64, bit: u32, args: &[Variant]) -> VarDictionary {
    let module =
        InstanceId::try_from_i64(module).and_then(|id| Gd::<Object>::try_from_instance_id(id).ok());
    let Some(mut module) = module else {
        return VarDictionary::new();
    };
    if MODULE.own(&module) & bit == 0 {
        // The shipped games' own columns, unless the module declares the hook itself.
        let session = args.first().and_then(|v| v.try_to::<Obj>().ok());
        return session.map_or_else(VarDictionary::new, |session| {
            super::columns::of(&module, &session)
        });
    }
    let name = if bit == 1 {
        "_game_board_fields"
    } else {
        "_game_board_extra"
    };
    // A copy: the hook may hand out a dictionary the game keeps.
    module
        .call(name, args)
        .try_to::<VarDictionary>()
        .map(|own| own.duplicate_shallow())
        .unwrap_or_default()
}

impl GSSimStatsBoard {
    fn feed(&self) -> Option<Obj> {
        obj(&self.to_gd().upcast(), "feed")
    }

    fn list(&mut self, schema: &mut Obj) {
        let of = Some((
            schema.instance_id(),
            Engine::singleton().get_process_frames(),
        ));
        if self.listed.of != of {
            self.listed.columns = defs(schema).into_iter().filter_map(Column::read).collect();
            self.listed.of = of;
        }
    }
}
