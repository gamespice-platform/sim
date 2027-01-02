use super::*;
use crate::audio_nodes::{GSSimBodyAudioNode, stop};
use crate::net_glue::int;
use crate::stock::Stock;
type Obj = Gd<Object>;
static SLIDE: Stock = Stock::new(
    "gs_audio_slide.gd",
    &[
        "_on_slide",
        "_stop",
        "_out_of_reach",
        "_ride",
        "surface_under",
        "_sound_for",
        "_sound_ids",
        "_shape",
        "reach_squared",
        "_native_release",
    ],
);
static SURF: Stock = Stock::new(
    "gs_audio_surf.gd",
    &["surface_under", "_sound_for", "_sound_ids", "_shape"],
);
static SOUND: Stock = Stock::new(
    "gs_audio_manager.gd",
    &["shape", "move", "play_at", "_start", "_release"],
);
/// The bit of `_shape` in [`hooks`].
const SHAPE: u32 = 128;
fn hooks(owner: &Gd<Node>) -> u32 {
    let mut bits = SLIDE.own(owner);
    if SURF.extends(owner) {
        let own = SURF.own(owner);
        bits = (bits & !(0xf << 4)) | (own << 4);
    }
    bits
}

pub(super) fn reach(owner: &mut Gd<Node>, manager: Option<&Obj>) -> f64 {
    let custom = hooks(owner);
    if custom & 256 != 0 {
        return owner.call("reach_squared", &[]).to();
    }
    let reach = num(owner, "reach");
    if reach >= 0. {
        return reach * reach;
    }
    let Some(cat) = manager.and_then(|manager| object(manager, "catalogue")) else {
        return 0.;
    };
    let ids = if custom & 64 != 0 {
        owner.call("_sound_ids", &[]).to::<Array<StringName>>()
    } else if SURF.extends(owner) {
        Array::from(&[StringName::from("surf_glide")])
    } else {
        Array::from(
            &[
                "slide_generic",
                "slide_concrete",
                "slide_wood",
                "slide_grass",
                "slide_snow",
                "slide_carpet",
                "slide_metal",
            ]
            .map(StringName::from),
        )
    };
    let mut far = 0f64;
    for id in ids.iter_shared() {
        if let Some(def) = crate::audio_passes::stock::lookup(&cat, &id.to_variant()) {
            let max = num(&def, "max_distance");
            if max <= 0. {
                return 0.;
            }
            far = far.max(max);
        }
    }
    if far <= 0. {
        0.
    } else {
        (far + num(owner, "reach_margin")).powi(2)
    }
}

/// Writes the native tick's `last` positions back into the slides' states.
pub(crate) fn write_last(this: &Gd<GSSimAudioSteps>, owner: &Obj) {
    let keys = owner.get("_native_keys").to::<VarArray>();
    let last = this.bind().slide_last();
    let states = owner.get("_bodies").to::<VarDictionary>();
    for (key, pos) in keys.iter_shared().zip(last.as_slice()) {
        if let Some(row) = states.get(&key) {
            row.call("set", vslice!["last", *pos]);
        }
    }
}

pub(crate) fn release(this: &Gd<GSSimAudioSteps>, owner: &mut Gd<Node>) {
    if !flag(owner, "_native_owns") {
        return;
    }
    if hooks(owner) & 512 != 0 {
        owner.call("_native_release", &[]);
        return;
    }
    write_last(this, &owner.clone().upcast());
    owner.set("_native_owns", &false.to_variant());
    owner.set("_native_keys", &VarArray::new().to_variant());
}

fn stopped(owner: &mut Gd<Node>, key: &Variant, st: &Variant, bits: u32) {
    if !st.call("get", vslice!["on", false]).booleanize() {
        return;
    }
    if bits & 2 != 0 {
        owner.call("_stop", std::slice::from_ref(key));
        return;
    }
    let handle = int(&st.call("get", vslice!["handle"]));
    if handle != 0
        && let Some(mut manager) = object(owner, "manager")
    {
        stop(&mut manager, handle);
    }
    st.call("set", vslice!["handle", 0i64]);
    st.call("set", vslice!["on", false]);
    owner.emit_signal("slide_stopped", std::slice::from_ref(key));
}

fn slide_id(owner: &mut Gd<Node>, surface: &StringName, custom: u32) -> StringName {
    if custom & 32 != 0 {
        return owner.call("_sound_for", vslice![*surface]).to();
    }
    if SURF.extends(owner) {
        StringName::from("surf_glide")
    } else {
        super::stock::slide(surface)
    }
}

