//! Saved attachments belong to the weapon id, survive a drop and are
//! reconciled with the authority when it refuses a particular combination.
use super::{
    GSSimZzInventoryPreviewNode, Obj, Stock, catalogue, dict, fitting, flag, obj, refresh, weapons,
};
use godot::classes::Script;
use godot::prelude::*;

static CLIENT: Stock = Stock::new(
    "zz_client_fitting.gd",
    &[
        "_saved_fittings",
        "_wear_fittings",
        "open_fitting",
        "close_fitting",
    ],
);
const SETTING: &str = "weapon_fittings";

fn parse(text: &GString) -> VarDictionary {
    let mut out = VarDictionary::new();
    let Ok(mut class) =
        godot::tools::try_load::<Script>("res://addons/gs_weapon/core/gs_weapon_fitting.gd")
            .map(|s| s.upcast::<Object>())
    else {
        return out;
    };
    let text: String = text.to_string().chars().take(2048).collect();
    for part in text.split(';') {
        if out.len() >= 64 {
            break;
        }
        let Some((weapon, pairs)) = part.split_once(':') else {
            continue;
        };
        let weapon = weapon.trim();
        if weapon.is_empty() {
            continue;
        }
        let mut mounts = VarDictionary::new();
        for pair in pairs.split(',') {
            if mounts.len() >= 8 {
                break;
            }
            let Some((key, id)) = pair.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let id = id.trim();
            if !id.is_empty() && !key.is_empty() && !id.contains('=') {
                mounts.set(key, id);
            }
        }
        let state = vdict! {"weapon"=>weapon,"mounts"=>&mounts};
        if let Some(fit) = fitting::from_state(&mut class, &state) {
            out.set(&StringName::from(weapon), &fit);
        }
    }
    out
}

fn format(saved: &VarDictionary) -> GString {
    let mut rows = Vec::new();
    for (id, value) in saved.iter_shared() {
        let Ok(fit) = value.try_to::<Obj>() else {
            continue;
        };
        let key = fitting::key(&fit);
        if !key.is_empty() {
            rows.push((id.stringify().to_string(), key));
        }
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    GString::from(
        &rows
            .into_iter()
            .map(|(id, key)| format!("{id}:{key}"))
            .collect::<Vec<_>>()
            .join(";"),
    )
}

fn store(client: &Obj) -> Option<Obj> {
    obj(client, "settings").and_then(|s| obj(&s, "settings"))
}

pub(super) fn saved(client: &mut Obj) -> VarDictionary {
    if CLIENT.own(client) & 1 != 0 {
        return client.call("_saved_fittings", &[]).to();
    }
    let mut saved = client.get("_fittings").to::<VarDictionary>();
    if !flag(client, "_fittings_read")
        && let Some(mut settings) = store(client)
    {
        client.set("_fittings_read", &true.to_variant());
        let text = settings
            .call("get_string", vslice![StringName::from(SETTING)])
            .stringify();
        for (key, value) in parse(&text).iter_shared() {
            saved.set(&key, value);
        }
    }
    saved
}

fn base(client: &Obj, id: &StringName) -> Option<(Obj, Obj)> {
    let mut weapons = weapons(client)?;
    if dict(&weapons, "_by_id").is_empty() {
        weapons.call("all_defs", &[]);
    }
    let def = dict(&weapons, "_by_id").get(id)?.try_to::<Obj>().ok()?;
    Some((def, catalogue(&weapons)?))
}

fn notice(game: &mut Obj, res: &Obj) {
    if !flag(res, "ok")
        && let Some(error) = obj(res, "error")
    {
        game.emit_signal("notice", vslice![error.get("message")]);
    }
}

fn send(client: &Obj, fit: &mut Obj) {
    let id = fit.get("weapon_id").to::<StringName>();
    let Some((def, mut cat)) = base(client, &id) else {
        return;
    };
    if let Some(bridge) = obj(client, "bridge").filter(|_| !flag(client, "_offline")) {
        let code = fitting::encode(&mut cat, &def, fit);
        crate::zz_ticks::net::ask_item(bridge, &GString::from(&id), Some(code), false);
    } else if let (Some(mut game), Some(mut player)) = (
        obj(client, "game").filter(|game| flag(game, "authoritative")),
        obj(client, "player"),
    ) && let Some(result) =
        crate::zz_ticks::net::requests::fittings::fit(&mut game, &mut player, &id, fit)
    {
        notice(&mut game, &result);
    }
}

fn arsenal(client: &Obj) -> Option<Obj> {
    obj(client, "weapons").and_then(|rig| obj(&rig, "arsenal"))
}

pub(crate) fn wear(client: &mut Obj) {
    if CLIENT.own(client) & 2 != 0 {
        client.call("_wear_fittings", &[]);
        return;
    }
    let Some(mut arsenal) = arsenal(client).filter(|a| a.get("attachments").is_nil()) else {
        return;
    };
    let Some(cat) = weapons(client).and_then(|w| catalogue(&w)) else {
        return;
    };
    arsenal.set("attachments", &cat.to_variant());
    let saved = saved(client);
    for signal in ["carried_changed", "switched"] {
        let handle = arsenal.instance_id();
        let saved = saved.clone();
        arsenal.connect(
            signal,
            &Callable::from_fn("reapply_fittings", move |_| {
                if let Ok(mut arsenal) = Gd::<Object>::try_from_instance_id(handle) {
                    fitting::apply_saved(&mut arsenal, &saved);
                }
                Ok(Variant::nil())
            }),
        );
    }
    fitting::apply_saved(&mut arsenal, &saved);
    for value in saved.values_array().iter_shared() {
        if let Ok(mut fit) = value.try_to::<Obj>()
            && !fitting::key(&fit).is_empty()
        {
            send(client, &mut fit);
        }
    }
}

fn save(client: &Obj, saved: &VarDictionary) {
    if let Some(mut settings) = store(client) {
        settings.call(
            "set_value",
            vslice![StringName::from(SETTING), format(saved)],
        );
        settings.call("flush", &[]);
    }
    if let Some(mut arsenal) = arsenal(client) {
        fitting::apply_saved(&mut arsenal, saved);
    }
}

fn resync(client: &mut Obj, id: &StringName, code: i64) {
    if arsenal(client).is_none() {
        return;
    }
    let Some((def, mut cat)) = base(client, id) else {
        return;
    };
    let Some(fit) = fitting::decode(&mut cat, &def, code) else {
        return;
    };
    let mut saved = saved(client);
    saved.set(id, &fit);
    save(client, &saved);
    if let Some(mut menu) = obj(client, "_inventory").filter(|menu| flag(menu, "visible")) {
        refresh(&mut menu);
    }
}

fn change(client: &mut Obj, id: &StringName, mount: &StringName, attachment: &StringName) {
    if arsenal(client).is_none() {
        return;
    }
    let Some((def, mut cat)) = base(client, id) else {
        return;
    };
    let mut saved = saved(client);
    let Some(old) = saved
        .get(id)
        .and_then(|v| v.try_to::<Obj>().ok())
        .or_else(|| fitting::decode(&mut cat, &def, 0))
    else {
        return;
    };
    let Some(result) = fitting::toggle(&mut cat, &def, &old, mount, attachment) else {
        return;
    };
    if !flag(&result, "ok") {
        if let Some(mut game) = obj(client, "game") {
            notice(&mut game, &result);
        }
        return;
    }
    let Some(mut fit) = obj(&result, "value") else {
        return;
    };
    saved.set(id, &fit);
    save(client, &saved);
    send(client, &mut fit);
}

fn visible(client: &Obj, key: &str) -> bool {
    obj(client, key).is_some_and(|menu| flag(&menu, "visible"))
}

fn suspend(client: &mut Obj, held: bool) {
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events"
    ))]
    crate::zz_frame::prompt::shop::suspend(client, held);
    #[cfg(not(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events"
    )))]
    client.call("_suspend_input", vslice![held]);
}
fn chat(client: &mut Obj, shown: bool) {
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events"
    ))]
    crate::zz_frame::prompt::shop::chat(client, shown);
    #[cfg(not(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events"
    )))]
    client.call("_chat_shown", vslice![shown]);
}
fn show(client: &mut Obj) {
    let Some(mut menu) = obj(client, "_inventory") else {
        return;
    };
    if flag(&menu, "visible")
        || visible(client, "_shop_menu")
        || visible(client, "_bestiary_menu")
        || obj(client, "weapons").is_none()
        || obj(client, "player").is_none()
    {
        return;
    }
    for name in ["_using", "_firing", "_aiming"] {
        client.set(name, &false.to_variant());
    }
    suspend(client, true);
    if let Some(mut platform) = obj(client, "platform") {
        crate::game_frame::pointer::hold(&mut platform, "fitting", true);
    }
    chat(client, false);
    super::display(&mut menu, true);
}

