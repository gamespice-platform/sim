//! `GSSimZombieHazards`: one tick of everything thrown and everything burning in Zombie Zone (`zz_hazards.gd`,
//! `zz_grenades.gd`). The script keeps the entries and says what a thing does when it lands or goes off; the loops, the
//! rays and the tests against the survivors are here.

use godot::builtin::AnyArray;
use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

use crate::stock::Stock;
use crate::zz_survivor::{is_alive, object, read, stand};
use crate::zz_tick::Obj;

static GAME: Stock = Stock::new(
    "zz_game.gd",
    &[
        "survivors_within",
        "survivors",
        "hazard_damage",
        "burn_zombie",
        "explode",
    ],
);
static HAZARDS: Stock = Stock::new("zz_hazards.gd", &["_occupants", "_victim_key", "_pay"]);
#[cfg(feature = "survivors")]
static LANE: Stock = Stock::new("zz_survivors_lane.gd", &["within"]);

/// The three callables supplied by ZzHazards may be replaced independently.
pub(crate) fn pool_game(hook: &Callable, method: &str, mask: u32) -> Option<Obj> {
    let owner = hook.object()?;
    if hook.get_bound_arguments_count() != 0
        || hook.method_name()? != method
        || !HAZARDS.extends(&owner)
        || HAZARDS.own(&owner) & mask != 0
    {
        return None;
    }
    object(owner.get("game"))
}

