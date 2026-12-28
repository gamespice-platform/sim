//! Wipeout's own tick work, over the game's script objects.

mod after;
mod hands;
#[cfg(feature = "brain")]
mod io_bot;
mod machines;
#[cfg(feature = "brain")]
mod race;
#[cfg(feature = "brain")]
mod runners;
mod view;
mod watch;
