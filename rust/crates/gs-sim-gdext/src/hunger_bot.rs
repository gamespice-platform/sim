//! `GSSimHungerBot`: every Hungario bot's command for a tick in one call (`HungryBot.command_for`:
//! the look over the world's grid, then the decision), written into the script's command objects.

use godot::prelude::*;

use crate::any_dict;
use crate::grid2d::GSSimGrid2D;
use crate::hunger::{v2, vector};
use gs_sim_hunger::bot::{BotRules, BotSight, decide};
use gs_sim_hunger::{V2, near};

/// The property names read and written.
struct Names {
    id: StringName,
    alive: StringName,
    pieces: StringName,
    carried: StringName,
    state: StringName,
    position: StringName,
    radius: StringName,
    mass: StringName,
    aim: StringName,
    reach: StringName,
    buttons: StringName,
}

impl Names {
    fn new() -> Self {
        Names {
            id: "id".into(),
            alive: "alive".into(),
            pieces: "pieces".into(),
            carried: "carried".into(),
            state: "state".into(),
            position: "position".into(),
            radius: "radius".into(),
            mass: "mass".into(),
            aim: "aim".into(),
            reach: "reach".into(),
            buttons: "buttons".into(),
        }
    }
}

/// The questions. Holds only the names.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHungerBot {
    names: Option<Names>,
}

fn object(v: &Variant) -> Option<Gd<Object>> {
    v.try_to::<Gd<Object>>().ok()
}

fn read<T: FromGodot>(from: &Gd<Object>, name: &StringName) -> Option<T> {
    from.get(name).try_to_relaxed::<T>().ok()
}

fn number(from: &Gd<Object>, name: &StringName) -> Option<f64> {
    let v = from.get(name);
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|n| n as f64))
}

/// A piece's id, place, radius and mass.
fn piece(names: &Names, v: &Variant) -> Option<(i64, V2, f64, f64)> {
    let piece = object(v)?;
    let state: Gd<Object> = read(&piece, &names.state)?;
    Some((
        read(&piece, &names.id)?,
        v2(read(&state, &names.position)?),
        number(&state, &names.radius)?,
        number(&state, &names.mass)?,
    ))
}

#[godot_api]
impl GSSimHungerBot {
    /// The `rules` row `fill` and `drive` take. `mass_rules` is the world's, `skill` the bots' profile and `usual` an
    /// untouched one; `base` is `[sight, flee_margin, split_reach, throw_reach, fear_ratio, max_carried, max_reach,
    /// button_split, button_action]`. With `asks` the script asks its own `can_split` after, so nothing forbids a
    /// split here. Empty when something did not read.
    #[func]
    pub(crate) fn rules(
        &self,
        mass_rules: Gd<Object>,
        skill: Gd<Object>,
        usual: Gd<Object>,
        base: PackedFloat64Array,
        asks: bool,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimHungerBot.rules");
        rules_row(&mass_rules, &skill, &usual, base.as_slice(), asks)
            .map(|row| PackedFloat64Array::from(&row[..]))
            .unwrap_or_default()
    }

    /// Fills `commands[i]` (a fresh `GS2DCommand`) with what `monsters[i]` (a `HungryMonster`,
    /// or null) wants at [param tick]; a dead or missing one is left as it is. [param grid] is
    /// the world grid's kernel and [param pieces] its id -> piece. [param rules] is `[sight,
    /// flee_margin, split_reach, throw_reach, fear_ratio, eat_ratio, min_split_mass, max_pieces,
    /// aim_floor, aim_error, max_carried, max_reach, button_split, button_action]`. False when
    /// something did not read (the script then asks itself, over fresh commands).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn fill(
        &mut self,
        mut grid: Gd<GSSimGrid2D>,
        monsters: AnyArray,
        pieces: AnyDictionary,
        commands: AnyArray,
        bounds: Rect2,
        tick: i64,
        rules: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimHungerBot.fill");
        let Ok(rules) = <[f64; 14]>::try_from(rules.as_slice()) else {
            return false;
        };
        if monsters.len() != commands.len() {
            return false;
        }
        let names = self.names.get_or_insert_with(Names::new);
        let pieces = any_dict::read(pieces);
        let mut grid = grid.bind_mut();
        let monsters = crate::any_dict::array(monsters);
        let commands = crate::any_dict::array(commands);
        fill_all(
            names, &mut grid, &monsters, &pieces, &commands, bounds, tick, rules,
        )
        .is_some()
    }

    /// `fill` for every bot at once: `commands` is the caller's own id -> `GS2DCommand`, kept from tick to tick, each
    /// emptied and then filled for the living monster of that id in `monsters` (id -> `HungryMonster`).
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn drive(
        &mut self,
        mut grid: Gd<GSSimGrid2D>,
        monsters: AnyDictionary,
        pieces: AnyDictionary,
        commands: AnyDictionary,
        bounds: Rect2,
        tick: i64,
        rules: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimHungerBot.drive");
        let Ok(rules) = <[f64; 14]>::try_from(rules.as_slice()) else {
            return false;
        };
        let names = self.names.get_or_insert_with(Names::new);
        let pieces = any_dict::read(pieces);
        let monsters = any_dict::read(monsters);
        let mut asked = VarArray::new();
        let mut out = VarArray::new();
        for (id, command) in any_dict::read(commands).iter_shared() {
            let Some(mut empty) = object(&command) else {
                return false;
            };
            empty.set(&names.aim, &Vector2::ZERO.to_variant());
            empty.set(&names.reach, &0.0f64.to_variant());
            empty.set(&names.buttons, &0i64.to_variant());
            asked.push(&monsters.get(&id).unwrap_or_default());
            out.push(&command);
        }
        let mut grid = grid.bind_mut();
        fill_all(names, &mut grid, &asked, &pieces, &out, bounds, tick, rules).is_some()
    }
}

