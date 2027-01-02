//! `GSNetBehaviour.read_state`, `apply_unchanged` and `_encode` as one call each: the whole loop over the declarations,
//! what it reads and what it writes back. The script is called for an overridden `_net_read_property` or
//! `_net_write_property`, a change handler, `_net_state_applied`, and a value only a `GSNetVar` codec converts.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::builtin::AnyArray;
use godot::classes::Object;
use godot::prelude::*;
use gs_sim_snapshot::{Decoded, Reader, Stop, Writer, decode_state};
use std::collections::HashMap;

use crate::snapshot::{GSSimSnapshotCodec, to_value, to_variant};

/// What the script's declarations say beyond the wire format.
#[derive(Default)]
pub(crate) struct Layout {
    props: Vec<StringName>,
    #[cfg(feature = "net_core")]
    vars: Vec<Gd<Object>>,
    #[cfg(feature = "net_core")]
    overrides: Vec<u32>,
    handlers: Vec<Option<Callable>>,
    rated: Vec<bool>,
    /// `1 << state_groups[i]`; empty without groups.
    groups: Vec<i64>,
    /// The `GSNetVar` -> its index.
    index_of: HashMap<InstanceId, usize>,
    /// `_net_read_property` / `_net_write_property` are the inherited get and set.
    direct_reads: bool,
    direct_writes: bool,
    /// `_net_state_applied` is overridden.
    listens: bool,
}

/// One read's running answer.
struct Applied {
    read_now: VarDictionary,
    baseline: VarDictionary,
    changed: bool,
    groups: i64,
}

fn dictionary(object: &Gd<Object>, field: &str) -> VarDictionary {
    object
        .get(field)
        .try_to::<VarDictionary>()
        .unwrap_or_default()
}

/// Type and value alike: `1` and `1.0` are not the same reading.
fn same(a: &Variant, b: &Variant) -> bool {
    a.get_type() == b.get_type() && a == b
}

impl Layout {
    fn write(&self, object: &mut Gd<Object>, prop: &StringName, value: &Variant) {
        if self.direct_writes {
            #[cfg(feature = "vehicle")]
            if crate::gs_net::vehicle::write(object, prop, value) {
                return;
            }
            object.set(prop, value);
        } else {
            object.call("_net_write_property", &[prop.to_variant(), value.clone()]);
        }
    }

    /// `_apply_read`.
    fn apply(&self, object: &mut Gd<Object>, index: usize, value: &Variant, at: &mut Applied) {
        let prop = &self.props[index];
        let old = at.baseline.get(prop);
        if !self.groups.is_empty() || !at.changed {
            let moved = old.as_ref().is_none_or(|o| !same(o, value));
            if moved {
                at.changed = true;
                at.groups |= self.groups.get(index).copied().unwrap_or(0);
            }
        }
        self.write(object, prop, value);
        at.baseline.set(prop, value);
        at.read_now.set(prop, true);
        if let Some(handler) = &self.handlers[index]
            && handler.is_valid()
        {
            handler.call(&[old.unwrap_or_default(), value.clone()]);
        }
    }

    /// `_finish_read`: a rewind first puts back everything the snapshot left out, then the hook runs.
    fn finish(&self, object: &mut Gd<Object>, tick: i64, rewind: bool, at: &Applied) {
        let groups = if rewind || self.groups.is_empty() {
            -1
        } else {
            at.groups
        };
        object.set("_changed_groups", &groups.to_variant());
        if rewind {
            for (i, prop) in self.props.iter().enumerate() {
                if self.rated[i] || at.read_now.contains_key(prop) {
                    continue;
                }
                if let Some(value) = at.baseline.get(prop) {
                    self.write(object, prop, &value);
                }
            }
        }
        object.set("_read_tick", &tick.to_variant());
        if (self.listens || crate::body_mirror::listens(object))
            && (rewind || at.changed || hears_all(object))
        {
            crate::body_mirror::applied(object, &tick.to_variant());
        }
    }
}

/// Whether the hook runs for a read that changed nothing.
fn hears_all(object: &Gd<Object>) -> bool {
    if object.get("state_applied_every_snapshot").booleanize() {
        return true;
    }
    match object.get("_config").try_to::<Gd<Object>>() {
        Ok(config) => !config.get("skip_unchanged_state_applied").booleanize(),
        Err(_) => true,
    }
}

