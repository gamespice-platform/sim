//! The glove and sleeve share surface textures across all rigs of the same pack.
use super::{GSSimRigHooks, Model};
use godot::classes::{
    FastNoiseLite, Gradient, Image, ImageTexture, MeshInstance3D, NoiseTexture2D,
    StandardMaterial3D, Texture2D, image::Format,
};
use godot::prelude::*;
use std::cell::RefCell;

type Mat = Gd<StandardMaterial3D>;
type Texture = Gd<Texture2D>;

thread_local! {
    static CLOTH: RefCell<Option<Texture>> = const { RefCell::new(None) };
    static NOISE: RefCell<[Option<Texture>; 4]> = const { RefCell::new([None, None, None, None]) };
}

fn tone(x: i64, y: i64) -> f64 {
    let value = if x % 16 == 0 || y % 16 == 0 {
        0.45
    } else if (x + 2 * y) % 32 == 0 {
        0.55
    } else if (x + y) & 3 < 2 {
        1.0
    } else {
        0.68
    };
    let hash = ((x.wrapping_mul(73856093) ^ y.wrapping_mul(19349663)) & 255) as f64 / 255.0;
    (value * (0.94 + hash * 0.12)).clamp(0.0, 1.0)
}

pub(super) fn cloth() -> Option<Texture> {
    if let Some(texture) = CLOTH.with_borrow(|slot| slot.clone()) {
        return Some(texture);
    }
    let mut image = Image::create_empty(64, 64, true, Format::RGB8)?;
    for y in 0..64 {
        for x in 0..64 {
            let value = tone(i64::from(x), i64::from(y)) as f32;
            image.set_pixel(x, y, Color::from_rgb(value, value, value));
        }
    }
    image.generate_mipmaps();
    let texture = ImageTexture::create_from_image(&image)?.upcast::<Texture2D>();
    CLOTH.with_borrow_mut(|slot| *slot = Some(texture.clone()));
    Some(texture)
}

fn noise(normal: bool, bump: f64, zee: bool) -> Texture {
    let index = usize::from(zee) * 2 + usize::from(normal);
    if let Some(texture) = NOISE.with_borrow(|slots| slots[index].clone()) {
        return texture;
    }
    let mut noise = FastNoiseLite::new_gd();
    let cellular = normal && zee;
    noise.set(
        "noise_type",
        &(if cellular { 2i64 } else { 1i64 }).to_variant(),
    );
    noise.set(
        "frequency",
        &(if cellular {
            0.08f64
        } else if normal {
            0.03
        } else {
            0.02
        })
        .to_variant(),
    );
    let mut texture = NoiseTexture2D::new_gd();
    texture.set("width", &128i64.to_variant());
    texture.set("height", &128i64.to_variant());
    texture.set("seamless", &true.to_variant());
    texture.set("noise", &noise.to_variant());
    if normal {
        texture.set("as_normal_map", &true.to_variant());
        texture.set(
            "bump_strength",
            &(bump * if zee { 4.0 } else { 1.5 }).to_variant(),
        );
    } else {
        let mut ramp = Gradient::new_gd();
        ramp.set_color(0, Color::from_rgb(0.82, 0.82, 0.82));
        ramp.set_color(1, Color::WHITE);
        texture.set("color_ramp", &ramp.to_variant());
    }
    let texture = texture.upcast::<Texture2D>();
    NOISE.with_borrow_mut(|slots| slots[index] = Some(texture.clone()));
    texture
}

pub(super) fn make(
    arm: &Model,
    colour: Color,
    rough: f64,
    weave: f64,
    zee: bool,
    cloth: Option<Texture>,
) -> Mat {
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(colour);
    material.set_roughness(rough as f32);
    if arm.get("detail").booleanize() {
        material.set("uv1_triplanar", &true.to_variant());
        material.set("uv1_scale", &(Vector3::ONE * weave as f32).to_variant());
        material.set("normal_enabled", &true.to_variant());
        material.set("normal_texture", &noise(true, 0.9, zee).to_variant());
        material.set(
            "normal_scale",
            &(if zee { 0.6f64 } else { 0.35 }).to_variant(),
        );
        material.set(
            "albedo_texture",
            &cloth.unwrap_or_else(|| noise(false, 0.0, zee)).to_variant(),
        );
        material.set("rim_enabled", &true.to_variant());
        material.set("rim", &0.25f64.to_variant());
        material.set("rim_tint", &0.4f64.to_variant());
    }
    material.set("disable_receive_shadows", &true.to_variant());
    material
}

pub(super) fn paint(arm: &Model, root: &Gd<Node>, layer: i64) {
    let glove = arm.get("_glove_mat").try_to::<Mat>().ok();
    let sleeve = arm.get("_sleeve_mat").try_to::<Mat>().ok();
    for node in root
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut part) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        part.set("sorting_offset", &100.0f64.to_variant());
        part.set("cast_shadow", &0i64.to_variant());
        part.set(
            "custom_aabb",
            &Aabb::new(Vector3::ONE * -1.5, Vector3::ONE * 3.0).to_variant(),
        );
        if layer > 0 {
            part.set_layer_mask(1 << (layer - 1));
        }
        let Some(mesh) = part.get_mesh() else {
            continue;
        };
        for index in 0..mesh.get_surface_count() {
            let sleeve_side = mesh
                .surface_get_material(index)
                .is_some_and(|mat| mat.get_name() == "Sleeve");
            let material = if sleeve_side {
                sleeve.as_ref()
            } else {
                glove.as_ref()
            };
            part.set_surface_override_material(index, material);
        }
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn sleeve_tone(x: i64, y: i64) -> f64 {
        tone(x, y)
    }

    #[func]
    fn sleeve_cloth() -> Option<Texture> {
        cloth()
    }

    #[func]
    fn rigged_material(
        arm: Model,
        colour: Color,
        rough: f64,
        weave: f64,
        zee: bool,
        cloth: Option<Texture>,
    ) -> Mat {
        make(&arm, colour, rough, weave, zee, cloth)
    }

    #[func]
    fn rigged_noise(normal: bool, bump: f64, zee: bool) -> Texture {
        noise(normal, bump, zee)
    }

    #[func]
    fn rigged_paint(arm: Model, root: Gd<Node>, layer: i64) {
        paint(&arm, &root, layer)
    }
}
