//! What the stock AI brain agrees with its squad and looks up on the way: the attack slot and the other roles, the search
//! of a lost target, and cover.

use godot::prelude::*;

use super::squad::GSSimNpcAiSquad;
use super::{character, motion, npc, think};
use crate::gs_npc::director;
use crate::names::{held, names, read, write};
use crate::npc_ai_senses::v3;
use crate::stock::Stock;

pub(crate) const SUCCESS: i64 = 0;
pub(crate) const FAILURE: i64 = 1;
pub(crate) const RUNNING: i64 = 2;

pub(crate) const NOWHERE: Vector3 = director::NOWHERE;

names!(Keys {
    attack_capacity,
    attack_slot_name = "_attack_slot_name",
    attack_slot_target = "_attack_slot_target",
    blackboard,
    character,
    claim_role,
    context,
    cover_flags,
    cover_normals,
    cover_positions,
    data,
    delta,
    director,
    entries = "_entries",
    find_cover,
    holds_role,
    last_known_position,
    look_round_time,
    nav,
    now,
    npc,
    parent,
    release_role,
    search_arrive_distance,
    search_arrived = "ai.search_arrived",
    search_heading = "ai.search_heading",
    search_id = "ai.search_id",
    target_id,
});

thread_local! {
    static KEYS: Keys = Keys::default();
    static ALONE: Gd<GSSimNpcAiSquad> = GSSimNpcAiSquad::new_gd();
}

const CLAIM_ROLE: u32 = 1;
const HOLDS_ROLE: u32 = 1 << 1;
const RELEASE_ROLE: u32 = 1 << 2;
const FIND_COVER: u32 = 1 << 3;
const LAST_KNOWN: u32 = 1 << 4;
const LOOK_ROUND: u32 = 1 << 5;

static BRAIN: Stock = Stock::new(
    "gs_npc_ai_brain.gd",
    &[
        "claim_role",
        "holds_role",
        "release_role",
        "find_cover",
        "last_known_position",
        "look_round_time",
    ],
);

/// A blackboard entry that still counts, in `board` or in the ones above it.
pub(crate) fn board_get(board: &Gd<Object>, key: &StringName, now: f64) -> Option<Variant> {
    KEYS.with(|k| {
        let mut at = Some(board.clone());
        while let Some(board) = at {
            let mut entries: VarDictionary = read(&board, &k.entries);
            if let Some(entry) = entries
                .get(key)
                .and_then(|e| e.try_to::<VarDictionary>().ok())
            {
                let expires = entry
                    .get("expires_at")
                    .and_then(|v| v.try_to_relaxed::<f64>().ok())
                    .unwrap_or(0.0);
                if expires <= 0.0 || now < expires {
                    return entry.get("value");
                }
                entries.remove(key);
            }
            at = held::<Object>(&board, &k.parent);
        }
        None
    })
}

pub(crate) fn board_put(board: &Gd<Object>, key: &StringName, value: Variant, now: f64) {
    KEYS.with(|k| {
        let mut entries: VarDictionary = read(board, &k.entries);
        let mut entry = VarDictionary::new();
        entry.set("value", &value);
        entry.set("expires_at", &0.0f64.to_variant());
        entry.set("written_at", &now.to_variant());
        entries.set(key, &entry.to_variant());
    });
}

pub(crate) fn board_erase(board: &Gd<Object>, key: &StringName) {
    KEYS.with(|k| {
        read::<VarDictionary>(board, &k.entries).remove(key);
    });
}

pub(crate) fn flat(v: Vector3) -> Vector3 {
    Vector3::new(v.x, 0.0, v.z)
}

/// The NPC, while it lives.
pub(crate) fn living(b: &Gd<Object>) -> Option<Gd<Object>> {
    KEYS.with(|k| held::<Object>(b, &k.npc).filter(npc::is_alive))
}

fn target_of(k: &Keys, b: &Gd<Object>) -> Option<StringName> {
    let id: StringName = read(&held::<Object>(b, &k.npc)?, &k.target_id);
    (!id.is_empty()).then_some(id)
}

/// What is known of the target, or of whoever was noticed last: its id and place.
fn search_entry(k: &Keys, b: &Gd<Object>, now: f64) -> Option<(StringName, Vector3)> {
    let mut mind = think::mind_of(b)?;
    let mut mind = mind.bind_mut();
    let memory = &mut mind.mind.memory;
    if let Some(id) = target_of(k, b)
        && let Some(e) = memory.get_entry(&id, now)
    {
        return Some((e.id.clone(), godot_at(e.position)));
    }
    memory
        .freshest(now)
        .map(|e| (e.id.clone(), godot_at(e.position)))
}

