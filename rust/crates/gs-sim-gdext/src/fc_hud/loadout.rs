//! Dirty weapon rows, ability buttons and the ballot-aware stack.
mod thumbnail;
use super::*;
use crate::held_slot as held;
use crate::hud_piece::GSSimHudPiece;
use godot::classes::{Engine, SubViewport};
static GLANCE: Stock = Stock::inner(
    "res://game/fc_hud_glance.gd",
    "WeaponSlots",
    &[
        "show_slots",
        "show_buttons",
        "_sync",
        "set_cover_bottom",
        "layout",
    ],
);
static HINTS: Stock = Stock::new("gs_key_hints.gd", &["show_hints"]);
static BAR: Stock = Stock::new("gs_loadout_bar.gd", &["set_slots", "set_stack_pitch"]);
fn set(bar: &mut Gd<Control>, rows: VarArray) {
    if BAR.own(bar) & 1 != 0 {
        bar.call("set_slots", vslice![rows]);
        return;
    }
    if bar.get("_slots") == rows.to_variant() {
        return;
    }
    let mut lift = bar.get("_lift").to::<Array<f64>>();
    lift.resize(rows.len(), 0.);
    bar.set("_slots", &rows.to_variant());
    bar.queue_redraw();
}
fn layout(bar: &mut Gd<Control>) -> (Array<VarDictionary>, f64) {
    if GLANCE.own(bar) & 16 != 0 {
        let layout = bar.call("layout", &[]).to::<VarDictionary>();
        return (layout.at("rows").to(), layout.at("pitch").to());
    }
    let rows = bar.get("rows").to::<Array<VarDictionary>>();
    let bottom = num(&bar.clone().upcast(), "cover_bottom");
    if rows.is_empty() || bottom.is_infinite() || whole(&bar.clone().upcast(), "layout_kind") == 0 {
        return (rows, 40.);
    }
    let room = f64::from(bar.get_size().y) - 20. - bottom - 6.;
    let pitch = 40f64.min((room + 3.) / (rows.len() as f64 - 0.5));
    if pitch >= 30. {
        return (rows, pitch);
    }
    let fit = (((room + 3.) / 30. + 0.5).floor() as usize).min(rows.len());
    let selected = whole(&bar.clone().upcast(), "current");
    let at = rows
        .iter_shared()
        .position(|row| row.at("slot").to::<i64>() == selected)
        .unwrap_or_default();
    let start = at.saturating_sub(fit / 2).min(rows.len() - fit);
    let mut visible = Array::new();
    for i in start..start + fit {
        visible.push(&rows.at(i));
    }
    (visible, 30.)
}
fn picture(bar: &mut Gd<Control>, id: &StringName, horizontal: bool) -> (Variant, bool) {
    let mut icons = bar.get("_slot_icons").to::<VarDictionary>();
    let mut paths = bar.get("_slot_models").to::<VarDictionary>();
    let mut icon = icons.get(id).unwrap_or_default();
    if icon.is_nil() {
        // Asset discovery and loading happen once for an equipped id.
        static ICON: Stock = Stock::new("fc_hud_glance.gd", &["_load_slot_icon"]);
        icon = if ICON.own(bar) != 0 {
            bar.call("_load_slot_icon", vslice![*id])
        } else {
            let style =
                obj(&bar.clone().upcast(), "_native_icons").and_then(|class| obj(&class, "shared"));
            style
                .and_then(|mut style| crate::icon_sheet::weapon(&mut style, id))
                .or_else(|| {
                    super::glance::texture(bar, &format!("res://assets/weapon_icons/{id}.png"))
                })
                .to_variant()
        };
        if !icon.is_nil() {
            icons.set(id, &icon);
        }
    }
    if !horizontal {
        let missing = icon.is_nil();
        return (icon, missing);
    }
    let Some(mut renders) = obj(&bar.clone().upcast(), "_renders") else {
        return (icon, false);
    };
    let model = paths
        .get(id)
        .unwrap_or_else(|| {
            let path = thumbnail::path(&mut renders, id);
            paths.set(id, &path);
            path
        })
        .stringify();
    if model.is_empty() {
        let missing = icon.is_nil();
        return (icon, missing);
    }
    let views = renders.get("_views").to::<AnyDictionary>();
    let Some(value) = views.get(&model) else {
        thumbnail::request(&mut renders, id);
        return (icon, true);
    };
    let Ok(view) = value.try_to::<Gd<SubViewport>>() else {
        let missing = icon.is_nil();
        return (icon, missing);
    };
    let built = renders
        .get("_built_at")
        .to::<AnyDictionary>()
        .get(&model)
        .map_or(0, |v| v.to::<i64>());
    if Engine::singleton().get_process_frames() as i64 - built < 2 {
        return (icon, true);
    }
    (view.get_texture().to_variant(), false)
}
fn sync(bar: &mut Gd<Control>) {
    if GLANCE.own(bar) & 4 != 0 {
        bar.call("_sync", &[]);
        return;
    }
    let (rows, pitch) = layout(bar);
    let horizontal = whole(&bar.clone().upcast(), "layout_kind") == 0;
    let current = whole(&bar.clone().upcast(), "current");
    let mut scratch = bar.get("_scratch").to::<VarArray>();
    scratch.clear();
    let mut pending = false;
    for row in rows.iter_shared() {
        let id = row.at("id").to::<StringName>();
        let (texture, retry) = picture(bar, &id, horizontal);
        pending |= retry;
        let slot = row.at("slot");
        scratch.push(&vdict!{"key"=>&row.get("key").unwrap_or_else(||slot.clone()),"icon"=>&texture,"name"=>&row.at("name"),"id"=>&id,"selected"=>slot.to::<i64>()==current}.to_variant());
    }
    bar.set("_icons_pending", &pending.to_variant());
    if !godot::global::is_equal_approx(num(&bar.clone().upcast(), "stack_pitch"), pitch) {
        if BAR.own(bar) & 2 != 0 {
            bar.call("set_stack_pitch", vslice![pitch]);
        } else {
            bar.set("stack_pitch", &pitch.to_variant());
            bar.queue_redraw();
        }
    }
    set(bar, scratch.duplicate_shallow());
}
pub(crate) fn refresh(bar: &mut Gd<Control>) {
    if bar.get("_icons_pending").booleanize() {
        sync(bar);
    }
}
pub(super) fn cover(bar: &mut Gd<Control>, bottom: f64) {
    if GLANCE.own(bar) & 8 != 0 {
        bar.call("set_cover_bottom", vslice![bottom]);
        return;
    }
    bar.set("cover_bottom", &bottom.to_variant());
    sync(bar);
}
pub(super) fn slots(frame: &mut Frame, bar: &mut Gd<Control>) {
    if super::gear::LABEL.own(&frame.hud) & 1 != 0 {
        frame.hud.call("_present_slots", vslice![frame.alive]);
        return;
    }
    let mut rows = frame.hud.get("_slot_rows").to::<Array<VarDictionary>>();
    rows.clear();
    let mut current = 0;
    if let Some(arsenal) = frame.arsenal.as_ref().filter(|_| frame.alive) {
        let items = arsenal.get("_slots").to::<AnyDictionary>();
        current = held::current_slot(arsenal).to::<i64>();
        for index in held::slots(arsenal) {
            let Some(def) = items
                .get(index)
                .and_then(|v| v.try_to::<Obj>().ok())
                .and_then(|slot| obj(&slot, "def"))
            else {
                continue;
            };
            let action = if index < 10 {
                format!("slot_{index}")
            } else {
                String::new()
            };
            let key = frame
                .hud
                .get("keys")
                .to::<AnyDictionary>()
                .get(&StringName::from(action.as_str()))
                .map_or_else(
                    || GString::from(index.to_string().as_str()),
                    |v| v.stringify(),
                );
            rows.push(&vdict!{"slot"=>index,"id"=>&def.get("id"),"name"=>&def.get("display_name"),"key"=>&key});
        }
    }
    if GLANCE.own(bar) & 1 != 0 {
        bar.call("show_slots", vslice![rows, current]);
        return;
    }
    if bar.get("rows") != rows.to_variant() || whole(&bar.clone().upcast(), "current") != current {
        bar.set("rows", &rows.duplicate_shallow().to_variant());
        bar.set("current", &current.to_variant());
        sync(bar);
    }
}
pub(super) fn hints(frame: &mut Frame, bar: &mut Gd<Control>, loadout: bool) {
    if super::gear::LABEL.own(&frame.hud) & 2 != 0 {
        frame.hud.call("_present_hints", vslice![loadout]);
        return;
    }
    let mut rows = frame.hud.get("_hint_rows").to::<VarArray>();
    rows.clear();
    for (label, action) in [
        ("Scoreboard", "scoreboard"),
        ("Menu", "menu"),
        ("Help", "help"),
        ("Maps", "maps"),
        ("Loadout", "loadout"),
        ("Chat", "chat"),
        ("Slide", "slide"),
    ] {
        let key = frame.key(action);
        if action == "loadout" && (!loadout || key.is_empty()) {
            continue;
        }
        rows.push(&varray![label, &key].to_variant());
    }
    if HINTS.own(bar) != 0 {
        bar.call("show_hints", vslice![rows]);
    } else if bar.get("rows") != rows.to_variant() {
        bar.set("rows", &rows.duplicate_shallow().to_variant());
        bar.queue_redraw();
    }
}
pub(super) fn buttons(bar: &mut Gd<Control>, buffer: Variant) {
    if GLANCE.own(bar) & 2 != 0 {
        bar.call("show_buttons", &[buffer]);
        return;
    }
    bar.set("buttons", &buffer);
    let mut slots = VarArray::new();
    for value in buffer.to::<AnyArray>().iter_shared() {
        let button = value.to::<VarDictionary>();
        let name = button
            .at("label")
            .stringify()
            .to_string()
            .chars()
            .take(5)
            .collect::<String>()
            .to_uppercase();
        slots.push(&vdict!{"key"=>&button.at("key").stringify(),"icon"=>&button.get("icon").unwrap_or_default(),"name"=>name,
            "left"=>&button.at("left"),"total"=>&button.at("total"),"active"=>&button.at("active"),
            "pips"=>&button.get("pips").unwrap_or_else(||0i64.to_variant()),"pips_max"=>&button.get("pips_max").unwrap_or_else(||0i64.to_variant())}.to_variant());
    }
    set(bar, slots);
}
#[godot_api(secondary)]
impl GSSimHudPiece {
    /// Shows the ability buttons of [param buffer].
    #[func(gd_self)]
    fn present_buttons(this: Gd<Self>, buffer: Variant) {
        buttons(&mut this.upcast(), buffer);
    }
    #[func(gd_self)]
    fn sync_weapon_slots(this: Gd<Self>) {
        sync(&mut this.upcast());
    }
    #[func(gd_self)]
    fn weapon_slot_layout(this: Gd<Self>) -> VarDictionary {
        let (rows, pitch) = layout(&mut this.upcast());
        vdict! {"rows"=>&rows,"pitch"=>pitch}
    }
}
