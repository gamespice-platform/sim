//! The kill view's rows of the players the batch cannot read (mirrors, lent cameras, a state a script wrote): the walk
//! and the twelve aux floats (fc_kill_pov.gd's slot layout).
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::Engine;
use godot::prelude::*;

use super::{alive, as_object, float, int, object};

const SIZE: usize = 12;
const WEAPON: usize = 0;
const ADS: usize = 1;
const FIRE_SEQ: usize = 2;
const FIRE_KIND: usize = 3;
const MAG: usize = 4;
const RESERVE: usize = 5;
const SPREAD: usize = 6;
const HITS: usize = 7;
const KICK_PITCH: usize = 8;
const KICK_YAW: usize = 9;
const FLAGS: usize = 10;
const SPEED: usize = 11;
const GROUNDED: f32 = 1.0;
const CROUCHED: f32 = 2.0;
const SIGNED: f32 = 4.0;
const DEFAULT_FOV: f64 = 83.6;

/// Fatal Contact's kill view rows. `kill_pov` is the fc_kill_pov.gd script.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcKillviewRows {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFcKillviewRows {
    #[func]
    fn kick(&self, outcome: Gd<Object>, mut marks: Gd<Object>) {
        if let Ok(recoil) = outcome.get("recoil").try_to::<Vector2>()
            && recoil.is_finite()
        {
            let signed = if outcome.get("recoil_signed").booleanize() {
                1.0
            } else {
                0.0
            };
            marks.set(
                "kick",
                &Vector3::new(recoil.x, recoil.y, signed).to_variant(),
            );
            bump(&mut marks);
        }
    }

    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn hit(
        &self,
        attacker: i64,
        _victim: i64,
        _amount: f64,
        _point: Vector3,
        _head: bool,
        _lethal: bool,
        mut game: Gd<Object>,
        mut pov: Gd<Object>,
    ) {
        if let Some(player) = super::who::player_of(&mut game, attacker)
            && let Some(mut marks) = marks(&mut pov, &player, "marks_of")
        {
            let hits = int(&marks.get("hits")) + 1;
            marks.set("hits", &hits.to_variant());
            bump(&mut marks);
        }
    }

    #[func]
    fn watch_hits(&self, mut game: Gd<Object>, pov: Gd<Object>) {
        if !game.has_meta("kill_pov_hits") {
            game.set_meta("kill_pov_hits", &true.to_variant());
            let callback = self.to_gd().callable("hit").bindv(&varray![&game, &pov]);
            game.connect("hit_confirmed", &callback);
        }
    }

    #[func]
    fn watch_recoil(mut pov: Gd<Object>, rig: Gd<Object>) -> Option<Gd<Object>> {
        marks(&mut pov, &rig, "watch_recoil")
    }

    #[func]
    fn tick_aux(
        mut pov: Gd<Object>,
        p: Option<Gd<Object>>,
        size: i64,
        fresh: bool,
    ) -> PackedFloat32Array {
        if p.is_none() || size != SIZE as i64 {
            let mut aux = aux_of(&mut pov, p);
            aux.resize(size.max(0) as usize);
            return aux;
        };
        cached(&mut pov, p.unwrap(), fresh)
    }

    /// The aux floats of `p`; all zero when there is nobody.
    #[func]
    fn aux(&self, kill_pov: Gd<Object>, p: Variant) -> PackedFloat32Array {
        crate::calls::hit("GSSimFcKillviewRows.aux");
        let mut kill_pov = kill_pov;
        aux_of(&mut kill_pov, as_object(&p))
    }

    /// One row for every player of `players` whose turn this is and, when `due_only`, whose newest sample is old
    /// enough. `server.eye_transform` stays the game's to override.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record(
        &self,
        mut server: Gd<Object>,
        mut kill_pov: Gd<Object>,
        players: Variant,
        turns: i64,
        turn: i64,
        due_only: bool,
        mut ring: Gd<Object>,
        time: f64,
        cursor: Vector2,
    ) {
        crate::calls::hit("GSSimFcKillviewRows.record");
        static SERVER: crate::stock::Stock =
            crate::stock::Stock::new("fc_killview_server.gd", &["eye_transform"]);
        static RING: crate::stock::Stock =
            crate::stock::Stock::new("gs_killview_ring.gd", &["is_due", "record"]);
        let own = !SERVER.extends(&server) || SERVER.own(&server) != 0;
        let hooks = if RING.extends(&ring) {
            RING.own(&ring)
        } else {
            u32::MAX
        };
        let sample = object(&ring, "_eyes")
            .and_then(|s| s.try_cast::<crate::killview::GSSimKillViewEyes>().ok());
        let newest = ring
            .get("_newest")
            .try_to::<VarDictionary>()
            .unwrap_or_default();
        let hz = object(&ring, "rules").map_or(0.0, |rules| float(&rules.get("record_hz")));
        let Ok(players) = players.try_to::<godot::builtin::AnyArray>() else {
            return;
        };
        for value in players.iter_shared() {
            let Some(p) = as_object(&value) else {
                continue;
            };
            let id = int(&p.get("player_id"));
            if turns > 1 && id.rem_euclid(turns) != turn {
                continue;
            }
            if !alive(&p)
                || object(&p, "controller")
                    .and_then(|c| object(&c, "state"))
                    .is_none()
            {
                continue;
            }
            if due_only {
                let due = if hooks & 1 != 0 {
                    ring.call("is_due", vslice![id, time]).booleanize()
                } else {
                    newest
                        .get(id)
                        .is_none_or(|last| time - float(&last) >= 1.0 / hz - 0.0001)
                };
                if !due {
                    continue;
                }
            }
            let eye = if own {
                server.call("eye_transform", vslice![p]).to::<Transform3D>()
            } else {
                super::side_bits::GSSimFcSideBits {}
                    .eye_transform(p.clone(), super::who::eye_height())
            };
            let fov = fov_of(&mut kill_pov, &p);
            // Kept for the killcam's body recording, which reads the same tick.
            let aux = cached(&mut kill_pov, p, true);
            if hooks & 2 == 0
                && let Some(sample) = &sample
                && let Ok(held) = ring.clone().try_cast::<RefCounted>()
            {
                sample
                    .bind()
                    .sample(held, id.to_variant(), time, eye, fov, cursor, aux);
            } else {
                ring.call("record", vslice![id, time, eye, fov, cursor, aux]);
            }
        }
    }
}

