//! The parts of a flag marker (`GSSimFlagView`): the pole, the banner and capture plate, the see-through icon, its
//! distance and a faint light, the team's name and colour, and `GSSimFlagWarm`, which builds one hidden flag a part a
//! frame so a CTF map's first frame compiles none of their materials.

use godot::classes::base_material_3d::{BillboardMode, CullMode, Feature, TextureFilter};
use godot::classes::image::Format;
use godot::classes::label_3d::DrawFlags as LabelFlag;
use godot::classes::node::ProcessMode;
use godot::classes::sprite_base_3d::DrawFlags as SpriteFlag;
use godot::classes::{
    CylinderMesh, INode3D, Image, ImageTexture, Label3D, MeshInstance3D, Node, Node3D, OmniLight3D,
    QuadMesh, Sprite3D, StandardMaterial3D,
};
use godot::global::HorizontalAlignment;
use godot::prelude::*;
use std::cell::Cell;
use std::f32::consts::TAU;

const POLE_HEIGHT: f32 = 3.4;
const BANNER: Vector2 = Vector2::new(1.8, 1.2);
/// The marker over the flag: icon size in texels, how big a texel is on screen (fixed size), and how see-through it is.
const ICON_PX: i32 = 64;
const ICON_PIXEL: f32 = 0.0007;
const ICON_ALPHA: f32 = 0.7;
const DIST_FONT: i32 = 22;
const DIST_PIXEL: f32 = 0.0009;

thread_local! {
    /// Ids, not references: nothing of the engine's is held past its teardown.
    static ICON: Cell<Option<InstanceId>> = const { Cell::new(None) };
    static WARM: Cell<Option<InstanceId>> = const { Cell::new(None) };
}

pub(crate) fn name_of(team: i64) -> GString {
    match team {
        1 => "RED".into(),
        2 => "BLUE".into(),
        3 => "GREEN".into(),
        4 => "YELLOW".into(),
        _ => GString::from(&format!("TEAM {team}")),
    }
}

pub(crate) fn color_of(team: i64) -> Color {
    match team {
        1 => Color::from_rgb(0.95, 0.18, 0.15),
        2 => Color::from_rgb(0.2, 0.42, 0.98),
        3 => Color::from_rgb(0.2, 0.8, 0.3),
        4 => Color::from_rgb(0.98, 0.85, 0.2),
        _ => Color::from_rgb(0.8, 0.8, 0.8),
    }
}

/// "19.4m": one decimal, metres (a Godot unit is a metre).
pub(crate) fn distance_text(metres: f64) -> GString {
    GString::from(&format!("{:.1}m", metres.max(0.0)))
}

/// A white flag on a pole, tinted per team by the sprite's modulate. Drawn once, shared by every marker.
fn icon_texture() -> Option<Gd<ImageTexture>> {
    if let Some(texture) = ICON
        .get()
        .and_then(|id| Gd::<ImageTexture>::try_from_instance_id(id).ok())
    {
        return Some(texture);
    }
    let n = ICON_PX;
    let scaled = |part: f32| (n as f32 * part) as i32;
    let mut pixels = vec![0_u8; (n * n * 4) as usize];
    let mut set = |x: i32, y: i32, edge: bool| {
        if x < 0 || y < 0 || x >= n || y >= n {
            return;
        }
        let at = ((y * n + x) * 4) as usize;
        // The outline is black at 0.55, so the flag reads on a light wall.
        let rgba: [u8; 4] = if edge { [0, 0, 0, 140] } else { [255; 4] };
        pixels[at..at + 4].copy_from_slice(&rgba);
    };
    // The banner: a waving cloth from the pole to the right, the top 55% of the icon.
    let (pole_x, top, height, right) = (scaled(0.2), scaled(0.1), scaled(0.42), scaled(0.9));
    for x in pole_x + 2..right {
        let t = (x - pole_x) as f32 / (right - pole_x) as f32;
        let wave = ((t * TAU).sin() * n as f32 * 0.04).round() as i32;
        for y in top + wave..top + wave + height {
            let edge = x == pole_x + 2
                || x == right - 1
                || y == top + wave
                || y == top + wave + height - 1;
            set(x, y, edge);
        }
    }
    // The pole, full height.
    for y in scaled(0.04)..n - 1 {
        for x in pole_x - 2..pole_x + 3 {
            set(x, y, x == pole_x - 2 || x == pole_x + 2);
        }
    }
    let image =
        Image::create_from_data(n, n, false, Format::RGBA8, &PackedByteArray::from(pixels))?;
    let texture = ImageTexture::create_from_image(&image)?;
    ICON.set(Some(texture.instance_id()));
    Some(texture)
}

