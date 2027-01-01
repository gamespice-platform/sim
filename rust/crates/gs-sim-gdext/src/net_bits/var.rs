//! A replicated property's stock wire format, quantisation and prediction rules.
use crate::net_bits::stream::{GSSimNetReader, GSSimNetWriter, bits_for_step};
use crate::snapshot::{to_value, to_variant};
use crate::stock::Stock;
use godot::classes::Resource;
use godot::prelude::*;
use gs_sim_snapshot::{Decl, Kind, Reader, Writer, to_int};

type Obj = Gd<Object>;
pub(crate) static HOOKS: Stock = Stock::new("gs_net_var.gd", &["write", "read"]);

fn number(value: &Variant) -> f64 {
    match value.get_type() {
        VariantType::FLOAT => value.to::<f64>(),
        VariantType::INT => value.to::<i64>() as f64,
        VariantType::BOOL => i64::from(value.booleanize()) as f64,
        VariantType::STRING => value
            .to::<GString>()
            .to_string()
            .parse()
            .unwrap_or_default(),
        _ => 0.0,
    }
}

fn integer(value: &Variant) -> i64 {
    value
        .try_to::<i64>()
        .unwrap_or_else(|_| to_int(number(value)))
}

fn config(var: &Obj) -> Option<Obj> {
    var.get("_config").try_to().ok()
}

fn extent(var: &Obj) -> f64 {
    config(var).map_or(2048.0, |c| number(&c.get("world_extent")))
}

fn speed(var: &Obj) -> f64 {
    config(var).map_or(100.0, |c| number(&c.get("max_speed")))
}

fn position_bits(var: &Obj) -> i64 {
    config(var).map_or(19, |c| {
        let size = number(&c.get("world_extent"));
        bits_for_step(-size, size, number(&c.get("position_step")))
    })
}

fn velocity_bits(var: &Obj) -> i64 {
    config(var).map_or(12, |c| integer(&c.get("velocity_bits")))
}

fn rotation_bits(var: &Obj) -> i64 {
    config(var).map_or(9, |c| integer(&c.get("rotation_bits")))
}

pub(crate) fn spec_row(var: &Obj, slot: usize) -> PackedFloat64Array {
    PackedFloat64Array::from([
        number(&var.get("type")),
        number(&var.get("audience")),
        number(&var.get("max_rate")),
        number(&var.get("epsilon")),
        number(&var.get("on_spawn_only")),
        number(&var.get("bit_width")),
        number(&var.get("min_value")),
        number(&var.get("max_value")),
        extent(var),
        position_bits(var) as f64,
        speed(var),
        velocity_bits(var) as f64,
        rotation_bits(var) as f64,
        slot as f64,
        number(&var.get("length")),
    ])
}

pub(crate) fn declaration(var: &Obj) -> Decl {
    let kind = Kind::from_index(integer(&var.get("type"))).unwrap_or(Kind::Custom);
    let (bits, min, max) = match kind {
        Kind::Vec3Position => {
            let size = extent(var);
            (position_bits(var), -size, size)
        }
        Kind::Vec3Velocity => {
            let size = speed(var);
            (velocity_bits(var), -size, size)
        }
        Kind::Quaternion => (rotation_bits(var), 0.0, 0.0),
        _ => (
            integer(&var.get("bit_width")),
            number(&var.get("min_value")),
            number(&var.get("max_value")),
        ),
    };
    Decl {
        kind,
        bits,
        min,
        max,
        len: integer(&var.get("length")),
        native: kind != Kind::Custom,
    }
}

pub(crate) fn quantum(d: &Decl) -> f64 {
    let span = match d.kind {
        Kind::FloatRange | Kind::Vec3Position | Kind::Vec3Velocity | Kind::Vec3Range => {
            d.max - d.min
        }
        Kind::Angle => 360.0,
        Kind::Direction => std::f64::consts::TAU,
        Kind::Quaternion => std::f64::consts::SQRT_2,
        _ => return 0.0,
    };
    let units = 1i64.wrapping_shl(d.bits as u32).wrapping_sub(1);
    span / units as f64
}

fn snap(d: &Decl, value: f64) -> f64 {
    let mask = (1i64 << d.bits) - 1;
    let span = d.max - d.min;
    let raw = to_int((((value - d.min) / span).clamp(0.0, 1.0) * mask as f64).round()) & mask;
    d.min + raw as f64 / mask as f64 * span
}

