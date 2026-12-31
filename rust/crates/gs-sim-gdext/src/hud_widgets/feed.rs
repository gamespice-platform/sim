use crate::game_frame::num;
use crate::stock::Stock;
use godot::classes::{Control, Time};
use godot::prelude::*;

pub(super) static FEED: Stock = Stock::new("gs_feed_view.gd", &["expire", "_is_fading"]);

pub(super) fn expire(feed: &mut Gd<Control>, now: i64) -> i64 {
    let life = num(feed.upcast_ref(), "lifetime_sec");
    if feed.get("hold").booleanize() || life <= 0.0 {
        return 0;
    }
    let mut lines = feed.get("_lines").to::<Array<VarDictionary>>();
    let limit = (life * 1000.0) as i64;
    let mut count = 0;
    while let Some(oldest) = lines.get(0) {
        if now - oldest.at("at_ms").to::<i64>() < limit {
            break;
        }
        lines.remove(0);
        feed.emit_signal("line_expired", &[oldest.to_variant()]);
        count += 1;
    }
    if count > 0 {
        feed.queue_redraw();
    }
    count
}

pub(super) fn frame(feed: &mut Gd<Control>) {
    let now = Time::singleton().get_ticks_msec() as i64;
    let hooks = FEED.own(feed);
    let removed = if hooks & 1 != 0 {
        feed.call("expire", &[now.to_variant()]).to::<i64>()
    } else {
        expire(feed, now)
    };
    if removed != 0 {
        return;
    }
    let fading = if hooks & 2 != 0 {
        feed.call("_is_fading", &[now.to_variant()]).booleanize()
    } else {
        let life = num(feed.upcast_ref(), "lifetime_sec");
        let fade = num(feed.upcast_ref(), "fade_sec");
        !feed.get("hold").booleanize()
            && life > 0.0
            && fade > 0.0
            && feed
                .get("_lines")
                .to::<Array<VarDictionary>>()
                .get(0)
                .is_some_and(|line| {
                    now - line.at("at_ms").to::<i64>() >= ((life - fade) * 1000.0) as i64
                })
    };
    if fading {
        feed.queue_redraw();
    }
}
