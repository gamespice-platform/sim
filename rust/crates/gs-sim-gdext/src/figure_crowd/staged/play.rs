//! A figure's clip change: which blend the cut takes, the upper body eased out of the old pose and a stride entered where its
//! feet match the ones on screen (`GSHumanoidFigure`'s clip rules and `GSHumanoidStride`'s matching time).

use super::*;
use godot::classes::Skeleton3D;
use godot::classes::animation::TrackType;
use std::cell::RefCell;
use std::collections::HashMap;

const CLIP_IDLE: usize = 0;
const CLIP_CROUCH_WALK: usize = 7;
const CLIP_SLIDE: usize = 18;

const SLIDE_BLEND: f64 = 0.2;
const CROUCH_BLEND: f64 = 0.25;
const STRIDE_BLEND: f64 = 0.15;
/// Steps a stride is searched in for the feet on screen.
const MATCH_STEPS: usize = 96;
/// How much more the planted foot counts than the lifted one.
const PLANTED: f64 = 20.0;
const HAND_BONE: &str = "Middle1.R";
const FEET: [&str; 2] = ["Foot.L", "Foot.R"];
/// Walks kept before the store starts over.
const KEPT_WALKS: usize = 512;

/// The player a figure's clips run on: the native one, else its mixer.
enum Player {
    Native(Gd<GSSimClipPlayer>),
    Mixer(Gd<AnimationPlayer>),
}

impl Player {
    fn of(k: &Kit, f: &Script) -> Option<Self> {
        field::<Gd<GSSimClipPlayer>>(f, &k.b._clips)
            .map(Self::Native)
            .or_else(|| field(f, &k.b._anim).map(Self::Mixer))
    }

    fn play(&mut self, clip: &StringName, blend: f64) {
        match self {
            Self::Native(clips) => {
                clips.bind_mut().play(clip.clone(), blend);
            }
            Self::Mixer(anim) => anim.play_ex().name(clip).custom_blend(blend).done(),
        }
    }

    fn seek(&mut self, time: f64) {
        match self {
            Self::Native(clips) => clips.bind_mut().seek(time, true),
            Self::Mixer(anim) => anim.seek_ex(time).update(true).done(),
        }
    }

    fn current(&self) -> StringName {
        match self {
            Self::Native(clips) => clips.bind().current_animation(),
            Self::Mixer(anim) => anim.get_current_animation(),
        }
    }

    fn position(&self) -> f64 {
        match self {
            Self::Native(clips) => clips.bind().current_animation_position(),
            Self::Mixer(anim) => anim.get_current_animation_position(),
        }
    }
}

/// Runs the figure's clip at [param rate], on whichever player it has.
pub(super) fn set_rate(k: &Kit, f: &mut Script, rate: f64) {
    let b = &k.b;
    if num(f, &b._rate_set) == Some(rate)
        && same(f, &b._rate_clips, f, &b._clips)
        && same(f, &b._rate_anim, f, &b._anim)
    {
        return;
    }
    write_rate(b, f, rate);
    if let Some(mut clips) = field::<Gd<GSSimClipPlayer>>(f, &b._clips) {
        clips.bind_mut().scale(rate as f32);
    }
}

pub(super) fn seek(k: &Kit, f: &Script, time: f64) {
    if let Some(mut player) = Player::of(k, f) {
        player.seek(time);
    }
}

/// How far through its stride the mixer's clip is, -1 when it plays another or has no table.
pub(super) fn mixer_fraction(k: &Kit, f: &Script, clip: &StringName) -> f64 {
    let Some(anim) = field::<Gd<AnimationPlayer>>(f, &k.b._anim) else {
        return -1.0;
    };
    if anim.get_current_animation() != *clip {
        return -1.0;
    }
    let table = clip::stride_table(k, f, clip);
    gs_sim_clips::stride::fraction(
        table.as_slice(),
        anim.get_current_animation_position(),
        anim.get_current_animation_length(),
    )
}

impl Clips {
    /// A sideways clip's straight one, any other clip itself, and whether it was sideways.
    fn straight<'a>(&'a self, clip: &'a StringName) -> (&'a StringName, bool) {
        self.sided
            .iter()
            .find(|(_, left, right)| left == clip || right == clip)
            .map_or((clip, false), |(at, ..)| (&self.all[*at], true))
    }

    /// One stride stepped to different sides: the same timing, so one may be faded to the other where it is.
    fn same_stride(&self, a: &StringName, b: &StringName) -> bool {
        let ((a_base, a_side), (b_base, b_side)) = (self.straight(a), self.straight(b));
        a != b && (a_side || b_side) && a_base == b_base
    }

    fn low(&self, clip: &StringName) -> bool {
        let all = &self.all;
        *clip == all[CLIP_SLIDE]
            || *clip == all[CLIP_CROUCH]
            || *clip == all[CLIP_AIR_TUCK]
            || *self.straight(clip).0 == all[CLIP_CROUCH_WALK]
    }
}

