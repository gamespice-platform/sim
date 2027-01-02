// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, gate_open, list, progress, tick};
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::{CanvasLayer, Engine, ICanvasLayer};
use godot::prelude::*;

fn bytes(amount: i64) -> String {
    if amount < 0 {
        return "?".into();
    }
    if amount < 1024 {
        return format!("{amount} B");
    }
    let mut count = amount as f64 / 1024.;
    let units = ["KiB", "MiB", "GiB", "TiB"];
    let mut i = 0;
    while count >= 1024. && i < 3 {
        count /= 1024.;
        i += 1;
    }
    format!("{count:.1} {}", units[i])
}

fn stage(load: &Obj, now: i64) -> Option<(StringName, GString, f64, GString, i64)> {
    let stages = list(load, "_stages");
    let times = load.get("_at").try_to::<PackedInt64Array>().ok()?;
    let totals = load.get("_total").try_to::<PackedInt64Array>().ok()?;
    let done = load.get("_done").try_to::<PackedInt64Array>().ok()?;
    let index = (0..stages.len())
        .filter(|&i| totals.get(i).unwrap_or(0) > 0 && now - times.get(i).unwrap_or(0) <= 15000)
        .max_by_key(|&i| times.get(i).unwrap_or(0))?;
    let key = stages.get(index)?.to::<StringName>();
    let text = crate::any_dict::element(&load.get("_custom"))
        .get(&key)
        .or_else(|| crate::any_dict::element(&load.get("_LABELS")).get(&key))
        .map_or_else(|| GString::from("Loading"), |value| value.stringify());
    let count = done.get(index)?;
    let total = totals.get(index)?;
    let detail = if key == "download" {
        format!("{} of {}", bytes(count), bytes(total))
    } else {
        format!("{count} of {total}")
    };
    Some((
        key,
        text,
        count as f64 / total as f64,
        GString::from(&detail),
        total,
    ))
}

fn end(panel: &mut Obj, key: &StringName, now: i64) {
    let sources = panel.get("_sources");
    if !sources.call("erase", &[key.to_variant()]).booleanize() {
        return;
    }
    panel.get("_order").call("erase", &[key.to_variant()]);
    if sources.call("is_empty", &[]).booleanize() {
        panel.set("_tail", &true.to_variant());
        panel.set("_steady", &0i64.to_variant());
        panel.set("_tail_start", &now.to_variant());
        panel.set("_last_msec", &now.to_variant());
    }
    apply(panel);
}

fn begin(panel: &mut Obj, key: &StringName, text: &GString, fraction: f64, detail: &GString) {
    let sources = panel.get("_sources");
    if !sources.call("has", &[key.to_variant()]).booleanize() {
        panel.get("_order").call("append", &[key.to_variant()]);
    }
    let record = vdict! {"text" => text,"fraction" => fraction,"detail" => detail};
    sources.call("set", &[key.to_variant(), record.to_variant()]);
    panel.set("_tail", &false.to_variant());
    panel.set("_steady", &0i64.to_variant());
    apply(panel);
}

fn follow(panel: &mut Obj, now: i64) {
    if let Some(mut gate) = obj(panel, "_gate").filter(|g| g.has_method("is_open")) {
        if gate.has_meta("art_problem") {
            panel.call("show_art_problem", &[gate.get_meta("art_problem")]);
            gate.remove_meta("art_problem");
        }
        let key = StringName::from("gate");
        static GATE: Stock =
            Stock::new("gs_load_gate.gd", &["is_hosted", "progress", "status_text"]);
        let hosted = if GATE.extends(&gate) && GATE.own(&gate) & 1 == 0 {
            obj(&gate, "_host").is_some()
        } else {
            gate.has_method("is_hosted") && gate.call("is_hosted", &[]).booleanize()
        };
        if gate_open(&mut gate) || hosted {
            end(panel, &key, now);
        } else {
            let text = gate.call("status_text", &[]).stringify();
            let fraction = crate::game_frame::float(&gate.call("progress", &[]));
            let old = crate::any_dict::element(&panel.get("_sources"))
                .get(&key)
                .map(|v| crate::any_dict::element(&v));
            if old.is_none_or(|v| {
                v.get("text") != Some(text.to_variant())
                    || v.get("fraction") != Some(fraction.to_variant())
            }) {
                begin(panel, &key, &text, fraction, &GString::new());
            }
        }
    }
    let Some(load) = progress() else {
        return;
    };
    let key = StringName::from("progress");
    let data = stage(&load, now)
        .filter(|(name, _, _, _, _)| *name != "download" || obj(panel, "_cloud").is_none());
    let Some((_, text, fraction, detail, total)) = data else {
        end(panel, &key, now);
        panel.set("_progress_serial", &(-1i64).to_variant());
        return;
    };
    let serial = whole(&load, "_serial");
    if serial == whole(panel, "_progress_serial")
        && panel
            .get("_sources")
            .call("has", &[key.to_variant()])
            .booleanize()
    {
        return;
    }
    panel.set("_progress_serial", &serial.to_variant());
    if total == 1 {
        begin(panel, &key, &text, -1., &GString::new());
    } else {
        begin(panel, &key, &text, fraction, &detail);
    }
}

