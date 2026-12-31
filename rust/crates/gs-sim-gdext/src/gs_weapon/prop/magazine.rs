use super::*;
use std::f32::consts::{FRAC_PI_2, TAU};
pub(super) fn cell() -> Model {
    let mut root = named("Cell");
    let cap = mat(0.32, 0.34, 0.40, 0.3, 0.5);
    let band = mat(0.12, 0.13, 0.16, 0., 0.7);
    let mut charge = mat(0.25, 0.95, 1., 0., 0.3);
    charge.set("emission_enabled", &true.to_variant());
    charge.set("emission", &Color::from_rgb(0.25, 0.95, 1.).to_variant());
    charge.set("emission_energy_multiplier", &1.6f64.to_variant());
    let id = Basis::IDENTITY;
    cylinder(
        &mut root,
        0.034,
        0.030,
        Vector3::new(0., 0.015, 0.),
        &cap,
        id,
    );
    cylinder(
        &mut root,
        0.027,
        0.090,
        Vector3::new(0., 0.075, 0.),
        &charge,
        id,
    );
    for y in [0.050, 0.075, 0.100] {
        cylinder(&mut root, 0.029, 0.006, Vector3::new(0., y, 0.), &band, id);
    }
    cylinder(
        &mut root,
        0.034,
        0.030,
        Vector3::new(0., 0.135, 0.),
        &cap,
        id,
    );
    cylinder(
        &mut root,
        0.015,
        0.012,
        Vector3::new(0., 0.156, 0.),
        &band,
        id,
    );
    root
}
pub(super) fn ammo_box(zee: bool) -> Model {
    let mut root = named("AmmoBox");
    let (olive, lid, dark) = if zee {
        (
            mat(0.42, 0.50, 0.26, 0., 0.8),
            mat(0.28, 0.33, 0.18, 0., 0.8),
            mat(0.12, 0.13, 0.16, 0., 0.7),
        )
    } else {
        (
            mat(0.27, 0.31, 0.19, 0.45, 0.5),
            mat(0.20, 0.23, 0.14, 0.45, 0.5),
            mat(0.12, 0.13, 0.16, 0.5, 0.5),
        )
    };
    let id = Basis::IDENTITY;
    let along = basis(Vector3::RIGHT, FRAC_PI_2);
    block(
        &mut root,
        Vector3::new(0.075, 0.10, 0.15),
        Vector3::new(0., 0.05, 0.),
        &olive,
        id,
    );
    block(
        &mut root,
        Vector3::new(0.083, 0.014, 0.158),
        Vector3::new(0., 0.104, 0.),
        &lid,
        id,
    );
    if zee {
        block(
            &mut root,
            Vector3::new(0.012, 0.016, 0.05),
            Vector3::new(0.0435, 0.055, 0.),
            &dark,
            id,
        );
        block(
            &mut root,
            Vector3::new(0.0765, 0.09, 0.012),
            Vector3::new(0., 0.05, 0.055),
            &lid,
            id,
        );
    } else {
        let stencil = mat(0.90, 0.74, 0.18, 0., 0.7);
        block(
            &mut root,
            Vector3::new(0.079, 0.008, 0.154),
            Vector3::new(0., 0.004, 0.),
            &lid,
            id,
        );
        for face in [-0.0375, 0.0375] {
            for z in [-0.052, 0.052] {
                block(
                    &mut root,
                    Vector3::new(0.005, 0.074, 0.010),
                    Vector3::new(face, 0.048, z),
                    &lid,
                    id,
                );
            }
            block(
                &mut root,
                Vector3::new(0.002, 0.016, 0.070),
                Vector3::new(face, 0.042, 0.),
                &stencil,
                id,
            );
        }
        block(
            &mut root,
            Vector3::new(0.024, 0.040, 0.006),
            Vector3::new(0., 0.088, -0.079),
            &dark,
            id,
        );
        cylinder(
            &mut root,
            0.005,
            0.06,
            Vector3::new(0., 0.10, 0.08),
            &dark,
            basis(Vector3::BACK, FRAC_PI_2),
        );
        for z in [0.018, 0.058] {
            block(
                &mut root,
                Vector3::new(0.008, 0.016, 0.006),
                Vector3::new(0.018, 0.118, z),
                &dark,
                id,
            );
        }
        cylinder(
            &mut root,
            0.0045,
            0.052,
            Vector3::new(0.018, 0.128, 0.038),
            &dark,
            along,
        );
    }
    let brass = brass();
    for i in 0..7 {
        let t = i as f32 / 6.;
        let at = Vector3::new(-0.012 - 0.05 * t * t, 0.128 + 0.07 * t, 0.);
        cylinder(&mut root, 0.0085, 0.05, at, &brass, along);
        cylinder(
            &mut root,
            0.006,
            0.014,
            at + Vector3::new(0., 0., -0.032),
            &dark,
            along,
        );
        block(
            &mut root,
            Vector3::new(0.024, 0.006, 0.012),
            at + Vector3::new(0., -0.01, 0.012),
            &dark,
            basis(Vector3::BACK, (55. * t).to_radians()),
        );
    }
    root
}
pub(super) fn box_magazine(zee: bool) -> Model {
    let mut root = named("BoxMagazine");
    let id = Basis::IDENTITY;
    let along = basis(Vector3::RIGHT, FRAC_PI_2);
    if zee {
        block(
            &mut root,
            Vector3::new(0.034, 0.012, 0.05),
            Vector3::new(0., 0.006, 0.),
            &mat(0.42, 0.44, 0.50, 0.4, 0.5),
            id,
        );
        block(
            &mut root,
            Vector3::new(0.028, 0.13, 0.042),
            Vector3::new(0., 0.075, 0.),
            &mat(0.30, 0.32, 0.38, 0.3, 0.6),
            id,
        );
        cylinder(
            &mut root,
            0.0075,
            0.03,
            Vector3::new(0., 0.142, 0.002),
            &brass(),
            along,
        );
        return root;
    }
    let body = mat(0.21, 0.215, 0.22, 0.55, 0.45);
    let rib = mat(0.34, 0.345, 0.35, 0.6, 0.4);
    let plate = mat(0.45, 0.455, 0.46, 0.6, 0.35);
    let mut y = 0.012;
    let mut z = 0.;
    for i in 0..3 {
        let lean = (4.0 * i as f32).to_radians();
        let turn = basis(Vector3::RIGHT, -lean);
        let mid = Vector3::new(0., y + 0.021, z - 0.021 * lean.sin());
        block(
            &mut root,
            Vector3::new(0.028, 0.044, 0.042),
            mid,
            &body,
            turn,
        );
        for x in [-0.0145, 0.0145] {
            block(
                &mut root,
                Vector3::new(0.0035, 0.0336, 0.032),
                mid + Vector3::new(x, 0., 0.),
                &rib,
                turn,
            );
        }
        y += 0.042 * lean.cos();
        z -= 0.042 * lean.sin();
    }
    block(
        &mut root,
        Vector3::new(0.036, 0.012, 0.052),
        Vector3::new(0., 0.006, 0.),
        &plate,
        id,
    );
    block(
        &mut root,
        Vector3::new(0.030, 0.006, 0.010),
        Vector3::new(0., 0.015, 0.027),
        &plate,
        id,
    );
    block(
        &mut root,
        Vector3::new(0.030, 0.008, 0.044),
        Vector3::new(0., y + 0.002, z),
        &rib,
        id,
    );
    cylinder(
        &mut root,
        0.0075,
        0.03,
        Vector3::new(0., y + 0.012, z + 0.004),
        &mat(0.85, 0.62, 0.22, 0.7, 0.3),
        along,
    );
    root
}
pub(super) fn drum() -> Model {
    let mut root = named("DrumMagazine");
    let body = mat(0.23, 0.235, 0.24, 0.55, 0.45);
    let rim = mat(0.45, 0.455, 0.46, 0.6, 0.35);
    let rib = mat(0.34, 0.345, 0.35, 0.6, 0.4);
    let brass = mat(0.85, 0.62, 0.22, 0.7, 0.3);
    let along = basis(Vector3::BACK, FRAC_PI_2);
    let centre = Vector3::new(0., 0.085, 0.);
    block(
        &mut root,
        Vector3::new(0.030, 0.030, 0.040),
        Vector3::new(0., 0.015, 0.),
        &body,
        Basis::IDENTITY,
    );
    block(
        &mut root,
        Vector3::new(0.036, 0.008, 0.046),
        Vector3::new(0., 0.004, 0.),
        &rim,
        Basis::IDENTITY,
    );
    cylinder(&mut root, 0.068, 0.056, centre, &body, along);
    for side in [-1., 1.] {
        cylinder(
            &mut root,
            0.071,
            0.006,
            centre + Vector3::new(side * 0.030, 0., 0.),
            &rim,
            along,
        );
        cylinder(
            &mut root,
            0.024,
            0.008,
            centre + Vector3::new(side * 0.031, 0., 0.),
            &brass,
            along,
        );
        cylinder(
            &mut root,
            0.010,
            0.012,
            centre + Vector3::new(side * 0.033, 0., 0.),
            &rib,
            along,
        );
    }
    for i in 0..8 {
        let angle = TAU * i as f32 / 8.;
        block(
            &mut root,
            Vector3::new(0.060, 0.008, 0.012),
            centre + Vector3::new(0., angle.cos(), angle.sin()) * 0.066,
            &rib,
            basis(Vector3::RIGHT, -angle),
        );
    }
    cylinder(
        &mut root,
        0.0075,
        0.03,
        Vector3::new(0., 0.034, 0.),
        &brass,
        basis(Vector3::RIGHT, FRAC_PI_2),
    );
    root
}
fn round(root: &mut Model, at: Vector3) {
    let turn = basis(Vector3::RIGHT, -FRAC_PI_2);
    let brass = brass();
    let copper = mat(0.72, 0.42, 0.26, 0.7, 0.3);
    let rim = mat(0.62, 0.44, 0.18, 0.7, 0.4);
    for (top, bottom, height, z, material) in [
        (0.0061, 0.0061, 0.0016, 0.0347, &rim),
        (0.005, 0.005, 0.0014, 0.0332, &brass),
        (0.0058, 0.006, 0.038, 0.0135, &brass),
        (0.0044, 0.0058, 0.004, -0.0075, &brass),
        (0.0044, 0.0044, 0.007, -0.013, &brass),
        (0.003, 0.0042, 0.010, -0.0215, &copper),
        (0.0008, 0.003, 0.011, -0.032, &copper),
    ] {
        taper(
            root,
            bottom,
            top,
            height,
            at + Vector3::new(0., 0., z),
            material,
            turn,
            12,
        );
    }
}
pub(super) fn lying() -> Model {
    let mut root = named("Cartridge");
    round(&mut root, Vector3::ZERO);
    root
}
pub(super) fn clip(zee: bool) -> Model {
    let mut root = named("Clip");
    let id = Basis::IDENTITY;
    if zee {
        block(
            &mut root,
            Vector3::new(0.010, 0.004, 0.062),
            Vector3::new(0., 0.002, 0.),
            &mat(0.30, 0.32, 0.36, 0.6, 0.4),
            id,
        );
        for i in 0..5 {
            cylinder(
                &mut root,
                0.0055,
                0.055,
                Vector3::new(0., 0.03, -0.024 + 0.012 * i as f32),
                &brass(),
                id,
            );
        }
        return root;
    }
    let steel = mat(0.18, 0.19, 0.21, 0.7, 0.45);
    for i in 0..5 {
        round(&mut root, Vector3::new(0., 0.0122 * i as f32, 0.));
    }
    let tall = 0.065;
    let mid = 0.0244;
    block(
        &mut root,
        Vector3::new(0.0135, tall, 0.0012),
        Vector3::new(0., mid, 0.0362),
        &steel,
        id,
    );
    block(
        &mut root,
        Vector3::new(0.004, tall - 0.006, 0.001),
        Vector3::new(0., mid, 0.035),
        &mat(0.30, 0.31, 0.33, 0.8, 0.35),
        id,
    );
    for side in [-1., 1.] {
        block(
            &mut root,
            Vector3::new(0.0012, tall, 0.006),
            Vector3::new(0.0066 * side, mid, 0.033),
            &steel,
            id,
        );
        block(
            &mut root,
            Vector3::new(0.0030, tall, 0.0012),
            Vector3::new(0.0054 * side, mid, 0.0302),
            &steel,
            id,
        );
        block(
            &mut root,
            Vector3::new(0.0016, 0.004, 0.004),
            Vector3::new(0.0074 * side, -0.003, 0.034),
            &steel,
            id,
        );
    }
    root
}
