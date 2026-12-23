//! `GSSimRosterSetup`: the loops over the thinking bots' own objects before their brains run, and over the firing bots'
//! weapons. Fatal Contact's `fc_bot_coast.gd` (`_begin_resident`, `_setup_all`, `_setup_brains`) is the specification.

use crate::bot_recoil::{BotRecoil, ROW};
use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

/// Plan flags of `GSSimBotContacts.setup_plan`: a brain or settings the plan does not know, settings behind the base.
const FRESH: u8 = 1;
const SYNC: i64 = 2;
/// Values of one thinking row of `GSSimBotTable.begin`: the bot, its recoil yaw and pitch.
const THINKS: usize = 3;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}

names! {
    recoil_comp, brain, persona_epoch, plan_brain, plan_gen, plan_sync, settings, settings_gen, ride, last_position,
    teleported, t_me, t_world, player_id, controller, state, yaw, pitch, position, ride_ended,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRosterSetup {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = BotRecoil::new())]
    weapons: BotRecoil,
    coasting: Vec<i32>,
    firing: Vec<i32>,
    thinking: Vec<i64>,
    ids: Vec<i32>,
    rows: Vec<i32>,
    flags: Vec<u8>,
    turns: Vec<f64>,
    last: Vec<Vector3>,
}

#[godot_api]
impl GSSimRosterSetup {
    /// The share of the recoil a bot pulls back against by preset name, and the preset of a bot without one.
    #[func]
    fn set_shares(&mut self, shares: AnyDictionary, preset: Variant) {
        crate::calls::hit("GSSimRosterSetup.set_shares");
        self.weapons.set_shares(shares, preset);
    }

    /// Takes apart [param got], `GSSimBotTable.begin`'s answer ([method coasting], [method firing], [method thinking]), and
    /// turns each thinking bot's view back by its recoil. False when a thinking bot has no body, no brain, or one dealt
    /// before [param epoch]: the script then walks them, as brains are made in row order.
    #[func]
    fn begin(
        &mut self,
        got: PackedFloat64Array,
        minds: AnyArray,
        players: AnyArray,
        epoch: i64,
    ) -> bool {
        crate::calls::hit("GSSimRosterSetup.begin");
        self.coasting.clear();
        self.firing.clear();
        self.thinking.clear();
        let got = got.as_slice();
        if got.len() < 2 {
            return false;
        }
        let (coasts, fires) = (got[0] as usize, got[1] as usize);
        let Some(rows) = got.get(coasts.saturating_add(fires).saturating_add(2)..) else {
            return false;
        };
        let listed = &got[2..2 + coasts + fires];
        self.coasting
            .extend(listed[..coasts].iter().map(|i| *i as i32));
        self.firing
            .extend(listed[coasts..].iter().map(|i| *i as i32));
        for row in rows.as_chunks::<THINKS>().0 {
            let i = row[0] as usize;
            if !self.kept(&minds, &players, i, row, epoch) {
                self.thinking.clear();
                return false;
            }
            self.thinking.push(i as i64);
        }
        true
    }

    /// The coasting bots of the last [method begin].
    #[func]
    fn coasting(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterSetup.coasting");
        PackedInt32Array::from(&self.coasting[..])
    }

    /// The firing ones among them; after [method recoil], the rows it had numbers for.
    #[func]
    fn firing(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterSetup.firing");
        PackedInt32Array::from(&self.firing[..])
    }

    /// The bots whose brains run.
    #[func]
    fn thinking(&self) -> Array<i64> {
        crate::calls::hit("GSSimRosterSetup.thinking");
        self.thinking.iter().copied().collect()
    }

    /// The recoil numbers of the bots at [param rows], for `GSSimBotTable`; [method firing] lists the rows that had any.
    /// [param control] below 0 takes each bot's share from its preset.
    #[func]
    fn recoil(
        &mut self,
        minds: AnyArray,
        players: AnyArray,
        rows: PackedInt32Array,
        control: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimRosterSetup.recoil");
        self.firing.clear();
        let mut out = Vec::with_capacity(rows.len() * ROW);
        for &i in rows.as_slice() {
            let Some((mind, bot)) = pair(&minds, &players, i as usize) else {
                continue;
            };
            if let Some(row) = self.weapons.row(&bot, &mind, control) {
                self.firing.push(i);
                out.extend(row);
            }
        }
        PackedFloat64Array::from(&out[..])
    }

