//! `GSSimFcRewind`: Fatal Contact's lag compensation of a shot (`fc_game_unlag.gd`): everybody but the shooter put where
//! the shooter was shown them, and back; the same as rows for the combat world; and the hits on bodies that died meanwhile.
//! A game or bridge whose script changes one of the hooks has its own asked, target by target.

use crate::names::{held, names, read, write};
use crate::own_tick::GSSimOwnTick;
use crate::roster_tick::field;
use crate::unlag::GSSimUnlagRing;
use crate::unlag_shown::UnlagShown;
use godot::builtin::{AnyArray, AnyDictionary, Dictionary, VarDictionary};
use godot::classes::Node3D;
use godot::global::snappedf;
use godot::prelude::*;
use gs_sim_unlag::KEYS;

type Obj = Gd<Object>;

/// gs-health's refusal of damage to the dead (`GSHealth.apply`).
const DEAD: &str = "victim is already dead";
/// The middle of a standing torso over the feet, before the body scale.
const TORSO: f64 = 0.98;

names!(Names {
    _players,
    _died_tick,
    _unlag_shooter,
    _unlag_shot,
    _unlag_ray,
    _unlag_moved,
    _unlag_refit,
    _unlag_traded,
    _unlag_skipped,
    _unlag_nearest,
    _unlag_fired_tick,
    _last_rewind_key,
    shot_rewind_counts,
    shot_debug,
    shot_feet_fn,
    shot_crouch_fn,
    shot_bracket_max_span,
    shot_ease_max,
    shot_ring_why,
    ring_feet,
    unlag_position_at,
    unlag_crouch_at,
    count_shot_rewind,
    body_scale,
    health,
    alive,
    hitboxes,
    enabled,
    controller,
    state,
    _fit_k,
    net,
    config,
    _behaviours,
    max_extrapolation_sec,
    tick_rate,
    world_extent,
    position_bits,
    damages,
    refusal,
    attacker,
    victim,
    point,
    is_headshot,
    hit_confirmed,
    origin,
    direction,
});

/// One target of a shot: where the shooter was shown it.
struct Stood {
    id: i64,
    feet: Vector3,
    /// Below 0: not recorded, the zones stay as they are.
    crouch: f64,
    /// Why the bridge left it to the ring, under `sv_shot_debug`.
    why: GString,
}

static FEET: crate::stock::Stock = crate::stock::Stock::new(
    "fc_game.gd",
    &[
        "ring_feet",
        "unlag_position_at",
        "count_shot_rewind",
        "unlag_crouch_at",
    ],
);

/// Who says where the targets stood.
enum Says {
    /// The ring at the view tick: no bridge.
    Ring,
    /// The stock bridge's rule, over its `_behaviours`.
    Bridge(Obj),
    /// The hooks themselves: one is overridden, or `sv_shot_debug` wants their notes.
    Hooks,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcRewind {
    k: Names,
    own: Option<Gd<GSSimOwnTick>>,
    sizes: Option<Obj>,
    #[init(val = Callable::invalid())]
    is_stock: Callable,
    shown: Option<UnlagShown>,
    /// The game and bridge last asked about, and the answer.
    asked: Option<(InstanceId, Option<InstanceId>)>,
    stock: bool,
    #[init(val = KEYS.iter().map(|key| StringName::from(*key)).collect())]
    keys: Vec<StringName>,
    #[init(val = StringName::from("bullet"))]
    bullet: StringName,
}

#[godot_api]
impl GSSimFcRewind {
    /// [param own] fits the zones; [param sizes] is the body tunables script; [param is_stock] `(game, bridge or null) -> bool`
    /// says whether no script changed what is read here, asked once a bridge; [param is_plain] `(net, spec) -> bool` says it of a
    /// player's net and its position's `GSNetVar` (null: not sent); [param position_type] is `GSNetVar.Type.VECTOR3_POSITION`.
    #[func(gd_self)]
    fn connect_game(this: Gd<Self>, game: Obj, mut combat: Obj) {
        static GAME: crate::stock::Stock = crate::stock::Stock::new(
            "fc_game_unlag.gd",
            &["_unlag_rewind", "_unlag_restore", "_unlag_ring"],
        );
        let hooks = GAME.own(&game);
        let rewind = if hooks & 5 != 0 {
            game.callable("_unlag_rewind")
        } else {
            this.callable("rewind_game").bind(vslice![game])
        };
        let restore = if hooks & 2 != 0 {
            game.callable("_unlag_restore")
        } else {
            this.callable("restore_game").bind(vslice![game])
        };
        combat.set("rewind_fn", &rewind.to_variant());
        combat.set("restore_fn", &restore.to_variant());
    }

