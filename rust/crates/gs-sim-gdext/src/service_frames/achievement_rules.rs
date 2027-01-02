//! The catalogue's stat lists and point sums, the SQL store's save batch, and the reporter's queue and send.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{GSSimAchievementTrackerNode, Obj};

fn int_of(value: &Variant) -> i64 {
    value
        .try_to::<i64>()
        .or_else(|_| value.try_to::<f64>().map(|n| n as i64))
        .unwrap_or(0)
}

fn size_of(list: &Variant) -> i64 {
    int_of(&list.call("size", &[]))
}

#[godot_api(secondary)]
impl GSSimAchievementTrackerNode {
    /// `GSAchievement.watched_stats`: each rule's stat once, in order.
    #[func]
    fn entry_watched(requirements: AnyArray, mut out: Array<StringName>) {
        crate::calls::hit("GSSimAchievementTrackerNode.entry_watched");
        for rule in requirements.iter_shared() {
            let Ok(rule) = rule.try_to::<Obj>() else {
                continue;
            };
            let stat = rule.get("stat").to::<StringName>();
            if !out.iter_shared().any(|held| held == stat) {
                out.push(&stat);
            }
        }
    }

    /// `GSAchievementCatalogue.watched_stats`: the index's stats, sorted by their text. Godot orders
    /// `StringName`s by pointer, which differs between two processes.
    #[func]
    fn catalogue_watched(by_stat: VarDictionary, mut out: Array<StringName>) {
        crate::calls::hit("GSSimAchievementTrackerNode.catalogue_watched");
        let mut stats: Vec<StringName> = by_stat
            .keys_shared()
            .filter_map(|key| key.try_to_relaxed::<StringName>().ok())
            .collect();
        stats.sort_by_cached_key(|stat| stat.to_string());
        for stat in stats {
            out.push(&stat);
        }
    }

    /// `GSAchievementCatalogue.total_points`.
    #[func]
    fn catalogue_points(achievements: AnyArray) -> i64 {
        crate::calls::hit("GSSimAchievementTrackerNode.catalogue_points");
        achievements
            .iter_shared()
            .filter_map(|entry| entry.try_to::<Obj>().ok())
            .map(|entry| int_of(&entry.get("points")))
            .sum()
    }

    /// `GSAchievementProgress.recount`'s sum, over what the catalogue still knows.
    #[func]
    fn unlocked_points(mut catalogue: Obj, unlocked: VarDictionary) -> i64 {
        crate::calls::hit("GSSimAchievementTrackerNode.unlocked_points");
        let mut total = 0;
        for id in unlocked.keys_shared() {
            if let Ok(entry) = catalogue.call("find", &[id]).try_to::<Obj>() {
                total += int_of(&entry.get("points"));
            }
        }
        total
    }

    /// `GSAchievementStoreSql._write`'s statements: the upserts, then the deletes of what is gone.
    /// A value JSON cannot carry is left out and told to the store's `_warn_skipped`.
    #[func]
    fn save_batch(
        mut store: Obj,
        mut schema: Obj,
        player: GString,
        progress: Obj,
        value_upsert: GString,
        unlock_insert: GString,
        now: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimAchievementTrackerNode.save_batch");
        let mut batch = VarArray::new();
        let mut row = |sql: &Variant, params: &VarArray| {
            batch.push(&varray![sql, params].to_variant());
        };
        let mut kept_stats = VarArray::new();
        let values = progress.get("values").to::<VarDictionary>();
        for (stat, amount) in values.iter_shared() {
            let amount = amount.try_to_relaxed::<f64>().unwrap_or(0.0);
            let name = stat.stringify();
            if !amount.is_finite() {
                let mut fields = VarDictionary::new();
                fields.set(
                    "player",
                    &GString::from(
                        player
                            .to_string()
                            .chars()
                            .take(16)
                            .collect::<String>()
                            .as_str(),
                    ),
                );
                fields.set("stat", &name);
                store.call("_warn_skipped", &[fields.to_variant()]);
                continue;
            }
            row(
                &value_upsert.to_variant(),
                &varray![&player, &name, amount, now],
            );
            kept_stats.push(&name.to_variant());
        }
        let mut kept_unlocks = VarArray::new();
        let unlocked = progress.get("unlocked").to::<VarDictionary>();
        for (id, at) in unlocked.iter_shared() {
            let id = id.stringify();
            row(
                &unlock_insert.to_variant(),
                &varray![&player, &id, int_of(&at)],
            );
            kept_unlocks.push(&id.to_variant());
        }
        // Deletes last; see the store's class note.
        for (table, column, kept) in [
            ("unlocks_table", "achievement", kept_unlocks),
            ("values_table", "stat", kept_stats),
        ] {
            let sql = schema.call(
                "delete_except",
                &[
                    store.get(table),
                    column.to_variant(),
                    (kept.len() as i64).to_variant(),
                ],
            );
            let mut params = varray![&player];
            params.extend_array(&kept);
            row(&sql, &params);
        }
        batch
    }
}

