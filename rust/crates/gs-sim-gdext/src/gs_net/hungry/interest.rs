//! Relevance is measured from the monster's mass centroid, with an extent
//! that grows to enclose all its pieces. Ranking still uses the observer piece.
use super::{AnyArray, Obj, flag, lookup, monster, num, obj, whole};
use crate::hunger::body::GSSimHungerBody;
use crate::stock::Stock;
use godot::prelude::*;
static INTEREST: Stock = Stock::new(
    "hungry_interest.gd",
    &[
        "_prepare",
        "_candidates",
        "_is_relevant",
        "view_rect",
        "_score",
    ],
);
static PIECE: Stock = Stock::new("hungry_piece_net.gd", &[]);
pub(crate) fn stock(interest: &Obj, mask: u32) -> bool {
    INTEREST.extends(interest) && INTEREST.own(interest) & mask == 0
}
pub(crate) fn view(interest: &Obj, peer: i64) -> Option<Rect2> {
    let bridge = obj(interest, "bridge")?;
    let world = obj(&bridge, "world")?;
    let monster = monster(&world, lookup(&bridge, "_player_of_peer", peer))?;
    if !flag(&monster, "alive") {
        return None;
    }
    let pieces = monster.get("pieces").to::<AnyArray>();
    let measure = GSSimHungerBody::new_gd();
    let spread = measure.bind().spread(pieces.clone());
    let centre = measure.bind().centre(pieces);
    let extent = interest.get("base_extent").to::<Vector2>()
        * (spread / num(interest, "reference_radius").max(1.)).max(1.) as f32;
    Some(Rect2::new(centre - extent, extent * 2.))
}
pub(crate) fn score(observer: Option<Vector3>, entity: &Obj, position: Vector3) -> f64 {
    let Some(observer) = observer else {
        return 1.;
    };
    let mut weight = num(entity, "priority");
    for value in entity.get("behaviours").to::<AnyArray>().iter_shared() {
        if let Ok(piece) = value.try_to::<Obj>()
            && PIECE.extends(&piece)
        {
            weight *= 1. + (whole(&piece, "net_mass").max(0) as f64).sqrt() * 0.05;
            break;
        }
    }
    weight / (1. + f64::from(observer.distance_to(position)) * 0.01)
}
