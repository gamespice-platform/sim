//! The network and solo kill feed use the same entry, colours and bounded list.
use super::{GSSimFcRecoil, Obj, Stock, obj, who};
use godot::builtin::AnyArray;
use godot::classes::Control;
use godot::prelude::*;

static HUD: Stock = Stock::new("fc_hud.gd", &["show_kill", "_on_kill"]);
static BASE: Stock = Stock::new("fc_hud_base.gd", &["note_kill", "cause_label"]);
static ROW: Stock = Stock::inner("res://game/fc_hud_glance.gd", "KillFeed", &["add_kill"]);

#[godot_api(secondary)]
impl GSSimFcRecoil {
    #[func]
    fn feed_kill(&self, entry: Obj, mut hud: Obj) {
        show_stock(&mut hud, entry);
    }

    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn add_kill(
        feed: Obj,
        killer: GString,
        by: Color,
        cause: StringName,
        text: GString,
        victim: GString,
        of: Color,
        head: bool,
        involved: bool,
    ) {
        add(feed, killer, by, cause, text, victim, of, head, involved);
    }

    #[func]
    fn show_kill(mut hud: Obj, entry: Obj) {
        show_stock(&mut hud, entry);
    }

    #[func]
    fn note_kill(mut hud: Obj, info: VarDictionary, own: i64, name: GString) {
        note_stock(&mut hud, &info, own, name);
    }
}

fn label(hud: &mut Obj, weapon: &StringName) -> GString {
    if BASE.own(hud) & 2 != 0 {
        return hud.call("cause_label", vslice![*weapon]).stringify();
    }
    crate::fc_tick::weapon_def(&weapon.to_variant()).map_or_else(
        || GString::from(weapon),
        |d| d.get("display_name").stringify(),
    )
}

fn colour(hud: &Obj, key: &GString, me: &GString, team: i64) -> Color {
    if !me.is_empty() && key == me {
        return Color::from_rgb(1.0, 0.8, 0.22);
    }
    let white = Color::from_rgb(0.95, 0.96, 0.98);
    if team <= 0 {
        return white;
    }
    let Some(mut game) = obj(hud, "game") else {
        return white;
    };
    if !obj(&game, "shown_mode")
        .or_else(|| obj(&game, "mode"))
        .is_some_and(|mode| who::team_mode(&mode))
    {
        return white;
    }
    let Ok(teams) = who::sides(&mut game).try_to::<AnyArray>() else {
        return white;
    };
    teams
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .find(|s| s.get("id").to::<i64>() == team)
        .and_then(|side| side.get("colour").try_to::<Color>().ok())
        .filter(|c| c.a > 0.0)
        .map_or(white, |c| c.lightened(0.35))
}

pub(super) fn show(hud: &mut Obj, entry: Obj) {
    if !HUD.extends(hud) || HUD.own(hud) != 0 {
        hud.call("show_kill", vslice![entry]);
    } else {
        show_stock(hud, entry);
    }
}

fn show_stock(hud: &mut Obj, entry: Obj) {
    let Some(mut feed) = obj(hud, "feed") else {
        return;
    };
    let me = obj(hud, "player").map_or_else(GString::new, |p| p.get("player_id").stringify());
    let killer = entry.get("killer_key").stringify();
    let victim = entry.get("victim_key").stringify();
    let name = if killer != victim {
        entry.get("killer_name").stringify()
    } else {
        GString::new()
    };
    let target = entry.get("victim_name").stringify();
    let cause = entry.get("cause").to::<StringName>();
    let text = label(hud, &cause);
    let by = colour(hud, &killer, &me, entry.get("killer_team").to());
    let of = colour(hud, &victim, &me, entry.get("victim_team").to());
    let head = entry.get("headshot").booleanize();
    let involved = !me.is_empty() && (killer == me || victim == me);
    if !ROW.extends(&feed) || ROW.own(&feed) != 0 {
        feed.call(
            "add_kill",
            vslice![name, by, cause, text, target, of, head, involved],
        );
        return;
    }
    add(feed, name, by, cause, text, target, of, head, involved);
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn add(
    feed: Obj,
    name: GString,
    by: Color,
    cause: StringName,
    text: GString,
    target: GString,
    of: Color,
    head: bool,
    involved: bool,
) {
    let mut entries = feed.get("entries").to::<VarArray>();
    entries.push_front(
        &vdict! {"killer"=>&name,"killer_colour"=>by,"weapon"=>&cause,"weapon_text"=>&text,
        "victim"=>&target,"victim_colour"=>of,"headshot"=>head,"involved"=>involved,"age"=>0.0}
        .to_variant(),
    );
    let max = feed.get("max_lines").to::<i64>().max(0) as usize;
    while entries.len() > max {
        entries.remove(entries.len() - 1);
    }
    if let Ok(mut c) = feed.try_cast::<Control>() {
        c.queue_redraw();
    }
}

pub(super) fn note(hud: &mut Obj, info: &VarDictionary, own: i64, name: GString) {
    if !BASE.extends(hud) || BASE.own(hud) & 1 != 0 {
        hud.call("note_kill", vslice![*info, own, name]);
    } else {
        note_stock(hud, info, own, name);
    }
}

fn note_stock(hud: &mut Obj, info: &VarDictionary, own: i64, name: GString) {
    let killer = info.get("killer_id").map_or(0, |v| v.to::<i64>());
    let victim = info.get("victim_id").map_or(0, |v| v.to::<i64>());
    let mut streaks = hud.get("streaks").to::<VarDictionary>();
    streaks.set(victim, 0i64);
    if killer == 0 || killer == victim {
        return;
    }
    let previous = streaks.get(killer).map_or(0, |v| v.to::<i64>());
    streaks.set(killer, previous + 1);
    if victim != own {
        return;
    }
    let cause = info
        .get("weapon")
        .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
    let mut text = format!("Killed by {name}  ({})", label(hud, &cause));
    if hud
        .get("nemeses")
        .to::<VarDictionary>()
        .contains_key(killer)
    {
        text.push_str(&format!("\n{name} is your NEMESIS"));
    }
    hud.set("_death_text", &GString::from(&text).to_variant());
}
