//! Shared server vote scheduling, replay clock and shell notice expiration.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod cover;
mod draw;
mod loading;
use super::*;
use godot::builtin::AnyArray;
use godot::classes::{CanvasLayer, Control, ICanvasLayer, Label, Node, Time};
use std::collections::HashSet;

static VOTE: Stock = Stock::new(
    "tmc_vote.gd",
    &[
        "_rescan",
        "_sync_notice",
        "_advance_director",
        "change_under_way",
        "is_on_screen",
    ],
);
static DIRECTOR: Stock = Stock::new(
    "gs_vote_director_ballot.gd",
    &["is_voting", "is_counting_down"],
);
static FEED: Stock = Stock::new("gs_vote_ballot_feed.gd", &["poll"]);
fn on_screen(host: &Obj) -> bool {
    let Some(mut director) = obj(host, "director") else {
        return false;
    };
    let state = whole(&director, "state");
    let own = DIRECTOR.own(&director);
    (if own & 1 != 0 {
        director.call("is_voting", &[]).booleanize()
    } else {
        state == 1
    }) || (if own & 2 != 0 {
        director.call("is_counting_down", &[]).booleanize()
    } else {
        state == 4
    })
}

fn changing(host: &mut Obj, director: Option<&Obj>) -> bool {
    if VOTE.own(host) & 8 != 0 {
        return host.call("change_under_way", &[]).booleanize();
    }
    if let Ok(check) = host.get("change_under_way_fn").try_to::<Callable>()
        && check.is_valid()
    {
        return check.call(&[]).booleanize();
    }
    director.is_some_and(|d| whole(d, "state") == 3)
        || obj(host, "server")
            .and_then(|server| obj(&server, "games"))
            .is_some_and(|games| whole(&games, "phase") != 0)
}

fn chain(host: &Obj, other: &mut Obj) {
    let key = "tmc_game_vote_chained";
    let before = other.get("busy_fn");
    if other.has_meta(key) && other.get_meta(key) == before {
        return;
    }
    let current = before.to::<Callable>();
    let id = host.instance_id();
    let chained = Callable::from_fn("vote_busy", move |_| {
        if current.is_valid() && current.call(&[]).booleanize() {
            return true;
        }
        let Ok(mut owner) = Gd::<Object>::try_from_instance_id(id) else {
            return false;
        };
        if VOTE.own(&owner) & 16 != 0 {
            owner.call("is_on_screen", &[]).booleanize()
        } else {
            on_screen(&owner)
        }
    });
    other.set("busy_fn", &chained.to_variant());
    other.set_meta(key, &chained.to_variant());
}

fn rounds(host: &mut Obj, rounds: Option<Obj>) {
    let old = obj(host, "_rounds_from");
    if old == rounds {
        return;
    }
    let callback = Callable::from_object_method(host, "_on_game_round_ended");
    if let Some(mut clock) = old.and_then(|d| obj(&d, "clock"))
        && clock.is_connected("round_ended", &callback)
    {
        clock.disconnect("round_ended", &callback);
    }
    host.set("_rounds_from", &rounds.to_variant());
    host.set("_match_ref", &Variant::nil());
    if let Some(mut clock) = rounds.and_then(|d| obj(&d, "clock")) {
        clock.connect("round_ended", &callback);
    }
}

fn scan(host: &mut Obj) {
    if VOTE.own(host) & 1 != 0 {
        host.call("_rescan", &[]);
        return;
    }
    host.set("_rescan_in", &1f64.to_variant());
    let Some(mut director) = obj(host, "director") else {
        return;
    };
    let Some(root) = host
        .clone()
        .try_cast::<Node>()
        .ok()
        .and_then(|node| node.get_tree_or_null())
        .and_then(|tree| crate::tree_root::of(&tree))
    else {
        return;
    };
    let rows = host.get("_game_directors").to::<AnyArray>();
    let raw = rows.to_variant();
    raw.call("clear", &[]);
    let mut first = None;
    for node in root
        .find_children_ex("*")
        .type_("GSVoteDirector")
        .owned(false)
        .done()
        .iter_shared()
    {
        let mut other = node.clone().upcast::<Object>();
        if other == director
            || node
                .get_parent()
                .is_some_and(|parent| VOTE.extends(&parent))
        {
            continue;
        }
        raw.call("append", vslice![other]);
        chain(host, &mut other);
        if first.is_none() && flag(&other, "round_based") {
            first = Some(other);
        }
    }
    director.set("round_based", &first.is_some().to_variant());
    rounds(host, first);
}

