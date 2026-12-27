//! One shot effect's frame (the FC weapons addon's `aw_shot_fx.gd` `_animate` and `_advance_marks`): age it, and say
//! how its node looks. `f64` for the script's floats, `f32` for its `Vector3`s, in the script's order.

use gs_sim_math::{Vec3, clampf, lerp_f32, minf};

/// What an effect draws; [`Kind::Script`] is only aged here.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Script,
    Tracer,
    Beam,
    Flashlight,
    Flash,
    Spark,
    Puff,
    Hit,
    Mist,
    /// A tracer that may be drawn up to [`WIDE_STREAK`] across.
    WideTracer,
    /// A flash that opens as it fades.
    OpeningFlash,
}

/// The most a tracer is drawn across, in metres, and a [`Kind::WideTracer`].
const STREAK: f64 = 0.08;
const WIDE_STREAK: f64 = 0.25;

impl Kind {
    /// The number the script pushes; anything else is the script's own.
    pub fn from_code(code: i64) -> Self {
        match code {
            0 => Self::Tracer,
            1 => Self::Beam,
            2 => Self::Flashlight,
            3 => Self::Flash,
            4 => Self::Spark,
            5 => Self::Puff,
            6 => Self::Hit,
            7 => Self::Mist,
            8 => Self::WideTracer,
            9 => Self::OpeningFlash,
            _ => Self::Script,
        }
    }
}

/// An effect on screen, as the script's dictionary holds it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Effect {
    pub kind: Kind,
    pub life: f64,
    pub age: f64,
    pub size: f64,
    /// A tracer's start, a mist's origin.
    pub from: Vec3,
    /// A tracer's end, a mist's drift per second.
    pub to: Vec3,
    /// A tracer's streak length.
    pub length: f64,
    /// A tracer's width per metre from the eye.
    pub width: f64,
    /// The share of its life a beam holds full strength.
    pub hold: f64,
    /// A flash light's energy at the start.
    pub energy: f64,
}

/// What a frame does to the effect's node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Draw {
    /// Its life is over.
    Ended,
    /// The script draws it, this far through its life.
    Script(f64),
    /// Nothing to move this frame.
    Still,
    /// A streak: the basis as columns, and its centre.
    Along([Vec3; 3], Vec3),
    /// Only the light's energy.
    Energy(f64),
    /// Only the transparency.
    Fade(f64),
    /// Moved (when `at` says so), scaled evenly and faded; `energy` for the light it carries.
    Look {
        at: Option<Vec3>,
        scale: f32,
        transparency: f64,
        energy: Option<f64>,
    },
}

/// The script's `_distance_scale`: 1 with no camera.
pub fn distance_scale(eye: Option<Vec3>, at: Vec3) -> f64 {
    eye.map_or(1.0, |e| {
        clampf(f64::from(e.distance_to(at)) / 6.0, 1.0, 4.0)
    })
}

/// The script's `_screen_width`: as from four metres with no camera.
fn screen_width(eye: Option<Vec3>, at: Vec3, per_metre: f64, most: f64) -> f64 {
    let distance = eye.map_or(4.0, |e| f64::from(e.distance_to(at)));
    clampf(distance * per_metre, 0.004, most)
}