fn play(
    manager: &mut Obj,
    id: StringName,
    handle: i64,
    at: Vector3,
    volume: f64,
    pitch: f64,
) -> i64 {
    let hooks = SOUND.own(manager);
    let desk = manager.get("desk").try_to::<Gd<GSSimAudioDesk>>().ok();
    if handle != 0 {
        let running = if hooks & 17 != 0 || desk.is_none() {
            manager
                .call("shape", vslice![handle, volume, pitch])
                .booleanize()
        } else {
            desk.as_ref()
                .is_some_and(|d| d.bind().shape(handle, volume, pitch))
        };
        if running {
            if hooks & 2 != 0 || desk.is_none() {
                manager.call("move", vslice![handle, at]);
            } else if let Some(d) = desk.as_ref() {
                d.bind().move_voice(handle, at);
            }
            return handle;
        }
    }
    if volume <= 0. {
        return handle;
    }
    if hooks & 12 != 0 || desk.is_none() {
        return manager.call("play_at", vslice![id, at, volume, pitch]).to();
    }
    desk.map_or(0, |d| d.bind().start(id, at, true, volume, pitch))
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn ride(
    this: &Gd<GSSimAudioSteps>,
    owner: &mut Gd<Node>,
    body: Gd<Node3D>,
    st: &Variant,
    pos: Vector3,
    row: &[f64; SLIDE_ROW],
    curved: bool,
    custom: u32,
) {
    if custom & 8 != 0 {
        owner.call(
            "_ride",
            vslice![body, *st, pos, row[2], curved, row[3], row[4]],
        );
        return;
    }
    let opts = st.call("get", vslice!["opts"]).to::<VarDictionary>();
    let mut surface = opts
        .get("surface")
        .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
    if surface == StringName::default() {
        surface = if custom & 16 != 0 {
            owner.call("surface_under", vslice![body]).to()
        } else if SURF.extends(owner) {
            StringName::from("surf")
        } else {
            this.clone().bind_mut().slide_surface(&body, pos)
        };
    }
    let mut handle = int(&st.call("get", vslice!["handle"]));
    let on = st.call("get", vslice!["on", false]).booleanize();
    let mut manager = object(owner, "manager");
    if !on || st.call("get", vslice!["surface"]) != surface.to_variant() {
        if on && let Some(m) = manager.as_mut() {
            stop(m, handle);
        }
        handle = 0;
        st.call("set", vslice!["on", true]);
        st.call("set", vslice!["surface", surface]);
        st.call("set", vslice!["handle", 0i64]);
        if !on {
            owner.emit_signal("slide_started", vslice![body, surface]);
        }
    }
    let Some(mut manager) = manager else {
        return;
    };
    let loudness = float(opts.get("loudness"), 1.);
    let (volume, pitch) = if curved {
        (row[3] * loudness, row[4])
    } else {
        // The class's own curve, else its surf rules'.
        let own = custom & SHAPE != 0;
        let shaped = if own {
            owner.call("_shape", vslice![row[2], loudness])
        } else {
            object(owner, "rules").map_or_else(Variant::nil, |mut rules| {
                rules.call("shape", vslice![row[2]])
            })
        };
        let shaped = shaped.try_to::<Vector2>().unwrap_or_default();
        let level = if own {
            1.
        } else {
            num(owner, "volume") * loudness
        };
        (f64::from(shaped.x) * level, f64::from(shaped.y))
    };
    let id = slide_id(owner, &surface, custom);
    let playing = play(&mut manager, id, handle, pos, volume, pitch);
    if playing != handle {
        st.call("set", vslice!["handle", playing]);
    }
}

pub(super) fn change(
    this: &Gd<GSSimAudioSteps>,
    owner: &mut Gd<Node>,
    key: Variant,
    row: &[f64; SLIDE_ROW],
    curved: bool,
) -> bool {
    let custom = hooks(owner);
    let pos = Vector3::new(row[5] as f32, row[6] as f32, row[7] as f32);
    let code = row[1] as i64;
    if custom & 1 != 0 {
        return owner
            .call(
                "_on_slide",
                vslice![key, code, pos, row[2], curved, row[3], row[4]],
            )
            .booleanize();
    }
    let mut states = owner.get("_bodies").to::<VarDictionary>();
    let Some(st) = states.get(&key) else {
        return false;
    };
    let body = key
        .try_to::<Gd<Node3D>>()
        .ok()
        .filter(Gd::is_instance_valid);
    if body.is_none() || code == 0 {
        release(this, owner);
        if body.is_none() {
            let handle = int(&st.call("get", vslice!["handle", 0i64]));
            if handle != 0
                && let Some(mut manager) = object(owner, "manager")
            {
                stop(&mut manager, handle);
            }
        }
        states.remove(&key);
        return false;
    }
    let Some(body) = body else {
        return false;
    };
    match code {
        1 if custom & 4 != 0 => {
            owner.call("_out_of_reach", vslice![body]);
        }
        1 => {
            st.call("set", vslice!["last", body.get_global_position()]);
            stopped(owner, &key, &st, custom);
        }
        4 => stopped(owner, &key, &st, custom),
        _ => ride(this, owner, body, &st, pos, row, curved, custom),
    }
    st.call("get", vslice!["on", false]).booleanize()
}

#[godot_api(secondary)]
impl GSSimBodyAudioNode {
    #[func(gd_self)]
    fn reach_squared(this: Gd<Self>) -> f64 {
        let _entered = crate::stock::entered(&this, "reach_squared");
        let mut owner = this.upcast::<Node>();
        let manager = object(&owner, "manager");
        reach(&mut owner, manager.as_ref())
    }
    #[func(gd_self)]
    fn _stop(this: Gd<Self>, body: Gd<Node3D>) {
        let mut owner = this.upcast::<Node>();
        let key = body.to_variant();
        if let Some(st) = owner.get("_bodies").to::<VarDictionary>().get(&key) {
            stopped(&mut owner, &key, &st, 0);
        }
    }
}

pub(crate) fn stop_body(owner: &mut Obj, body: Gd<Node3D>) {
    let key = body.to_variant();
    if let Some(row) = owner.get("_bodies").to::<VarDictionary>().get(&key)
        && let Ok(mut node) = owner.clone().try_cast::<Node>()
    {
        let custom = hooks(&node);
        stopped(&mut node, &key, &row, custom);
    }
}