/// A stop as `read_state` answers it: negative, the stop in the low three bits, the index above them.
fn failed(stop: Stop, index: i64) -> i64 {
    -((stop as i64) | (index.max(0) << 3))
}

#[godot_api(secondary)]
impl GSSimSnapshotCodec {
    /// What `set_spec`'s rows do not say, per declaration of `net_vars`: names, change handlers, rate limits; `groups`
    /// is `state_groups`. `hooks` is [direct reads, direct writes, `_net_state_applied` is listened to].
    #[func]
    pub(crate) fn set_layout(
        &mut self,
        net_vars: AnyArray,
        groups: PackedByteArray,
        hooks: PackedByteArray,
    ) {
        crate::calls::hit("GSSimSnapshotCodec.set_layout");
        let mut l = Layout::default();
        let on = |i: usize| hooks.as_slice().get(i).is_some_and(|v| *v != 0);
        (l.direct_reads, l.direct_writes, l.listens) = (on(0), on(1), on(2));
        for (i, v) in net_vars.iter_shared().enumerate() {
            let var = v.to::<Gd<Object>>();
            l.props.push(var.get("property").to::<StringName>());
            #[cfg(feature = "net_core")]
            {
                let hooks = crate::net_bits::var::HOOKS.own(&var);
                l.overrides.push(hooks);
                l.vars.push(var.clone());
                if hooks != 0
                    && let Some(decl) = self.decls.get_mut(i)
                {
                    decl.native = false;
                }
            }
            let handler = var.get("change_handler").try_to::<Callable>().ok();
            l.handlers.push(handler.filter(Callable::is_valid));
            l.rated.push(var.get("max_rate").to::<f64>() > 0.0);
            l.index_of.insert(var.instance_id(), i);
            if !groups.is_empty() {
                let g = groups.as_slice().get(i);
                l.groups.push(g.map_or(0, |g| 1i64 << g));
            }
        }
        self.layout = l;
    }

    /// `GSNetBehaviour.read_state` from where `reader` stands, which is left where the read ended. The number of values
    /// read, or a failure (`failed`). `this` stays shared: a change handler may read another behaviour, or this one.
    #[func]
    pub(crate) fn read_state(
        &self,
        mut behaviour: Gd<Object>,
        mut reader: Gd<Object>,
        tick: i64,
        rewind: bool,
    ) -> i64 {
        crate::calls::hit("GSSimSnapshotCodec.read_state");
        if reader.get("exhausted").booleanize() {
            return failed(Stop::TruncatedHeader, 0);
        }
        let bytes = reader.get("_bytes").to::<PackedByteArray>();
        let end_bits = reader.get("_end_bits").to::<i64>();
        let mut pos = reader.get("_bit_pos").to::<i64>();
        let mut at = Applied {
            read_now: dictionary(&behaviour, "_read_now"),
            baseline: dictionary(&behaviour, "_baseline"),
            changed: false,
            groups: 0,
        };
        let l = &self.layout;
        let mut decoded = Decoded::default();
        let (mut remaining, mut count) = (-1, 0);
        loop {
            let (stop, exhausted) = {
                let mut r = Reader::at(bytes.as_slice(), pos, end_bits);
                let stop = decode_state(self.decls(), &mut r, remaining, &mut decoded);
                pos = r.bit_pos;
                (stop, r.exhausted)
            };
            reader.set("_bit_pos", &pos.to_variant());
            if exhausted {
                reader.set("exhausted", &true.to_variant());
            }
            if remaining < 0 {
                if stop == Stop::TruncatedHeader {
                    return failed(stop, 0);
                }
                count = decoded.entries.len() as i64 + decoded.remaining;
                at.read_now.clear();
            }
            for (index, value) in &decoded.entries {
                l.apply(&mut behaviour, *index, &to_variant(value), &mut at);
            }
            match stop {
                Stop::Done => break,
                Stop::Script => {}
                _ => return failed(stop, decoded.stopped_index),
            }
            // The index is read; the value is the declaration's own codec's.
            let index = decoded.stopped_index;
            #[cfg(feature = "net_core")]
            let value = {
                let at = index as usize;
                let mut var = l.vars[at].clone();
                if l.overrides[at] & 2 != 0 {
                    var.call("read", &[reader.to_variant()])
                } else {
                    let Ok(mut native) = reader
                        .clone()
                        .try_cast::<crate::net_bits::stream::GSSimNetReader>()
                    else {
                        return failed(Stop::TruncatedValue, index);
                    };
                    crate::net_bits::var::read_decl(&var, &mut native, &self.decls()[at])
                }
            };
            #[cfg(not(feature = "net_core"))]
            let value =
                declaration(&behaviour, index as usize).call("read", &[reader.to_variant()]);
            if reader.get("exhausted").booleanize() {
                return failed(Stop::TruncatedValue, index);
            }
            pos = reader.get("_bit_pos").to::<i64>();
            l.apply(&mut behaviour, index as usize, &value, &mut at);
            remaining = decoded.remaining - 1;
            if remaining == 0 {
                break;
            }
        }
        l.finish(&mut behaviour, tick, rewind, &at);
        count
    }

