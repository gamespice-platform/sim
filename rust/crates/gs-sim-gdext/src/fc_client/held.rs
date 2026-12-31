//! `GSSimFcHeld`: the guns players' bodies hold in Fatal Contact, and the end of their present: what each gun is told, the
//! shots waiting to be drawn, the respawn and mend checks. The game's script is called only for a change: a new gun or
//! fitting, a hook of the gun model, a mend, a beacon.

pub(crate) mod sprites;
use crate::fired_queue::GSSimFiredQueue;
use crate::gs_weapon::aw_view;
use crate::stock::Stock;
static BODY: Stock = Stock::new(
    "fc_player_body.gd",
    &[
        "_equip_held",
        "_fit_held",
        "_held_code_new",
        "held_equip_allowed",
    ],
);
static HANDS: Stock = Stock::new("aw_view_model.gd", &["inspect_fraction"]);
static POSE: Stock = Stock::new("aw_weapon_pose.gd", &["inspect_fraction"]);
static RIG: Stock = Stock::new("aw_weapon_rig.gd", &["view_model"]);

#[cfg(feature = "motor")]
fn late(player: &Script, mask: u32) -> Option<Gd<crate::fc_tick::late::GSSimFcLate>> {
    if BODY.extends(player) && BODY.own(player) & mask == 0 {
        player.get("_port_body").try_to().ok()
    } else {
        None
    }
}

fn equip_allowed(player: &Script, k: &Names) -> bool {
    if !BODY.extends(player) || BODY.own(player) & 8 != 0 {
        return ask(player, &k.held_equip_allowed, &[]).unwrap_or(false);
    }
    let Some(mut script) = player.get_script() else {
        return false;
    };
    let limit = script.get("held_equips_per_frame").to::<i64>();
    if limit <= 0 {
        return true;
    }
    let frame = Engine::singleton().get_process_frames() as i64;
    let used = if frame != script.get("_held_equip_frame").to::<i64>() {
        script.set("_held_equip_frame", &frame.to_variant());
        0
    } else {
        script.get("_held_equips_used").to::<i64>()
    };
    if used >= limit {
        return false;
    }
    script.set("_held_equips_used", &(used + 1).to_variant());
    true
}

fn equip(player: &mut Script, id: &StringName, remote: bool, k: &Names) {
    #[cfg(feature = "motor")]
    if let Some(mut port) = late(player, 1) {
        port.bind_mut()
            .equip_held(player.clone(), id.clone(), remote);
        return;
    }
    player.call(&k._equip_held, &vslice![id, remote]);
}

use crate::names::names;
use crate::remote_render::GSSimRemoteRender;
use crate::roster_tick::{field, put};
use godot::classes::{Camera3D, Engine, Node3D, Time};
use godot::prelude::*;
use gs_sim_present::render::{HeldIn, HeldSlot, uses_between};
use std::collections::VecDeque;
use std::rc::Rc;

names!(Names {
    // The body.
    held, replaying_gun, mirrored, mirror_weapon, mirror_fire_seq, mirror_fire_kind, mirror_switching, mirror_reloading,
    mirror_charge, mirror_aiming, mirror_fitted, weapons, arsenal, health, alive, aim_held, figure, body_mesh, beyond_figure, _riding,
    _fell, _held_sprite, held_equip_allowed, _equip_held, _fit_held, _held_fitted, set_ticking,
    show_weapon, _shown_id, _shown_style, style, attachment, make, sprite_class = "FcSpriteWeapon", script,
    _held_thin, _held_native, _held_told, _held_told_state, _held_told_charge, _held_told_id, _seen_fire_seq, _held_hooks,
    _fore_gun, _fore_own, _fore_found, _fore_figure, _fore_node, _held_code_slot, _held_code_def, _held_code_cat,
    _held_code, _held_code_new,
    // Its gun model, weapons, arsenal and figure.
    _id, _weapon, hide_while_switching, on_switching, on_reloading, fire_seq,
    fire_kind, id, view_model, inspect_fraction, def, attachments,
    state, _mesh, set_support_node, sprites,
    // The end of its present.
    position, _crest_level, _crest, _respawn_hidden, respawn_at, _respawn_since_ms, _hold_for_respawn, beacon,
    beacon_marker, _new_beacon, local_view, global_position, advance, beacon_pulsed, queue_free, camera,
    replay_on_screen, _severed, _broken, _mend_body, _down_seen_dead, _down_at_ms, protected_view,
    protection_bubble, _new_bubble, sync,
});

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::default());
    /// The process frame the last spawn bubble was made on.
    static BUBBLE_FRAME: std::cell::Cell<u64> = const { std::cell::Cell::new(u64::MAX) };
}

/// The hooks a gun model has (`_held_hooks` of the game's fc_player_held_gate.gd).
const RELOADING: i64 = 1;
const AIMING: i64 = 2;
const CHARGE: i64 = 4;
/// A respawned body is held back until it is drawn this near its spawn point, for at most this long.
const RESPAWN_REACH: f64 = 1.5;
const RESPAWN_WAIT_MS: i64 = 3000;
/// A fallen body whose death this client never saw is mended after this long.
const DOWN_GRACE_MS: i64 = 1500;

type Script = Gd<Object>;

/// `FcSpriteWeapon.Mode.HELD`.
const HELD_SPRITE: i64 = 1;

