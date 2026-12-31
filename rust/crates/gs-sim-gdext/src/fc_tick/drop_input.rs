//! The drop and use keys of one player: the press edges, the held drop, the use hold with its prompt, the retry of a tap
//! that found nothing, and the walk-over pick-up. The floor weapons, the key objects and the flag are asked by name.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use super::input::{DROP, USE, drops_allowed};
use super::{as_object, float, int, object, path, vec3};
use crate::drop_reach::may_reach;
use crate::stock::Stock;
pub(super) mod death;

#[cfg(feature = "weapon")]
use crate::gs_weapon::keys::GSSimWeaponKeys;
#[cfg(feature = "weapon")]
static USE_KEY: Stock = Stock::new("gs_weapon_use_key.gd", &["step"]);
#[cfg(feature = "weapon")]
static DROP_KEY: Stock = Stock::new("gs_weapon_drop_key.gd", &["step"]);

static USE_HOLD: Stock = Stock::new("gs_weapon_use_hold.gd", &["is_holding"]);

/// `GSWeaponUseHold.is_holding`: the key is down and its hold has not fired yet.
fn holding(mut hold: Gd<Object>) -> bool {
    if USE_HOLD.own(&hold) != 0 || !USE_HOLD.extends(&hold) {
        return hold.call("is_holding", &[]).booleanize();
    }
    float(&hold.get("_down")) >= 0.0 && !hold.get("_fired").booleanize()
}

const USER: &str = "fc_drop_user";
const SWALLOWED: &str = "drop_swallowed";

/// One player's tick with the keys.
struct Hand<'a> {
    game: &'a mut Gd<Object>,
    id: &'a Variant,
    player: Gd<Object>,
    wiring: Gd<Object>,
    drops: Gd<Object>,
    def: Variant,
    aim: Variant,
}

fn dict(of: &Gd<Object>, name: &str) -> AnyDictionary {
    let found = of.get(name).try_to::<AnyDictionary>();
    found.unwrap_or_else(|_| crate::any_dict::no_dict())
}

fn has(of: &Gd<Object>, name: &str, id: &Variant) -> bool {
    dict(of, name).contains_key(id)
}

/// Sets `id`'s entry while the key is down, and drops it when it was.
fn hold(game: &Gd<Object>, name: &str, id: &Variant, down: bool, was: bool) {
    let table = game.get(name);
    if down {
        table.call("set", &[id.clone(), true.to_variant()]);
    } else if was {
        table.call("erase", std::slice::from_ref(id));
    }
}

/// The game's dictionary kept as meta `name`; made when `make`.
fn meta(game: &mut Gd<Object>, name: &str, make: bool) -> Variant {
    if !game.has_meta(name) {
        if !make {
            return Variant::nil();
        }
        game.set_meta(name, &VarDictionary::new().to_variant());
    }
    game.get_meta(name)
}

fn swallowed(game: &mut Gd<Object>, id: &Variant) -> bool {
    let kept = meta(game, SWALLOWED, false);
    !kept.is_nil() && kept.call("has", std::slice::from_ref(id)).booleanize()
}

fn swallow(game: &mut Gd<Object>, id: &Variant) {
    meta(game, SWALLOWED, true).call("set", &[id.clone(), true.to_variant()]);
}

/// `GSWeaponDef.Fire.CHARGE`.
const FIRE_CHARGE: i64 = 3;

/// Whether a pinned grenade is held.
pub(super) fn pin_held(player: &Gd<Object>) -> bool {
    let Some(arsenal) = object(player, "arsenal") else {
        return false;
    };
    if int(&arsenal.get("_charge_started")) < 0 {
        return false;
    }
    let def = crate::held_slot::current_def(&arsenal);
    // FcGrenadeCook.is_pinned: a charged throwable with a fuse.
    as_object(&def).is_some_and(|def| {
        int(&def.get("fire_mode")) == FIRE_CHARGE
            && super::thrown_slot().is_some_and(|slot| slot == def.get("slot"))
            && def
                .get("params")
                .call("has", &["fuse_ticks".to_variant()])
                .booleanize()
    })
}

/// Whether what a tap found is a full gun of the same kind, which a tap then replaces.
pub(crate) fn full_same_gun(replaces: bool, info: &AnyDictionary) -> bool {
    let flag = |key: &str| {
        info.get(&key.to_variant())
            .is_none_or(|value| value.booleanize())
    };
    replaces
        && !info.is_empty()
        && flag("can_take")
        && info
            .get(&"mode".to_variant())
            .is_some_and(|mode| mode.stringify() == "ammo")
        && !flag("ammo_ok")
}

