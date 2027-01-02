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
    rules_probe(rules).map_or_else(
        || Callable::from_object_method(rules, "is_surfing").to_variant(),
        |probe| probe.to_variant(),
    )
}

/// The one probe a `GSAudioSurfRules` shares with whoever asks it; none when it answers `is_surfing` itself.
pub(crate) fn rules_probe(rules: &mut Obj) -> Option<Gd<GSSimSurfProbe>> {
    if RULES.own(rules) & 2 != 0 {
        return None;
    }
    if let Ok(kept) = rules.get("_native").try_to::<Gd<GSSimSurfProbe>>() {
        return Some(kept);
    }
    let native = GSSimSurfProbe::new_gd();
    rules.set("_native", &native.to_variant());
    Some(native)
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

/// Hands the native tick the surf rules, their probe, and whether their own numbers shape the glide.
fn surf_curve(owner: &Obj, native: &mut GSSimAudioSteps, custom: u32) {
    let mut rules = obj(owner, "rules");
    let ask = rules.as_mut().map_or_else(Variant::nil, probe);
    let own = custom & 4 != 0 || rules.as_ref().is_none_or(|r| RULES.own(r) & 4 != 0);
    native.slide_setup(rules, ask, if own { 0 } else { 2 });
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
    // Bound call by call: an overridden `_bind_surf` or `_bind_curve` sets the same object up.
    if walking {
        if hooks & 192 == 0 {
            native.bind_mut().ground.set_stock(owner.clone());
        }
        if hooks & 32 != 0 {
            owner.call("_bind_surf", &[]);
        } else {
            let mut rules = obj(owner, "surf_rules");
            let ask = rules.as_mut().map_or_else(Variant::nil, probe);
            native.bind_mut().steps_setup(rules, ask);
        }
    } else {
        if if surf {
            custom & 8 != 0
        } else {
            hooks & 32 != 0
        } {
            owner.call("_bind_curve", &[]);
        } else if surf {
            surf_curve(owner, &mut native.bind_mut(), custom);
        } else {
            native.bind_mut().slide_setup(
                None,
                Variant::nil(),
                if hooks & 256 == 0 { 1 } else { 0 },
            );
        }
        if if surf {
            custom & 3 == 0
        } else {
            hooks & 192 == 0
        } {
            let fixed = owner.get("_voice_surface").to::<StringName>();
            let mut bound = native.bind_mut();
            bound.ground.set_stock(owner.clone());
            bound.fixed = Some(fixed);
        }
    }
    Some(native)
}

/// Writes what the native tick holds of the walkers back into their states.
fn write_steps(owner: &Obj, native: &Gd<GSSimAudioSteps>) {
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
}

fn release_steps(owner: &mut Obj, native: &Gd<GSSimAudioSteps>) {
    write_steps(owner, native);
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
    let Some(native) = bind(owner, walking) else {
        return;
    };
    let mut tracked = owner.get("_bodies").to::<VarDictionary>();
    let mut followed = VarDictionary::new();
    if probes.is_none()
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
        drop_row(owner, &mut tracked, &key, walking);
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
        add_row(&mut tracked, &body, binding, walking, None);
    }
}

/// A body's fresh state: `how` is a walker's options or a slider's question.
fn add_row(
    tracked: &mut VarDictionary,
    body: &Gd<Node3D>,
    how: Variant,
    walking: bool,
    opts: Option<VarDictionary>,
) {
    let pos = if body.is_inside_tree() {
        body.get_global_position()
    } else {
        Vector3::ZERO
    };
    if walking {
        tracked.set(
            body,
            &vdict! {"last":pos,"travelled":0f64,"air":0f64,"grounded":true,"opts":&how},
        );
        return;
    }
    let mut row = Dictionary::<GString, Variant>::new();
    row.set(&GString::from("last"), &pos.to_variant());
    row.set(&GString::from("handle"), &0i64.to_variant());
    row.set(
        &GString::from("surface"),
        &StringName::default().to_variant(),
    );
    row.set(&GString::from("sliding"), &how);
    row.set(
        &GString::from("opts"),
        &opts.unwrap_or_default().to_variant(),
    );
    tracked.set(body, &row);
}