    #[func]
    fn rewind_game(&mut self, tick: f64, game: Obj) {
        let ring = crate::fc_tick::unlag_ring(&game)
            .and_then(|ring| ring.try_cast::<GSSimUnlagRing>().ok());
        self.rewind(game, ring, tick);
    }

    #[func]
    fn restore_game(&self, game: Obj) {
        self.restore(game)
    }

    #[func]
    fn setup(
        &mut self,
        own: Gd<GSSimOwnTick>,
        sizes: Obj,
        is_stock: Callable,
        is_plain: Callable,
        position_type: i64,
    ) {
        crate::calls::hit("GSSimFcRewind.setup");
        self.own = Some(own);
        self.sizes = Some(sizes);
        self.is_stock = is_stock;
        self.shown = Some(UnlagShown::new(is_plain, position_type));
        self.asked = None;
    }

    /// Every other living player of [param game] put where they were at [param view_tick], in the stance they had then. A
    /// hitscan shot traces a player who died no earlier than its view tick too.
    #[func]
    pub(crate) fn rewind(
        &mut self,
        mut game: Obj,
        ring: Option<Gd<GSSimUnlagRing>>,
        view_tick: f64,
    ) {
        crate::calls::hit("GSSimFcRewind.rewind");
        let shooter: i64 = read(&game, &self.k._unlag_shooter);
        let shot: bool = read(&game, &self.k._unlag_shot);
        let ray =
            held::<Object>(&game, &self.k._unlag_ray).filter(|_| read(&game, &self.k.shot_debug));
        let stood = self.stood(
            &mut game,
            ring.as_ref(),
            shooter,
            view_tick,
            shot,
            ray.is_some(),
        );
        let k = &self.k;
        let players = dict(&game, &k._players);
        let mut moved: Dictionary<i64, Vector3> = read(&game, &k._unlag_moved);
        let mut refit: Dictionary<i64, bool> = read(&game, &k._unlag_refit);
        let mut traded: VarDictionary = read(&game, &k._unlag_traded);
        for at in stood {
            let Some(mut player) = player(&players, at.id) else {
                continue;
            };
            let Ok(mut body) = player.clone().try_cast::<Node3D>() else {
                continue;
            };
            let now = body.get_global_position();
            if let Some(ray) = &ray {
                self.note_nearest(&mut game, ray, &at, now);
            }
            moved.set(at.id, now);
            body.set_global_position(at.feet);
            if !alive(k, &player) {
                // Only for this trace: `restore` takes the zones back, and gs-health refuses the damage.
                if let Some(mut zones) = held::<Object>(&player, &k.hitboxes) {
                    write(&mut zones, &k.enabled, true);
                }
                traded.set(at.id, true);
            }
            let stands = held::<Object>(&player, &k.controller)
                .and_then(|c| held::<Object>(&c, &k.state))
                .map(|s| crate::fps_state::read::<f64>(&s, "crouch_fraction"));
            if at.crouch >= 0.0 && stands.is_some_and(|c| c != at.crouch) {
                self.fit(&mut player, Some(at.crouch));
                refit.set(at.id, true);
            }
            if ray.is_some() {
                let mut nearest: VarDictionary = read(&game, &k._unlag_nearest);
                if nearest.get("id").and_then(|v| v.try_to::<i64>().ok()) == Some(at.id) {
                    // The stance and zones the trace met: a miss at a torso gap the hits share is told apart from here.
                    let zones = held::<Object>(&player, &k.hitboxes);
                    nearest.set("crouch", snappedf(at.crouch, 0.01));
                    nearest.set("k", snappedf(read(&player, &k._fit_k), 0.001));
                    nearest.set("zones", zones.is_some_and(|z| read(&z, &k.enabled)));
                }
            }
        }
    }