/// Drops the readings kept for an earlier physics frame.
fn roll(kill_pov: &mut Gd<Object>) {
    let frame = Engine::singleton().get_physics_frames() as i64;
    if int(&kill_pov.get("_tick_frame")) != frame {
        kill_pov.set("_tick_frame", &frame.to_variant());
        kill_pov.get("_tick_aux").call("clear", &[]);
    }
}

/// The [code]Marks[/code] meta of a player or a rig, made by `maker` (the script's own) the first time.
fn bump(marks: &mut Gd<Object>) {
    let rev = int(&marks.get("rev")) + 1;
    marks.set("rev", &rev.to_variant());
}

pub(crate) fn cached(pov: &mut Gd<Object>, player: Gd<Object>, fresh: bool) -> PackedFloat32Array {
    roll(pov);
    let key = player.instance_id().to_i64();
    let mut cache = pov.get("_tick_aux").to::<VarDictionary>();
    if !fresh && let Some(value) = cache.get(key) {
        return value.to();
    }
    let aux = aux_of(pov, Some(player));
    cache.set(key, &aux);
    aux
}

pub(super) fn marks(kill_pov: &mut Gd<Object>, of: &Gd<Object>, maker: &str) -> Option<Gd<Object>> {
    if of.has_meta("kill_pov_marks") {
        return as_object(&of.get_meta("kill_pov_marks"));
    }
    let script = kill_pov.clone().try_cast::<godot::classes::Script>().ok()?;
    let mut class = crate::stock::script_constant(&script, "Marks")?
        .try_to::<Gd<Object>>()
        .ok()?;
    let marks = as_object(&class.call("new", &[]))?;
    let mut of = of.clone();
    of.set_meta("kill_pov_marks", &marks.to_variant());
    if maker == "watch_recoil" && of.has_signal("used") {
        let listener = if let Ok(rows) = kill_pov.get("_rows").try_to::<Gd<GSSimFcKillviewRows>>() {
            rows
        } else {
            let rows = GSSimFcKillviewRows::new_gd();
            kill_pov.set("_rows", &rows.to_variant());
            rows
        };
        let callback = listener.callable("kick").bindv(&varray![&marks]);
        of.connect("used", &callback);
    }
    Some(marks)
}