/// Forgets one body (freed or not) and stops its loop.
fn drop_row(owner: &mut Obj, tracked: &mut VarDictionary, key: &Variant, walking: bool) {
    if walking {
        owner.get("_gear").call("erase", vslice![*key]);
        owner.get("_wet").call("erase", vslice![*key]);
    } else if let Ok(body) = key.try_to::<Gd<Node3D>>() {
        crate::audio_passes::slide::stop_body(owner, body);
    } else if let Some(row) = tracked.get(key) {
        let h = crate::net_glue::int(&row.call("get", vslice!["handle", 0i64]));
        if h != 0
            && let Some(mut manager) = obj(owner, "manager")
        {
            stop(&mut manager, h);
        }
    }
    tracked.remove(key);
}

pub(crate) fn walkers(owner: &mut Obj, bodies: &AnyArray) {
    if STEPS.own(owner) & 1 != 0 {
        owner.call("keep", vslice![*bodies]);
        return;
    }
    keep(owner, bodies, VarDictionary::new().to_variant(), true, None);
}

/// Whether the slide node follows bodies by its own `keep`, which takes no probes.
pub(crate) fn own_keep(owner: &Obj) -> bool {
    SLIDE.own(owner) & 1 != 0
}

pub(crate) fn slides(owner: &mut Obj, bodies: &AnyArray, probes: &VarDictionary, host: &Obj) {
    let sliding = Callable::from_object_method(host, "_sliding");
    if SLIDE.own(owner) & 1 != 0 {
        owner.call("keep", vslice![*bodies, sliding]);
        return;
    }
    keep(owner, bodies, sliding.to_variant(), false, Some(probes));
}
pub(crate) fn surfers(owner: &mut Obj, bodies: &AnyArray) {
    if SURF.own(owner) & 32 != 0 {
        owner.call("keep_surfers", vslice![*bodies]);
        return;
    }
    let sliding = Callable::from_object_method(owner, "_is_surfer");
    keep(owner, bodies, sliding.to_variant(), false, None);
}

/// What the footsteps, slide and surf scripts' own methods run: a game may override those, so each stays a line of
/// script over one of these.
#[godot_api(secondary)]
impl GSSimBodyAudioNode {
    /// Starts following one body: `how` is a walker's options, or whether a slider slides now (then with `opts`).
    #[func(gd_self)]
    fn body_track(this: Gd<Self>, body: Option<Gd<Node3D>>, how: Variant, opts: VarDictionary) {
        crate::calls::hit("GSSimBodyAudioNode.body_track");
        let Some(body) = body else {
            return;
        };
        let mut owner = this.upcast::<Object>();
        let walking = STEPS.extends(&owner);
        let mut tracked = owner.get("_bodies").to::<VarDictionary>();
        if !walking && tracked.contains_key(&body) {
            return;
        }
        if let Some(native) = bind(&mut owner, walking) {
            let custom = hooks(&owner, walking);
            release(&mut owner, &native, walking, custom);
        }
        add_row(&mut tracked, &body, how, walking, Some(opts));
    }

    /// Follows exactly these bodies: `how` is every new walker's options, or a slider's question, bound to its body.
    #[func(gd_self)]
    fn body_keep(this: Gd<Self>, bodies: AnyArray, how: Variant) {
        crate::calls::hit("GSSimBodyAudioNode.body_keep");
        let mut owner = this.upcast::<Object>();
        let walking = STEPS.extends(&owner);
        keep(&mut owner, &bodies, how, walking, None);
    }

    /// [`Self::body_keep`] for surfers: each surfs by the node's own `_is_surfer`.
    #[func(gd_self)]
    fn body_keep_surfers(this: Gd<Self>, bodies: AnyArray) {
        crate::calls::hit("GSSimBodyAudioNode.body_keep_surfers");
        let mut owner = this.upcast::<Object>();
        let sliding = Callable::from_object_method(&owner, "_is_surfer").to_variant();
        if SLIDE.own(&owner) & 1 != 0 {
            owner.call("keep", vslice![bodies, sliding]);
            return;
        }
        keep(&mut owner, &bodies, sliding, false, None);
    }

    /// The surf `rules` were swapped: the tick takes the new ones' probe and curve.
    #[func(gd_self)]
    fn rebind_curve(this: Gd<Self>) {
        let mut owner = this.upcast::<Object>();
        let Ok(mut native) = owner.get("_native").try_to::<Gd<GSSimAudioSteps>>() else {
            return;
        };
        let custom = SURF.own(&owner);
        if custom & 8 != 0 {
            owner.call("_bind_curve", &[]);
        } else {
            surf_curve(&owner, &mut native.bind_mut(), custom);
        }
    }