pub(crate) fn add_root(under: &mut Gd<Node>, team: i64) -> Gd<Node3D> {
    let mut root = Node3D::new_alloc();
    if (1..=4).contains(&team) {
        root.set_name(&format!("Flag{team}"));
    } else {
        root.set_name("Flag");
    }
    under.add_child(&root);
    root
}

fn add_pole(root: &mut Gd<Node3D>) {
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(Color::from_rgb(0.85, 0.85, 0.88));
    let mut cylinder = CylinderMesh::new_gd();
    cylinder.set_top_radius(0.04);
    cylinder.set_bottom_radius(0.05);
    cylinder.set_height(POLE_HEIGHT);
    let mut pole = MeshInstance3D::new_alloc();
    pole.set_mesh(&cylinder);
    pole.set_material_override(&material);
    pole.set_position(Vector3::new(0.0, POLE_HEIGHT * 0.5, 0.0));
    root.add_child(&pole);
}

/// The banner and the capture plate under the stand: one glowing, two-sided material in the team's colour.
fn add_cloth(root: &mut Gd<Node3D>, team: i64) -> Gd<Node3D> {
    let colour = color_of(team);
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(colour);
    material.set_feature(Feature::EMISSION, true);
    material.set_emission(colour);
    material.set_emission_energy_multiplier(0.8);
    material.set_cull_mode(CullMode::DISABLED);
    let mut quad = QuadMesh::new_gd();
    quad.set_size(BANNER);
    let mut banner = MeshInstance3D::new_alloc();
    banner.set_mesh(&quad);
    banner.set_material_override(&material);
    banner.set_position(Vector3::new(
        BANNER.x * 0.5 + 0.05,
        POLE_HEIGHT - BANNER.y * 0.5 - 0.1,
        0.0,
    ));
    root.add_child(&banner);
    let mut disc = CylinderMesh::new_gd();
    disc.set_top_radius(1.4);
    disc.set_bottom_radius(1.4);
    disc.set_height(0.04);
    let mut plate = MeshInstance3D::new_alloc();
    plate.set_mesh(&disc);
    plate.set_material_override(&material);
    plate.set_position(Vector3::new(0.0, 0.03, 0.0));
    plate.set_name("Plate");
    root.add_child(&plate);
    plate.upcast()
}

/// The marker over the pole and (by default) through walls: a small see-through flag icon in the team's colour.
fn add_icon(root: &mut Gd<Node3D>, team: i64) -> Gd<Sprite3D> {
    let colour = color_of(team);
    let mut icon = Sprite3D::new_alloc();
    icon.set_name("Icon");
    if let Some(texture) = icon_texture() {
        icon.set_texture(&texture);
    }
    icon.set_billboard_mode(BillboardMode::ENABLED);
    icon.set_draw_flag(SpriteFlag::DISABLE_DEPTH_TEST, true);
    icon.set_draw_flag(SpriteFlag::FIXED_SIZE, true);
    icon.set_draw_flag(SpriteFlag::SHADED, false);
    icon.set_draw_flag(SpriteFlag::DOUBLE_SIDED, true);
    icon.set_pixel_size(ICON_PIXEL);
    icon.set_texture_filter(TextureFilter::LINEAR_WITH_MIPMAPS);
    icon.set_modulate(Color::from_rgba(colour.r, colour.g, colour.b, ICON_ALPHA));
    icon.set_render_priority(10);
    icon.set_position(Vector3::new(0.0, POLE_HEIGHT + 0.7, 0.0));
    root.add_child(&icon);
    icon
}

