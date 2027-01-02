//! A game's parachute off the motor's own tick: opening the canopy, the wearer's hand rule ([`gs_sim_motor::chute`],
//! also applied by the roster turns) and the client's canopies.
//!
//! A wearer carries `chute_worn` and `chute`; the chute carries `native_rule` (empty: its script is a subclass, so
//! everything here leaves it alone), `held_before` and `mode_id`.

use godot::prelude::*;
use gs_sim_motor::chute::{self, HandRule, Hands};

use crate::player_controller::queries::GSSimBodyQueries;
use crate::roster_tick::{AIR, field, is, put};

/// `GSFpsCommand.BUTTON_JUMP`.
const BUTTON_JUMP: i64 = 1;

/// The script names read and written here, made once.
pub(crate) struct Chute {
    chute_worn: StringName,
    chute: StringName,
    native_rule: StringName,
    held_before: StringName,
    mode_id: StringName,
    mode: StringName,
    arsenal: StringName,
    slots: StringName,
    current: StringName,
    state: StringName,
}

impl Default for Chute {
    fn default() -> Self {
        Self {
            chute_worn: "chute_worn".into(),
            chute: "chute".into(),
            native_rule: "native_rule".into(),
            held_before: "held_before".into(),
            mode_id: "mode_id".into(),
            mode: "mode".into(),
            arsenal: "arsenal".into(),
            slots: "_slots".into(),
            current: "_current".into(),
            state: "state".into(),
        }
    }
}

impl Chute {
    fn worn(&self, player: &Gd<Object>) -> Option<Gd<Object>> {
        if !field::<bool>(player, &self.chute_worn)? {
            return None;
        }
        field(player, &self.chute)
    }

    fn rule(&self, chute: &Gd<Object>) -> Option<HandRule> {
        let v: PackedInt64Array = field(chute, &self.native_rule)?;
        HandRule::read(v.as_slice())
    }

    /// The fire `slot` and `buttons` of `player` after the rule, writing what the chute holds for later. Only for a turn
    /// that is being taken: a turn handed to the script must not have been asked.
    pub(crate) fn hands(
        &self,
        player: &Gd<Object>,
        controller: &Gd<Object>,
        slot: i64,
        buttons: i64,
    ) -> (i64, i64) {
        self.filtered(player, controller, slot, buttons)
            .unwrap_or((slot, buttons))
    }

    fn filtered(
        &self,
        player: &Gd<Object>,
        controller: &Gd<Object>,
        slot: i64,
        buttons: i64,
    ) -> Option<(i64, i64)> {
        let mut worn = self.worn(player)?;
        let rule = self.rule(&worn)?;
        let arsenal: Gd<Object> = field(player, &self.arsenal)?;
        let slots: AnyDictionary = field(&arsenal, &self.slots)?;
        let current: i64 = field(&arsenal, &self.current)?;
        let state: Gd<Object> = field(controller, &self.state)?;
        let gliding = field::<i64>(&state, &self.mode)? == field::<i64>(&worn, &self.mode_id)?;
        let of = Hands {
            slot,
            buttons,
            held_before: field(&worn, &self.held_before)?,
        };
        let h = chute::hands(&rule, gliding, of, current, |s| slots.contains_key(s));
        if h.held_before != of.held_before {
            put(&mut worn, &self.held_before, h.held_before);
        }
        Some((h.slot, h.buttons))
    }
}

/// `@GlobalScope.move_toward`.
fn move_toward(from: f64, to: f64, delta: f64) -> f64 {
    if (to - from).abs() <= delta {
        to
    } else {
        from + (to - from).signum() * delta
    }
}

/// Whether `p` is under its canopy and drawn here.
fn under_canopy(k: &Chute, v: &ViewNames, p: &Gd<Object>) -> Option<bool> {
    let controller: Gd<Object> = field(p, &v.controller)?;
    let state: Gd<Object> = field(&controller, &k.state)?;
    let worn: Gd<Object> = field(p, &k.chute)?;
    let health: Gd<Object> = field(p, &v.health)?;
    Some(
        crate::fps_state::field::<i64>(&state, "mode")? == field::<i64>(&worn, &k.mode_id)?
            && field::<bool>(&health, &v.alive)?
            && !field::<bool>(p, &v.unsent)?,
    )
}