impl Hand<'_> {
    fn takes(&self) -> i64 {
        int(&dict(self.game, "weapon_takes")
            .get(self.id)
            .unwrap_or_else(|| 0.to_variant()))
    }

    fn arsenal(&self) -> Variant {
        self.player.get("arsenal")
    }

    fn muzzle(&mut self) -> Variant {
        super::who::muzzle(&mut self.player).to_variant()
    }

    fn count(&mut self) -> i64 {
        #[cfg(feature = "weapon")]
        return crate::weapon_ticks::drops::count(&mut self.drops);
        #[cfg(not(feature = "weapon"))]
        int(&self.drops.call("count", &[]))
    }

    /// The player's side for the pick-up rules, 0 without sides.
    fn team(&mut self) -> Variant {
        if !super::who::has_sides(self.game) {
            return 0_i64.to_variant();
        }
        super::who::side(self.game, int(self.id)).to_variant()
    }

    /// This player's key object from the game's meta `name`, made by the wiring's own `maker` the first time.
    fn key(&mut self, name: &str, maker: &str) -> Option<Gd<Object>> {
        let kept = meta(self.game, name, false);
        if !kept.is_nil() {
            let own = kept.call("get", std::slice::from_ref(self.id));
            if let Some(key) = as_object(&own) {
                return Some(key);
            }
        }
        if !self
            .wiring
            .clone()
            .try_cast::<godot::classes::Script>()
            .is_ok_and(|script| {
                script
                    .get_path()
                    .to_string()
                    .ends_with("/fc_weapon_drop_wiring.gd")
            })
        {
            return as_object(
                &self
                    .wiring
                    .call(maker, &[self.game.to_variant(), self.id.clone()]),
            );
        }
        let source = if name == "drop_keys" {
            "res://addons/gs_weapon/drops/gs_weapon_drop_key.gd"
        } else {
            "res://addons/gs_weapon/drops/gs_weapon_use_key.gd"
        };
        let mut script = godot::tools::try_load::<godot::classes::Script>(source).ok()?;
        let key = as_object(&script.call("new", &[]))?;
        meta(self.game, name, true).call("set", &[self.id.clone(), key.to_variant()]);
        Some(key)
    }

    /// The nearest floor weapon to whoever walks over it.
    fn walk_over(&mut self) {
        let at = path(&self.player, &["controller", "state"])
            .map_or(Vector3::ZERO, |state| vec3(&state.get("position")));
        let at = at + Vector3::UP * 0.5;
        if !may_reach(&self.drops, at, &self.def, true) {
            return;
        }
        #[cfg(feature = "weapon")]
        {
            let arsenal = as_object(&self.arsenal());
            crate::weapon_ticks::pickup::take_for(
                &mut self.drops,
                arsenal,
                at,
                int(self.id),
                &self.def,
            );
            return;
        }
        #[cfg(not(feature = "weapon"))]
        let args = [
            self.arsenal(),
            at.to_variant(),
            self.id.clone(),
            self.def.clone(),
        ];
        #[cfg(not(feature = "weapon"))]
        self.drops.call("take_for", &args);
    }

    fn prompt(&mut self) -> AnyDictionary {
        let at = self.muzzle();
        if !may_reach(&self.drops, vec3(&at), &self.def, false) {
            return crate::any_dict::no_dict();
        }
        #[cfg(feature = "weapon")]
        {
            let arsenal = as_object(&self.arsenal());
            let team = int(&self.team());
            return crate::weapon_ticks::pickup::prompt(
                &mut self.drops,
                arsenal,
                vec3(&at),
                vec3(&self.aim),
                &self.def,
                team,
            )
            .to_variant()
            .to();
        }
        #[cfg(not(feature = "weapon"))]
        let args = [
            self.arsenal(),
            at,
            self.aim.clone(),
            self.def.clone(),
            self.team(),
        ];
        #[cfg(not(feature = "weapon"))]
        {
            let info = self.drops.call("prompt_for", &args);
            info.try_to().unwrap_or_else(|_| crate::any_dict::no_dict())
        }
    }

    fn take(&mut self, replace: bool) {
        #[cfg(feature = "weapon")]
        {
            let arsenal = as_object(&self.arsenal());
            let at = vec3(&self.muzzle());
            crate::weapon_ticks::pickup::use_key(
                &mut self.drops,
                arsenal,
                at,
                vec3(&self.aim),
                int(self.id),
                &self.def,
                replace,
            );
        }
        #[cfg(not(feature = "weapon"))]
        let args = [
            self.arsenal(),
            self.muzzle(),
            self.aim.clone(),
            self.id.clone(),
            self.def.clone(),
            replace.to_variant(),
        ];
        #[cfg(not(feature = "weapon"))]
        self.drops.call("use", &args);
    }

    /// The use key's tick: a tap takes, a hold swaps. Whether the key is busy.
    fn use_step(&mut self, pressed: bool) -> bool {
        let Some(mut key) = self.key("use_keys", "_use_key") else {
            return false;
        };
        #[cfg(feature = "weapon")]
        if USE_KEY.extends(&key) && USE_KEY.own(&key) == 0 {
            let who = Vector2i::new(int(self.id) as i32, int(&self.team()) as i32);
            return GSSimWeaponKeys {}.use_key(
                key,
                self.drops.clone(),
                as_object(&self.arsenal()),
                vec3(&self.muzzle()),
                vec3(&self.aim),
                who,
                pressed,
                self.step_time(),
                as_object(&self.def),
            );
        }
        let args = [
            self.drops.to_variant(),
            self.arsenal(),
            self.muzzle(),
            self.aim.clone(),
            self.id.clone(),
            pressed.to_variant(),
            self.step_time().to_variant(),
            self.def.clone(),
            self.team(),
        ];
        key.call("step", &args).booleanize()
    }

    fn step_time(&mut self) -> f64 {
        float(&self.game.call("get_physics_process_delta_time", &[]))
    }

    /// A tap that found nothing looks again for a moment, so a press just before the gun is in reach still takes it.
    fn retry(&mut self, before: i64, edge: bool) {
        let table = self.game.get("use_retry");
        let forget = |id: &Variant| {
            table.call("erase", std::slice::from_ref(id));
        };
        if self.takes() != before {
            forget(self.id);
            return;
        }
        if edge {
            return;
        }
        let left = float(&table.call("get", std::slice::from_ref(self.id))) - self.step_time();
        if left <= 0.0 || self.arsenal().is_nil() {
            forget(self.id);
            return;
        }
        table.call("set", &[self.id.clone(), left.to_variant()]);
        if self.count() == 0 {
            return;
        }
        let info = self.prompt();
        let value = |key: &str| info.get(&key.to_variant());
        if info.is_empty() || value("can_take").is_some_and(|can| !can.booleanize()) {
            return;
        }
        if value("mode").is_some_and(|mode| mode.stringify() == "ammo")
            || value("hold").is_some_and(|hold| hold.booleanize())
        {
            forget(self.id);
            return;
        }
        self.take(false);
        if self.takes() != before {
            forget(self.id);
        }
    }
}