/// One remote body's gun this frame, waiting for the gate.
struct Queued {
    body: Script,
    id: StringName,
    kind: i64,
    alive: bool,
    watched: bool,
    input: HeldIn,
}

/// One body's shots not drawn yet.
struct Shot {
    body: Script,
    kind: i64,
    rounds: i64,
    frame: i64,
}

/// What the gun of a body is and does this frame.
struct Gun {
    id: StringName,
    seq: i64,
    kind: i64,
    switching: bool,
    reloading: bool,
}

/// See the module text.
#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimFcHeld {
    render: Option<Gd<GSSimRemoteRender>>,
    fired: Option<Gd<GSSimFiredQueue>>,
    icons: Option<Script>,
    dead: StringName,
    retell: i64,
    wrap: i64,
    queue: Vec<Queued>,
    shots: VecDeque<Shot>,
    /// Remote guns wait for [method apply_queued].
    open: bool,
    /// Shots wait for [method flush_shots].
    later: bool,
    frame: i64,
}

fn ask<T: FromGodot>(of: &Script, name: &StringName, args: &[Variant]) -> Option<T> {
    of.clone().call(name, args).try_to().ok()
}

fn yes(of: &Script, name: &StringName) -> bool {
    field(of, name).unwrap_or(false)
}

fn whole(of: &Script, name: &StringName) -> i64 {
    field(of, name).unwrap_or(0)
}

/// Whether a member holds something: an object still alive, a non-empty list, a set flag.
fn holds(of: &Script, name: &StringName) -> bool {
    of.get(name).booleanize()
}

fn alive(player: &Script, k: &Names) -> bool {
    field::<Script>(player, &k.health).is_some_and(|h| yes(&h, &k.alive))
}

fn now_ms() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}

/// Shows or hides a node, written only on a change.
fn show(node: &mut Gd<Node3D>, on: bool) {
    if node.is_visible() != on {
        node.set_visible(on);
    }
}

#[godot_api]
impl GSSimFcHeld {
    /// The bodies' gate, the shot queue, the weapon icon style (its `sprites`), the figure's dead state, how many frames a
    /// remote gun may go untold, and the wrap of the shot counter.
    #[func]
    fn setup(
        &mut self,
        render: Option<Gd<GSSimRemoteRender>>,
        fired: Option<Gd<GSSimFiredQueue>>,
        icons: Option<Gd<Object>>,
        dead: StringName,
        retell: i64,
        wrap: i64,
    ) {
        crate::calls::hit("GSSimFcHeld.setup");
        self.render = render;
        self.fired = fired;
        self.icons = icons;
        self.dead = dead;
        self.retell = retell;
        self.wrap = wrap;
    }

    /// One body's held gun this frame. `remote`: a body this client only draws.
    #[func(gd_self)]
    fn present(this: Gd<Self>, player: Gd<Object>, remote: bool) {
        crate::calls::hit("GSSimFcHeld.present");
        present(&this, player, remote);
    }

    /// The gate's memory of one body goes back to its script members.
    #[func]
    pub(crate) fn replay_gun(&self, mut player: Gd<Object>, id: StringName) {
        let k = NAMES.with(Rc::clone);
        let Some(mut held) = field::<Script>(&player, &k.held) else {
            return;
        };
        let other = crate::fc_client::figure::stock::equipped(&held) != id.to_variant();
        if !yes(&player, &k.replaying_gun) {
            if yes(&player, &k._held_native) {
                self.back(player.clone());
            }
            put(&mut player, &k.replaying_gun, true);
            tell(&player, &id, 8, 0.0);
        }
        if other
            && (field::<Script>(&player, &k.camera).is_some()
                || id.is_empty()
                || equip_allowed(&player, &k))
        {
            put(&mut player, &k._held_fitted, -1i64);
            let table = player
                .get_script()
                .and_then(|s| s.get_script_constant_map().get("AwWeaponArtTable"))
                .and_then(|v| v.try_to::<Script>().ok());
            let art = table.and_then(|mut t| {
                let rows = t
                    .get("_table")
                    .try_to::<VarDictionary>()
                    .ok()
                    .filter(|a| !a.is_empty() && !t.get("_built_pending").booleanize())
                    .or_else(|| t.call("table", &[]).try_to().ok())?;
                rows.get(&id)?.try_to::<Script>().ok()
            });
            if art.is_some() {
                crate::gs_weapon::aw_build::equip(&mut held, art);
            } else {
                held.call("clear", &[]);
            }
            let on = !yes(&player, &k._held_thin);
            if let Ok(mut node) = held.clone().try_cast::<Node3D>() {
                #[cfg(feature = "world_hold")]
                crate::aw_world_ticks::set_ticking(&mut node, on);
                #[cfg(not(feature = "world_hold"))]
                node.call("set_ticking", &vslice![on]);
            } else {
                held.call("set_ticking", &vslice![on]);
            }
        }
        let current = if yes(&player, &k.mirrored) {
            field::<StringName>(&player, &k.mirror_weapon).unwrap_or_default()
        } else {
            field::<Script>(&player, &k.arsenal)
                .and_then(|a| crate::held_slot::current_def(&a).try_to::<Script>().ok())
                .map_or_else(StringName::new, |d| d.get("id").to::<StringName>())
        };
        if id == current {
            fitting(&player, &id);
        }
        fore_end(&player, false);
        put(&mut held, &k.visible, !self.icons_on(&k));
    }

