//! A radar over a match: [`Radar::frame`] turns the bodies of a tick into the dots to draw, [`Footprints`] turns map
//! solids into one 2D mesh. Fatal Contact's `fc_hud_radar_dots.gd` and `fc_hud_radar_map.gd` are the specification.

pub mod dots;
pub mod footprints;

pub use dots::{Body, FLOATS, Radar, View};
pub use footprints::Footprints;