fn press_map(io: &mut Gd<Object>, player: &Gd<Object>, id: &Variant) -> bool {
    #[cfg(feature = "movers")]
    return crate::fc_map_use::press(io, player, int(id));
    #[cfg(not(feature = "movers"))]
    io.call("press_for", &[player.to_variant(), id.clone()])
        .booleanize()
}

/// Player `id`'s drop and use keys for the tick, `buttons` its command's.
pub(super) fn input(
    game: &mut Gd<Object>,
    id: &Variant,
    player: &Gd<Object>,
    fire: &Gd<Object>,
    buttons: i64,
) {
    if !game.get("is_authority").booleanize() {
        return;
    }
    let mut held = buttons & DROP != 0;
    let was = has(game, "drop_held", id);
    hold(game, "drop_held", id, held, was);
    let mut use_now = buttons & USE != 0;
    let mut used = has(game, "use_held", id);
    hold(game, "use_held", id, use_now, used);
    let mut map_io = object(game, "map_io");
    if used
        && !use_now
        && let Some(io) = &mut map_io
    {
        #[cfg(feature = "movers")]
        crate::fc_map_use::release(io, int(id));
        #[cfg(not(feature = "movers"))]
        io.call("release_for", std::slice::from_ref(id));
    }
    let Some(wiring) = object(game, "FcWeaponDropWiring") else {
        return;
    };
    if !held {
        if was {
            let kept = meta(game, SWALLOWED, false);
            if !kept.is_nil() {
                kept.call("erase", std::slice::from_ref(id));
            }
        }
    } else if !was
        && let Some(flags) = object(&wiring, "FcFlagCarry")
        && super::flags::try_drop(&flags, game, int(id), player)
    {
        swallow(game, id);
        return;
    }
    if use_now
        && !used
        && let Some(io) = &mut map_io
        && press_map(io, player, id)
    {
        return;
    }
    let Some(drops) = object(game, "weapon_drops") else {
        return;
    };
    if !drops_allowed(game) {
        return;
    }
    if (held || use_now || used) && pin_held(player) {
        if held {
            swallow(game, id);
        }
        use_now = false;
        used = false;
    }
    let auto = object(&drops, "rules").is_some_and(|rules| rules.get("auto_pickup").booleanize());
    let quiet = !held && !was && !use_now && !used && !has(game, "use_retry", id);
    let mut hand = Hand {
        id,
        player: player.clone(),
        drops,
        def: Variant::nil(),
        aim: Variant::nil(),
        wiring,
        game,
    };
    if quiet && (!auto || hand.count() == 0) {
        return;
    }
    hand.def = class_def(hand.game, id);
    if quiet && hand.wiring.get("idle_keys_skip").booleanize() {
        hand.walk_over();
        return;
    }
    held = held && !swallowed(hand.game, id);
    drop_step(&mut hand, held);
    if buttons & DROP != 0 && !was {
        return;
    }
    hand.aim = super::who::command_aim(&fire).to_variant();
    use_keys(&mut hand, use_now, used, auto);
}

