//! What the players ordered and everybody's move: the first half of the tick, and a client's own pieces.

use super::*;
use gs_sim_hunger::{centre, roam, roam_towards, separate};

const BOOST: i64 = 1 << 2;
/// Action, split and eject: the buttons with a rule of their own.
const RULED: i64 = 1 | 1 << 3 | 1 << 4;
/// Every button a command has.
const BUTTONS: i64 = 0xff;

/// The names only this half uses.
struct More {
    last_command: StringName,
    aim: StringName,
    reach: StringName,
    buttons: StringName,
    step: StringName,
    trait_id: StringName,
    predicted: StringName,
    rush: StringName,
    frost: StringName,
}

impl More {
    fn new() -> Self {
        More {
            last_command: "last_command".into(),
            aim: "aim".into(),
            reach: "reach".into(),
            buttons: "buttons".into(),
            step: "move".into(),
            trait_id: "trait_id".into(),
            predicted: "predicted".into(),
            rush: "rush_multiplier".into(),
            frost: "frost_multiplier".into(),
        }
    }
}

/// A `GS2DCommand`'s fields.
#[derive(Clone, Copy, Default)]
struct Told {
    step: Vector2,
    aim: Vector2,
    reach: f64,
    buttons: i64,
}

impl Told {
    fn read(k: &More, from: &Gd<Object>) -> Option<Told> {
        Some(Told {
            step: read(from, &k.step)?,
            aim: read(from, &k.aim)?,
            reach: read(from, &k.reach)?,
            buttons: read(from, &k.buttons)?,
        })
    }

    fn write(&self, k: &More, to: &mut Gd<Object>) {
        to.set(&k.step, &self.step.to_variant());
        to.set(&k.aim, &self.aim.to_variant());
        to.set(&k.reach, &self.reach.to_variant());
        to.set(&k.buttons, &self.buttons.to_variant());
    }

    /// `GS2DCommand.sanitise`: everything in here came from a client.
    fn sane(self, max_reach: f64) -> Told {
        let step = if self.step.x.is_nan() || self.step.y.is_nan() {
            Vector2::ZERO
        } else if self.step.length_squared() > 1.0 {
            self.step.normalized()
        } else {
            self.step
        };
        let aim = if self.aim.x.is_nan()
            || self.aim.y.is_nan()
            || f64::from(self.aim.length_squared()) <= 0.000001
        {
            Vector2::ZERO
        } else {
            self.aim.normalized()
        };
        Told {
            step,
            aim,
            reach: if self.reach.is_nan() {
                0.0
            } else {
                self.reach.clamp(0.0, max_reach)
            },
            buttons: self.buttons & BUTTONS,
        }
    }

    fn order(&self, max_speed: f64) -> Order {
        Order {
            aim: v2(self.aim),
            reach: self.reach,
            boost: self.buttons & BOOST != 0,
            max_speed,
        }
    }
}

/// `HungryWorld._tunables_for`: the top speed with the trait's, a rush's and a frost's share in it.
fn top_speed(
    names: &Names,
    k: &More,
    monster: &Gd<Object>,
    speeds: &AnyDictionary,
    top: f64,
) -> Option<f64> {
    let own: StringName = read(monster, &k.trait_id)?;
    let mut scale: f64 = speeds
        .get(&own.to_variant())
        .or_else(|| speeds.get(&StringName::default().to_variant()))
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or(1.0);
    let flags: i64 = read(monster, &names.flags)?;
    if flags & (RUSH | FROSTED) != 0 {
        let predicted: Gd<Object> = read(monster, &k.predicted)?;
        if flags & RUSH != 0 {
            scale *= read::<f64>(&predicted, &k.rush)?;
        }
        if flags & FROSTED != 0 {
            scale *= read::<f64>(&predicted, &k.frost)?;
        }
    }
    Some(if gs_sim_hunger::near(scale, 1.0) {
        top
    } else {
        top * scale
    })
}

/// A living monster's row for the move, and its pieces.
struct Mover {
    row: [f64; ROW],
    order: Order,
    pieces: AnyArray,
}

