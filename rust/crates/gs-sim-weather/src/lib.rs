//! Weather's sums: the storm and wind schedule, the snow a map can hold, the roofs that stop its precipitation, the
//! bolt of a strike and the loop its wind plays. GameSpice Weather's `gs_weather_schedule.gd`, `gs_snow_bake.gd` and `gs_wind_loop.gd`
//! are the specification; everything here is in their order and precision.

mod bolt;
mod roof;
mod schedule;
mod snow;
mod wind;

pub use bolt::{SEGMENTS, points as bolt_points, ribbon as bolt_ribbon};
pub use roof::{CELLS, OPEN, Roof};
pub use schedule::{Storm, Strike, distance, wind_at};
pub use snow::{Chunk, Field, Placement, SnowBake};
pub use wind::WindLoop;