/// The script's `_place_along`: a unit box along `along`, or `None` when it points nowhere.
fn along(centre: Vec3, along: Vec3, span: f64, width: f64) -> Draw {
    let z = along.normalized();
    let small = |v: f32| f64::from(v.abs()) < 0.00001;
    if !(z.x.is_finite() && z.y.is_finite() && z.z.is_finite())
        || (small(z.x) && small(z.y) && small(z.z))
    {
        return Draw::Still;
    }
    let sky = Vec3::new(0.0, 1.0, 0.0);
    let up = if f64::from(z.dot(sky)).abs() < 0.98 {
        sky
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let x = up.cross(z).normalized();
    let y = z.cross(x).normalized();
    Draw::Along(
        [x.scale(width), y.scale(width), z.scale(span.max(0.001))],
        centre,
    )
}

impl Effect {
    /// Ages the effect by `delta` and says how it looks. `eye` is the camera, when there is one; `node_at` reads the
    /// node's position and is asked only when the effect's size depends on it.
    pub fn step(&mut self, delta: f64, eye: Option<Vec3>, node_at: impl FnOnce() -> Vec3) -> Draw {
        self.age += delta;
        let through = self.age / self.life;
        if through >= 1.0 {
            return Draw::Ended;
        }
        // Vector3.ONE * size * (near *) grow: each factor rounded to f32 on its own.
        let size = self.size as f32;
        let seen = || {
            if eye.is_some() {
                distance_scale(eye, node_at()) as f32
            } else {
                1.0
            }
        };
        let look = |scale: f32, transparency: f64| Draw::Look {
            at: None,
            scale,
            transparency,
            energy: None,
        };
        match self.kind {
            Kind::Script => Draw::Script(through),
            Kind::Tracer => self.streak(through, eye, STREAK),
            Kind::WideTracer => self.streak(through, eye, WIDE_STREAK),
            Kind::Beam => Draw::Fade(clampf(
                (through - self.hold) / (1.0 - self.hold).max(0.001),
                0.0,
                1.0,
            )),
            Kind::Flashlight => Draw::Energy(self.energy * (1.0 - through)),
            Kind::Flash => Draw::Look {
                at: None,
                scale: size * (1.0 - through * 0.45) as f32,
                transparency: through,
                energy: Some(self.energy * (1.0 - through)),
            },
            Kind::OpeningFlash => Draw::Look {
                at: None,
                scale: size * (1.0 + through * 0.6) as f32,
                transparency: through * through,
                energy: Some(self.energy * (1.0 - through)),
            },
            Kind::Spark => look(size * seen() * (1.0 - through * 0.5) as f32, through),
            Kind::Puff => look(
                size * seen() * (0.6 + through * 1.4) as f32,
                0.1 + through * 0.9,
            ),
            Kind::Hit => look(
                size * seen() * (0.7 + through.sqrt() * 0.8) as f32,
                through * through,
            ),
            Kind::Mist => Draw::Look {
                scale: size * seen() * (0.5 + through * 1.2) as f32,
                at: Some(self.from + self.to.scale(self.age)),
                transparency: 0.3 + through * 0.7,
                energy: None,
            },
        }
    }

    /// The bright segment travelling from the gun to the wall.
    fn streak(&self, through: f64, eye: Option<Vec3>, most: f64) -> Draw {
        let (from, to) = (self.from, self.to);
        let total = f64::from(from.distance_to(to));
        let head = minf(total, total * through * 1.15 + self.length * 0.5);
        let tail = (head - self.length).max(0.0);
        let w = (((head + tail) * 0.5) / total.max(0.001)) as f32;
        let mid = Vec3::new(
            lerp_f32(from.x, to.x, w),
            lerp_f32(from.y, to.y, w),
            lerp_f32(from.z, to.z, w),
        );
        let span = (head - tail).max(0.001);
        along(
            mid,
            to - from,
            span,
            screen_width(eye, mid, self.width, most),
        )
    }
}

/// How a bullet mark looks at `age` of `life`: holding, fading at this transparency, or done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Holding,
    Fading(f64),
    Done,
}

