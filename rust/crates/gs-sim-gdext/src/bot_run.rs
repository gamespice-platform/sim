//! A tick's think of every bot in one call (gs-bot's `GSBotThinkAll.run_rows`): what the world, the drops and the
//! objective are this tick, then the seats' own steps in order.

use godot::builtin::AnyArray;
use godot::global::is_same;
use godot::prelude::*;

use crate::bot_seats::{GSSimBotSeats, WORD_PLAIN, WORD_TOLD};
use crate::bots::GSSimBotSenses;
use crate::names::{held, names, read, write};

type Obj = Gd<Object>;

names!(Names {
    active,
    at,
    audit,
    audit_stale,
    batched,
    capture = "_capture",
    carrier = "_carrier",
    clear,
    drop_table,
    enabled,
    flag = "_flag",
    flags,
    floats,
    get,
    home = "_home",
    ids,
    known = "_known",
    last_sound,
    moved,
    muster,
    objective,
    on,
    packed,
    pair_sight_on,
    point,
    point_owner,
    point_radius,
    projectile_speed,
    prune_sight_blockers,
    ready = "_ready",
    resize,
    roles_rev,
    rows,
    rows_plain,
    say = "_say",
    scan_every,
    senses,
    sight_callable,
    sight_stamp,
    sound_rows,
    state = "_state",
    table,
    velocities,
    version,
    walkable_near,
    warn_stale = "_warn_stale",
    waypoints,
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// gs-bot's scripts, whose statics and hooks a tick reads.
struct Scripts {
    lib: Obj,
    profile: Obj,
    clock: Obj,
    brain: Obj,
    intent: Obj,
    objective: InstanceId,
    muster: InstanceId,
    vouch: Callable,
}

/// What [`GSSimBotSeats::run_rows`] keeps between ticks.
#[derive(Default)]
pub(crate) struct Run {
    scripts: Option<Scripts>,
    /// The row a brain's own `batch_row` writes in, shared with script.
    row: Variant,
    drops: Drops,
}

/// The drop table the seats last heard of. `rev` moves whenever a brain would take the drops over again.
#[derive(Default)]
struct Drops {
    rev: i64,
    handed: Option<i64>,
    packed: Variant,
    table: Option<InstanceId>,
    version: i64,
}

impl Drops {
    /// The stamp of `drops`; -1 without a table.
    fn stamp(&mut self, k: &Names, drops: Option<&Obj>) -> i64 {
        let Some(drops) = drops else {
            return -1;
        };
        let packed = drops.get(&k.packed);
        let (table, version) = (Some(drops.instance_id()), read::<i64>(drops, &k.version));
        let same = if packed.is_nil() {
            self.packed.is_nil() && table == self.table && version == self.version
        } else {
            is_same(&packed, &self.packed)
        };
        if !same {
            (self.packed, self.table, self.version) = (packed, table, version);
            self.rev += 1;
        }
        self.rev
    }
}

fn num(of: &Obj, name: &StringName) -> f64 {
    of.get(name).try_to_relaxed().unwrap_or(0.0)
}

fn asked<T: FromGodot + Default>(of: &mut Obj, name: &StringName) -> T {
    of.call(name, &[]).try_to().unwrap_or_default()
}

fn asked_object(of: &mut Obj, name: &StringName, args: &[Variant]) -> Option<Obj> {
    of.call(name, args).try_to::<Option<Obj>>().ok().flatten()
}

fn is_class(of: &Obj, script: InstanceId) -> bool {
    of.get_script().is_some_and(|s| s.instance_id() == script)
}

/// Adds `more` to a script's static counter.
fn count(script: &mut Obj, name: &StringName, more: i64) {
    if more > 0 {
        let sum = read::<i64>(script, name) + more;
        write(script, name, sum);
    }
}

#[godot_api(secondary)]
impl GSSimBotSeats {
    /// Once, before [`Self::run_rows`]: gs-bot's scripts, and `vouch`, asked of a brain whose class or job clock
    /// overrides what a seat does.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn run_use(
        &mut self,
        lib: Obj,
        profile: Obj,
        clock: Obj,
        brain: Obj,
        intent: Obj,
        objective: Obj,
        muster: Obj,
        vouch: Callable,
    ) {
        crate::calls::hit("GSSimBotSeats.run_use");
        let mut row = PackedFloat64Array::new();
        row.resize(crate::think_all::ROW);
        self.run.row = row.to_variant();
        self.run.scripts = Some(Scripts {
            lib,
            profile,
            clock,
            brain,
            intent,
            objective: objective.instance_id(),
            muster: muster.instance_id(),
            vouch,
        });
    }

    /// `GSBotThinkAll.run_rows`: one think at `now` of every brain, whose body `mes` holds row for row. A word per
    /// brain (0 the caller thinks, 1 its intent is in `out`, 2 its mind has it). Main thread only.
    #[func(gd_self)]
    pub(crate) fn run_rows(
        mut this: Gd<Self>,
        brains: AnyArray,
        mes: AnyArray,
        world: Option<Obj>,
        now: f64,
        threads: i64,
        out: AnyArray,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimBotSeats.run_rows");
        NAMES.with(|k| {
            let n = brains.len();
            let mut words = PackedByteArray::new();
            words.resize(n);
            let filled = out.to_variant();
            filled.call(&k.clear, &[]);
            filled.call(&k.resize, &[(n as i64).to_variant()]);
            let Some((mut lib, profile, clock, mut brain, intent, vouch)) =
                this.bind().run.scripts.as_ref().map(|s| {
                    (
                        s.lib.clone(),
                        s.profile.clone(),
                        s.clock.clone(),
                        s.brain.clone(),
                        s.intent.clone(),
                        s.vouch.clone(),
                    )
                })
            else {
                return words;
            };
            let mut say = |why: &str| {
                lib.call(&k.say, &[why.to_variant()]);
            };
            let Some((mut world, table)) = world.and_then(|mut world| {
                let table = asked_object(&mut world, &k.table, &[])?;
                Some((world, table))
            }) else {
                say("the world has no contact table");
                return words;
            };
            world.call(&k.prune_sight_blockers, &[now.to_variant()]);
            let Some(senses) = asked_object(&mut world, &k.senses, &[varray![].to_variant()])
                .and_then(|s| s.try_cast::<GSSimBotSenses>().ok())
            else {
                say("the world has no native scan");
                return words;
            };
            let sounds: PackedFloat64Array = asked(&mut world, &k.sound_rows);
            let pair = asked::<bool>(&mut world, &k.pair_sight_on);
            let sight: i64 = asked(&mut world, &k.sight_stamp);
            let id = world.instance_id().to_i64();
            let drops = asked_object(&mut world, &k.drop_table, &[]);
            let stamp = this.bind_mut().floor_of(k, drops.as_ref());
            let objective: Option<Obj> = held(&world, &k.objective);
            let facts = PackedInt64Array::from([
                read::<i64>(&profile, &k.moved),
                stamp,
                id,
                i64::from(objective.is_some()),
            ]);
            let roles = objective.map_or(-1, |o| Self::objective_due(&mut this, k, &o, &world));
            let per_world = PackedInt64Array::from([
                if pair { 4 } else { 0 },
                sight,
                i64::from(!sounds.is_empty()),
                0,
                id,
                roles,
            ])
            .to_variant();
            let drops = drops.to_variant();
            let flags: PackedInt32Array = read(&table, &k.flags);
            let due = this.bind_mut().rows_due(
                brains.clone(),
                mes.clone(),
                senses.clone(),
                flags.clone(),
                now,
                facts,
            );
            if read::<bool>(&lib, &k.audit) {
                let stale = Self::stale(
                    this.clone(),
                    brains.clone(),
                    mes.clone(),
                    due.clone(),
                    world.clone(),
                    now,
                    per_world.clone(),
                    drops.clone(),
                );
                count(&mut lib, &k.audit_stale, stale.len() as i64);
                if !stale.is_empty() {
                    lib.call(&k.warn_stale, &[brains.to_variant(), stale.to_variant()]);
                }
            }
            let row = this.bind().run.row.clone();
            let gone = Self::ready_due(
                this.clone(),
                brains.clone(),
                mes.clone(),
                due,
                world.clone(),
                now,
                per_world.clone(),
                drops,
                row,
                read::<bool>(&clock, &k.on),
                intent,
                vouch,
                out.clone(),
            );
            let los: Callable = world
                .call(&k.sight_callable, &[])
                .try_to()
                .unwrap_or_else(|_| Callable::invalid());
            let speed = Callable::from_object_method(&world, &k.projectile_speed);
            let tick = PackedFloat64Array::from([
                now,
                sight as f64,
                num(&world, &k.scan_every),
                f64::from(u8::from(pair)),
                asked::<i64>(&mut world, &k.last_sound) as f64,
                threads as f64,
            ]);
            let thought = this.bind_mut().think_due(
                senses.clone(),
                read(&table, &k.floats),
                flags,
                read(&table, &k.velocities),
                los,
                speed,
                sounds,
                tick,
            );
            if thought.len() != 3 {
                for &i in gone.as_slice() {
                    if let Some(word) = words.as_mut_slice().get_mut(i as usize) {
                        *word = WORD_TOLD;
                    }
                }
                return words;
            }
            let plain = thought.at(0).try_to::<PackedByteArray>().map_or(0, |w| {
                w.as_slice().iter().filter(|&&w| w == WORD_PLAIN).count()
            });
            count(&mut brain, &k.batched, plain as i64);
            count(&mut brain, &k.rows_plain, plain as i64);
            // A brain's own `batch_row` may have taken the jobs back.
            let jobs = per_world
                .try_to::<PackedInt64Array>()
                .is_ok_and(|w| w.get(5).is_some_and(|roles| roles >= 0));
            Self::take_told(
                this,
                brains,
                mes,
                world,
                now,
                senses.to_variant(),
                thought,
                gone,
                jobs,
                out,
            )
        })
    }
}

impl GSSimBotSeats {
    /// The drops' stamp; hands them to the seats when it moved.
    fn floor_of(&mut self, k: &Names, drops: Option<&Obj>) -> i64 {
        let stamp = self.run.drops.stamp(k, drops);
        if let Some(drops) = drops
            && self.run.drops.handed != Some(stamp)
        {
            self.run.drops.handed = Some(stamp);
            self.floor_due(
                stamp,
                read(drops, &k.ids),
                read(drops, &k.at),
                read(drops, &k.rows),
            );
        }
        stamp
    }

    /// Hands the seats the objective, so that the minds plan the jobs that fall due. Its roles stamp; -1 when the
    /// jobs are script's: a game's own objective or muster.
    fn objective_due(this: &mut Gd<Self>, k: &Names, o: &Obj, world: &Obj) -> i64 {
        let Some(muster) = held::<Object>(o, &k.muster) else {
            return -1;
        };
        let stock = this
            .bind()
            .run
            .scripts
            .as_ref()
            .is_some_and(|s| is_class(o, s.objective) && is_class(&muster, s.muster));
        if !stock {
            return -1;
        }
        let point: Vector3 = read(o, &k.point);
        let roles: i64 = read(o, &k.roles_rev);
        let facts = PackedFloat64Array::from([
            f64::from(u8::from(read::<bool>(o, &k.active))),
            f64::from(point.x),
            f64::from(point.y),
            f64::from(point.z),
            num(o, &k.point_radius),
            num(o, &k.point_owner),
            roles as f64,
        ]);
        let known: PackedByteArray = read(o, &k.known);
        // GSBotMuster.ready, for every team.
        let waits = read::<bool>(&muster, &k.enabled);
        let ready = muster.get(&k.ready);
        let musters: PackedByteArray = (0..known.len() as i64)
            .map(|team| {
                let gone = !waits
                    || ready
                        .call(&k.get, &[team.to_variant(), true.to_variant()])
                        .booleanize();
                u8::from(!gone)
            })
            .collect();
        this.bind_mut().jobs_due(
            facts,
            musters,
            known,
            read(o, &k.home),
            read(o, &k.flag),
            read(o, &k.capture),
            read(o, &k.state),
            read(o, &k.carrier),
            Callable::from_object_method(world, &k.waypoints),
            Callable::from_object_method(world, &k.walkable_near),
        );
        roles
    }
}
