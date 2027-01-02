//! Shot queries, breakable prop visibility and deterministic furniture fragments.
use super::{GSSimPhGame, Obj, flag, obj, whole};
use crate::{prop_boxes::GSSimPropBoxes, stock::Stock};
use godot::builtin::AnyArray;
use godot::classes::{CollisionShape3D, MultiMesh, Node3D, Script};
use godot::prelude::*;
static MAP: Stock = Stock::new(
    "ph_map.gd",
    &[
        "break_prop",
        "_prop_live",
        "drawn_parts",
        "prop_containing",
        "prop_table",
    ],
);
static CATALOGUE: Stock = Stock::new("ph_props.gd", &["breaks", "pieces_of"]);
static GAME: Stock = Stock::new(
    "ph_game.gd",
    &[
        "_on_furniture_broke",
        "apply_broken",
        "_on_prop_broken_debris",
    ],
);
fn rows(map: &Obj) -> Array<VarDictionary> {
    map.get("props").to()
}

fn table(map: &mut Obj, rows: &Array<VarDictionary>) -> Option<Gd<GSSimPropBoxes>> {
    if MAP.own(map) & 16 != 0 {
        return None;
    }
    let mut boxes = if let Ok(table) = map.get("_prop_table").try_to::<Gd<GSSimPropBoxes>>() {
        table
    } else {
        let fresh = GSSimPropBoxes::new_gd();
        map.set("_prop_table", &fresh.to_variant());
        fresh
    };
    if whole(map, "_prop_table_size") == rows.len() as i64 {
        return Some(boxes);
    }
    let catalogue = obj(map, "catalogue");
    let mut kinds = VarDictionary::new();
    boxes.bind_mut().clear();
    for row in rows.iter_shared() {
        let id = row.at("id");
        let kind = if let Some(value) = kinds.get(&id) {
            value.to()
        } else {
            let mut pieces = Array::<PackedVector3Array>::new();
            if let Some(catalogue) = catalogue.as_ref() {
                let raw = if CATALOGUE.extends(catalogue) && CATALOGUE.own(catalogue) & 2 == 0 {
                    catalogue
                        .get("props")
                        .to::<VarDictionary>()
                        .get(&id)
                        .and_then(|p| p.to::<VarDictionary>().get("pieces"))
                } else {
                    Some(
                        catalogue
                            .clone()
                            .call("pieces_of", std::slice::from_ref(&id)),
                    )
                };
                if let Some(raw) = raw
                    && let Ok(array) = raw.try_to::<AnyArray>()
                {
                    for piece in array.iter_shared() {
                        if let Ok(vertices) = piece.try_to::<PackedVector3Array>() {
                            pieces.push(&vertices);
                        }
                    }
                }
            }
            let kind = boxes.bind_mut().add_kind(pieces);
            kinds.set(&id, kind);
            kind
        };
        boxes
            .bind_mut()
            .add(row.at("transform").to(), row.at("size").to(), kind);
    }
    map.set("_prop_table_size", &(rows.len() as i64).to_variant());
    Some(boxes)
}
pub(crate) fn containing(map: &mut Obj, point: Vector3) -> i64 {
    let rows = rows(map);
    if !MAP.extends(map) || MAP.own(map) & 10 != 0 {
        return map.call("prop_containing", vslice![point]).to();
    }
    let Some(boxes) = table(map, &rows) else {
        return map.call("prop_containing", vslice![point]).to();
    };
    let table = boxes.bind();
    let mut index = table.containing(point, 0.06, 0);
    while index >= 0 && rows.at(index as usize).at("broken").booleanize() {
        index = table.containing(point, 0.06, index + 1);
    }
    index
}
pub(crate) fn limit(map: &Obj, cat: &mut Obj, index: i64) -> f64 {
    let Some(row) = rows(map).get(index as usize) else {
        return 0.;
    };
    let id = row.at("id");
    if !CATALOGUE.extends(cat) || CATALOGUE.own(cat) & 1 != 0 {
        return cat.call("breaks", &[id]).to();
    }
    cat.get("props")
        .to::<VarDictionary>()
        .get(&id)
        .and_then(|p| p.to::<VarDictionary>().get("breaks"))
        .map_or(0., |v| crate::game_frame::float(&v))
}
fn drawn(map: &Obj, index: i64) -> Option<AnyArray> {
    map.get("_drawn_at")
        .to::<VarDictionary>()
        .get(index)?
        .try_to()
        .ok()
}
pub(crate) fn break_prop(map: &mut Obj, index: i64) -> bool {
    if !MAP.extends(map) || MAP.own(map) & 1 != 0 {
        return map.call("break_prop", vslice![index]).booleanize();
    }
    let Some(mut row) = rows(map).get(index as usize) else {
        return false;
    };
    if row.at("broken").booleanize() {
        return false;
    }
    row.set("broken", true);
    let version = whole(map, "props_version") + 1;
    map.set("props_version", &version.to_variant());
    for shape in row.at("shapes").to::<AnyArray>().iter_shared() {
        if let Ok(mut shape) = shape.try_to::<Gd<CollisionShape3D>>() {
            shape.set_disabled(true);
        }
    }
    let value = map
        .get("_drawn_at")
        .to::<VarDictionary>()
        .get(index)
        .unwrap_or_default();
    if let Ok(mut node) = value.try_to::<Gd<Node3D>>() {
        node.set_visible(false);
    } else if let Ok(pieces) = value.try_to::<AnyArray>() {
        for entry in pieces.iter_shared() {
            let row = entry.to::<VarArray>();
            let mut mesh = row.at(0).to::<Gd<MultiMesh>>();
            let transform = row.at(2).to::<Transform3D>();
            mesh.set_instance_transform(
                row.at(1).to(),
                Transform3D::new(Basis::from_scale(Vector3::ZERO), transform.origin),
            );
        }
    }
    true
}
pub(crate) fn broke(game: &Obj, index: i64, direction: Vector3) {
    if GAME.own(game) & 1 != 0 {
        game.clone()
            .call("_on_furniture_broke", vslice![index, direction]);
        return;
    }
    game.clone()
        .emit_signal("prop_broken", vslice![index, direction]);
}
fn debris(game: &Obj, index: i64, direction: Vector3) {
    if !flag(game, "draw_world") {
        return;
    }
    let Some(mut map) = obj(game, "map") else {
        return;
    };
    let Some(prop) = rows(&map).get(index as usize) else {
        return;
    };
    let size = prop.at("size").to::<Vector3>();
    let centre = prop.at("transform").to::<Transform3D>() * (Vector3::UP * (size.y * 0.5));
    let Some(mut class) =
        crate::stock::constant(game, "PhDebris").and_then(|v| v.try_to::<Gd<Script>>().ok())
    else {
        return;
    };
    let Ok(mut node) = class.call("new", &[]).try_to::<Gd<Node3D>>() else {
        return;
    };
    node.set_name(&format!("Debris_{index}"));
    game.clone().cast::<Node3D>().add_child(&node);
    let mut parts = VarArray::new();
    if MAP.own(&map) & 4 != 0 {
        parts = map.call("drawn_parts", vslice![index]).to();
    } else if let Some(pieces) = drawn(&map, index) {
        for value in pieces.iter_shared() {
            let entry = value.to::<VarArray>();
            let mesh = entry.at(0).to::<Gd<MultiMesh>>();
            parts.push(&varray![&mesh.get_mesh().to_variant(), &entry.at(2)].to_variant());
        }
    }
    let mask = obj(game, "physics").map_or(1, |mut p| {
        p.call("layer_mask", vslice![StringName::from("world")])
            .to()
    });
    crate::prophunt::view::debris::burst(
        &mut node,
        parts.upcast_any_array(),
        centre,
        size,
        direction,
        mask,
        whole(game, "_round_seed") + index,
    );
}
#[godot_api(secondary)]
impl GSSimPhGame {
    #[func(gd_self)]
    fn apply_broken(this: Gd<Self>, index: i64, direction: Vector3, quiet: bool) {
        let mut game = this.upcast::<Object>();
        if let Some(mut map) = obj(&game, "map")
            && break_prop(&mut map, index)
            && !quiet
        {
            game.emit_signal("prop_broken", vslice![index, direction]);
        }
    }
    #[func(gd_self)]
    fn _on_prop_broken_debris(this: Gd<Self>, index: i64, direction: Vector3) {
        debris(&this.upcast(), index, direction);
    }
    #[func]
    fn break_piece(mut map: Obj, index: i64) -> bool {
        let _entered = crate::stock::entered(&map, "break_prop");
        break_prop(&mut map, index)
    }
}
