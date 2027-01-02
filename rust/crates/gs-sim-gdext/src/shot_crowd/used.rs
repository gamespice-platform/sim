//! One use of a gun, from the shooter's effects node to the crowd that draws it: the class's rows, GameSpice FX's own flash
//! (one pooled node per size and view) and what the shot hit last.

use std::collections::HashMap;

use godot::builtin::AnyArray;
use godot::classes::{Light3D, ResourceLoader, Script, Time, VisualInstance3D};
use godot::prelude::*;

use super::GSSimShotCrowd;
use crate::any_dict;
use crate::game_frame::{num, obj};
use crate::names::{read, read_dict};
use crate::shot_report::{LAUNCH, Use};

type Obj = Gd<Object>;

const FLASH_SCRIPT: &str = "res://addons/gs_fx/runtime/gs_muzzle_flash.gd";
const LOOKS: &str = "res://addons/fc_weapons/view/aw_shot_fx_flash.gd";
const POOL: &str = "res://addons/fc_weapons/view/aw_fx_pool.gd";
const SUPPRESSED: &str = "suppressed";
/// `AwShotFx.HOOK_TRACE` and `HOOK_IMPACT`.
const HOOK_TRACE: i64 = 1;
const HOOK_IMPACT: i64 = 2;
/// Scale of a flash seen from outside: its art is sized for a view model.
const WATCHED_SCALE: f32 = 0.45;
/// `[watched, heard]`, as [`super::limits`] reads them.
const WATCHED: [f64; 2] = [1.0, 1.0];
const OWN: [f64; 2] = [0.0, 1.0];

/// What is known of the flash art, asked once.
#[derive(Default)]
pub(super) struct Pack {
    scripts: HashMap<&'static str, Obj>,
    /// A sound class's art category and how much a first-person flash of it grows.
    looks: HashMap<StringName, (String, f64)>,
    /// `GSMuzzleFlash.size_for` by category, the weapon's own size name and suppressed.
    sizes: HashMap<(String, String, bool), i64>,
    /// The layer and the number of parts a first-person flash had when it was last put on that layer.
    layered: HashMap<InstanceId, (u32, i32)>,
}

enum Fired {
    /// GameSpice FX is not linked.
    Missing,
    /// Handled, with nothing to see: hidden, no size, no display.
    Blank,
    Drawn(Gd<Node3D>),
}

fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}

fn callable(of: &Obj, name: &str) -> Callable {
    of.get(name)
        .try_to()
        .unwrap_or_else(|_| Callable::invalid())
}

/// A node held in a collection, none when it was freed.
fn live(held: &Variant) -> Option<Gd<Node3D>> {
    held.try_to::<Option<Gd<Node3D>>>()
        .ok()
        .flatten()
        .filter(Gd::is_instance_valid)
}

/// The row of `class` in the crowd's table `name`, else the plain one.
fn row(host: &Gd<Node>, name: &str, class: &StringName) -> PackedFloat64Array {
    let rows = read_dict(host, &name.into());
    rows.get(&class.to_variant())
        .or_else(|| rows.get(&StringName::default().to_variant()))
        .and_then(|row| row.try_to().ok())
        .unwrap_or_default()
}

fn native(host: &Gd<Node>) -> Option<Gd<GSSimShotCrowd>> {
    host.get("_crowd").try_to().ok()
}

/// The class a shot is lit as: a suppressor's, whatever the gun's own.
fn lit_as(fx: &Obj, class: &StringName) -> StringName {
    if flag(fx, "suppressed") {
        SUPPRESSED.into()
    } else {
        class.clone()
    }
}

fn landed_on_body(fx: &mut Gd<Node3D>, at: Vector3) {
    fx.set("_last_body_at", &at.to_variant());
    let now = Time::singleton().get_ticks_msec() as i64;
    fx.set("_last_body_msec", &now.to_variant());
}

/// Puts `node` and all under it that draws, lights aside, on the layers `bits`.
fn on_layers(node: &Gd<Node>, bits: u32) {
    if let Ok(mut drawn) = node.clone().try_cast::<VisualInstance3D>()
        && drawn.clone().try_cast::<Light3D>().is_err()
    {
        drawn.set_layer_mask(bits);
    }
    for child in node.get_children().iter_shared() {
        on_layers(&child, bits);
    }
}

