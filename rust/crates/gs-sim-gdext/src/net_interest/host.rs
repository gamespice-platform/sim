// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{flag, strategy as rule, visibility, whole};
use crate::any_dict::Opt;
use crate::game_frame::{num, obj};
use godot::classes::Resource;
use godot::prelude::*;
type Obj = Gd<Object>;
fn sight(set: &Obj) -> Option<Obj> {
    obj(set, "visibility").filter(|vis| flag(set, "visibility_enabled") && super::ready(vis))
}
pub(super) fn radius(set: &Obj, entity: &Obj) -> f64 {
    let tags = set.get("radius_by_tag").to::<VarDictionary>();
    if !tags.is_empty() {
        for tag in entity
            .get("interest_tags")
            .to::<PackedStringArray>()
            .as_slice()
        {
            if let Some(value) = tags.get(tag) {
                return crate::game_frame::float(&value);
            }
        }
    }
    num(set, "radius")
}
fn cluster(set: &Obj, vis: &Obj, entity: &Obj, at: Vector3) -> i64 {
    set.get("_clusters")
        .to::<VarDictionary>()
        .get(entity.instance_id().to_i64())
        .map_or_else(|| visibility::cluster(vis, at), |v| v.to())
}
pub(super) fn distance(set: &Obj, observer: &Obj, entity: &Obj) -> bool {
    let tags = set.get("always_tags").to::<PackedStringArray>();
    if !tags.is_empty()
        && entity
            .get("interest_tags")
            .to::<PackedStringArray>()
            .as_slice()
            .iter()
            .any(|tag| tags.as_slice().contains(tag))
    {
        return true;
    }
    let here = rule::position(observer);
    let there = rule::position(entity);
    let limit = radius(set, entity);
    let squared = f64::from(here.distance_squared_to(there));
    if if flag(set, "use_squared") {
        squared > limit * limit
    } else {
        f64::from(here.distance_to(there)) > limit
    } {
        return false;
    }
    let Some(vis) = sight(set) else { return true };
    let audible = num(set, "visibility_audible_radius");
    squared <= audible * audible
        || visibility::sees(
            &vis,
            cluster(set, &vis, observer, here),
            cluster(set, &vis, entity, there),
        )
}
fn append(out: &Variant, source: &Variant) {
    out.call("append_array", std::slice::from_ref(source));
}
fn resolve(out: &Variant, ids: &VarDictionary, observer: Option<&Obj>, all: &Variant, pins: bool) {
    let owner = observer.map(|o| whole(o, "owner_peer_id"));
    for value in rule::array(all).iter_shared() {
        if let Ok(entity) = value.try_to::<Obj>()
            && (ids.contains_key(whole(&entity, "net_id"))
                || (pins && rule::pinned(&entity, owner)))
        {
            rule::append(out, &value)
        }
    }
}
fn find(all: &Variant, id: i64) -> Option<Obj> {
    rule::array(all)
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .find(|entity| whole(entity, "net_id") == id)
}
#[derive(GodotClass)]
#[class(base=Resource,init,tool)]
pub struct GSSimNetInterestHost {
    base: Base<Resource>,
}
#[godot_api]
impl GSSimNetInterestHost {
    #[func(gd_self)]
    fn native_interest_ok(this: Gd<Self>) -> bool {
        let set = this.upcast::<Object>();
        (super::exact(&set) || super::is_all(&set))
            && (super::native_core(&set)
                || (super::exact(&set)
                    && flag(&set, "use_squared")
                    && !set.get("always_tags").booleanize()))
    }
    #[func(gd_self)]
    fn native_config(this: Gd<Self>, config: Obj) -> VarDictionary {
        let _entered = crate::stock::entered(&this, "native_config");
        let mut set = this.upcast::<Object>();
        if super::exact(&set) || super::is_all(&set) {
            super::config(&mut set, &config)
        } else {
            VarDictionary::new()
        }
    }
    #[func(gd_self)]
    fn _exact(this: Gd<Self>) -> bool {
        super::exact(&this.upcast())
    }
    #[func(gd_self)]
    fn is_thread_safe(this: Gd<Self>) -> bool {
        let set = this.upcast::<Object>();
        super::exact(&set) || super::is_all(&set) || rule::is_grid(&set)
    }
    #[func(gd_self)]
    fn _prepare(this: Gd<Self>, all: Variant, context: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_prepare");
        let mut set = this.upcast::<Object>();
        let ranks = super::ranks(&mut set);
        super::prepare(&mut set, ranks, &all, &context.to_variant())
    }
    #[func(gd_self)]
    fn _candidates(
        this: Gd<Self>,
        observer: Option<Obj>,
        all: Variant,
        _context: VarDictionary,
    ) -> Variant {
        let set = this.upcast::<Object>();
        if rule::is_grid(&set) {
            rule::grid_candidates(&set, &observer.to_variant(), &all)
        } else {
            Variant::nil()
        }
    }
    #[func(gd_self)]
    fn _is_relevant(
        this: Gd<Self>,
        observer: Option<Obj>,
        entity: Obj,
        _context: VarDictionary,
    ) -> bool {
        let Some(observer) = observer else {
            return true;
        };
        let set = this.upcast::<Object>();
        if super::exact(&set) {
            distance(&set, &observer, &entity)
        } else {
            !rule::is_grid(&set) || rule::grid_relevant(&set, &observer, &entity)
        }
    }
    #[func(gd_self)]
    fn _visibility_on(this: Gd<Self>) -> bool {
        sight(&this.upcast()).is_some()
    }
    #[func(gd_self)]
    fn _sees(this: Gd<Self>, here: Vector3, there: Vector3) -> bool {
        let set = this.upcast::<Object>();
        let Some(vis) = sight(&set) else { return true };
        let audible = num(&set, "visibility_audible_radius");
        f64::from(here.distance_squared_to(there)) <= audible * audible
            || visibility::sees(
                &vis,
                visibility::cluster(&vis, here),
                visibility::cluster(&vis, there),
            )
    }
    #[func(gd_self)]
    fn _radius_for(this: Gd<Self>, entity: Obj) -> f64 {
        radius(&this.upcast(), &entity)
    }
    #[func(gd_self)]
    fn _cluster(this: Gd<Self>, identity: Obj, at: Vector3) -> i64 {
        let set = this.upcast::<Object>();
        sight(&set).map_or(-1, |vis| cluster(&set, &vis, &identity, at))
    }
    #[func(gd_self)]
    fn _score(
        this: Gd<Self>,
        observer: Option<Obj>,
        entity: Option<Obj>,
        _context: VarDictionary,
    ) -> f64 {
        let set = this.upcast::<Object>();
        let Some(entity) = entity else { return 1. };
        let priority = num(&entity, "priority");
        let near = super::exact(&set) || rule::is_grid(&set);
        let Some(observer) = observer else {
            return if near { priority } else { 1. };
        };
        let meters = f64::from(rule::position(&observer).distance_to(rule::position(&entity)));
        if near {
            let limit = if super::exact(&set) {
                radius(&set, &entity)
            } else {
                num(&set, "radius")
            };
            return priority * (1. - (meters / limit.max(1.)).clamp(0., 1.));
        }
        priority / (1. + meters * num(&set, "distance_falloff"))
    }
    #[func(gd_self)]
    fn thins(this: Gd<Self>) -> bool {
        let set = this.upcast::<Object>();
        whole(&set, "far_every") > 1
            && (num(&set, "far_distance") > 0. || set.get("far_distance_by_tag").booleanize())
    }
    #[func(gd_self)]
    fn thin_into(
        this: Gd<Self>,
        out: Variant,
        observer: Option<Obj>,
        relevant: Variant,
        peer_id: i64,
        context: VarDictionary,
    ) {
        let _entered = crate::stock::entered(&this, "thin_into");
        append(
            &out,
            &rule::thin(
                &mut this.upcast(),
                &observer.to_variant(),
                &relevant,
                peer_id,
                &context.to_variant(),
            ),
        )
    }
    #[func]
    fn _in_cone(here: Vector3, aim: Vector3, cos_limit: f64, there: Vector3, d2: f64) -> bool {
        f64::from(aim.dot(there - here)) >= cos_limit * d2.sqrt()
    }
    #[func(gd_self)]
    fn _far_distance_for(this: Gd<Self>, entity: Obj) -> f64 {
        rule::far_distance(&mut this.upcast(), &entity, 0)
    }
    #[func(gd_self)]
    fn relevant_for(
        this: Gd<Self>,
        observer: Option<Obj>,
        all: Variant,
        peer_id: i64,
        context: VarDictionary,
    ) -> Variant {
        let mut set = this.upcast::<Object>();
        let answer = rule::answer(
            &mut set,
            &observer.to_variant(),
            &all,
            peer_id,
            &context.to_variant(),
        );
        rule::commit(&set, peer_id, &answer);
        answer.at(0)
    }
    #[func(gd_self)]
    fn relevance(
        this: Gd<Self>,
        observer: Option<Obj>,
        all: Variant,
        peer_id: i64,
        context: VarDictionary,
    ) -> VarArray {
        rule::answer(
            &mut this.upcast(),
            &observer.to_variant(),
            &all,
            peer_id,
            &context.to_variant(),
        )
    }
    #[func(gd_self)]
    fn commit_relevance(this: Gd<Self>, peer_id: i64, answer: VarArray) {
        rule::commit(&this.upcast(), peer_id, &answer)
    }
    #[func]
    fn _pinned(&self, ids: VarDictionary, observer: Option<Obj>, all: Variant) -> VarDictionary {
        let owner = observer.as_ref().map(|o| whole(o, "owner_peer_id"));
        let mut out = ids.duplicate_shallow();
        for row in rule::array(&all).iter_shared() {
            if let Ok(entity) = row.try_to::<Obj>()
                && rule::pinned(&entity, owner)
            {
                out.set(whole(&entity, "net_id"), true)
            }
        }
        out
    }
    #[func(gd_self)]
    fn _evaluate(
        this: Gd<Self>,
        observer: Option<Obj>,
        all: Variant,
        context: VarDictionary,
    ) -> Variant {
        let _entered = crate::stock::entered(&this, "_evaluate");
        rule::evaluate(
            &mut this.upcast(),
            &observer.to_variant(),
            &all,
            &context.to_variant(),
        )
    }
    #[func(gd_self)]
    fn _evaluate_into(
        this: Gd<Self>,
        out: Variant,
        observer: Option<Obj>,
        all: Variant,
        context: VarDictionary,
    ) {
        let _entered = crate::stock::entered(&this, "_evaluate_into");
        append(
            &out,
            &rule::evaluate(
                &mut this.upcast(),
                &observer.to_variant(),
                &all,
                &context.to_variant(),
            ),
        )
    }
    #[func(gd_self)]
    fn prioritise(
        this: Gd<Self>,
        observer: Option<Obj>,
        entities: Variant,
        limit: i64,
        context: VarDictionary,
        #[opt(default = 0)] peer_id: i64,
        #[opt(default=Opt(VarDictionary::new()))] scores: Opt<VarDictionary>,
    ) -> Variant {
        let _entered = crate::stock::entered(&this, "prioritise");
        rule::prioritise(
            &mut this.upcast(),
            &observer.to_variant(),
            &entities,
            limit,
            &context.to_variant(),
            peer_id,
            &scores.0,
        )
    }
    #[func(gd_self)]
    fn ranked(
        this: Gd<Self>,
        observer: Option<Obj>,
        entities: Variant,
        limit: i64,
        context: VarDictionary,
        #[opt(default=Opt(VarDictionary::new()))] scores: Opt<VarDictionary>,
    ) -> Variant {
        if limit <= 0 || crate::net_glue::len(&entities) <= limit {
            return entities;
        }
        rule::rank(
            &mut this.upcast(),
            &observer.to_variant(),
            &entities,
            limit,
            &context.to_variant(),
            &scores.0,
        )
    }
    #[func(gd_self)]
    fn _rank_into(
        this: Gd<Self>,
        out: Variant,
        observer: Option<Obj>,
        entities: Variant,
        limit: i64,
        context: VarDictionary,
        #[opt(default=Opt(VarDictionary::new()))] scores: Opt<VarDictionary>,
    ) {
        let _entered = crate::stock::entered(&this, "_rank_into");
        append(
            &out,
            &rule::rank(
                &mut this.upcast(),
                &observer.to_variant(),
                &entities,
                limit,
                &context.to_variant(),
                &scores.0,
            ),
        )
    }
    #[func(gd_self)]
    fn scores_for(
        this: Gd<Self>,
        observer: Option<Obj>,
        entities: Variant,
        context: VarDictionary,
    ) -> VarDictionary {
        let _entered = crate::stock::entered(&this, "scores_for");
        rule::scores(
            &mut this.upcast(),
            &observer.to_variant(),
            &entities,
            &context.to_variant(),
        )
    }
    #[func(gd_self)]
    fn note_cap(this: Gd<Self>, peer_id: i64, count: i64, limit: i64, context: VarDictionary) {
        super::cap_edge(&this.upcast(), peer_id, count, limit, &context.to_variant())
    }
    #[func(gd_self)]
    fn _note_cap(this: Gd<Self>, peer_id: i64, count: i64, limit: i64, context: VarDictionary) {
        super::cap_edge(&this.upcast(), peer_id, count, limit, &context.to_variant())
    }
    #[func(gd_self)]
    fn index_snapshot(this: Gd<Self>, all: Variant) {
        let _entered = crate::stock::entered(&this, "index_snapshot");
        rule::index(&mut this.upcast(), &all)
    }
    #[func]
    fn _find(all: Variant, net_id: i64) -> Option<Obj> {
        find(&all, net_id)
    }
    #[func]
    fn _find_in(&self, all: Variant, net_id: i64) -> Option<Obj> {
        find(&all, net_id)
    }
    #[func]
    fn _resolve_pinned_into(
        &self,
        out: Variant,
        ids: VarDictionary,
        observer: Option<Obj>,
        all: Variant,
    ) {
        resolve(&out, &ids, observer.as_ref(), &all, true)
    }
    #[func]
    fn _resolve(&self, ids: VarDictionary, all: Variant) -> Variant {
        let out = crate::net_glue::empty_like(&all);
        resolve(&out, &ids, None, &all, false);
        out
    }
    #[func]
    fn _resolve_into(&self, out: Variant, ids: VarDictionary, all: Variant) {
        resolve(&out, &ids, None, &all, false)
    }
    #[func(gd_self)]
    fn forget_peer(this: Gd<Self>, peer_id: i64) {
        let set = this.upcast::<Object>();
        for key in ["_cache", "_lingering", "_cap_state"] {
            set.get(key).call("erase", vslice![peer_id]);
        }
    }
    #[func(gd_self)]
    fn invalidate(this: Gd<Self>) {
        let mut set = this.upcast::<Object>();
        for key in ["_cache", "_lingering"] {
            set.get(key).call("clear", &[]);
        }
        let invalidation_serial = (whole(&set, "invalidation_serial") + 1).to_variant();
        set.set("invalidation_serial", &invalidation_serial);
    }
}