    /// Reads the [param setting] bots for `GSSimBotContacts.setup_plan` and `setup_views` ([method ids], [method rows],
    /// [method flags], [method turns], [method last]) and marks their brains planned for [param gen]. [param index] is the
    /// contact table's row by player id. False, with nothing written, when a bot is not in it.
    #[func]
    fn gather(
        &mut self,
        minds: AnyArray,
        players: AnyArray,
        setting: AnyArray,
        index: AnyDictionary,
        plan: i64,
    ) -> bool {
        crate::calls::hit("GSSimRosterSetup.gather");
        let n = setting.len();
        self.ids.clear();
        self.rows.clear();
        self.flags.clear();
        self.turns.clear();
        self.last.clear();
        let mut held = Vec::with_capacity(n);
        for i in setting.iter_shared() {
            let found = i
                .try_to::<i64>()
                .ok()
                .and_then(|i| pair(&minds, &players, i as usize));
            let Some((mind, bot)) = found else {
                return false;
            };
            let Some(id) = field::<i64>(&bot, &self.k.player_id) else {
                return false;
            };
            let row = index
                .get(id)
                .and_then(|v| v.try_to::<i64>().ok())
                .unwrap_or(-1);
            if row < 0 {
                return false;
            }
            self.ids.push(id as i32);
            self.rows.push(row as i32);
            held.push((mind, bot));
        }
        for (mind, bot) in &mut held {
            let flags = self.plan(mind, plan);
            self.flags.push(flags);
            let turn = self.turn(mind, bot);
            self.turns.extend(turn);
            let k = &self.k;
            self.last.push(if mind.get(&k.ride).is_nil() {
                field(mind, &k.last_position).unwrap_or(Vector3::ZERO)
            } else {
                Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY)
            });
        }
        true
    }

    /// The player ids of the last [method gather].
    #[func]
    fn ids(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterSetup.ids");
        PackedInt32Array::from(&self.ids[..])
    }

    /// Their contact rows.
    #[func]
    fn rows(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterSetup.rows");
        PackedInt32Array::from(&self.rows[..])
    }

    /// Their plan flags.
    #[func]
    fn flags(&self) -> PackedByteArray {
        crate::calls::hit("GSSimRosterSetup.flags");
        PackedByteArray::from(&self.flags[..])
    }

    /// Three values a bot: 1 to turn its view, the yaw, the pitch.
    #[func]
    fn turns(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimRosterSetup.turns");
        PackedFloat64Array::from(&self.turns[..])
    }

    /// Where each stood at its last think; infinite for one that rides.
    #[func]
    fn last(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimRosterSetup.last");
        PackedVector3Array::from(&self.last[..])
    }

    /// `FcBots.setup_done` for the bots of the last [method gather]: [param hops] says who teleported, [param views] are the
    /// contact table's.
    #[func]
    fn done(
        &self,
        minds: AnyArray,
        setting: AnyArray,
        hops: PackedByteArray,
        views: AnyArray,
        world: Gd<Object>,
    ) {
        crate::calls::hit("GSSimRosterSetup.done");
        let k = &self.k;
        let world = world.to_variant();
        for ((i, &hop), &row) in setting.iter_shared().zip(hops.as_slice()).zip(&self.rows) {
            let mind = i
                .try_to::<i64>()
                .ok()
                .and_then(|i| minds.get(i as usize))
                .and_then(|v| v.try_to::<Gd<Object>>().ok());
            let me = views
                .get(row as usize)
                .and_then(|v| v.try_to::<Gd<Object>>().ok());
            let (Some(mut mind), Some(me)) = (mind, me) else {
                continue;
            };
            put(&mut mind, &k.teleported, hop != 0);
            if hop != 0
                && let Some(mut brain) = field::<Gd<Object>>(&mind, &k.brain)
            {
                brain.call(&k.ride_ended, &[true.to_variant()]);
            }
            mind.set(&k.last_position, &me.get(&k.position));
            mind.set(&k.t_me, &me.to_variant());
            mind.set(&k.t_world, &world);
        }
    }
}

impl GSSimRosterSetup {
    /// Row `row` of a thinking bot: its recoil turn written, and whether its brain stands.
    fn kept(
        &self,
        minds: &AnyArray,
        players: &AnyArray,
        i: usize,
        row: &[f64; THINKS],
        epoch: i64,
    ) -> bool {
        let k = &self.k;
        let Some((mut mind, _)) = pair(minds, players, i) else {
            return false;
        };
        put(
            &mut mind,
            &k.recoil_comp,
            Vector2::new(row[1] as f32, row[2] as f32),
        );
        let dealt: i64 = field(&mind, &k.persona_epoch).unwrap_or(0);
        !mind.get(&k.brain).is_nil() && (dealt < 0 || dealt == epoch)
    }

    /// The plan flags of `mind`, its brain and `gen` noted as planned.
    fn plan(&self, mind: &mut Gd<Object>, plan: i64) -> u8 {
        let k = &self.k;
        let brain = mind.get(&k.brain);
        let planned = mind.get(&k.plan_brain);
        let mut fresh = 0;
        if brain.object_id_unchecked() != planned.object_id_unchecked()
            || field::<i64>(mind, &k.plan_gen) != Some(plan)
        {
            fresh = FRESH;
            mind.set(&k.plan_brain, &brain);
            put(mind, &k.plan_gen, plan);
            let behind = !mind.get(&k.settings).is_nil()
                && field::<i64>(mind, &k.settings_gen) != Some(plan);
            put(mind, &k.plan_sync, if behind { SYNC } else { 0 });
        }
        fresh | field::<i64>(mind, &k.plan_sync).unwrap_or(0) as u8
    }

    /// The view `mind`'s recoil turn leaves `bot` with, for `setup_views`.
    fn turn(&self, mind: &Gd<Object>, bot: &Gd<Object>) -> [f64; 3] {
        let k = &self.k;
        let comp: Vector2 = field(mind, &k.recoil_comp).unwrap_or(Vector2::ZERO);
        if comp == Vector2::ZERO {
            return [0.0; 3];
        }
        field::<Gd<Object>>(bot, &k.controller)
            .and_then(|c| field::<Gd<Object>>(&c, &k.state))
            .and_then(|s| {
                Some([
                    1.0,
                    field::<f64>(&s, &k.yaw)? + f64::from(comp.x),
                    field::<f64>(&s, &k.pitch)? + f64::from(comp.y),
                ])
            })
            .unwrap_or([0.0; 3])
    }
}

/// The mind and the player at `i`.
fn pair(minds: &AnyArray, players: &AnyArray, i: usize) -> Option<(Gd<Object>, Gd<Object>)> {
    Some((minds.get(i)?.try_to().ok()?, players.get(i)?.try_to().ok()?))
}