pub(crate) fn survivors_within(
    game: &mut Obj,
    at: Vector3,
    radius: f64,
    vertical: f64,
) -> AnyArray {
    #[cfg(feature = "survivors")]
    if GAME.extends(game)
        && GAME.own(game) & 3 == 0
        && let Some(mut lane) = object(game.get("survivors_lane"))
        && LANE.extends(&lane)
        && LANE.own(&lane) == 0
        && let Ok(around) = lane
            .get("_around")
            .try_to::<Gd<super::around::GSSimZzAround>>()
    {
        let calls = crate::zz_tick::int(&lane, "calls") + 1;
        lane.set("calls", &calls.to_variant());
        return around
            .bind()
            .within(crate::zz_asks::survivors_array(game), at, radius, vertical)
            .upcast_any_array();
    }
    game.call("survivors_within", vslice![at, radius, vertical])
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

pub(crate) fn hazard_damage(game: &mut Obj, player: &Obj, amount: f64, owner: i64, kind: &Variant) {
    if !GAME.extends(game) || GAME.own(game) & 4 != 0 {
        game.call("hazard_damage", vslice![player, amount, owner, kind]);
        return;
    }
    let mut backlog = table(game, "_hurt_backlog");
    let key = player.get("player_id");
    let owed = backlog.get(&key).and_then(|v| number(&v)).unwrap_or(0.0) + amount;
    let due = if owed >= 1.0 { owed.floor() } else { 0.0 };
    backlog.set(&key, &(owed - due).to_variant());
    if due == 0.0 {
        return;
    }
    let Some(mut combat) = object(game.get("combat")) else {
        return;
    };
    let damage_type = crate::gs_combat::direct::kind(&mut combat, kind.to::<StringName>());
    let Some(mut hit) =
        crate::gs_combat::direct::make(owner, read(player, "entity_id"), due, damage_type)
    else {
        return;
    };
    hit.set("tick", &game.get("_tick"));
    hit.set("weapon_id", kind);
    hit.set(
        "context",
        &vdict! {"why"=>StringName::from("hazard")}.to_variant(),
    );
    crate::gs_combat::direct::apply(&mut combat, hit);
    game.emit_signal(
        "player_hurt",
        vslice![key, due, crate::zz_survivor::feet(player)],
    );
}

fn burn_zombie(game: &mut Obj, npc: &Obj, amount: f64) {
    if !GAME.extends(game) || GAME.own(game) & 8 != 0 {
        game.call("burn_zombie", vslice![npc, amount]);
        return;
    }
    let (Some(mut horde), Some(mut combat)) =
        (object(game.get("horde")), object(game.get("combat")))
    else {
        return;
    };
    let id = crate::zz_asks::npc_id(game, &mut horde, npc);
    if id == 0 {
        return;
    }
    let fire = StringName::from("fire");
    let damage_type = crate::gs_combat::direct::kind(&mut combat, fire.clone());
    let Some(mut hit) = crate::gs_combat::direct::make(0, id, amount, damage_type) else {
        return;
    };
    hit.set("tick", &game.get("_tick"));
    hit.set("weapon_id", &fire.to_variant());
    crate::gs_combat::direct::apply(&mut combat, hit);
}

static GRENADES: Stock = Stock::new(
    "zz_grenades.gd",
    &[
        "_victims_at_large",
        "_damage",
        "_go_off",
        "_apply",
        "_blind_left",
    ],
);

fn grenade_owner(call: &Callable, method: &str, mask: u32) -> Option<Obj> {
    let owner = call.object()?;
    if call.get_bound_arguments_count() != 0
        || call.method_name()? != method
        || !GRENADES.extends(&owner)
        || GRENADES.own(&owner) & mask != 0
    {
        return None;
    }
    Some(owner)
}

pub(crate) fn grenade_victims(call: &Callable) -> Option<VarArray> {
    Some(GSSimZombieHazards::victims(grenade_owner(
        call,
        "_victims_at_large",
        1,
    )?))
}

pub(crate) fn grenade_damage(
    call: &Callable,
    by: i64,
    to: i64,
    amount: f64,
    kind: &Variant,
    weapon: &StringName,
) -> bool {
    let Some(owner) = grenade_owner(call, "_damage", 2) else {
        return false;
    };
    let Some(mut game) = object(owner.get("game")) else {
        return false;
    };
    let Some(mut combat) = object(game.get("combat")) else {
        return false;
    };
    let kind = kind.try_to::<StringName>().map_or_else(
        |_| kind.clone(),
        |name| crate::gs_combat::direct::kind(&mut combat, name),
    );
    if let Some(mut hit) = crate::gs_combat::direct::make(by, to, amount, kind) {
        hit.set("tick", &game.get("_tick"));
        let weapon = if weapon == &StringName::default() {
            StringName::from("fire")
        } else {
            weapon.clone()
        };
        hit.set("weapon_id", &weapon.to_variant());
        if crate::zz_asks::player_for_entity(&mut game, to).is_some() {
            hit.set(
                "context",
                &vdict! {"why"=>StringName::from("hazard")}.to_variant(),
            );
        }
        crate::gs_combat::direct::apply(&mut combat, hit);
    }
    true
}

static PHYS: Stock = Stock::new("zz_phys_props.gd", &["reached", "blast_in", "blast"]);
static ZONES: Stock = Stock::new("gs_utility_zones.gd", &["detonate"]);
static PLAYER: Stock = Stock::new("zz_player.gd", &["is_up", "is_pinned", "feet", "heal_real"]);

fn heal(player: &mut Obj, amount: f64) {
    if !PLAYER.extends(player) || PLAYER.own(player) & 9 != 0 {
        player.call("heal_real", vslice![amount]);
        return;
    }
    let Some(mut health) = object(player.get("health")) else {
        return;
    };
    if !crate::zz_survivor::is_up(player) || amount <= 0.0 {
        return;
    }
    let max = field(&health, "max_health");
    let real = crate::zz_survivor::real_health(player);
    let total = real + amount.min((max - real).max(0.0));
    let temp = field(player, "temp_health").min((max - total).max(0.0));
    player.set("temp_health", &temp.to_variant());
    health.set("health", &(total + temp).to_variant());
}

fn reached(game: &Obj, phys: &mut Obj, at: Vector3, who: AnyArray, walled: bool) -> AnyArray {
    if !PHYS.extends(phys) || PHYS.own(phys) & 1 != 0 {
        return phys.call("reached", vslice![game, at, who, walled]).to();
    }
    if !walled || who.is_empty() {
        return who;
    }
    #[cfg(all(
        feature = "survivors",
        feature = "brain",
        feature = "threat",
        feature = "seek"
    ))]
    if let Some(ray) = super::bots::wall_ray(game) {
        let ray = ray.bind();
        let visible: VarArray = who
            .iter_shared()
            .filter(|v| {
                let Some(body) = object(v.clone()) else {
                    return false;
                };
                let feet = if PLAYER.extends(&body) {
                    crate::zz_survivor::feet(&body)
                } else {
                    crate::gs_npc_ai::npc::position(&body)
                };
                ray.line(at, feet + Vector3::UP)
            })
            .collect();
        return visible.upcast_any_array();
    }
    phys.call("reached", vslice![game, at, who, walled]).to()
}