fn sync(host: &mut Obj) {
    if VOTE.own(host) & 2 != 0 {
        host.call("_sync_notice", &[]);
        return;
    }
    if !flag(host, "_notice_live") || on_screen(host) {
        return;
    }
    host.set("_notice_live", &false.to_variant());
    host.set("_notice_text", &GString::new().to_variant());
    let Some(mut server) = obj(host, "server") else {
        return;
    };
    let Some(mut notice) = crate::server_frame::notice::decode(Variant::nil()) else {
        return;
    };
    notice.set("seconds", &(-1f64).to_variant());
    notice.set("topic", &StringName::from("game_vote").to_variant());
    static SERVER: Stock = Stock::new("gs_server.gd", &["broadcast_notice"]);
    if SERVER.own(&server) != 0 {
        server.call("broadcast_notice", vslice![notice]);
    } else if let Ok(node) = server.try_cast::<crate::server_frame::nodes::GSSimServerFrameNode>() {
        crate::server_frame::nodes::GSSimServerFrameNode::broadcast_notice(node, Some(notice));
    }
}

fn advance(host: &mut Obj, delta: f64) {
    if VOTE.own(host) & 4 != 0 {
        host.call("_advance_director", vslice![delta]);
        return;
    }
    if let Some(director) = obj(host, "director")
        && !changing(host, Some(&director))
    {
        crate::vote_tick::drive(director, delta);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimTmcVote {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimTmcVote {
    fn physics_process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if add(&mut host, "_rescan_in", -delta) <= 0. {
            scan(&mut host);
        }
        if obj(&host, "director").is_none() {
            return;
        }
        advance(&mut host, delta);
        sync(&mut host);
        if let Some(mut feed) = obj(&host, "feed") {
            if FEED.own(&feed) != 0 {
                feed.call("poll", &[]);
            } else if let Ok(watch) = feed
                .get("_watch")
                .try_to::<Gd<crate::vote_tick::GSSimVoteTick>>()
            {
                crate::vote_tick::GSSimVoteTick::poll(watch, feed);
            }
        }
    }
}
#[godot_api]
impl GSSimTmcVote {
    #[func(gd_self)]
    fn _rescan(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_rescan");
        scan(&mut this.upcast());
    }
    #[func(gd_self)]
    fn is_on_screen(this: Gd<Self>) -> bool {
        on_screen(&this.upcast())
    }
    #[func(gd_self)]
    fn change_under_way(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "change_under_way");
        let mut host = this.upcast::<Object>();
        let director = obj(&host, "director");
        changing(&mut host, director.as_ref())
    }
    #[func(gd_self)]
    fn _advance_director(this: Gd<Self>, delta: f64) {
        let _entered = crate::stock::entered(&this, "_advance_director");
        advance(&mut this.upcast(), delta);
    }
}

fn tick(host: &Obj) -> i64 {
    let now = host.get("now_ms_fn").to::<Callable>();
    let at = if now.is_valid() {
        crate::net_glue::int(&now.call(&[]))
    } else {
        Time::singleton().get_ticks_msec() as i64
    };
    ((at - whole(host, "_started_ms")) as f64 * num(host, "tick_rate") / 1000.) as i64
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimTmcReplay {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimTmcReplay {
    fn physics_process(&mut self, _delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let Some(mut recorder) = obj(&host, "recorder") else {
            return;
        };
        static REC: Stock = Stock::new("gs_replay_recorder.gd", &["is_recording", "advance"]);
        static HOST: Stock = Stock::new("tmc_replay.gd", &["tick_now"]);
        let hooks = REC.own(&recorder);
        let recording = if hooks & 1 != 0 {
            recorder.call("is_recording", &[]).booleanize()
        } else {
            flag(&recorder, "_recording")
        };
        if !recording {
            return;
        }
        let at = if HOST.own(&host) != 0 {
            host.call("tick_now", &[]).to()
        } else {
            tick(&host)
        };
        if hooks & 2 != 0 {
            recorder.call("advance", vslice![at]);
        } else if let Ok(glue) = recorder
            .get("_glue")
            .try_to::<Gd<crate::replay::glue::GSSimReplayGlue>>()
        {
            glue.bind().advance(at);
        }
    }
}

#[godot_api]
impl GSSimTmcReplay {
    #[func(gd_self)]
    fn tick_now(this: Gd<Self>) -> i64 {
        tick(&this.upcast())
    }
}
static NOTICE: Stock = Stock::new(
    "notice_overlay.gd",
    &["_now", "_remove", "_render", "_cover_lines", "_remaining"],
);
static BALLOT: Stock = Stock::new("gs_ballot_panel.gd", &["is_open"]);
static MESSAGE: Stock = Stock::new("gs_notice.gd", &["has_countdown"]);
fn cover(host: &mut Obj, lines: &VarDictionary) {
    if NOTICE.own(host) & 8 != 0 {
        host.call("_cover_lines", &[]);
        return;
    }
    let mut hidden = HashSet::new();
    for (_, panel) in host.get("_ballots").to::<VarDictionary>().iter_shared() {
        let Ok(mut panel) = panel.try_to::<Obj>() else {
            continue;
        };
        let open = if BALLOT.own(&panel) != 0 {
            panel.call("is_open", &[]).booleanize()
        } else {
            flag(&panel, "_open")
        };
        if !open {
            continue;
        }
        if let Some(name) = panel.get("state").to::<VarDictionary>().get("line")
            && !name.stringify().is_empty()
        {
            hidden.insert(StringName::from(&name.stringify()));
        }
    }
    for (key, row) in lines.iter_shared() {
        let row = row.to::<VarDictionary>();
        if let Ok(mut panel) = row.at("panel").try_to::<Gd<Control>>() {
            let visible = !hidden.contains(&StringName::from(&key.stringify()));
            if panel.is_visible() != visible {
                panel.set_visible(visible);
            }
        }
    }
}

fn show(host: &mut Obj, mut lines: VarDictionary) {
    if lines.is_empty() {
        return;
    }
    cover(host, &lines);
    let hooks = NOTICE.own(host);
    let now = if hooks & 1 != 0 {
        host.call("_now", &[]).to()
    } else {
        Time::singleton().get_ticks_msec() as f64 / 1000.
    };
    for key in lines.keys_array().iter_shared() {
        let Some(line) = lines.get(&key) else {
            continue;
        };
        let row = line.to::<VarDictionary>();
        let Ok(mut notice) = row.at("notice").try_to::<Obj>() else {
            continue;
        };
        let span = num(&notice, "seconds");
        let timed = if MESSAGE.own(&notice) != 0 {
            notice.call("has_countdown", &[]).booleanize()
        } else {
            span >= 0.
        };
        let age = now - crate::game_frame::float(&row.at("at"));
        if age > if timed { span + 1. } else { 6. } {
            if hooks & 2 != 0 {
                host.call("_remove", vslice![key]);
            } else {
                lines.remove(&key);
                if let Ok(mut panel) = row.at("panel").try_to::<Gd<Control>>() {
                    panel.queue_free();
                }
            }
        } else if timed {
            if hooks & 4 != 0 {
                host.call("_render", vslice![row]);
                continue;
            }
            let left = if hooks & 16 != 0 {
                host.call("_remaining", vslice![row]).to::<f64>()
            } else {
                span - age
            };
            let seconds = left.max(0.).ceil() as i64;
            let remaining = if seconds < 60 {
                format!("{seconds}s")
            } else {
                format!("{}:{:02}", seconds / 60, seconds % 60)
            };
            let text = notice.get("text").stringify();
            let full = if text.is_empty() {
                remaining
            } else {
                format!("{text}  {remaining}")
            };
            if let Ok(mut label) = row.at("label").try_to::<Gd<Label>>()
                && label.get_text() != GString::from(&full)
            {
                label.set_text(&full);
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimTmcNotices {
    base: Base<CanvasLayer>,
}
#[godot_api]
impl ICanvasLayer for GSSimTmcNotices {
    fn process(&mut self, _delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let lines = host.get("_lines").to::<VarDictionary>();
        show(&mut host, lines);
    }
}
