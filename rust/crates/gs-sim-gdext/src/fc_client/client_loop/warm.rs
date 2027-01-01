//! The warm-up that goes on once the cover has lifted: the arm rigs and view models of those who may kill the local
//! player, and the hidden Tab board's rows, a little every few frames so neither is built in the frame that shows it.

use std::cell::{Cell, OnceCell};

use godot::prelude::*;

use super::{Inner, Script, ask, yes};
use crate::names::{alive, read, read_dict};
use crate::stock::Stock;
use crate::zz_tick::global;

/// Frames between two builds, and between two looks at who joined since: one arm rig is 25-33 ms native, 145 on the web.
const EVERY: u32 = 24;
/// Players whose look is judged a turn once nothing is being built.
const LOOKS: i64 = 8;
/// `FcHitchCvars.SCOREBOARD_WARM_GROWTH`.
const BOARD_GROWTH: i64 = 8;

#[derive(Default)]
pub(super) struct Warm {
    arms: Cell<u32>,
    board: Cell<u32>,
    cvars: OnceCell<Option<Gd<Object>>>,
}

/// Counts a frame; true on every [`EVERY`]th, or at once when `now`.
fn due(wait: &Cell<u32>, now: bool) -> bool {
    wait.set(wait.get() + 1);
    let due = now || wait.get() >= EVERY;
    if due {
        wait.set(0);
    }
    due
}

impl Inner {
    /// Runs from the frame the client sets `_warm_rest_on`, which a headless one never does.
    pub(super) fn warm_rest(&self, client: &Script) {
        let k = &*self.k;
        if !yes(client, &k._warm_rest_on) {
            return;
        }
        if let Some(board) = alive::<Object>(client, &k.board)
            && due(&self.warm.board, false)
            && self.board_grew(&board)
        {
            let _drew: Option<bool> = ask(&board, &k.warm, &[]);
        }
        if let Some(screen) = alive::<Object>(client, &k._killer_arms_pov) {
            self.killer_arms(&screen);
        }
    }

    /// One build a turn: a killer's arm rig first, then a parked view model for a gun in someone's hand. One that is
    /// part built goes on every frame.
    fn killer_arms(&self, screen: &Script) {
        static VIEW: Stock = Stock::new("fc_kill_pov_view.gd", &["warm_killers"]);
        let k = &*self.k;
        let gun = alive::<Object>(screen, &k._stage_art).is_some();
        let building = gun || !screen.get(&k._building_arms).is_nil();
        if !due(&self.warm.arms, building) {
            return;
        }
        let looks = if VIEW.own(screen) == 0 {
            &k.warm_arms
        } else {
            &k.warm_killers
        };
        if gun || ask(screen, looks, &[LOOKS.to_variant()]).unwrap_or(false) {
            let _built: Option<bool> = ask(screen, &k.warm_held, &[]);
        }
    }

    /// Whether the hidden board has rows to draw that it was not drawn with: `FcMenus.Board.warm`'s own conditions.
    fn board_grew(&self, board: &Script) -> bool {
        let k = &*self.k;
        let cvars = self.warm.cvars.get_or_init(|| global("FcHitchCvars"));
        if !cvars.as_ref().is_some_and(|c| yes(c, &k.scoreboard_warm)) {
            return false;
        }
        let shown = alive::<Object>(board, &k.board);
        if shown.is_none_or(|shown| yes(&shown, &k.visible)) {
            return false;
        }
        let records = alive::<Object>(board, &k._game)
            .and_then(|game| alive::<Object>(&game, &k.match_node))
            .and_then(|node| alive::<Object>(&node, &k.scoreboard))
            .or_else(|| alive::<Object>(board, &k._records));
        let Some(records) = records else {
            return false;
        };
        let warmed: i64 = read(board, &k._warmed);
        warmed < 0 || present(&records, k) >= warmed + BOARD_GROWTH
    }
}

/// How many `GSScoreboard.present_players` lists.
fn present(records: &Script, k: &super::Names) -> i64 {
    read_dict(records, &k._records)
        .values_array()
        .iter_shared()
        .filter_map(|record| record.try_to::<Gd<Object>>().ok())
        .filter(|record| yes(record, &k.present) && !yes(record, &k.spectating))
        .count() as i64
}
