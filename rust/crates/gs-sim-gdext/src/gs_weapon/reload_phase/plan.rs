use super::{AW_HOOKS, Obj, ZEE_HOOKS, add, name, num, vector};
use godot::prelude::*;
pub(super) struct Plan<'a> {
    pub seq: &'a mut Obj,
    pub zee: bool,
    pub spec: VarDictionary,
    pub anchors: VarDictionary,
    pub props: VarArray,
    pub empty: bool,
    custom: bool,
}
impl<'a> Plan<'a> {
    pub fn new(seq: &'a mut Obj, zee: bool) -> Self {
        let hooks = if zee { &ZEE_HOOKS } else { &AW_HOOKS };
        Self {
            zee,
            custom: hooks.own(seq) & 4 != 0,
            spec: crate::any_dict::element(&seq.get("_spec")),
            anchors: crate::any_dict::element(&seq.get("_anchors")),
            props: seq.get("props").to(),
            empty: seq.get("empty").booleanize(),
            seq,
        }
    }
    pub fn phase(&mut self, id: &str, w: f64, gun: &str, anchor: &str) {
        self.offset(id, w, gun, anchor, Vector3::ZERO)
    }
    pub fn offset(&mut self, id: &str, w: f64, gun: &str, anchor: &str, offset: Vector3) {
        self.hands(id, w, gun, anchor, offset, "grip", Vector3::ZERO)
    }
    #[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
    pub fn hands(
        &mut self,
        id: &str,
        w: f64,
        gun: &str,
        anchor: &str,
        offset: Vector3,
        right: &str,
        right_off: Vector3,
    ) {
        if self.custom {
            self.seq.call(
                "_add",
                vslice![
                    name(id),
                    w,
                    name(gun),
                    name(anchor),
                    offset,
                    name(right),
                    right_off
                ],
            );
        } else {
            add(
                self.seq,
                name(id),
                w,
                name(gun),
                name(anchor),
                offset,
                name(right),
                right_off,
            );
        }
    }
    pub fn point(&self, at: &str) -> Vector3 {
        self.anchors
            .get(&name(at))
            .map_or_else(|| self.seq.get("_grip").to(), |v| v.to())
    }
    pub fn span(&self, id: &str) -> (f64, f64) {
        let mut t = 0.0;
        for row in self.seq.get("phases").to::<VarArray>().iter_shared() {
            let phase = row.to::<VarDictionary>();
            let w = num(&phase, "w", 0.);
            if phase.at("name").to::<StringName>() == id {
                return (t, t + w);
            }
            t += w;
        }
        (t, t)
    }
    pub fn t0(&self, id: &str) -> f64 {
        self.span(id).0
    }
    pub fn t1(&self, id: &str) -> f64 {
        self.span(id).1
    }
    pub fn mid(&self, id: &str) -> f64 {
        let (a, b) = self.span(id);
        (a + b) * 0.5
    }
    pub fn prop(&mut self, part: StringName, segments: VarArray) {
        self.props
            .push(&vdict! {"part"=>&part,"segments"=>&segments}.to_variant());
    }
    pub fn magazine_prop(&mut self, part: StringName, segments: VarArray) {
        if self.zee {
            self.prop(part, segments);
        } else {
            self.props
                .push(&vdict! {"part"=>&part,"own"=>true,"segments"=>&segments}.to_variant());
        }
    }
    pub fn eject(&mut self, part: StringName, count: i64, phase: &str, from: &str) {
        let (start, end) = self.span(phase);
        let span = (end - start).max(0.02);
        let point = self.point(from);
        for i in 0..count {
            let t = start + span * 0.6 * i as f64 / count.max(1) as f64;
            self.prop(
                part.clone(),
                varray![&varray![t, (t + 0.10).min(1.0), "eject", point, i]],
            );
        }
    }
    pub fn magazine(&mut self, part: StringName, pistol: bool) {
        let gun = if pistol { "lift" } else { "tilt" };
        let gone = !self.zee && self.seq.get("mag_gone").booleanize();
        let dropped =
            !self.zee && (self.empty || self.seq.get("drop_always").booleanize()) && !gone;
        let held = !self.zee && self.seq.get("held_open").booleanize();
        let charged = self.seq.get("style").to::<StringName>() != "cell"
            && (self.empty || !self.zee && self.seq.get("charge_always").booleanize())
            && !held;
        let side = if !self.zee && self.spec.get("top_fed").is_some_and(|v| v.booleanize()) {
            -1.
        } else {
            1.
        };
        let zero = Vector3::ZERO;
        if !self.zee {
            self.seq.set("dropped", &dropped.to_variant());
            self.seq.set("charged", &charged.to_variant());
        }
        self.phase("tilt", 0.09, gun, "fore");
        if !gone {
            self.offset(
                "grab",
                0.07,
                gun,
                "well",
                Vector3::new(0., -0.03 * side, 0.),
            );
            self.phase("mag_out", 0.11, gun, "below");
        }
        if dropped {
            self.offset("drop", 0.06, gun, "below", Vector3::new(0., -0.05, 0.06));
        }
        if self.zee {
            self.phase("pouch", 0.15, gun, "pouch");
            self.offset("rise", 0.12, gun, "below", Vector3::new(0., 0.08, -0.04));
            self.offset("mag_in", 0.09, gun, "well", Vector3::new(0., -0.035, 0.));
            self.offset("seat", 0.05, gun, "well", Vector3::new(0., -0.025, 0.));
        } else {
            let back = if pistol { "lift" } else { "present" };
            self.phase("pouch", 0.12, gun, "pouch");
            self.offset("rise", 0.10, gun, "show", Vector3::new(0., -0.04, 0.02));
            self.phase("show", 0.08, back, "show");
            self.offset(
                "mag_in",
                0.08,
                back,
                "well",
                Vector3::new(0., -0.09 * side, 0.),
            );
            self.offset(
                "seat",
                0.06,
                back,
                "well",
                Vector3::new(0., -0.025 * side, 0.),
            );
            if held && self.empty && self.spec.contains_key("release") {
                let at = if pistol { "slide" } else { "release" };
                self.phase("release_reach", 0.07, "cant", at);
                self.offset("release", 0.05, "cant", at, Vector3::new(0.012, 0., 0.));
            }
        }
        if charged {
            if pistol {
                let at = if self.zee { "bolt" } else { "slide" };
                self.offset("slide", 0.08, "cant", at, Vector3::new(0., 0.02, 0.));
                self.offset("slide_back", 0.07, "cant", at, Vector3::new(0., 0.02, 0.07));
            } else {
                self.hands("charge", 0.08, "cant", "fore", zero, "bolt", zero);
                self.hands(
                    "charge_back",
                    0.07,
                    "cant",
                    "fore",
                    zero,
                    "bolt",
                    Vector3::new(0., 0., 0.08),
                );
            }
            if !self.empty {
                self.eject(
                    name("round"),
                    1,
                    if pistol { "slide_back" } else { "charge_back" },
                    "port",
                );
                self.seq.set("ejected", &1i64.to_variant());
            }
        }
        self.phase(
            "return",
            if self.zee { 0.10 } else { 0.06 },
            "settle",
            "fore",
        );
        self.phase("rest", if self.zee { 0.06 } else { 0.03 }, "rest", "fore");
        let well = self.point("well");
        let (start, end) = self.span("mag_out");
        let pouch = self.mid("pouch");
        let seat = self.t1("seat");
        if self.zee {
            let own_out = varray![self.t0("grab"), seat].to_variant();
            self.seq.set("own_out", &own_out);
            let old = if self.empty {
                varray![&varray![start, end + 0.08, "fall", well, 0i64]]
            } else {
                varray![
                    &varray![start, end, "hand", zero, 0i64],
                    &varray![self.t0("pouch"), pouch, "hand", zero, 0i64]
                ]
            };
            self.prop(part.clone(), old);
            self.prop(
                part,
                varray![&varray![pouch + 0.02, seat, "hand", zero, 0i64]],
            );
            return;
        }
        self.seq.set(
            "own_out",
            &varray![if gone { 0.0 } else { start }, seat].to_variant(),
        );
        let rock = Vector3::new(num(&self.spec, "rock", 0.) as f32, 0., 0.);
        if !gone {
            let second = if dropped {
                let t = self.t0("drop");
                varray![t, (t + 0.12).min(pouch), "drop", zero, 0i64, rock, rock]
            } else {
                varray![end, pouch, "hand", zero, 0i64, rock, rock]
            };
            self.magazine_prop(
                part.clone(),
                varray![
                    &varray![start, end, "from", well, 0i64, zero, rock],
                    &second
                ],
            );
        }
        let show = rock
            + self
                .spec
                .get("show_turn")
                .map_or(Vector3::ZERO, |v| vector(&v));
        let low = well + Vector3::new(0., -0.075 * side, 0.);
        self.magazine_prop(
            part,
            varray![
                &varray![
                    pouch + 0.02,
                    self.t1("rise"),
                    "hand",
                    zero,
                    0i64,
                    show,
                    show
                ],
                &varray![
                    self.t0("show"),
                    self.t1("show"),
                    "hand",
                    zero,
                    0i64,
                    show,
                    rock
                ],
                &varray![
                    self.t0("mag_in"),
                    self.t1("mag_in"),
                    "into",
                    low,
                    0i64,
                    rock,
                    rock * 0.5
                ],
                &varray![
                    self.t0("seat"),
                    seat,
                    "line",
                    low,
                    0i64,
                    rock * 0.5,
                    zero,
                    well
                ]
            ],
        );
    }
}
