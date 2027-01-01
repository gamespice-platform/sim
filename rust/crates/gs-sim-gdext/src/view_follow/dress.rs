//! Reapply the server's arms set and the live player's team sleeves on a look change.
use super::{GSSimViewFollow, object, reached};
use crate::stock::Stock;
use godot::classes::{RandomNumberGenerator, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
const LOOK: &str = "res://addons/gs_player_char/core/gs_humanoid_look.gd";

fn new_look() -> Option<Obj> {
    try_load::<Script>(LOOK)
        .ok()?
        .call("new", &[])
        .try_to()
        .ok()
}

pub(crate) fn stock(seed: i64) -> Option<Obj> {
    let class = try_load::<Script>(LOOK).ok()?;
    let constants = class.get_script_constant_map();
    let mut rng = RandomNumberGenerator::new_gd();
    rng.set_seed(seed as u64);
    let mut look = new_look()?;
    for (key, name) in [
        ("body", "BODIES"),
        ("skin", "SKIN_TONES"),
        ("hair", "HAIR"),
        ("top", "TOPS"),
        ("bottom", "BOTTOMS"),
    ] {
        let values = constants
            .get(name)?
            .try_to::<godot::builtin::AnyArray>()
            .ok()?;
        if values.is_empty() {
            return None;
        }
        let entry = values.at(rng.randi_range(0, values.len() as i32 - 1) as usize);
        if key == "body" {
            look.set(key, &entry);
        } else {
            look.set(key, &Color::from_html(&entry.stringify())?.to_variant());
        }
    }
    Some(look)
}

pub(crate) fn arm_set(host: &Obj) -> Option<Obj> {
    let set = reached::rule(host) as i64;
    if set <= 0 {
        return None;
    }
    let mut memo = host.get("_arm_set").to::<VarArray>();
    if memo.len() == 2 && memo.at(0).to::<i64>() == set {
        return memo.at(1).try_to().ok();
    }
    let look = stock(set)?;
    memo.clear();
    memo.push(&set.to_variant());
    memo.push(&look.to_variant());
    Some(look)
}

fn team(host: &Obj, body: &Obj, sides: &Obj) -> Option<Obj> {
    if !sides.get("forced").booleanize() {
        return None;
    }
    let look = object(&object(body, "figure")?, "look")?;
    let id = look.get("body").to::<StringName>();
    let key = if sides.get("_ffa").booleanize() {
        if !sides.get("_bodies").to::<Array<StringName>>().contains(&id) {
            return None;
        }
        format!("{id}|ffa")
    } else {
        let team = body.get("team").to::<i64>();
        let side = sides
            .get("_sides")
            .to::<VarDictionary>()
            .get(team)?
            .to::<VarArray>();
        if side.at(0) != id.to_variant() {
            return None;
        }
        format!(
            "{id}|{}|{:.3}",
            side.at(1).to::<Color>().to_html(),
            sides.get("_tint").to::<f64>()
        )
    };
    let mut memo = host.get("_team_set").to::<VarArray>();
    if memo.len() == 3 && memo.at(0).stringify().to_string() == key {
        return memo.at(1).try_to().ok();
    }
    let mut worn = new_look()?;
    for name in ["body", "skin", "hair", "top", "bottom"] {
        worn.set(name, &look.get(name));
    }
    memo.clear();
    memo.push(&key.to_variant());
    memo.push(&worn.to_variant());
    memo.push(&id.to_variant());
    Some(worn)
}

fn camo(script: &Obj, tones: &PackedColorArray) {
    if tones.len() < 4 {
        return;
    }
    let sleeve = tones[0];
    let rgb = |c: Color| Vector3::new(c.r, c.g, c.b);
    let basis = Basis::from_cols(rgb(tones[1]), rgb(tones[2]), rgb(tones[3]));
    let mut named = script.get("_camo_named").to::<VarDictionary>();
    if named.get(sleeve).is_some_and(|v| v == basis.to_variant()) {
        return;
    }
    let Ok(team) =
        try_load::<Script>("res://addons/gs_player_char/nodes/gs_view_arms_team_material.gd")
    else {
        return;
    };
    named.set(sleeve, basis);
    let mut palette = team.get("_camo").to::<VarDictionary>();
    let hex = sleeve.to_html().to_string();
    let key = GString::from(&hex[..6]);
    palette.set(&key, &PackedColorArray::from(&tones.as_slice()[1..4]));
    team.get("_sleeved").to::<VarDictionary>().clear();
}

pub(crate) fn dress(script: &Obj, rig: &mut Obj, id: &StringName) {
    let bare = script
        .get("team_bare_forearms")
        .to::<VarDictionary>()
        .get(id)
        .is_some_and(|v| v.booleanize());
    let sleeves = script.get("body_sleeves").to::<VarDictionary>();
    let tones = sleeves
        .get(id)
        .and_then(|v| v.try_to::<PackedColorArray>().ok())
        .unwrap_or_else(|| {
            let mut palette = PackedColorArray::new();
            palette.push(script.get("SLEEVE_DRAB").to::<Color>());
            for color in script.get("CAMO_DRAB").to::<Array<Color>>().iter_shared() {
                palette.push(color);
            }
            palette
        });
    rig.set("long_sleeves", &(!bare).to_variant());
    if !tones.is_empty() {
        rig.set("sleeve_colour", &tones[0].to_variant());
    }
    camo(script, &tones);
    let gloves = script.get("team_gloves").to::<VarDictionary>();
    let glove = if bare {
        Color::from_rgba(0., 0., 0., 0.).to_variant()
    } else {
        gloves.get(id).unwrap_or_else(|| script.get("GLOVE_COYOTE"))
    };
    rig.set("glove_colour", &glove);
}

fn replace(arms: &mut Obj, look: Option<Obj>) {
    static ARMS: Stock = Stock::new("gs_player_view_arms.gd", &["set_look_override"]);
    if !ARMS.extends(arms) || ARMS.own(arms) != 0 {
        arms.call("set_look_override", vslice![look]);
        return;
    }
    arms.set("_override", &look.to_variant());
    if let Some(own) = object(arms, "own_look")
        && arms.get("look") != look.unwrap_or_else(|| own.clone()).to_variant()
    {
        #[cfg(feature = "arms")]
        if let Ok(mut rig) = arms.clone().try_cast::<godot::classes::Node3D>() {
            crate::arms_tick::build::build(&mut rig, Some(own), arms.get("height").to());
            return;
        }
        let build_now = arms.get("height");
        arms.call("build", vslice![own, build_now]);
    }
}

impl GSSimViewFollow {
    pub(super) fn wear_look(&self, host: &mut Obj, body: &Obj, arms: &mut Obj) {
        static HOST: Stock = Stock::new("fc_view_arms.gd", &["_wear_look"]);
        if !HOST.extends(host) || HOST.own(host) != 0 {
            host.call("_wear_look", &[]);
            return;
        }
        let over = arm_set(host);
        let team = if over.is_none() {
            self.bodies
                .as_ref()
                .and_then(|sides| team(host, body, sides))
        } else {
            None
        };
        let hide = if team.is_some() {
            "_arms_only_fn"
        } else {
            "_no_hide_fn"
        };
        arms.set("hide_vertex_fn", &host.get(hide));
        let look = over.or(team);
        if host.get("_sleeves").booleanize()
            && let Some(script) = &self.script
        {
            let worn = look.clone().or_else(|| object(arms, "own_look"));
            let id = worn.map_or_else(StringName::default, |look| look.get("body").to());
            dress(script, arms, &id);
        }
        replace(arms, look);
    }
}

#[godot_api(secondary)]
impl GSSimViewFollow {
    #[func]
    fn wear(&self, mut host: Obj, body: Obj, mut arms: Obj) {
        let _entered = crate::stock::entered(&host, "_wear_look");
        self.wear_look(&mut host, &body, &mut arms);
    }
    #[func]
    fn dress_rig(script: Obj, mut arms: Obj, id: StringName) {
        dress(&script, &mut arms, &id);
    }
}