/// The weapon `id` of the shooter's catalogue, nil when it has none.
fn def_of(fx: &Obj, id: &StringName) -> Variant {
    let Some(mut guns) = obj(fx, "catalogue") else {
        return Variant::nil();
    };
    crate::gs_weapon::inventory::catalogue_def(&mut guns, id).to_variant()
}

/// `GSWeaponMuzzle.flash_name`.
fn flash_name(def: &Variant) -> String {
    let Some(def) = def.try_to::<Option<Obj>>().ok().flatten() else {
        return String::new();
    };
    read_dict(&def, &"params".into())
        .get(&"muzzle_flash".to_variant())
        .map_or_else(String::new, |name| name.stringify().to_string())
}

impl GSSimShotCrowd {
    /// Draws one use of `fx`'s gun on the crowd node `host`.
    pub(crate) fn fire_use(host: &mut Gd<Node>, fx: &mut Gd<Node3D>, shot: Use) {
        let Some(mut crowd) = native(host) else {
            return;
        };
        let of: Obj = fx.clone().upcast();
        let lit = lit_as(&of, shot.class);
        let (mut size, mut pack) = (shot.size, None);
        if size > 0.0 {
            (size, pack) = Self::flash_of(&mut crowd, host, fx, &shot, &lit);
        }
        let hooks = num(&of, "shot_hooks") as i64;
        let traced = hooks & HOOK_TRACE != 0;
        let (trace, landed) = (
            if traced {
                Callable::from_object_method(fx, "trace_ray")
            } else {
                callable(&of, "body_trace")
            },
            if hooks & HOOK_IMPACT != 0 {
                Callable::from_object_method(fx, "play_impact")
            } else {
                Callable::invalid()
            },
        );
        let (flash, rules, layer) = if shot.local {
            let mut own = row(host, "_own_flashes", &lit);
            let scale = num(&of, "first_person_flash_scale");
            if own.len() >= 15 {
                own[8] = scale;
                own[14] = f64::from(scale >= 1.0);
            }
            (own, OWN, num(&of, "first_person_layer"))
        } else {
            (row(host, "_flashes", &lit), WATCHED, 0.0)
        };
        let style = [
            shot.kind as f64,
            shot.reach,
            shot.draw,
            f64::from(shot.kind == LAUNCH && shot.rocket),
            size,
            layer,
            f64::from(traced),
        ];
        let at = crowd.bind_mut().fire(
            fx.clone(),
            shot.muzzle,
            shot.rays,
            PackedFloat64Array::from(style),
            flash,
            row(host, "_rounds", shot.class),
            PackedFloat64Array::from(rules),
            read(&of, &"exclude".into()),
            trace,
            landed,
            shot.class.clone(),
            shot.follow,
            pack,
        );
        host.set_process(true);
        if at.is_finite() {
            landed_on_body(fx, at);
        }
    }

    /// One round of a watched `fx`: the only ray of `shot`. `carrier` with `barrel`, its muzzle now, has the flash ride the
    /// gun; none leaves it where it was fired.
    pub(crate) fn round_seen(
        host: &mut Gd<Node>,
        fx: &mut Gd<Node3D>,
        shot: &Use,
        carrier: Option<Gd<Node3D>>,
        barrel: Transform3D,
    ) {
        let Some(mut crowd) = native(host) else {
            return;
        };
        let of: Obj = fx.clone().upcast();
        let lit = lit_as(&of, shot.class);
        let (size, pack) = Self::flash_of(&mut crowd, host, fx, shot, &lit);
        let landed = crowd.bind_mut().shot(
            fx.clone(),
            shot.muzzle,
            shot.rays.get(1).unwrap_or_default(),
            size,
            row(host, "_flashes", &lit),
            row(host, "_rounds", shot.class),
            PackedFloat64Array::from(WATCHED),
            read(&of, &"exclude".into()),
            callable(&of, "body_trace"),
            carrier,
            barrel,
            pack,
        );
        host.set_process(true);
        if landed.len() >= 5 && landed.at(1).booleanize() && landed.at(4).booleanize() {
            landed_on_body(fx, landed.at(0).try_to().unwrap_or_default());
        }
    }

