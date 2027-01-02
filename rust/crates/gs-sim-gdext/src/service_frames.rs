// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod achievement_rules;
pub(crate) mod achievements;
mod clocks;
mod deploy;
mod issuer;
mod maker;
mod windows;
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::{Engine, INode};
use godot::prelude::*;
type Obj = Gd<Object>;

fn add(node: &mut Obj, field: &str, delta: f64) -> f64 {
    let value = num(node, field) + delta;
    node.set(field, &value.to_variant());
    value
}

fn heartbeat(config: &Obj, ttl: f64) -> f64 {
    let interval = num(config, "heartbeat_sec");
    if ttl > 0.0 {
        interval.min(ttl * 0.4)
    } else {
        interval
    }
}

static CLIENT: Stock = Stock::new("gs_friends_client.gd", &["advance", "heartbeat_interval"]);

/// `GSFriendsClient.advance` itself. It never asks the script's `advance`, so an override may call `super.advance()`.
fn friends(client: &mut Obj, delta: f64) {
    let Some(config) = obj(client, "config") else {
        return;
    };
    let clock = add(client, "_clock", delta);
    add(client, "_since_poll", delta);
    add(client, "_since_requests", delta);
    let posted = add(client, "_since_post", delta);
    if obj(client, "backend").is_none() {
        return;
    }
    if !flag(client, "_posting") {
        let dirty = flag(client, "_dirty")
            && clock - num(client, "_dirty_at") >= num(&config, "presence_debounce_sec");
        let ping = flag(client, "_post_tried")
            && whole(client, "status") != 0
            && posted
                >= if CLIENT.own(client) & 2 != 0 {
                    client.call("heartbeat_interval", &[]).to::<f64>()
                } else {
                    heartbeat(&config, num(client, "_ttl_sec"))
                };
        if dirty || ping {
            client.call("_post_presence", &[]);
        }
    }
    for (elapsed, interval, method) in [
        ("_since_poll", "poll_sec", "refresh"),
        ("_since_requests", "requests_poll_sec", "refresh_requests"),
    ] {
        if num(client, elapsed) >= num(&config, interval) {
            client.set(elapsed, &0.0.to_variant());
            client.call(method, &[]);
        }
    }
}

fn achievements(tracker: &mut Obj, delta: f64) {
    static TRACKER: Stock = Stock::new("gs_achievement_tracker.gd", &["_tick_report"]);
    if TRACKER.own(tracker) != 0 {
        tracker.call("_tick_report", vslice![delta]);
    } else if flag(tracker, "report_to_backbone") && obj(tracker, "reporter").is_some() {
        add(tracker, "_define_wait", -delta);
        let interval = num(tracker, "report_interval");
        let left = num(tracker, "_report_left").min(interval) - delta;
        tracker.set("_report_left", &left.to_variant());
        if left <= 0.0 {
            tracker.set("_report_left", &interval.to_variant());
            tracker.call("report", &[]);
        }
    }
    let interval = num(tracker, "autosave_interval");
    if interval > 0.0 && add(tracker, "_autosave_left", -delta) <= 0.0 {
        tracker.set("_autosave_left", &interval.to_variant());
        tracker.call("_save_dirty", &[]);
    }
}

fn matchmaking(host: &mut Obj, delta: f64) {
    if !flag(host, "_started") {
        return;
    }
    let Some(config) = obj(host, "config") else {
        return;
    };
    if add(host, "_since_pass", delta) < num(&config, "pass_interval_sec") {
        return;
    }
    host.set("_since_pass", &0.0.to_variant());
    maker::pass(host);
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimFriendsClientNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimFriendsClientNode {
    fn process(&mut self, delta: f64) {
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if !Engine::singleton().is_editor_hint() && obj(&client, "backend").is_some() {
            if CLIENT.own(&client) & 1 != 0 || obj(&client, "config").is_none() {
                client.call("advance", vslice![delta]);
            } else {
                friends(&mut client, delta);
            }
        }
    }
}
#[godot_api]
impl GSSimFriendsClientNode {
    /// The body of `GSFriendsClient.advance`; the script gives it a config first.
    #[func(gd_self)]
    fn advance_clocks(this: Gd<Self>, delta: f64) {
        friends(&mut this.upcast(), delta);
    }

    /// The body of `GSFriendsClient.heartbeat_interval`.
    #[func(gd_self)]
    fn heartbeat_in_force(this: Gd<Self>) -> f64 {
        let client = this.upcast::<Object>();
        obj(&client, "config").map_or(0.0, |config| heartbeat(&config, num(&client, "_ttl_sec")))
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimAchievementTrackerNode {
    base: Base<Node>,
}

#[godot_api]
impl GSSimAchievementTrackerNode {}
#[godot_api]
impl INode for GSSimAchievementTrackerNode {
    fn process(&mut self, delta: f64) {
        let mut tracker = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        achievements(&mut tracker, delta);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimMatchmakerNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimMatchmakerNode {
    fn process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        matchmaking(&mut host, delta);
    }
}

#[godot_api]
impl GSSimMatchmakerNode {
    #[func(gd_self)]
    fn native_pass(this: Gd<Self>) -> VarArray {
        maker::stock_pass(&mut this.upcast())
    }

    /// `GSMmQueue.form`: every match `queue` can make at `now`. Matched tickets leave it.
    #[func]
    fn form_matches(mut queue: Obj, now: f64) -> VarArray {
        crate::calls::hit("GSSimMatchmakerNode.form_matches");
        maker::stock_form(&mut queue, now)
            .iter()
            .map(|made| made.to_variant())
            .collect()
    }

    /// `GSMmBalance.split`.
    #[func]
    fn split_sides(
        sizes: VarArray,
        strengths: VarArray,
        sides: i64,
        per_side: i64,
        limit: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimMatchmakerNode.split_sides");
        maker::balance(&sizes, &strengths, sides, per_side, limit)
    }
}