fn mover(
    names: &Names,
    k: &More,
    monster: &Gd<Object>,
    speeds: &AnyDictionary,
    top: f64,
) -> Option<Mover> {
    let told = match read::<Option<Gd<Object>>>(monster, &k.last_command)? {
        Some(last) => Told::read(k, &last)?,
        None => Told::default(),
    };
    let pieces: AnyArray = read(monster, &names.pieces)?;
    let mut row = [0.0; ROW];
    row[0] = pieces.len() as f64;
    row[6] = read::<i64>(monster, &names.admin)? as f64;
    Some(Mover {
        row,
        order: told.order(top_speed(names, k, monster, speeds, top)?),
        pieces,
    })
}

/// `HungryMonster.centre` from the pieces themselves.
fn middle(names: &Names, pieces: &AnyArray) -> Option<V2> {
    let mut all = Vec::with_capacity(pieces.len());
    for piece in pieces.iter_shared() {
        let piece = piece.try_to::<Gd<Object>>().ok()?;
        let state: Gd<Object> = read(&piece, &names.state)?;
        all.push(Piece {
            id: 0,
            merge_tick: 0,
            at: v2(read(&state, &names.position)?),
            velocity: V2::ZERO,
            facing: f64::NAN,
            radius: read(&state, &names.radius)?,
            mass: read(&state, &names.mass)?,
            active: true,
            admin: 0,
        });
    }
    Some(centre(&all))
}

/// A monster's whole mass.
fn weight(names: &Names, monster: &Gd<Object>) -> Option<f64> {
    let pieces: AnyArray = read(monster, &names.pieces)?;
    let mut total = 0.0;
    for piece in pieces.iter_shared() {
        let state: Gd<Object> = read(&piece.try_to::<Gd<Object>>().ok()?, &names.state)?;
        total += read::<f64>(&state, &names.mass)?;
    }
    Some(total)
}

#[godot_api(secondary)]
impl GSSimHunger {
    /// Forgets every effect that has run out.
    #[func]
    pub(crate) fn expire(&mut self, monsters: AnyArray, tick: i64) {
        crate::calls::hit("GSSimHunger.expire");
        let names = self.names.get_or_insert_with(Names::new);
        for monster in monsters.iter_shared() {
            let Ok(monster) = monster.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(mut effects) = read::<AnyDictionary>(&monster, &names.effects) else {
                continue;
            };
            if effects.is_empty() {
                continue;
            }
            for flag in effects.keys_array().iter_shared() {
                let until = effects.get(&flag).and_then(|v| v.try_to::<i64>().ok());
                if until.is_some_and(|until| until <= tick) {
                    effects.remove(&flag);
                }
            }
        }
    }

    /// Takes each living monster's command of this tick (`commands`, by id): made safe, compared with the last one and
    /// kept as the last one. A monster without one repeats its last. Pairs of a place in `monsters` and the ruled
    /// buttons it just pressed, for the script to split, throw and eject; none on a client and none from the frozen.
    #[func]
    pub(crate) fn orders(
        &mut self,
        monsters: AnyArray,
        commands: AnyDictionary,
        max_reach: f64,
        authority: bool,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimHunger.orders");
        let names = self.names.get_or_insert_with(Names::new);
        let k = More::new();
        let mut out: Vec<i64> = Vec::new();
        for (at, monster) in monsters.iter_shared().enumerate() {
            let Ok(mut monster) = monster.try_to::<Gd<Object>>() else {
                continue;
            };
            if read::<bool>(&monster, &names.alive) != Some(true) {
                continue;
            }
            let id: i64 = read(&monster, &names.id).unwrap_or_default();
            let given = commands
                .get(&id.to_variant())
                .and_then(|v| v.try_to::<Gd<Object>>().ok());
            let Some(mut given) = given else {
                continue;
            };
            let Some(told) = Told::read(&k, &given) else {
                continue;
            };
            let told = told.sane(max_reach);
            told.write(&k, &mut given);
            let last: Option<Gd<Object>> = read(&monster, &k.last_command).unwrap_or_default();
            let mut before = 0;
            if let Some(mut last) = last {
                before = read(&last, &k.buttons).unwrap_or_default();
                told.write(&k, &mut last);
            } else {
                monster.set(&k.last_command, &crate::command_copy::of(&given));
            }
            let pressed = told.buttons & !before & RULED;
            let admin: i64 = read(&monster, &names.admin).unwrap_or_default();
            if authority && pressed != 0 && admin & FREEZE == 0 {
                out.extend([at as i64, pressed]);
            }
        }
        PackedInt64Array::from(&out[..])
    }