fn fov_of(kill_pov: &mut Gd<Object>, p: &Gd<Object>) -> f64 {
    let own = marks(kill_pov, p, "marks_of").map_or(0.0, |m| float(&m.get("fov")));
    if own > 0.0 {
        return own;
    }
    if !p.get("camera").is_nil() {
        let base = float(&p.get("_base_fov"));
        if base > 0.0 {
            return base;
        }
    }
    DEFAULT_FOV
}

fn aux_of(kill_pov: &mut Gd<Object>, p: Option<Gd<Object>>) -> PackedFloat32Array {
    let mut aux = [0.0_f32; SIZE];
    let Some(p) = p else {
        return PackedFloat32Array::from(&aux[..]);
    };
    aux[HITS] = marks(kill_pov, &p, "marks_of").map_or(0, |m| int(&m.get("hits")) % 4096) as f32;
    // Only an FC player has the rest.
    let Ok(mirrored) = p.get("mirrored").try_to::<bool>() else {
        return PackedFloat32Array::from(&aux[..]);
    };
    let mut id = if mirrored {
        p.get("mirror_weapon").to_string()
    } else {
        String::new()
    };
    if let Some(arsenal) = object(&p, "arsenal")
        && let Some(slot) = as_object(&crate::held_slot::current(&arsenal))
        && let Some(def) = object(&slot, "def")
    {
        id = def.get("id").to_string();
        aux[MAG] = if int(&def.get("magazine")) > 0 {
            float(&slot.get("magazine")) as f32
        } else {
            0.0
        };
        let ammo = def.get("ammo_type");
        aux[RESERVE] = if ammo.to_string().is_empty() {
            0.0
        } else {
            crate::held_slot::reserve(&arsenal, &ammo).unwrap_or(0) as f32
        };
        aux[SPREAD] = crate::script_answers::spread_degrees(&p) as f32;
    }
    if !id.is_empty() {
        aux[WEAPON] = (GString::from(id.as_str()).hash_u32() & 0x00FF_FFFF) as f32;
    }
    aux[ADS] = if p.get("aim_held").booleanize() {
        1.0
    } else {
        0.0
    };
    let weapons = object(&p, "weapons");
    if mirrored {
        aux[FIRE_SEQ] = (int(&p.get("mirror_fire_seq")) % 4096) as f32;
        aux[FIRE_KIND] = float(&p.get("mirror_fire_kind")) as f32;
    } else if let Some(rig) = &weapons {
        aux[FIRE_SEQ] = (int(&rig.get("fire_seq")) % 4096) as f32;
        aux[FIRE_KIND] = float(&rig.get("fire_kind")) as f32;
        let kick = marks(kill_pov, rig, "watch_recoil")
            .and_then(|m| m.get("kick").try_to::<Vector3>().ok())
            .unwrap_or(Vector3::ZERO);
        aux[KICK_PITCH] = kick.x;
        aux[KICK_YAW] = kick.y;
        aux[FLAGS] = if kick.z > 0.0 { SIGNED } else { 0.0 };
    }
    if let Some(state) = object(&p, "controller").and_then(|c| object(&c, "state")) {
        let at = crate::script_answers::stance(&state);
        if at.grounded {
            aux[FLAGS] += GROUNDED;
        }
        if at.crouched {
            aux[FLAGS] += CROUCHED;
        }
        aux[SPEED] = at.speed as f32;
    }
    PackedFloat32Array::from(&aux[..])
}
