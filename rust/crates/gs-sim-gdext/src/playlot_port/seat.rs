//! `GSSimPlaylotSeatWire`: `PlaylotPlayerNet`'s copy of its player onto the wire and back.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{child, flag, number, object};
use crate::gs_weapon::GSSimWeaponPull;
use crate::seat::GSSimSeatWire;
use crate::stock::Stock;

type Obj = Gd<Object>;

/// `PlaylotZee.SETTLE_SEC`: how long the drawn gun is quiet before the server's count goes onto it.
const SETTLE_SEC: f64 = 0.6;
/// `PlaylotZee.ROLE_LOCAL`.
const ROLE_LOCAL: i64 = 0;
/// `ZeeWeaponNet.CHARGE_MAX` and `DRAW_MAX`.
const LEVEL_MAX: f64 = 15.0;

/// `PlaylotMultitool.pack`: raised, the mode one up, the fire counter.
const MODE_SHIFT: i64 = 1;
const MODE_MASK: i64 = 0x3F;
const FIRE_SHIFT: i64 = 7;
const FIRE_MASK: i64 = 0xF;

static RIGS: Stock = Stock::new("gs_weapon_rig.gd", &[]);
static ZEE_RIGS: Stock = Stock::new("zee_weapon_rig.gd", &[]);
static MODELS: Stock = Stock::new("zee_world_model.gd", &[]);

fn whole(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to().unwrap_or(0)
}

/// The player's weapon rig, when it has a live one.
fn rig_of(player: &Obj) -> Option<Obj> {
    child(player, "zee_rig").filter(|rig| RIGS.extends(rig) || ZEE_RIGS.extends(rig))
}

/// The movement and the plain marks go through `rows`; the multi-tool and the zee gun are this game's own.
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimPlaylotSeatWire {
    rows: Gd<GSSimSeatWire>,
    weapons: Gd<GSSimWeaponPull>,
}

#[godot_api]
impl IRefCounted for GSSimPlaylotSeatWire {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            rows: GSSimSeatWire::new_gd(),
            weapons: GSSimWeaponPull::new_gd(),
        }
    }
}

#[godot_api]
impl GSSimPlaylotSeatWire {
    /// `GSSimSeatWire`'s tables: what a behaviour says of its player and what a snapshot puts back.
    #[func]
    fn setup(&mut self, pulls: AnyArray, adopts: AnyArray) {
        self.rows.call(
            "setup",
            &[
                pulls.to_variant(),
                VarArray::new().to_variant(),
                adopts.to_variant(),
                VarArray::new().to_variant(),
                false.to_variant(),
            ],
        );
    }

    /// A player onto its behaviour. A rig that has gone leaves the last values: the counter stops, so nothing fires.
    #[func]
    pub(crate) fn pull(&self, mut behaviour: Obj, timer_scale: f64) {
        crate::calls::hit("GSSimPlaylotSeatWire.pull");
        let Some(player) = child(&behaviour, "player") else {
            return;
        };
        self.rows.bind().pull(behaviour.clone(), timer_scale);
        let multi = i64::from(flag(&player, "multi_raised"))
            | ((whole(&player, "multi_mode") + 1) & MODE_MASK) << MODE_SHIFT
            | (whole(&player, "multi_fire") & FIRE_MASK) << FIRE_SHIFT;
        behaviour.set("net_multi", &multi.to_variant());
        if let Some(rig) = rig_of(&player) {
            self.weapons.bind().rig(Some(rig), Some(behaviour));
        }
    }

    /// A snapshot, onto the player it is about.
    #[func]
    pub(crate) fn applied(&self, behaviour: Obj, tick: i64, timer_scale: f64) {
        crate::calls::hit("GSSimPlaylotSeatWire.applied");
        let Some(mut player) = child(&behaviour, "player") else {
            return;
        };
        // A rider was not predicted, so the server's answer is what the client shows.
        let riding = flag(&player, "riding");
        self.rows
            .bind()
            .applied(behaviour.clone(), tick, timer_scale, riding);
        let multi = whole(&behaviour, "net_multi");
        player.set("multi_raised", &(multi & 1 != 0).to_variant());
        player.set(
            "multi_mode",
            &((multi >> MODE_SHIFT & MODE_MASK) - 1).to_variant(),
        );
        player.set(
            "multi_fire",
            &(multi >> FIRE_SHIFT & FIRE_MASK).to_variant(),
        );
        self.held(behaviour.clone());
        correct_drawn(&behaviour, &player);
    }

    /// A frame between snapshots, onto a remote player.
    #[func]
    pub(crate) fn interpolated(&self, behaviour: Obj, timer_scale: f64) {
        crate::calls::hit("GSSimPlaylotSeatWire.interpolated");
        self.rows.bind().interpolated(behaviour, timer_scale);
    }

    /// Somebody's zee weapon as a watcher sees it: the model kicks once per snapshot the fire counter moved in.
    #[func]
    pub(crate) fn held(&self, mut behaviour: Obj) {
        crate::calls::hit("GSSimPlaylotSeatWire.held");
        let model = child(&behaviour, "player")
            .and_then(|player| child(&player, "zee_world"))
            .filter(|model| MODELS.extends(model));
        let seen = whole(&behaviour, "_seen_fire_seq");
        let answer = self.weapons.bind().watch(
            Some(behaviour.clone()),
            model,
            seen,
            false,
            LEVEL_MAX,
            LEVEL_MAX,
        );
        behaviour.set("_seen_fire_seq", &answer.get("seq").unwrap_or_default());
    }
}

/// The owner's own count onto the gun this client draws, once that has been quiet long enough for the server to have
/// heard every shot it fired. Only on a local rig without the authority: watchers have no rig.
fn correct_drawn(behaviour: &Obj, player: &Obj) {
    let Some(rig) = rig_of(player) else { return };
    if flag(&rig, "authority")
        || whole(&rig, "role") != ROLE_LOCAL
        || flag(behaviour, "net_reloading")
        || flag(behaviour, "net_switching")
        || number(&player.get("zee_quiet")).unwrap_or(0.0) < SETTLE_SEC
    {
        return;
    }
    let Some(arsenal) = child(&rig, "arsenal") else {
        return;
    };
    let slot = whole(behaviour, "net_slot");
    if slot != whole(&arsenal, "_current")
        || flag(&arsenal, "_reloading")
        || whole(&arsenal, "_switch_done_tick") >= 0
    {
        return;
    }
    let Some(mut held) = arsenal
        .get("_slots")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|slots| slots.get(&slot.to_variant()))
        .and_then(|held| object(&held))
    else {
        return;
    };
    let Some(def) = child(&held, "def") else {
        return;
    };
    let clip = whole(&def, "magazine");
    let rounds = whole(behaviour, "net_magazine");
    if clip > 0 && whole(&held, "magazine") != rounds {
        held.set("magazine", &rounds.clamp(0, clip).to_variant());
    }
    let pool = def.get("ammo_type");
    let Some(mut ammo) = child(&arsenal, "_ammo") else {
        return;
    };
    if pool.stringify().to_string().is_empty() || flag(&def, "infinite_reserve") {
        return;
    }
    let reserve = whole(behaviour, "net_reserve");
    if ammo
        .call("count", std::slice::from_ref(&pool))
        .try_to::<i64>()
        .unwrap_or(-1)
        != reserve
    {
        ammo.call("set_count", &[pool, reserve.max(0).to_variant()]);
    }
}