    /// `GSNetBehaviour.apply_unchanged`: a read of no properties.
    #[func]
    pub(crate) fn read_nothing(&self, mut behaviour: Gd<Object>, tick: i64, rewind: bool) {
        crate::calls::hit("GSSimSnapshotCodec.read_nothing");
        let mut at = Applied {
            read_now: dictionary(&behaviour, "_read_now"),
            baseline: VarDictionary::new(),
            changed: false,
            groups: 0,
        };
        at.read_now.clear();
        if rewind {
            at.baseline = dictionary(&behaviour, "_baseline");
        }
        self.layout.finish(&mut behaviour, tick, rewind, &at);
    }

    /// `GSNetBehaviour._encode`: `[bytes, end bit, {property: value}, rate-limited properties]` of `declarations`,
    /// begun `pad` zero bits into the first byte. All its scratch is its own, so any thread may call it.
    #[func]
    fn encode_state(
        &self,
        mut behaviour: Gd<Object>,
        declarations: AnyArray,
        pad: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimSnapshotCodec.encode_state");
        let l = &self.layout;
        #[cfg(feature = "vehicle")]
        let vehicle = crate::gs_net::vehicle::read(&behaviour);
        let mut recorded = VarDictionary::new();
        let mut rated: Array<StringName> = Array::new();
        let mut out = Writer::new();
        if pad > 0 {
            out.write_bits(0, pad);
        }
        out.write_bits(declarations.len() as i64, 6);
        for declaration in declarations.iter_shared() {
            let id = declaration.to::<Gd<Object>>().instance_id();
            let Some(&index) = l.index_of.get(&id) else {
                continue;
            };
            let prop = &l.props[index];
            let value = if l.direct_reads {
                #[cfg(feature = "vehicle")]
                if let Some(values) = &vehicle {
                    values.get(prop).unwrap_or_default()
                } else {
                    behaviour.get(prop)
                }
                #[cfg(not(feature = "vehicle"))]
                behaviour.get(prop)
            } else {
                behaviour.call("_net_read_property", &[prop.to_variant()])
            };
            out.write_bits(index as i64, 6);
            let d = &self.decls()[index];
            let native = d.native.then(|| to_value(d, &value)).flatten();
            if !native.is_some_and(|v| out.write_value(d, &v)) {
                #[cfg(feature = "net_core")]
                if d.kind != gs_sim_snapshot::Kind::Custom && l.overrides[index] & 1 == 0 {
                    crate::net_bits::var::write_value(&mut out, d, &value);
                } else {
                    append_custom(
                        &self.script_writer,
                        &l.vars[index],
                        l.overrides[index],
                        d,
                        &value,
                        &mut out,
                    );
                }
                #[cfg(not(feature = "net_core"))]
                append_script(&self.script_writer, &behaviour, index, &value, &mut out);
            }
            recorded.set(prop, &value);
            if l.rated[index] {
                rated.push(prop);
            }
        }
        varray![
            &PackedByteArray::from(out.bytes.as_slice()),
            out.bit_length() as i64,
            &recorded,
            &rated,
        ]
    }
}

impl GSSimSnapshotCodec {
    pub(crate) fn hooks(&self) -> (bool, bool, bool) {
        (
            self.layout.direct_reads,
            self.layout.direct_writes,
            self.layout.listens,
        )
    }

    /// `GSNetBehaviour._net_read_property`; the script is asked only where it is overridden.
    pub(crate) fn property(&self, behaviour: &mut Gd<Object>, name: &Variant) -> Variant {
        if self.layout.direct_reads {
            #[cfg(feature = "vehicle")]
            if let Some(values) = crate::gs_net::vehicle::read(behaviour) {
                return values.get(name).unwrap_or_default();
            }
            behaviour.get(&name.to::<StringName>())
        } else {
            behaviour.call("_net_read_property", std::slice::from_ref(name))
        }
    }

