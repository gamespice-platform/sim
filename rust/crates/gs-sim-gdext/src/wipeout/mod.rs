//! Wipeout's own tick work, over the game's script objects.

mod after;
mod hands;
mod machines;
#[cfg(feature = "brain")]
mod race;
#[cfg(feature = "brain")]
mod runners;
mod view;
mod watch;
