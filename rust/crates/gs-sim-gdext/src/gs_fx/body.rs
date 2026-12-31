//! Native fire and electrical effects, with one shared shader noise texture.
pub(crate) mod arcs;
pub(crate) mod fire;
pub(crate) mod surface;

use godot::classes::{
    GradientTexture2D, Image, ImageTexture, Node3D, OmniLight3D, RandomNumberGenerator, Script,
    StandardMaterial3D, image::Format, light_3d::Param,
};
use godot::prelude::*;
use std::cell::OnceCell;

const SIZE: usize = 128;
thread_local! {
    static NOISE: OnceCell<Gd<ImageTexture>> = const { OnceCell::new() };
}

fn noise() -> Option<Gd<ImageTexture>> {
    NOISE.with(|cell| {
        if let Some(texture) = cell.get() {
            return Some(texture.clone());
        }
        let mut rng = RandomNumberGenerator::new_gd();
        rng.set_seed(7);
        let mut sum = vec![0f32; SIZE * SIZE];
        let mut weight = 0.55;
        let smooth = |t: f64| t * t * (3. - 2. * t);
        for cells in [8, 16, 32] {
            let grid = (0..cells * cells).map(|_| rng.randf()).collect::<Vec<_>>();
            let step = SIZE / cells;
            for y in 0..SIZE {
                let a = y / step;
                let b = (a + 1) % cells;
                let ty = smooth((y % step) as f64 / step as f64);
                for x in 0..SIZE {
                    let i = x / step;
                    let j = (i + 1) % cells;
                    let tx = smooth((x % step) as f64 / step as f64);
                    let top = f64::from(grid[a * cells + i]) * (1. - tx)
                        + f64::from(grid[a * cells + j]) * tx;
                    let bottom = f64::from(grid[b * cells + i]) * (1. - tx)
                        + f64::from(grid[b * cells + j]) * tx;
                    sum[y * SIZE + x] += ((top * (1. - ty) + bottom * ty) * weight) as f32;
                }
            }
            weight *= 0.55;
        }
        let bytes = sum
            .into_iter()
            .map(|n| (n * 255.) as u8)
            .collect::<PackedByteArray>();
        let mut image =
            Image::create_from_data(SIZE as i32, SIZE as i32, false, Format::L8, &bytes)?;
        image.generate_mipmaps();
        let texture = ImageTexture::create_from_image(&image)?;
        let _ = cell.set(texture.clone());
        Some(texture)
    })
}

fn new(path: &str) -> Option<(Gd<Node3D>, Gd<Script>)> {
    let mut script = godot::tools::try_load::<Script>(path).ok()?;
    let node = script.call("new", &[]).try_to::<Gd<Node3D>>().ok()?;
    Some((node, script))
}

fn lamp(node: &mut Gd<Node3D>, at: Vector3, reach: f32, colour: Color, energy: f32) {
    let Ok(budget) =
        godot::tools::try_load::<Script>("res://addons/gs_fx/runtime/gs_fx_light_budget.gd")
    else {
        return;
    };
    if !super::lights::stock_light_for(&budget.callable("try_take"), 30.) {
        return;
    }
    let mut light = OmniLight3D::new_alloc();
    light.set_color(colour);
    light.set_param(Param::RANGE, reach);
    light.set_param(Param::ENERGY, energy);
    light.set_position(at);
    node.set("_light", &light.to_variant());
    node.add_child(&light);
}

pub(crate) use arcs::shock;
pub(crate) use fire::{engulf, put_out};

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimFxBody {}

#[godot_api]
impl GSSimFxBody {
    #[func]
    fn noise() -> Option<Gd<ImageTexture>> {
        noise()
    }

    #[func]
    fn engulf(height: f64, radius: f64) -> Option<Gd<Node3D>> {
        engulf(height, radius)
    }

    #[func]
    fn put_out(mut node: Gd<Node3D>, seconds: f64) {
        put_out(&mut node, seconds);
    }

    #[func]
    fn surface(radius: f64, lava: bool) -> Option<Gd<Node3D>> {
        surface::surface(radius, lava)
    }
    #[func]
    fn drain(mut node: Gd<Node3D>, seconds: f64) {
        surface::drain(&mut node, seconds);
    }
    #[func]
    fn ball(radius: f64, bolts: i64) -> Option<Gd<Node3D>> {
        arcs::ball(radius, bolts)
    }
    #[func]
    fn strike(parent: Gd<godot::classes::Node>, from: Vector3, to: Vector3, seconds: f64) {
        arcs::strike(parent, from, to, seconds);
    }
    #[func]
    fn area(radius: f64, height: f64) -> Option<Gd<Node3D>> {
        fire::area(radius, height)
    }
    #[func]
    fn line(from: Vector3, to: Vector3, height: f64, width: f64) -> Option<Gd<Node3D>> {
        fire::line(from, to, height, width)
    }
    #[func]
    fn trail(size: f64) -> Option<Gd<Node3D>> {
        fire::trail(size)
    }
    #[func]
    fn soft_texture() -> Gd<GradientTexture2D> {
        fire::disc()
    }
    #[func]
    fn soft_material(colour: Color, additive: bool) -> Gd<StandardMaterial3D> {
        fire::soft_material(colour, additive)
    }
    #[func]
    fn shock(height: f64, radius: f64, bolts: i64) -> Option<Gd<Node3D>> {
        shock(height, radius, bolts)
    }
}
