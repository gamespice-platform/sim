//! The name tags' rules of Fatal Contact's client: the player's settings and the server's rules copied into
//! `fc_name_tag_rules.gd`'s statics now and then, and the sweep that keeps a crowd's tags off each other. The script
//! is asked what a setting's word means the first time it reads one, never again for the same word.

use crate::fc_tick::{global, object};
use crate::names::{alive, names, read, read_dict, write};
use crate::stock::Stock;
use crate::tag_declutter::GSSimTagDeclutter;
use godot::builtin::AnyDictionary;
use godot::classes::{Camera3D, Node3D};
use godot::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Tags one sweep can hold, the sweep's own number.
const MOST_TAGS: usize = 1 << 10;

type Script = Gd<Object>;

names!(Names {
    // The client, its game and its HUD.
    player, presentation, settings, hud, game, tag_rules = "TagRules",
    _players, movement_rules, show_defaults = "SHOW_DEFAULTS",
    hint_mode, hint_seconds, radar, slots,
    // The rules' statics.
    client_names, client_bars, client_highlight, client_through_walls,
    screen_scale_min, screen_scale_max, enemy_colour, bar_colour_mode,
    server_names, server_bars, server_highlight, server_through_walls,
    enemy_bar_mode, enemy_name_mode, hover_range, hover_hold, hover_fade,
    team_offset_y, team_bar_width, team_bar_height, team_bar_style, show_team_names,
    fade_start, fade_end, declutter,
    // A tag.
    _health_tag, screen_max,
    // The settings.
    name_tags, health_bars, teammate_highlight, teammate_through_walls, nametag_min_scale, nametag_max_scale,
    enemy_tag_colour, health_bar_colour, hud_key_hints, hud_key_hints_sec,
});

/// The settings `FcHud.set_radar_settings` reads.
const RADAR_KEYS: [&str; 10] = [
    "hud_slot_layout",
    "radar",
    "radar_shape",
    "radar_position",
    "radar_offset_x",
    "radar_offset_y",
    "radar_size",
    "radar_zoom",
    "radar_opacity",
    "radar_rotate",
];

/// What the script answered for a setting's word, and what the HUD was last handed.
struct Known {
    masks: HashMap<String, i64>,
    colours: HashMap<String, Color>,
    screen_max: Option<(f64, f64)>,
    radar: Option<u32>,
    radar_keys: [StringName; 10],
}

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::default());
    static KNOWN: RefCell<Known> = RefCell::new(Known {
        masks: HashMap::new(),
        colours: HashMap::new(),
        screen_max: None,
        radar: None,
        radar_keys: RADAR_KEYS.map(StringName::from),
    });
}

fn number(value: &Variant) -> f64 {
    match value.get_type() {
        VariantType::BOOL => f64::from(u8::from(value.booleanize())),
        _ => crate::fc_tick::float(value),
    }
}

/// A set of reasons to show, as the player's setting `text` names it; an unknown word is none.
fn mask(rules: &mut Script, text: &GString) -> i64 {
    let key = text.to_string();
    if let Some(known) = KNOWN.with_borrow(|k| k.masks.get(&key).copied()) {
        return known;
    }
    let said = rules.call("parse", vslice![*text]);
    let said = crate::fc_tick::int(&said).max(0);
    KNOWN.with_borrow_mut(|k| k.masks.insert(key, said));
    said
}

fn colour(rules: &mut Script, text: &GString) -> Color {
    let key = text.to_string();
    if let Some(known) = KNOWN.with_borrow(|k| k.colours.get(&key).copied()) {
        return known;
    }
    let said = rules.call("enemy_colour_named", vslice![*text]);
    let said = said.try_to::<Color>().unwrap_or(Color::RED);
    KNOWN.with_borrow_mut(|k| k.colours.insert(key, said));
    said
}

/// The cap on a tag's height on screen that goes with the largest size `most`.
fn screen_max(rules: &mut Script, most: f64) -> f64 {
    if let Some((of, known)) = KNOWN.with_borrow(|k| k.screen_max)
        && of == most
    {
        return known;
    }
    let said = number(&rules.call("screen_max", &[]));
    KNOWN.with_borrow_mut(|k| k.screen_max = Some((most, said)));
    said
}

