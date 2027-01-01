//! What a shot may draw and how it is heard, read off the shooter and the shared crowd limits once a shot.

use godot::prelude::*;

use super::GSSimShotCrowd;

/// The shared limits object and the numbers that never change: most effects, marks and voices a shooter has, and whether a
/// recording is decoded as it starts.
#[derive(Default)]
pub(super) struct Limits {
    rules: Option<Gd<Object>>,
    live: i64,
    marks: i64,
    voices: i64,
    slow: f64,
}

fn real(of: &Gd<Object>, name: &str) -> f64 {
    let value = of.get(name);
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|whole| whole as f64))
        .unwrap_or_default()
}

fn whole(of: &Gd<Object>, name: &str) -> i64 {
    of.get(name).try_to_relaxed::<i64>().unwrap_or_default()
}

impl Limits {
    /// The numbers of a shot of [param fx]: a `watched` one draws no streak that comes at the eye, a `heard` one goes on
    /// with how its impacts sound. Empty until the limits are set.
    fn of(&self, fx: &Gd<Object>, watched: bool, heard: bool) -> Vec<f64> {
        let Some(rules) = self.rules.as_ref() else {
            return Vec::new();
        };
        let local = fx.get("first_person").booleanize();
        let far = |name: &str| if local { 0.0 } else { real(rules, name) };
        let own_lights = whole(fx, "max_flash_lights");
        let (live, marks, lights) = if local {
            (self.live, self.marks, own_lights)
        } else {
            let marks = whole(rules, "remote_marks");
            (
                whole(rules, "remote_live").min(self.live).max(2),
                if marks <= 0 {
                    self.marks
                } else {
                    marks.min(self.marks)
                },
                own_lights.min(whole(rules, "remote_lights")),
            )
        };
        let mut out = vec![
            live as f64,
            marks as f64,
            real(fx, "miss_distance"),
            real(fx, "flash_light_scale"),
            lights as f64,
            far("light_distance"),
            far("fx_distance"),
            if watched {
                real(fx, "incoming_clear")
            } else {
                0.0
            },
            whole(fx, "collision_mask") as f64,
        ];
        if heard && fx.get("sounds").booleanize() {
            let voices = if local {
                self.voices
            } else {
                self.voices.min(whole(rules, "remote_voices"))
            };
            out.extend([
                real(fx, "volume_db"),
                far("voice_distance"),
                voices as f64,
                self.slow,
            ]);
        }
        out
    }
}

#[godot_api(secondary)]
impl GSSimShotCrowd {
    /// The limits every shooter shares ([param rules], an `AwShotFxRules`) and [param caps]: most effects, marks and voices
    /// of one shooter, 1 where a recording is decoded as it starts. With them set, a shot's `rules` may be two numbers, 1
    /// for a watched shot and 1 for a heard one: the rest is read off the shooter.
    #[func]
    pub(crate) fn set_limits(&mut self, rules: Gd<Object>, caps: PackedFloat64Array) {
        crate::calls::hit("GSSimShotCrowd.set_limits");
        let at = |i: usize| caps.get(i).unwrap_or_default();
        self.limits = Limits {
            rules: Some(rules),
            live: at(0) as i64,
            marks: at(1) as i64,
            voices: at(2) as i64,
            slow: at(3),
        };
    }
}

impl GSSimShotCrowd {
    /// The numbers of a shot: as handed, or read off [param owner] where only watched and heard are.
    pub(super) fn numbers(&self, owner: &Gd<Node3D>, given: &PackedFloat64Array) -> Vec<f64> {
        match given.as_slice() {
            [watched, heard] => {
                let fx = owner.clone().upcast::<Object>();
                self.limits.of(&fx, *watched != 0.0, *heard != 0.0)
            }
            all => all.to_vec(),
        }
    }
}

/// A pack flash draws no light of its own: the crowd's is the one that is capped.
pub(super) fn douse(pack: Option<&Gd<Node3D>>) {
    let Some(pack) = pack.filter(|p| p.is_instance_valid()) else {
        return;
    };
    for mut child in pack.get_children().iter_shared() {
        if child.get("light_enable").booleanize() {
            child.set("light_enable", &false.to_variant());
        }
    }
}
