//! A falling floor (`ScPlatformNet`): a lean, a sink and a state, into and out of `platforms.decks[index]`.
//!
//! A changed state swaps the collider and the body; the lean and sink between them move every frame. `ScPlatforms.adopt` answers with the same code.

use godot::prelude::*;

use super::number;
use crate::names::{held, names, read, read_array, write};
use crate::stock::Stock;

names!(Keys {
    platforms,
    index,
    decks,
    identity,
    is_authoritative,
    net_lean_x,
    net_lean_y,
    net_sink,
    net_state,
    lean,
    sink,
    state,
    previous_normal,
    previous_sink,
    normal = "_normal",
    normal_lean = "_normal_lean",
    body,
    centre,
    adopt,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static FIELD: Stock = Stock::new("sc_platforms_physics.gd", &["adopt", "deck_at"]);

fn deck(k: &Keys, platforms: &Gd<Object>, index: i64) -> Option<Gd<Object>> {
    read_array(platforms, &k.decks)
        .get(usize::try_from(index).ok()?)?
        .try_to()
        .ok()
}

/// In the ranges the wire has.
pub(super) fn pull(net: &mut Gd<Object>) {
    KEYS.with(|k| {
        let Some(deck) = held::<Object>(net, &k.platforms)
            .and_then(|field| deck(k, &field, read(net, &k.index)))
        else {
            return;
        };
        let lean = read::<Vector2>(&deck, &k.lean);
        write(net, &k.net_lean_x, f64::from(lean.x).clamp(-0.5, 0.5));
        write(net, &k.net_lean_y, f64::from(lean.y).clamp(-0.5, 0.5));
        write(net, &k.net_sink, number(&deck, &k.sink).clamp(-64.0, 4.0));
        write(net, &k.net_state, read::<i64>(&deck, &k.state));
    });
}

#[allow(clippy::cast_possible_truncation)] // a Vector2 holds f32
pub(super) fn draw(net: &mut Gd<Object>) {
    KEYS.with(|k| {
        let index = read::<i64>(net, &k.index);
        if index < 0
            || held::<Object>(net, &k.identity)
                .is_some_and(|i| read::<bool>(&i, &k.is_authoritative))
        {
            return;
        }
        let Some(mut platforms) = held::<Object>(net, &k.platforms) else {
            return;
        };
        let lean = Vector2::new(
            number(net, &k.net_lean_x) as f32,
            number(net, &k.net_lean_y) as f32,
        );
        let sink = number(net, &k.net_sink);
        let state = read::<i64>(net, &k.net_state);
        if FIELD.own(&platforms) == 0 {
            adopt(&mut platforms, index, lean, sink, state);
            return;
        }
        platforms.call(
            &k.adopt,
            &[
                index.to_variant(),
                lean.to_variant(),
                sink.to_variant(),
                state.to_variant(),
            ],
        );
    });
}

/// What `ScPlatforms.adopt` does: the state first, since it can take the body away, then the pose.
pub(crate) fn adopt(
    platforms: &mut Gd<Object>,
    index: i64,
    lean: Vector2,
    sink: f64,
    state: i64,
) {
    KEYS.with(|k| {
        let Some(mut deck) = deck(k, platforms, index) else {
            return;
        };
        if read::<i64>(&deck, &k.state) != state {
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
                feature = "crowd"
            ))]
            crate::smash::impacts::transition(platforms, &mut deck, state);
        }
        pose(k, &mut deck, lean, sink);
    });
}

/// Which way up a deck leaning this much is.
fn normal(lean: Vector2) -> Vector3 {
    Vector3::new(lean.x.sin(), 1.0, lean.y.sin()).normalized()
}

#[allow(clippy::cast_possible_truncation)]
fn pose(k: &Keys, deck: &mut Gd<Object>, lean: Vector2, sink: f64) {
    let up = normal(lean);
    let before = normal(read(deck, &k.lean));
    let height = number(deck, &k.sink);
    write(deck, &k.previous_normal, before);
    write(deck, &k.previous_sink, height);
    write(deck, &k.lean, lean);
    write(deck, &k.normal, up);
    write(deck, &k.normal_lean, lean);
    write(deck, &k.sink, sink);
    let Some(mut body) = held::<Node3D>(deck, &k.body).filter(|b| b.is_inside_tree()) else {
        return;
    };
    let across = Vector3::UP.cross(up);
    let basis = across
        .try_normalized()
        .filter(|_| across.length() > 0.0001)
        .map_or(Basis::IDENTITY, |axis| {
            Basis::from_axis_angle(axis, Vector3::UP.angle_to(up))
        });
    let centre = read::<Vector3>(deck, &k.centre);
    body.set_global_transform(Transform3D::new(
        basis,
        centre + Vector3::new(0.0, sink as f32, 0.0),
    ));
}