pub(crate) fn open(client: &mut Obj) {
    if !CLIENT.extends(client) || CLIENT.own(client) & 4 != 0 {
        client.call("open_fitting", &[]);
    } else {
        show(client)
    }
}

fn close(client: &mut Obj) {
    let Some(mut menu) = obj(client, "_inventory").filter(|menu| flag(menu, "visible")) else {
        return;
    };
    super::display(&mut menu, false);
    chat(client, true);
    suspend(client, false);
    if let Some(mut platform) = obj(client, "platform") {
        crate::game_frame::pointer::hold(&mut platform, "fitting", false);
    }
}

#[godot_api(secondary)]
impl GSSimZzInventoryPreviewNode {
    #[func]
    fn saved_fittings(mut client: Obj) -> VarDictionary {
        let _entered = crate::stock::entered(&client, "_saved_fittings");
        saved(&mut client)
    }
    #[func]
    fn parse_fittings(text: GString) -> VarDictionary {
        parse(&text)
    }
    #[func]
    fn format_fittings(saved: VarDictionary) -> GString {
        format(&saved)
    }
    #[func]
    fn wear_fittings(mut client: Obj) {
        let _entered = crate::stock::entered(&client, "_wear_fittings");
        wear(&mut client)
    }
    #[func]
    fn fit_requested(id: StringName, mount: StringName, attachment: StringName, mut client: Obj) {
        change(&mut client, &id, &mount, &attachment)
    }
    #[func]
    fn fitting_resync(id: StringName, code: i64, mut client: Obj) {
        resync(&mut client, &id, code)
    }
    #[func]
    fn open_fitting(mut client: Obj) {
        show(&mut client)
    }
    #[func]
    fn close_fitting(mut client: Obj) {
        close(&mut client)
    }
}
