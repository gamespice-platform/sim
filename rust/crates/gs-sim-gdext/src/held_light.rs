//! `GSSimHeldLight`: Airdrift's own flashlight, once a frame: a beam that trails the eye, and the four texels its map
//! shaders read the cone from.

use godot::classes::image::Format;
use godot::classes::{Image, ImageTexture, Node3D};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHeldLight {
    basis: Basis,
}

#[godot_api]
impl GSSimHeldLight {
    /// Puts [param light] at [param eye] moved by [param offset] (metres: right, up, forward), turned towards where the
    /// eye faces by [param follow] a second; at once when [param snap] or [param follow] is 0. Writes [param texture]
    /// through [param image], 4 x 1 `RGBAF`: position and 1; direction and the cone's cosine; [param colour] by
    /// [param energy] and [param reach].x; the core's cosine and [param reach].y. [param cone] is the full widths of the
    /// cone and of its core in degrees, [param reach] the range and the reference distance in metres.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn present(
        &mut self,
        mut light: Gd<Node3D>,
        mut image: Gd<Image>,
        mut texture: Gd<ImageTexture>,
        eye: Transform3D,
        delta: f64,
        snap: bool,
        follow: f64,
        offset: Vector3,
        cone: Vector2,
        colour: Color,
        energy: f64,
        reach: Vector2,
    ) {
        crate::calls::hit("GSSimHeldLight.present");
        let target = eye.basis.orthonormalized();
        self.basis = if snap || follow <= 0.0 {
            target
        } else {
            // Exponential, so the lag is the same at 60 frames a second and at 240.
            let share = (1.0 - (-follow * delta).exp()) as f32;
            let turned = self.basis.get_quaternion();
            Basis::from_quaternion(turned.slerp(target.get_quaternion(), share)).orthonormalized()
        };
        let origin = eye.origin + target.col_a() * offset.x + target.col_b() * offset.y
            - target.col_c() * offset.z;
        light.set_global_transform(Transform3D::new(self.basis, origin));

        let half = |degrees: f32| (f64::from(degrees) * 0.5).to_radians().cos() as f32;
        let energy = energy as f32;
        let forward = -self.basis.col_c();
        let texels = [
            [origin.x, origin.y, origin.z, 1.0],
            [forward.x, forward.y, forward.z, half(cone.x)],
            [
                colour.r * energy,
                colour.g * energy,
                colour.b * energy,
                reach.x,
            ],
            [half(cone.y.min(cone.x)), reach.y, 0.0, 0.0],
        ];
        let mut bytes = [0u8; 64];
        for (to, value) in bytes
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(texels.as_flattened())
        {
            to.copy_from_slice(&value.to_le_bytes());
        }
        image.set_data(
            4,
            1,
            false,
            Format::RGBAF,
            &PackedByteArray::from(&bytes[..]),
        );
        texture.update(&image);
    }
}