fn rules_row(
    mass_rules: &Gd<Object>,
    skill: &Gd<Object>,
    usual: &Gd<Object>,
    base: &[f64],
    asks: bool,
) -> Option<[f64; 14]> {
    let of = |from: &Gd<Object>, name: &str| number(from, &StringName::from(name));
    let [
        sight,
        flee,
        split,
        throw,
        fear,
        carried,
        reach,
        button_split,
        button_action,
    ] = <[f64; 9]>::try_from(base).ok()?;
    let quick = of(usual, "reaction")? / of(skill, "reaction")?.max(0.05);
    let (least, most) = if asks {
        (0.0, f64::from(1 << 30))
    } else {
        (
            of(mass_rules, "min_split_mass")?,
            of(mass_rules, "max_pieces")?,
        )
    };
    Some([
        sight * of(skill, "sight")? / of(usual, "sight")?,
        flee * quick.clamp(0.25, 3.0),
        split,
        throw,
        fear,
        of(mass_rules, "eat_ratio")?,
        least,
        most,
        of(skill, "aim_floor")?,
        of(skill, "aim_error")?,
        carried,
        reach,
        button_split,
        button_action,
    ])
}

#[allow(clippy::too_many_arguments)]
fn fill_all(
    names: &Names,
    grid: &mut GSSimGrid2D,
    monsters: &VarArray,
    pieces: &VarDictionary,
    commands: &VarArray,
    bounds: Rect2,
    tick: i64,
    rules: [f64; 14],
) -> Option<()> {
    let [
        sight,
        flee_margin,
        split_reach,
        throw_reach,
        fear_ratio,
        eat_ratio,
        min_split_mass,
        max_pieces,
        aim_floor,
        aim_error,
        max_carried,
        max_reach,
        button_split,
        button_action,
    ] = rules;
    let shared = BotRules {
        corner: v2(bounds.position),
        size: v2(bounds.size),
        flee_margin,
        split_reach,
        throw_reach,
        eat_ratio,
        min_split_mass,
        max_pieces: max_pieces as i64,
        aim_floor,
        aim_error,
        max_reach,
    };

    for (i, monster) in monsters.iter_shared().enumerate() {
        if monster.is_nil() {
            continue;
        }
        let monster = object(&monster)?;
        if !read::<bool>(&monster, &names.alive)? {
            continue;
        }
        let owned: AnyArray = read(&monster, &names.pieces)?;
        // `rider_piece`: the biggest, ties to the lowest id.
        let mut head: Option<(i64, V2, f64, f64)> = None;
        for v in owned.iter_shared() {
            let next = piece(names, &v)?;
            if head.is_none_or(|best| next.3 > best.3 || (near(next.3, best.3) && next.0 < best.0))
            {
                head = Some(next);
            }
        }
        let Some((head_id, origin, radius, mass)) = head else {
            continue;
        };
        let id: i64 = read(&monster, &names.id)?;
        let carried = read::<AnyArray>(&monster, &names.carried)?.len();
        let (forage, judged) = grid.judged(
            (origin.x, origin.y),
            sight,
            head_id,
            (carried as f64) < max_carried,
            pieces,
            id,
            mass,
            fear_ratio,
            eat_ratio,
        );
        let found =
            |found_id: i64| -> Option<(i64, V2, f64, f64)> { piece(names, &pieces.get(found_id)?) };
        let command = decide(
            &shared,
            &BotSight {
                id,
                tick,
                origin,
                radius,
                mass,
                piece_count: owned.len() as i64,
                carrying: carried > 0,
                snack: V2::new(forage.snack_x, forage.snack_y),
                snack_score: forage.snack_score,
                threat: V2::new(judged.threat_x, judged.threat_y),
                threat_distance: judged.threat_distance,
                prey: found(judged.prey).map(|p| (p.1, p.3)),
                prey_distance: judged.prey_distance,
                enemy: found(judged.enemy).map(|p| p.1),
                enemy_distance: judged.enemy_distance,
            },
        );
        let mut out = object(&commands.get(i)?)?;
        let mut buttons = 0i64;
        if command.split {
            buttons |= button_split as i64;
        }
        if command.action {
            buttons |= button_action as i64;
        }
        out.set(&names.aim, &vector(command.aim).to_variant());
        out.set(&names.reach, &command.reach.to_variant());
        out.set(&names.buttons, &buttons.to_variant());
    }

    Some(())
}
