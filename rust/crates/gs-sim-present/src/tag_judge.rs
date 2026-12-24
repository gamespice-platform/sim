//! Whether the tag over a body draws and how: the masks, the enemy modes, the crosshair reveal and its linger, the
//! distance fade and the size (Fatal Contact's `FcNameTagRules` and `fc_nameplate_view.gd`'s `_tag_shown`).

use crate::nametag::{FAINTEST, TagLook};
use gs_sim_math::{Vec3, clampf};

const ALL: i64 = 1;
const TEAM: i64 = 2;
const HOVER: i64 = 4;
const HURT: i64 = 8;
/// An enemy mode's "only under the crosshair"; above it is "always".
const ON_HOVER: i64 = 1;
/// How far from its middle line a body still counts as under the crosshair.
const BODY_RADIUS: f64 = 0.55;

/// What every tag is judged by.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rules {
    pub client_bars: i64,
    pub server_bars: i64,
    pub client_names: i64,
    pub server_names: i64,
    pub enemy_bar_mode: i64,
    pub enemy_name_mode: i64,
    pub team_names: bool,
    pub hover_hold: f64,
    pub hover_fade: f64,
    /// Metres the crosshair reaches; 0 is any distance.
    pub hover_range: f64,
    pub tag_height: f64,
    pub team_offset: f64,
    /// The faintest a team-mate's tag fades with distance (0 is no floor).
    pub team_floor: f64,
    pub look: TagLook,
}

/// What draws, before the distance fade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub bar: bool,
    pub named: bool,
    pub opacity: f64,
}

fn admits(mask: i64, team: bool, hovered: bool, hurt: bool) -> bool {
    mask & ALL != 0
        || (team && mask & TEAM != 0)
        || (hovered && mask & HOVER != 0)
        || (hurt && mask & HURT != 0)
}

fn shows(client: i64, server: i64, team: bool, hovered: bool, hurt: bool) -> bool {
    admits(client, team, hovered, hurt) && admits(server, team, hovered, hurt)
}

fn enemy_shows(mode: i64, hovered: bool) -> bool {
    mode > ON_HOVER || (mode == ON_HOVER && hovered)
}

impl Rules {
    /// Whether an enemy's tag asks what is under the crosshair.
    pub fn hovers(&self) -> bool {
        self.enemy_bar_mode == ON_HOVER || self.enemy_name_mode == ON_HOVER
    }

    pub fn friend(&self, hurt: bool) -> Shown {
        Shown {
            bar: shows(self.client_bars, self.server_bars, true, false, hurt),
            named: self.team_names
                && shows(self.client_names, self.server_names, true, false, false),
            opacity: 1.0,
        }
    }

    /// An enemy last under the crosshair `age` seconds ago.
    pub fn enemy(&self, age: f64) -> Shown {
        let linger = if self.hovers() { self.linger(age) } else { 0.0 };
        let hovered = linger > 0.0;
        let bar = enemy_shows(self.enemy_bar_mode, hovered)
            && shows(self.client_bars, self.server_bars, false, true, true);
        let named = enemy_shows(self.enemy_name_mode, hovered)
            && shows(self.client_names, self.server_names, false, true, true);
        let steady =
            (bar && self.enemy_bar_mode > ON_HOVER) || (named && self.enemy_name_mode > ON_HOVER);
        Shown {
            bar,
            named,
            opacity: if steady { 1.0 } else { linger },
        }
    }

    fn linger(&self, age: f64) -> f64 {
        if age <= self.hover_hold {
            return 1.0;
        }
        if self.hover_fade <= 0.0 || age >= self.hover_hold + self.hover_fade {
            return 0.0;
        }
        1.0 - (age - self.hover_hold) / self.hover_fade
    }

    /// The opacity of what is `shown` on a body `distance` metres away; `None` is too faint to draw.
    pub fn faded(&self, shown: Shown, friend: bool, distance: f64) -> Option<f64> {
        let mut opacity = shown.opacity;
        if self.look.fade_end > 0.0 {
            opacity *= self
                .look
                .opacity_floored(distance, if friend { self.team_floor } else { 0.0 });
        }
        (opacity > FAINTEST).then_some(opacity)
    }

