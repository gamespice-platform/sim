//! A map's toy (`GSPropBody`): where its moving part is, whether it is on, how often it was used.
//!
//! `state_transform` and `show_state` are the toy's to override; a toy that does not is read and posed here.

use std::f32::consts::{PI, TAU};

use godot::classes::Time;
use godot::prelude::*;

use super::draw::turned;
use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(Keys {
    toy,
    identity,
    is_authoritative,
    authoritative,
    body,
    on,
    count,
    net_position,
    net_rotation,
    net_on,
    net_count,
    seen = "_seen",
    driven = "_driven",
    show_on = "_show_on",
    shown_usec = "_shown_usec",
    shown_basis = "_shown_basis",
    shown_spin = "_shown_spin",
    state_transform,
    show_state,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static TOY: Stock = Stock::new(
    "gs_prop_toy.gd",
    &["state_transform", "show_state", "_measure_spin"],
);
const STATE_TRANSFORM: u32 = 1;
const SHOW_STATE: u32 = 2 | 4;

/// The same pose twice in one frame measures nothing.
const SAME_FRAME: f64 = 0.0005;
/// A gap this long says nothing about how it turns now.
const TOO_LONG: f64 = 0.5;

pub(super) fn pull(net: &mut Gd<Object>) {
    KEYS.with(|k| {
        let Some(mut toy) = held::<Node3D>(net, &k.toy).filter(|t| t.is_inside_tree()) else {
            return;
        };
        let at = if TOY.own(&toy) & STATE_TRANSFORM != 0 {
            toy.call(&k.state_transform, &[])
                .try_to::<Transform3D>()
                .unwrap_or_default()
        } else {
            held::<Node3D>(&toy, &k.body)
                .filter(|b| b.is_inside_tree())
                .map_or_else(|| toy.get_global_transform(), |b| b.get_global_transform())
        };
        write(net, &k.net_position, at.origin);
        write(
            net,
            &k.net_rotation,
            at.basis.orthonormalized().get_quaternion(),
        );
        write(net, &k.net_on, read::<bool>(&toy, &k.on));
        write(net, &k.net_count, read::<i64>(&toy, &k.count));
    });
}

/// A state has arrived: until one has, the fields are zero and would pose it at the world's origin.
pub(super) fn arrived(net: &mut Gd<Object>) {
    KEYS.with(|k| write(net, &k.seen, true));
}

pub(super) fn draw(net: &mut Gd<Object>) {
    KEYS.with(|k| {
        if !read::<bool>(net, &k.seen)
            || held::<Object>(net, &k.identity)
                .is_some_and(|i| read::<bool>(&i, &k.is_authoritative))
        {
            return;
        }
        let Some(mut toy) = held::<Object>(net, &k.toy) else {
            return;
        };
        let at = read::<Vector3>(net, &k.net_position);
        let rotation = read::<Quaternion>(net, &k.net_rotation);
        let on = read::<bool>(net, &k.net_on);
        let count = read::<i64>(net, &k.net_count);
        if TOY.own(&toy) & SHOW_STATE != 0 {
            toy.call(
                &k.show_state,
                &[
                    at.to_variant(),
                    rotation.to_variant(),
                    on.to_variant(),
                    count.to_variant(),
                ],
            );
            return;
        }
        if let Some(mut body) = held::<Node3D>(&toy, &k.body).filter(|b| b.is_inside_tree())
            && !read::<bool>(&toy, &k.authoritative)
        {
            let basis = turned(rotation);
            if read::<bool>(&toy, &k.driven) {
                measure_spin(k, &mut toy, basis);
            }
            body.set_global_transform(Transform3D::new(basis, at));
        }
        if on != read::<bool>(&toy, &k.on) {
            write(&mut toy, &k.on, on);
            toy.call(&k.show_on, &[]);
        }
        if count != read::<i64>(&toy, &k.count) {
            write(&mut toy, &k.count, count);
        }
    });
}

/// `GSPropBody._measure_spin` on the clock: a client has only the poses to tell how a roundabout turns.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn measure_spin(k: &Keys, toy: &mut Gd<Object>, basis: Basis) {
    let now = i64::try_from(Time::singleton().get_ticks_usec()).unwrap_or(i64::MAX);
    let last = read::<i64>(toy, &k.shown_usec);
    if last < 0 {
        write(toy, &k.shown_usec, now);
        write(toy, &k.shown_basis, basis);
        return;
    }
    let dt = (now - last) as f64 / 1_000_000.0;
    if dt < SAME_FRAME {
        return;
    }
    let before = read::<Basis>(toy, &k.shown_basis);
    write(toy, &k.shown_usec, now);
    write(toy, &k.shown_basis, basis);
    if dt > TOO_LONG {
        write(toy, &k.shown_spin, Vector3::ZERO);
        return;
    }
    let change = (basis * before.transposed())
        .orthonormalized()
        .get_quaternion();
    let mut angle = change.get_angle();
    let mut spin = Vector3::ZERO;
    if angle > 0.000_01 {
        if angle > PI {
            angle -= TAU;
        }
        if let Some(axis) = change.get_axis().try_normalized() {
            spin = axis * (angle / dt as f32);
        }
    }
    let shown = read::<Vector3>(toy, &k.shown_spin);
    write(toy, &k.shown_spin, shown.lerp(spin, 0.5));
}