    #[func]
    pub(crate) fn replay_gun_over(&self, mut player: Gd<Object>) {
        let k = NAMES.with(Rc::clone);
        if !yes(&player, &k.replaying_gun) {
            return;
        }
        put(&mut player, &k.replaying_gun, false);
        let Some(mut held) = field::<Script>(&player, &k.held) else {
            return;
        };
        put(&mut player, &k._held_told_id, StringName::new());
        let weapons = field::<Script>(&player, &k.weapons);
        let seq = if yes(&player, &k.mirrored) || weapons.is_none() {
            whole(&player, &k.mirror_fire_seq)
        } else {
            whole(&weapons.unwrap(), &k.fire_seq) % 4096
        };
        put(&mut player, &k._seen_fire_seq, seq);
        put(
            &mut held,
            &k.visible,
            field::<Script>(&player, &k.health).is_some() && self.shows(&player),
        );
    }

    #[func]
    fn take_back(&self, player: Gd<Object>) {
        crate::calls::hit("GSSimFcHeld.take_back");
        self.back(player);
    }

    /// Tells a body's gun its state now, whatever it was told before.
    #[func(gd_self)]
    fn tell_now(_this: Gd<Self>, player: Gd<Object>, id: StringName, state: i64, charge: f64) {
        crate::calls::hit("GSSimFcHeld.tell_now");
        tell(&player, &id, state, charge);
    }

    /// A gun not told this frame is still hidden when its state says so.
    #[func(gd_self)]
    fn untold_now(_this: Gd<Self>, player: Gd<Object>, state: i64) {
        crate::calls::hit("GSSimFcHeld.untold_now");
        untold(&player, state);
    }

    /// Whether the held gun may be drawn: a live, standing body drawn near enough, whose own skin is drawn.
    #[func]
    pub(crate) fn may_show(&self, player: Gd<Object>) -> bool {
        crate::calls::hit("GSSimFcHeld.may_show");
        self.shows(&player)
    }

    /// Hangs the attachments a body's gun carries now, when they are not the ones on it.
    #[func(gd_self)]
    fn fit(_this: Gd<Self>, player: Gd<Object>, id: StringName) {
        crate::calls::hit("GSSimFcHeld.fit");
        fitting(&player, &id);
    }

    /// Gives a body's figure the fore-end of its gun for the support hand; none while reloading.
    #[func(gd_self)]
    fn follow_fore_end(_this: Gd<Self>, player: Gd<Object>, reloading: bool) {
        crate::calls::hit("GSSimFcHeld.follow_fore_end");
        fore_end(&player, reloading);
    }

    /// `rounds` new shots of a body: drawn now, or at [method flush_shots] after [method open_shots].
    #[func(gd_self)]
    fn fire(this: Gd<Self>, player: Gd<Object>, rounds: i64, kind: i64) {
        crate::calls::hit("GSSimFcHeld.fire");
        fire(&this, &player, rounds, kind);
    }

    /// From here to [method flush_shots] shots wait.
    #[func]
    pub(crate) fn open_shots(&mut self) {
        crate::calls::hit("GSSimFcHeld.open_shots");
        self.later = true;
    }

    /// Draws the waiting shots, oldest first, until `budget_usec` is spent (0 = all); one that waited `max_wait` frames is
    /// drawn regardless.
    #[func(gd_self)]
    pub(crate) fn flush_shots(mut this: Gd<Self>, budget_usec: i64, max_wait: i64) {
        crate::calls::hit("GSSimFcHeld.flush_shots");
        {
            let mut me = this.bind_mut();
            me.later = false;
            me.frame += 1;
        }
        flush(&this, budget_usec, max_wait);
    }

    /// How many shots still wait.
    #[func]
    pub(crate) fn waiting(&self) -> i64 {
        crate::calls::hit("GSSimFcHeld.waiting");
        self.shots.len() as i64
    }

    /// The end of one body's present: crest, respawn, beacon, mend, bubble.
    #[func(gd_self)]
    fn present_tail(_this: Gd<Self>, player: Gd<Object>, delta: f64, drawn: Gd<Object>) {
        crate::calls::hit("GSSimFcHeld.present_tail");
        tail(&player, delta, &drawn);
    }

    /// A body went beyond, or came back within, the range a figure is drawn at.
    #[func]
    fn set_beyond(&self, player: Gd<Object>, far: bool) {
        crate::calls::hit("GSSimFcHeld.set_beyond");
        self.beyond(&player, far);
    }

    /// A thinned body's gun stops its own per-frame work.
    #[func(gd_self)]
    fn set_thin(_this: Gd<Self>, player: Gd<Object>, thin: bool) {
        crate::calls::hit("GSSimFcHeld.set_thin");
        thinned(&player, thin);
    }
}

impl GSSimFcHeld {
    /// Weapons are drawn as flat icons, not models.
    fn icons_on(&self, k: &Names) -> bool {
        self.icons.as_ref().is_some_and(|i| yes(i, &k.sprites))
    }

