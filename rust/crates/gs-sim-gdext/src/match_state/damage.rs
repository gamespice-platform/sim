//! Damage to and from registered players. A new record is still created through the scoreboard.
use super::GSSimMatch;
use crate::game_frame::num;
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static SCORE: Stock = Stock::new("gs_scoreboard.gd", &["note_damage", "record_for"]);

pub(crate) fn note(board: &mut Obj, dealer: &GString, victim: &GString, amount: f64) {
    if !SCORE.extends(board) || SCORE.own(board) & 1 != 0 {
        board.call("note_damage", vslice![*dealer, *victim, amount]);
        return;
    }
    stock(board, dealer, victim, amount);
}

fn stock(board: &mut Obj, dealer: &GString, victim: &GString, amount: f64) {
    if !dealer.is_empty() && dealer != victim {
        add(board, dealer, "damage_dealt", amount);
    }
    if !victim.is_empty() {
        add(board, victim, "damage_taken", amount);
    }
}

fn add(board: &mut Obj, key: &GString, name: &str, amount: f64) {
    let record = if SCORE.own(board) & 2 != 0 {
        None
    } else {
        board
            .get("_records")
            .to::<VarDictionary>()
            .get(key)
            .and_then(|row| row.try_to::<Obj>().ok())
    };
    let Some(mut record) =
        record.or_else(|| board.call("record_for", vslice![*key]).try_to::<Obj>().ok())
    else {
        return;
    };
    let total = num(&record, name) + amount;
    record.set(name, &total.to_variant());
}

#[godot_api(secondary)]
impl GSSimMatch {
    #[func]
    fn report_damage(mut board: Obj, dealer: GString, victim: GString, amount: f64) {
        note(&mut board, &dealer, &victim, amount)
    }

    #[func]
    fn note_damage(mut board: Obj, dealer: GString, victim: GString, amount: f64) {
        stock(&mut board, &dealer, &victim, amount)
    }
}