fn blast(
    game: &Obj,
    phys: &mut Obj,
    at: Vector3,
    radius: f64,
    amount: f64,
    owner: i64,
    kind: &StringName,
) {
    if !PHYS.extends(phys) || PHYS.own(phys) & 2 != 0 {
        phys.call("blast_in", vslice![game, at, radius, amount, owner, kind]);
        return;
    }
    if PHYS.own(phys) & 4 != 0 {
        phys.call("blast", vslice![at, radius, amount, owner]);
    } else if let Some(mut field) = object(phys.get("field"))
        && read::<bool>(&field, "authoritative")
    {
        #[cfg(feature = "prop_field")]
        if !field.get("_telling").booleanize()
            && let Ok(mut core) = field
                .get("_native")
                .try_to::<Gd<crate::prop_field::GSSimPropField>>()
        {
            core.bind_mut().blast(at, radius, amount, 12.0, owner);
        } else {
            field.call("blast", vslice![at, radius, amount, 12.0, owner]);
        }
        #[cfg(not(feature = "prop_field"))]
        field.call("blast", vslice![at, radius, amount, 12.0, owner]);
    }
    game.clone()
        .emit_signal("exploded", vslice![at, radius, kind]);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn explode(
    game: &mut Obj,
    at: Vector3,
    radius: f64,
    amount: f64,
    owner: i64,
    kind: StringName,
    survivor_scale: f64,
    walled: bool,
) {
    if !GAME.extends(game) || GAME.own(game) & 16 != 0 {
        game.call(
            "explode",
            vslice![at, radius, amount, owner, kind, survivor_scale, walled],
        );
        return;
    }
    let (Some(mut combat), Some(mut phys)) = (
        object(game.get("combat")),
        object(game.get("map")).and_then(|map| object(map.get("phys_props"))),
    ) else {
        return;
    };
    if let Some(mut horde) = object(game.get("horde")) {
        let near = crate::zz_asks::zombies_near(&mut horde, at, radius);
        for npc in reached(game, &mut phys, at, near, walled)
            .iter_shared()
            .filter_map(object)
        {
            let entity = crate::zz_asks::npc_id(game, &mut horde, &npc);
            let position = crate::gs_npc_ai::npc::position(&npc);
            let falloff = 1.0 - (f64::from(position.distance_to(at)) / radius).clamp(0.0, 0.9);
            let blast_kind = crate::gs_combat::direct::kind(&mut combat, "blast".into());
            let Some(mut hit) =
                crate::gs_combat::direct::make(owner, entity, amount * falloff, blast_kind)
            else {
                continue;
            };
            hit.set("point", &position.to_variant());
            hit.set(
                "direction",
                &(position - at).normalized_or_zero().to_variant(),
            );
            hit.set("tick", &game.get("_tick"));
            hit.set("weapon_id", &kind.to_variant());
            crate::gs_combat::direct::apply(&mut combat, hit);
        }
        bang(&mut horde, at, radius);
    }
    if survivor_scale > 0.0 {
        let near = survivors_within(game, at, radius, 3.0);
        for mut player in reached(game, &mut phys, at, near, walled)
            .iter_shared()
            .filter_map(object)
        {
            let custom = PLAYER.own(&player);
            let feet = if custom & 4 != 0 {
                player.call("feet", &[]).to()
            } else {
                crate::zz_survivor::feet(&player)
            };
            let falloff = 1.0 - (f64::from(feet.distance_to(at)) / radius).clamp(0.0, 0.9);
            let blast_kind = crate::gs_combat::direct::kind(&mut combat, "blast".into());
            let Some(mut hit) = crate::gs_combat::direct::make(
                0,
                read(&player, "entity_id"),
                amount * survivor_scale * falloff,
                blast_kind,
            ) else {
                continue;
            };
            hit.set("tick", &game.get("_tick"));
            hit.set("weapon_id", &kind.to_variant());
            hit.set(
                "context",
                &vdict! {"why"=>StringName::from("hazard")}.to_variant(),
            );
            crate::gs_combat::direct::apply(&mut combat, hit);
            let up = if custom & 1 != 0 {
                player.call("is_up", &[]).booleanize()
            } else {
                crate::zz_survivor::is_up(&player)
            };
            let pinned = if custom & 2 != 0 {
                player.call("is_pinned", &[]).booleanize()
            } else {
                crate::zz_survivor::is_pinned(&player)
            };
            if up
                && !pinned
                && let Some(mut controller) = object(player.get("controller"))
            {
                let away = crate::zz_survivor::feet(&player) - at;
                let sector = (away.x.atan2(-away.z) / std::f32::consts::FRAC_PI_4).round() as i64;
                let index = if Vector2::new(away.x, away.z).length() < 0.001 {
                    0
                } else {
                    sector.rem_euclid(8)
                };
                controller.call(
                    "add_modifier",
                    vslice![StringName::from(&format!("zz_knock_{index}"))],
                );
            }
        }
    }
    blast(game, &mut phys, at, radius, amount, owner, &kind);
}

fn bang(horde: &mut Obj, at: Vector3, radius: f64) {
    horde.call("blast", vslice![at, radius * 1.2]);
    if let Some(mut sounds) = object(horde.get("sounds")) {
        let now = horde.call("now", &[]);
        sounds.call("emit", vslice![2_i64, at, 50.0, now, 0.5]);
    }
}

fn detonate(grenades: &mut Obj, id: Variant, mut g: Obj, def: Variant) {
    if !GRENADES.extends(grenades) || GRENADES.own(grenades) & 4 != 0 {
        grenades.call("_go_off", vslice![id, g, def]);
        return;
    }
    let (Some(game), Some(mut zones), Some(def)) = (
        object(grenades.get("game")),
        object(grenades.get("zones")),
        object(def),
    ) else {
        return;
    };
    let at = read::<Vector3>(&g, "position") + Vector3::new(0., 0.1, 0.);
    g.set("position", &at.to_variant());
    let splash = object(def.get("tuning"))
        .filter(|b| !b.get("splash_radius").is_nil())
        .map_or(0., |b| field(&b, "splash_radius"));
    let reach = real(&table(&def, "params"), "effect_radius", 0.).max(splash);
    let now = crate::zz_asks::now(&game);
    let mut spots = grenades.get("_spots").to::<Array<VarDictionary>>();
    spots.push(&vdict! {"at"=>at,"reach"=>reach,"until"=>now});
    let events = if ZONES.extends(&zones) && ZONES.own(&zones) == 0 {
        crate::gs_weapon::grenade::GSSimGrenade::detonate(zones.clone(), g.clone(), def)
    } else {
        zones.call("detonate", vslice![g, def]).to()
    };
    let Some(mut hazards) = object(game.get("hazards")) else {
        return;
    };
    hazards.emit_signal("landed", vslice![id, StringName::from("smoke"), at]);
    let mut blinded = 0.0_f64;
    for event in events.iter_shared() {
        let name = event
            .get("event")
            .unwrap_or_default()
            .stringify()
            .to_string();
        if GRENADES.own(grenades) & 8 != 0 {
            grenades.call("_apply", vslice![event, g]);
        } else {
            let owner = read::<i64>(&g, "owner_entity");
            let position = point(&event, "position");
            let radius = real(&event, "radius", 0.);
            let seconds = real(&event, "seconds", 0.);
            match name.as_str() {
                "detonated" => match event
                    .get("kind")
                    .unwrap_or_default()
                    .stringify()
                    .to_string()
                    .as_str()
                {
                    "frag" => {
                        game.clone().emit_signal(
                            "exploded",
                            vslice![position, radius, StringName::from("grenade")],
                        );
                        if let Some(mut horde) = object(game.get("horde")) {
                            bang(&mut horde, position, radius);
                        }
                    }
                    "flash" => {
                        hazards.call(
                            "add",
                            vslice![StringName::from("flash"), position, radius, 0.5, 0., owner],
                        );
                    }
                    _ => {}
                },
                "blind" => {
                    grenades.call("_blind", vslice![whole(&event, "victim"), at]);
                }
                "smoke" => {
                    let area = hazards.call(
                        "add",
                        vslice![
                            StringName::from("smoke"),
                            position,
                            radius,
                            seconds,
                            0.,
                            owner
                        ],
                    );
                    grenades.call("_block_sight", vslice![area, position, radius, seconds]);
                }
                "fire" => {
                    hazards.call(
                        "add",
                        vslice![
                            StringName::from("fire"),
                            position,
                            radius,
                            seconds,
                            0.,
                            owner
                        ],
                    );
                    spots.push(&vdict!{"at"=>position,"reach"=>radius+2.0,"until"=>crate::zz_asks::now(&game)+seconds});
                }
                _ => {}
            }
        }
        let victim = whole(&event, "victim");
        if name == "blind" && victim / 1_000_000_000_000 == 2 {
            let left = if GRENADES.own(grenades) & 16 != 0 {
                number(&grenades.call("_blind_left", vslice![victim])).unwrap_or_default()
            } else {
                object(zones.get("ledger")).map_or(0., |ledger| {
                    let until = table(&ledger, "_ends")
                        .get(victim)
                        .and_then(|v| number(&v))
                        .unwrap_or_default();
                    (until - field(&ledger, "_now")).max(0.)
                })
            };
            blinded = blinded.max(left);
        }
    }
    if blinded > 0.0
        && let Some(mut horde) = object(game.get("horde"))
    {
        horde.call("lure", vslice![at, blinded, reach]);
    }
}

/// Half a survivor's height: what a thrown thing has to pass near.
const MIDDLE: f32 = 0.9;
/// How far above or below its floor an area still reaches a survivor.
const AREA_REACH: f32 = 1.0;
/// How long a thing without a fuse flies at most.
const LONGEST_FLIGHT: f64 = 8.0;
/// How long a survivor keeps burning out of the fire.
const SURVIVOR_AFTERBURN: f64 = 0.6;
/// `ZzZombieBody.FLAG_BURNING`.
const FLAG_BURNING: i64 = 1;
/// How high a zombie's eyes are.
const ZOMBIE_EYE: f32 = 1.5;
/// How far off a surface a bounced grenade is put.
const OFF_WALL: f32 = 0.02;

pub(super) fn number(of: &Variant) -> Option<f64> {
    of.try_to::<f64>()
        .ok()
        .or_else(|| of.try_to::<i64>().ok().map(|whole| whole as f64))
}

pub(super) fn real(entry: &VarDictionary, name: &str, or: f64) -> f64 {
    entry.get(name).and_then(|v| number(&v)).unwrap_or(or)
}

pub(super) fn whole(entry: &VarDictionary, name: &str) -> i64 {
    real(entry, name, 0.0) as i64
}

pub(super) fn point(entry: &VarDictionary, name: &str) -> Vector3 {
    entry
        .get(name)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

pub(super) fn put(entry: &mut VarDictionary, name: &str, value: Variant) {
    entry.set(&name.to_variant(), &value);
}

pub(super) fn field(of: &Gd<Object>, name: &str) -> f64 {
    number(&of.get(name)).unwrap_or(0.0)
}

pub(super) fn table(of: &Gd<Object>, name: &str) -> VarDictionary {
    of.get(name).try_to().unwrap_or_default()
}

/// One row of `GSUtilityZones.victims`.
fn victim(id: i64, feet: Variant, eye: Variant, forward: Variant) -> Variant {
    let mut row = VarDictionary::new();
    put(&mut row, "id", id.to_variant());
    put(&mut row, "position", feet);
    put(&mut row, "eye", eye);
    put(&mut row, "forward", forward);
    row.to_variant()
}

/// The entries' ids now: a callback may add or drop entries while the loop runs.
pub(super) fn ids(entries: &VarDictionary) -> Vec<Variant> {
    entries.keys_array().iter_shared().collect()
}

/// A survivor who can be hurt, where it stood when the tick asked.
struct Stood {
    who: Gd<Object>,
    feet: Vector3,
}

impl Stood {
    /// Asked again on a match: an earlier hit of this tick may have killed it.
    fn in_play(&self) -> bool {
        self.who.is_instance_valid() && is_alive(&self.who) && !read::<bool>(&self.who, "watching")
    }
}

/// The game for one tick, with the survivors and the ray gathered the first time something needs them.
struct Field {
    game: Gd<Object>,
    survivors: Option<Vec<Stood>>,
    ray: Option<
        Option<(
            Gd<PhysicsDirectSpaceState3D>,
            Gd<PhysicsRayQueryParameters3D>,
        )>,
    >,
}

impl Field {
    fn new(game: Gd<Object>) -> Self {
        Self {
            game,
            survivors: None,
            ray: None,
        }
    }

    fn survivors(&mut self) -> &[Stood] {
        let game = &self.game;
        self.survivors.get_or_insert_with(|| {
            crate::zz_asks::survivors(game)
                .into_iter()
                .filter_map(|who| stand(&who).map(|(feet, _)| Stood { who, feet }))
                .collect()
        })
    }

    /// The first survivor whose middle is within `radius` of the segment.
    fn struck(&mut self, from: Vector3, to: Vector3, radius: f64) -> Option<Variant> {
        let along = to - from;
        let length = along.length_squared();
        self.survivors()
            .iter()
            .find(|s| {
                let middle = s.feet + Vector3::new(0.0, MIDDLE, 0.0);
                let t = if length > 0.0 {
                    ((middle - from).dot(along) / length).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                f64::from((from + along * t).distance_to(middle)) <= radius && s.in_play()
            })
            .map(|s| s.who.get("player_id"))
    }

    fn within(&mut self, at: Vector3, radius: f64) -> Vec<Gd<Object>> {
        self.survivors()
            .iter()
            .filter(|s| {
                let off = s.feet - at;
                off.y.abs() <= AREA_REACH
                    && f64::from(Vector2::new(off.x, off.z).length()) <= radius
                    && s.in_play()
            })
            .map(|s| s.who.clone())
            .collect()
    }

    /// Where the segment first meets the world, and the surface's normal.
    fn hit(&mut self, from: Vector3, to: Vector3) -> Option<(Vector3, Vector3)> {
        let game = &self.game;
        let (space, query) = self
            .ray
            .get_or_insert_with(|| {
                let space = game
                    .clone()
                    .try_cast::<Node3D>()
                    .ok()?
                    .get_world_3d()?
                    .get_direct_space_state()?;
                let mut query = PhysicsRayQueryParameters3D::new_gd();
                query.set_collision_mask(crate::zz_asks::world_mask(game) as u32);
                Some((space, query))
            })
            .as_mut()?;
        query.set_from(from);
        query.set_to(to);
        let found = space.intersect_ray(&*query);
        let at = found.get("position")?.try_to().ok()?;
        Some((at, point(&found, "normal")))
    }

    fn zombies(&mut self, at: Vector3, radius: f64) -> Option<AnyArray> {
        let mut horde = object(self.game.get("horde"))?;
        Some(crate::zz_asks::zombies_near(&mut horde, at, radius))
    }

    /// Standing in the fire: gathered here, and the game asked only when a whole point is owed.
    fn hurt(&mut self, player: &Gd<Object>, amount: f64, owner: i64, kind: &Variant) {
        let mut backlog = table(&self.game, "_hurt_backlog");
        let key = player.get("player_id");
        let owed = backlog.get(&key).and_then(|v| number(&v)).unwrap_or(0.0) + amount;
        if owed < 1.0 {
            backlog.set(&key, &owed.to_variant());
            return;
        }
        hazard_damage(&mut self.game, player, amount, owner, kind);
    }
}

/// `GSGrenade.step` with the world's ray: true when it goes off.
fn step(g: &mut Gd<Object>, world: &mut Field, dt: f64) -> bool {
    let fuse = read::<i64>(g, "fuse");
    let mut velocity: Vector3 = read(g, "velocity");
    if fuse <= 0
        && object(g.get("spawn"))
            .is_some_and(|spawn| read::<Vector3>(&spawn, "velocity") == Vector3::ZERO)
    {
        return true;
    }
    g.set("fuse", &(fuse - 1).to_variant());
    if read::<bool>(g, "stuck") {
        return fuse <= 1;
    }
    let Some(rules) = object(g.get("rules")) else {
        return fuse <= 1;
    };
    velocity.y -= (field(g, "gravity") * dt) as f32;
    velocity *= (-field(&rules, "damping") * dt).exp() as f32;
    let from: Vector3 = read(g, "position");
    let to = from + velocity * dt as f32;
    let Some((mut at, normal)) = world.hit(from, to) else {
        g.set("velocity", &velocity.to_variant());
        g.set("position", &to.to_variant());
        return fuse <= 1;
    };
    let bounces = read::<i64>(g, "bounces") + 1;
    g.set("bounces", &bounces.to_variant());
    let impact = read::<bool>(g, "explode_on_impact");
    if !impact && read::<bool>(g, "sticks") {
        g.set("stuck", &true.to_variant());
        velocity = Vector3::ZERO;
    } else if !impact {
        let into = normal * velocity.dot(normal);
        velocity = (velocity - into) * field(&rules, "friction") as f32
            - into * field(&rules, "bounce") as f32;
        at += normal * OFF_WALL;
        let most = field(&rules, "max_bounces");
        if f64::from(velocity.length()) < field(&rules, "rest_speed")
            || (most >= 1.0 && bounces >= most as i64)
        {
            velocity = Vector3::ZERO;
        }
    }
    g.set("velocity", &velocity.to_variant());
    g.set("position", &at.to_variant());
    impact || fuse <= 1
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZombieHazards {}

#[godot_api]
impl GSSimZombieHazards {
    /// One tick of `zz_hazards.gd`: what flies, what lies on the ground, and who burns.
    #[func]
    pub(crate) fn advance(mut hazards: Gd<Object>, config: Gd<Object>, gravity: f64, delta: f64) {
        crate::calls::hit("GSSimZombieHazards.advance");
        let Some(game) = object(hazards.get("game")) else {
            return;
        };
        let now = crate::zz_asks::now(&game);
        let tuned = |name: &str| field(&config, name);
        let mut world = Field::new(game);
        fly(&mut hazards, &mut world, now, gravity, delta, &tuned);
        spread(&mut hazards, &mut world, now, delta, &tuned);
        burn(
            &hazards,
            &mut world.game,
            now,
            tuned("hazard_burn_dps") * delta,
        );
    }

    /// Every survivor and zombie near a going-off grenade or a fire still burning (the entries of `_spots`), each once,
    /// as `GSUtilityZones` wants them.
    #[func]
    fn victims(grenades: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimZombieHazards.victims");
        let mut out = VarArray::new();
        let Some(mut game) = object(grenades.get("game")) else {
            return out;
        };
        let Ok(spots) = grenades.get("_spots").try_to::<AnyArray>() else {
            return out;
        };
        let mut horde = object(game.get("horde"));
        let mut seen = std::collections::HashSet::new();
        for spot in spots
            .iter_shared()
            .filter_map(|s| s.try_to::<VarDictionary>().ok())
        {
            let (at, reach) = (point(&spot, "at"), real(&spot, "reach", 0.0));
            let near = survivors_within(&mut game, at, reach, reach);
            for player in near.iter_shared().filter_map(object) {
                let id: i64 = read(&player, "entity_id");
                if !seen.insert(id) {
                    continue;
                }
                let (feet, eye) = stand(&player).unwrap_or_default();
                let forward = crate::zz_survivor::aim(&player).unwrap_or(Vector3::FORWARD);
                out.push(&victim(
                    id,
                    feet.to_variant(),
                    eye.to_variant(),
                    forward.to_variant(),
                ));
            }
            let Some(horde) = horde.as_mut() else {
                continue;
            };
            let near = crate::zz_asks::zombies_near(horde, at, reach);
            for npc in near.iter_shared().filter_map(object) {
                let id = crate::zz_asks::npc_id(&game, horde, &npc);
                if id == 0 || !seen.insert(id) {
                    continue;
                }
                let forward = npc
                    .get("node")
                    .try_to::<Gd<Node3D>>()
                    .map_or(Vector3::FORWARD, |node| {
                        -node.get_global_transform().basis.col_c()
                    });
                let feet = crate::gs_npc_ai::npc::position(&npc);
                let eye = feet + Vector3::new(0.0, ZOMBIE_EYE, 0.0);
                out.push(&victim(
                    id,
                    feet.to_variant(),
                    eye.to_variant(),
                    forward.to_variant(),
                ));
            }
        }
        out
    }

    #[func]
    fn explode_game(
        mut game: Obj,
        at: Vector3,
        radius: f64,
        amount: f64,
        owner: i64,
        kind: StringName,
        survivor_scale: f64,
        walled: bool,
    ) {
        explode(
            &mut game,
            at,
            radius,
            amount,
            owner,
            kind,
            survivor_scale,
            walled,
        );
    }

    #[func]
    fn go_off(mut grenades: Obj, id: i64, g: Obj, def: Obj) {
        detonate(&mut grenades, id.to_variant(), g, def.to_variant());
    }

    /// One tick of the grenades in the air (`zz_grenades.gd`): `_go_off` for one that is done, `hazards.bounced` for one
    /// that struck something.
    #[func]
    pub(crate) fn fly_grenades(mut grenades: Gd<Object>, tick_rate: i64) {
        crate::calls::hit("GSSimZombieHazards.fly_grenades");
        let mut flying = table(&grenades, "_flying");
        if flying.is_empty() {
            return;
        }
        let Some(game) = object(grenades.get("game")) else {
            return;
        };
        let mut world = Field::new(game);
        let dt = 1.0 / tick_rate.max(1) as f64;
        for id in ids(&flying) {
            let Some(entry) = flying
                .get(&id)
                .and_then(|e| e.try_to::<VarDictionary>().ok())
            else {
                continue;
            };
            let Some(mut g) = entry.get("g").and_then(object) else {
                continue;
            };
            let bounces = read::<i64>(&g, "bounces");
            if step(&mut g, &mut world, dt) {
                flying.remove(&id);
                let def = entry.get("def").unwrap_or_default();
                detonate(&mut grenades, id, g, def);
            } else if read::<i64>(&g, "bounces") != bounces {
                // The clients fly a plain arc; tell them where it struck and how it left.
                if let Some(mut hazards) = object(world.game.get("hazards")) {
                    hazards.emit_signal("bounced", &[id, g.get("position"), g.get("velocity")]);
                }
            }
        }
    }
}

fn fly(
    hazards: &mut Gd<Object>,
    world: &mut Field,
    now: f64,
    gravity: f64,
    delta: f64,
    tuned: &dyn Fn(&str) -> f64,
) {
    let mut flying = table(hazards, "flying");
    for id in ids(&flying) {
        let Some(mut p) = flying
            .get(&id)
            .and_then(|e| e.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        let kind = p.get("kind").unwrap_or_default();
        let owner = whole(&p, "owner").to_variant();
        let amount = real(&p, "amount", 0.0).to_variant();

        // A fused grenade goes off on time, in the air or on the ground.
        let due = real(&p, "detonate_at", -1.0);
        if due >= 0.0 && now >= due {
            flying.remove(&id);
            explode(
                &mut world.game,
                point(&p, "at"),
                real(&p, "radius", 0.0),
                real(&p, "amount", 0.0),
                whole(&p, "owner"),
                kind.to(),
                0.5,
                false,
            );
            continue;
        }
        if p.get("rest").is_some_and(|rest| rest.booleanize()) {
            continue;
        }

        // A pipe on the ground: beeping, then a bang.
        let fuse = real(&p, "fuse", -1.0);
        if fuse >= 0.0 {
            put(&mut p, "fuse", (fuse - delta).to_variant());
            if fuse - delta <= 0.0 {
                flying.remove(&id);
                explode(
                    &mut world.game,
                    point(&p, "at"),
                    6.0,
                    real(&p, "amount", 0.0),
                    whole(&p, "owner"),
                    "pipe".into(),
                    0.0,
                    false,
                );
            }
            continue;
        }

        let from = point(&p, "at");
        let mut velocity = point(&p, "velocity");
        velocity.y -= (gravity * real(&p, "gravity", 1.0) * delta) as f32;
        let to = from + velocity * delta as f32;
        put(&mut p, "velocity", velocity.to_variant());

        let name = kind.to_string();
        let body = match name.as_str() {
            "rock" => Some(tuned("hazard_rock_hit_radius")),
            "goo_spit" => Some(tuned("hazard_goo_hit_radius")),
            _ => None,
        };
        if let Some(victim) = body.and_then(|radius| world.struck(from, to, radius)) {
            flying.remove(&id);
            if name == "rock" {
                world
                    .game
                    .call("rock_hit", &[victim, to.to_variant(), amount, owner]);
            } else {
                world.game.call("goo_hit", &[victim, amount, owner.clone()]);
                let own = (-1.0).to_variant();
                hazards.call(
                    "add",
                    &[
                        StringName::from("goo").to_variant(),
                        to.to_variant(),
                        own.clone(),
                        own.clone(),
                        own,
                        owner,
                    ],
                );
            }
            hazards.emit_signal("landed", &[id, kind, to.to_variant()]);
            continue;
        }

        // A rocket goes off on the first zombie it meets, not on the wall behind the crowd: the world ray does not see
        // zombies.
        let met = name == "rocket"
            && world
                .zombies(to - Vector3::new(0.0, 1.0, 0.0), 1.1)
                .is_some_and(|near| !near.is_empty());
        let at = if met {
            to
        } else {
            match world.hit(from, to) {
                Some((at, _)) => at,
                None if real(&p, "since", 0.0) + LONGEST_FLIGHT > now => {
                    put(&mut p, "at", to.to_variant());
                    continue;
                }
                None => to,
            }
        };
        hazards.call("_land", &[id, p.to_variant(), at.to_variant()]);
    }
}

fn spread(
    hazards: &mut Gd<Object>,
    world: &mut Field,
    now: f64,
    delta: f64,
    tuned: &dyn Fn(&str) -> f64,
) {
    let mut areas = table(hazards, "areas");
    if areas.is_empty() {
        return;
    }
    let pooled = table(hazards, "profiles");
    let mut burning = table(hazards, "_burning");
    for id in ids(&areas) {
        let Some(a) = areas
            .get(&id)
            .and_then(|e| e.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        let kind = a.get("kind").unwrap_or_default();
        if pooled.contains_key(&kind) {
            continue;
        }
        if real(&a, "until", 0.0) <= now {
            areas.remove(&id);
            hazards.emit_signal("area_ended", &[id]);
            continue;
        }
        let at = point(&a, "at");
        // A pool spreads over its first second rather than appearing whole.
        let radius = real(&a, "radius", 0.0) * (now - real(&a, "since", 0.0)).clamp(0.2, 1.0);
        let amount = real(&a, "amount", 0.0) * delta;
        match kind.to_string().as_str() {
            "fire" => {
                let owner = whole(&a, "owner");
                for mut player in world.within(at, radius) {
                    world.hurt(&player, amount, owner, &kind);
                    let until = field(&player, "burning_until").max(now + SURVIVOR_AFTERBURN);
                    player.set("burning_until", &until.to_variant());
                }
                let until = (now + tuned("hazard_afterburn_seconds")).to_variant();
                for npc in world
                    .zombies(at, radius + 0.4)
                    .iter()
                    .flat_map(|near| near.iter_shared().filter_map(object).collect::<Vec<_>>())
                {
                    burning.set(&npc.get("instance_id"), &until);
                }
            }
            "heal" => {
                for mut player in world.within(at, radius) {
                    heal(&mut player, amount);
                }
            }
            _ => {}
        }
    }
}

fn burn(hazards: &Gd<Object>, game: &mut Gd<Object>, now: f64, amount: f64) {
    let mut burning = table(hazards, "_burning");
    if burning.is_empty() {
        return;
    }
    let Some(npcs) = object(game.get("horde"))
        .and_then(|horde| object(horde.get("spawner")))
        .map(|spawner| table(&spawner, "_npcs"))
    else {
        return;
    };
    for id in ids(&burning) {
        let lit = npcs
            .get(&id)
            .and_then(object)
            .filter(|npc| read::<bool>(npc, "alive"))
            .and_then(|npc| object(npc.get("node")).map(|body| (npc, body)));
        let Some((npc, mut body)) = lit else {
            burning.remove(&id);
            continue;
        };
        let on = burning.get(&id).and_then(|v| number(&v)).unwrap_or(0.0) > now;
        let flags = read::<i64>(&body, "flags");
        let next = if on {
            flags | FLAG_BURNING
        } else {
            flags & !FLAG_BURNING
        };
        if next != flags {
            body.set("flags", &next.to_variant());
        }
        if !on {
            burning.remove(&id);
            continue;
        }
        // The brute burns slower: it is meant to be lit and then run from.
        let brute = object(npc.get("def")).is_some_and(|def| def.get("id").to_string() == "brute");
        let share = if brute { 0.5 } else { 1.0 };
        burn_zombie(game, &npc, amount * share);
    }
}