/// The names the opening and the client's canopies read besides [`Chute`]'s.
struct ViewNames {
    controller: StringName,
    health: StringName,
    alive: StringName,
    unsent: StringName,
    motor: StringName,
    velocity: StringName,
    position: StringName,
    buttons: StringName,
    descent_speed: StringName,
    brake: StringName,
    deploy_speed: StringName,
    deploy_height: StringName,
    slot: StringName,
    view: StringName,
    view_now: StringName,
    yaw: StringName,
    global_position: StringName,
}

impl Default for ViewNames {
    fn default() -> Self {
        Self {
            controller: "controller".into(),
            health: "health".into(),
            alive: "alive".into(),
            unsent: "unsent".into(),
            motor: "motor".into(),
            velocity: "velocity".into(),
            position: "position".into(),
            buttons: "buttons".into(),
            descent_speed: "descent_speed".into(),
            brake: "brake".into(),
            deploy_speed: "deploy_speed".into(),
            deploy_height: "deploy_height".into(),
            slot: "slot".into(),
            view: "view".into(),
            view_now: "view_now".into(),
            yaw: "yaw".into(),
            global_position: "global_position".into(),
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimParachute {
    k: Chute,
    v: ViewNames,
    #[init(val = GSSimBodyQueries::new_gd())]
    queries: Gd<GSSimBodyQueries>,
}

impl GSSimParachute {
    /// `FcParachuteMode.update`; `None` where it has nothing to do.
    fn try_open(
        &self,
        motor: &mut Gd<Object>,
        state: &Gd<Object>,
        command: &Gd<Object>,
        worn: &Gd<Object>,
    ) -> Option<()> {
        let (k, v) = (&self.k, &self.v);
        let mode_id: i64 = field(worn, &k.mode_id)?;
        if mode_id < 0 || crate::fps_state::field::<i64>(state, "mode")? != AIR {
            return None;
        }
        let vy = f64::from(field::<Vector3>(state, &v.velocity)?.y);
        if vy > -field::<f64>(worn, &v.deploy_speed)?
            || field::<i64>(command, &v.buttons)? & BUTTON_JUMP == 0
        {
            return None;
        }
        let room = chute::opening_room(
            vy,
            field(worn, &v.descent_speed)?,
            field(worn, &v.brake)?,
            field(worn, &v.deploy_height)?,
        );
        let from: Vector3 = field(state, &v.position)?;
        let queries = self.queries.bind();
        if queries.blocked(motor, state, from, Vector3::DOWN * room as f32) {
            return None;
        }
        queries.set_mode(motor, &mut state.clone(), mode_id);
        Some(())
    }

    /// Opens the canopy of one living wearer's `worn` chute. `false` for a chute a subclass changed: its own `update`
    /// is still to be asked.
    pub(crate) fn open_worn(
        &self,
        motor: &mut Gd<Object>,
        state: &Gd<Object>,
        command: &Gd<Object>,
        worn: &Gd<Object>,
    ) -> bool {
        if self.k.rule(worn).is_none() {
            return false;
        }
        self.try_open(motor, state, command, worn);
        true
    }
}

#[godot_api]
impl GSSimParachute {
    /// Once a tick, before the move, for one wearer: opens its canopy.
    #[func]
    fn open(
        &self,
        mut motor: Gd<Object>,
        state: Gd<Object>,
        command: Gd<Object>,
        chute: Gd<Object>,
    ) {
        crate::calls::hit("GSSimParachute.open");
        self.try_open(&mut motor, &state, &command, &chute);
    }

    /// [method open] for every living wearer of `wearers` (by id) with a command in `commands` (`[movement, fire]` by
    /// id). Answers the ids whose chute is the script's ([method scripted]).
    #[func]
    pub(crate) fn open_all(
        &self,
        wearers: AnyDictionary,
        commands: AnyDictionary,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimParachute.open_all");
        let (k, v) = (&self.k, &self.v);
        let mut owed = PackedInt64Array::new();
        for (id, wearer) in wearers.iter_shared() {
            let one = || {
                let wearer: Gd<Object> = wearer.try_to().ok()?;
                let worn: Gd<Object> = field(&wearer, &k.chute)?;
                if k.rule(&worn).is_none() {
                    return Some(true);
                }
                let health: Gd<Object> = field(&wearer, &v.health)?;
                if !field::<bool>(&health, &v.alive)? {
                    return Some(false);
                }
                let pair: AnyArray = commands.get(&id)?.try_to().ok()?;
                let command: Gd<Object> = pair.get(0)?.try_to().ok()?;
                let controller: Gd<Object> = field(&wearer, &v.controller)?;
                let mut motor: Gd<Object> = field(&controller, &v.motor)?;
                let state: Gd<Object> = field(&controller, &k.state)?;
                self.try_open(&mut motor, &state, &command, &worn);
                Some(false)
            };
            if one() == Some(true)
                && let Ok(id) = id.try_to::<i64>()
            {
                owed.push(id);
            }
        }
        owed
    }

    /// The ids of `wearers` whose chute a subclass changed: the script keeps their opening and their hands.
    #[func]
    fn scripted(&self, wearers: AnyDictionary) -> PackedInt64Array {
        crate::calls::hit("GSSimParachute.scripted");
        let k = &self.k;
        let mut owed = PackedInt64Array::new();
        for (id, wearer) in wearers.iter_shared() {
            let rule = wearer
                .try_to::<Gd<Object>>()
                .ok()
                .and_then(|w| field::<Gd<Object>>(&w, &k.chute))
                .and_then(|c| k.rule(&c));
            if let (None, Ok(id)) = (rule, id.try_to::<i64>()) {
                owed.push(id);
            }
        }
        owed
    }

    /// Takes back a scripted wearer's weapon turn once gs-sim armed them, while the canopy is open or a weapon is still
    /// to be taken back out. Hands `armed` back.
    #[func]
    pub(crate) fn keep_hands(
        &self,
        wearers: AnyDictionary,
        armed: bool,
        mut guns: Gd<Object>,
    ) -> bool {
        crate::calls::hit("GSSimParachute.keep_hands");
        let k = &self.k;
        for id in self.scripted(wearers.clone()).as_slice() {
            let mut one = || {
                let mut wearer: Gd<Object> = wearers.get(*id)?.try_to().ok()?;
                let controller: Gd<Object> = field(&wearer, &self.v.controller)?;
                let state: Gd<Object> = field(&controller, &k.state)?;
                let worn: Gd<Object> = field(&wearer, &k.chute)?;
                if crate::fps_state::field::<i64>(&state, "mode")?
                    == field::<i64>(&worn, &k.mode_id)?
                    || field::<i64>(&worn, &k.held_before)? != 0
                {
                    wearer.set("rust_turn", &false.to_variant());
                    guns.call("script_turn", &[id.to_variant()]);
                }
                Some(())
            };
            let _: Option<()> = one();
        }
        armed
    }

    /// The flight of `FcParachuteMode._simulate`, for the motor's own tick: a slow sink and a little steering toward
    /// the move keys, until the jump is let go or the feet are down.
    #[func]
    fn fly(
        &self,
        mut state: Gd<Object>,
        command: Gd<Object>,
        delta: f64,
        mut motor: Gd<Object>,
        chute: Gd<Object>,
    ) {
        crate::calls::hit("GSSimParachute.fly");
        let (k, v) = (&self.k, &self.v);
        let queries = self.queries.bind();
        let number = |name: &str| chute.get(name).try_to_relaxed::<f64>().unwrap_or_default();
        let buttons = field::<i64>(&command, &v.buttons).unwrap_or_default();
        if chute.get("require_hold").booleanize() && buttons & BUTTON_JUMP == 0 {
            queries.set_mode(&mut motor, &mut state, AIR);
            queries.slide(&mut motor, &state, delta);
            return;
        }
        let yaw = field::<f64>(&state, &v.yaw)
            .unwrap_or_default()
            .to_radians();
        let keys: Vector2 = command.get("move").try_to().unwrap_or_default();
        let right = Vector3::new(yaw.cos() as f32, 0.0, -yaw.sin() as f32);
        let forward = Vector3::new(-yaw.sin() as f32, 0.0, -yaw.cos() as f32);
        let wish = (right * keys.x + forward * keys.y).limit_length(Some(1.0))
            * number("steer_speed") as f32;
        let velocity: Vector3 = field(&state, &v.velocity).unwrap_or_default();
        let flat = Vector3::new(velocity.x, 0.0, velocity.z)
            .move_toward(wish, (number("steer_accel") * delta) as f32);
        let sink = move_toward(
            f64::from(velocity.y),
            -number("descent_speed"),
            number("brake") * delta,
        );
        state.set(
            &v.velocity,
            &Vector3::new(flat.x, sink as f32, flat.z).to_variant(),
        );
        queries.slide(&mut motor, &state, delta);
        if field::<Vector3>(&state, &v.velocity).is_some_and(|moved| moved.y <= 0.0) {
            queries.ground(&mut motor, &state);
            if !crate::script_answers::stance(&state).grounded {
                state.set(&k.mode, &chute.get(&k.mode_id));
            }
        }
    }

    /// Applies the hand rule to `command`, the weapon command of `player`, for the turns the script takes.
    #[func]
    fn hands(&self, player: Gd<Object>, mut command: Gd<Object>) {
        crate::calls::hit("GSSimParachute.hands");
        let v = &self.v;
        let read = || {
            Some((
                field::<Gd<Object>>(&player, &v.controller)?,
                field::<i64>(&command, &v.slot)?,
                field::<i64>(&command, &v.buttons)?,
            ))
        };
        let Some((controller, slot, buttons)) = read() else {
            return;
        };
        let (slot, buttons) = self.k.hands(&player, &controller, slot, buttons);
        put(&mut command, &v.slot, slot);
        put(&mut command, &v.buttons, buttons);
    }

    /// Stands `canopy`, the local player's own, on the drawn eye of `player` less `eye_height`, turned with the view.
    #[func]
    pub(crate) fn place(&self, player: Gd<Object>, mut canopy: Gd<Object>, eye_height: f64) {
        crate::calls::hit("GSSimParachute.place");
        let (k, v) = (&self.k, &self.v);
        let mut one = || {
            let view: Gd<Object> = field(&player, &v.view)?;
            let yaw = match field::<Vector2>(&player, &v.view_now) {
                Some(now) => f64::from(now.x),
                None => {
                    let controller: Gd<Object> = field(&player, &v.controller)?;
                    let state: Gd<Object> = field(&controller, &k.state)?;
                    field(&state, &v.yaw)?
                }
            };
            let eye: Vector3 = field(&view, &v.global_position)?;
            let at = eye - Vector3::new(0.0, eye_height as f32, 0.0);
            put(&mut canopy, &v.global_position, at);
            let mut canopy: Gd<Node3D> = canopy.clone().try_cast().ok()?;
            let mut turn = canopy.get_rotation();
            turn.y = (yaw as f32).to_radians();
            canopy.set_rotation(turn);
            Some(())
        };
        let _: Option<()> = one();
    }

    /// What changed under the canopies: `[players to deploy over, then keys of `open` to drop, to release and to give
    /// a new carrier]`. `open` is wearer instance id -> `[wearer, canopy, carrier, ..]`; `own` is the canopy that
    /// needs no carrier.
    #[func]
    fn scan(&self, players: AnyArray, open: AnyDictionary, own: Variant) -> VarArray {
        crate::calls::hit("GSSimParachute.scan");
        let (k, v) = (&self.k, &self.v);
        let mut deploy = VarArray::new();
        let [mut dropped, mut released, mut carried] = [(); 3].map(|()| PackedInt64Array::new());
        for p in players.iter_shared() {
            let Ok(player) = p.try_to::<Gd<Object>>() else {
                continue;
            };
            let key = player.instance_id().to_i64();
            if under_canopy(k, v, &player) == Some(true) && !open.contains_key(key) {
                deploy.push(&p);
            }
        }
        for (key, entry) in open.iter_shared() {
            let (Ok(key), Ok(entry)) = (key.try_to::<i64>(), entry.try_to::<AnyArray>()) else {
                continue;
            };
            let at = |i| entry.get(i).unwrap_or_default();
            match at(0).try_to::<Gd<Object>>() {
                Ok(wearer) if field::<bool>(&wearer, &v.unsent) == Some(false) => {
                    let canopy = at(1);
                    let owns = canopy.object_id().is_some_and(|c| is(&own, c));
                    if under_canopy(k, v, &wearer) != Some(true) {
                        released.push(key);
                    } else if !owns && at(2).try_to::<Gd<Object>>().is_err() {
                        carried.push(key);
                    }
                }
                _ => dropped.push(key),
            }
        }
        varray![&deploy, &dropped, &released, &carried]
    }
}
