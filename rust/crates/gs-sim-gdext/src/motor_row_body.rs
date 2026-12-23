//! `GSSimMotorBatch.row_body`: the row bit that leaves opening and closing a row's body to the batch.

use crate::batch::GSSimMotorBatch;
use godot::prelude::*;
use gs_sim_motor::state as mstate;

#[godot_api(secondary)]
impl GSSimMotorBatch {
    /// The row bit ([`mstate::ROW_BODY`]) with which a slot run begins the row's body before the tick and ends it after
    /// (gs-player-controller 75).
    #[func]
    fn row_body(&self) -> i64 {
        crate::calls::hit("GSSimMotorBatch.row_body");
        mstate::ROW_BODY
    }
}
