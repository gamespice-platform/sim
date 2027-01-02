//! Arena announcer: threshold crossings, priority, expiry and playback.
use crate::{
    game_frame::{float, num},
    stock::Stock,
};
use godot::prelude::*;
type Obj = Gd<Object>;
static HOOKS: Stock = Stock::new(
    "fc_announcer.gd",
    &["threshold", "request", "next_line", "pending"],
);
const STREAK: [(&str, i64, i64); 5] = [
    ("killing_spree", 5, 92),
    ("rampage", 10, 94),
    ("dominating", 15, 96),
    ("unstoppable", 20, 98),
    ("godlike", 25, 100),
];
const MULTI: [(&str, i64, i64); 5] = [
    ("double_kill", 2, 70),
    ("multi_kill", 3, 75),
    ("mega_kill", 4, 80),
    ("ultra_kill", 5, 85),
    ("monster_kill", 6, 90),
];
const OTHER: [(&str, i64, i64); 8] = [
    ("first_blood", 1, 60),
    ("headshot", 1, 50),
    ("humiliation", 1, 55),
    ("flawless_victory", 1, 110),
    ("loser", 1, 110),
    ("prepare_to_fight", 1, 65),
    ("last_man_standing", 1, 105),
    ("round_over", 1, 112),
];
const CUES: [(&str, i64); 6] = [
    ("medal_revenge", 45),
    ("medal_shutdown", 44),
    ("medal_nemesis", 43),
    ("medal_no_scope", 42),
    ("medal_long_shot", 41),
    ("medal_point_blank", 40),
];
fn threshold(node: &mut Obj, name: &str, default: i64) -> i64 {
    let id = StringName::from(name);
    if HOOKS.own(node) & 1 != 0 {
        return node.call("threshold", vslice![id]).to();
    }
    node.get("thresholds")
        .to::<VarDictionary>()
        .get(&id)
        .map_or(default, |v| v.to())
}
fn queue(node: &mut Obj, name: &str, priority: i64, now: f64) {
    let mut entries = node.get("_queue").to::<VarArray>();
    entries.push(&varray![&StringName::from(name), priority, now].to_variant());
}
fn request(node: &mut Obj, name: &str, now: f64) {
    if HOOKS.own(node) & 2 != 0 {
        node.call("request", vslice![StringName::from(name), now]);
        return;
    }
    if let Some((_, default, priority)) = STREAK
        .into_iter()
        .chain(MULTI)
        .chain(OTHER)
        .find(|line| line.0 == name)
        && threshold(node, name, default) > 0
    {
        queue(node, name, priority, now);
    }
}
fn next(node: &mut Obj, now: f64) -> StringName {
    if HOOKS.own(node) & 4 != 0 {
        return node.call("next_line", vslice![now]).to();
    }
    let mut queue = node.get("_queue").to::<VarArray>();
    let stale = num(node, "stale_sec");
    let mut best = None;
    let mut priority = i64::MIN;
    let mut index = 0;
    while index < queue.len() {
        let entry = queue.at(index).to::<VarArray>();
        if stale > 0. && now - float(&entry.at(2)) > stale {
            queue.remove(index);
            continue;
        }
        let rank = entry.at(1).to::<i64>();
        if rank > priority {
            priority = rank;
            best = Some(index);
        }
        index += 1;
    }
    let Some(index) = best.filter(|_| now >= num(node, "_busy_until")) else {
        return StringName::default();
    };
    let line = queue
        .remove(index)
        .to::<VarArray>()
        .at(0)
        .to::<StringName>();
    let until = now + if line == "loser" { 3. } else { 1.6 } + num(node, "gap_sec");
    node.set("_busy_until", &until.to_variant());
    line
}
pub(crate) fn say(node: &mut Obj, audio: &mut Obj, now: f64) {
    let pending = if HOOKS.own(node) & 8 != 0 {
        node.call("pending", &[]).to::<i64>() > 0
    } else {
        !node.get("_queue").to::<VarArray>().is_empty()
    };
    if !pending {
        return;
    }
    let line = next(node, now);
    if line.is_empty() {
        return;
    }
    let sound = if CUES.iter().any(|(id, _)| line == *id) {
        line
    } else {
        StringName::from(format!("announce_{line}").as_str())
    };
    #[cfg(feature = "audio")]
    crate::audio_nodes::play(audio, sound, 1.);
    #[cfg(not(feature = "audio"))]
    audio.call("play", vslice![sound]);
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcAnnouncer {}
#[godot_api]
impl GSSimFcAnnouncer {
    #[func(gd_self)]
    pub(crate) fn on_own_kill(
        this: Gd<Self>,
        now: f64,
        streak: i64,
        headshot: bool,
        first_blood: bool,
        #[opt(default = false)] melee: bool,
    ) {
        let mut node = this.upcast::<Object>();
        let kills = node.get("_kills").to::<i64>() + 1;
        let count = if now - num(&node, "_last_kill") <= num(&node, "multi_window_sec") {
            node.get("_multi_count").to::<i64>() + 1
        } else {
            1
        };
        node.set("_kills", &kills.to_variant());
        node.set("_multi_count", &count.to_variant());
        node.set("_last_kill", &now.to_variant());
        let mut chosen = None;
        let mut best = -1;
        for (name, default, rank) in STREAK {
            let at = threshold(&mut node, name, default);
            if at > 0 && streak == at {
                chosen = Some(name);
                best = rank;
            }
        }
        for (name, default, rank) in MULTI {
            let at = threshold(&mut node, name, default);
            if at > 0 && count == at && rank > best {
                chosen = Some(name);
                best = rank;
            }
        }
        if chosen.is_none() {
            for (name, on) in [
                ("first_blood", first_blood),
                ("humiliation", melee),
                ("headshot", headshot),
            ] {
                if on && threshold(&mut node, name, 1) > 0 {
                    chosen = Some(name);
                    break;
                }
            }
        }
        if let Some(name) = chosen {
            request(&mut node, name, now);
        }
    }
    #[func(gd_self)]
    pub(crate) fn on_own_death(this: Gd<Self>) {
        let mut node = this.upcast::<Object>();
        let deaths = node.get("_deaths").to::<i64>() + 1;
        node.set("_deaths", &deaths.to_variant());
        node.set("_multi_count", &0i64.to_variant());
    }
    #[func(gd_self)]
    fn on_phase(
        this: Gd<Self>,
        now: f64,
        live: bool,
        match_end: bool,
        #[opt(default = false)] round_over: bool,
        #[opt(default = 0)] result: i64,
    ) {
        let mut node = this.upcast::<Object>();
        if round_over {
            request(&mut node, "round_over", now);
        }
        if live {
            request(&mut node, "prepare_to_fight", now);
        }
        if match_end {
            if result > 0
                && node.get("_kills").to::<i64>() > 0
                && node.get("_deaths").to::<i64>() == 0
            {
                request(&mut node, "flawless_victory", now);
            } else if result < 0 {
                request(&mut node, "loser", now);
            }
            node.set("_kills", &0i64.to_variant());
            node.set("_deaths", &0i64.to_variant());
        }
    }
    #[func(gd_self)]
    fn request(this: Gd<Self>, line: StringName, now: f64) {
        let _entered = crate::stock::entered(&this, "request");
        request(&mut this.upcast(), &line.to_string(), now);
    }
    #[func(gd_self)]
    pub(crate) fn request_cue(this: Gd<Self>, line: StringName, now: f64) {
        if let Some((_, priority)) = CUES.iter().find(|(name, _)| line == *name) {
            queue(&mut this.upcast(), &line.to_string(), *priority, now);
        }
    }
    #[func(gd_self)]
    fn hold(this: Gd<Self>, now: f64) {
        let mut node = this.upcast::<Object>();
        let busy = num(&node, "_busy_until").max(now + 1.6 + num(&node, "gap_sec"));
        node.set("_busy_until", &busy.to_variant());
    }
    #[func(gd_self)]
    fn next_line(this: Gd<Self>, now: f64) -> StringName {
        let _entered = crate::stock::entered(&this, "next_line");
        next(&mut this.upcast(), now)
    }
    #[func(gd_self)]
    fn pending(this: Gd<Self>) -> i64 {
        this.get("_queue").to::<VarArray>().len() as i64
    }
}