    /// [method rewind] undone, after the trace.
    #[func]
    pub(crate) fn restore(&self, game: Obj) {
        crate::calls::hit("GSSimFcRewind.restore");
        let k = &self.k;
        let players = dict(&game, &k._players);
        let mut moved: Dictionary<i64, Vector3> = read(&game, &k._unlag_moved);
        for (id, at) in moved.iter_shared() {
            let body = player(&players, id).and_then(|p| p.try_cast::<Node3D>().ok());
            if let Some(mut body) = body {
                body.set_global_position(at);
            }
        }
        moved.clear();
        let mut refit: Dictionary<i64, bool> = read(&game, &k._unlag_refit);
        for id in refit.keys_array().iter_shared() {
            if let Some(mut player) = player(&players, id) {
                self.fit(&mut player, None);
            }
        }
        refit.clear();
        let traded: VarDictionary = read(&game, &k._unlag_traded);
        for id in traded
            .keys_array()
            .iter_shared()
            .filter_map(|id| id.try_to::<i64>().ok())
        {
            let Some(player) = player(&players, id) else {
                continue;
            };
            if let Some(mut zones) = held::<Object>(&player, &k.hitboxes) {
                write(&mut zones, &k.enabled, alive(k, &player));
            }
        }
    }

    /// [method rewind] as rows `[id, feet xyz, crouch or -1]` for a world that moves its own zones: the same targets, feet
    /// and stance, and no player is touched. [param fired_tick] is the tick the shooter's command was measured from.
    #[func]
    fn rows(
        &mut self,
        mut game: Obj,
        ring: Option<Gd<GSSimUnlagRing>>,
        shooter: i64,
        view_tick: f64,
        fired_tick: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFcRewind.rows");
        self.rows_of(&mut game, ring.as_ref(), shooter, view_tick, fired_tick)
            .into()
    }

    /// A hit on a player the rewind traced alive though they died since: gs-health refused it, and the shooter is still told
    /// it landed, with nothing dealt and not lethal: their client was right to draw the body alive.
    #[func]
    fn confirm_traded(&self, mut game: Obj, shot: Obj) {
        crate::calls::hit("GSSimFcRewind.confirm_traded");
        self.confirm(&mut game, &shot);
    }
}

impl GSSimFcRewind {
    pub(crate) fn rows_of(
        &mut self,
        game: &mut Obj,
        ring: Option<&Gd<GSSimUnlagRing>>,
        shooter: i64,
        view_tick: f64,
        fired_tick: i64,
    ) -> Vec<f64> {
        let was: i64 = read(game, &self.k._unlag_fired_tick);
        write(game, &self.k._unlag_shooter, shooter);
        write(game, &self.k._unlag_shot, true);
        write(game, &self.k._unlag_fired_tick, fired_tick);
        let stood = self.stood(game, ring, shooter, view_tick, true, false);
        write(game, &self.k._unlag_fired_tick, was);
        let mut out = Vec::with_capacity(stood.len() * 5);
        for at in stood {
            let [x, y, z] = [at.feet.x, at.feet.y, at.feet.z].map(f64::from);
            out.extend([at.id as f64, x, y, z, at.crouch]);
        }
        out
    }

    pub(crate) fn confirm(&self, game: &mut Obj, shot: &Obj) {
        let k = &self.k;
        let mut traded: VarDictionary = read(game, &k._unlag_traded);
        if traded.is_empty() {
            return;
        }
        let damages: AnyArray =
            field(shot, &k.damages).unwrap_or_else(|| VarArray::new().upcast_any_array());
        for mut hit in damages.iter_shared().filter_map(|d| d.try_to::<Obj>().ok()) {
            // Refused for being dead and nothing else: friendly fire or spawn protection on the same body is not a hit.
            if hit.get(&k.refusal).stringify() != DEAD {
                continue;
            }
            let (by, victim): (i64, i64) = (read(&hit, &k.attacker), read(&hit, &k.victim));
            if by == victim || !traded.contains_key(victim) {
                continue;
            }
            let head = hit.call(&k.is_headshot, &[]);
            let at = hit.get(&k.point);
            let args = [
                by.to_variant(),
                victim.to_variant(),
                0.0_f64.to_variant(),
                at,
                head,
                false.to_variant(),
            ];
            game.emit_signal(&k.hit_confirmed, &args);
        }
        traded.clear();
    }

