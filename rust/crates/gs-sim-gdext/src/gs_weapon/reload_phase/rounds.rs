use super::{Plan, dict, name, num};
use godot::prelude::*;
impl Plan<'_> {
    fn part(&self, key: &str, default: &str) -> StringName {
        self.spec
            .get(key)
            .map_or_else(|| name(default), |v| StringName::from(&v.stringify()))
    }
    fn carried(&mut self, part: StringName, index: i64, until: &str) {
        let start = self.mid(&format!("fetch_{index}"));
        let end = self.t1(&format!("{until}_{index}"));
        self.prop(
            part,
            varray![&varray![start, end, "hand", Vector3::ZERO, 0i64]],
        );
    }
    fn swing(&mut self) {
        if !self.zee && self.spec.contains_key("drum") {
            let swing = num(&dict(&self.spec, "drum"), "swing", 90.);
            let keys = varray![
                &varray![self.t0("open"), 0.0f64],
                &varray![self.t1("open"), swing],
                &varray![self.t0("close"), swing],
                &varray![self.t1("close"), 0.0f64]
            ];
            self.seq.set("drum_keys", &keys.to_variant());
        }
    }
    pub fn revolver(&mut self, eject: i64, missing: i64) {
        self.phase("open", 0.12, "open", "cylinder");
        self.offset("dump", 0.12, "dump", "cylinder", Vector3::new(0., 0.02, 0.));
        let single = self.part("loader", "speedloader") == "single";
        self.seq.set("loaded", &missing.to_variant());
        if single {
            for i in 0..missing {
                self.phase(
                    &format!("fetch_{i}"),
                    0.30 / missing as f64,
                    "open",
                    if i > 0 { "near" } else { "pouch" },
                );
                self.offset(
                    &format!("load_{i}"),
                    0.24 / missing as f64,
                    "open",
                    "cylinder",
                    Vector3::new(0., 0.02, 0.03),
                );
            }
        } else {
            self.phase("fetch", 0.16, "open", "pouch");
            self.offset(
                "load",
                0.16,
                "open",
                "cylinder",
                Vector3::new(0., 0.03, 0.04),
            );
            self.offset(
                "twist",
                0.06,
                "open",
                "cylinder",
                Vector3::new(0., 0.025, 0.035),
            );
        }
        self.offset(
            "close",
            0.10,
            "cant",
            "cylinder",
            Vector3::new(0.03, 0., 0.),
        );
        self.phase("return", 0.10, "settle", "fore");
        self.phase("rest", 0.05, "rest", "fore");
        self.eject(name("casing"), eject, "dump", "cylinder");
        if single {
            for i in 0..missing {
                self.carried(name("round"), i, "load");
            }
        } else {
            self.prop(
                name("speedloader"),
                varray![&varray![
                    self.mid("fetch"),
                    self.t1("twist"),
                    "hand",
                    Vector3::ZERO,
                    0i64
                ]],
            );
        }
        self.swing();
    }
    pub fn launcher(&mut self, eject: i64, count: i64) {
        self.phase("open", 0.10, "break", "breech");
        self.offset(
            "eject",
            0.08 + 0.02 * eject as f64,
            "break",
            "breech",
            Vector3::new(0., 0.03, 0.03),
        );
        let part = self.part("round", "grenade");
        let rocket = self.zee && part == "rocket";
        for i in 0..count {
            self.phase(
                &format!("fetch_{i}"),
                (if rocket { 0.14 } else { 0.34 }) / count as f64,
                "break",
                if i == 0 { "pouch" } else { "near" },
            );
            if rocket {
                self.offset(
                    &format!("raise_{i}"),
                    0.12 / count as f64,
                    "break",
                    "breech",
                    Vector3::new(-0.10, -0.08, 0.),
                );
            }
            self.offset(
                &format!("load_{i}"),
                (if rocket { 0.34 } else { 0.26 }) / count as f64,
                "break",
                "breech",
                Vector3::new(0., 0.01, 0.02),
            );
        }
        self.offset("close", 0.10, "cant", "breech", Vector3::new(0., 0.05, 0.));
        self.phase("return", 0.08, "settle", "fore");
        self.phase("rest", 0.04, "rest", "fore");
        self.swing();
        self.eject(self.part("case", "grenade_case"), eject, "eject", "breech");
        for i in 0..count {
            self.carried(part.clone(), i, "load");
        }
    }
    pub fn rocket(&mut self, count: i64) {
        let scale = self.seq.get("prop_scale").to::<f64>() as f32;
        let clear = Vector3::new(0., 0., -0.21 * scale - 0.03);
        let home = Vector3::new(0., 0., 0.01 * scale);
        let hold = Vector3::new(0., -0.035, 0.21 * scale);
        let out = Vector3::new(-90., 0., 0.);
        self.phase("level", 0.08, "level", "fore");
        for i in 0..count {
            self.phase(
                &format!("fetch_{i}"),
                0.24 / count as f64,
                "level",
                if i == 0 { "pouch" } else { "near" },
            );
            self.offset(
                &format!("present_{i}"),
                0.12 / count as f64,
                "level",
                "muzzle",
                clear + Vector3::new(-0.10, -0.03, 0.02),
            );
            self.offset(
                &format!("align_{i}"),
                0.05 / count as f64,
                "level",
                "muzzle",
                clear,
            );
            self.offset(
                &format!("bore_{i}"),
                0.03 / count as f64,
                "level",
                "muzzle",
                clear,
            );
            self.offset(
                &format!("load_{i}"),
                0.22 / count as f64,
                "level",
                "muzzle",
                home + Vector3::new(0., 0., -0.04),
            );
        }
        self.offset("seat", 0.18, "level", "muzzle", home);
        self.offset("let_go", 0.02, "level", "muzzle", home);
        self.phase("return", 0.05, "settle", "fore");
        self.phase("rest", 0.01, "rest", "fore");
        for i in 0..count {
            let until = if i == count - 1 {
                self.t1("seat")
            } else {
                self.t1(&format!("load_{i}"))
            };
            self.prop(
                self.part("round", "rocket"),
                varray![&varray![
                    self.t1(&format!("fetch_{i}")),
                    until,
                    "hand",
                    hold,
                    0i64,
                    out,
                    out
                ]],
            );
        }
    }
    pub fn tube(&mut self, count: i64, share: f64) {
        let push = Vector3::new(0., -0.01, -0.03);
        let roll = Vector3::new(0., -0.04, 0.02);
        let pump = Vector3::new(0., 0., 0.10);
        if !self.zee && share > 0.0 {
            let start = share.clamp(0., 1.);
            let round = if count > 1 {
                (1. - start) / (count - 1) as f64
            } else {
                0.
            };
            let tail = if count == 1 {
                0.35
            } else {
                (0.6 * round).clamp(0.06, 0.3)
            };
            let first = start * (1. - tail);
            self.offset("roll", first * 0.25, "roll", "under", roll);
            self.phase("fetch_0", first * 0.4, "roll", "pouch");
            self.offset("push_0", first * 0.35, "roll", "under", push);
            for i in 1..count {
                let half = round * (1. - tail) * 0.5;
                self.phase(&format!("fetch_{i}"), half, "roll", "near");
                self.offset(&format!("push_{i}"), half, "roll", "under", push);
            }
            if self.empty {
                self.offset("pump_back", tail * 0.30, "cant", "fore", pump);
                self.phase("pump", tail * 0.25, "cant", "fore");
                self.phase("rest", tail * 0.45, "rest", "fore");
            } else {
                self.phase("return", tail * 0.6, "settle", "fore");
                self.phase("rest", tail * 0.4, "rest", "fore");
            }
        } else {
            let per = (if share > 0.0 { 1.0 - share } else { 0.6 }) / count as f64;
            self.offset(
                "roll",
                if share > 0.0 { share } else { 0.14 },
                "roll",
                "under",
                roll,
            );
            for i in 0..count {
                let scale = if self.empty && i == count - 1 {
                    0.55
                } else if self.zee && i == count - 1 {
                    0.6
                } else {
                    1.0
                };
                let half = per * scale * 0.5;
                self.phase(
                    &format!("fetch_{i}"),
                    half,
                    "roll",
                    if i == 0 { "pouch" } else { "near" },
                );
                self.offset(&format!("push_{i}"), half, "roll", "under", push);
            }
            if self.empty {
                self.offset("pump_back", per * 0.2, "cant", "fore", pump);
                self.phase("pump", per * 0.15, "cant", "fore");
                self.phase("rest", per * 0.1, "rest", "fore");
            } else if self.zee {
                self.phase("return", per * 0.28, "settle", "fore");
                self.phase("rest", per * 0.12, "rest", "fore");
            } else {
                self.phase("rest", 0.001, "rest", "fore");
            }
        }
        for i in 0..count {
            self.carried(self.part("round", "shell"), i, "push");
        }
    }
    pub fn bolt(&mut self, clips: i64, part: StringName) {
        let single = part != "clip";
        let at = if single || self.zee { "port" } else { "clip" };
        let zero = Vector3::ZERO;
        let up = Vector3::new(0., 0.03, 0.);
        let back = Vector3::new(0., 0.03, 0.09);
        let loops = Vector3::new(-0.10, -0.08, 0.06);
        let carry = Vector3::new(0., 0.035, 0.);
        let n = clips as f64;
        self.hands("lift", 0.08, "port", "fore", zero, "bolt", zero);
        self.hands("bolt_up", 0.06, "port", "fore", zero, "bolt", up);
        self.hands("bolt_back", 0.08, "port", "fore", zero, "bolt", back);
        for i in 0..clips {
            if self.zee {
                self.hands(
                    &format!("fetch_{i}"),
                    0.24 / n,
                    "port",
                    if i == 0 { "pouch" } else { "near" },
                    zero,
                    "bolt",
                    back,
                );
                self.hands(
                    &format!("clip_{i}"),
                    0.10 / n,
                    "port",
                    "port",
                    Vector3::new(0., 0.07, 0.),
                    "bolt",
                    back,
                );
                self.hands(
                    &format!("press_{i}"),
                    0.12 / n,
                    "port",
                    "port",
                    Vector3::new(0., 0.02, 0.),
                    "bolt",
                    back,
                );
            } else {
                if i == 0 {
                    self.hands(
                        "fetch_0",
                        0.08 + 0.16 / n,
                        "port",
                        "pouch",
                        zero,
                        "bolt",
                        back,
                    );
                    self.hands("rise_0", 0.06, "port", "port", loops, "bolt", back);
                } else {
                    self.hands(
                        &format!("fetch_{i}"),
                        0.16 / n,
                        "port",
                        "port",
                        loops,
                        "bolt",
                        back,
                    );
                }
                self.hands(
                    &format!("side_{i}"),
                    0.10 / n,
                    "port",
                    "port",
                    Vector3::new(-0.08, -0.02, 0.02),
                    "bolt",
                    back,
                );
                let set = if single { 0.014 } else { 0. };
                let seat = if single { 0.006 } else { 0. };
                let press = if single { -0.010 } else { -0.025 };
                for (label, w, h) in [
                    ("clip", 0.10, set),
                    ("seat", 0.05, seat),
                    ("press", 0.10, press),
                ] {
                    self.hands(
                        &format!("{label}_{i}"),
                        w / n,
                        "port",
                        at,
                        Vector3::new(0., h, 0.) - carry,
                        "bolt",
                        back,
                    );
                }
            }
        }
        self.hands("bolt_fwd", 0.08, "port", "fore", zero, "bolt", up);
        self.hands("bolt_down", 0.05, "port", "fore", zero, "bolt", zero);
        self.phase("return", 0.06, "settle", "fore");
        self.phase("rest", 0.05, "rest", "fore");
        self.eject(
            name("casing"),
            self.seq.get("ejected").to(),
            "bolt_back",
            "port",
        );
        for i in 0..clips {
            if self.zee {
                let clip = self.t1(&format!("clip_{i}"));
                self.prop(
                    name("clip"),
                    varray![
                        &varray![self.mid(&format!("fetch_{i}")), clip, "hand", zero, 0i64],
                        &varray![
                            clip,
                            self.t1(&format!("press_{i}")),
                            "at",
                            self.point("port") + Vector3::new(0., 0.05, 0.),
                            0i64
                        ]
                    ],
                );
            } else {
                self.carried(part.clone(), i, "press");
            }
        }
    }
    pub fn belt(&mut self, stub: bool) {
        let held = if self.zee {
            name("heavy")
        } else {
            self.part("held", "heavy")
        }
        .to_string();
        let zero = Vector3::ZERO;
        self.phase("lift", 0.07, &held, "cover");
        self.offset(
            "cover_open",
            0.07,
            &held,
            "cover",
            Vector3::new(0., 0.09, -0.02),
        );
        self.offset("box_grab", 0.06, &held, "well", Vector3::new(0., -0.02, 0.));
        self.phase("box_out", 0.09, &held, "below");
        self.phase("fetch", 0.13, &held, "pouch");
        self.offset("box_in", 0.11, &held, "well", Vector3::new(0., -0.03, 0.));
        self.offset("belt_lay", 0.10, &held, "cover", Vector3::new(0., 0.02, 0.));
        self.offset(
            "cover_close",
            0.08,
            &held,
            "cover",
            Vector3::new(0., 0.10, -0.02),
        );
        self.phase("slap", 0.05, &held, "cover");
        if self.empty {
            if !self.zee {
                self.phase("hold", 0.05, "cant", "fore");
            }
            self.hands("charge", 0.07, "cant", "fore", zero, "bolt", zero);
            self.hands(
                "charge_back",
                0.06,
                "cant",
                "fore",
                zero,
                "bolt",
                Vector3::new(0., 0., 0.09),
            );
        }
        self.phase("return", 0.08, "settle", "fore");
        self.phase("rest", 0.05, "rest", "fore");
        let start = self.t0(if self.zee { "box_grab" } else { "box_out" });
        let end = self.t1("box_in");
        self.seq.set("own_out", &varray![start, end].to_variant());
        self.magazine_prop(
            name("ammo_box"),
            varray![&varray![
                self.t0("box_out"),
                self.t1("box_out") + 0.06,
                "fall",
                self.point("well"),
                0i64
            ]],
        );
        self.magazine_prop(
            name("ammo_box"),
            varray![&varray![self.mid("fetch"), end, "hand", zero, 0i64]],
        );
        let lay = self.t1("belt_lay");
        self.prop(
            name("belt"),
            varray![
                &varray![end, lay, "hand", zero, 0i64],
                &varray![lay, self.t1("slap"), "at", self.point("cover"), 0i64]
            ],
        );
        if stub {
            let t = self.t1("cover_open");
            self.prop(
                name("belt"),
                varray![&varray![t, t + 0.08, "fall", self.point("cover"), 0i64]],
            );
        }
    }
}