/// The class a player plays, whose rules say which guns it may take.
pub(crate) fn class_def(game: &Gd<Object>, id: &Variant) -> Variant {
    static MANAGER: Stock = Stock::new("gs_player_class_manager.gd", &["def_of", "class_of"]);
    static CATALOGUE: Stock = Stock::new(
        "gs_player_class_catalogue.gd",
        &["get_class_def", "_ensure_built"],
    );
    let Some(mut classes) = path(game, &["player_stack", "classes"]) else {
        return Variant::nil();
    };
    let key = id.stringify();
    if !MANAGER.extends(&classes)
        || MANAGER.own(&classes) != 0
        || object(&classes, "catalogue")
            .is_some_and(|cat| !CATALOGUE.extends(&cat) || CATALOGUE.own(&cat) != 0)
    {
        return classes.call("def_of", &vslice![key]);
    }
    let Some(mut catalogue) = object(&classes, "catalogue") else {
        return Variant::nil();
    };
    let current = dict(&classes, "_current")
        .get(&key)
        .unwrap_or_else(|| StringName::default().to_variant());
    let rows = dict(&catalogue, "_by_id");
    if !catalogue.get("_built").booleanize()
        || catalogue
            .get("classes")
            .to::<godot::builtin::AnyArray>()
            .len()
            != rows.len()
    {
        return catalogue.call("get_class_def", &vslice![current]);
    }
    rows.get(&current).unwrap_or_default()
}

/// The drop key's tick: a tap drops, a hold throws.
fn drop_step(hand: &mut Hand, down: bool) {
    let velocity = path(&hand.player, &["controller", "state"])
        .map_or(Vector3::ZERO, |state| vec3(&state.get("velocity")));
    let Some(mut key) = hand.key("drop_keys", "_drop_key") else {
        return;
    };
    #[cfg(feature = "weapon")]
    if DROP_KEY.extends(&key) && DROP_KEY.own(&key) == 0 {
        GSSimWeaponKeys {}.drop_key(
            key,
            hand.drops.clone(),
            as_object(&hand.arsenal()),
            vec3(&hand.muzzle()),
            super::who::player_aim(&hand.player),
            int(hand.id),
            down,
            hand.step_time(),
            as_object(&hand.def),
            velocity,
        );
        return;
    }
    let args = [
        hand.drops.to_variant(),
        hand.arsenal(),
        hand.muzzle(),
        super::who::player_aim(&hand.player).to_variant(),
        hand.id.clone(),
        down.to_variant(),
        hand.step_time().to_variant(),
        hand.def.clone(),
        velocity.to_variant(),
    ];
    key.call("step", &args);
}

fn use_keys(hand: &mut Hand, use_now: bool, used: bool, auto: bool) {
    let before = hand.takes();
    hand.drops.set_meta(USER, hand.id);
    let edge = use_now && !used;
    let wait = float(&hand.wiring.get("use_retry_sec"));
    if edge && wait > 0.0 {
        hand.game
            .get("use_retry")
            .call("set", &[hand.id.clone(), wait.to_variant()]);
    }
    let replaces = hand.wiring.get("tap_replaces_full").booleanize();
    let mut tapped = crate::any_dict::no_dict();
    if replaces
        && used
        && !use_now
        && hand
            .key("use_keys", "_use_key")
            .and_then(|key| object(&key, "hold"))
            .is_some_and(holding)
        && hand.count() > 0
    {
        tapped = hand.prompt();
    }
    let busy = hand.use_step(use_now);
    if full_same_gun(replaces, &tapped) && hand.takes() == before {
        hand.take(true);
    }
    if has(hand.game, "use_retry", hand.id) {
        hand.retry(before, edge);
    }
    if !busy && auto && hand.count() > 0 {
        hand.walk_over();
    }
    hand.drops.set_meta(USER, &0_i64.to_variant());
}