    fn shows(&self, player: &Script) -> bool {
        let k = NAMES.with(Rc::clone);
        // A rider's hands are on the controls, on the mounted gun or in the lap; their own gun cannot fire.
        let riding = field::<StringName>(player, &k._riding).is_some_and(|r| !r.is_empty());
        if riding
            || !alive(player, &k)
            || yes(player, &k._fell)
            || yes(player, &k.beyond_figure)
            || self.icons_on(&k)
        {
            return false;
        }
        if field::<Gd<Node3D>>(player, &k.body_mesh).is_some_and(|m| !m.is_visible()) {
            return false;
        }
        let Some(figure) = field::<Script>(player, &k.figure) else {
            return true;
        };
        // A respawned body still in its death pose (the figure keeps it while in the air) lays its hand on the floor.
        if field::<StringName>(&figure, &k.state).is_some_and(|s| s == self.dead) {
            return false;
        }
        field::<Gd<Node3D>>(&figure, &k._mesh).is_none_or(|skin| skin.is_visible())
    }

    fn back(&self, mut player: Script) {
        let k = NAMES.with(Rc::clone);
        put(&mut player, &k._held_native, false);
        let Some(render) = &self.render else { return };
        let id = player.instance_id().to_i64();
        let slot = render
            .bind()
            .held
            .slot(id)
            .map(|s| (s.told, s.state, s.charge, s.seen));
        if let Some((told, state, charge, seen)) = slot {
            put(&mut player, &k._held_told, told);
            put(&mut player, &k._held_told_state, state);
            put(&mut player, &k._held_told_charge, charge);
            put(&mut player, &k._seen_fire_seq, seen);
        }
    }

    /// What [method open_batch] does.
    pub(crate) fn begin(&mut self) {
        self.open = self.render.is_some();
    }

    pub(crate) fn beyond(&self, player: &Script, far: bool) {
        let k = NAMES.with(Rc::clone);
        if yes(player, &k.beyond_figure) == far {
            return;
        }
        put(&mut player.clone(), &k.beyond_figure, far);
        if let Some(mut held) = field::<Gd<Node3D>>(player, &k.held) {
            show(&mut held, self.shows(player));
        }
        if far && let Some(mut sprite) = field::<Gd<Node3D>>(player, &k._held_sprite) {
            show(&mut sprite, false);
        }
        if let Some(mut crest) = field::<Gd<Node3D>>(player, &k._crest) {
            show(&mut crest, !far);
        }
        if far && let Some(mut bubble) = field::<Script>(player, &k.protection_bubble) {
            sync_bubble(&mut bubble, false);
        }
    }
}

pub(crate) fn thinned(player: &Script, thin: bool) {
    let k = NAMES.with(Rc::clone);
    let Some(mut gun) = field::<Script>(player, &k.held) else {
        return;
    };
    if yes(player, &k._held_thin) == thin {
        return;
    }
    let mut player = player.clone();
    put(&mut player, &k._held_thin, thin);
    // A stopped gun still builds a model put off by the frame's build budget or on its way with a late addon group.
    #[cfg(feature = "world_hold")]
    if let Ok(mut model) = gun.clone().try_cast::<Node3D>() {
        crate::aw_world_ticks::set_ticking(&mut model, !thin);
        return;
    }
    gun.call(&k.set_ticking, &[(!thin).to_variant()]);
}

/// The weapon a body's gun shows: what the snapshot said, or what its own rig carries.
fn gun_of(player: &Script, wrap: i64, k: &Names) -> Gun {
    if !yes(player, &k.mirrored)
        && let Some(weapons) = field::<Script>(player, &k.weapons)
        && let Some(arsenal) = field::<Script>(player, &k.arsenal)
    {
        let def: Option<Script> = crate::held_slot::current_def(&arsenal).try_to().ok();
        return Gun {
            id: def.and_then(|d| field(&d, &k.id)).unwrap_or_default(),
            seq: whole(&weapons, &k.fire_seq) % wrap.max(1),
            kind: whole(&weapons, &k.fire_kind),
            switching: crate::held_slot::is_switching(&arsenal),
            reloading: crate::held_slot::is_reloading(&arsenal),
        };
    }
    Gun {
        id: field(player, &k.mirror_weapon).unwrap_or_default(),
        seq: whole(player, &k.mirror_fire_seq),
        kind: whole(player, &k.mirror_fire_kind),
        switching: yes(player, &k.mirror_switching),
        reloading: yes(player, &k.mirror_reloading),
    }
}

/// The optional flat held sprite (`cl_weapon_sprites 1`), on the hand the model hangs from. The sprite's own script is
/// called only for another gun or sprite style.
fn sprite(player: &mut Script, set: Option<&Script>, on: bool, id: &StringName, k: &Names) {
    let had = field::<Gd<Node3D>>(player, &k._held_sprite);
    if !on {
        if let Some(mut had) = had {
            had.queue_free();
            player.set(&k._held_sprite, &Variant::nil());
        }
        return;
    }
    let mut drawn = match had {
        Some(had) => had,
        None => {
            let hand = [StringName::from("right_hand").to_variant()];
            let Some(mut hand) = ask::<Gd<Node3D>>(player, &k.attachment, &hand) else {
                return;
            };
            let Some(class) = field::<Script>(player, &k.script)
                .and_then(|script| field::<Script>(&script, &k.sprite_class))
            else {
                return;
            };
            let Some(made) = sprites::create(&class, HELD_SPRITE) else {
                return;
            };
            put(player, &k._held_sprite, made.clone());
            hand.add_child(&made);
            made
        }
    };
    let node = drawn.clone().upcast::<Object>();
    let style = set.map(|set| set.get(&k.style)).unwrap_or_default();
    if field::<StringName>(&node, &k._shown_id).as_ref() != Some(id)
        || node.get(&k._shown_style) != style
    {
        sprites::choose(&mut drawn.clone().upcast(), set, id);
    }
    if drawn.is_visible() && (!alive(player, k) || yes(player, &k.beyond_figure)) {
        drawn.set_visible(false);
    }
}