    /// Moves every living monster by its last command and pushes its pieces apart. `speeds` is each trait's share of
    /// `top` (the empty name's for an unknown one). `adopt` writes a monster's admin bits onto its pieces first (the
    /// authority). False, and nothing moved, when something did not read.
    #[func]
    pub(crate) fn roam_all(
        &mut self,
        monsters: AnyArray,
        speeds: AnyDictionary,
        top: f64,
        tick: i64,
        adopt: bool,
    ) -> bool {
        crate::calls::hit("GSSimHunger.roam_all");
        let names = self.names.get_or_insert_with(Names::new);
        let k = More::new();
        let mut movers = Vec::with_capacity(monsters.len());
        for monster in monsters.iter_shared() {
            let Ok(monster) = monster.try_to::<Gd<Object>>() else {
                return false;
            };
            if read::<bool>(&monster, &names.alive) != Some(true) {
                continue;
            }
            let Some(own) = mover(names, &k, &monster, &speeds, top) else {
                return false;
            };
            movers.push(own);
        }
        let rows: Vec<f64> = movers.iter().flat_map(|m| m.row).collect();
        let pieces: Vec<Variant> = movers.iter().flat_map(|m| m.pieces.iter_shared()).collect();
        if self.gather(pieces.into_iter(), &rows, adopt).is_none() {
            self.bodies.clear();
            return false;
        }
        self.place.tick = tick;
        let mut rest = self.pieces.as_mut_slice();
        for own in &movers {
            let (mine, others) = rest.split_at_mut(own.row[0] as usize);
            roam(&self.place, &self.rules, &own.order, mine);
            rest = others;
        }
        self.give_back(tick, adopt);
        true
    }