    /// Fires the art's own flash. The size of ours to draw with it, 0 for none, and the art's node.
    fn flash_of(
        crowd: &mut Gd<Self>,
        host: &Gd<Node>,
        fx: &mut Gd<Node3D>,
        shot: &Use,
        lit: &StringName,
    ) -> (f64, Option<Gd<Node3D>>) {
        let of: Obj = fx.clone().upcast();
        if flag(&of, "flash_hidden") {
            return (0.0, None);
        }
        let mut pack = None;
        if flag(&of, "binbun_flash") {
            match Self::pack_flash(crowd, fx, shot, lit) {
                Fired::Missing => {}
                Fired::Blank => return (0.0, None),
                Fired::Drawn(node) => pack = Some(node),
            }
        }
        let class = row(host, "_flashes", lit).get(1).unwrap_or_default();
        (shot.size * class * num(&of, "flash_scale"), pack)
    }

    /// The script at `path`, kept from its first use; none while it is not there.
    fn pack_script(crowd: &mut Gd<Self>, path: &'static str) -> Option<Obj> {
        let known = crowd.bind().pack.scripts.get(path).cloned();
        if known.is_some() {
            return known;
        }
        if !ResourceLoader::singleton().exists(path) {
            return None;
        }
        let found = try_load::<Script>(path).ok()?.upcast::<Object>();
        let kept = found.clone();
        crowd.bind_mut().pack.scripts.insert(path, kept);
        Some(found)
    }

    /// The art category of `class` and how much its first-person flash grows.
    fn pack_look(crowd: &mut Gd<Self>, class: &StringName) -> (String, f64) {
        if let Some(known) = crowd.bind().pack.looks.get(class) {
            return known.clone();
        }
        let table = Self::pack_script(crowd, LOOKS);
        let of = |name: &str| {
            let all = any_dict::element(&table.as_ref()?.get(name));
            all.get(&class.to_variant())
        };
        let category = of("CLASS_CATEGORY").map_or("rifle".into(), |c| c.stringify().to_string());
        let grow = of("PACK_GROW").map_or(1.0, |g| crate::game_frame::float(&g));
        let look = (category, grow);
        let kept = look.clone();
        crowd.bind_mut().pack.looks.insert(class.clone(), kept);
        look
    }

    /// The next flash of this size every watched shooter shares, none while the pool keeps none.
    fn shared_flash(
        crowd: &mut Gd<Self>,
        category: &str,
        name: &str,
        suppressed: bool,
    ) -> Option<Gd<Node3D>> {
        let pool = obj(&Self::pack_script(crowd, POOL)?, "_current")?;
        let rings = read_dict(&pool, &"_rings".into());
        if rings.is_empty() {
            return None;
        }
        let key = (category.to_string(), name.to_string(), suppressed);
        let known = crowd.bind().pack.sizes.get(&key).copied();
        let size = known.unwrap_or_else(|| {
            let size = crate::gs_fx::muzzle::flash::size(category, name, suppressed);
            crowd.bind_mut().pack.sizes.insert(key, size);
            size
        });
        let ring = rings.get(&size.to_variant())?.try_to::<AnyArray>().ok()?;
        if ring.is_empty() {
            return None;
        }
        let next = any_dict::edit(read_dict(&pool, &"_turn".into()), |turns| {
            let last = turns.get(&size.to_variant());
            let last = last.map_or(-1, |t| t.try_to_relaxed::<i64>().unwrap_or(-1));
            let next = (last + 1).rem_euclid(ring.len() as i64);
            turns.set(&size.to_variant(), &next.to_variant());
            next
        });
        live(&ring.get(next as usize)?)
    }