pub(crate) fn present(this: &Gd<GSSimFcHeld>, mut player: Script, remote: bool) {
    let k = NAMES.with(Rc::clone);
    let Some(mut held) = field::<Gd<Node3D>>(&player, &k.held) else {
        return;
    };
    if yes(&player, &k.replaying_gun) {
        return;
    }
    let (shown, icons, retell, wrap, queues) = {
        let me = this.bind();
        let queues = remote && me.open;
        (
            me.shows(&player),
            me.icons_on(&k),
            me.retell,
            me.wrap,
            queues,
        )
    };
    let gun = gun_of(&player, wrap, &k);
    show(&mut held, shown);
    if icons || holds(&player, &k._held_sprite) {
        let set = this.bind().icons.clone();
        sprite(&mut player, set.as_ref(), icons, &gun.id, &k);
    }
    let model = held.clone().upcast::<Object>();
    let mut equipped: StringName = field(&model, &k._id).unwrap_or_default();
    // A remote body over this frame's budget keeps its old gun and tries again next frame.
    if gun.id != equipped && (!remote || gun.id.is_empty() || equip_allowed(&player, &k)) {
        equip(&mut player, &gun.id, remote, &k);
        equipped = field(&model, &k._id).unwrap_or_default();
    }
    fitting(&player, &gun.id);
    fore_end(&player, gun.reloading);

    let mirrored = yes(&player, &k.mirrored);
    let charge = if mirrored {
        field(&player, &k.mirror_charge).unwrap_or(0.0)
    } else {
        0.0
    };
    let alive = alive(&player, &k);
    let state = i64::from(gun.switching)
        | i64::from(gun.reloading && alive) << 1
        | i64::from(
            alive
                && yes(
                    &player,
                    if mirrored {
                        &k.mirror_aiming
                    } else {
                        &k.aim_held
                    },
                ),
        ) << 2
        | i64::from(shown) << 3;
    let same = equipped == gun.id
        && field::<StringName>(&player, &k._held_told_id).is_some_and(|told| told == gun.id);
    let input = HeldIn {
        remote: true,
        state,
        charge,
        same,
        seq: gun.seq,
    };
    if queues {
        seed(this, &mut player, &k);
        let watched = !mirrored && holds(&player, &k.weapons);
        this.clone().bind_mut().queue.push(Queued {
            body: player,
            id: gun.id,
            kind: gun.kind,
            alive,
            watched,
            input,
        });
        return;
    }
    if yes(&player, &k._held_native) {
        this.bind().back(player.clone());
    }
    let told = whole(&player, &k._held_told) + 1;
    if remote
        && told < retell
        && same
        && state == whole(&player, &k._held_told_state)
        && charge == field(&player, &k._held_told_charge).unwrap_or(0.0)
    {
        put(&mut player, &k._held_told, told);
        untold(&player, state);
    } else {
        put(&mut player, &k._held_told, 0_i64);
        put(&mut player, &k._held_told_state, state);
        put(&mut player, &k._held_told_charge, charge);
        tell(&player, &gun.id, state, charge);
    }
    inspect(&player, alive);
    let fired = uses_between(whole(&player, &k._seen_fire_seq), gun.seq, wrap);
    put(&mut player, &k._seen_fire_seq, gun.seq);
    fire(this, &player, fired, gun.kind);
}

/// A body's first queued frame starts the gate from what its script members say it was told.
fn seed(this: &Gd<GSSimFcHeld>, player: &mut Script, k: &Names) {
    if yes(player, &k._held_native) {
        return;
    }
    let slot = HeldSlot {
        told: whole(player, &k._held_told),
        state: whole(player, &k._held_told_state),
        charge: field(player, &k._held_told_charge).unwrap_or(0.0),
        seen: whole(player, &k._seen_fire_seq),
    };
    let render = this.bind().render.clone();
    if let Some(mut render) = render {
        let id = player.instance_id().to_i64();
        render.bind_mut().held.seed(id, slot);
        put(player, &k._held_native, true);
    }
}

pub(crate) fn apply_queued(this: &Gd<GSSimFcHeld>) {
    let (queue, render, retell, wrap) = {
        let mut me = this.clone();
        let mut me = me.bind_mut();
        me.open = false;
        let queue = std::mem::take(&mut me.queue);
        (queue, me.render.clone(), me.retell, me.wrap)
    };
    let Some(mut render) = render else { return };
    if queue.is_empty() {
        return;
    }
    let ids: Vec<i64> = queue
        .iter()
        .map(|q| q.body.instance_id_unchecked().to_i64())
        .collect();
    let (inputs, rest): (Vec<HeldIn>, Vec<_>) = queue
        .into_iter()
        .map(|q| (q.input, (q.body, q.id, q.kind, q.alive, q.watched)))
        .unzip();
    let mut due = Vec::new();
    render
        .bind_mut()
        .held
        .step_due(&ids, &inputs, |i| rest[i].4, retell, wrap, &mut due);
    let k = NAMES.with(Rc::clone);
    for pair in due.as_chunks::<2>().0 {
        let at = pair[0] as usize;
        let (body, id, kind, alive, _) = &rest[at];
        // A hook of an earlier body may have freed this one.
        if !body.is_instance_valid() || field::<Script>(body, &k.held).is_none() {
            continue;
        }
        if pair[1] & 1 != 0 {
            tell(body, id, inputs[at].state, inputs[at].charge);
        } else {
            untold(body, inputs[at].state);
        }
        inspect(body, *alive);
        fire(this, body, pair[1] >> 1, *kind);
    }
}

