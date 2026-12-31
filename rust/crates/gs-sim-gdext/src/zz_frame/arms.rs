//! View-arm mounting, profile look and held-arm tuning for a survivor.
use super::{GSSimZzFrame, Obj, node3d, obj};
use crate::stock::Stock;
use godot::classes::{Node3D, RandomNumberGenerator, Script};
use godot::prelude::*;
static CLIENT: Stock = Stock::new("zz_client_view.gd", &["_make_view_arms"]);
static PLAYER: Stock = Stock::new("zz_player.gd", &["view_look", "_atlas"]);
static GAME: Stock = Stock::new("zz_game.gd", &["side_colour"]);
const LOOK: &str = "res://addons/gs_player_char/core/gs_humanoid_look.gd";

fn tune(arms: &mut Obj, shared: bool) {
    if shared
        && let Ok(script) =
            try_load::<Script>("res://addons/gs_player_char/nodes/gs_held_view_arms.gd")
        && let Some(row) = script.get_script_constant_map().get("TUNING")
    {
        for (key, value) in row.to::<VarDictionary>().iter_shared() {
            arms.set(&key.to::<StringName>(), &value);
        }
        return;
    }
    arms.set("arm_girth", &0.8.to_variant());
    arms.set("forearm_taper", &0.8.to_variant());
    arms.set("reach_extend_max", &0.7.to_variant());
    arms.set("sleeve_smooth_levels", &2i64.to_variant());
    arms.set("swap_ease", &0.15.to_variant());
}

fn skin(player: &Obj, seed: u32) -> Option<StringName> {
    let class = try_load::<Script>("res://game/zz_avatars.gd").ok()?;
    let skins = class
        .get_script_constant_map()
        .get("SKINS")?
        .to::<Array<StringName>>();
    let mut id = player.get("class_skin").to::<StringName>();
    if id.is_empty()
        && let Some(avatar) = obj(player, "avatar")
        && avatar.get("schema_id").stringify() == "zz_people"
    {
        let parts = avatar.get("parts").to::<VarDictionary>();
        id = parts
            .get(StringName::from("skin"))
            .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
    }
    if skins.contains(&id) {
        return Some(id);
    }
    skins.get((seed & 0x7fffffff) as usize % 6)
}

fn luminance(c: Color) -> f32 {
    c.r * 0.2126 + c.g * 0.7152 + c.b * 0.0722
}

fn look(player: &mut Obj, colour: Color) -> Option<Obj> {
    if !PLAYER.extends(player) || PLAYER.own(player) != 0 {
        return player.call("view_look", vslice![colour]).try_to().ok();
    }
    let seed = player.get("player_id").stringify().to_variant().hash_u32();
    let skin = skin(player, seed)?;
    let letter = skin.to_string().chars().last()?;
    let index = "abcdefghijklmnopqr".find(letter)?;
    let mut class = try_load::<Script>(LOOK).ok()?;
    let constants = class.get_script_constant_map();
    let bodies = constants.get("BODIES")?.to::<Array<StringName>>();
    let mut look = class.call("new", &[]).try_to::<Obj>().ok()?;
    look.set("body", &bodies.at(index % bodies.len()).to_variant());
    let mut rng = RandomNumberGenerator::new_gd();
    let hash = if seed == 0 {
        format!("res://assets/kenney/characters/Textures/texture-{letter}.png")
            .to_variant()
            .hash_u32()
    } else {
        seed
    };
    rng.set_seed(u64::from(hash));
    let mut pick = |name: &str| -> Option<Color> {
        let list = constants.get(name)?.to::<Array<GString>>();
        Color::from_html(&list.at(rng.randi_range(0, list.len() as i32 - 1) as usize))
    };
    let tone = pick("SKIN_TONES")?;
    let top = pick("TOPS")?;
    let bottom = pick("BOTTOMS")?;
    let figure = try_load::<Script>("res://game/zz_figure.gd").ok()?;
    let hairs = figure
        .get_script_constant_map()
        .get("HAIR")?
        .to::<VarArray>();
    let mut chosen = rng.randi_range(0, hairs.len() as i32 - 1) as usize;
    let mut hair = Color::WHITE;
    for _ in 0..hairs.len() {
        hair = Color::from_html(&hairs.at(chosen).stringify())?;
        if (luminance(hair) - luminance(tone)).abs() >= 0.2
            && (luminance(hair) - luminance(top)).abs() >= 0.1
        {
            break;
        }
        chosen = (chosen + 1) % hairs.len();
    }
    look.set("skin", &tone.to_variant());
    look.set("top", &top.lerp(colour, 0.62).to_variant());
    look.set("bottom", &bottom.to_variant());
    look.set("hair", &hair.to_variant());
    Some(look)
}

pub(super) fn make(client: &mut Obj, shared: bool) {
    if !CLIENT.extends(client) || CLIENT.own(client) != 0 {
        client.call("_make_view_arms", &[]);
        return;
    }
    let (Some(mut camera), Some(mut player), Some(mut game)) = (
        node3d(client, "camera"),
        obj(client, "player"),
        obj(client, "game"),
    ) else {
        return;
    };
    let mut pivot = Node3D::new_alloc();
    pivot.set_name("ViewArmsYaw");
    client.set("_arms_yaw", &pivot.to_variant());
    camera.add_child(&pivot);
    let Some(mut class) = crate::zz_tick::global("GSPlayerViewArms") else {
        return;
    };
    let Ok(mut rig) = class.call("new", &[]).try_to::<Gd<Node3D>>() else {
        return;
    };
    rig.set_name("ViewArms");
    rig.set("hide_until_fitted", &true.to_variant());
    tune(rig.upcast_mut::<Object>(), shared);
    client.set("view_arms", &rig.to_variant());
    pivot.add_child(&rig);
    let colour = if !GAME.extends(&game) || GAME.own(&game) != 0 {
        game.call("side_colour", vslice![1i64]).to()
    } else {
        Color::from_rgb(0.36, 0.62, 0.95)
    };
    let look = look(&mut player, colour);
    #[cfg(feature = "arms")]
    crate::arms_tick::build::build(&mut rig, look, 1.83);
    #[cfg(not(feature = "arms"))]
    rig.call("build", vslice![look, 1.83]);
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn make_view_arms(&self, mut client: Obj) {
        make(&mut client, self.s.shared_fit);
    }
    #[func]
    fn tune_view_arms(mut arms: Obj, shared: bool) {
        tune(&mut arms, shared);
    }
}