    /// Fitted to [param crouch], or to the present stance; a player whose script overrides the fit has its own called.
    fn fit(&self, player: &mut Obj, crouch: Option<f64>) {
        if let Some(own) = self.own.as_ref().filter(|own| own.bind().stock(player)) {
            match crouch {
                Some(crouch) => own.bind().turn.fit_crouch(player, crouch),
                None => own.bind().turn.fit_stance(player),
            };
            return;
        }
        match crouch {
            Some(crouch) => super::player_turn::fit_to(player, crouch),
            None => super::player_turn::fit_present(player),
        }
    }

    /// Whose rule a shot's targets stand by. A bullet's rewind is not the click's, so only the ring is asked for one.
    fn says(&mut self, game: &Obj, shot: bool) -> Says {
        let k = &self.k;
        let feet: Callable = game
            .get(&k.shot_feet_fn)
            .try_to()
            .unwrap_or(Callable::invalid());
        let bridge = feet.object().filter(|_| feet.is_valid());
        let asked = (game.instance_id(), bridge.as_ref().map(|b| b.instance_id()));
        if self.asked != Some(asked) {
            self.stock = self
                .is_stock
                .call(&[game.to_variant(), bridge.to_variant()])
                .try_to_relaxed()
                .unwrap_or(false);
            self.asked = Some(asked);
        }
        if !self.stock || (shot && read(game, &k.shot_debug)) {
            return Says::Hooks;
        }
        match bridge {
            Some(bridge) if shot => Says::Bridge(bridge),
            _ => Says::Ring,
        }
    }

    /// Where every target of a shot by [param shooter] stood at [param view_tick], counted as `FcGame.shot_rewind_counts` is.
    fn stood(
        &mut self,
        game: &mut Obj,
        ring: Option<&Gd<GSSimUnlagRing>>,
        shooter: i64,
        view_tick: f64,
        shot: bool,
        noted: bool,
    ) -> Vec<Stood> {
        let says = self.says(game, shot);
        if !matches!(says, Says::Hooks)
            && !noted
            && let Some(out) = self.told(game, ring, &says, shooter, view_tick, shot)
        {
            return out;
        }
        self.asked_of(game, ring, shooter, view_tick, shot, noted)
    }

    /// The stock rule in one walk; None when a target's position is sent some way only its script knows.
    fn told(
        &mut self,
        game: &mut Obj,
        ring: Option<&Gd<GSSimUnlagRing>>,
        says: &Says,
        shooter: i64,
        view_tick: f64,
        shot: bool,
    ) -> Option<Vec<Stood>> {
        let k = &self.k;
        let players = dict(game, &k._players);
        let died = dict(game, &k._died_tick);
        let ring = ring?;
        let mut counts = [0_i64; KEYS.len()];
        let mut last = None;
        let mut out = Vec::with_capacity(players.len());
        let mut bullets = 0;
        if shot {
            let shown = self.shown.as_mut()?;
            let nets: AnyDictionary = match says {
                Says::Bridge(bridge) => {
                    let mut ahead = 0.0;
                    if let Some(mut config) =
                        held::<Object>(bridge, &k.net).and_then(|n| held::<Object>(&n, &k.config))
                    {
                        let rate: i64 = read(&config, &k.tick_rate);
                        ahead = read::<f64>(&config, &k.max_extrapolation_sec) * rate as f64;
                        let bits = config.call(&k.position_bits, &[]).try_to().ok()?;
                        let extent = read(&config, &k.world_extent);
                        shown.wire(Some(config), extent, bits);
                    }
                    let span = read(game, &k.shot_bracket_max_span);
                    shown.limits(span, read(game, &k.shot_ease_max), ahead);
                    dict(bridge, &k._behaviours)
                }
                _ => VarDictionary::new().upcast_any_dictionary(),
            };
            let (rows, tally) =
                shown.stood(&ring.bind(), [&players, &nets, &died], shooter, view_tick)?;
            counts = tally.counts;
            last = tally.last.map(|how| self.keys[how as usize].clone());
            out.extend(rows.as_chunks::<5>().0.iter().map(|r| Stood {
                id: r[0] as i64,
                feet: Vector3::new(r[1] as f32, r[2] as f32, r[3] as f32),
                crouch: r[4],
                why: GString::new(),
            }));
        } else {
            let ring = ring.bind();
            for (id, who) in players.iter_shared() {
                let (Ok(id), Ok(who)) = (id.try_to::<i64>(), who.try_to::<Obj>()) else {
                    continue;
                };
                if id == shooter || !alive(k, &who) {
                    continue;
                }
                let Some(feet) = ring.rings.position_at(id, view_tick) else {
                    let unrecorded = gs_sim_unlag::How::Unrecorded as usize;
                    counts[unrecorded] += 1;
                    last = Some(self.keys[unrecorded].clone());
                    continue;
                };
                bullets += 1;
                last = Some(self.bullet.clone());
                out.push(Stood {
                    id,
                    feet: Vector3::new(feet[0], feet[1], feet[2]),
                    crouch: ring.rings.crouch_at(id, view_tick),
                    why: GString::new(),
                });
            }
        }
        let mut told: Dictionary<StringName, i64> = read(game, &k.shot_rewind_counts);
        let named = self
            .keys
            .iter()
            .zip(counts)
            .chain([(&self.bullet, bullets)]);
        for (key, n) in named.filter(|(_, n)| *n > 0) {
            let was = told.get(key).unwrap_or(0);
            told.set(key, was + n);
        }
        if let Some(last) = last {
            write(game, &k._last_rewind_key, last);
        }
        Some(out)
    }

