//! Fatal Contact's host chores: the achievement file queue and a dead server's log.

use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAwardFiles {}

#[godot_api]
impl GSSimAwardFiles {
    /// Moves up to `count` saves out of `pending` (`player -> data`) as `[player, path, data]` rows;
    /// `store.path_for(player)` names the file.
    #[func]
    fn take(mut pending: VarDictionary, count: i64, mut store: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimAwardFiles.take");
        let mut batch = VarArray::new();
        let players: Vec<Variant> = pending.keys_array().iter_shared().collect();
        for player in players.into_iter().take(count.max(0) as usize) {
            let path = store.call("path_for", &[player.stringify().to_variant()]);
            if let Some(data) = pending.remove(&player) {
                let row: VarArray = [player, path, data].into_iter().collect();
                batch.push(&row.to_variant());
            }
        }
        batch
    }

    /// Reads the worker's reports (`{wrote, failed: [rows], why}`): a failed save goes into `refused` unless
    /// `pending` holds a newer one. Returns `{wrote, failed, why}` summed over the reports.
    #[func]
    fn tally(done: VarArray, pending: VarDictionary, mut refused: VarDictionary) -> VarDictionary {
        crate::calls::hit("GSSimAwardFiles.tally");
        let (mut wrote, mut failed, mut why) = (0i64, 0i64, Variant::nil());
        for report in done.iter_shared() {
            let Ok(report) = report.try_to::<VarDictionary>() else {
                continue;
            };
            wrote += report.get_or_nil("wrote").try_to::<i64>().unwrap_or(0);
            let Ok(rows) = report.get_or_nil("failed").try_to::<VarArray>() else {
                continue;
            };
            for row in rows
                .iter_shared()
                .filter_map(|r| r.try_to::<VarArray>().ok())
            {
                failed += 1;
                why = report.get_or_nil("why");
                if let (Some(player), Some(data)) = (row.get(0), row.get(2)) {
                    if !pending.contains_key(&player) {
                        refused.set(&player, &data);
                    }
                }
            }
        }
        let mut sums = VarDictionary::new();
        sums.set("wrote", wrote);
        sums.set("failed", failed);
        sums.set("why", &why);
        sums
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimExitLog {}

#[godot_api]
impl GSSimExitLog {
    /// The last three error lines of a server log, or its last three lines when it has none.
    #[func]
    fn tail(text: GString) -> PackedStringArray {
        crate::calls::hit("GSSimExitLog.tail");
        tail(&text.to_string())
            .into_iter()
            .map(GString::from)
            .collect()
    }
}

fn tail(text: &str) -> Vec<&str> {
    let is_error = |line: &&str| {
        line.starts_with("ERROR")
            || line.starts_with("SCRIPT ERROR")
            || line.contains("Parse Error")
    };
    let mut lines: Vec<&str> = text.split('\n').filter(is_error).map(str::trim).collect();
    if lines.is_empty() {
        lines = text.trim().split('\n').filter(|l| !l.is_empty()).collect();
    }
    lines.split_off(lines.len().saturating_sub(3))
}

#[cfg(test)]
mod tests {
    use super::tail;

    #[test]
    fn errors_come_first() {
        assert_eq!(
            tail("a\nERROR 1\nb\n SCRIPT\nERROR 2\n"),
            ["ERROR 1", "ERROR 2"]
        );
        assert_eq!(tail("a\nb\n\nc\nd\n"), ["b", "c", "d"]);
        assert!(tail("").is_empty());
    }
}