    /// `GSNetBehaviour._net_write_property`, the same way.
    pub(crate) fn put_property(&self, behaviour: &mut Gd<Object>, name: &Variant, value: &Variant) {
        self.layout
            .write(behaviour, &name.to::<StringName>(), value);
    }
}

#[cfg(feature = "net_core")]
fn append_custom(
    script: &Option<Gd<Object>>,
    var: &Gd<Object>,
    hooks: u32,
    d: &gs_sim_snapshot::Decl,
    value: &Variant,
    out: &mut Writer,
) {
    let Some(mut script) = script.clone() else {
        return;
    };
    let Ok(mut writer) = script
        .call("new", &[64.to_variant()])
        .try_to::<Gd<crate::net_bits::stream::GSSimNetWriter>>()
    else {
        return;
    };
    let pad = (out.bit_pos & 7) as i64;
    if pad > 0 {
        writer.bind_mut().bits.write_bits(0, pad);
    }
    if hooks & 1 != 0 {
        var.clone()
            .call("write", &[writer.to_variant(), value.clone()]);
    } else {
        crate::net_bits::var::write_decl(var, &mut writer, d, value);
    }
    let writer = writer.bind();
    out.write_run(&writer.bits.bytes, pad, writer.bits.bit_pos as i64 - pad);
    out.overflowed |= writer.bits.overflowed;
}

#[cfg(not(feature = "net_core"))]
/// A value its `GSNetVar` writes: into a writer begun at the bit `out` has reached, then copied over from there.
fn append_script(
    script: &Option<Gd<Object>>,
    behaviour: &Gd<Object>,
    index: usize,
    value: &Variant,
    out: &mut Writer,
) {
    let pad = (out.bit_length() % 8) as i64;
    let Some(mut script) = script.clone() else {
        godot_error!("GSSimSnapshotCodec: set_writer was never called");
        return;
    };
    let writer = script.call("new", &[64.to_variant()]);
    if pad > 0 {
        writer.call("write_bits", &[0.to_variant(), pad.to_variant()]);
    }
    declaration(behaviour, index).call("write", &[writer.clone(), value.clone()]);
    let written = varray![
        &writer.call("to_bytes", &[]),
        &writer.call("bit_length", &[])
    ];
    let bytes = written.at(0).to::<PackedByteArray>();
    let mut left = written.at(1).to::<i64>() - pad;
    let mut r = Reader::at(bytes.as_slice(), pad, -1);
    while left > 0 {
        let bits = left.min(32);
        let chunk = r.read_bits(bits);
        out.write_bits(chunk, bits);
        left -= bits;
    }
}

#[cfg(not(feature = "net_core"))]
/// Declaration `index` of `behaviour`.
fn declaration(behaviour: &Gd<Object>, index: usize) -> Variant {
    behaviour
        .get("net_vars")
        .call("get", &[(index as i64).to_variant()])
}

#[cfg(feature = "net_core")]
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimNetBehaviourNode {
    base: Base<Node>,
}