    /// Metres over the body its tag hangs.
    pub fn lift(&self, friend: bool) -> Vec3 {
        let lift = self.tag_height + if friend { self.team_offset } else { 0.0 };
        Vec3::new(0.0, lift as f32, 0.0)
    }

    /// Whether the look line meets a body standing at `feet`, whatever is in between.
    pub fn under_cursor(&self, eye: Vec3, forward: Vec3, feet: Vec3, height: f64) -> bool {
        let to_feet = feet - eye;
        let along = f64::from(to_feet.dot(forward));
        let reach = height + BODY_RADIUS + 0.01;
        if f64::from(to_feet.length_squared()) - along * along > reach * reach {
            return false;
        }
        let w = eye - feet;
        let rise = f64::from(forward.y);
        let denom = height * (rise * rise - 1.0);
        let s = if denom.abs() < 0.0001 {
            0.5
        } else {
            (rise * f64::from(forward.dot(w)) - f64::from(w.y)) / denom
        };
        let on_segment = feet + Vec3::new(0.0, (height * clampf(s, 0.0, 1.0)) as f32, 0.0);
        let t = f64::from(forward.dot(on_segment - eye));
        if t <= 0.0 || (self.hover_range > 0.0 && t > self.hover_range) {
            return false;
        }
        f64::from((eye + forward.scale(t)).distance_to(on_segment)) <= BODY_RADIUS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Rules {
        Rules {
            client_bars: ALL,
            server_bars: ALL,
            client_names: ALL,
            server_names: ALL,
            enemy_bar_mode: ON_HOVER,
            enemy_name_mode: ON_HOVER,
            team_names: true,
            hover_hold: 0.5,
            hover_fade: 0.5,
            ..Rules::default()
        }
    }

    #[test]
    fn an_enemy_shows_under_the_crosshair_and_lingers() {
        assert_eq!(
            rules().enemy(0.0),
            Shown {
                bar: true,
                named: true,
                opacity: 1.0
            }
        );
        assert_eq!(rules().enemy(0.75).opacity, 0.5);
        assert!(!rules().enemy(1.0).bar);
    }

    #[test]
    fn an_always_mode_does_not_fade_and_never_hides() {
        let steady = Rules {
            enemy_bar_mode: 2,
            enemy_name_mode: 0,
            ..rules()
        };
        assert_eq!(
            steady.enemy(99.0),
            Shown {
                bar: true,
                named: false,
                opacity: 1.0
            }
        );
    }

    #[test]
    fn both_masks_must_admit_a_friend() {
        let hurt_only = Rules {
            client_bars: HURT,
            server_names: HOVER,
            ..rules()
        };
        assert_eq!(
            hurt_only.friend(false),
            Shown {
                bar: false,
                named: false,
                opacity: 1.0
            }
        );
        assert!(hurt_only.friend(true).bar);
        assert!(
            !Rules {
                team_names: false,
                ..rules()
            }
            .friend(true)
            .named
        );
    }

    #[test]
    fn a_far_friend_keeps_the_floor_an_enemy_goes() {
        let look = TagLook {
            base: 1.0,
            fade_start: 10.0,
            fade_end: 20.0,
            ..TagLook::default()
        };
        let r = Rules {
            look,
            team_floor: 0.65,
            ..rules()
        };
        assert_eq!(r.faded(r.friend(false), true, 30.0), Some(0.65));
        assert_eq!(r.faded(r.enemy(0.0), false, 30.0), None);
    }

    #[test]
    fn the_crosshair_meets_a_body_ahead_and_in_range() {
        let r = Rules {
            hover_range: 20.0,
            ..rules()
        };
        let eye = Vec3::new(0.0, 1.6, 0.0);
        let ahead = Vec3::new(0.0, 0.0, -1.0);
        assert!(r.under_cursor(eye, ahead, Vec3::new(0.5, 0.0, -10.0), 1.8));
        assert!(!r.under_cursor(eye, ahead, Vec3::new(0.7, 0.0, -10.0), 1.8));
        assert!(!r.under_cursor(eye, ahead, Vec3::new(0.0, 0.0, 10.0), 1.8));
        assert!(!r.under_cursor(eye, ahead, Vec3::new(0.0, 0.0, -30.0), 1.8));
    }
}