    /// Stops following one body.
    #[func(gd_self)]
    fn body_untrack(this: Gd<Self>, body: Variant) {
        crate::calls::hit("GSSimBodyAudioNode.body_untrack");
        let mut owner = this.upcast::<Object>();
        let walking = STEPS.extends(&owner);
        if let Ok(native) = owner.get("_native").try_to::<Gd<GSSimAudioSteps>>() {
            let custom = hooks(&owner, walking);
            release(&mut owner, &native, walking, custom);
        }
        let mut tracked = owner.get("_bodies").to::<VarDictionary>();
        drop_row(&mut owner, &mut tracked, &body, walking);
    }

    #[func(gd_self)]
    fn is_tracking(this: Gd<Self>, body: Variant) -> bool {
        this.get("_bodies")
            .to::<VarDictionary>()
            .contains_key(&body)
    }

    /// Writes the native tick's state back into `_bodies`, which it keeps holding: called before `_bodies` is read.
    #[func(gd_self)]
    fn native_sync(this: Gd<Self>) {
        let owner = this.upcast::<Object>();
        if !owner.get("_native_owns").booleanize() {
            return;
        }
        let Ok(native) = owner.get("_native").try_to::<Gd<GSSimAudioSteps>>() else {
            return;
        };
        if STEPS.extends(&owner) {
            write_steps(&owner, &native);
        } else {
            crate::audio_passes::slide::write_last(&native, &owner);
        }
    }

    /// Whether `pos`, or the ground `water_reach` under it, is in the footsteps' `water`.
    #[func(gd_self)]
    fn in_water(this: Gd<Self>, pos: Vector3) -> bool {
        let owner = this.upcast::<Object>();
        let low = pos + Vector3::DOWN * num(&owner, "water_reach") as f32;
        owner
            .get("water")
            .try_to::<Array<Aabb>>()
            .unwrap_or_default()
            .iter_shared()
            .any(|b| b.contains_point(pos) || b.contains_point(low))
    }

    /// The surface under a body: what the ground collider says, else the node's `default_surface`.
    #[func(gd_self)]
    fn ground_under(mut this: Gd<Self>, body: Gd<Node3D>) -> StringName {
        let owner = this.clone().upcast::<Object>();
        if SURF.extends(&owner) {
            return StringName::from("surf");
        }
        // Its own caster: the tick's names the ground only while no class overrides that.
        let mut asker = this
            .bind_mut()
            .asker
            .get_or_insert_with(|| {
                let mut asker = GSSimAudioSteps::new_gd();
                asker.bind_mut().ground.set_stock(owner);
                asker
            })
            .clone();
        let mut asker = asker.bind_mut();
        asker.ground.begin();
        asker.slide_surface(&body, body.get_global_position())
    }

    /// The stock sound of one step, for a class whose own `_step` or `_land` adds to it.
    #[func(gd_self)]
    fn stock_step(this: Gd<Self>, body: Gd<Node3D>, loudness: f64, landed: bool) {
        let owner = this.upcast::<Object>();
        let desk = obj(&owner, "manager")
            .and_then(|m| m.get("play_at_desk").try_to::<Gd<GSSimAudioDesk>>().ok());
        let walk = num(&owner, "walk_loudness");
        crate::audio_steps_play::StepPlay::new(owner.cast(), desk)
            .stock_step(&body, loudness, landed, walk);
    }

    /// What a collider says it is made of, by the stock names; empty when nothing does.
    #[func]
    fn collider_surface(
        collider: Option<Gd<Object>>,
        shape_index: i64,
        metas: Array<StringName>,
    ) -> StringName {
        thread_local! {
            static NAMES: std::cell::RefCell<crate::ground_names::GroundNames> =
                std::cell::RefCell::new(crate::ground_names::GroundNames::new());
        }
        let Some(collider) = collider else {
            return StringName::default();
        };
        NAMES.with_borrow_mut(|names| {
            names.set_stock_metas(metas.iter_shared().collect());
            names.of_collider(collider, shape_index).unwrap_or_default()
        })
    }
}

fn hooks(owner: &Obj, walking: bool) -> u32 {
    if walking {
        STEPS.own(owner)
    } else {
        SLIDE.own(owner)
    }
}