pub(crate) fn tell(player: &Script, id: &StringName, state: i64, charge: f64) {
    let k = NAMES.with(Rc::clone);
    put(&mut player.clone(), &k._held_told_id, id.clone());
    let Some(mut held) = field::<Gd<Node3D>>(player, &k.held) else {
        return;
    };
    let mut model = held.clone().upcast::<Object>();
    #[cfg(feature = "world_hold")]
    let switch = !aw_view::world_owns(&model, aw_view::SWITCH);
    #[cfg(not(feature = "world_hold"))]
    let switch = false;
    #[cfg(feature = "world_hold")]
    if switch {
        aw_view::switching(&mut model, state & 1 != 0)
    }
    if !switch {
        held.call(&k.on_switching, &[(state & 1 != 0).to_variant()]);
    }
    // on_switching sets the model's own visible (hide_while_switching): it may hide the gun, never show one this hides.
    if state & 8 == 0 {
        show(&mut held, false);
    }
    let hooks = whole(player, &k._held_hooks);
    if hooks & RELOADING != 0 {
        #[cfg(feature = "world_hold")]
        let stock = !aw_view::world_owns(&model, aw_view::WORLD_RELOAD);
        #[cfg(not(feature = "world_hold"))]
        let stock = false;
        #[cfg(feature = "world_hold")]
        if stock {
            aw_view::reloading(&mut model, state & 2 != 0)
        }
        if !stock {
            held.call(&k.on_reloading, &[(state & 2 != 0).to_variant()]);
        }
    }
    if hooks & AIMING != 0 {
        aw_view::world_aiming(&mut model, state & 4 != 0);
    }
    if hooks & CHARGE != 0 {
        aw_view::world_charge(&mut model, charge);
    }
}

fn untold(player: &Script, state: i64) {
    let k = NAMES.with(Rc::clone);
    let Some(mut held) = field::<Gd<Node3D>>(player, &k.held) else {
        return;
    };
    let model = held.clone().upcast::<Object>();
    if state & 8 == 0 || (state & 1 != 0 && yes(&model, &k.hide_while_switching)) {
        show(&mut held, false);
    }
}

/// The hands' inspect turn, given to the gun of a body this client drives.
fn inspect(player: &Script, alive: bool) {
    let k = NAMES.with(Rc::clone);
    if !alive || yes(player, &k.mirrored) {
        return;
    }
    let hands = field::<Script>(player, &k.weapons).and_then(|w| {
        if RIG.extends(&w) && RIG.own(&w) == 0 {
            w.get("_view").try_to().ok()
        } else {
            ask::<Script>(&w, &k.view_model, &[])
        }
    });
    if let Some(mut hands) = hands
        && let Some(mut held) = field::<Script>(player, &k.held)
    {
        let turn = if HANDS.extends(&hands)
            && HANDS.own(&hands) == 0
            && let Ok(mut pose) = hands.get("_pose").try_to::<Script>()
        {
            if POSE.extends(&pose) && POSE.own(&pose) == 0 {
                pose.get("_inspect").to()
            } else {
                pose.call(&k.inspect_fraction, &[]).to()
            }
        } else {
            hands.call(&k.inspect_fraction, &[]).to()
        };
        aw_view::inspect(&mut held, turn);
    }
}

fn fitting(player: &Script, id: &StringName) {
    let k = NAMES.with(Rc::clone);
    let code = if yes(player, &k.mirrored) {
        whole(player, &k.mirror_fitted)
    } else {
        carried_code(player, &k)
    };
    let on = field::<Script>(player, &k.held).and_then(|h| field::<StringName>(&h, &k._id));
    if on.as_ref() == Some(id) && code != whole(player, &k._held_fitted) {
        #[cfg(feature = "motor")]
        if let Some(mut port) = late(player, 2) {
            port.bind_mut().fit_held(player.clone(), id.clone(), code);
            return;
        }
        player.clone().call(&k._fit_held, &vslice![id, code]);
    }
}

/// The attachment code of the slot in a driven body's hands, worked out by the game when slot, weapon or fittings change.
fn carried_code(player: &Script, k: &Names) -> i64 {
    let Some(arsenal) = field::<Script>(player, &k.arsenal) else {
        return 0;
    };
    let slot = crate::held_slot::current(&arsenal);
    let def = match slot.try_to::<Script>() {
        Ok(s) => s.get(&k.def),
        Err(_) => Variant::nil(),
    };
    let fitted = arsenal.get(&k.attachments);
    if slot != player.get(&k._held_code_slot)
        || def != player.get(&k._held_code_def)
        || fitted != player.get(&k._held_code_cat)
    {
        let mut player = player.clone();
        player.set(&k._held_code_slot, &slot);
        player.set(&k._held_code_def, &def);
        player.set(&k._held_code_cat, &fitted);
        #[cfg(feature = "motor")]
        if let Some(mut port) = late(&player, 4) {
            return port.bind_mut().held_code(player.clone());
        }
        return ask(&player, &k._held_code_new, &[]).unwrap_or(0);
    }
    whole(player, &k._held_code)
}

