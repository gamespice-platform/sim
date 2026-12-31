//! gs-animation's run time: the state machine and its graph, blend spaces, layers, aim, feet, clip notifies and the
//! locomotion state. The addon keeps the names, the settings and the checks of a document; it has no version of these.

mod blend;
mod graph;
pub(crate) mod locomotion;
mod machine;
mod nodes;
mod notifies;
mod smooth;
