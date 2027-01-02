//! Stock icon selection, cropped atlas cells, flat tints and override precedence.
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::image::Format;
use godot::classes::{AtlasTexture, ImageTexture, Texture2D};
use godot::prelude::*;
type Obj = Gd<Object>;
static SET: Stock = Stock::new(
    "gs_icon_set.gd",
    &[
        "texture_for",
        "silhouette_for",
        "_resolve",
        "_sprite",
        "_flat_of",
        "_load",
        "_silhouette",
    ],
);
static STYLE: Stock = Stock::new("gs_weapon_icon_style.gd", &["texture", "icon_set"]);

fn source(set: &mut Obj, raw: &Variant) -> Option<Gd<Texture2D>> {
    if SET.own(set) & 32 != 0 {
        return set.call("_load", std::slice::from_ref(raw)).try_to().ok();
    }
    if let Ok(texture) = raw.try_to() {
        return Some(texture);
    }
    let path = raw.stringify();
    if path.is_empty() {
        return None;
    }
    try_load::<Texture2D>(&path).ok()
}

fn sprite(set: &mut Obj, key: &Variant) -> Option<Gd<Texture2D>> {
    if SET.own(set) & 8 != 0 {
        return set.call("_sprite", std::slice::from_ref(key)).try_to().ok();
    }
    let mut cache = set.get("_cache").to::<VarDictionary>();
    if let Some(tex) = cache.get(key) {
        return tex.try_to().ok();
    }
    let sheet = set
        .get("_own_sheets")
        .call("get", vslice![*key, set.get("_sheet")]);
    let Some(sheet) = sheet.try_to::<Gd<Texture2D>>().ok() else {
        cache.set(key, &Variant::nil());
        return None;
    };
    let size = set.get("_cell_size").to::<Vector2i>();
    let cell = set
        .get("_cells")
        .to::<VarDictionary>()
        .get(key)?
        .to::<Vector2i>();
    let mut rect = Rect2i::new(cell * size, size);
    if let Some(image) = sheet.get_image()
        && let Some(region) = image.get_region(rect)
    {
        let bounds = region.get_used_rect();
        if bounds.size.x > 0 {
            rect = Rect2i::new(rect.position + bounds.position, bounds.size);
        }
    }
    let mut atlas = AtlasTexture::new_gd();
    atlas.set_atlas(&sheet);
    atlas.set_region(Rect2::new(
        rect.position.to_vector2(),
        rect.size.to_vector2(),
    ));
    cache.set(key, &atlas);
    Some(atlas.upcast())
}

fn resolve(set: &mut Obj, id: &StringName, tag: &StringName) -> Option<Gd<Texture2D>> {
    if SET.own(set) & 4 != 0 {
        return set.call("_resolve", vslice![*id, *tag]).try_to().ok();
    }
    let overrides = set.get("_overrides").to::<VarDictionary>();
    if !overrides.is_empty() {
        for scope in [set.get("profile"), StringName::default().to_variant()] {
            if let Some(raw) = overrides.get(&varray![&scope, id])
                && let Some(tex) = source(set, &raw)
            {
                return Some(tex);
            }
        }
    }
    let key = set
        .get("_by_id")
        .to::<VarDictionary>()
        .get(id)
        .unwrap_or_else(|| id.to_variant());
    let cells = set.get("_cells").to::<VarDictionary>();
    if cells.contains_key(&key) {
        return sprite(set, &key);
    }
    if !tag.is_empty() && cells.contains_key(tag) {
        return sprite(set, &tag.to_variant());
    }
    None
}

fn silhouette(tex: &Gd<Texture2D>, tint: Color) -> Option<Gd<Texture2D>> {
    let Some(mut image) = tex.get_image() else {
        return Some(tex.clone());
    };
    image.convert(Format::RGBA8);
    let mut pixels = image.get_data();
    let rgb = [tint.r, tint.g, tint.b].map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
    for pixel in pixels.as_mut_slice().as_chunks_mut::<4>().0 {
        pixel[..3].copy_from_slice(&rgb);
        pixel[3] = (tint.a.clamp(0., 1.) * f32::from(pixel[3])).round() as u8;
    }
    let image = godot::classes::Image::create_from_data(
        image.get_width(),
        image.get_height(),
        image.has_mipmaps(),
        Format::RGBA8,
        &pixels,
    )?;
    ImageTexture::create_from_image(&image).map(Gd::upcast::<Texture2D>)
}

