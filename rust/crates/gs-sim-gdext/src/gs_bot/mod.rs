//! What GameSpice Bot's runtime asks for beyond the brain: one file per script of gs-bot it serves.

#[cfg(feature = "brain")]
mod aim;
#[cfg(feature = "brain")]
mod ask;
#[cfg(feature = "brain")]
pub(crate) mod drop_table;
#[cfg(feature = "brain")]
mod ends;
#[cfg(feature = "brain")]
pub(crate) mod finish;
#[cfg(feature = "brain")]
pub(crate) mod heatmap;
#[cfg(all(feature = "navjoin", feature = "navpoly", feature = "navroute"))]
pub(crate) mod join;
#[cfg(feature = "brain")]
pub(crate) mod life;
#[cfg(feature = "brain")]
mod lists;
#[cfg(all(feature = "navjoin", feature = "navpoly", feature = "navroute"))]
pub(crate) mod links;
#[cfg(feature = "brain")]
pub(crate) mod muster;
#[cfg(feature = "brain")]
mod policy;
#[cfg(all(feature = "navjoin", feature = "navpoly"))]
mod nav_edges;
#[cfg(all(feature = "navjoin", feature = "navpoly"))]
mod nav_prep;
#[cfg(all(feature = "navpoly", feature = "navroute"))]
pub(crate) mod navigation;
#[cfg(feature = "crowd")]
mod spacing;
#[cfg(all(feature = "navpoly", feature = "navroute"))]
pub(crate) mod spread;
#[cfg(feature = "brain")]
pub(crate) mod world;
// A think's row and answer: a brain's own methods it calls by name, so a game's own still run.
#[cfg(all(feature = "brain", feature = "motor", feature = "surf_cache"))]
pub(crate) mod harvest;
#[cfg(feature = "brain")]
pub(crate) mod plain;
#[cfg(feature = "brain")]
mod receive;
#[cfg(feature = "brain")]
mod rest;
#[cfg(feature = "brain")]
pub(crate) mod row;
#[cfg(feature = "brain")]
mod sensed;
#[cfg(feature = "brain")]
mod style;
#[cfg(feature = "brain")]
pub(crate) mod surf_hooks;
#[cfg(feature = "brain")]
pub(crate) mod sync;
#[cfg(feature = "brain")]
pub(crate) mod take;
#[cfg(feature = "brain")]
pub(crate) mod think;
#[cfg(feature = "brain")]
mod unstick;
#[cfg(feature = "brain")]
mod walked;
#[cfg(feature = "brain")]
pub(crate) use walked::style_told;

pub(crate) mod goal;
pub(crate) mod quota;

/// `GSBotNav.is_ready` for a game's own bots: the script is asked only where it overrides it.
pub(crate) fn nav_ready(nav: &godot::obj::Gd<godot::classes::Object>) -> bool {
    #[cfg(all(feature = "navpoly", feature = "navroute"))]
    return navigation::ready(nav);
    #[cfg(not(all(feature = "navpoly", feature = "navroute")))]
    nav.clone().call("is_ready", &[]).booleanize()
}