/// Plays [param wanted] on the figure at [param rate]; a clip it does not have plays the idle.
pub(super) fn play(k: &Kit, f: &mut Script, wanted: StringName, rate: f64) {
    let b = &k.b;
    let Some(anim) = field::<Gd<AnimationPlayer>>(f, &b._anim) else {
        return;
    };
    let was: StringName = field(f, &b.clip).unwrap_or_default();
    if was == wanted {
        set_rate(k, f, rate);
        put(f, &b._clip_seeded, true);
        return;
    }
    // An action uploaded after the clips were baked: this figure goes back to its mixer.
    if let Some(clips) = field::<Gd<GSSimClipPlayer>>(f, &b._clips)
        && anim.has_animation(&wanted)
        && !clips.bind().has_animation(wanted.clone())
    {
        call(f, &"_drop_native_clips".into(), &[]);
    }
    let mut wanted = wanted;
    if !anim.has_animation(&wanted) {
        wanted = k.clips.all[CLIP_IDLE].clone();
        if !anim.has_animation(&wanted) {
            return;
        }
    }
    set_rate(k, f, rate);
    if was == wanted {
        return;
    }
    let Some(mut player) = Player::of(k, f) else {
        return;
    };
    if !yes(f, &b._clip_seeded) {
        // The first clip after a resume is cut to: the one frozen when hidden (a slide, a crouch) is stale, and easing out of
        // it drew a kneeling sprinter with the support hand off the gun.
        put(f, &b._clip_seeded, true);
        put(f, &b.clip, wanted.to_variant());
        player.play(&wanted, 0.0);
        return;
    }
    if k.clips.same_stride(&was, &wanted) && player.current() == was {
        // Faded from where it is, as the hips take or give back the turn.
        let at = player.position();
        put(f, &b.clip, wanted.to_variant());
        player.play(&wanted, SIDE_SECONDS);
        player.seek(at);
        return;
    }
    let from = stride_fraction(k, f);
    // Into or out of a crouched or sliding clip: the stance's own time, so the head does not pop up or down.
    let stance = k.clips.low(&was) != k.clips.low(&wanted);
    let slide = &k.clips.all[CLIP_SLIDE];
    let blend = if wanted == *slide || was == *slide {
        SLIDE_BLEND
    } else if stance {
        CROUCH_BLEND
    } else {
        STRIDE_BLEND
    };
    put(f, &b.clip, wanted.to_variant());
    let skeleton = field::<Gd<Skeleton3D>>(f, &b._skeleton);
    let cross = from >= 0.0 && k.clips.strides(&wanted);
    let Some(skeleton) = skeleton.filter(|_| cross) else {
        player.play(&wanted, if cross { 0.0 } else { blend });
        return;
    };
    // A stride cut keeps the feet planted but would snap the arms, the hands and the gun with them: those ease.
    if let (Some(ease), Some(bones)) = (
        part(f, &b._ease),
        field::<AnyDictionary>(f, &"_cut_bones".into()),
    ) {
        let seconds = if stance { blend } else { STRIDE_BLEND };
        crate::figure_ease::begin(ease, &skeleton, &bones, HAND_BONE, seconds);
    }
    let to_figure = pose::space(f);
    let ids = FEET.map(|name| skeleton.find_bone(name));
    let feet = ids
        .iter()
        .all(|id| *id >= 0)
        .then(|| ids.map(|id| to_figure * skeleton.get_bone_global_pose(id).origin));
    player.play(&wanted, 0.0);
    if let (Some(feet), Some(animation), Some(model)) = (
        feet,
        anim.get_animation(&wanted),
        field::<Gd<Node3D>>(f, &b._model),
    ) {
        let prefix = model.get_path_to(&skeleton).to_string();
        let walk = walk(&animation, &skeleton, &prefix, &ids, MATCH_STEPS);
        player.seek(matching_time(
            f64::from(animation.get_length()),
            &walk,
            &to_figure,
            &feet,
        ));
    }
}

/// The time whose feet sit closest to [param feet], so a clip entered there carries the planted (lower) foot on as it was.
fn matching_time(
    length: f64,
    walk: &[Vector3],
    to_figure: &Transform3D,
    feet: &[Vector3; 2],
) -> f64 {
    let low = usize::from(feet[0].y > feet[1].y);
    let (mut best, mut least) = (0.0, f64::INFINITY);
    for (i, pair) in walk.as_chunks::<2>().0.iter().take(MATCH_STEPS).enumerate() {
        let at = [*to_figure * pair[0], *to_figure * pair[1]];
        // The planted foot must be the clip's lower one too: a run's flight would lift it off the ground.
        if (at[0].y <= at[1].y) != (low == 0) {
            continue;
        }
        let cost: f64 = (0..2)
            .map(|foot| {
                f64::from(at[foot].distance_squared_to(feet[foot]))
                    * if foot == low { PLANTED } else { 1.0 }
            })
            .sum();
        if cost < least {
            least = cost;
            best = length * i as f64 / MATCH_STEPS as f64;
        }
    }
    best
}