#[cfg(feature = "net_core")]
pub(crate) fn bind(behaviour: &mut Gd<Object>, config: &Variant) {
    use crate::stock::Stock;
    static BEHAVIOUR: Stock = Stock::new(
        "gs_net_behaviour.gd",
        &[
            "_register_net_vars",
            "_net_read_property",
            "_net_write_property",
            "_net_state_applied",
            "_overrides",
            "listens_state_applied",
        ],
    );
    static VAR: Stock = Stock::new("gs_net_var.gd", &["bind_config", "spec"]);
    behaviour.set("_config", config);
    if behaviour.get("_registered").booleanize() {
        return;
    }
    behaviour.get("net_vars").call("clear", &[]);
    let own = BEHAVIOUR.own(behaviour);
    if own & 1 != 0 {
        behaviour.call("_register_net_vars", &[]);
    } else {
        super::declarations::register(behaviour);
    }
    let Ok(vars) = behaviour.get("net_vars").try_to::<AnyArray>() else {
        return;
    };
    let mut rows = VarArray::new();
    for mut var in vars
        .iter_shared()
        .filter_map(|v| v.try_to::<Gd<Object>>().ok())
    {
        if VAR.own(&var) & 1 != 0 {
            var.call("bind_config", std::slice::from_ref(config));
        } else {
            var.set("_config", config);
        }
        let row = if VAR.own(&var) & 2 != 0 {
            var.call("spec", vslice![0i64])
        } else {
            crate::net_bits::var::spec_row(&var, 0).to_variant()
        };
        rows.push(&row);
    }
    let mut codec = GSSimSnapshotCodec::new_gd();
    let hook = |behaviour: &mut Gd<Object>, name: &str, mask: u32| {
        if own & 16 != 0 {
            behaviour
                .call("_overrides", vslice![StringName::from(name)])
                .booleanize()
        } else {
            own & mask != 0
        }
    };
    let read = hook(behaviour, "_net_read_property", 2);
    let write = hook(behaviour, "_net_write_property", 4);
    let listens = if own & 32 != 0 {
        behaviour.call("listens_state_applied", &[]).booleanize()
    } else {
        let listens = hook(behaviour, "_net_state_applied", 8);
        behaviour.set("_listens_state_applied", &i64::from(listens).to_variant());
        listens
    };
    let hooks = PackedByteArray::from(&[u8::from(!read), u8::from(!write), u8::from(listens)][..]);
    let groups = behaviour.get("state_groups").to::<PackedByteArray>();
    {
        let mut codec = codec.bind_mut();
        codec.set_spec(rows);
        if let Some(writer) = crate::game_frame::obj(behaviour, "_net_writer") {
            codec.set_writer(writer);
        }
        codec.set_layout(vars, groups, hooks);
    }
    behaviour.set("_registered", &true.to_variant());
    behaviour.set("_sim_codec", &codec.to_variant());
    if let Some(mut statics) = crate::game_frame::obj(behaviour, "_net_statics") {
        crate::net_glue::add(&mut statics, "layout_version", 1);
    }
}
#[cfg(feature = "net_core")]
#[godot_api(secondary)]
impl GSSimNetBehaviourNode {
    #[func(gd_self)]
    fn _bind(this: Gd<Self>, config: Variant) {
        bind(&mut this.upcast(), &config);
    }
}

#[cfg(feature = "net_core")]
mod behaviour {
    use super::{__godot_GSSimNetBehaviourNode_Funcs, GSSimNetBehaviourNode};
    use crate::game_frame::{num, obj};
    use crate::gs_net::batch_calls;
    use crate::net_bits::var;
    use crate::net_core::GSSimNetCore;
    use crate::net_glue::{GSSimNetGlue, success, whole};
    use crate::stock::Stock;
    use godot::builtin::AnyArray;
    use godot::prelude::*;

    type Obj = Gd<Object>;
    static BEHAVIOUR: Stock = Stock::new(
        "gs_net_behaviour.gd",
        &["_net_read_property", "estimated_bits"],
    );
    static VAR: Stock = Stock::new("gs_net_var.gd", &["visible_to", "estimated_bits"]);

    fn declarations(behaviour: &Obj) -> impl Iterator<Item = Obj> + use<> {
        let vars = behaviour
            .get("net_vars")
            .try_to::<AnyArray>()
            .unwrap_or_else(|_| crate::any_dict::no_array());
        let values: Vec<Obj> = vars.iter_shared().filter_map(|v| v.try_to().ok()).collect();
        values.into_iter()
    }

    fn property(behaviour: &mut Obj, name: &StringName) -> Variant {
        if BEHAVIOUR.own(behaviour) & 1 != 0 {
            return behaviour.call("_net_read_property", &[name.to_variant()]);
        }
        #[cfg(feature = "vehicle")]
        if let Some(values) = crate::gs_net::vehicle::read(behaviour) {
            return values.get(name).unwrap_or_default();
        }
        behaviour.get(name)
    }

    fn estimate(behaviour: &mut Obj, peer: i64, owner: i64) -> i64 {
        let count = crate::net_glue::len(&behaviour.get("net_vars"));
        if whole(behaviour, "_estimate_for") != count {
            behaviour.set("_estimate_owner", &(-1_i64).to_variant());
            behaviour.set("_estimate_other", &(-1_i64).to_variant());
            behaviour.set("_estimate_for", &count.to_variant());
        }
        let key = if peer == owner {
            "_estimate_owner"
        } else {
            "_estimate_other"
        };
        let cached = whole(behaviour, key);
        if cached >= 0 {
            return cached;
        }
        let mut total = 6;
        for mut decl in declarations(behaviour) {
            let hooks = VAR.own(&decl);
            let visible = if hooks & 1 != 0 {
                decl.call("visible_to", &[peer.to_variant(), owner.to_variant()])
                    .booleanize()
            } else {
                match whole(&decl, "audience") {
                    1 => peer == owner,
                    2 => peer != owner,
                    _ => true,
                }
            };
            if visible {
                let bits = if hooks & 2 != 0 {
                    crate::net_glue::int(&decl.call("estimated_bits", &[]))
                } else {
                    var::estimate(&var::declaration(&decl))
                };
                total += 6 + bits;
            }
        }
        behaviour.set(key, &total.to_variant());
        total
    }

