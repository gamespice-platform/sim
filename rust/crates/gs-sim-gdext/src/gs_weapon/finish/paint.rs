//! Local copies of a gun's imported maps, retained by source and quality tier.
use super::{Mat, TIERS, script};
use crate::gs_weapon::rig_hooks::GSSimRigHooks;
use godot::classes::{
    Image, ImageTexture, Script, Texture2D,
    image::{Format, Interpolation},
};
use godot::global::Error;
use godot::prelude::*;
type Texture = Gd<Texture2D>;
fn copy(source: &Texture) -> Option<Gd<Image>> {
    let read = source.get_image()?;
    if read.is_empty() {
        return None;
    }
    let mut image = read
        .duplicate_resource_ex()
        .done_or_null()?
        .try_cast::<Image>()
        .ok()?;
    if image.is_compressed() && image.decompress() != Error::OK {
        return None;
    }
    image.clear_mipmaps();
    image.convert(Format::RGBA8);
    Some(image)
}
fn size() -> i32 {
    let Some(mut tier) = godot::tools::try_load::<Script>(TIERS).ok() else {
        return 1024;
    };
    let settings = if tier.get("_looked").booleanize() {
        tier.get("_module")
    } else {
        tier.call("module", &[])
    };
    let Some(script) = settings.try_to::<Gd<Script>>().ok() else {
        return 1024;
    };
    if matches!(
        script.get("wanted").stringify().to_string().as_str(),
        "high" | "very_high" | "ultra"
    ) {
        2048
    } else {
        1024
    }
}
fn percentile(counts: &[i32], below: i32) -> i32 {
    let mut n = 0;
    for (i, count) in counts.iter().enumerate() {
        n += count;
        if n > below {
            return i as i32;
        }
    }
    counts.len() as i32 - 1
}
fn paint(image: &mut Gd<Image>, area: Rect2i, colour: Color) {
    let Some(mut overlay) = Image::create_empty(area.size.x, area.size.y, false, Format::RGBA8)
    else {
        return;
    };
    overlay.fill(colour);
    image.blend_rect(
        &overlay,
        Rect2i::new(Vector2i::ZERO, area.size),
        area.position,
    );
}
fn rough_copy(source: &Texture, channel: i64, side: i32) -> Option<Texture> {
    let mut image = copy(source)?;
    let dimensions = image.get_size();
    let factor = (side as f64 / f64::from(dimensions.x.max(dimensions.y))).min(1.0);
    let length = |n| ((f64::from(n) * factor).round() as i32).max(1);
    image.resize(length(dimensions.x), length(dimensions.y));
    let mut sample = image
        .duplicate_resource_ex()
        .done_or_null()?
        .try_cast::<Image>()
        .ok()?;
    sample.resize(256, 256);
    let mut counts = [0; 256];
    let offset = if (0..=3).contains(&channel) {
        channel as usize
    } else {
        0
    };
    for rgba in sample.get_data().as_slice().as_chunks::<4>().0 {
        counts[rgba[offset] as usize] += 1;
    }
    let mut low = percentile(&counts, 65536 / 10);
    let mut high = percentile(&counts, 65536 * 9 / 10);
    if high <= low {
        low = 0;
        high = 255;
    }
    let width = (high - low) as f32;
    let contrast = 1.0 + 2.0 * low as f32 / width;
    image.adjust_bcs(255.0 / width / contrast, contrast, 1.0);
    let area = Rect2i::new(Vector2i::ZERO, image.get_size());
    paint(
        &mut image,
        area,
        Color::from_rgba(0.7917, 0.7917, 0.7917, 0.52),
    );
    image.generate_mipmaps();
    Some(ImageTexture::create_from_image(&image)?.upcast())
}
fn painted_copy(source: &Texture, regions: &VarArray, limit: i32) -> Option<Texture> {
    let mut image = copy(source)?;
    let dimensions = image.get_size();
    let side = dimensions.x.max(dimensions.y);
    if side > limit {
        let width = (dimensions.x * limit / side).max(1);
        let height = (dimensions.y * limit / side).max(1);
        image
            .resize_ex(width, height)
            .interpolation(Interpolation::BILINEAR)
            .done();
    }
    let size = image.get_size();
    let full = Rect2i::new(Vector2i::ZERO, size);
    let px = |v: Vector2| {
        Vector2i::new(
            (v.x * size.x as f32).round() as i32,
            (v.y * size.y as f32).round() as i32,
        )
    };
    for row in regions.iter_shared() {
        let Ok(row) = row.try_to::<VarArray>() else {
            continue;
        };
        if row.len() < 2 {
            continue;
        }
        let (Ok(rect), Ok(colour)) = (row.at(0).try_to::<Rect2>(), row.at(1).try_to::<Color>())
        else {
            continue;
        };
        let Some(area) = Rect2i::new(px(rect.position), px(rect.size)).intersect(full) else {
            continue;
        };
        if area.size.x > 0 && area.size.y > 0 {
            paint(&mut image, area, colour);
        }
    }
    image.generate_mipmaps();
    Some(ImageTexture::create_from_image(&image)?.upcast())
}
fn cached(source: &Texture, kind: &str, spec: Variant) -> Option<Texture> {
    let side = size();
    let cache = script(false)?.get(kind);
    let key = GString::from(
        format!(
            "{}|{}|{side}",
            source.instance_id().to_i64(),
            spec.stringify()
        )
        .as_str(),
    );
    if cache.call("has", vslice![key]).booleanize() {
        return cache.call("get", vslice![key]).try_to().ok();
    }
    let result = if kind == "_remapped" {
        rough_copy(source, spec.to(), side)
    } else {
        painted_copy(source, &spec.to(), side)
    };
    cache.call("set", vslice![key, result]);
    result
}
fn copy_for(source: &Texture, kind: &'static str, spec: Variant) -> Option<Texture> {
    let mut result = cached(source, kind, spec.clone())?;
    let callback = Callable::from_fn("weapon_texture_tier", move |args| {
        let next = args.first()?.try_to::<Texture>().ok()?;
        cached(&next, kind, spec.clone())
    });
    result.set_meta(
        "gs_fx_tier_derived",
        &varray![source, &callback].to_variant(),
    );
    Some(result)
}
pub(super) fn roughness(material: &mut Mat) {
    let source = material.get("roughness_texture").try_to::<Texture>().ok();
    let remapped = source.and_then(|source| {
        copy_for(
            &source,
            "_remapped",
            material.get("roughness_texture_channel"),
        )
    });
    material.set("roughness_texture", &remapped.to_variant());
    material.set(
        "roughness",
        &if remapped.is_some() { 1.0f64 } else { 0.55 }.to_variant(),
    );
}
pub(in crate::gs_weapon) fn regions(material: &mut Mat, rows: VarArray) {
    if rows.is_empty() {
        return;
    }
    let Ok(source) = material.get("albedo_texture").try_to::<Texture>() else {
        return;
    };
    if let Some(result) = copy_for(&source, "_painted", rows.to_variant()) {
        material.set("albedo_texture", &result.to_variant());
    }
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn finish_regions(mut material: Mat, rows: VarArray) {
        regions(&mut material, rows)
    }
    #[func]
    fn finish_remap(source: Option<Texture>, channel: i64) -> Option<Texture> {
        cached(&source?, "_remapped", channel.to_variant())
    }
    #[func]
    fn finish_remap_copy(source: Texture, channel: i64, side: i64) -> Option<Texture> {
        rough_copy(&source, channel, side as i32)
    }
    #[func]
    fn finish_painted(source: Texture, rows: VarArray) -> Option<Texture> {
        cached(&source, "_painted", rows.to_variant())
    }
    #[func]
    fn finish_painted_copy(source: Texture, rows: VarArray, side: i64) -> Option<Texture> {
        painted_copy(&source, &rows, side as i32)
    }
}