fn flat(
    set: &mut Obj,
    id: &StringName,
    tag: &StringName,
    tex: Gd<Texture2D>,
    color: Color,
) -> Option<Gd<Texture2D>> {
    let hooks = SET.own(set);
    if hooks & 16 != 0 {
        return set
            .call("_flat_of", vslice![*id, *tag, tex, color])
            .try_to()
            .ok();
    }
    let mut cache = set.get("_flat_cache").to::<VarDictionary>();
    let key = varray![id, tag, color, &set.get("profile")];
    if let Some(value) = cache.get(&key) {
        return value.try_to().ok();
    }
    let out = if hooks & 64 != 0 {
        set.call("_silhouette", vslice![tex, color]).try_to().ok()
    } else {
        silhouette(&tex, color)
    };
    cache.set(&key, &out.to_variant());
    out
}

fn picture(set: &mut Obj, id: &StringName, tag: &StringName) -> Option<Gd<Texture2D>> {
    if SET.own(set) & 1 != 0 {
        return set.call("texture_for", vslice![*id, *tag]).try_to().ok();
    }
    let tex = resolve(set, id, tag)?;
    if !set.get("flat").booleanize() {
        return Some(tex);
    }
    let color = set.get("flat_colour").to();
    flat(set, id, tag, tex, color)
}

pub(crate) fn halo(
    set: &mut Obj,
    id: &StringName,
    tag: &StringName,
    color: Color,
) -> Option<Gd<Texture2D>> {
    if SET.own(set) & 2 != 0 {
        return set
            .call("silhouette_for", vslice![*id, *tag, color])
            .try_to()
            .ok();
    }
    let tex = resolve(set, id, tag)?;
    flat(set, id, tag, tex, color)
}

fn icon_set(style: &mut Obj) -> Option<Obj> {
    if STYLE.own(style) & 2 != 0 {
        return style.call("icon_set", &[]).try_to().ok();
    }
    let mut set = match obj(style, "_set") {
        Some(set) => set,
        None => {
            let mut stock = obj(style, "_stock_script")?;
            let mut set = stock.call("stock", &[]).try_to::<Obj>().ok()?;
            let mut aliases = set.get("_by_id").to::<VarDictionary>();
            for (name, tag) in style.get("tags").to::<VarDictionary>().iter_shared() {
                aliases.set(&name, &tag);
            }
            let path = style.get("overrides_path").stringify();
            if godot::classes::FileAccess::file_exists(&path) {
                let json = godot::classes::FileAccess::get_file_as_string(&path);
                let doc = godot::classes::Json::parse_string(&json);
                if doc.get_type() == VariantType::DICTIONARY {
                    set.call("load_overrides", vslice![doc]);
                }
            }
            style.set("_set", &set.to_variant());
            set
        }
    };
    let flat = style.get("style").stringify() == "flat";
    if set.get("flat").booleanize() != flat {
        set.set("flat", &flat.to_variant());
    }
    if set.get("flat_colour") != Color::WHITE.to_variant() {
        set.set("flat_colour", &Color::WHITE.to_variant());
    }
    Some(set)
}

pub(crate) fn weapon(style: &mut Obj, id: &StringName) -> Option<Gd<Texture2D>> {
    if STYLE.own(style) & 1 != 0 {
        return style.call("texture", vslice![*id]).try_to().ok();
    }
    if style.get("style").stringify() == "silhouette" || id.is_empty() {
        return None;
    }
    picture(&mut icon_set(style)?, id, &StringName::default())
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimIconSet {}
#[godot_api]
impl GSSimIconSet {
    #[func(gd_self)]
    fn texture_for(
        this: Gd<Self>,
        id: StringName,
        #[opt(default=&StringName::default())] tag: StringName,
    ) -> Option<Gd<Texture2D>> {
        let _entered = crate::stock::entered(&this, "texture_for");
        picture(&mut this.upcast(), &id, &tag)
    }
    #[func(gd_self)]
    fn silhouette_for(
        this: Gd<Self>,
        id: StringName,
        tag: StringName,
        colour: Color,
    ) -> Option<Gd<Texture2D>> {
        let _entered = crate::stock::entered(&this, "silhouette_for");
        halo(&mut this.upcast(), &id, &tag, colour)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimWeaponIconStyle {}
#[godot_api]
impl GSSimWeaponIconStyle {
    #[func(gd_self)]
    fn texture(this: Gd<Self>, id: StringName) -> Option<Gd<Texture2D>> {
        let _entered = crate::stock::entered(&this, "texture");
        weapon(&mut this.upcast(), &id)
    }
    #[func(gd_self)]
    fn icon_set(this: Gd<Self>) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "icon_set");
        icon_set(&mut this.upcast())
    }
}
