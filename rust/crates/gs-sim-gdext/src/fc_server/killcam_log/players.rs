//! Who a Fatal Contact killcam records and replays: the client's own players, asked every recorded frame and for every
//! replayed body.
use super::{GSSimFcKillcamLog, object};
use crate::fc_tick::who;
use godot::prelude::*;

#[godot_api(secondary)]
impl GSSimFcKillcamLog {
    /// `GSKillcamHost.players_fn`, bound to the client: every player of its game, none without one.
    #[func]
    fn every(&self, client: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcKillcamLog.every");
        object(&client, "game").map_or_else(
            || VarArray::new().to_variant(),
            |mut game| who::players(&mut game),
        )
    }

    /// `GSKillcamHost.player_for_fn`, bound to the client: player `id`, null without one.
    #[func]
    fn player_for(&self, id: i64, client: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimFcKillcamLog.player_for");
        who::player_of(&mut object(&client, "game")?, id)
    }
}