/// The snapshot codec may decline a wide field. The stream still owns the encoding.
pub(crate) fn write_value(writer: &mut Writer, d: &Decl, value: &Variant) {
    if d.kind == Kind::String {
        super::stream::write_text(writer, &value.stringify().to_string(), 1024);
        return;
    }
    if !matches!(
        d.kind,
        Kind::Bool | Kind::Varint | Kind::Float | Kind::Bytes | Kind::PackedFloat32
    ) && !(1..=64).contains(&d.bits)
    {
        godot_error!("GSNetVar: invalid wire width {}", d.bits);
        return;
    }
    let mut spec = *d;
    spec.native = true;
    let value = match d.kind {
        Kind::Bool => gs_sim_snapshot::Value::Bool(value.booleanize()),
        Kind::Uint | Kind::Int | Kind::Varint => gs_sim_snapshot::Value::Int(integer(value)),
        Kind::Float | Kind::FloatRange | Kind::Angle => {
            gs_sim_snapshot::Value::Float(number(value))
        }
        _ => match to_value(d, value) {
            Some(v) => v,
            None => return,
        },
    };
    writer.write_value(&spec, &value);
}

pub(crate) fn read_value(reader: &mut Reader, d: &Decl) -> Variant {
    if d.kind == Kind::String {
        return PackedByteArray::from(reader.read_bytes(1024))
            .get_string_from_utf8()
            .to_variant();
    }
    if !matches!(
        d.kind,
        Kind::Bool | Kind::Varint | Kind::Float | Kind::Bytes | Kind::PackedFloat32
    ) && !(1..=64).contains(&d.bits)
    {
        reader.exhausted = true;
        return Variant::nil();
    }
    let mut spec = *d;
    spec.native = true;
    reader
        .read_value(&spec)
        .map_or_else(Variant::nil, |v| to_variant(&v))
}

/// GS2DNetSync's two-component custom fields. The callable identifies the stock
/// serializer, so another game's similarly named declaration keeps its own hook.
fn planar(hook: &Callable, read: bool) -> Option<(f64, i64)> {
    let script = hook.object()?.try_cast::<godot::classes::Script>().ok()?;
    if !script
        .get_path()
        .to_string()
        .ends_with("/gs_2d_net_sync.gd")
    {
        return None;
    }
    let name = hook.method_name()?;
    if name
        == if read {
            "read_position"
        } else {
            "write_position"
        }
    {
        Some((8192., 20))
    } else if name
        == if read {
            "read_velocity"
        } else {
            "write_velocity"
        }
    {
        Some((4096., 14))
    } else {
        None
    }
}

pub(crate) fn read_decl(var: &Obj, reader: &mut Gd<GSSimNetReader>, d: &Decl) -> Variant {
    if d.kind == Kind::Custom {
        let hook = var.get("read_fn").to::<Callable>();
        if let Some((extent, bits)) = planar(&hook, true) {
            return reader
                .bind_mut()
                .cursor(|r| {
                    Vector2::new(
                        r.read_float_range(-extent, extent, bits) as f32,
                        r.read_float_range(-extent, extent, bits) as f32,
                    )
                })
                .to_variant();
        }
        if hook.is_valid() {
            return hook.call(&[reader.to_variant()]);
        }
        godot_error!("GSNetVar '{}' has no custom reader", var.get("property"));
        return Variant::nil();
    }
    reader.bind_mut().cursor(|r| read_value(r, d))
}

pub(crate) fn write_decl(var: &Obj, writer: &mut Gd<GSSimNetWriter>, d: &Decl, value: &Variant) {
    if d.kind == Kind::Custom {
        let hook = var.get("write_fn").to::<Callable>();
        if let Some((extent, bits)) = planar(&hook, false) {
            let v = value.try_to::<Vector2>().unwrap_or_default();
            let mut writer = writer.bind_mut();
            for n in [v.x, v.y] {
                writer
                    .bits
                    .write_float_range(f64::from(n), -extent, extent, bits);
            }
            return;
        }
        if hook.is_valid() {
            hook.call(&[writer.to_variant(), value.clone()]);
        } else {
            godot_error!("GSNetVar '{}' has no custom writer", var.get("property"));
        }
        return;
    }
    write_value(&mut writer.bind_mut().bits, d, value);
}

