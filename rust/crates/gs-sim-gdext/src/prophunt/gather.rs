//! What one tick of Prop Hunt's stand-ins reads: everybody in the game, and the map's furniture.

use crate::roster_tick::field;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_seek::Piece;
use std::collections::HashMap;

pub(super) type Obj = Gd<Object>;

/// `PhGame.PROPS`; everybody else in a seek hunts.
pub(super) const PROPS: i64 = 1;
/// `PhPlayer.EYE_HEIGHT`.
pub(super) const EYE: f32 = 1.6;
/// `GSFpsState.Mode.GROUND`.
const GROUND: i64 = 0;

pub(super) fn v3(v: Vector3) -> Vec3 {
    Vec3 {
        x: v.x,
        y: v.y,
        z: v.z,
    }
}

pub(super) fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// One value of a script dictionary, or `None` where it is missing or of another type.
pub(super) fn val<T: FromGodot>(from: &AnyDictionary, key: &str) -> Option<T> {
    from.get(&key.to_variant())?.try_to::<T>().ok()
}

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        #[allow(non_snake_case)]
        pub(super) struct Names { $(pub(super) $n: StringName),* }
        impl Default for Names {
            fn default() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names!(
    _become,
    _f,
    _goal_place,
    _hide,
    _kin_near,
    _los,
    _on_due,
    _on_flee_asked,
    _on_heard,
    _on_shout_asked,
    _pick_spot,
    _prepare,
    _seek,
    _settle,
    _state,
    _taunts,
    _tick,
    alive,
    apply_command,
    auto_after,
    buttons,
    closest,
    controller,
    current_command,
    disguise,
    entity_id,
    eye_position,
    game,
    health,
    is_bot,
    is_ready,
    layer_mask,
    map,
    marked,
    max_health,
    nav,
    path,
    phase,
    phase_elapsed,
    physics,
    pitch,
    pitch_max,
    pitch_min,
    player_id,
    players,
    prop_id,
    props,
    props_version,
    roll,
    round_number,
    sides,
    stand_height,
    state,
    style,
    taunts,
    tests_on_furniture,
    tests_on_props,
    tick_rate,
    tunables,
    watching,
    yaw,
);

/// One person or stand-in, as the tick finds them.
#[derive(Clone)]
pub(super) struct Who {
    pub(super) id: String,
    pub(super) entity: i64,
    pub(super) object: Obj,
    pub(super) controller: Obj,
    pub(super) at: Vec3,
    pub(super) velocity: Vec3,
    pub(super) eye: Vec3,
    pub(super) yaw: f64,
    pub(super) pitch: f64,
    pub(super) hull: f64,
    pub(super) health: f64,
    pub(super) max_health: f64,
    pub(super) grounded: bool,
    pub(super) alive: bool,
    pub(super) watching: bool,
    pub(super) marked: bool,
    pub(super) bot: bool,
    pub(super) hides: bool,
    /// The prop they are, or nothing.
    pub(super) kind: String,
    pub(super) disguised: bool,
    pub(super) tilted: bool,
}

/// How high somebody disguised looks from, kept until the disguise changes: its size is worked out
/// in script from the catalogue.
#[derive(Default)]
pub(super) struct Eyes(HashMap<String, (String, f64, f64, f32)>);

impl Eyes {
    fn height(
        &mut self,
        k: &Names,
        id: &str,
        kind: &str,
        lean: (f64, f64),
        who: &mut Obj,
        at: Vec3,
    ) -> f32 {
        if let Some((known, pitch, roll, height)) = self.0.get(id)
            && known == kind
            && (*pitch, *roll) == lean
        {
            return *height;
        }
        let eye = who
            .call(&k.eye_position, &[])
            .try_to::<Vector3>()
            .unwrap_or(gv(at) + Vector3::UP);
        let height = eye.y - at.y;
        self.0
            .insert(id.to_owned(), (kind.to_owned(), lean.0, lean.1, height));
        height
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

/// Everybody in `game.players`, in its order.
pub(super) fn everybody(k: &Names, game: &Obj, eyes: &mut Eyes) -> Vec<Who> {
    let (Some(players), Some(sides)) = (
        field::<AnyDictionary>(game, &k.players),
        field::<AnyDictionary>(game, &k.sides),
    ) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(players.len());
    for value in players.values_array().iter_shared() {
        if let Ok(object) = value.try_to::<Obj>()
            && let Some(who) = one(k, object, &sides, eyes)
        {
            out.push(who);
        }
    }
    out
}

fn one(k: &Names, mut object: Obj, sides: &AnyDictionary, eyes: &mut Eyes) -> Option<Who> {
    let name: StringName = field(&object, &k.player_id)?;
    let controller: Obj = field(&object, &k.controller)?;
    let state: Obj = field(&controller, &k.state)?;
    let columns: PackedFloat64Array = field(&state, &k._f)?;
    let f = columns.as_slice();
    if f.len() < 13 {
        return None;
    }
    let at = Vec3 {
        x: f[0] as f32,
        y: f[1] as f32,
        z: f[2] as f32,
    };
    let id = name.to_string();
    let mut kind = String::new();
    let (mut pitch, mut roll) = (0.0, 0.0);
    if let Some(disguise) = field::<Obj>(&object, &k.disguise) {
        kind =
            field::<StringName>(&disguise, &k.prop_id).map_or_else(String::new, |n| n.to_string());
        pitch = field(&disguise, &k.pitch).unwrap_or(0.0);
        roll = field(&disguise, &k.roll).unwrap_or(0.0);
    }
    let disguised = !kind.is_empty();
    let height = if disguised {
        eyes.height(k, &id, &kind, (pitch, roll), &mut object, at)
    } else {
        EYE
    };
    let health: Option<Obj> = field(&object, &k.health);
    let tunables: Option<Obj> = field(&controller, &k.tunables);
    Some(Who {
        entity: field(&object, &k.entity_id).unwrap_or(0),
        velocity: Vec3 {
            x: f[3] as f32,
            y: f[4] as f32,
            z: f[5] as f32,
        },
        eye: Vec3 {
            x: at.x,
            y: at.y + height,
            z: at.z,
        },
        yaw: f[12],
        pitch: field(&state, &k.pitch).unwrap_or(0.0),
        hull: tunables
            .and_then(|t| field(&t, &k.stand_height))
            .unwrap_or(1.8),
        health: health
            .as_ref()
            .and_then(|h| field(h, &k.health))
            .unwrap_or(0.0),
        max_health: health
            .as_ref()
            .and_then(|h| field(h, &k.max_health))
            .unwrap_or(0.0),
        alive: health
            .as_ref()
            .is_none_or(|h| field(h, &k.alive).unwrap_or(true)),
        grounded: f[9] as i64 == GROUND,
        watching: field(&object, &k.watching).unwrap_or(false),
        marked: field(&object, &k.marked).unwrap_or(false),
        bot: field(&object, &k.is_bot).unwrap_or(false),
        hides: sides
            .get(&name.to_variant())
            .and_then(|s| s.try_to::<i64>().ok())
            == Some(PROPS),
        tilted: disguised && (pitch.abs() > 1.0 || roll.abs() > 1.0),
        id,
        object,
        controller,
        at,
        kind,
        disguised,
    })
}

/// The map's furniture as the hunters' senses read it, and the code each kind of prop has there.
#[derive(Default)]
pub(super) struct Furniture {
    map: i64,
    version: i64,
    kin: PackedInt32Array,
    kinds: HashMap<String, i32>,
    /// The middle of every piece.
    pub(super) middles: Vec<Vec3>,
    props: Option<AnyArray>,
}

impl Furniture {
    /// Reads the furniture again if the map changed; the new pieces, or `None` when nothing did.
    pub(super) fn read(
        &mut self,
        k: &Names,
        map: &Obj,
        kin: PackedInt32Array,
    ) -> Option<Vec<Piece>> {
        let (id, version) = (
            map.instance_id().to_i64(),
            field(map, &k.props_version).unwrap_or(0),
        );
        if self.props.is_some() && id == self.map && version == self.version && kin == self.kin {
            return None;
        }
        let props: AnyArray = field(map, &k.props)?;
        self.kinds.clear();
        self.middles.clear();
        let mut pieces = Vec::with_capacity(props.len());
        for value in props.iter_shared() {
            let row = value.try_to::<AnyDictionary>().ok();
            let read = row.as_ref();
            let frame = read
                .and_then(|r| val::<Transform3D>(r, "transform"))
                .unwrap_or_default();
            let size = read
                .and_then(|r| val::<Vector3>(r, "size"))
                .unwrap_or_default();
            let name = read
                .and_then(|r| r.get(&"id".to_variant()))
                .map_or_else(String::new, |n| n.stringify().to_string());
            let next = self.kinds.len() as i32;
            let kind = *self.kinds.entry(name).or_insert(next);
            let middle = v3(frame.origin + Vector3::new(0.0, size.y * 0.5, 0.0));
            self.middles.push(middle);
            pieces.push(Piece {
                middle,
                feet: v3(frame.origin),
                kind,
                broken: read.and_then(|r| val(r, "broken")).unwrap_or(false),
            });
        }
        (self.map, self.version, self.kin, self.props) = (id, version, kin, Some(props));
        Some(pieces)
    }

    /// Which pieces are broken now.
    pub(super) fn broken(&self) -> Vec<bool> {
        let Some(props) = &self.props else {
            return Vec::new();
        };
        props
            .iter_shared()
            .map(|v| {
                v.try_to::<AnyDictionary>()
                    .ok()
                    .and_then(|r| val(&r, "broken"))
                    .unwrap_or(false)
            })
            .collect()
    }

    /// The code of a kind; one no piece has gets a code no piece has.
    pub(super) fn code(&self, kind: &str) -> i32 {
        self.kinds.get(kind).copied().unwrap_or(-1)
    }
}