fn fore_end(player: &Script, reloading: bool) {
    let k = NAMES.with(Rc::clone);
    let (Some(mut figure), Some(held)) = (
        field::<Script>(player, &k.figure),
        field::<Script>(player, &k.held),
    ) else {
        return;
    };
    let mut player = player.clone();
    let gun: StringName = field(&held, &k._id).unwrap_or_default();
    // A freed node does not convert, so a fore-end that went away reads as none.
    let mut own: Option<Gd<Node3D>> = field(&player, &k._fore_own);
    let gone = own.is_none() && yes(&player, &k._fore_found);
    if gone || field::<StringName>(&player, &k._fore_gun).is_none_or(|g| g != gun) {
        put(&mut player, &k._fore_gun, gun);
        own = field::<Gd<Node3D>>(&held, &k._weapon)
            .and_then(|m| m.find_child_ex("fore_end").owned(false).done())
            .and_then(|n| n.try_cast::<Node3D>().ok());
        put(&mut player, &k._fore_found, own.is_some());
        put(&mut player, &k._fore_own, own.clone());
    }
    // Not while reloading: the hand leaves the fore-end for the well and the belt.
    let node = if reloading { None } else { own };
    let told = player.get(&k._fore_node);
    let same_node = match &node {
        Some(n) => told
            .try_to::<Gd<Node3D>>()
            .is_ok_and(|t| t.instance_id() == n.instance_id()),
        None => told.is_nil(),
    };
    let same_figure = field::<Script>(&player, &k._fore_figure)
        .is_some_and(|f| f.instance_id() == figure.instance_id());
    if same_node && same_figure {
        return;
    }
    put(&mut player, &k._fore_figure, figure.clone());
    put(&mut player, &k._fore_node, node.clone());
    if figure.has_method(&k.set_support_node) {
        figure.call(&k.set_support_node, &[node.to_variant()]);
    }
}

fn fire(this: &Gd<GSSimFcHeld>, player: &Script, rounds: i64, kind: i64) {
    if rounds <= 0 || !NAMES.with(|k| alive(player, k)) {
        return;
    }
    let later = {
        let mut me = this.clone();
        let mut me = me.bind_mut();
        let frame = me.frame;
        me.shots.push_back(Shot {
            body: player.clone(),
            kind,
            rounds,
            frame,
        });
        me.later
    };
    if !later {
        flush(this, 0, 0);
    }
}

/// No borrow is held while a shot is drawn: a gun's hook may fire another.
fn flush(this: &Gd<GSSimFcHeld>, budget_usec: i64, max_wait: i64) {
    let mut me = this.clone();
    let time = Time::singleton();
    let started = time.get_ticks_usec();
    let count = me.bind().shots.len();
    for i in 0..count {
        let spent = (time.get_ticks_usec() - started) as i64;
        let (shot, fired) = {
            let mut me = me.bind_mut();
            let Some(first) = me.shots.front() else {
                return;
            };
            let may_wait = max_wait <= 0 || me.frame - first.frame < max_wait;
            if budget_usec > 0 && i > 0 && spent >= budget_usec && may_wait {
                return;
            }
            (me.shots.pop_front(), me.fired.clone())
        };
        if let (Some(shot), Some(fired)) = (shot, fired)
            && shot.body.is_instance_valid()
        {
            GSSimFiredQueue::draw(&fired, shot.body, shot.kind, shot.rounds);
        }
    }
}

/// The end of a body's present. Almost every body has none of these, so each is asked for by a field read.
pub(crate) fn tail(player: &Script, delta: f64, drawn: &Script) {
    let k = NAMES.with(Rc::clone);
    let mut player = player.clone();
    if yes(&player, &k._crest_level)
        && let Some(crest) = field::<Gd<Node3D>>(&player, &k._crest)
        && crest.is_visible()
    {
        level_crest(&player, crest);
    }
    let at: Vector3 = field(drawn, &k.position).unwrap_or(Vector3::ZERO);
    let hidden = respawn_waiting(&mut player, at, &k);
    if hidden != yes(&player, &k._respawn_hidden) {
        put(&mut player, &k._respawn_hidden, hidden);
    }
    if hidden && field::<Gd<Node3D>>(&player, &k.body_mesh).is_some_and(|m| m.is_visible()) {
        static RESPAWN: Stock = Stock::new("fc_player_body.gd", &["_hold_for_respawn"]);
        if RESPAWN.own(&player) != 0 {
            player.call(&k._hold_for_respawn, &[]);
        } else {
            for key in [&k.body_mesh, &k.held] {
                if let Some(mut mesh) = field::<Gd<Node3D>>(&player, key) {
                    show(&mut mesh, false);
                }
            }
            put(&mut player, &k._fell, true);
            put(&mut player, &k._down_seen_dead, true);
        }
    }
    if holds(&player, &k.beacon) || holds(&player, &k.beacon_marker) {
        beacon(&mut player, hidden, delta, at, &k);
    }
    mend(&mut player, hidden, &k);
    // After the mend: the bubble is drawn only round a body that is showing.
    if holds(&player, &k.protected_view) || holds(&player, &k.protection_bubble) {
        bubble(&mut player, hidden, at, &k);
    }
}