fn custom_wire(var: &Obj, d: &Decl, value: &Variant) -> Variant {
    let Ok(mut writer) = var.get("_writer_type").try_to::<Obj>() else {
        return Variant::nil();
    };
    let Ok(mut writer) = writer.call("new", &[]).try_to::<Gd<GSSimNetWriter>>() else {
        return Variant::nil();
    };
    let hooks = HOOKS.own(var);
    if hooks & 1 != 0 {
        var.clone()
            .call("write", &[writer.to_variant(), value.clone()]);
    } else {
        write_decl(var, &mut writer, d, value);
    }
    let bytes = PackedByteArray::from(writer.bind().bits.bytes.as_slice());
    let Ok(mut reader) = var.get("_reader_type").try_to::<Obj>() else {
        return Variant::nil();
    };
    let Ok(mut reader) = reader
        .call("new", &[bytes.to_variant()])
        .try_to::<Gd<GSSimNetReader>>()
    else {
        return Variant::nil();
    };
    if hooks & 2 != 0 {
        var.clone().call("read", &[reader.to_variant()])
    } else {
        read_decl(var, &mut reader, d)
    }
}

pub(crate) fn wire(var: &Obj, d: &Decl, value: &Variant) -> Variant {
    if d.kind == Kind::Custom || HOOKS.own(var) != 0 {
        return custom_wire(var, d, value);
    }
    if d.kind == Kind::Bool {
        return value.booleanize().to_variant();
    }
    if d.max > d.min && (1..=62).contains(&d.bits) {
        match d.kind {
            Kind::FloatRange => return snap(d, number(value)).to_variant(),
            Kind::Vec3Position | Kind::Vec3Velocity | Kind::Vec3Range => {
                let v = value.try_to::<Vector3>().unwrap_or_default();
                return Vector3::new(
                    snap(d, v.x as f64) as f32,
                    snap(d, v.y as f64) as f32,
                    snap(d, v.z as f64) as f32,
                )
                .to_variant();
            }
            _ => {}
        }
    }
    let mut out = Writer::new();
    write_value(&mut out, d, value);
    read_value(&mut Reader::new(&out.bytes), d)
}

fn equal(a: &Variant, b: &Variant) -> bool {
    a.get_type() == b.get_type() && a == b
}

pub(crate) fn matches(var: &Obj, d: &Decl, predicted: &Variant, received: &Variant) -> bool {
    let epsilon = number(&var.get("epsilon"));
    let slack = epsilon.max(quantum(d) * 1.5);
    match d.kind {
        Kind::Bool => predicted.booleanize() == received.booleanize(),
        Kind::Uint | Kind::Int | Kind::Varint => {
            integer(predicted).abs_diff(integer(received)) <= epsilon as u64
        }
        Kind::Float => {
            let got = number(received);
            (number(predicted) - got).abs() <= epsilon.max(1e-5 * got.abs().max(1.0))
        }
        Kind::FloatRange => {
            (number(predicted).max(d.min).min(d.max) - number(received)).abs() <= slack
        }
        Kind::Vec3Position | Kind::Vec3Velocity | Kind::Vec3Range => {
            let (Ok(a), Ok(b)) = (predicted.try_to::<Vector3>(), received.try_to::<Vector3>())
            else {
                return false;
            };
            [a.x, a.y, a.z]
                .into_iter()
                .zip([b.x, b.y, b.z])
                .all(|(x, y)| ((x as f64).max(d.min).min(d.max) - y as f64).abs() <= slack)
        }
        Kind::Angle => {
            let gap = (number(received) - number(predicted)).to_radians();
            let wrapped = gap % std::f64::consts::TAU;
            wrapped.abs().min(std::f64::consts::TAU - wrapped.abs()) <= slack.to_radians()
        }
        Kind::Direction => {
            let (Ok(a), Ok(b)) = (predicted.try_to::<Vector3>(), received.try_to::<Vector3>())
            else {
                return false;
            };
            let unit = if a.length_squared() == 0.0 {
                Vector3::ZERO
            } else {
                a.normalized()
            };
            unit.angle_to(b) as f64 <= slack * 2.0
        }
        Kind::Quaternion => {
            let (Ok(a), Ok(b)) = (
                predicted.try_to::<Quaternion>(),
                received.try_to::<Quaternion>(),
            ) else {
                return false;
            };
            a.length_squared() > 0.0 && a.normalized().angle_to(b) as f64 <= slack * 4.0
        }
        Kind::String | Kind::Bytes => equal(predicted, received),
        Kind::Custom | Kind::PackedFloat32 => {
            if d.kind == Kind::Custom
                && ["write_fn", "read_fn"]
                    .iter()
                    .any(|name| !var.get(*name).to::<Callable>().is_valid())
            {
                return false;
            }
            equal(&wire(var, d, predicted), received)
        }
    }
}

