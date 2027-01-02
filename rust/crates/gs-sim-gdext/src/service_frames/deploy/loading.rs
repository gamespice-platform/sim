//! Continue the shell's media lookup and cover timer from a native canvas callback.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use godot::classes::{InputEvent, InputEventKey, Ip, Script, Texture2D, WorkerThreadPool};
use godot::global::Key;
thread_local! {
    static LOG:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_log.gd").ok();
}
static COVER: Stock = Stock::new(
    "loading_screen.gd",
    &[
        "_show",
        "_hide",
        "_in_game",
        "_advance_step",
        "_apply_image",
        "_now",
        "_note_end",
    ],
);
fn log(text: &str, data: VarDictionary) {
    if let Some(mut logger) = LOG.with(|l| l.clone()) {
        logger.call("info", vslice!["tmc.loading", text, data]);
    }
}
fn time() -> f64 {
    Time::singleton().get_ticks_msec() as f64 / 1000.
}
fn now(screen: &mut Obj) -> f64 {
    if COVER.own(screen) & 32 != 0 {
        return screen.call("_now", &[]).to();
    }
    time()
}
fn in_game(screen: &mut Obj) -> bool {
    if COVER.own(screen) & 4 != 0 {
        return screen.call("_in_game", &[]).booleanize();
    }
    let call = screen.get("in_game_fn").to::<Callable>();
    call.is_valid() && call.call(&[]).booleanize()
}
fn images(screen: &Obj) -> VarArray {
    screen
        .get("_entry")
        .to::<VarDictionary>()
        .get("images")
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
fn apply_image(screen: &mut Obj) {
    if COVER.own(screen) & 16 != 0 {
        screen.call("_apply_image", &[]);
        return;
    }
    let Some(mut image) = obj(screen, "_image") else {
        return;
    };
    let media = screen.get("_media").to::<VarDictionary>();
    let mut ready = VarArray::new();
    for key in images(screen).iter_shared() {
        if let Some(item) = media
            .get(&key)
            .filter(|v| v.try_to::<Gd<Texture2D>>().is_ok())
        {
            ready.push(&item);
        }
    }
    let texture = if ready.is_empty() {
        Variant::nil()
    } else {
        ready.to_variant().call("pick_random", &[])
    };
    image.set("texture", &texture);
}
fn visible(screen: &mut Obj, show: bool) {
    screen.set("_visible", &show.to_variant());
    Engine::singleton().set_meta("gs_host_cover_up", &show.to_variant());
    screen.emit_signal("cover_changed", vslice![show]);
}
fn show(screen: &mut Obj) {
    if COVER.own(screen) & 1 != 0 {
        screen.call("_show", &[]);
        return;
    }
    if flag(screen, "_visible") {
        return;
    }
    visible(screen, true);
    let at = now(screen);
    screen.set("_shown_at", &at.to_variant());
    screen.set(
        "_shown_msec",
        &(Time::singleton().get_ticks_msec() as i64).to_variant(),
    );
    screen.set("_last_activity", &at.to_variant());
    screen.call("_apply_entry", &[]);
    let game = screen.get("_game_name").stringify();
    let title = if game.is_empty() {
        GString::from("Loading…")
    } else {
        GString::from(&format!("Loading {game}…"))
    };
    if let Some(mut status) = obj(screen, "_status") {
        status.set("text", &title.to_variant());
    }
    screen.call("_sync_identity", &[]);
    if let Some(mut detail) = obj(screen, "_detail") {
        detail.set("visible", &false.to_variant());
    }
    if let Some(mut bar) = obj(screen, "_bar") {
        bar.set("value", &0.0f64.to_variant());
        if !bar.get("indeterminate").is_nil() {
            bar.set("indeterminate", &true.to_variant());
        }
    }
    if let Some(mut root) = obj(screen, "_root") {
        root.set("visible", &true.to_variant());
    }
    screen.call("_fade_to", vslice![1.0f64]);
    screen.call("_start_music", &[]);
    if let Some(mut hint) = obj(screen, "_hint") {
        let music = screen
            .get("_entry")
            .to::<VarDictionary>()
            .get("music")
            .and_then(|v| v.try_to::<VarArray>().ok())
            .is_some_and(|a| !a.is_empty());
        hint.set("visible", &music.to_variant());
    }
}
fn clear_hint(screen: &mut Obj) {
    screen.set("_next", &VarDictionary::new().to_variant());
    screen.set("_next_at", &(-1.0f64).to_variant());
}
fn hide(screen: &mut Obj, finished: bool) {
    if COVER.own(screen) & 2 != 0 {
        screen.call("_hide", vslice![finished]);
        return;
    }
    screen.set("_pending_content_at", &(-1.0f64).to_variant());
    if !flag(screen, "_visible") {
        return;
    }
    visible(screen, false);
    let ms = Time::singleton().get_ticks_msec() as i64 - whole(screen, "_shown_msec");
    let status = obj(screen, "_status").map_or_else(GString::new, |s| s.get("text").stringify());
    log(
        "[TMC] cover down",
        vdict! {"ms"=>ms,"finished"=>finished,"status"=>&status},
    );
    screen.get("_reason_at").to::<VarDictionary>().clear();
    clear_hint(screen);
    screen.call("_stop_music", &[]);
    if finished && now(screen) - num(screen, "_shown_at") > 1.0 {
        screen.call("_play_done", &[]);
    }
    screen.call("_fade_to", vslice![0.0f64]);
}
fn end(screen: &mut Obj, reason: &StringName) {
    if COVER.own(screen) & 64 != 0 {
        screen.call("_note_end", vslice![*reason]);
    } else {
        let mut starts = screen.get("_reason_at").to::<VarDictionary>();
        if let Some(entry) = starts.remove(reason) {
            let ms = Time::singleton().get_ticks_msec() as i64 - entry.to::<i64>();
            log(
                &format!("[TMC] cover end: {reason} {ms} ms"),
                vdict! {"reason"=>&GString::from(reason),"ms"=>ms,"showing"=>flag(screen,"_visible")},
            );
        }
    }
    let mut reasons = screen.get("_reasons").to::<VarDictionary>();
    reasons.remove(reason);
    if reason == &StringName::from("content") {
        screen.set("_pending_content_at", &(-1.0f64).to_variant());
    }
    if reasons.is_empty() {
        hide(screen, true);
    }
}
fn step(screen: &mut Obj, step: &VarDictionary) {
    if COVER.own(screen) & 8 != 0 {
        screen.call("_advance_step", &[]);
        return;
    }
    if let Some(id) = step.get("resolve") {
        let id = id.to::<i32>();
        let mut ip = Ip::singleton();
        let status = ip.call("get_resolve_item_status", vslice![id]).to::<i64>();
        if status == 1 {
            return;
        }
        let addresses = if status == 2 {
            ip.call("get_resolve_item_addresses", vslice![id])
                .to::<PackedStringArray>()
        } else {
            PackedStringArray::new()
        };
        ip.call("erase_resolve_item", vslice![id]);
        let url = step.at("url");
        screen.set("_step", &VarDictionary::new().to_variant());
        if addresses.is_empty() {
            screen.call(
                "_finish",
                vslice![url, Variant::nil(), "its host did not resolve"],
            );
            return;
        }
        for address in addresses.as_slice() {
            if screen
                .call("is_private_address", vslice![*address])
                .booleanize()
            {
                screen.call(
                    "_finish",
                    vslice![
                        url,
                        Variant::nil(),
                        format!("its host resolves to a private address ({address})")
                    ],
                );
                return;
            }
        }
        screen.call("_request", vslice![url, step.at("audio")]);
    } else if let Some(task) = step.get("task") {
        let task = task.to::<i64>();
        let mut workers = WorkerThreadPool::singleton();
        if !workers.is_task_completed(task) {
            return;
        }
        let _ = workers.wait_for_task_completion(task);
        let data = step.at("out").to::<VarArray>().at(0);
        let media = screen.call("to_media", vslice![data]);
        screen.call(
            "_finish",
            vslice![
                step.at("url"),
                media,
                "not a picture or a sound this client reads"
            ],
        );
    }
}
fn frame(screen: &mut Obj) {
    let pending = screen.get("_step").to::<VarDictionary>();
    if !pending.is_empty() {
        step(screen, &pending);
    }
    let at = now(screen);
    let content = num(screen, "_pending_content_at");
    if content >= 0. && at - content >= num(screen, "show_delay_sec") {
        screen.set("_pending_content_at", &(-1.0f64).to_variant());
        if screen
            .get("_reasons")
            .to::<VarDictionary>()
            .contains_key(&StringName::from("content"))
            && in_game(screen)
        {
            show(screen);
        }
    }
    if flag(screen, "_visible") {
        if at - num(screen, "_last_activity") > 90. {
            log(
                "the loading screen had nothing under it for a while; taking it down",
                VarDictionary::new(),
            );
            screen.get("_reasons").to::<VarDictionary>().clear();
            hide(screen, false);
            return;
        }
        let tips = screen.get("_tips").to::<VarArray>();
        if tips.len() > 1 && at - num(screen, "_tip_at") > 6. {
            let index = (whole(screen, "_tip_index") + 1) as usize % tips.len();
            screen.set("_tip_index", &(index as i64).to_variant());
            screen.set("_tip_at", &at.to_variant());
            if let Some(mut tip) = obj(screen, "_tip") {
                tip.set("text", &tips.at(index));
            }
        }
        if obj(screen, "_image").is_some_and(|image| image.get("texture").is_nil())
            && !images(screen).is_empty()
        {
            apply_image(screen);
        }
    }
    let hint = num(screen, "_next_at");
    if hint >= 0. && at - hint > 120. && !flag(screen, "_visible") {
        clear_hint(screen);
    }
}
#[derive(GodotClass)]
#[class(init,base=CanvasLayer)]
pub struct GSSimTmcLoadingScreen {
    base: Base<CanvasLayer>,
}
#[godot_api]
impl ICanvasLayer for GSSimTmcLoadingScreen {
    fn process(&mut self, _delta: f64) {
        let mut screen = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        frame(&mut screen);
    }
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let Ok(key) = event.try_cast::<InputEventKey>() else {
            return;
        };
        if !key.is_pressed() || key.is_echo() || key.get_keycode() != Key::M {
            return;
        }
        let mut screen = self.to_gd().upcast::<CanvasLayer>();
        let _free = self.base_mut();
        if !flag(&screen.clone().upcast(), "_visible") {
            return;
        }
        screen.call("toggle_mute", &[]);
        if let Some(mut vp) = screen.get_viewport() {
            vp.set_input_as_handled();
        }
    }
}
#[godot_api]
impl GSSimTmcLoadingScreen {
    #[func(gd_self)]
    fn end(this: Gd<Self>, reason: StringName) {
        end(&mut this.upcast(), &reason)
    }
    #[func(gd_self)]
    fn _show(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_show");
        show(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _hide(this: Gd<Self>, finished: bool) {
        let _entered = crate::stock::entered(&this, "_hide");
        hide(&mut this.upcast(), finished)
    }
    #[func(gd_self)]
    fn _in_game(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "_in_game");
        in_game(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _apply_image(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_apply_image");
        apply_image(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _now(_this: Gd<Self>) -> f64 {
        time()
    }
    #[func(gd_self)]
    fn _advance_step(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_advance_step");
        let mut screen = this.upcast::<Object>();
        let pending = screen.get("_step").to::<VarDictionary>();
        step(&mut screen, &pending);
    }
}