pub fn mark(age: f64, life: f64) -> Mark {
    if age < life * 0.75 {
        return Mark::Holding;
    }
    let through = age / life;
    if through >= 1.0 {
        return Mark::Done;
    }
    Mark::Fading(clampf((through - 0.75) / 0.25, 0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(kind: Kind) -> Effect {
        Effect {
            kind,
            life: 1.0,
            size: 2.0,
            ..Effect::default()
        }
    }

    fn origin() -> Vec3 {
        Vec3::default()
    }

    #[test]
    fn a_life_ends_and_a_script_row_is_only_aged() {
        let mut fx = effect(Kind::Script);
        assert_eq!(fx.step(0.5, None, origin), Draw::Script(0.5));
        assert_eq!(fx.step(0.5, None, origin), Draw::Ended);
    }

    #[test]
    fn a_tracer_travels_along_its_line() {
        let mut fx = Effect {
            to: Vec3::new(0.0, 0.0, 100.0),
            length: 4.0,
            width: 0.004,
            ..effect(Kind::Tracer)
        };
        let Draw::Along(cols, at) = fx.step(0.5, None, origin) else {
            panic!("no streak");
        };
        // Head at 100 * 0.5 * 1.15 + 2 = 59.5, tail 4 behind it; as wide as from four metres with no camera.
        assert!((at.z - 57.5).abs() < 1e-4, "{at:?}");
        assert!((cols[2].z - 4.0).abs() < 1e-5, "{cols:?}");
        assert!((cols[0].length() - 0.016).abs() < 1e-6, "{cols:?}");
        fx.to = Vec3::default();
        assert_eq!(fx.step(0.1, None, origin), Draw::Still);
    }

    #[test]
    fn a_wide_tracer_grows_past_a_tracers_limit() {
        for (kind, across) in [(Kind::Tracer, 0.08), (Kind::WideTracer, 0.2)] {
            let mut fx = Effect {
                to: Vec3::new(0.0, 0.0, 100.0),
                length: 4.0,
                width: 0.004,
                ..effect(kind)
            };
            let eye = Some(Vec3::new(0.0, 50.0, 57.5));
            let Draw::Along(cols, _) = fx.step(0.5, eye, origin) else {
                panic!("no streak");
            };
            assert!(
                (cols[0].length() - across).abs() < 1e-5,
                "{kind:?} {cols:?}"
            );
        }
    }

    #[test]
    fn an_opening_flash_grows_while_its_light_dies() {
        let mut fx = Effect {
            energy: 4.0,
            ..effect(Kind::OpeningFlash)
        };
        let Draw::Look {
            scale,
            transparency,
            energy,
            ..
        } = fx.step(0.5, None, origin)
        else {
            panic!("no flash");
        };
        assert!((scale - 2.6).abs() < 1e-6, "{scale}");
        assert_eq!((transparency, energy), (0.25, Some(2.0)));
    }

    #[test]
    fn a_beam_holds_then_fades() {
        let mut fx = Effect {
            hold: 0.5,
            ..effect(Kind::Beam)
        };
        assert_eq!(fx.step(0.25, None, origin), Draw::Fade(0.0));
        assert_eq!(fx.step(0.5, None, origin), Draw::Fade(0.5));
    }

    #[test]
    fn a_far_spark_is_drawn_larger_and_a_mist_drifts() {
        let eye = Some(Vec3::new(0.0, 0.0, 12.0));
        let Draw::Look { scale, .. } = effect(Kind::Spark).step(0.5, eye, origin) else {
            panic!("no spark");
        };
        assert_eq!(scale, 2.0 * 2.0 * 0.75);
        let mut mist = Effect {
            from: Vec3::new(1.0, 0.0, 0.0),
            to: Vec3::new(0.0, 2.0, 0.0),
            ..effect(Kind::Mist)
        };
        let Draw::Look { at, .. } = mist.step(0.5, None, || panic!("no camera, no read")) else {
            panic!("no mist");
        };
        assert_eq!(at, Some(Vec3::new(1.0, 1.0, 0.0)));
    }

    #[test]
    fn a_mark_holds_fades_and_ends() {
        assert_eq!(mark(5.9, 8.0), Mark::Holding);
        assert_eq!(mark(7.0, 8.0), Mark::Fading(0.5));
        assert_eq!(mark(8.0, 8.0), Mark::Done);
    }
}