    fn core(behaviour: &Obj) -> Option<Gd<GSSimNetCore>> {
        behaviour.get("_native_core").try_to().ok()
    }

    #[godot_api]
    impl GSSimNetBehaviourNode {
        #[func(gd_self)]
        fn is_bound(this: Gd<Self>) -> bool {
            this.upcast::<Object>().get("_registered").booleanize()
        }

        #[func(gd_self)]
        fn read_state(
            this: Gd<Self>,
            reader: Obj,
            tick: i64,
            #[opt(default = false)] rewind: bool,
        ) -> Variant {
            let behaviour = this.upcast::<Object>();
            let Some(mut result) = obj(&behaviour, "_state_result") else {
                return Variant::nil();
            };
            let count = batch_calls::read_state(&behaviour, Some(&reader), tick, rewind);
            if count < 0 {
                return GSSimNetGlue::default().codec_failure(
                    result,
                    count,
                    behaviour.get("net_vars"),
                    "parse".to_variant(),
                    "version".to_variant(),
                );
            }
            success(&mut result, &count.to_variant())
        }

        #[func(gd_self)]
        fn extrapolated_value(
            this: Gd<Self>,
            property: StringName,
            velocity_property: StringName,
            tick: i64,
        ) -> Variant {
            let behaviour = this.upcast::<Object>();
            let Ok(baseline) = behaviour.get("_baseline").try_to::<VarDictionary>() else {
                return Variant::nil();
            };
            let Some(heard) = baseline.get(&property) else {
                return Variant::nil();
            };
            let Some(config) = obj(&behaviour, "_config") else {
                return heard;
            };
            let cap = num(&config, "remote_extrapolation_sec");
            let at = whole(&behaviour, "_read_tick");
            let rate = num(&config, "tick_rate");
            if cap <= 0.0 || at < 0 || rate <= 0.0 {
                return heard;
            }
            let Some(velocity) = baseline.get(&velocity_property) else {
                return heard;
            };
            let seconds = (((tick - at) as f64).clamp(0.0, cap * rate) / rate) as f32;
            if let (Ok(point), Ok(speed)) =
                (heard.try_to::<Vector3>(), velocity.try_to::<Vector3>())
            {
                return (point + speed * seconds).to_variant();
            }
            if let (Ok(point), Ok(speed)) =
                (heard.try_to::<Vector2>(), velocity.try_to::<Vector2>())
            {
                return (point + speed * seconds).to_variant();
            }
            heard
        }

        #[func(gd_self)]
        fn _authoritative_into(this: Gd<Self>, mut out: VarDictionary) {
            batch_calls::authoritative_into(&this.upcast(), &mut out);
        }

        #[func(gd_self)]
        fn authoritative_values(this: Gd<Self>) -> VarDictionary {
            let mut out = VarDictionary::new();
            batch_calls::authoritative_into(&this.upcast(), &mut out);
            out
        }

        #[func(gd_self)]
        fn received_values(this: Gd<Self>) -> VarDictionary {
            let behaviour = this.upcast::<Object>();
            let mut out = VarDictionary::new();
            if let Ok(baseline) = behaviour.get("_baseline").try_to::<VarDictionary>() {
                for decl in declarations(&behaviour) {
                    let name = decl.get("property");
                    if let Some(value) = baseline.get(&name) {
                        out.set(&name, &value);
                    }
                }
            }
            out
        }

        #[func(gd_self)]
        fn snapshot_values(this: Gd<Self>) -> VarDictionary {
            let mut behaviour = this.upcast::<Object>();
            let mut out = VarDictionary::new();
            for decl in declarations(&behaviour) {
                let name = decl.get("property").to::<StringName>();
                out.set(&name, &property(&mut behaviour, &name));
            }
            out
        }

