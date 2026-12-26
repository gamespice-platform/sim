//! Weather's bakes: the snow a map can hold and the loop its wind plays. GameSpice Weather's `gs_snow_bake.gd` and
//! `gs_wind_loop.gd` are the specification; everything here is in their order and precision.

mod snow;
mod wind;

pub use snow::{Chunk, Field, Placement, SnowBake};
pub use wind::WindLoop;
