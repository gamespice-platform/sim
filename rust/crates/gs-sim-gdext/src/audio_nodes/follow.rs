//! One stock body list shared by the sound nodes and the game that owns them.
use super::*;
use crate::audio::GSSimSurfProbe;
use godot::builtin::{AnyArray, AnyDictionary};

static STEPS: Stock = Stock::new(
    "gs_audio_footsteps.gd",
    &[
        "keep",
        "track",
        "untrack",
        "_native_release",
        "_bind_native",
        "_bind_surf",
        "surface_under",
        "surface_of_collider",
        "_step",
        "_land",
        "_gear_step",
        "_on_splash",
        "_follows",
    ],
);
static SLIDE: Stock = Stock::new(
    "gs_audio_slide.gd",
    &[
        "keep",
        "track",
        "untrack",
        "_native_release",
        "_bind_native",
        "_bind_curve",
        "surface_under",
        "_ride",
        "_shape",
        "_follows",
    ],
);
static SURF: Stock = Stock::new(
    "gs_audio_surf.gd",
    &[
        "surface_under",
        "_ride",
        "_shape",
        "_bind_curve",
        "_is_surfer",
        "keep_surfers",
    ],
);
static RULES: Stock = Stock::new(
    "gs_audio_surf_rules.gd",
    &["native_probe", "is_surfing", "shape"],
);
fn probe(rules: &mut Obj) -> Variant {
    if RULES.own(rules) & 1 != 0 {
        return rules.call("native_probe", &[]);
    }
    if RULES.own(rules) & 2 != 0 {
        return Callable::from_object_method(rules, "is_surfing").to_variant();
    }
    let mut native = rules.get("_native");
    if native.is_nil() && !rules.get("_native_asked").booleanize() {
        native = GSSimSurfProbe::new_gd().to_variant();
        rules.set("_native", &native);
        rules.set("_native_asked", &true.to_variant());
    }
    native
}

pub(super) fn update_surf(owner: &mut Obj, mut rules: Option<Obj>) {
    if let Ok(mut native) = owner.get("_native").try_to::<Gd<GSSimAudioSteps>>() {
        if STEPS.own(owner) & 32 != 0 {
            owner.call("_bind_surf", &[]);
        } else {
            let ask = rules.as_mut().map_or_else(Variant::nil, probe);
            native.bind_mut().steps_setup(rules, ask);
        }
    }
}

fn bind(owner: &mut Obj, walking: bool) -> Option<Gd<GSSimAudioSteps>> {
    if let Ok(native) = owner.get("_native").try_to() {
        return Some(native);
    }
    if owner.get("_native_asked").booleanize() {
        return None;
    }
    let hooks = if walking {
        STEPS.own(owner)
    } else {
        SLIDE.own(owner)
    };
    if hooks & 16 != 0 {
        owner.call("_bind_native", &[]);
        return owner.get("_native").try_to().ok();
    }
    let mut native = GSSimAudioSteps::new_gd();
    owner.set("_native_asked", &true.to_variant());
    owner.set("_native", &native.to_variant());
    let surf = !walking && SURF.extends(owner);
    let custom = if surf { SURF.own(owner) } else { 0 };
    let mut bound = native.bind_mut();
    if walking {
        owner.set("_native_plays", &(hooks & 0xf00 == 0).to_variant());
        if hooks & 192 == 0 {
            bound.ground.set_stock(owner.clone());
        }
        if hooks & 32 != 0 {
            owner.call("_bind_surf", &[]);
        } else {
            let mut rules = obj(owner, "surf_rules");
            let ask = rules.as_mut().map_or_else(Variant::nil, probe);
            bound.steps_setup(rules, ask);
        }
    } else {
        if if surf {
            custom & 8 != 0
        } else {
            hooks & 32 != 0
        } {
            owner.call("_bind_curve", &[]);
        } else if surf {
            let mut rules = obj(owner, "rules")?;
            let ask = probe(&mut rules);
            let curve = if custom & 4 != 0 || RULES.own(&rules) & 4 != 0 {
                0
            } else {
                2
            };
            bound.slide_setup(Some(rules), ask, curve);
        } else {
            bound.slide_setup(None, Variant::nil(), if hooks & 256 == 0 { 1 } else { 0 });
        }
        if if surf {
            custom & 3 == 0
        } else {
            hooks & 192 == 0
        } {
            bound.ground.set_stock(owner.clone());
            bound.fixed = Some(owner.get("_voice_surface").to::<StringName>());
        }
    }
    drop(bound);
    Some(native)
}

fn release_steps(owner: &mut Obj, native: &Gd<GSSimAudioSteps>) {
    let keys = owner.get("_native_keys").to::<VarArray>();
    let states = owner.get("_bodies").to::<VarDictionary>();
    let wet = owner.get("_wet");
    let state = native.bind().steps_state();
    let water = native.bind().splash_state();
    for (i, (key, row)) in keys
        .iter_shared()
        .zip(state.as_slice().chunks_exact(6))
        .enumerate()
    {
        let Some(st) = states.get(&key) else {
            continue;
        };
        st.call(
            "set",
            vslice![
                "last",
                Vector3::new(row[0] as f32, row[1] as f32, row[2] as f32)
            ],
        );
        st.call("set", vslice!["travelled", row[3]]);
        st.call("set", vslice!["air", row[4]]);
        st.call("set", vslice!["grounded", row[5] != 0.]);
        if let Some(v) = water.get(i)
            && v != 0
        {
            wet.call("set", vslice![key, v == 2]);
        }
    }
    owner.set("_native_owns", &false.to_variant());
    owner.set("_native_keys", &VarArray::new().to_variant());
}

