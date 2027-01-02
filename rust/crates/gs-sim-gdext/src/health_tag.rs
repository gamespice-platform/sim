//! `GSSimHealthTag`: the drawing step of gs-ui's `GSHealthTag`, for one tag (`update`, `face`) or for every tag of a
//! crowd in one call (`present`). The tag's nodes, materials and remembered look stay on the script object, where
//! `GSSimTagDeclutter` and `GSSimNameTags` read them; its script only builds the glyphs of a changed name.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::builtin::AnyArray;
use godot::classes::{Camera3D, MeshInstance3D, Node3D, ShaderMaterial};
use godot::prelude::*;

use crate::any_dict::array;
use crate::names::{alive, names, read, write};

/// `GSHealthTag`'s constants.
const FILL_FULL: Color = Color::from_rgb(0.30, 0.88, 0.50);
const FILL_MID: Color = Color::from_rgb(1.0, 0.78, 0.22);
const FILL_LOW: Color = Color::from_rgb(1.0, 0.27, 0.27);
const FRIEND_EDGE: Color = Color::from_rgb(0.20, 0.66, 1.0);
const FRIEND_PLATE: Color = Color::from_rgba(0.02, 0.07, 0.14, 0.86);
const DARK_INK: Color = Color::from_rgb(0.07, 0.03, 0.0);
const DARK_INK_ABOVE: f32 = 0.45;
const PLATE_HEIGHT: f32 = 0.28;
const PLATE_PAD: f32 = 0.08;
const POINTER: f32 = 0.09;
const NAME_MAX: usize = 24;
const NEAR_AT: f64 = 1.0;

/// How fast the bar eases to its mark and the trail drains after it, a second; closer than `REST` it is there.
const EASE: f64 = 14.0;
const DRAIN: f64 = 0.45;
const REST: f64 = 0.002;

names!(Keys {
    bar = "_bar",
    label = "_label",
    plate = "_plate",
    material = "_material",
    plate_material = "_plate_material",
    label_gap = "_label_gap",
    shown_fraction,
    trail_fraction,
    enemy_plate,
    friend_through_walls,
    walled = "_walled",
    name_in = "_name_in",
    name_shown = "_name_shown",
    plate_built = "_plate_built",
    plate_name = "_plate_name",
    plate_friend = "_plate_friend",
    plate_colour = "_plate_colour",
    plate_bar = "_plate_bar",
    text,
    width,
    materials,
    ink = "_ink",
    set_ink,
    p_lift = "lift",
    p_near_at = "near_at",
    p_fraction = "fraction",
    p_trail = "trail",
    p_fill_colour = "fill_colour",
    p_accent = "accent",
    p_opacity = "opacity",
    p_part_scale = "part_scale",
    p_size = "size",
    p_pointer = "pointer",
    p_plate_colour = "plate_colour",
    p_border_colour = "border_colour",
    face,
    update,
});

/// What a tag shows this frame.
struct Look {
    fraction: f64,
    bar: bool,
    named: bool,
    name: GString,
    friend: bool,
    delta: f64,
    /// Alpha above 0 replaces the health-graded fill and colours the plate.
    tone: Color,
    scale: f32,
    opacity: f64,
}

fn mix(a: Color, b: Color, k: f32) -> Color {
    let part = |a: f32, b: f32| a + (b - a) * k;
    Color::from_rgba(
        part(a.r, b.r),
        part(a.g, b.g),
        part(a.b, b.b),
        part(a.a, b.a),
    )
}

