//! `GSSimRosterSetup`: the loops over the thinking bots' own objects before their brains run, and over the firing bots'
//! weapons, for Fatal Contact's `fc_bot_coast.gd`. A brain is made by the script it is handed (`FcBots.make_brain`), once a bot.

use crate::bot_recoil::{BotRecoil, ROW};
use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

/// Plan flags of `GSSimBotContacts.setup_plan`: a brain or settings the plan does not know, settings behind the base.
const FRESH: u8 = 1;
const SYNC: i64 = 2;
/// Its acts: the brain entered in the world's, the settings synced, the team job assigned.
const ACT_ENTER: u8 = 1;
const ACT_SYNC: u8 = 2;
const ACT_ASSIGN: u8 = 4;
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
    teleported, t_me, t_world, player_id, controller, state, yaw, pitch, position, ride_ended, set, sync, assign, profile,
    persona_bias,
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
    /// The bots that press nothing this tick: no body, no brain slot free, no contact row.
    standing: Vec<i32>,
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
    /// turns each thinking bot's view back by its recoil. A bot with no brain, or one dealt before [param epoch], gets one from
    /// [param make], called with its row in row order; one it answers false for, or without a body, is in [method standing].
    /// False when [param got] is no such answer.
    #[func(gd_self)]
    pub(crate) fn begin(
        this: Gd<Self>,
        got: PackedFloat64Array,
        minds: AnyArray,
        players: AnyArray,
        epoch: i64,
        make: Callable,
    ) -> bool {
        Self::begin_with(&this, got, minds, players, epoch, |i| {
            make.call(&[(i as i64).to_variant()]).booleanize()
        })
    }

    /// The coasting bots of the last [method begin].
    #[func]
    pub(crate) fn coasting(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterSetup.coasting");
        PackedInt32Array::from(&self.coasting[..])
    }

    /// The firing ones among them; after [method recoil], the rows it had numbers for.
    #[func]
    pub(crate) fn firing(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterSetup.firing");
        PackedInt32Array::from(&self.firing[..])
    }

    /// The bots whose brains run.
    #[func]
    pub(crate) fn thinking(&self) -> Array<i64> {
        crate::calls::hit("GSSimRosterSetup.thinking");
        self.thinking.iter().copied().collect()
    }

    /// The bots that press nothing this tick, of the last [method begin] and [method gather].
    #[func]
    pub(crate) fn standing(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterSetup.standing");
        PackedInt32Array::from(&self.standing[..])
    }

    /// The recoil numbers of the bots at [param rows], for `GSSimBotTable`; [method firing] lists the rows that had any.
    /// [param control] below 0 takes each bot's share from its preset.
    #[func]
    pub(crate) fn recoil(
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

    /// Reads the thinking bots for `GSSimBotContacts.setup_plan` and `setup_views` ([method ids], [method rows],
    /// [method flags], [method turns], [method last]) and marks their brains planned for [param gen]. [param table] gives the
    /// contact row by player id; a bot that is not in it moves from [method thinking] to [method standing].
    #[func]
    pub(crate) fn gather(
        &mut self,
        minds: AnyArray,
        players: AnyArray,
        table: Gd<crate::bot_contact_table::GSSimBotContactTable>,
        plan: i64,
    ) {
        crate::calls::hit("GSSimRosterSetup.gather");
        self.ids.clear();
        self.rows.clear();
        self.flags.clear();
        self.turns.clear();
        self.last.clear();
        let mut held = Vec::with_capacity(self.thinking.len());
        for i in std::mem::take(&mut self.thinking) {
            let found = pair(&minds, &players, i as usize).and_then(|(mind, bot)| {
                let id = field::<i64>(&bot, &self.k.player_id)?;
                let row = table.bind().row_of(id);
                (row >= 0).then_some((mind, bot, id, row))
            });
            let Some((mind, bot, id, row)) = found else {
                self.standing.push(i as i32);
                continue;
            };
            self.thinking.push(i);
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
    }

    /// Takes the brain steps [param acts] (`GSSimBotContacts.setup_plan`'s answer; all of them when it has no answer) for the
    /// bots of the last [method gather]: a brain entered in [param brains], its settings synced, its team job asked of
    /// [param objective] (null: no team jobs) on its team in [param teams], the contact table's.
    #[func]
    pub(crate) fn run_plan(
        &self,
        acts: PackedByteArray,
        minds: AnyArray,
        brains: AnyDictionary,
        objective: Option<Gd<Object>>,
        teams: PackedInt32Array,
    ) {
        crate::calls::hit("GSSimRosterSetup.run_plan");
        let k = &self.k;
        let acts = acts.as_slice();
        let told = acts.len() == self.thinking.len();
        let brains = brains.to_variant();
        let mut objective = objective;
        for (at, &i) in self.thinking.iter().enumerate() {
            let act = if told {
                acts[at]
            } else {
                ACT_ENTER | ACT_SYNC | ACT_ASSIGN
            };
            if act == 0 {
                continue;
            }
            let Some(mind) = minds
                .get(i as usize)
                .and_then(|v| v.try_to::<Gd<Object>>().ok())
            else {
                continue;
            };
            let id = i64::from(self.ids[at]).to_variant();
            let brain = mind.get(&k.brain);
            if act & ACT_ENTER != 0 {
                brains.call(&k.set, &[id.clone(), brain.clone()]);
            }
            if act & ACT_SYNC != 0
                && let Some(mut settings) = field::<Gd<Object>>(&mind, &k.settings)
            {
                settings.call(&k.sync, &[]);
            }
            let team = teams.get(self.rows[at] as usize).unwrap_or(0);
            if act & ACT_ASSIGN != 0
                && team > 0
                && let Some(objective) = &mut objective
                && let Ok(brain) = brain.try_to::<Gd<Object>>()
                && let Some(settings) = field::<Gd<Object>>(&brain, &k.settings)
            {
                let (profile, bias) = (settings.get(&k.profile), mind.get(&k.persona_bias));
                objective.call(&k.assign, &[id, team.to_variant(), profile, bias]);
            }
        }
    }

    /// The player ids of the last [method gather].
    #[func]
    pub(crate) fn ids(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterSetup.ids");
        PackedInt32Array::from(&self.ids[..])
    }

    /// Their contact rows.
    #[func]
    pub(crate) fn rows(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterSetup.rows");
        PackedInt32Array::from(&self.rows[..])
    }

    /// Their plan flags.
    #[func]
    pub(crate) fn flags(&self) -> PackedByteArray {
        crate::calls::hit("GSSimRosterSetup.flags");
        PackedByteArray::from(&self.flags[..])
    }

    /// Three values a bot: 1 to turn its view, the yaw, the pitch.
    #[func]
    pub(crate) fn turns(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimRosterSetup.turns");
        PackedFloat64Array::from(&self.turns[..])
    }

    /// Where each stood at its last think; infinite for one that rides.
    #[func]
    pub(crate) fn last(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimRosterSetup.last");
        PackedVector3Array::from(&self.last[..])
    }

    /// Ends the setup of the bots of the last [method gather]: [param hops] says who teleported, [param views] are the
    /// contact table's.
    #[func]
    pub(crate) fn done(
        &self,
        minds: AnyArray,
        hops: PackedByteArray,
        views: AnyArray,
        world: Gd<Object>,
    ) {
        crate::calls::hit("GSSimRosterSetup.done");
        let k = &self.k;
        let world = world.to_variant();
        for ((&i, &hop), &row) in self.thinking.iter().zip(hops.as_slice()).zip(&self.rows) {
            let mind = minds
                .get(i as usize)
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
    /// Row `row` of a thinking bot: its recoil turn written, and whether its brain stands; none without a body.
    fn kept(
        &self,
        minds: &AnyArray,
        players: &AnyArray,
        i: usize,
        row: &[f64; THINKS],
        epoch: i64,
    ) -> Option<bool> {
        let k = &self.k;
        let (mut mind, _) = pair(minds, players, i)?;
        put(
            &mut mind,
            &k.recoil_comp,
            Vector2::new(row[1] as f32, row[2] as f32),
        );
        let dealt: i64 = field(&mind, &k.persona_epoch).unwrap_or(0);
        Some(!mind.get(&k.brain).is_nil() && (dealt < 0 || dealt == epoch))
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
                    crate::fps_state::field::<f64>(&s, "yaw")? + f64::from(comp.x),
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

impl GSSimRosterSetup {
    /// [method begin] with `make` in Rust: nothing is held while it runs, as it builds a brain with the game's scripts.
    pub(crate) fn begin_with(
        this: &Gd<Self>,
        got: PackedFloat64Array,
        minds: AnyArray,
        players: AnyArray,
        epoch: i64,
        mut make: impl FnMut(usize) -> bool,
    ) -> bool {
        crate::calls::hit("GSSimRosterSetup.begin");
        let mut this = this.clone();
        {
            let mut this = this.bind_mut();
            this.coasting.clear();
            this.firing.clear();
            this.thinking.clear();
            this.standing.clear();
        }
        let got = got.as_slice();
        if got.len() < 2 {
            return false;
        }
        let (coasts, fires) = (got[0] as usize, got[1] as usize);
        let Some(rows) = got.get(coasts.saturating_add(fires).saturating_add(2)..) else {
            return false;
        };
        let listed = &got[2..2 + coasts + fires];
        {
            let mut this = this.bind_mut();
            this.coasting
                .extend(listed[..coasts].iter().map(|i| *i as i32));
            this.firing
                .extend(listed[coasts..].iter().map(|i| *i as i32));
        }
        for row in rows.as_chunks::<THINKS>().0 {
            let i = row[0] as usize;
            let kept = this.bind().kept(&minds, &players, i, row, epoch);
            let ready = match kept {
                Some(true) => true,
                Some(false) => make(i),
                None => false,
            };
            if ready {
                this.bind_mut().thinking.push(i as i64);
            } else {
                this.bind_mut().standing.push(i as i32);
            }
        }
        true
    }
}