    /// Moves the art's flash for this shot to the muzzle and fires it: a shared one for a watched shooter, else one of the
    /// shooter's own per size and view, built on its first shot.
    fn pack_flash(
        crowd: &mut Gd<Self>,
        fx: &mut Gd<Node3D>,
        shot: &Use,
        lit: &StringName,
    ) -> Fired {
        let Some(_art) = Self::pack_script(crowd, FLASH_SCRIPT) else {
            return Fired::Missing;
        };
        let of: Obj = fx.clone().upcast();
        let def = def_of(&of, shot.id);
        let name = flash_name(&def);
        let (category, grow) = Self::pack_look(crowd, lit);
        let quiet_name = StringName::from(SUPPRESSED);
        let suppressed = *lit == quiet_name;
        if !shot.local {
            let shared = Self::shared_flash(crowd, &category, &name, suppressed);
            if let Some(mut shared) = shared {
                // Not the shooter's child, so the shooter's being hidden has to be asked.
                if !fx.is_visible_in_tree() {
                    return Fired::Blank;
                }
                shared.set_global_transform(shot.muzzle);
                shared.set_scale(Vector3::ONE * WATCHED_SCALE);
                crate::gs_fx::muzzle::flash::fire(&mut shared);
                return Fired::Drawn(shared);
            }
        }
        let scale = num(&of, "first_person_flash_scale");
        let through = shot.local && scale >= 1.0;
        let key = format!("{category}/{name}/{}/{through}", shot.local).to_variant();
        let kept = read_dict(&of, &"_pack_flashes".into()).get(&key);
        if kept.as_ref().is_some_and(Variant::is_nil) {
            return Fired::Blank;
        }
        let kept = kept.as_ref().and_then(live);
        let fresh = kept.is_none();
        let found = kept.or_else(|| {
            static HOOK: crate::stock::Stock =
                crate::stock::Stock::new("aw_shot_fx_flash.gd", &["_trim_pack_flashes"]);
            if HOOK.extends(fx) && HOOK.own(fx) == 0 {
                let keep = crate::shot_play::rule(&of, "flash_keep") as usize;
                if keep > 0 {
                    let all = read_dict(&of, &"_pack_flashes".into());
                    let keys = crate::any_dict::read(all.clone()).keys_array();
                    any_dict::edit(all, |flashes| {
                        for key in keys.iter_shared() {
                            if flashes.len() < keep {
                                break;
                            }
                            if let Some(mut old) = flashes.remove(&key).and_then(|v| live(&v)) {
                                old.queue_free();
                            }
                        }
                    });
                }
            } else {
                fx.call("_trim_pack_flashes", &[]);
            }
            crowd.bind_mut().pack.layered.clear();
            crate::gs_weapon::muzzle::attach(fx, &category, &name, shot.local, suppressed)
        });
        // Most recently fired last, so the trim frees the longest unused.
        any_dict::edit(read_dict(&of, &"_pack_flashes".into()), |all| {
            all.remove(&key);
            all.set(&key, &found.to_variant());
        });
        let Some(mut flash) = found else {
            return Fired::Blank;
        };
        if fresh {
            flash.set_as_top_level(true);
        }
        flash.set_global_transform(shot.muzzle);
        let size = if shot.local {
            (scale * grow) as f32
        } else {
            WATCHED_SCALE
        };
        flash.set_scale(Vector3::ONE * size);
        crate::gs_fx::muzzle::flash::fire(&mut flash);
        // After the fire: a flash built without a spare makes its parts inside its first one.
        let layer = num(&of, "first_person_layer") as i64;
        if shot.local && (1..=32).contains(&layer) {
            let bits = 1_u32 << (layer - 1);
            let (id, now) = (flash.instance_id(), (bits, flash.get_child_count()));
            if crowd.bind().pack.layered.get(&id) != Some(&now) {
                on_layers(&flash.clone().upcast(), bits);
                crowd.bind_mut().pack.layered.insert(id, now);
            }
        }
        if fresh && through {
            crate::gs_weapon::aw_effects::unfade(fx, &flash);
        }
        Fired::Drawn(flash)
    }
}

#[godot_api(secondary)]
impl GSSimShotCrowd {
    /// One use of the effects node [param fx] drawn on the crowd node [param host], from [param muzzle]: [param rays] are
    /// where each ray starts and its way, in pairs. [param style]: what they are (0 a launch, 1 rounds, 2 the beam, 3 the
    /// rail), how far they go, a rail's charge, the flash's size (0 none), 1 for the player's own view. [param follow] valid
    /// answers the muzzle as it is now.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn used(
        _this: Gd<Self>,
        mut host: Gd<Node>,
        mut fx: Gd<Node3D>,
        muzzle: Transform3D,
        rays: PackedVector3Array,
        style: PackedFloat64Array,
        class: StringName,
        id: StringName,
        follow: Callable,
    ) {
        crate::calls::hit("GSSimShotCrowd.used");
        let at = |i: usize| style.get(i).unwrap_or_default();
        let kind = at(0) as i64;
        let rocket = kind == LAUNCH && crate::gs_weapon::aw_effects::rocket(&fx, &id);
        let shot = Use {
            muzzle,
            rays,
            kind,
            reach: at(1),
            draw: at(2),
            size: at(3),
            rocket,
            class: &class,
            id: &id,
            local: at(4) != 0.0,
            follow,
        };
        Self::fire_use(&mut host, &mut fx, shot);
    }
}
