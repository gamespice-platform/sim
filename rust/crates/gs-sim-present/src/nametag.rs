//! The per-frame numbers of a name tag that has settled: how large it draws and how far it has faded at its distance
//! (`FcNameTagRules.distance_scale`, `distance_opacity`), and whether that needs the script again.

/// Metres at which a tag draws at its own size.
pub const REFERENCE_DISTANCE: f64 = 10.0;
/// The faintest a tag is still drawn.
pub const FAINTEST: f64 = 0.003;

/// The size and fade rules every tag shares (script floats).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TagLook {
    pub base: f64,
    /// Smallest and largest multiple of the size at [`REFERENCE_DISTANCE`]; 0 is no limit.
    pub scale_min: f64,
    pub scale_max: f64,
    /// Metres the fade starts and ends at; an end of 0 is no fade.
    pub fade_start: f64,
    pub fade_end: f64,
}

/// `a.distance_to(b)`: single precision, handed to script as a double.
pub fn distance(a: [f32; 3], b: [f32; 3]) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    f64::from((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
}

impl TagLook {
    /// The world scale of a tag [param distance] metres from the eye.
    pub fn scale(&self, distance: f64) -> f64 {
        if distance <= 0.001 {
            return self.base;
        }
        let multiple = REFERENCE_DISTANCE / distance;
        let mut held = multiple;
        if self.scale_max > 0.0 {
            held = held.min(self.scale_max);
        }
        if self.scale_min > 0.0 {
            held = held.max(self.scale_min);
        }
        self.base * held / multiple
    }

    /// The opacity of a tag whose body is [param distance] metres from the eye.
    pub fn opacity(&self, distance: f64) -> f64 {
        if self.fade_end <= 0.0 || distance <= self.fade_start {
            return 1.0;
        }
        if distance >= self.fade_end {
            return 0.0;
        }
        let t = (distance - self.fade_start) / (self.fade_end - self.fade_start);
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

impl TagLook {
    /// [`TagLook::opacity`], never fainter than `floor` (a team-mate's tag drawn through walls; 0 is no floor).
    pub fn opacity_floored(&self, distance: f64, floor: f64) -> f64 {
        self.opacity(distance).max(floor)
    }
}

/// What a watched tag asks for this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    /// Nothing beyond its placement.
    Rest,
    /// Drawn on at this new opacity.
    Fade(f64),
    /// It appears or disappears: the script decides.
    Wake,
}

/// Judges a tag last told [param told], [param drawn] or hidden by its distance, at the opacity [param now].
pub fn judge(drawn: bool, told: f64, now: f64) -> Verdict {
    if drawn != (now > FAINTEST) {
        Verdict::Wake
    } else if drawn && now != told {
        Verdict::Fade(now)
    } else {
        Verdict::Rest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: TagLook = TagLook {
        base: 0.55,
        scale_min: 0.4,
        scale_max: 1.0,
        fade_start: 25.0,
        fade_end: 60.0,
    };

    #[test]
    fn a_floored_tag_never_fades_past_its_floor() {
        assert_eq!(LOOK.opacity_floored(10.0, 0.6), 1.0);
        assert_eq!(LOOK.opacity_floored(500.0, 0.6), 0.6);
        assert_eq!(LOOK.opacity_floored(500.0, 0.0), 0.0);
    }

    #[test]
    fn scale_holds_the_screen_size_within_its_limits() {
        assert_eq!(LOOK.scale(0.0), 0.55);
        assert_eq!(LOOK.scale(5.0), 0.55 * 1.0 / 2.0);
        assert_eq!(LOOK.scale(20.0), 0.55 * 0.5 / 0.5);
        assert_eq!(LOOK.scale(50.0), 0.55 * 0.4 / 0.2);
        let free = TagLook {
            scale_min: 0.0,
            scale_max: 0.0,
            ..LOOK
        };
        assert_eq!(free.scale(5.0), 0.55 * 2.0 / 2.0);
    }

    #[test]
    fn opacity_fades_between_its_ends() {
        assert_eq!(LOOK.opacity(25.0), 1.0);
        assert_eq!(LOOK.opacity(42.5), 0.5);
        assert_eq!(LOOK.opacity(60.0), 0.0);
        let never = TagLook {
            fade_end: 0.0,
            ..LOOK
        };
        assert_eq!(never.opacity(500.0), 1.0);
    }

    #[test]
    fn a_tag_wakes_when_it_appears_or_disappears() {
        assert_eq!(judge(true, 1.0, 1.0), Verdict::Rest);
        assert_eq!(judge(true, 1.0, 0.8), Verdict::Fade(0.8));
        assert_eq!(judge(true, 0.1, 0.003), Verdict::Wake);
        assert_eq!(judge(false, 0.0, 0.0), Verdict::Rest);
        assert_eq!(judge(false, 0.0, 0.2), Verdict::Wake);
    }

    #[test]
    fn distance_is_single_precision() {
        assert_eq!(distance([1.0, 2.0, 3.0], [4.0, 6.0, 3.0]), 5.0);
    }
}