    /// One predicted piece's tick, a replay's included. `monster` is whose pointer it follows and may be null, `command`
    /// null for none.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn roam_piece(
        &mut self,
        piece: Gd<Object>,
        monster: Option<Gd<Object>>,
        command: Option<Gd<Object>>,
        speeds: AnyDictionary,
        top: f64,
        tick: i64,
    ) -> bool {
        crate::calls::hit("GSSimHunger.roam_piece");
        let names = self.names.get_or_insert_with(Names::new);
        let k = More::new();
        let told = command.and_then(|c| Told::read(&k, &c)).unwrap_or_default();
        let (from, speed) = match &monster {
            Some(monster) => {
                let Some(pieces) = read::<AnyArray>(monster, &names.pieces) else {
                    return false;
                };
                (
                    middle(names, &pieces),
                    top_speed(names, &k, monster, &speeds, top).unwrap_or(top),
                )
            }
            None => (None, top),
        };
        let mut row = [0.0; ROW];
        row[0] = 1.0;
        if self
            .gather(std::iter::once(piece.to_variant()), &row, false)
            .is_none()
        {
            self.bodies.clear();
            return false;
        }
        self.place.tick = tick;
        let order = told.order(speed);
        let pointer = from
            .unwrap_or(self.pieces[0].at)
            .plus(order.aim.times(order.reach));
        roam_towards(&self.place, &self.rules, &order, pointer, &mut self.pieces);
        self.give_back(tick, false);
        true
    }

    /// Pushes one monster's own pieces apart, only their places written.
    #[func]
    pub(crate) fn separate(&mut self, pieces: AnyArray, tick: i64) {
        crate::calls::hit("GSSimHunger.separate");
        if pieces.len() < 2 {
            return;
        }
        let mut row = [0.0; ROW];
        row[0] = pieces.len() as f64;
        if self.gather(pieces.iter_shared(), &row, false).is_some() {
            self.place.tick = tick;
            separate(&self.place, &mut self.pieces);
            let names = self.names.get_or_insert_with(Names::new);
            for (now, body) in self.pieces.iter().zip(self.bodies.iter_mut()) {
                if now.at != body.started {
                    body.state
                        .set(&names.position, &vector(now.at).to_variant());
                }
            }
        }
        self.bodies.clear();
    }

    /// Writes each monster's mass (`sweep`'s answer) into its score record, `records` by the id as text.
    #[func]
    pub(crate) fn scores(
        &mut self,
        monsters: AnyArray,
        masses: PackedFloat64Array,
        records: AnyDictionary,
    ) {
        crate::calls::hit("GSSimHunger.scores");
        let names = self.names.get_or_insert_with(Names::new);
        let score = StringName::from("score");
        for (monster, &mass) in monsters.iter_shared().zip(masses.as_slice()) {
            let Ok(monster) = monster.try_to::<Gd<Object>>() else {
                continue;
            };
            let id: i64 = read(&monster, &names.id).unwrap_or_default();
            let record = records
                .get(&GString::from(&id.to_string()).to_variant())
                .and_then(|v| v.try_to::<Gd<Object>>().ok());
            if let Some(mut record) = record
                && read::<i64>(&record, &score) != Some(mass as i64)
            {
                record.set(&score, &(mass as i64).to_variant());
            }
        }
    }

    /// The places in `monsters` of the `count` heaviest, the heaviest first and the lower id at a tie.
    #[func]
    pub(crate) fn leaders(&mut self, monsters: AnyArray, count: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimHunger.leaders");
        let names = self.names.get_or_insert_with(Names::new);
        let mut all: Vec<(f64, i64, usize)> = Vec::with_capacity(monsters.len());
        for (at, monster) in monsters.iter_shared().enumerate() {
            if let Ok(monster) = monster.try_to::<Gd<Object>>() {
                let mass = weight(names, &monster).unwrap_or_default();
                all.push((mass, read(&monster, &names.id).unwrap_or_default(), at));
            }
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        indexes(all.into_iter().take(count.max(0) as usize).map(|m| m.2))
    }

    /// `leaders` as the monsters themselves, in an array typed as `monsters` is.
    #[func]
    pub(crate) fn heaviest(&mut self, monsters: AnyArray, count: i64) -> AnyArray {
        crate::calls::hit("GSSimHunger.heaviest");
        let places = self.leaders(monsters.clone(), count);
        chosen(&monsters, &places)
    }

    /// `mergers` as the monsters themselves, in an array typed as `monsters` is.
    #[func]
    pub(crate) fn merging(&mut self, monsters: AnyArray, tick: i64) -> AnyArray {
        crate::calls::hit("GSSimHunger.merging");
        let places = self.mergers(monsters.clone(), tick);
        chosen(&monsters, &places)
    }

    /// `wedged` as the pieces themselves, in an array typed as `pieces` is.
    #[func]
    fn stuck(&mut self, pieces: AnyArray, arena: Rect2, blocks: PackedVector3Array) -> AnyArray {
        crate::calls::hit("GSSimHunger.stuck");
        let places = self.wedged(pieces.clone(), arena, blocks);
        chosen(&pieces, &places)
    }

    /// `interest` as an `Array[int]`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn interest_ids(
        &mut self,
        grid: Gd<GSSimGrid2D>,
        monster: Gd<Object>,
        extent: Vector2,
        usual: f64,
        edible_from: i64,
        limit: i64,
    ) -> Array<i64> {
        crate::calls::hit("GSSimHunger.interest_ids");
        self.interest(grid, monster, extent, usual, edible_from, limit)
            .as_slice()
            .iter()
            .copied()
            .collect()
    }

    /// What a player is sent: the ids round its monster, `extent` wide for one of `usual` spread, pieces before the
    /// field (ids of `edible_from` and more), `limit` at most.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn interest(
        &mut self,
        grid: Gd<GSSimGrid2D>,
        monster: Gd<Object>,
        extent: Vector2,
        usual: f64,
        edible_from: i64,
        limit: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimHunger.interest");
        let names = self.names.get_or_insert_with(Names::new);
        let Some(pieces) = read::<AnyArray>(&monster, &names.pieces) else {
            return PackedInt64Array::new();
        };
        let origin = middle(names, &pieces).unwrap_or(V2::ZERO);
        let spread = pieces
            .iter_shared()
            .filter_map(|p| disc(names, &p))
            .map(|(at, radius)| f64::from(at.minus(origin).length()) + radius)
            .fold(0.0, f64::max);
        let scale = (spread / usual).max(1.0) as f32;
        let half = extent * scale;
        let corner = vector(origin) - half;
        let grid = grid.bind();
        grid.kernel().query_rect(
            &gs_sim_grid2d::Rect {
                x: corner.x,
                y: corner.y,
                w: half.x * 2.0,
                h: half.y * 2.0,
            },
            0,
            &mut self.query,
        );
        let limit = limit.max(0) as usize;
        if self.query.len() > limit {
            let (mut near, far): (Vec<i64>, Vec<i64>) =
                self.query.iter().partition(|&&id| id < edible_from);
            near.extend(far);
            near.truncate(limit);
            return PackedInt64Array::from(&near[..]);
        }
        PackedInt64Array::from(&self.query[..])
    }
}