fn release(owner: &mut Obj, native: &Gd<GSSimAudioSteps>, walking: bool, hooks: u32) {
    if !owner.get("_native_owns").booleanize() {
        return;
    }
    if hooks & 8 != 0 {
        owner.call("_native_release", &[]);
    } else if walking {
        release_steps(owner, native);
    } else if let Ok(mut node) = owner.clone().try_cast::<Node>() {
        crate::audio_passes::slide::release(native, &mut node);
    }
}

fn keep(
    owner: &mut Obj,
    bodies: &AnyArray,
    opts: Variant,
    walking: bool,
    probes: Option<&VarDictionary>,
) {
    let custom = if walking {
        STEPS.own(owner)
    } else {
        SLIDE.own(owner)
    };
    if custom & 1 != 0 {
        owner.call("keep", vslice![bodies, opts]);
        return;
    }
    let Some(native) = bind(owner, walking) else {
        return;
    };
    let mut tracked = owner.get("_bodies").to::<VarDictionary>();
    let mut followed = VarDictionary::new();
    if probes.is_none()
        && custom & if walking { 4096 } else { 512 } == 0
        && native
            .bind()
            .follows(bodies, &tracked.clone().upcast_any_dictionary())
    {
        return;
    }
    let mut changes = false;
    for key in bodies.iter_shared() {
        if key.try_to::<Gd<Node3D>>().is_err() {
            continue;
        }
        let asked = probes.and_then(|p| p.get(&key));
        let binding = if walking {
            opts.clone()
        } else {
            asked
                .clone()
                .unwrap_or_else(|| opts.to::<Callable>().bindv(&varray![&key]).to_variant())
        };
        followed.set(&key, &binding);
        if let Some(old) = tracked.get(&key) {
            if asked.is_none() || old.call("get", vslice!["sliding"]) == binding {
                continue;
            }
        }
        changes = true;
    }
    let removed = tracked
        .keys_array()
        .iter_shared()
        .any(|key| !followed.contains_key(&key));
    if !changes && !removed {
        return;
    }
    release(owner, &native, walking, custom);
    for key in tracked.keys_array().iter_shared() {
        let new = followed.get(&key);
        if let Some(binding) = new
            && (probes.is_none() || tracked.at(&key).call("get", vslice!["sliding"]) == binding)
        {
            continue;
        }
        if custom & 4 != 0 && key.try_to::<Gd<Node3D>>().is_ok() {
            owner.call("untrack", vslice![key]);
            continue;
        }
        if walking {
            owner.get("_gear").call("erase", vslice![key]);
            owner.get("_wet").call("erase", vslice![key]);
        } else if let Ok(body) = key.try_to::<Gd<Node3D>>() {
            crate::audio_passes::slide::stop_body(owner, body);
        } else {
            let h = crate::net_glue::int(&tracked.at(&key).call("get", vslice!["handle", 0i64]));
            if h != 0
                && let Some(mut manager) = obj(owner, "manager")
            {
                stop(&mut manager, h);
            }
        }
        tracked.remove(&key);
    }

    for (key, binding) in followed.iter_shared() {
        if tracked.contains_key(&key) {
            continue;
        }
        let Ok(body) = key.try_to::<Gd<Node3D>>() else {
            continue;
        };
        if custom & 2 != 0 {
            owner.call("track", vslice![body, binding]);
            continue;
        }
        let pos = if body.is_inside_tree() {
            body.get_global_position()
        } else {
            Vector3::ZERO
        };
        if walking {
            tracked.set(
                &key,
                vdict! {"last":pos,"travelled":0f64,"air":0f64,"grounded":true,"opts":binding},
            );
        } else {
            let mut row = Dictionary::<GString, Variant>::new();
            row.set(&GString::from("last"), pos.to_variant());
            row.set(&GString::from("handle"), 0i64.to_variant());
            row.set(
                &GString::from("surface"),
                StringName::default().to_variant(),
            );
            row.set(&GString::from("sliding"), binding);
            row.set(&GString::from("opts"), VarDictionary::new().to_variant());
            tracked.set(&key, row);
        }
    }
}

pub(crate) fn walkers(owner: &mut Obj, bodies: &AnyArray) {
    keep(owner, bodies, VarDictionary::new().to_variant(), true, None);
}

pub(crate) fn slides(owner: &mut Obj, bodies: &AnyArray, probes: &VarDictionary, host: &Obj) {
    let sliding = Callable::from_object_method(host, "_sliding");
    keep(owner, bodies, sliding.to_variant(), false, Some(probes));
}
pub(crate) fn surfers(owner: &mut Obj, bodies: &AnyArray) {
    if SURF.own(owner) & 32 != 0 {
        owner.call("keep_surfers", vslice![bodies]);
        return;
    }
    let sliding = Callable::from_object_method(owner, "_is_surfer");
    keep(owner, bodies, sliding.to_variant(), false, None);
}
