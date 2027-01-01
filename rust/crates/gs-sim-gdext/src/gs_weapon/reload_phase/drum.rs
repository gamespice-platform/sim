use super::{Plan, array, dict, name, num, vector};
use godot::prelude::*;
const NOSE: Vector3 = Vector3::new(-90., 0., 0.);
impl Plan<'_> {
    fn aim(&self) -> Transform3D {
        self.anchors
            .get(&name("to_aim"))
            .map_or(Transform3D::IDENTITY, |v| v.to())
    }
    fn mouth(&self, index: i64, anchor: &str) -> Vector3 {
        let bores = self
            .spec
            .get("bores")
            .map_or_else(VarArray::new, |v| array(&v));
        if bores.is_empty() {
            return self.aim().affine_inverse() * self.point(anchor);
        }
        vector(&bores.at(index as usize % bores.len()))
    }
    fn left(&mut self, id: &str, weight: f64, gun: &str, at: Vector3) {
        self.phase(id, weight, gun, "fore");
        let phases = self.seq.get("phases").to::<VarArray>();
        phases
            .at(phases.len() - 1)
            .to::<VarDictionary>()
            .set("left", at);
    }
    fn case_time(&self, chamber: i64, eject: i64) -> f64 {
        if chamber >= eject {
            return 0.0;
        }
        let (start, end) = self.span("eject");
        start + (end - start) / eject.max(1) as f64 * (chamber as f64 + 0.5)
    }
    fn drum_key(&mut self, t: f64, degrees: f64) {
        self.seq
            .get("drum_keys")
            .to::<VarArray>()
            .push(&varray![t, degrees].to_variant());
    }
    fn round(
        &mut self,
        i: i64,
        share: f64,
        mouth: Vector3,
        chamber: i64,
        eject: i64,
        rocket: bool,
    ) {
        let aim = self.aim();
        let scale = aim.basis.get_scale().x;
        let prop = self.seq.get("prop_scale").to::<f64>() as f32;
        let size = prop / scale;
        let ahead = (aim.basis * Vector3::FORWARD).normalized_or_zero();
        let carry = Vector3::new(0., 0.035, 0.);
        let held = if rocket {
            -carry - ahead * 0.10 * prop
        } else {
            Vector3::ZERO
        };
        let pushed = if rocket {
            -carry + ahead * 0.01 * prop
        } else {
            Vector3::ZERO
        };
        let length = if rocket {
            num(&self.spec, "round_length", 0.433) as f32
        } else {
            0.10
        };
        let clear = mouth + Vector3::new(0., 0., length * size + if rocket { 0.155 } else { 0.02 });
        let lined = aim * clear - carry - held;
        let home = aim * mouth - carry - pushed;
        let pose = if rocket { "rear" } else { "swing" };
        let present = if rocket {
            Vector3::new(-0.09, -0.08, 0.03)
        } else {
            Vector3::new(-0.09, 0.07, 0.)
        };
        self.phase(
            &format!("fetch_{i}"),
            share * 0.34,
            pose,
            if rocket { "pouch" } else { "pouch_low" },
        );
        self.left(
            &format!("present_{i}"),
            share * 0.20,
            pose,
            lined + aim.basis * present,
        );
        self.left(&format!("align_{i}"), share * 0.10, pose, lined);
        self.left(&format!("bore_{i}"), share * 0.05, pose, lined);
        self.left(&format!("load_{i}"), share * 0.21, pose, home);
        self.left(&format!("push_{i}"), share * 0.10, pose, home);
        let fetch = self.t1(&format!("fetch_{i}"));
        let presented = self.t1(&format!("present_{i}"));
        let still = self.t1(&format!("bore_{i}"));
        let loaded = self.t1(&format!("load_{i}"));
        let end = self.t1(&format!("push_{i}"));
        let turn = (fetch + presented) * 0.5;
        let carried = if rocket {
            NOSE
        } else {
            Vector3::new(-20., 0., -35.)
        };
        let part = self.spec.get("round").map_or_else(
            || name(if rocket { "rocket" } else { "grenade" }),
            |v| StringName::from(&v.stringify()),
        );
        self.prop(
            part,
            varray![
                &varray![fetch, turn, "hand", held, 0i64, carried, carried],
                &varray![turn, presented, "hand", held, 0i64, carried, NOSE],
                &varray![presented, still, "hand", held, 0i64, NOSE, NOSE],
                &varray![still, loaded, "hand", held, 0i64, NOSE, NOSE, pushed],
                &varray![loaded, end, "at", aim * mouth, 0i64, NOSE, NOSE]
            ],
        );
        let opened = if rocket {
            0.0
        } else {
            self.case_time(chamber, eject)
        };
        let bore = if rocket { 0.0305 } else { 0.0205 };
        let disc = mouth + Vector3::new(0., 0., if rocket { -0.0015 } else { -0.0045 });
        self.props.push(&vdict!{"part"=>&name("open_bore"),"size"=>bore/0.02/size,"segments"=>&varray![&varray![opened,end,"drum",disc,chamber,NOSE,NOSE]]}.to_variant());
    }
    pub fn rear_tube(&mut self, count: i64, left: i64) {
        self.phase("turn", 0.08, "rear", "fore");
        for i in 0..count {
            let mouth = self.mouth(left + i, "rear");
            self.round(i, 0.76 / count as f64, mouth, 0, 0, true);
        }
        self.phase("seat", 0.03, "rear", "rear");
        let phases = self.seq.get("phases").to::<VarArray>();
        let last = phases.len() - 1;
        if last > 0 {
            let point = phases.at(last - 1).to::<VarDictionary>().at("left");
            phases.at(last).to::<VarDictionary>().set("left", &point);
        }
        self.phase("return", 0.09, "settle", "fore");
        self.phase("rest", 0.04, "rest", "fore");
        if self.spec.contains_key("drum") {
            let swing = num(&dict(&self.spec, "drum"), "swing", 90.);
            let drum_keys = varray![
                    &varray![self.t0("turn"), 0.0f64],
                    &varray![self.t1("turn"), swing],
                    &varray![self.t0("return"), swing],
                    &varray![self.t1("return"), 0.0f64]
                ]
                .to_variant();
            self.seq.set(
                "drum_keys",
                &drum_keys,
            );
        }
    }
    pub fn cylinder(&mut self, eject: i64, count: i64) {
        let gate = self.mouth(0, "cylinder");
        let aim = self.aim();
        self.offset(
            "open",
            0.09,
            "swing",
            "cylinder",
            aim.basis * Vector3::new(-0.07, -0.10, 0.06),
        );
        self.offset(
            "eject",
            0.03 + 0.022 * eject as f64,
            "swing",
            "cylinder",
            aim.basis * Vector3::new(-0.07, -0.12, 0.08),
        );
        let part = self.spec.get("case").map_or_else(
            || name("grenade_case"),
            |v| StringName::from(&v.stringify()),
        );
        let (start, end) = self.span("eject");
        let half = (end - start) / eject.max(1) as f64 * 0.5;
        for k in 0..eject {
            let out = self.case_time(k, eject);
            if k > 0 {
                self.drum_key(out - half, 60.0 * (k - 1) as f64);
            }
            self.drum_key(out, 60.0 * k as f64);
            let clear = aim * (gate + Vector3::new(-0.02, 0., 0.06));
            self.prop(
                part.clone(),
                varray![
                    &varray![out, out + half, "line", aim * gate, 0i64, NOSE, NOSE, clear],
                    &varray![
                        out + half,
                        out + half + 0.10,
                        "fall",
                        clear,
                        0i64,
                        NOSE,
                        NOSE
                    ]
                ],
            );
        }
        for i in 0..count {
            let chamber = count - 1 - i;
            self.round(i, 0.72 / count as f64, gate, chamber, eject, false);
            let key = format!("fetch_{i}");
            if i > 0 {
                self.drum_key(self.t0(&key), 60.0 * (chamber + 1) as f64);
            }
            self.drum_key(self.mid(&key), 60.0 * chamber as f64);
        }
        self.offset(
            "close",
            0.06,
            "cant",
            "cylinder",
            aim.basis * Vector3::new(-0.07, -0.08, 0.04),
        );
        self.phase("return", 0.07, "settle", "fore");
        self.phase("rest", 0.03, "rest", "fore");
    }
}