#[derive(GodotClass)]
#[class(base=Resource,init,tool)]
pub struct GSSimNetVar {}

#[godot_api]
impl GSSimNetVar {
    #[func(gd_self)]
    fn spec(this: Gd<Self>, slot: i64) -> PackedFloat64Array {
        spec_row(&this.upcast(), slot.max(0) as usize)
    }

    #[func(gd_self)]
    fn write(this: Gd<Self>, mut writer: Gd<GSSimNetWriter>, value: Variant) {
        let var = this.upcast::<Object>();
        write_decl(&var, &mut writer, &declaration(&var), &value);
    }

    #[func(gd_self)]
    fn read(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) -> Variant {
        let var = this.upcast::<Object>();
        read_decl(&var, &mut reader, &declaration(&var))
    }

    #[func(gd_self)]
    fn differs(this: Gd<Self>, old_value: Variant, new_value: Variant) -> bool {
        let epsilon = number(&this.get("epsilon"));
        if epsilon <= 0.0 || old_value.get_type() != new_value.get_type() {
            return !equal(&old_value, &new_value);
        }
        let apart = match old_value.get_type() {
            VariantType::FLOAT => (number(&old_value) - number(&new_value)).abs(),
            VariantType::VECTOR3 => old_value
                .to::<Vector3>()
                .distance_to(new_value.to::<Vector3>()) as f64,
            VariantType::VECTOR2 => old_value
                .to::<Vector2>()
                .distance_to(new_value.to::<Vector2>()) as f64,
            VariantType::INT => {
                return integer(&old_value).abs_diff(integer(&new_value)) > epsilon as u64;
            }
            _ => return !equal(&old_value, &new_value),
        };
        apart > epsilon || (apart.is_nan() && !equal(&old_value, &new_value))
    }

    #[func(gd_self)]
    fn wire_value(this: Gd<Self>, value: Variant) -> Variant {
        let var = this.upcast::<Object>();
        wire(&var, &declaration(&var), &value)
    }

    #[func(gd_self)]
    fn quantum(this: Gd<Self>) -> f64 {
        quantum(&declaration(&this.upcast()))
    }

    #[func(gd_self)]
    fn matches(this: Gd<Self>, predicted: Variant, received: Variant) -> bool {
        let var = this.upcast::<Object>();
        matches(&var, &declaration(&var), &predicted, &received)
    }

    #[func(gd_self)]
    fn _extent(this: Gd<Self>) -> f64 {
        extent(&this.upcast())
    }

    #[func(gd_self)]
    fn _position_bits(this: Gd<Self>) -> i64 {
        position_bits(&this.upcast())
    }

    #[func(gd_self)]
    fn _max_speed(this: Gd<Self>) -> f64 {
        speed(&this.upcast())
    }

    #[func(gd_self)]
    fn _velocity_bits(this: Gd<Self>) -> i64 {
        velocity_bits(&this.upcast())
    }

    #[func(gd_self)]
    fn _rotation_bits(this: Gd<Self>) -> i64 {
        rotation_bits(&this.upcast())
    }

    #[func(gd_self)]
    fn may_align(this: Gd<Self>) -> bool {
        matches!(integer(&this.get("type")), 12..=14)
    }

    #[func(gd_self)]
    fn visible_to(this: Gd<Self>, peer_id: i64, owner_peer_id: i64) -> bool {
        match integer(&this.get("audience")) {
            1 => peer_id == owner_peer_id,
            2 => peer_id != owner_peer_id,
            _ => true,
        }
    }

    #[func(gd_self)]
    fn estimated_bits(this: Gd<Self>) -> i64 {
        estimate(&declaration(&this.upcast()))
    }
}

pub(crate) fn estimate(d: &Decl) -> i64 {
    match d.kind {
        Kind::Bool => 1,
        Kind::Uint | Kind::Int | Kind::Angle | Kind::FloatRange => d.bits,
        Kind::Varint => 16,
        Kind::Float => 32,
        Kind::Vec3Position | Kind::Vec3Velocity | Kind::Vec3Range => d.bits * 3,
        Kind::Direction => d.bits * 2,
        Kind::Quaternion => d.bits * 3 + 2,
        Kind::String => 128,
        Kind::Bytes => 256,
        Kind::Custom => 64,
        Kind::PackedFloat32 => 1 + 32 * d.len,
    }
}