/// The player's own picks.
fn follow_settings(client: &Script, settings: &Script, rules: &mut Script, k: &Names) {
    let ask =
        |key: &StringName, or: Variant, how: &str| crate::settings::read(settings, key, or, how);
    let text = |key: &StringName, or: &str| ask(key, or.to_variant(), "get_string").stringify();
    let on = |key: &StringName| ask(key, true.to_variant(), "get_bool").booleanize();
    let names = mask(rules, &text(&k.name_tags, "team_hover"));
    write(rules, &k.client_names, names);
    let bars = mask(rules, &text(&k.health_bars, "smart"));
    write(rules, &k.client_bars, bars);
    write(rules, &k.client_highlight, on(&k.teammate_highlight));
    write(
        rules,
        &k.client_through_walls,
        on(&k.teammate_through_walls),
    );
    let least = ask(
        &k.nametag_min_scale,
        rules.get(&k.screen_scale_min),
        "get_float",
    );
    write(rules, &k.screen_scale_min, number(&least).max(0.0));
    let most = ask(
        &k.nametag_max_scale,
        rules.get(&k.screen_scale_max),
        "get_float",
    );
    let most = number(&most).max(0.0);
    write(rules, &k.screen_scale_max, most);
    let cap = screen_max(rules, most);
    // An older gs-ui has no such static, and leaves its tags uncapped.
    if let Some(mut tag) = global("GSHealthTag") {
        write(&mut tag, &k.screen_max, cap);
    }
    let enemy = colour(rules, &text(&k.enemy_tag_colour, "dark_red"));
    write(rules, &k.enemy_colour, enemy);
    let by_health = text(&k.health_bar_colour, "team") == "health";
    let by = StringName::from(if by_health { "health" } else { "team" });
    write(rules, &k.bar_colour_mode, by);
    let Some(mut hud) = alive::<Object>(client, &k.hud) else {
        return;
    };
    let mode = StringName::from(&text(&k.hud_key_hints, "first"));
    write(&mut hud, &k.hint_mode, mode);
    let seconds = number(&ask(
        &k.hud_key_hints_sec,
        30.0_f64.to_variant(),
        "get_float",
    ));
    write(&mut hud, &k.hint_seconds, seconds);
    // The HUD's own script lays the radar and the slots out, when one of their settings changed.
    let id = |of: Option<Script>| of.map_or(0, |o| o.instance_id().to_i64());
    let mut now = varray![
        id(Some(hud.clone())),
        id(alive(&hud, &k.radar)),
        id(alive(&hud, &k.slots)),
        enemy
    ];
    let keys = KNOWN.with_borrow(|known| known.radar_keys.clone());
    for key in &keys {
        now.push(&crate::settings::value(settings, key));
    }
    let now = now.to_variant().hash_u32();
    if KNOWN.with_borrow_mut(|known| known.radar.replace(now)) != Some(now) {
        hud.call("set_radar_settings", vslice![*settings]);
    }
}