pub(crate) fn godot_at(v: gs_sim_math::Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// `last_known_position()`: where the brain last knew its target, or [`NOWHERE`].
pub(crate) fn last_known_position(b: &Gd<Object>) -> Vector3 {
    KEYS.with(|k| {
        if BRAIN.own(b) & LAST_KNOWN != 0 {
            b.clone()
                .call(&k.last_known_position, &[])
                .try_to()
                .unwrap_or(NOWHERE)
        } else {
            last_known(k, b)
        }
    })
}

fn last_known(k: &Keys, b: &Gd<Object>) -> Vector3 {
    if held::<Object>(b, &k.context).is_none() {
        return NOWHERE;
    }
    search_entry(k, b, think::clock(b)).map_or(NOWHERE, |e| e.1)
}

/// The velocity the brain remembers of `id`.
pub(crate) fn remembered_velocity(b: &Gd<Object>, id: &StringName, now: f64) -> Vector3 {
    think::mind_of(b)
        .and_then(|mut m| {
            m.bind_mut()
                .mind
                .memory
                .get_entry(id, now)
                .map(|e| godot_at(e.velocity))
        })
        .unwrap_or(Vector3::ZERO)
}

pub(crate) fn end_search(b: &Gd<Object>) {
    KEYS.with(|k| {
        if let Some(board) = held::<Object>(b, &k.blackboard) {
            board_erase(&board, &k.search_arrived);
            board_erase(&board, &k.search_heading);
            board_erase(&board, &k.search_id);
        }
    });
}

fn look_round(k: &Keys, b: &Gd<Object>) -> f64 {
    if BRAIN.own(b) & LOOK_ROUND != 0 {
        return b
            .clone()
            .call(&k.look_round_time, &[])
            .try_to_relaxed()
            .unwrap_or(1.0);
    }
    (think::memory_time(b) * 0.4).clamp(1.0, 6.0)
}

/// Whether a remembered target is left to search for (`remembers_target`).
pub(crate) fn remembers(b: &Gd<Object>) -> bool {
    KEYS.with(|k| search_entry(k, b, think::clock(b))).is_some()
}

/// `last_known_position`.
pub(crate) fn last_seen(b: &Gd<Object>) -> Vector3 {
    KEYS.with(|k| last_known(k, b))
}

/// `search_last_known`: a behaviour result.
pub(crate) fn search_for(b: &Gd<Object>, ctx: &Gd<Object>, speed: f64, spacing: f64) -> i64 {
    KEYS.with(|k| search(k, b, ctx, speed, spacing))
}

/// `claim_attack_slot` at the brain's own capacity.
pub(crate) fn claim_attack_slot(b: &Gd<Object>) -> bool {
    KEYS.with(|k| {
        let capacity: i64 = read(b, &k.attack_capacity);
        if BRAIN.own(b) & CLAIM_ROLE != 0 {
            let with = ["attack".to_variant(), capacity.to_variant()];
            return b.clone().call(&k.claim_role, &with).booleanize();
        }
        claim_role(k, b, "attack", capacity)
    })
}

/// `claim_role(role, capacity)`, an override included.
pub(crate) fn claim_role_of(b: &Gd<Object>, role: &str, capacity: i64) -> bool {
    KEYS.with(|k| {
        if BRAIN.own(b) & CLAIM_ROLE != 0 {
            let with = [StringName::from(role).to_variant(), capacity.to_variant()];
            return b.clone().call(&k.claim_role, &with).booleanize();
        }
        claim_role(k, b, role, capacity)
    })
}

/// `take_cover(ctx, speed)` from whatever is last known of the threat.
pub(crate) fn cover(b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> i64 {
    KEYS.with(|k| take_cover(k, b, ctx, speed, NOWHERE))
}

/// Walks to where the target should be by now, looks round there, then lets it go.
fn search(k: &Keys, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64, spacing: f64) -> i64 {
    let (Some(npc), Some(board), Some(mut mind)) = (
        living(b),
        held::<Object>(b, &k.blackboard),
        think::mind_of(b),
    ) else {
        return FAILURE;
    };
    let now: f64 = read(ctx, &k.now);
    let Some((id, _)) = search_entry(k, b, think::clock(b)) else {
        end_search(b);
        return FAILURE;
    };
    let was =
        board_get(&board, &k.search_id, now).and_then(|v| v.try_to_relaxed::<StringName>().ok());
    if was.as_ref() != Some(&id) {
        end_search(b);
        board_put(&board, &k.search_id, id.to_variant(), now);
    }
    let here = npc::position(&npc);
    let arrived =
        board_get(&board, &k.search_arrived, now).and_then(|v| v.try_to_relaxed::<f64>().ok());
    let Some(arrived) = arrived else {
        let lead = think::tactics(b);
        let goal = {
            let mut mind = mind.bind_mut();
            let memory = &mut mind.mind.memory;
            let entry = memory.get_entry(&id, now).cloned();
            entry.map_or(here, |e| godot_at(memory.predict_entry(&e, now, lead)))
        };
        if motion::flat_length(goal - here) > read::<f64>(b, &k.search_arrive_distance) {
            motion::steer_with_spacing(b, goal, speed, read(ctx, &k.delta), spacing);
            return RUNNING;
        }
        let facing = npc::facing(&npc);
        board_put(&board, &k.search_arrived, now.to_variant(), now);
        board_put(
            &board,
            &k.search_heading,
            f64::from(facing.z.atan2(facing.x)).to_variant(),
            now,
        );
        look_about(k, b, &board, now, 0.0);
        return RUNNING;
    };
    let looked = now - arrived;
    if looked >= look_round(k, b) {
        mind.bind_mut().mind.memory.forget(&id);
        end_search(b);
        motion::halt(b);
        return SUCCESS;
    }
    look_about(k, b, &board, now, looked);
    RUNNING
}

fn look_about(k: &Keys, b: &Gd<Object>, board: &Gd<Object>, now: f64, looked: f64) {
    motion::halt(b);
    let heading = board_get(board, &k.search_heading, now)
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(0.0);
    let glance = held::<Object>(b, &k.character).map_or(0.0, |c| character::glance_offset(&c, now));
    let angle = heading + (looked * 2.2).sin() * 1.2 + glance;
    motion::face(b, Vector3::new(angle.sin() as f32, 0.0, angle.cos() as f32));
}

/// `role:target`; the attack slot's name is kept on the brain, as it is asked for every thought.
fn role_slot(k: &Keys, b: &Gd<Object>, role: &str, target: &StringName) -> StringName {
    if role != "attack" {
        return StringName::from(&format!("{role}:{target}"));
    }
    if read::<StringName>(b, &k.attack_slot_target) == *target {
        return read(b, &k.attack_slot_name);
    }
    let name = StringName::from(&format!("attack:{target}"));
    let mut me = b.clone();
    write(&mut me, &k.attack_slot_target, target.clone());
    write(&mut me, &k.attack_slot_name, name.clone());
    name
}

fn native_squad(b: &Gd<Object>) -> Option<(Gd<Object>, Gd<GSSimNpcAiSquad>)> {
    let squad = think::squad(b)?;
    let native = think::squad_native(&squad)?;
    Some((squad, native))
}

fn claim_role(k: &Keys, b: &Gd<Object>, role: &str, capacity: i64) -> bool {
    let Some(target) = target_of(k, b) else {
        return false;
    };
    let Some((squad, mut native)) = native_squad(b) else {
        return true;
    };
    let slot = role_slot(k, b, role, &target);
    let me = Some(b.clone());
    let config = if role == "attack" {
        think::tokens(&squad)
    } else {
        None
    };
    let Some(config) = config else {
        return native.bind_mut().claim(slot, me, capacity);
    };
    let now = motion::world_now(b);
    let mut native = native.bind_mut();
    let had = native.holds(slot.clone(), me.clone());
    if !had && native.holder_count(slot.clone()) >= capacity {
        return false;
    }
    if !native.take_token(config.clone(), me.clone(), target, now) {
        if had {
            native.release(slot, me);
        }
        return false;
    }
    if !native.claim(slot, me.clone(), capacity) {
        native.release_token(config, me, StringName::from("claim"), now);
        return false;
    }
    true
}

fn holds_role(k: &Keys, b: &Gd<Object>, role: &str) -> bool {
    let Some(target) = target_of(k, b) else {
        return false;
    };
    let Some((_, mut native)) = native_squad(b) else {
        return true;
    };
    let slot = role_slot(k, b, role, &target);
    native.bind_mut().holds(slot, Some(b.clone()))
}

/// The ids of those who hold the attack slot on the brain's target.
pub(crate) fn attackers(b: &Gd<Object>) -> Vec<i64> {
    KEYS.with(|k| {
        let (Some(target), Some((_, mut native))) = (target_of(k, b), native_squad(b)) else {
            return Vec::new();
        };
        let slot = role_slot(k, b, "attack", &target);
        let ids = native.bind_mut().holder_ids(slot);
        ids.iter_shared()
            .filter_map(|v| v.try_to_relaxed().ok())
            .collect()
    })
}

/// The living members of the brain's squad.
pub(crate) fn members(b: &Gd<Object>) -> Vec<Gd<Object>> {
    let Some((_, mut native)) = native_squad(b) else {
        return Vec::new();
    };
    let all = native.bind_mut().members();
    all.iter_shared().filter(|m| living(m).is_some()).collect()
}

pub(crate) fn holds_attack_slot(b: &Gd<Object>) -> bool {
    KEYS.with(|k| {
        if BRAIN.own(b) & HOLDS_ROLE != 0 {
            return b
                .clone()
                .call(&k.holds_role, &["attack".to_variant()])
                .booleanize();
        }
        holds_role(k, b, "attack")
    })
}

/// The target is gone: every role on it is given back.
pub(crate) fn release_roles_on(b: &Gd<Object>, target: &StringName) {
    if target.is_empty() {
        return;
    }
    let Some((squad, mut native)) = native_squad(b) else {
        return;
    };
    let me = Some(b.clone());
    let now = motion::world_now(b);
    if let Some(config) = think::tokens(&squad) {
        native
            .bind_mut()
            .release_token(config, me.clone(), StringName::from("kill"), now);
    }
    native
        .bind_mut()
        .release_suffixed(GString::from(&format!(":{target}")), me);
}

fn find_cover(k: &Keys, b: &Gd<Object>, threat: Vector3, max_distance: f64) -> Vector3 {
    let Some(npc) = held::<Object>(b, &k.npc) else {
        return NOWHERE;
    };
    let data = held::<Object>(b, &k.director)
        .and_then(|d| held::<Object>(&d, &k.nav))
        .and_then(|n| held::<Object>(&n, &k.data));
    let Some(data) = data else { return NOWHERE };
    let spots: PackedVector3Array = read(&data, &k.cover_positions);
    if spots.is_empty() {
        return NOWHERE;
    }
    let normals: PackedVector3Array = read(&data, &k.cover_normals);
    let flags: PackedInt32Array = read(&data, &k.cover_flags);
    let here = npc::position(&npc);
    let found = match native_squad(b) {
        Some((_, mut native)) => native.bind_mut().find_cover(
            spots.clone(),
            normals,
            flags,
            here,
            threat,
            max_distance,
            Some(b.clone()),
        ),
        None => ALONE.with(|a| {
            a.clone().bind_mut().find_cover(
                spots.clone(),
                normals,
                flags,
                here,
                threat,
                max_distance,
                None,
            )
        }),
    };
    usize::try_from(found)
        .ok()
        .and_then(|i| spots.get(i))
        .unwrap_or(NOWHERE)
}

fn take_cover(k: &Keys, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64, threat: Vector3) -> i64 {
    let Some(npc) = living(b) else { return FAILURE };
    let own = BRAIN.own(b);
    let from = if threat.x.is_finite() {
        threat
    } else if own & LAST_KNOWN != 0 {
        b.clone()
            .call(&k.last_known_position, &[])
            .try_to()
            .unwrap_or(NOWHERE)
    } else {
        last_known(k, b)
    };
    if !from.x.is_finite() {
        return FAILURE;
    }
    let spot = if own & FIND_COVER != 0 {
        b.clone()
            .call(&k.find_cover, &[from.to_variant()])
            .try_to()
            .unwrap_or(NOWHERE)
    } else {
        find_cover(k, b, from, 15.0)
    };
    if !spot.x.is_finite() {
        return FAILURE;
    }
    let here = npc::position(&npc);
    if motion::flat_length(spot - here) <= 0.75 {
        motion::halt(b);
        motion::face(b, from - here);
        return SUCCESS;
    }
    motion::steer_toward(b, spot, speed, read(ctx, &k.delta));
    RUNNING
}

/// The roles, the search and the cover of `GSNpcAiBrain`. Each takes the brain first and is the stock behaviour, so an
/// override's `super` lands here.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiTactics {}

#[godot_api]
impl GSSimNpcAiTactics {
    #[func]
    fn search(&self, brain: Gd<Object>, ctx: Gd<Object>, speed: f64, spacing: f64) -> i64 {
        crate::calls::hit("GSSimNpcAiTactics.search");
        KEYS.with(|k| search(k, &brain, &ctx, speed, spacing))
    }

    #[func]
    fn end_search(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimNpcAiTactics.end_search");
        end_search(&brain);
    }

    #[func]
    fn last_known_position(&self, brain: Gd<Object>) -> Vector3 {
        crate::calls::hit("GSSimNpcAiTactics.last_known_position");
        KEYS.with(|k| last_known(k, &brain))
    }

    #[func]
    fn forget_target(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimNpcAiTactics.forget_target");
        KEYS.with(|k| {
            let now = think::clock(&brain);
            if let Some((id, _)) = search_entry(k, &brain, now)
                && let Some(mut mind) = think::mind_of(&brain)
            {
                mind.bind_mut().mind.memory.forget(&id);
            }
        });
        end_search(&brain);
    }

    /// A brain that overrides `claim_role` is asked by the attack slot too.
    #[func]
    fn claim_attack(&self, brain: Gd<Object>, capacity: i64) -> bool {
        crate::calls::hit("GSSimNpcAiTactics.claim_attack");
        KEYS.with(|k| {
            if BRAIN.own(&brain) & CLAIM_ROLE != 0 {
                return brain
                    .clone()
                    .call(
                        &k.claim_role,
                        &["attack".to_variant(), capacity.to_variant()],
                    )
                    .booleanize();
            }
            claim_role(k, &brain, "attack", capacity)
        })
    }

    #[func]
    fn claim_role(&self, brain: Gd<Object>, role: GString, capacity: i64) -> bool {
        crate::calls::hit("GSSimNpcAiTactics.claim_role");
        KEYS.with(|k| claim_role(k, &brain, &role.to_string(), capacity))
    }

    #[func]
    fn holds_attack(&self, brain: Gd<Object>) -> bool {
        crate::calls::hit("GSSimNpcAiTactics.holds_attack");
        holds_attack_slot(&brain)
    }

    #[func]
    fn holds_role(&self, brain: Gd<Object>, role: GString) -> bool {
        crate::calls::hit("GSSimNpcAiTactics.holds_role");
        KEYS.with(|k| holds_role(k, &brain, &role.to_string()))
    }

    #[func]
    fn release_attack(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimNpcAiTactics.release_attack");
        KEYS.with(|k| {
            if BRAIN.own(&brain) & RELEASE_ROLE != 0 {
                brain
                    .clone()
                    .call(&k.release_role, &["attack".to_variant()]);
            } else {
                release_role(&brain, "attack");
            }
        });
    }

    #[func]
    fn release_role(&self, brain: Gd<Object>, role: GString) {
        crate::calls::hit("GSSimNpcAiTactics.release_role");
        release_role(&brain, &role.to_string());
    }

    #[func]
    fn release_roles_on(&self, brain: Gd<Object>, target: StringName) {
        crate::calls::hit("GSSimNpcAiTactics.release_roles_on");
        release_roles_on(&brain, &target);
    }

    #[func]
    fn find_cover(&self, brain: Gd<Object>, threat: Vector3, max_distance: f64) -> Vector3 {
        crate::calls::hit("GSSimNpcAiTactics.find_cover");
        KEYS.with(|k| find_cover(k, &brain, threat, max_distance))
    }

    #[func]
    fn take_cover(&self, brain: Gd<Object>, ctx: Gd<Object>, speed: f64, threat: Vector3) -> i64 {
        crate::calls::hit("GSSimNpcAiTactics.take_cover");
        KEYS.with(|k| take_cover(k, &brain, &ctx, speed, threat))
    }
}

fn release_role(b: &Gd<Object>, role: &str) {
    if let Some((_, mut native)) = native_squad(b) {
        native
            .bind_mut()
            .release_prefixed(GString::from(&format!("{role}:")), Some(b.clone()));
    }
}

/// The memory hears who hurt the brain, and from where.
pub(crate) fn remember_hurt(
    b: &Gd<Object>,
    by: &StringName,
    at: Vector3,
    amount: f64,
    now: f64,
) -> bool {
    let Some(mut mind) = think::mind_of(b) else {
        return false;
    };
    mind.bind_mut().mind.memory.hurt_by(by, v3(at), amount, now);
    true
}