    /// The same walk asking the game's and the bridge's hooks for each target.
    fn asked_of(
        &self,
        game: &mut Obj,
        ring: Option<&Gd<GSSimUnlagRing>>,
        shooter: i64,
        view_tick: f64,
        shot: bool,
        noted: bool,
    ) -> Vec<Stood> {
        let k = &self.k;
        let players = dict(game, &k._players);
        let died = dict(game, &k._died_tick);
        let mut skipped: VarDictionary = read(game, &k._unlag_skipped);
        let hook = |name: &StringName| {
            let hook: Callable = game.get(name).try_to().unwrap_or(Callable::invalid());
            Some(hook).filter(|h| shot && h.is_valid())
        };
        let (feet_fn, crouch_fn) = (hook(&k.shot_feet_fn), hook(&k.shot_crouch_fn));
        let mut out = Vec::new();
        for (key, who) in players.iter_shared() {
            let (Ok(id), Ok(who)) = (key.try_to::<i64>(), who.try_to::<Obj>()) else {
                continue;
            };
            if id == shooter {
                continue;
            }
            if !alive(k, &who) {
                let at: i64 = died
                    .get(&key)
                    .and_then(|v| v.try_to_relaxed().ok())
                    .unwrap_or(-1);
                if !shot || (at as f64) < view_tick {
                    if noted {
                        // The tick they died at: a death after the view is traced, so this names one before it.
                        skipped.set(id, &GString::from(&format!("dead since {at}")));
                    }
                    continue;
                }
            }
            let args = [
                id.to_variant(),
                shooter.to_variant(),
                view_tick.to_variant(),
            ];
            let mut then = feet_fn.as_ref().map_or(Variant::nil(), |f| {
                #[cfg(feature = "net_core")]
                if let Some(value) =
                    super::event_wire::aim::target(f, id, shooter, view_tick, false)
                {
                    return value;
                }
                f.call(&args)
            });
            let mut crouch = -1.0;
            let mut why = GString::new();
            if then.is_nil() {
                if let Some(bridge) = feet_fn.as_ref().filter(|_| noted).and_then(|f| f.object()) {
                    why = bridge.get(&k.shot_ring_why).stringify();
                }
                then = self.ring_feet(game, ring, id, view_tick);
            } else if let Some(f) = &crouch_fn {
                #[cfg(feature = "net_core")]
                let value = super::event_wire::aim::target(f, id, shooter, view_tick, true)
                    .unwrap_or_else(|| f.call(&args));
                #[cfg(not(feature = "net_core"))]
                let value = f.call(&args);
                crouch = value.try_to_relaxed().unwrap_or(-1.0);
            }
            let Ok(feet) = then.try_to::<Vector3>() else {
                if noted {
                    skipped.set(id, "unrecorded");
                }
                continue;
            };
            if crouch < 0.0 {
                crouch = self.ring_crouch(game, ring, id, view_tick);
            }
            out.push(Stood {
                id,
                feet,
                crouch,
                why,
            });
        }
        out
    }

