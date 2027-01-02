//! What gs-player-char's scripts did per figure, per frame or per replayed body, taken over whole.

pub(crate) mod clip_pose;
pub(crate) mod death_rules;
#[cfg(all(
    feature = "figure",
    feature = "killview",
    feature = "world_hold",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "pose"
))]
pub(crate) mod replay_pose;