fn wanted(panel: &Obj) -> bool {
    let error = !panel.get("_error").stringify().is_empty();
    if !error && !flag(panel, "_tail") && list(panel, "_order").is_empty() {
        return false;
    }
    let engine = Engine::singleton();
    if engine.has_meta("gs_host_cover_up") && engine.get_meta("gs_host_cover_up").booleanize() {
        return false;
    }
    if panel
        .get_script()
        .is_some_and(|s| s.get("capture_suppressed").booleanize())
    {
        return false;
    }
    error
        || flag(panel, "blocks_play")
        || obj(panel, "_gate")
            .is_none_or(|mut gate| !gate.has_method("is_open") || !gate_open(&mut gate))
}

fn display(panel: &Obj, key: &str, text: &GString, show: Option<bool>) {
    if let Some(mut control) = obj(panel, key) {
        if control.get("text") != text.to_variant() {
            control.set("text", &text.to_variant());
        }
        if let Some(show) = show
            && flag(&control, "visible") != show
        {
            control.set("visible", &show.to_variant());
        }
    }
}

fn refresh(panel: &Obj) {
    if obj(panel, "_panel").is_none() {
        return;
    }
    let sources = crate::any_dict::element(&panel.get("_sources"));
    let mut text = GString::new();
    let mut detail = GString::new();
    let mut fraction = -1.;
    for reason in list(panel, "_order").iter_shared() {
        let Some(record) = sources.get(&reason) else {
            continue;
        };
        let record = crate::any_dict::element(&record);
        if let Some(line) = record
            .get("text")
            .map(|v| v.stringify())
            .filter(|v| !v.is_empty())
        {
            text = line;
        }
        if let Some(line) = record
            .get("detail")
            .map(|v| v.stringify())
            .filter(|v| !v.is_empty())
        {
            detail = line;
        }
        if let Some(value) = record
            .get("fraction")
            .map(|v| crate::game_frame::float(&v))
            .filter(|&v| v >= 0.)
        {
            fraction = value;
        }
    }
    if text.is_empty() && flag(panel, "_tail") {
        text = GString::from("Finishing up");
    }
    let active = !sources.is_empty() || flag(panel, "_tail");
    display(panel, "_status", &text, None);
    display(panel, "_detail", &detail, Some(!detail.is_empty()));
    if let Some(mut bar) = obj(panel, "_bar") {
        bar.set("visible", &active.to_variant());
        bar.set("indeterminate", &(fraction < 0.).to_variant());
        if fraction >= 0. {
            bar.set("value", &(fraction.min(1.) * 100.).to_variant());
        }
    }
    let warning = panel.get("warning_text").stringify();
    display(
        panel,
        "_warning",
        &warning,
        Some(active && !warning.is_empty()),
    );
    let error = panel.get("_error").stringify();
    display(panel, "_error_label", &error, Some(!error.is_empty()));
    let action = panel.get("_error_action").stringify();
    let valid = panel
        .get("action_fn")
        .try_to::<Callable>()
        .is_ok_and(|f| f.is_valid());
    display(
        panel,
        "_button",
        &action,
        Some(!error.is_empty() && !action.is_empty() && valid),
    );
}

fn apply(panel: &mut Obj) {
    let show = wanted(panel);
    if show != flag(panel, "_shown") {
        panel.set("_shown", &show.to_variant());
        panel.set("visible", &show.to_variant());
        panel.emit_signal("visibility_changed_to", &[show.to_variant()]);
    }
    if show {
        refresh(panel);
    }
}

#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimBusyIndicatorNode {
    base: Base<CanvasLayer>,
}
#[godot_api]
impl ICanvasLayer for GSSimBusyIndicatorNode {
    fn process(&mut self, _delta: f64) {
        let mut panel = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let now = tick();
        if !panel.get("_service_wanted").stringify().is_empty()
            && obj(&panel, "_cloud").is_none()
            && now - whole(&panel, "_poll_msec") > 500
        {
            panel.set("_poll_msec", &now.to_variant());
            panel.call("_try_service", &[]);
        }
        follow(&mut panel, now);
        if flag(&panel, "_tail") {
            let steady = if now - whole(&panel, "_last_msec") <= whole(&panel, "steady_msec") {
                whole(&panel, "_steady") + 1
            } else {
                0
            };
            panel.set("_steady", &steady.to_variant());
            if steady >= whole(&panel, "steady_frames")
                || now - whole(&panel, "_tail_start") > (num(&panel, "max_tail_sec") * 1000.) as i64
            {
                panel.set("_tail", &false.to_variant());
                apply(&mut panel);
            }
        }
        panel.set("_last_msec", &now.to_variant());
        apply(&mut panel);
    }
}
#[godot_api]
impl GSSimBusyIndicatorNode {
    #[func(gd_self)]
    fn _apply(this: Gd<Self>) {
        apply(&mut this.upcast());
    }
}
