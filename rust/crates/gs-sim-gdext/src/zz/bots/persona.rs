//! New stand-ins join an existing drive. Keep their first draw and aim
//! settings in the same dictionaries used by persona reload and spectator UI.
use super::GSSimZzBots;
use crate::{
    game_frame::{num, obj},
    stock::Stock,
    zz_asks::dict,
    zz_tick::{Obj, global, rows},
};
use godot::{classes::RandomNumberGenerator, prelude::*};

static BOTS: Stock = Stock::new(
    "zz_bots_base.gd",
    &["_memory", "_apply_persona", "_class_persona", "_seed_of"],
);
static GAME: Stock = Stock::new("zz_game.gd", &["personas"]);
static POOL: Stock = Stock::new(
    "gs_bot_persona_pool.gd",
    &["assign", "draw", "candidates", "weight_of"],
);
static PERSONA: Stock = Stock::new("gs_bot_persona.gd", &["profile_over"]);

fn pool(game: &mut Obj) -> Option<Obj> {
    if GAME.own(game) == 0
        && let Some(pool) = obj(game, "_personas")
        && obj(game, "config")
            .is_none_or(|config| config.get("bot_personas") == game.get("_personas_text"))
    {
        return Some(pool);
    }
    game.call("personas", &[]).try_to().ok()
}

fn draw(pool: &mut Obj, id: &Variant, rng: &mut Gd<RandomNumberGenerator>) -> Option<Obj> {
    if !POOL.extends(pool) || POOL.own(pool) != 0 {
        return pool.call("assign", vslice![*id, *rng]).try_to().ok();
    }
    let mut given = crate::any_dict::read(dict(pool, "_given"));
    if let Some(persona) = given.get(id) {
        return persona.try_to().ok();
    }
    let roll = f64::from(rng.randf()).clamp(0., 0.999999);
    let weights = dict(pool, "override");
    let mut choices = Vec::new();
    let mut total = 0.;
    for persona in rows(&pool.get("personas"))
        .iter()
        .filter_map(|v| v.try_to::<Obj>().ok())
    {
        let weight = if weights.is_empty() {
            num(&persona, "weight")
        } else {
            weights
                .get(&persona.get("id"))
                .map_or(0., |v| crate::game_frame::float(&v))
        };
        if weight > 0. {
            total += weight;
            choices.push((persona, weight));
        }
    }
    let mut point = roll * total;
    let selected = if choices.is_empty() {
        global("GSBotPersona")?
            .call("new", &[])
            .try_to::<Obj>()
            .ok()?
    } else {
        let mut selected = choices.last()?.0.clone();
        for (persona, weight) in choices {
            point -= weight;
            if point < 0. {
                selected = persona;
                break;
            }
        }
        selected
    };
    given.set(id, &selected);
    Some(selected)
}

fn assign(owner: &mut Obj, who: &Obj, memory: &mut VarDictionary) -> Option<()> {
    let id = who.get("player_id");
    let mut game = obj(owner, "game")?;
    let mut pool = pool(&mut game)?;
    let want = obj(who, "class_def")
        .and_then(|class| dict(&class, "attributes").get(&"persona".to_variant()))
        .map(|v| v.to_string())
        .unwrap_or_default();
    let chosen = if want.is_empty() {
        None
    } else {
        rows(&pool.get("personas"))
            .iter()
            .filter_map(|v| v.try_to::<Obj>().ok())
            .find(|p| p.get("id").to_string() == want)
    };
    let mut persona = match chosen {
        Some(persona) => persona,
        None => draw(&mut pool, &id, &mut owner.get("_rng").try_to().ok()?)?,
    };
    let meta = "gs_bot_settings";
    let mut settings = if game.has_meta(meta) {
        game.get_meta(meta).try_to::<Obj>().ok()?
    } else {
        let value = global("GSBotSettings")?.call("new", &[]);
        game.set_meta(meta, &value);
        value.try_to::<Obj>().ok()?
    };
    if PERSONA.own(&persona) != 0
        || !persona.get("difficulty").to_string().is_empty()
        || !dict(&persona, "skill").is_empty()
    {
        let profile = persona.call("profile_over", vslice![settings.get("profile")]);
        if !profile.is_nil() {
            settings = global("GSBotSettings")?.call("new", &[]).try_to().ok()?;
            settings.set("profile", &profile);
        }
    }
    let seed = i64::from(id.stringify().to_variant().hash_u32());
    let aim = global("GSBotAim")?.call("new", vslice![seed, settings]);
    memory.set("persona", &persona);
    memory.remove("behave");
    memory.set("aim", &aim);
    Some(())
}

pub(super) fn make(owner: &mut Obj, who: &Obj) -> Option<VarDictionary> {
    if BOTS.own(owner) & 1 != 0 {
        return owner.call("_memory", vslice![*who]).try_to().ok();
    }
    let mut state = crate::any_dict::read(dict(owner, "_state"));
    let id = who.get("player_id");
    if let Some(raw) = state.get(&id) {
        return raw.try_to().ok();
    }
    let mut memory = vdict! {
        "path"=>&PackedVector3Array::new(),"path_at"=>-100.0f64,"goal"=>Vector3::INF,
        "partial"=>false,"now"=>f64::NAN,"target_at"=>Vector3::INF,
        "stuck_at"=>Vector3::INF,"stuck_time"=>0.0f64,"use_until"=>-1.0f64
    };
    if BOTS.own(owner) & 14 != 0 {
        owner.call("_apply_persona", vslice![id, memory]);
    } else {
        assign(owner, who, &mut memory)?;
    }
    state.set(&id, &memory);
    Some(memory)
}

#[godot_api(secondary)]
impl GSSimZzBots {
    #[func]
    fn memory_for(mut owner: Obj, who: Obj) -> VarDictionary {
        let _entered = crate::stock::entered(&owner, "_memory");
        make(&mut owner, &who).unwrap_or_default()
    }
}