        #[func(gd_self)]
        fn estimated_bits(this: Gd<Self>, peer_id: i64) -> i64 {
            let mut behaviour = this.upcast::<Object>();
            let owner =
                obj(&behaviour, "identity").map_or(0, |identity| whole(&identity, "owner_peer_id"));
            estimate(&mut behaviour, peer_id, owner)
        }

        #[func(gd_self)]
        fn find_var(this: Gd<Self>, property: StringName) -> Variant {
            declarations(&this.upcast())
                .find(|decl| decl.get("property") == property.to_variant())
                .to_variant()
        }

        #[func(gd_self)]
        fn _native_values(this: Gd<Self>) -> VarArray {
            let mut behaviour = this.upcast::<Object>();
            let mut out = VarArray::new();
            if let Ok(props) = behaviour.get("_native_props").try_to::<Array<StringName>>() {
                for name in props.iter_shared() {
                    out.push(&property(&mut behaviour, &name));
                }
            }
            let owner =
                obj(&behaviour, "identity").map_or(0, |identity| whole(&identity, "owner_peer_id"));
            let custom = BEHAVIOUR.own(&behaviour) & 2 != 0;
            for peer in [owner, owner.wrapping_add(1)] {
                let bits = if custom {
                    behaviour.call("estimated_bits", &[peer.to_variant()])
                } else {
                    estimate(&mut behaviour, peer, owner).to_variant()
                };
                out.push(&bits);
            }
            let count = if core(&behaviour).is_some() {
                crate::net_glue::len(&behaviour.get("net_vars"))
            } else {
                -1
            };
            out.push(&count.to_variant());
            out
        }

        #[func(gd_self)]
        fn forget_peer(this: Gd<Self>, peer_id: i64) {
            let behaviour = this.upcast::<Object>();
            if let Some(mut core) = core(&behaviour) {
                core.bind_mut().forget_view(behaviour.to_variant(), peer_id);
            }
        }

        #[func(gd_self)]
        fn reset_baseline(this: Gd<Self>, #[opt(default=-1)] peer_id: i64) {
            let behaviour = this.upcast::<Object>();
            if let Some(mut core) = core(&behaviour) {
                core.bind_mut().forget_view(behaviour.to_variant(), peer_id);
            }
            if peer_id < 0 {
                behaviour.get("_baseline").call("clear", &[]);
                behaviour.get("_read_now").call("clear", &[]);
            }
        }

        #[func(gd_self)]
        fn peer_view_state(this: Gd<Self>, peer_id: i64) -> VarDictionary {
            let behaviour = this.upcast::<Object>();
            core(&behaviour).map_or_else(VarDictionary::new, |core| {
                core.bind().view_state(behaviour.to_variant(), peer_id)
            })
        }

        #[func(gd_self)]
        fn peer_view_snapshot(this: Gd<Self>, peer_id: i64) -> VarDictionary {
            let behaviour = this.upcast::<Object>();
            core(&behaviour).map_or_else(VarDictionary::new, |core| {
                core.bind().view_snapshot(behaviour.to_variant(), peer_id)
            })
        }
    }
}