/// The marker's distance, beside the icon in small text.
fn add_label(root: &mut Gd<Node3D>, team: i64) -> Gd<Label3D> {
    let colour = color_of(team);
    let light = |c: f32| c + (1.0 - c) * 0.45;
    let mut label = Label3D::new_alloc();
    label.set_name("Dist");
    label.set_billboard_mode(BillboardMode::ENABLED);
    label.set_draw_flag(LabelFlag::DISABLE_DEPTH_TEST, true);
    label.set_draw_flag(LabelFlag::FIXED_SIZE, true);
    label.set_pixel_size(DIST_PIXEL);
    label.set_font_size(DIST_FONT);
    label.set_outline_size(6);
    label.set_outline_modulate(Color::from_rgba(0.0, 0.0, 0.0, 0.5));
    label.set_modulate(Color::from_rgba(
        light(colour.r),
        light(colour.g),
        light(colour.b),
        0.8,
    ));
    label.set_horizontal_alignment(HorizontalAlignment::LEFT);
    // Beside the icon, to its right, as Halo puts it: half the icon's width plus a gap, in the label's own pixels.
    label.set_offset(Vector2::new(
        ICON_PX as f32 * 0.5 * ICON_PIXEL / DIST_PIXEL + 4.0,
        0.0,
    ));
    label.set_render_priority(10);
    label.set_position(Vector3::new(0.0, POLE_HEIGHT + 0.7, 0.0));
    root.add_child(&label);
    label
}

fn add_light(root: &mut Gd<Node3D>, team: i64) {
    let mut light = OmniLight3D::new_alloc();
    light.set_color(color_of(team));
    light.set_param(godot::classes::light_3d::Param::RANGE, 5.0);
    light.set_param(godot::classes::light_3d::Param::ENERGY, 0.8);
    light.set_position(Vector3::new(0.0, 1.5, 0.0));
    root.add_child(&light);
}

/// Builds [param team]'s whole flag under [param view]: the root, the plate, the icon and its distance.
pub(crate) fn build(
    view: &mut Gd<Node>,
    team: i64,
) -> (Gd<Node3D>, Gd<Node3D>, Gd<Sprite3D>, Gd<Label3D>) {
    let mut root = add_root(view, team);
    add_pole(&mut root);
    let plate = add_cloth(&mut root, team);
    let icon = add_icon(&mut root, team);
    let label = add_label(&mut root, team);
    add_light(&mut root, team);
    (root, plate, icon, label)
}

/// The steps of a warm-up: one frame waited, a part a frame, one frame drawn, then hidden.
const PARTS: [&str; 5] = ["pole", "cloth", "icon", "label", "light"];

/// A flag view built once per process, hidden, so its materials, icon and label are compiled and held before a CTF
/// map's first frame: built in that frame they were 143 ms of a map change's swap frame on the bench.
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimFlagWarm {
    _base: Base<Node3D>,
    root: Option<Gd<Node3D>>,
    mark: Option<Callable>,
    step: usize,
}

#[godot_api]
impl INode3D for GSSimFlagWarm {
    fn process(&mut self, _delta: f64) {
        let step = self.step;
        self.step += 1;
        if step == 0 {
            return;
        }
        let Some(mut root) = self.root.clone() else {
            return;
        };
        let Some(part) = PARTS.get(step - 1) else {
            self.base_mut().set_visible(false);
            self.base_mut().set_process(false);
            self.base_mut().emit_signal("done", &[]);
            return;
        };
        match step {
            1 => add_pole(&mut root),
            2 => drop(add_cloth(&mut root, 1)),
            3 => drop(add_icon(&mut root, 1)),
            4 => drop(add_label(&mut root, 1)),
            _ => add_light(&mut root, 1),
        }
        if let Some(mark) = &self.mark {
            let what = GString::from(&format!("change: flag view {part}"));
            mark.call(&[what.to_variant()]);
        }
    }
}

#[godot_api]
impl GSSimFlagWarm {
    /// Every part has been built and drawn.
    #[signal]
    fn done();

    /// Starts the warm-up under [param host] (behind a loading cover), each part told to [param mark]; every part is
    /// drawn far below the world. The signal to await, or null when a warm view is already held.
    #[func]
    fn start(mut host: Gd<Node>, mark: Callable) -> Variant {
        crate::calls::hit("GSSimFlagWarm.start");
        let held = WARM
            .get()
            .is_some_and(|id| Gd::<Node3D>::try_from_instance_id(id).is_ok());
        if held {
            return Variant::nil();
        }
        let mut view = GSSimFlagWarm::new_alloc();
        view.set_name("FlagViewWarm");
        view.set_position(Vector3::new(0.0, -10000.0, 0.0));
        view.set_process_mode(ProcessMode::ALWAYS);
        host.add_child(&view);
        WARM.set(Some(view.instance_id()));
        let root = add_root(&mut view.clone().upcast(), 1);
        {
            let mut warm = view.bind_mut();
            warm.root = Some(root);
            warm.mark = Some(mark);
        }
        Signal::from_object_signal(&view, "done").to_variant()
    }
}