/// `GSAchievementReporter._send_all`: one batch at a time, waiting for each answer.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimUnlockSend {
    reporter: Option<Obj>,
    backbone: Option<Obj>,
    /// Unlocks the site accepted.
    #[var]
    total: i64,
    /// The refusal to hand back, or null.
    #[var]
    lost: Variant,
    /// Whether the send gave up with the rest still queued.
    #[var]
    stopped: bool,
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimUnlockSend {
    #[signal]
    fn done();

    /// Sends until the queue is empty or a request has to wait. True when it is over; else `done` follows.
    #[func]
    fn begin(&mut self, reporter: Obj, backbone: Obj) -> bool {
        crate::calls::hit("GSSimUnlockSend.begin");
        self.reporter = Some(reporter);
        self.backbone = Some(backbone);
        self.send()
    }

    #[func]
    fn answered(&mut self, result: Variant) {
        crate::calls::hit("GSSimUnlockSend.answered");
        if !self.settle(&result) || self.send() {
            self.base_mut().emit_signal("done", &[]);
        }
    }

    /// `GSAchievementReporter._holds`.
    #[func]
    fn holds(list: AnyArray, player: GString, key: GString) -> bool {
        crate::calls::hit("GSSimUnlockSend.holds");
        let (player, key) = (player.to_variant(), key.to_variant());
        list.iter_shared().any(|held| {
            held.try_to::<VarDictionary>().is_ok_and(|held| {
                held.get("player").as_ref() == Some(&player)
                    && held.get("key").as_ref() == Some(&key)
            })
        })
    }

    /// `GSAchievementReporter._trim`: drops the oldest past the limit. True when any were.
    #[func]
    fn trim(mut reporter: Obj) -> bool {
        crate::calls::hit("GSSimUnlockSend.trim");
        let queue = reporter.get("_queue");
        let limit = int_of(&reporter.get("queue_limit")).max(0);
        let over = size_of(&queue) - limit;
        if over <= 0 {
            return false;
        }
        for _ in 0..over {
            queue.call("remove_at", &[0_i64.to_variant()]);
        }
        let dropped = int_of(&reporter.get("dropped")) + over;
        reporter.set("dropped", &dropped.to_variant());
        true
    }
}

impl GSSimUnlockSend {
    /// True when nothing is waited for any more.
    fn send(&mut self) -> bool {
        let (Some(mut reporter), Some(mut backbone)) =
            (self.reporter.clone(), self.backbone.clone())
        else {
            return true;
        };
        loop {
            let queue = reporter.get("_queue");
            let held = size_of(&queue);
            if held == 0 {
                return true;
            }
            let most = int_of(&reporter.get("batch_limit")).max(1);
            let part = int_of(&reporter.get("_part"));
            let take = if part <= 0 { most } else { part.min(most) }.min(held);
            let sending = queue.call("slice", &[0_i64.to_variant(), take.to_variant()]);
            reporter.set("_sending", &sending);
            reporter.set("_queue", &queue.call("slice", &[take.to_variant()]));

            let mut body = VarDictionary::new();
            body.set("unlocks", &sending);
            let path = reporter.get("_unlock_path");
            let answer = backbone.call("post_integration", &[path, body.to_variant()]);
            if let Ok(mut state) = answer.try_to::<Obj>()
                && state.get_class() == "GDScriptFunctionState"
            {
                let then = Callable::from_object_method(&self.to_gd(), "answered");
                state.call("connect", &["completed".to_variant(), then.to_variant()]);
                return false;
            }
            if !self.settle(&answer) {
                return true;
            }
        }
    }

    /// Takes one answer. False when the send gives up.
    fn settle(&mut self, answer: &Variant) -> bool {
        let Some(mut reporter) = self.reporter.clone() else {
            return false;
        };
        let Ok(mut result) = answer.try_to::<Obj>() else {
            self.stopped = true;
            return false;
        };
        let sending = reporter.get("_sending");
        let count = size_of(&sending);
        let wrap = "Could not report achievement unlocks.".to_variant();

        if !result.get("ok").booleanize() {
            let failures = int_of(&reporter.get("failures")) + 1;
            reporter.set("failures", &failures.to_variant());
            let error = result.get("error");
            reporter.set("last_error", &error.stringify().to_variant());

            if reporter
                .call("should_retry", std::slice::from_ref(&error))
                .booleanize()
            {
                reporter.call("_put_back", &[]);
                reporter.call("_note_failing", &[]);
                self.lost = result.call("wrap", &[wrap]);
                self.stopped = true;
                return false;
            }

            let status = error
                .try_to::<Obj>()
                .map_or(0, |error| int_of(&error.get("http_status")));
            let invalid = matches!(status, 400 | 413 | 422);
            let refused = int_of(&reporter.get("_refused_run")) + 1;
            reporter.set("_refused_run", &refused.to_variant());
            let most = int_of(&reporter.get("_refused_limit"));
            if invalid && count > 1 && refused <= most {
                reporter.set("_part", &(count / 2).to_variant());
                reporter.call("_put_back", &[]);
                return true;
            }

            reporter.call("_report_lost", &[]);
            self.lost = result.call("wrap", &[wrap]);
            if !invalid {
                self.stopped = true;
                return false;
            }
            reporter.call("_widen", &[]);
            return true;
        }

        reporter.call("_report_refused", std::slice::from_ref(answer));
        reporter.set("_refused_run", &0_i64.to_variant());
        let sent = int_of(&reporter.get("sent")) + count;
        reporter.set("sent", &sent.to_variant());
        self.total += count;
        // A new array: the client may still hold the one it was given.
        reporter.set(
            "_sending",
            &sending.call("slice", &[0_i64.to_variant(), 0_i64.to_variant()]),
        );
        reporter.call("_widen", &[]);
        true
    }
}