#[godot_api(secondary)]
impl GSSimNetBehaviourNode {
    #[func(gd_self)]
    #[cfg(all(feature = "motor", feature = "net_core", feature = "interp"))]
    fn _bind_mirror(this: Gd<Self>) {
        crate::fc_tick::player_net::bind_mirror(&mut this.upcast());
    }
    #[func(gd_self)]
    #[cfg(all(feature = "motor", feature = "net_core", feature = "snapshot_batch"))]
    fn _bind_state_mirror(this: Gd<Self>) {
        crate::fc_tick::player_net::bind_state(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _net_predicts(this: Gd<Self>) -> bool {
        crate::gs_net::player_work::predicts(&this.upcast()).unwrap_or(true)
    }
    #[func(gd_self)]
    fn _net_simulate(this: Gd<Self>, tick: i64, delta: f64) {
        let behaviour = this.upcast::<Object>();
        #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
        if crate::gs_net::hungry::match_tick(&behaviour, tick) {
            return;
        }
        if let Ok(work) = behaviour
            .get("net_work")
            .try_to::<Gd<crate::gs_net::player_work::GSSimNetPlayerWork>>()
        {
            work.bind().simulate(behaviour, tick, delta);
        }
    }
    #[func(gd_self)]
    fn _net_apply_input(this: Gd<Self>, input: Option<Gd<Object>>, tick: i64) {
        let behaviour = this.upcast::<Object>();
        if let Some(input) = input
            && let Ok(work) = behaviour
                .get("net_work")
                .try_to::<Gd<crate::gs_net::player_work::GSSimNetPlayerWork>>()
        {
            work.bind().apply_input_at(behaviour, input, tick);
        }
    }
    #[func(gd_self)]
    fn _net_state_applied(this: Gd<Self>, tick: i64) {
        let _entered = crate::stock::entered(&this, "_net_state_applied");
        let mut object = this.upcast::<Object>();
        static STOCK: crate::stock::Stock =
            crate::stock::Stock::new("gs_net_behaviour.gd", &["_net_state_applied"]);
        if STOCK.extends(&object) && STOCK.own(&object) == 0 {
            crate::body_mirror::applied(&mut object, &tick.to_variant());
        }
    }
    #[func(gd_self)]
    fn _net_interpolated(this: Gd<Self>, tick: i64) {
        let _entered = crate::stock::entered(&this, "_net_interpolated");
        let mut object = this.upcast::<Object>();
        static STOCK: crate::stock::Stock =
            crate::stock::Stock::new("gs_net_behaviour.gd", &["_net_interpolated"]);
        if STOCK.extends(&object) && STOCK.own(&object) == 0 {
            crate::body_mirror::interpolated(&mut object, &tick.to_variant());
        }
    }
    #[func(gd_self)]
    fn pull(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "pull");
        let mut behaviour = this.upcast::<Object>();
        #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
        if crate::gs_net::hungry::pull_piece(&behaviour) {
            return;
        }
        #[cfg(all(
            feature = "net_bits",
            feature = "motor",
            feature = "net_pack",
            feature = "weapon_net"
        ))]
        {
            if crate::fc_tick::player_net::stock(&behaviour, 2) {
                crate::fc_tick::player_net::pull(&mut behaviour);
                return;
            }
            #[cfg(feature = "vehicle")]
            if crate::gs_net::vehicle::handles(&behaviour) {
                crate::vehicle_game::GSSimVehicleWire::pull_pad(behaviour);
                return;
            }
            if crate::gs_net::seat_behaviour::arena(&behaviour, 0, 0) {
                return;
            }
            #[cfg(all(
                feature = "course",
                feature = "hazards",
                feature = "net_bits",
                feature = "snapshot",
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            if crate::wipeout::net::player_update(&behaviour, 0, 0) {
                return;
            }

            #[cfg(all(
                feature = "buses",
                feature = "vehicle",
                feature = "playlot",
                feature = "motor",
                feature = "volumes",
                feature = "events",
                feature = "players",
                feature = "weapon",
                feature = "present",
                feature = "killview",
                feature = "hull_view",
                feature = "rank",
                feature = "net_bits",
                feature = "net_core",
                feature = "snapshot",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            if crate::buses_port::net::player_update(&behaviour, 0, 0) {
                return;
            }
            #[cfg(feature = "playlot")]
            if crate::gs_net::playlot::player_update(&behaviour, 0, 0) {
                return;
            }
            #[cfg(feature = "airdrift")]
            if crate::gs_net::airdrift::player_update(&behaviour, 0, 0) {
                return;
            }
            #[cfg(all(
                feature = "brain",
                feature = "decks",
                feature = "motor",
                feature = "volumes",
                feature = "players",
                feature = "weapon",
                feature = "killview",
                feature = "events",
                feature = "present",
                feature = "hull_view",
                feature = "rank",
                feature = "doors",
                feature = "crowd",
                feature = "net_core",
                feature = "net_bits",
                feature = "snapshot",
                feature = "net_pack",
                feature = "weapon_net",
                feature = "interp"
            ))]
            if crate::smash::net::player_update(&behaviour, 0, 0) {
                return;
            }
            if crate::zz_ticks::net::player_update(&behaviour, 0, 0) {
                return;
            }
        }
        crate::body_mirror::pull_one(&mut behaviour);
    }
}

#[cfg(all(
    feature = "playlot",
    feature = "net_bits",
    feature = "motor",
    feature = "net_pack",
    feature = "weapon_net"
))]
#[godot_api(secondary)]
impl GSSimNetBehaviourNode {
    #[func(gd_self)]
    fn held_changed(this: Gd<Self>) {
        crate::gs_net::playlot::player_update(&this.upcast(), 0, 3);
    }
}