    /// `FcGameState.ring_feet`: player `id`'s feet in `ring`, and how they were found counted.
    fn ring_feet(
        &self,
        game: &mut Obj,
        ring: Option<&Gd<GSSimUnlagRing>>,
        id: i64,
        tick: f64,
    ) -> Variant {
        let k = &self.k;
        let own = FEET.own(game);
        if own & 1 != 0 {
            return game.call(&k.ring_feet, vslice![id, tick]);
        }
        let then = if own & 2 != 0 {
            game.call(&k.unlag_position_at, vslice![id, tick])
        } else {
            ring.and_then(|ring| ring.bind().rings.position_at(id, tick))
                .map_or_else(Variant::nil, |p| {
                    Vector3::new(p[0], p[1], p[2]).to_variant()
                })
        };
        let how = if then.is_nil() {
            self.keys[gs_sim_unlag::How::Unrecorded as usize].clone()
        } else if read(game, &k._unlag_shot) {
            StringName::from("ring")
        } else {
            self.bullet.clone()
        };
        if own & 4 != 0 {
            game.call(&k.count_shot_rewind, vslice![how]);
        } else {
            let mut told: Dictionary<StringName, i64> = read(game, &k.shot_rewind_counts);
            let was = told.get(&how).unwrap_or(0);
            told.set(&how, was + 1);
            write(game, &k._last_rewind_key, how);
        }
        then
    }

    /// `FcGameUnlag.unlag_crouch_at`, over `ring`.
    fn ring_crouch(
        &self,
        game: &mut Obj,
        ring: Option<&Gd<GSSimUnlagRing>>,
        id: i64,
        tick: f64,
    ) -> f64 {
        if FEET.own(game) & 8 != 0 {
            let asked = game.call(&self.k.unlag_crouch_at, vslice![id, tick]);
            return asked.try_to_relaxed().unwrap_or(-1.0);
        }
        ring.map_or(-1.0, |ring| ring.bind().rings.crouch_at(id, tick))
    }

    /// `sv_shot_debug`: keeps the rewound target whose torso the traced ray passes nearest.
    fn note_nearest(&self, game: &mut Obj, ray: &Obj, at: &Stood, now: Vector3) {
        let k = &self.k;
        let scale: f64 = self
            .sizes
            .clone()
            .and_then(|mut s| s.call(&k.body_scale, &[]).try_to_relaxed().ok())
            .unwrap_or(1.0);
        let (origin, direction): (Vector3, Vector3) =
            (read(ray, &k.origin), read(ray, &k.direction));
        let torso = at.feet + Vector3::new(0.0, (TORSO * scale) as f32, 0.0);
        let along = (torso - origin).dot(direction);
        if along <= 0.0 {
            return;
        }
        let gap = f64::from((origin + direction * along).distance_to(torso));
        let kept: VarDictionary = read(game, &k._unlag_nearest);
        if kept
            .get("gap")
            .and_then(|g| g.try_to_relaxed::<f64>().ok())
            .is_some_and(|g| g <= gap)
        {
            return;
        }
        let step = Vector3::splat(0.001);
        let mut nearest = VarDictionary::new();
        nearest.set("id", at.id);
        nearest.set("gap", snappedf(gap, 0.001));
        nearest.set("dist", snappedf(f64::from(along), 0.01));
        nearest.set("how", &game.get(&k._last_rewind_key).stringify());
        nearest.set("feet", at.feet.snapped(step));
        nearest.set("now", now.snapped(step));
        if !at.why.is_empty() {
            nearest.set("why", &at.why);
        }
        write(game, &k._unlag_nearest, nearest);
    }
}

fn dict(of: &Obj, name: &StringName) -> AnyDictionary {
    field(of, name).unwrap_or_else(|| VarDictionary::new().upcast_any_dictionary())
}

fn player(players: &AnyDictionary, id: i64) -> Option<Obj> {
    players.get(&id.to_variant())?.try_to().ok()
}

fn alive(k: &Names, player: &Obj) -> bool {
    held::<Object>(player, &k.health).is_some_and(|h| read(&h, &k.alive))
}