/// All a walk is made from, so a figure on another skeleton never shares one.
#[derive(PartialEq, Eq, Hash)]
struct WalkKey {
    animation: InstanceId,
    prefix: String,
    steps: usize,
    length: u32,
    tracks: i32,
    chain: Vec<(String, [u32; 12])>,
}

thread_local! {
    static WALKS: RefCell<HashMap<WalkKey, Rc<Vec<Vector3>>>> = RefCell::new(HashMap::new());
}

fn bits(rest: &Transform3D) -> [u32; 12] {
    let [x, y, z] = rest.basis.rows;
    let mut out = [0; 12];
    for (row, v) in [x, y, z, rest.origin].into_iter().enumerate() {
        out[row * 3] = v.x.to_bits();
        out[row * 3 + 1] = v.y.to_bits();
        out[row * 3 + 2] = v.z.to_bits();
    }
    out
}

/// A bone's part of a chain in one animation: its tracks, else its rest.
struct Link {
    at: Vector3,
    turn: Quaternion,
    scale: Vector3,
    move_track: i32,
    turn_track: i32,
}

impl Link {
    fn local(&self, animation: &Gd<Animation>, t: f64) -> Transform3D {
        let at = if self.move_track >= 0 {
            animation.position_track_interpolate(self.move_track, t)
        } else {
            self.at
        };
        let turn = if self.turn_track >= 0 {
            animation.rotation_track_interpolate(self.turn_track, t)
        } else {
            self.turn
        };
        Transform3D::new(Basis::from_quaternion(turn).scaled(self.scale), at)
    }
}

/// The feet's skeleton-space origins at [param steps] + 1 even steps through [param animation] (left, right, left...), kept:
/// every figure built on the same skeleton gets the same answer.
pub(super) fn walk(
    animation: &Gd<Animation>,
    skeleton: &Gd<Skeleton3D>,
    prefix: &str,
    feet: &[i32],
    steps: usize,
) -> Rc<Vec<Vector3>> {
    // Each foot's bones, the root first.
    let chains: Vec<Vec<i32>> = feet
        .iter()
        .map(|foot| {
            let mut chain = Vec::new();
            let mut bone = *foot;
            while bone >= 0 {
                chain.push(bone);
                bone = skeleton.get_bone_parent(bone);
            }
            chain.reverse();
            chain
        })
        .collect();
    let key = WalkKey {
        animation: animation.instance_id(),
        prefix: prefix.to_owned(),
        steps,
        length: (f64::from(animation.get_length()) as f32).to_bits(),
        tracks: animation.get_track_count(),
        chain: chains
            .iter()
            .flatten()
            .map(|bone| {
                (
                    skeleton.get_bone_name(*bone).to_string(),
                    bits(&skeleton.get_bone_rest(*bone)),
                )
            })
            .collect(),
    };
    if let Some(kept) = WALKS.with(|walks| walks.borrow().get(&key).cloned()) {
        return kept;
    }
    let links: Vec<Vec<Link>> = chains
        .iter()
        .map(|chain| {
            chain
                .iter()
                .map(|bone| {
                    let rest = skeleton.get_bone_rest(*bone);
                    let path = format!("{prefix}:{}", skeleton.get_bone_name(*bone));
                    let path = NodePath::from(path.as_str());
                    Link {
                        at: rest.origin,
                        turn: rest.basis.get_quaternion(),
                        scale: rest.basis.get_scale(),
                        move_track: animation.find_track(&path, TrackType::POSITION_3D),
                        turn_track: animation.find_track(&path, TrackType::ROTATION_3D),
                    }
                })
                .collect()
        })
        .collect();
    let length = f64::from(animation.get_length());
    let mut out = Vec::with_capacity((steps + 1) * feet.len());
    for i in 0..=steps {
        let t = length * i as f64 / steps.max(1) as f64;
        for chain in &links {
            let foot = chain.iter().fold(Transform3D::IDENTITY, |parent, link| {
                parent * link.local(animation, t)
            });
            out.push(foot.origin);
        }
    }
    let out = Rc::new(out);
    WALKS.with(|walks| {
        let mut walks = walks.borrow_mut();
        if walks.len() >= KEPT_WALKS {
            walks.clear();
        }
        walks.insert(key, Rc::clone(&out));
    });
    out
}
