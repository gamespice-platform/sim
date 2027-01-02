//! A kill's medals (fc_awards.gd `MedalBook`): judged by the book's own thresholds, its memory kept in the book.

use godot::prelude::*;

use super::int;

/// `FcAwards.Medal`.
const FIRST_BLOOD: i64 = 0;
const HEADSHOT: i64 = 1;
const DOUBLE_KILL: i64 = 2;
const TRIPLE_KILL: i64 = 3;
const MULTI_KILL: i64 = 4;
const REVENGE: i64 = 5;
const SHUTDOWN: i64 = 6;
const POINT_BLANK: i64 = 7;
const NO_SCOPE: i64 = 8;
const LONG_SHOT: i64 = 9;
const NEMESIS: i64 = 10;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcMedals {}

#[godot_api]
impl GSSimFcMedals {
    /// Somebody died: their chain ends.
    #[func]
    pub(crate) fn note_death(&self, book: Gd<Object>, victim: i64) {
        crate::calls::hit("GSSimFcMedals.note_death");
        end_chain(&book, victim);
    }

    /// The medals `kill` (`FcAwards.KillFacts`) earns, in the order they are shown; the book's memory is updated.
    /// `weapon_tags` is melee, thrown, explosive, scoped.
    #[func]
    pub(crate) fn judge(
        &self,
        mut book: Gd<Object>,
        kill: Gd<Object>,
        weapon_tags: VarArray,
    ) -> Array<i64> {
        crate::calls::hit("GSSimFcMedals.judge");
        let mut out = Array::new();
        let killer = int(&kill.get("killer"));
        let victim = int(&kill.get("victim"));
        end_chain(&book, victim);
        if kill.get("team_kill").booleanize() || killer == 0 || killer == victim {
            return out;
        }
        if !book.get("first_blood_taken").booleanize() {
            book.set("first_blood_taken", &true.to_variant());
            out.push(FIRST_BLOOD);
        }
        let number =
            |of: &Gd<Object>, name: &str| of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0);
        let dict = |name: &str| book.get(name).try_to::<VarDictionary>().unwrap_or_default();
        // The chain: a kill within the window of the killer's last one extends it.
        let tick = int(&kill.get("tick"));
        let rate = int(&kill.get("tick_rate")).max(1);
        let window = (number(&book, "multi_window_sec") * rate as f64).ceil() as i64;
        let mut chains = dict("chains");
        let (held, last) = chains
            .get(killer)
            .and_then(|v| v.try_to::<VarArray>().ok())
            .map_or((0, -window - 1), |c| (int(&c.at(0)), int(&c.at(1))));
        let count = if tick - last <= window { held + 1 } else { 1 };
        let mut chain = VarArray::new();
        chain.push(&count.to_variant());
        chain.push(&tick.to_variant());
        chains.set(killer, &chain);
        match count {
            2 => out.push(DOUBLE_KILL),
            3 => out.push(TRIPLE_KILL),
            n if n >= 4 => out.push(MULTI_KILL),
            _ => {}
        }
        if kill.get("headshot").booleanize() {
            out.push(HEADSHOT);
        }
        let mut last_killer = dict("last_killer");
        if last_killer.get(killer).map_or(0, |v| int(&v)) == victim {
            out.push(REVENGE);
            last_killer.remove(killer);
        }
        last_killer.set(victim, killer);
        if int(&kill.get("victim_streak")) >= int(&book.get("shutdown_at")) {
            out.push(SHUTDOWN);
        }
        let tags = kill.get("tags").try_to::<AnyArray>().ok();
        let has = |at: usize| {
            weapon_tags
                .get(at)
                .is_some_and(|tag| tags.as_ref().is_some_and(|t| t.contains(&tag)))
        };
        let (melee, thrown) = (has(0), has(1) || has(2));
        if !melee && !thrown {
            let distance = number(&kill, "distance");
            if distance < number(&book, "point_blank_m") {
                out.push(POINT_BLANK);
            } else if distance >= number(&book, "long_shot_m") {
                out.push(LONG_SHOT);
            }
            if has(3) && !kill.get("aiming").booleanize() {
                out.push(NO_SCOPE);
            }
        }
        let mut runs = dict("runs");
        runs.remove(&GString::from(&format!("{victim}:{killer}")));
        let key = GString::from(&format!("{killer}:{victim}"));
        let run = runs.get(&key).map_or(0, |v| int(&v)) + 1;
        runs.set(&key, run);
        if run == int(&book.get("nemesis_at")) {
            out.push(NEMESIS);
        }
        out
    }
}

fn end_chain(book: &Gd<Object>, victim: i64) {
    if let Ok(mut chains) = book.get("chains").try_to::<VarDictionary>() {
        chains.remove(victim);
    }
}
