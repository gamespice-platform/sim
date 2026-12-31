use super::*;
pub(super) fn draw(o: &mut View, id: &StringName, rect: Rect2, ink: Color) -> bool {
    let c = rect.center();
    let s = rect.size.x.min(rect.size.y);
    let w = (s * 0.07).max(2.);
    let dim = alpha(ink, ink.a * 0.55);
    match id.to_string().as_str() {
        "red_dot" => {
            rail(o, c, s, 0.34, ink);
            o.draw_rect_ex(
                Rect2::new(
                    c + Vector2::new(-0.18, -0.20) * s,
                    Vector2::new(0.36, 0.30) * s,
                ),
                ink,
            )
            .filled(false)
            .width(w)
            .done();
            o.draw_circle(c + Vector2::new(0.0, -0.05) * s, s * 0.035, ink);
        }
        "holo" => {
            rail(o, c, s, 0.40, ink);
            o.draw_rect_ex(
                Rect2::new(
                    c + Vector2::new(-0.22, -0.30) * s,
                    Vector2::new(0.44, 0.42) * s,
                ),
                ink,
            )
            .filled(false)
            .width(w)
            .done();
            o.draw_arc_ex(
                c + Vector2::new(0.0, -0.10) * s,
                s * 0.08,
                0.0,
                std::f32::consts::TAU,
                20,
                ink,
            )
            .width(w * 0.7)
            .done();
            o.draw_circle(c + Vector2::new(0.0, -0.10) * s, s * 0.02, ink);
        }
        "prism_3x" => {
            rail(o, c, s, 0.34, ink);
            o.draw_colored_polygon(
                &PackedVector2Array::from(
                    &[
                        c + Vector2::new(-0.30, -0.10) * s,
                        c + Vector2::new(-0.30, 0.20) * s,
                        c + Vector2::new(0.14, 0.20) * s,
                        c + Vector2::new(0.14, -0.04) * s,
                        c + Vector2::new(0.06, -0.20) * s,
                        c + Vector2::new(-0.10, -0.20) * s,
                        c + Vector2::new(-0.22, -0.10) * s,
                    ][..],
                ),
                dim,
            );
            o.draw_rect(
                Rect2::new(
                    c + Vector2::new(-0.34, -0.12) * s,
                    Vector2::new(0.07, 0.34) * s,
                ),
                ink,
            );
        }
        "scope_6x" => {
            o.draw_rect(
                Rect2::new(
                    c + Vector2::new(-0.42, -0.06) * s,
                    Vector2::new(0.84, 0.14) * s,
                ),
                dim,
            );
            o.draw_colored_polygon(
                &PackedVector2Array::from(
                    &[
                        c + Vector2::new(-0.42, -0.06) * s,
                        c + Vector2::new(-0.50, -0.16) * s,
                        c + Vector2::new(-0.50, 0.18) * s,
                        c + Vector2::new(-0.42, 0.08) * s,
                    ][..],
                ),
                ink,
            );
            o.draw_rect(
                Rect2::new(
                    c + Vector2::new(0.36, -0.12) * s,
                    Vector2::new(0.08, 0.26) * s,
                ),
                ink,
            );
            for x in [-0.22, 0.20] {
                o.draw_rect(
                    Rect2::new(c + Vector2::new(x, 0.08) * s, Vector2::new(0.07, 0.16) * s),
                    ink,
                );
            }
        }
        "suppressor" => {
            o.draw_rect(
                Rect2::new(
                    c + Vector2::new(-0.46, -0.11) * s,
                    Vector2::new(0.92, 0.22) * s,
                ),
                dim,
            );
            for x in [-0.24, 0.0, 0.24] {
                o.draw_line_ex(
                    c + Vector2::new(x, -0.11) * s,
                    c + Vector2::new(x, 0.11) * s,
                    ink,
                )
                .width(w)
                .done();
            }
            o.draw_rect_ex(
                Rect2::new(
                    c + Vector2::new(-0.46, -0.11) * s,
                    Vector2::new(0.92, 0.22) * s,
                ),
                ink,
            )
            .filled(false)
            .width(w)
            .done();
        }
        "compensator" => {
            o.draw_rect(
                Rect2::new(
                    c + Vector2::new(-0.26, -0.13) * s,
                    Vector2::new(0.52, 0.26) * s,
                ),
                dim,
            );
            for x in [-0.12, 0.0, 0.12] {
                o.draw_rect(
                    Rect2::new(
                        c + Vector2::new(x - 0.025, -0.13) * s,
                        Vector2::new(0.05, 0.08) * s,
                    ),
                    ink,
                );
            }
            o.draw_rect_ex(
                Rect2::new(
                    c + Vector2::new(-0.26, -0.13) * s,
                    Vector2::new(0.52, 0.26) * s,
                ),
                ink,
            )
            .filled(false)
            .width(w)
            .done();
        }
        "vertical_grip" => {
            o.draw_rect(
                Rect2::new(
                    c + Vector2::new(-0.30, -0.30) * s,
                    Vector2::new(0.60, 0.10) * s,
                ),
                ink,
            );
            o.draw_colored_polygon(
                &PackedVector2Array::from(
                    &[
                        c + Vector2::new(-0.07, -0.20) * s,
                        c + Vector2::new(0.07, -0.20) * s,
                        c + Vector2::new(0.11, 0.34) * s,
                        c + Vector2::new(-0.11, 0.34) * s,
                    ][..],
                ),
                dim,
            );
            for y in [0.0, 0.1, 0.2] {
                o.draw_line_ex(
                    c + Vector2::new(-0.09, y) * s,
                    c + Vector2::new(0.09, y) * s,
                    ink,
                )
                .width(w * 0.7)
                .done();
            }
        }
        "angled_grip" => {
            o.draw_rect(
                Rect2::new(
                    c + Vector2::new(-0.30, -0.30) * s,
                    Vector2::new(0.60, 0.10) * s,
                ),
                ink,
            );
            o.draw_colored_polygon(
                &PackedVector2Array::from(
                    &[
                        c + Vector2::new(-0.14, -0.20) * s,
                        c + Vector2::new(-0.02, -0.20) * s,
                        c + Vector2::new(0.30, 0.20) * s,
                        c + Vector2::new(0.18, 0.26) * s,
                    ][..],
                ),
                dim,
            );
            o.draw_line_ex(
                c + Vector2::new(-0.08, -0.20) * s,
                c + Vector2::new(0.24, 0.23) * s,
                ink,
            )
            .width(w * 0.7)
            .done();
        }
        "laser" => {
            o.draw_rect(
                Rect2::new(
                    c + Vector2::new(-0.36, -0.14) * s,
                    Vector2::new(0.42, 0.28) * s,
                ),
                dim,
            );
            o.draw_rect_ex(
                Rect2::new(
                    c + Vector2::new(-0.36, -0.14) * s,
                    Vector2::new(0.42, 0.28) * s,
                ),
                ink,
            )
            .filled(false)
            .width(w)
            .done();
            o.draw_rect(
                Rect2::new(
                    c + Vector2::new(0.06, -0.05) * s,
                    Vector2::new(0.10, 0.10) * s,
                ),
                ink,
            );
            o.draw_line_ex(
                c + Vector2::new(0.16, 0.0) * s,
                c + Vector2::new(0.46, 0.0) * s,
                Color::from_rgba(1.0, 0.25, 0.25, ink.a),
            )
            .width(w)
            .done();
        }
        "extended_mag" => {
            o.draw_colored_polygon(
                &PackedVector2Array::from(
                    &[
                        c + Vector2::new(-0.14, -0.40) * s,
                        c + Vector2::new(0.10, -0.40) * s,
                        c + Vector2::new(0.20, 0.40) * s,
                        c + Vector2::new(-0.04, 0.40) * s,
                    ][..],
                ),
                dim,
            );
            for y in [-0.2, 0.0, 0.2] {
                o.draw_line_ex(
                    c + Vector2::new(-0.10 + y * 0.1, y) * s,
                    c + Vector2::new(0.14 + y * 0.1, y) * s,
                    ink,
                )
                .width(w * 0.7)
                .done();
            }
            o.draw_rect(
                Rect2::new(
                    c + Vector2::new(-0.08, 0.36) * s,
                    Vector2::new(0.30, 0.06) * s,
                ),
                ink,
            );
        }
        "rocketjump" => {
            o.draw_colored_polygon(
                &PackedVector2Array::from(
                    &[
                        c + Vector2::new(0.44, 0.0) * s,
                        c + Vector2::new(0.20, -0.12) * s,
                        c + Vector2::new(-0.30, -0.12) * s,
                        c + Vector2::new(-0.30, 0.12) * s,
                        c + Vector2::new(0.20, 0.12) * s,
                    ][..],
                ),
                dim,
            );
            o.draw_colored_polygon(
                &PackedVector2Array::from(
                    &[
                        c + Vector2::new(-0.30, -0.12) * s,
                        c + Vector2::new(-0.44, -0.24) * s,
                        c + Vector2::new(-0.36, 0.0) * s,
                    ][..],
                ),
                ink,
            );
            o.draw_colored_polygon(
                &PackedVector2Array::from(
                    &[
                        c + Vector2::new(-0.30, 0.12) * s,
                        c + Vector2::new(-0.44, 0.24) * s,
                        c + Vector2::new(-0.36, 0.0) * s,
                    ][..],
                ),
                ink,
            );
        }
        _ => return false,
    }
    true
}
fn rail(o: &mut View, c: Vector2, s: f32, half: f32, ink: Color) {
    o.draw_rect(
        Rect2::new(
            c + Vector2::new(-half, 0.20) * s,
            Vector2::new(half * 2., 0.07) * s,
        ),
        ink,
    );
}