fn smooth(x: f64) -> f32 {
    let t = x.clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

/// The bar's colour at `fraction`: green, through amber, to red.
fn fill_for(fraction: f64) -> Color {
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.35 {
        mix(FILL_MID, FILL_FULL, smooth((f - 0.35) / 0.35))
    } else {
        mix(FILL_LOW, FILL_MID, smooth(f / 0.35))
    }
}

/// The bar and its trail one frame on: the bar eases to `goal`, the trail drains to the bar, and a heal lifts both.
fn ease(shown: f64, trail: f64, goal: f64, delta: f64) -> (f64, f64) {
    let shown = if (shown - goal).abs() < REST {
        goal
    } else {
        shown + (goal - shown) * (1.0 - (-EASE * delta).exp())
    };
    (shown, shown.max(trail - DRAIN * delta))
}

/// `name` as drawn: over `NAME_MAX` characters it is cut, the last an ellipsis.
fn cut(name: &str) -> String {
    if name.chars().count() <= NAME_MAX {
        return name.to_owned();
    }
    name.chars().take(NAME_MAX - 1).chain(['…']).collect()
}

/// White, or dark on a plate too bright to read white on.
fn ink_on(plate: Color, friend: bool) -> Color {
    if friend {
        Color::from_rgb(0.86, 0.95, 1.0)
    } else if 0.2126 * plate.r + 0.7152 * plate.g + 0.0722 * plate.b > DARK_INK_ABOVE {
        DARK_INK
    } else {
        Color::WHITE
    }
}

fn param(material: &mut Gd<ShaderMaterial>, name: &StringName, value: impl ToGodot) {
    material.set_shader_parameter(name, &value.to_variant());
}

/// The label's materials, one for each page of its font's atlas.
fn pages(label: &Gd<MeshInstance3D>, k: &Keys) -> Vec<Gd<ShaderMaterial>> {
    let held: Array<Gd<ShaderMaterial>> = read(label, &k.materials);
    held.iter_shared().collect()
}

fn param_all(pages: &mut [Gd<ShaderMaterial>], name: &StringName, value: impl ToGodot) {
    let value = value.to_variant();
    for page in pages {
        page.set_shader_parameter(name, &value);
    }
}

/// `GSHealthTag.update`. None for a tag that is not built as one.
fn draw(tag: &mut Gd<Node3D>, look: &Look, k: &Keys) -> Option<()> {
    let mut bar: Gd<Node3D> = alive(tag, &k.bar)?;
    let mut label: Gd<MeshInstance3D> = alive(tag, &k.label)?;
    let mut plate: Gd<Node3D> = alive(tag, &k.plate)?;
    let mut material: Gd<ShaderMaterial> = alive(tag, &k.material)?;
    let named = look.named && !look.name.is_empty();
    tag.set_visible(look.bar || named);
    bar.set_visible(look.bar);
    label.set_visible(named);
    plate.set_visible(named);
    tag.set_scale(Vector3::splat(look.scale));
    let label_y = if look.bar {
        read::<f64>(tag, &k.label_gap) as f32
    } else {
        0.0
    };
    let mut place = label.get_position();
    if place.y != label_y {
        place.y = label_y;
        label.set_position(place);
        param_all(&mut pages(&label, k), &k.p_lift, label_y);
    }
    let (shown, trail) = ease(
        read(tag, &k.shown_fraction),
        read(tag, &k.trail_fraction),
        look.fraction.clamp(0.0, 1.0),
        look.delta,
    );
    write(tag, &k.shown_fraction, shown);
    write(tag, &k.trail_fraction, trail);
    let toned = look.tone.a > 0.0;
    let accent = if look.friend {
        Color::from_rgb(0.55, 0.9, 1.0)
    } else {
        Color::from_rgb(1.0, 0.55, 0.5)
    };
    param(&mut material, &k.p_fraction, shown);
    param(&mut material, &k.p_trail, trail);
    let fill = if toned { look.tone } else { fill_for(shown) };
    param(&mut material, &k.p_fill_colour, fill);
    param(&mut material, &k.p_accent, accent);
    param(&mut material, &k.p_opacity, look.opacity);
    if !named {
        return Some(());
    }
    let mut backing: Gd<ShaderMaterial> = alive(tag, &k.plate_material)?;
    if read::<GString>(tag, &k.name_in) != look.name {
        write(tag, &k.name_in, look.name.clone());
        write(
            tag,
            &k.name_shown,
            GString::from(cut(&look.name.to_string()).as_str()),
        );
    }
    let name: GString = read(tag, &k.name_shown);
    if read::<GString>(&label, &k.text) != name {
        write(&mut label, &k.text, name.clone());
    }
    let colour = if toned {
        look.tone
    } else if look.friend {
        FRIEND_EDGE
    } else {
        read(tag, &k.enemy_plate)
    };
    let ink = ink_on(colour, look.friend);
    if read::<Color>(&label, &k.ink) != ink {
        label.call(&k.set_ink, &[ink.to_variant()]);
    }
    // Read after the text is set: a name may need another atlas page.
    let mut pages = pages(&label, k);
    param_all(&mut pages, &k.p_opacity, look.opacity);
    let walled = look.friend && !read::<bool>(tag, &k.friend_through_walls);
    if walled != read::<bool>(tag, &k.walled) {
        write(tag, &k.walled, walled);
        let near_at = if walled { 0.0 } else { NEAR_AT };
        param(&mut backing, &k.p_near_at, near_at);
        param_all(&mut pages, &k.p_near_at, near_at);
    }
    let width = read::<f64>(&label, &k.width) as f32;
    let back = Backing {
        name,
        friend: look.friend,
        colour,
        bar: look.bar,
    };
    back.dress(tag, &mut plate, &mut backing, label_y, width, k);
    param(&mut backing, &k.p_opacity, look.opacity);
    Some(())
}

/// What the plate behind a name is built from.
struct Backing {
    name: GString,
    friend: bool,
    colour: Color,
    bar: bool,
}

impl Backing {
    /// Whether the plate was last built from the same.
    fn stands(&self, tag: &Gd<Node3D>, k: &Keys) -> bool {
        read::<bool>(tag, &k.plate_built)
            && read::<bool>(tag, &k.plate_friend) == self.friend
            && read::<bool>(tag, &k.plate_bar) == self.bar
            && read::<Color>(tag, &k.plate_colour) == self.colour
            && read::<GString>(tag, &k.plate_name) == self.name
    }

    /// Sizes and colours the plate behind a name `width` metres wide at `label_y`.
    fn dress(
        self,
        tag: &mut Gd<Node3D>,
        plate: &mut Gd<Node3D>,
        material: &mut Gd<ShaderMaterial>,
        label_y: f32,
        width: f32,
        k: &Keys,
    ) {
        let pointer = if self.friend || self.bar {
            0.0
        } else {
            POINTER
        };
        // The pointer hangs under the plate, so the quad's middle is half of it lower.
        let middle = label_y - pointer * 0.5;
        let mut place = plate.get_position();
        if place.y != middle {
            place.y = middle;
            plate.set_position(place);
            param(material, &k.p_lift, middle);
        }
        if self.stands(tag, k) {
            return;
        }
        let size = Vector2::new((width + PLATE_PAD * 2.0).max(PLATE_HEIGHT), PLATE_HEIGHT);
        plate.set_scale(Vector3::new(size.x, size.y + pointer, 1.0));
        param(material, &k.p_part_scale, size.y + pointer);
        param(material, &k.p_size, size);
        param(material, &k.p_pointer, pointer);
        let (fill, border) = if self.friend {
            (FRIEND_PLATE, self.colour)
        } else {
            (self.colour, self.colour.darkened(0.72))
        };
        param(material, &k.p_plate_colour, fill);
        param(material, &k.p_border_colour, border);
        write(tag, &k.plate_built, true);
        write(tag, &k.plate_name, self.name);
        write(tag, &k.plate_friend, self.friend);
        write(tag, &k.plate_colour, self.colour);
        write(tag, &k.plate_bar, self.bar);
    }
}

/// Turns the whole tag to `eye`, so the fill stays on its background. Straight above or below, up is in line with the
/// view and the engine warns: forward stands in.
fn turn(tag: &mut Gd<Node3D>, eye: Vector3) {
    let to_eye = eye - tag.get_global_position();
    if to_eye.is_zero_approx() {
        return;
    }
    let up = if to_eye.x * to_eye.x + to_eye.z * to_eye.z > 1e-4 {
        Vector3::UP
    } else {
        Vector3::FORWARD
    };
    tag.look_at_ex(eye).up(up).use_model_front(true).done();
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHealthTag {
    k: Keys,
}

#[godot_api]
impl GSSimHealthTag {
    /// `GSHealthTag.update` on `tag`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn update(
        &self,
        mut tag: Gd<Node3D>,
        fraction: f64,
        bar: bool,
        named: bool,
        name: GString,
        friend: bool,
        delta: f64,
        tone: Color,
        scale: f64,
        opacity: f64,
    ) {
        crate::calls::hit("GSSimHealthTag.update");
        let look = Look {
            fraction,
            bar,
            named,
            name,
            friend,
            delta,
            tone,
            scale: scale as f32,
            opacity,
        };
        draw(&mut tag, &look, &self.k);
    }

    /// `GSHealthTag.fade` on `tag`: the bar's, the plate's and the name's opacity alone.
    #[func]
    pub(crate) fn fade(&self, tag: Gd<Node3D>, opacity: f64) {
        crate::calls::hit("GSSimHealthTag.fade");
        let k = &self.k;
        for name in [&k.material, &k.plate_material] {
            if let Some(mut material) = alive::<ShaderMaterial>(&tag, name) {
                param(&mut material, &k.p_opacity, opacity);
            }
        }
        if let Some(label) = alive::<MeshInstance3D>(&tag, &k.label) {
            param_all(&mut pages(&label, k), &k.p_opacity, opacity);
        }
    }

    /// `GSHealthTag.face` on `tag`, which is in the tree.
    #[func]
    fn face(&self, mut tag: Gd<Node3D>, eye: Vector3) {
        crate::calls::hit("GSSimHealthTag.face");
        turn(&mut tag, eye);
    }

    /// A crowd's tags in one call: each is put at its place, turned to `camera` and drawn with its bar and its name.
    /// One row of every array for each tag; one that is freed or out of the tree is passed over.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn present(
        &self,
        tags: AnyArray,
        places: PackedVector3Array,
        fractions: PackedFloat64Array,
        names: PackedStringArray,
        friends: PackedByteArray,
        camera: Gd<Camera3D>,
        delta: f64,
    ) {
        crate::calls::hit("GSSimHealthTag.present");
        let eye = camera.get_global_position();
        let rows = places
            .as_slice()
            .iter()
            .zip(fractions.as_slice())
            .zip(names.as_slice())
            .zip(friends.as_slice());
        for (tag, (((place, fraction), name), friend)) in array(tags).iter_shared().zip(rows) {
            let Ok(mut tag) = tag.try_to::<Gd<Node3D>>() else {
                continue;
            };
            if !tag.is_inside_tree() {
                continue;
            }
            tag.set_global_position(*place);
            // An extended tag draws through its script, which may override either step.
            if tag
                .get_script()
                .is_some_and(|s| s.get_base_script().is_some())
            {
                tag.call(&self.k.face, &[camera.to_variant()]);
                let look = [
                    fraction.to_variant(),
                    true.to_variant(),
                    true.to_variant(),
                    name.to_variant(),
                    (*friend != 0).to_variant(),
                    delta.to_variant(),
                ];
                tag.call(&self.k.update, &look);
                continue;
            }
            turn(&mut tag, eye);
            let look = Look {
                fraction: *fraction,
                bar: true,
                named: true,
                name: name.clone(),
                friend: *friend != 0,
                delta,
                tone: Color::from_rgba(0.0, 0.0, 0.0, 0.0),
                scale: 1.0,
                opacity: 1.0,
            };
            draw(&mut tag, &look, &self.k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trail_waits_behind_the_bar_and_a_heal_lifts_both() {
        let (shown, trail) = ease(1.0, 1.0, 0.2, 10.0);
        assert!((shown - 0.2).abs() < 1e-9 && trail >= shown);
        let (shown, trail) = ease(1.0, 1.0, 0.2, 0.016);
        assert!(shown > 0.2 && shown < 1.0 && trail > shown);
        assert_eq!(ease(0.5, 0.5, 0.5, 0.016), (0.5, 0.5));
        let (shown, trail) = ease(0.2, 0.2, 1.0, 0.016);
        assert!(shown > 0.2 && trail == shown);
    }

    #[test]
    fn the_fill_runs_green_to_red() {
        assert_eq!(fill_for(1.0), FILL_FULL);
        assert_eq!(fill_for(0.0), FILL_LOW);
    }

    #[test]
    fn a_long_name_is_cut() {
        assert_eq!(cut("Bo"), "Bo");
        let long = cut(&"x".repeat(80));
        assert!(long.chars().count() == NAME_MAX && long.ends_with('…'));
    }

    #[test]
    fn a_bright_plate_takes_dark_ink() {
        assert_eq!(ink_on(Color::from_rgb(1.0, 0.55, 0.1), false), DARK_INK);
        assert_eq!(
            ink_on(Color::from_rgb(0.92, 0.02, 0.02), false),
            Color::WHITE
        );
    }
}

pub(crate) fn configure(tag: &mut Gd<Node3D>, width: f64, height: f64, modern: bool) {
    let size = Vector2::new(width.max(0.01) as f32, height.max(0.005) as f32);
    if tag.get("_bar_size").try_to::<Vector2>().ok() == Some(size)
        && tag.get("_modern").booleanize() == modern
    {
        return;
    }
    let Some(mut bar) = alive::<Node3D>(tag, &"_bar".into()) else {
        return;
    };
    let Some(mut material) = alive::<ShaderMaterial>(tag, &"_material".into()) else {
        return;
    };
    tag.set("_bar_size", &size.to_variant());
    tag.set("_modern", &modern.to_variant());
    let scale = Vector3::new(size.x, size.y / 0.115, 1.0);
    bar.set_scale(scale);
    param(&mut material, &"part_scale".into(), scale.y);
    param(&mut material, &"size".into(), size);
    param(
        &mut material,
        &"edge".into(),
        size.y * if modern { 0.15 } else { 0.18 },
    );
    param(
        &mut material,
        &"modern".into(),
        if modern { 1.0f64 } else { 0.0 },
    );
    tag.set(
        "_label_gap",
        &(size.y * 0.5 + if modern { 0.16 } else { 0.175 }).to_variant(),
    );
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimHealthTagBatch {}

#[godot_api]
impl GSSimHealthTagBatch {
    #[func(gd_self)]
    pub(crate) fn flush(this: Gd<Self>, camera: Option<Gd<Camera3D>>, delta: f64) {
        let mut batch = this.upcast::<Object>();
        let mut tags = batch.get("_tags").to::<AnyArray>();
        if let Some(camera) = camera.filter(|_| !tags.is_empty())
            && let Ok(draw) = batch.get("_drawn").try_to::<Gd<GSSimHealthTag>>()
        {
            draw.bind().present(
                tags.clone(),
                batch.get("_places").to(),
                batch.get("_fractions").to(),
                batch.get("_names").to(),
                batch.get("_friends").to(),
                camera,
                delta,
            );
        }
        tags.clear();
        batch.set("_places", &PackedVector3Array::new().to_variant());
        batch.set("_fractions", &PackedFloat64Array::new().to_variant());
        batch.set("_names", &PackedStringArray::new().to_variant());
        batch.set("_friends", &PackedByteArray::new().to_variant());
    }
}

use godot::classes::{CanvasLayer, ICanvasLayer, Label};

#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimGameHudNode {
    base: Base<CanvasLayer>,
}

#[godot_api]
impl ICanvasLayer for GSSimGameHudNode {
    fn process(&mut self, delta: f64) {
        let hud = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        crate::game_hud::round::frame(hud.clone(), delta);
        #[cfg(all(
            feature = "deathrun",
            feature = "course",
            feature = "motor",
            feature = "rank",
            feature = "present",
            feature = "players",
            feature = "survivors"
        ))]
        {
            static HUD: crate::stock::Stock = crate::stock::Stock::new("dr_hud.gd", &[]);
            let hud = hud.clone();
            if HUD.extends(&hud) {
                crate::deathrun_port::hud::process(hud, delta);
                return;
            }
        }
        #[cfg(all(feature = "zombie", feature = "survivors", feature = "present"))]
        {
            let hud = hud.clone();
            static HUD: crate::stock::Stock = crate::stock::Stock::new("zz_hud.gd", &[]);
            if HUD.extends(&hud) {
                crate::zz_client_fx::hud::process(hud, delta);
            }
        }
    }
}

pub(crate) fn watching(hud: &mut Gd<Object>, text: GString) {
    static HUD: crate::stock::Stock = crate::stock::Stock::new("gs_game_hud.gd", &["set_watching"]);
    if !HUD.extends(hud) || HUD.own(hud) != 0 {
        hud.call("set_watching", vslice![text]);
        return;
    }
    if let Ok(mut label) = hud.get("watching_label").try_to::<Gd<Label>>()
        && label.get_text() != text
    {
        label.set_text(&text);
    }
}

#[godot_api]
impl GSSimGameHudNode {
    #[func(gd_self)]
    fn set_watching(this: Gd<Self>, text: GString) {
        let _entered = crate::stock::entered(&this, "set_watching");
        watching(&mut this.upcast(), text);
    }
}