/// The ring and column over a marked player, only while alive, at the drawn position; `beacon_pulsed` on each ping.
fn beacon(player: &mut Script, hidden: bool, delta: f64, at: Vector3, k: &Names) {
    let marker = field::<Script>(player, &k.beacon_marker);
    if !yes(player, &k.beacon) || !alive(player, k) || hidden {
        if let Some(mut marker) = marker {
            marker.call(&k.queue_free, &[]);
            player.set(&k.beacon_marker, &Variant::nil());
        }
        return;
    }
    if marker.is_none() {
        player.call(&k._new_beacon, &[]);
    }
    let Some(mut marker) = field::<Script>(player, &k.beacon_marker) else {
        return;
    };
    let local = field::<Script>(player, &k.camera).is_some();
    put(&mut marker, &k.local_view, local);
    put(&mut marker, &k.global_position, at);
    #[cfg(any(
        feature = "playlot",
        feature = "airdrift",
        feature = "buses",
        feature = "deathrun",
        feature = "witches",
        feature = "survivors"
    ))]
    let pinged = marker
        .clone()
        .try_cast::<Node3D>()
        .is_ok_and(|mut marker| crate::player_present::beacon::advance(&mut marker, delta));
    #[cfg(not(any(
        feature = "playlot",
        feature = "airdrift",
        feature = "buses",
        feature = "deathrun",
        feature = "witches",
        feature = "survivors"
    )))]
    let pinged = marker.call(&k.advance, &[delta.to_variant()]).booleanize();
    if pinged {
        player.emit_signal(&k.beacon_pulsed, &[at.to_variant()]);
    }
}

fn sync_bubble(bubble: &mut Script, on: bool) {
    static BUBBLE: Stock = Stock::new("gs_spawn_bubble_3d.gd", &["sync"]);
    if BUBBLE.own(bubble) != 0 {
        bubble.call("sync", vslice![on]);
        return;
    }
    if bubble.get("visible").booleanize() != on {
        bubble.set("visible", &on.to_variant());
    }
    if on
        && let Some(target) = field::<Gd<Node3D>>(bubble, &StringName::from("target"))
        && target.is_inside_tree()
        && let Ok(mut node) = bubble.clone().try_cast::<Node3D>()
        && node.is_inside_tree()
    {
        node.set_global_position(target.get_global_position());
    }
}

/// The spawn-protection bubble round a body that is showing to somebody else.
fn bubble(player: &mut Script, hidden: bool, at: Vector3, k: &Names) {
    let want = yes(player, &k.protected_view)
        && !yes(player, &k.replay_on_screen)
        && alive(player, k)
        && !hidden
        && field::<Gd<Node3D>>(player, &k.body_mesh).is_none_or(|m| m.is_visible())
        && !field::<Gd<Camera3D>>(player, &k.camera).is_some_and(|c| c.is_current())
        && !yes(player, &k.beyond_figure);
    if !want {
        if let Some(mut bubble) = field::<Script>(player, &k.protection_bubble) {
            sync_bubble(&mut bubble, false);
        }
        return;
    }
    if field::<Script>(player, &k.protection_bubble).is_none() {
        // A new bubble compiles its own shader (26 ms on staging02): one a frame, the rest over the next few.
        let frame = Engine::singleton().get_process_frames();
        if BUBBLE_FRAME.replace(frame) == frame {
            return;
        }
        player.call(&k._new_bubble, &[]);
    }
    if let Some(mut bubble) = field::<Script>(player, &k.protection_bubble) {
        put(&mut bubble, &k.global_position, at);
        sync_bubble(&mut bubble, true);
    }
}

/// A dead body notes the death a respawn mends after; a living one with something to mend is mended once it may be.
fn mend(player: &mut Script, hidden: bool, k: &Names) {
    let seen = yes(player, &k._down_seen_dead);
    if !alive(player, k) {
        if !seen {
            put(player, &k._down_seen_dead, true);
        }
        return;
    }
    if hidden
        || !(holds(player, &k._severed) || holds(player, &k._fell) || holds(player, &k._broken))
        || (!seen && now_ms() - whole(player, &k._down_at_ms) < DOWN_GRACE_MS)
    {
        return;
    }
    crate::fc_client::recoil::death::body::mend(player);
}

/// Whether the body still waits to be drawn at its spawn point; lets go when it is there or has waited long enough.
fn respawn_waiting(player: &mut Script, at: Vector3, k: &Names) -> bool {
    let Some(spawn) = field::<Vector3>(player, &k.respawn_at) else {
        return false;
    };
    if spawn.x == f32::INFINITY {
        return false;
    }
    if f64::from(at.distance_to(spawn)) < RESPAWN_REACH
        || now_ms() - whole(player, &k._respawn_since_ms) > RESPAWN_WAIT_MS
    {
        put(player, &k.respawn_at, Vector3::splat(f32::INFINITY));
        return false;
    }
    true
}

/// Lays a level crest flat: its axes the world's, turned only with the body's yaw (the crown mount nods and crouches with
/// the head).
fn level_crest(player: &Script, mut crest: Gd<Node3D>) {
    let Ok(body) = player.clone().try_cast::<Node3D>() else {
        return;
    };
    let ahead = -body.get_global_basis().col_c();
    let yaw = f64::from(-ahead.x).atan2(f64::from(-ahead.z)) as f32;
    let size = crest.get_global_basis().get_scale();
    let flat = Basis::from_axis_angle(Vector3::UP, yaw);
    // The engine's `Basis.scaled` scales the rows.
    crest.set_global_basis(Basis::from_scale(size) * flat);
}
