//! What gs-profiler's scripts still did per frame, tick or packet while it watches or records, taken over whole.
//! `profiler_watch` calls it for each measured frame; the reports, menus and settings stay in script.

#[cfg(feature = "present")]
pub(crate) mod keep;
mod metrics;
pub(crate) mod period;
#[cfg(feature = "present")]
pub(crate) mod spikes;
pub(crate) mod tally;
