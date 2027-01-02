//! Client-side drop updates and the authoritative join snapshot.
use super::{Obj, drops};
use crate::runtime_nodes::GSSimWeaponDropsNode;
use crate::stock::Stock;
use godot::prelude::*;
static HOOKS: Stock = Stock::new(
    "gs_weapon_drops.gd",
    &[
        "mirror_drop",
        "mirror_settled",
        "mirror_removed",
        "mirror_ammo",
        "mirror_pushed",
        "_sync_times",
        "_take_times",
    ],
);
pub(crate) fn overridden(host: &Obj, hook: u32) -> bool {
    !HOOKS.extends(host) || HOOKS.own(host) & hook != 0
}
fn settle(host: &mut Obj, id: i64, at: Transform3D) {
    let Some((mut row, mut body)) = drops::entry(host, id) else {
        return;
    };
    body.set_freeze_enabled(true);
    body.set_global_transform(at);
    row.set("rest", true);
    if let Some(mut clock) = drops::rows(host) {
        clock.bind_mut().rested(id);
    }
    drops::bump(host, "_revision");
}
pub(crate) fn settled(host: &mut Obj, id: i64, at: Transform3D) {
    if overridden(host, 2) {
        host.call("mirror_settled", vslice![id, at]);
    } else {
        settle(host, id, at);
    }
}
fn push(host: &mut Obj, id: i64, at: Transform3D, velocity: Vector3, spin: Vector3) {
    let Some((mut row, mut body)) = drops::entry(host, id) else {
        return;
    };
    body.set_freeze_enabled(false);
    body.set_global_transform(at);
    body.set_linear_velocity(velocity);
    body.set_angular_velocity(spin);
    row.set("rest", false);
    row.set("origin", at.origin);
    row.set("last", at.origin);
    if let Some(mut clock) = drops::rows(host) {
        clock.bind_mut().pushed(id, at.origin);
    }
    drops::bump(host, "_revision");
}
fn ammo(host: &mut Obj, id: i64, state: VarDictionary) {
    if let Some((mut row, _)) = drops::entry(host, id) {
        row.set("state", &state);
        drops::bump(host, "_revision");
        drops::bump(host, "_contents_revision");
    }
}
#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(crate) fn apply(
    host: &mut Obj,
    id: i64,
    state: VarDictionary,
    at: Transform3D,
    velocity: Vector3,
    life: f64,
    rest: bool,
    team: i64,
) {
    if drops::entries(host).contains_key(id) {
        if overridden(host, 8) {
            host.call("mirror_ammo", vslice![id, state]);
        } else {
            ammo(host, id, state);
        }
        if !rest {
            if overridden(host, 16) {
                host.call("mirror_pushed", vslice![id, at, velocity, Vector3::ZERO]);
            } else {
                push(host, id, at, velocity, Vector3::ZERO);
            }
        }
        return;
    }
    super::spawn::mirrored(host, id, state, at, velocity, life, team);
    if rest {
        settled(host, id, at);
    }
}
pub(crate) fn dropped(
    host: &mut Obj,
    id: i64,
    state: VarDictionary,
    at: Transform3D,
    velocity: Vector3,
    life: f64,
    rest: bool,
) {
    if overridden(host, 1) {
        host.call("mirror_drop", vslice![id, state, at, velocity, life, rest]);
    } else {
        apply(host, id, state, at, velocity, life, rest, 0);
    }
}
pub(crate) fn removed(host: &mut Obj, id: i64) {
    if overridden(host, 4) {
        host.call("mirror_removed", vslice![id]);
    } else {
        drops::remove(host, id, -1, false);
    }
}
/// The clock's times of drop `id` written into its row.
pub(crate) fn sync_row(
    clock: &mut Gd<crate::drop_clock::GSSimDropClock>,
    id: i64,
    row: &mut VarDictionary,
) {
    let mut clock = clock.bind_mut();
    let times = clock.times_of(id);
    if times.is_empty() {
        return;
    }
    for (name, index) in [
        ("age", 0),
        ("delay", 2),
        ("still", 3),
        ("moving", 4),
        ("touched", 5),
    ] {
        row.set(name, times[index]);
    }
    if times[7] >= 0. {
        row.set("ground_in", times[7] as i64);
    }
    row.set("last", clock.last_of(id));
}
pub(crate) fn snapshot(host: &mut Obj) -> Array<VarDictionary> {
    let mut result = Array::new();
    let rows = drops::entries(host);
    let clock = drops::rows(host);
    let custom = clock.is_some() && overridden(host, 32 | 64);
    if custom {
        host.call("_sync_times", &[]);
    }
    for (key, raw) in rows.iter_shared() {
        let id = key.to::<i64>();
        let mut row = raw.to::<VarDictionary>();
        if !custom && let Some(mut clock) = clock.clone() {
            sync_row(&mut clock, id, &mut row);
        }
        let life = row.at("life").to::<f64>();
        let remaining = if life > 0. {
            (life - row.at("age").to::<f64>()).max(0.)
        } else {
            0.
        };
        // A freed body has no place to report; the rest of the drops still go out.
        let Some(body) = row
            .get("body")
            .and_then(|body| body.try_to::<Gd<Node3D>>().ok())
        else {
            continue;
        };
        result.push(&vdict!{"id"=>id,"state"=>&row.at("state"),"at"=>body.get_global_transform(),"rest"=>&row.at("rest"),"team"=>&row.at("team"),"life"=>remaining});
    }
    result
}
#[godot_api(secondary)]
impl GSSimWeaponDropsNode {
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn mirror_drop(
        this: Gd<Self>,
        drop_id: i64,
        state: VarDictionary,
        at: Transform3D,
        velocity: Vector3,
        #[opt(default = 0.0)] life: f64,
        #[opt(default = false)] rest: bool,
        #[opt(default = 0)] team: i64,
    ) {
        apply(
            &mut this.upcast(),
            drop_id,
            state,
            at,
            velocity,
            life,
            rest,
            team,
        );
    }
    #[func(gd_self)]
    fn mirror_ammo(this: Gd<Self>, drop_id: i64, state: VarDictionary) {
        ammo(&mut this.upcast(), drop_id, state);
    }
    #[func(gd_self)]
    fn mirror_pushed(
        this: Gd<Self>,
        drop_id: i64,
        at: Transform3D,
        velocity: Vector3,
        spin: Vector3,
    ) {
        push(&mut this.upcast(), drop_id, at, velocity, spin);
    }
    #[func(gd_self)]
    fn mirror_settled(this: Gd<Self>, drop_id: i64, at: Transform3D) {
        settle(&mut this.upcast(), drop_id, at);
    }
    #[func(gd_self)]
    fn mirror_removed(this: Gd<Self>, drop_id: i64) {
        drops::remove(&mut this.upcast(), drop_id, -1, false);
    }
    #[func(gd_self)]
    fn pose_of(this: Gd<Self>, drop_id: i64) -> VarDictionary {
        let Some((row, body)) = drops::entry(&this.upcast(), drop_id) else {
            return VarDictionary::new();
        };
        vdict! {"state"=>&row.at("state"),"at"=>body.get_global_transform(),"velocity"=>body.get_linear_velocity(),"rest"=>&row.at("rest")}
    }
    #[func(gd_self)]
    fn snapshot(this: Gd<Self>) -> Array<VarDictionary> {
        snapshot(&mut this.upcast())
    }
}
