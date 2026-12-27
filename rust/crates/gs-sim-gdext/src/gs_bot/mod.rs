//! What GameSpice Bot's runtime asks for beyond the brain: one file per script of gs-bot it serves.

#[cfg(all(feature = "navjoin", feature = "navpoly"))]
mod nav_edges;
#[cfg(all(feature = "navjoin", feature = "navpoly"))]
mod nav_prep;
#[cfg(feature = "crowd")]
mod spacing;