/// The server's ceilings and its look of the tags.
fn follow_server(game: &Script, rules: &mut Script, k: &Names) {
    static RULE: Stock = Stock::new("fc_game_combat.gd", &["rule"]);
    let own = !RULE.extends(game) || RULE.own(game) != 0;
    let told: AnyDictionary = read_dict(game, &k.movement_rules);
    let stock: AnyDictionary = read_dict(game, &k.show_defaults);
    let mut asked = game.clone();
    let mut rule = |key: &str| {
        if own {
            return number(&asked.call("rule", vslice![key]));
        }
        let key = key.to_variant();
        let value = told.get(&key).or_else(|| stock.get(&key));
        value.map_or(0.0, |v| number(&v))
    };
    write(rules, &k.server_names, rule("nametags") as i64);
    write(rules, &k.server_bars, rule("hpbars") as i64);
    write(rules, &k.enemy_bar_mode, rule("enemy_bar_mode") as i64);
    write(rules, &k.enemy_name_mode, rule("enemy_name_mode") as i64);
    write(rules, &k.team_bar_style, rule("team_bar_style") as i64);
    write(rules, &k.hover_range, rule("hover_range"));
    write(rules, &k.hover_hold, rule("hover_hold"));
    write(rules, &k.hover_fade, rule("hover_fade"));
    write(rules, &k.team_offset_y, rule("team_bar_offset_y"));
    write(rules, &k.team_bar_width, rule("team_bar_width"));
    write(rules, &k.team_bar_height, rule("team_bar_height"));
    write(rules, &k.fade_start, rule("tag_fade_start"));
    write(rules, &k.fade_end, rule("tag_fade_end"));
    write(rules, &k.show_team_names, rule("show_team_names") != 0.0);
    write(
        rules,
        &k.server_highlight,
        rule("teammate_highlight") != 0.0,
    );
    write(
        rules,
        &k.server_through_walls,
        rule("teammate_walls") != 0.0,
    );
}

/// Copies the settings and the server's rules into the tags' rules.
pub(super) fn sync(client: &Script) {
    let k = NAMES.with(Rc::clone);
    let Some(mut rules) = object(client, "TagRules") else {
        return;
    };
    let settings = alive::<Object>(client, &k.presentation)
        .and_then(|shown| alive::<Object>(&shown, &k.settings));
    if let Some(settings) = settings {
        follow_settings(client, &settings, &mut rules, &k);
    }
    if let Some(game) = alive::<Object>(client, &k.game) {
        follow_server(&game, &mut rules, &k);
    }
    #[cfg(feature = "present")]
    crate::name_tags::rules_changed();
}

/// Of the tags that overlap on `camera`'s screen only the first stays: an enemy's before a team-mate's, then the
/// nearest.
pub(super) fn sweep(client: &Script, camera: Option<Gd<Camera3D>>, by: &mut Gd<GSSimTagDeclutter>) {
    let k = NAMES.with(Rc::clone);
    let (Some(game), Some(rules)) = (
        alive::<Object>(client, &k.game),
        alive::<Object>(client, &k.tag_rules),
    ) else {
        return;
    };
    let me = client.get(&k.player);
    let mut tags = VarArray::new();
    for other in read_dict(&game, &k._players).values_array().iter_shared() {
        if other == me {
            continue;
        }
        let Ok(body) = other.try_to::<Script>() else {
            continue;
        };
        let Some(tag) = alive::<Node3D>(&body, &k._health_tag) else {
            continue;
        };
        // An older gs-ui's tag cannot make way, and is drawn as before.
        if tags.len() < MOST_TAGS && tag.is_visible_in_tree() && tag.has_method("declutter") {
            tags.push(&tag.to_variant());
        }
    }
    let (view, focal) = camera
        .as_ref()
        .map_or((Transform3D::IDENTITY, 0.0), |camera| {
            (
                camera.get_camera_transform().affine_inverse(),
                f64::from(camera.get_camera_projection().cols[1].y),
            )
        });
    let ranked = camera.is_some() && read::<bool>(&rules, &k.declutter);
    let cap = global("GSHealthTag").map_or(0.0, |tag| number(&tag.get(&k.screen_max)));
    by.bind_mut()
        .sweep(tags.upcast_any_array(), view, focal, ranked, cap);
}

/// The two passes on their own, for a tool or a check; a frame runs them from the client's view.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcTagRules {}

#[godot_api]
impl GSSimFcTagRules {
    /// Copies [param client]'s settings and server rules into the tags' rules now.
    #[func]
    fn sync(client: Gd<Object>) {
        crate::calls::hit("GSSimFcTagRules.sync");
        sync(&client);
    }

    /// Sweeps the tags [param client] draws, as [param camera] sees them.
    #[func]
    fn sweep(client: Gd<Object>, camera: Option<Gd<Camera3D>>) {
        crate::calls::hit("GSSimFcTagRules.sweep");
        sweep(&client, camera, &mut GSSimTagDeclutter::new_gd());
    }
}
