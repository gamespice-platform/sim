//! GSBoundedBuffer's FIFO. The queue stays on the owner so save and telemetry
//! callers can inspect the same live state between pushes.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::net_glue::{flag, whole};
use godot::prelude::*;
type Obj = Gd<Object>;

fn items(owner: &Obj) -> VarArray {
    owner.get("_items").to::<VarArray>()
}

fn add(owner: &mut Obj, field: &str, delta: i64) {
    let raised = (whole(owner, field) + delta).to_variant();
    owner.set(field, &raised);
}

fn size(owner: &Obj) -> i64 {
    items(owner).len() as i64 - whole(owner, "_head")
}

fn water(owner: &mut Obj) {
    let count = size(owner);
    if count > whole(owner, "high_water") {
        owner.set("high_water", &count.to_variant());
    }
}

fn cost(owner: &Obj, item: &Variant) -> i64 {
    if !flag(owner, "_weighed") {
        return 0;
    }
    let measure = owner.get("weigher").to::<Callable>();
    measure
        .call(std::slice::from_ref(item))
        .try_to_relaxed()
        .unwrap_or_default()
}

fn compact(owner: &mut Obj, rows: &VarArray, head: usize) {
    if head > 0 && 2 * head >= rows.len() {
        let rest: VarArray = rows.iter_shared().skip(head).collect();
        owner.set("_items", &rest.to_variant());
        owner.set("_head", &0i64.to_variant());
    } else {
        owner.set("_head", &(head as i64).to_variant());
    }
}

fn trim(owner: &mut Obj, newest: bool) -> bool {
    let mut rows = items(owner);
    let before = whole(owner, "_head") as usize;
    let mut head = before;
    let max = whole(owner, "capacity");
    let limit = whole(owner, "max_weight");
    let mut weight = whole(owner, "_weight");
    let initial = weight;
    let count = rows.len() - head;
    if !flag(owner, "_weighed") && max > 0 && count > max as usize {
        let excess = count - max as usize;
        add(owner, "dropped", excess as i64);
        if newest {
            rows.resize(rows.len() - excess, &Variant::nil());
        } else {
            compact(owner, &rows, head + excess);
        }
        return true;
    }
    let mut lost = 0;
    while (max > 0 && (rows.len() - head) as i64 > max)
        || (limit > 0 && weight > limit && rows.len() - head > 1)
    {
        let removed = if newest {
            rows.pop().unwrap_or_default()
        } else {
            let gone = rows.at(head);
            rows.set(head, &Variant::nil());
            head += 1;
            gone
        };
        weight -= cost(owner, &removed);
        lost += 1;
    }
    if lost > 0 {
        add(owner, "dropped", lost);
        add(owner, "dropped_weight", initial - weight);
        owner.set("_weight", &weight.max(0).to_variant());
        if !newest {
            compact(owner, &rows, head);
        }
    }
    lost > 0
}

fn push(owner: &mut Obj, item: Variant) -> bool {
    let mut rows = items(owner);
    let weight = cost(owner, &item);
    let max = whole(owner, "capacity");
    let limit = whole(owner, "max_weight");
    let held = rows.len() as i64 - whole(owner, "_head");
    let refuse = whole(owner, "policy") == 1
        && ((max > 0 && held >= max)
            || (flag(owner, "_weighed") && limit > 0 && whole(owner, "_weight") + weight > limit));
    if refuse {
        add(owner, "refused", 1);
        if weight != 0 {
            add(owner, "refused_weight", weight);
        }
        return false;
    }
    rows.push(&item);
    if weight != 0 {
        add(owner, "_weight", weight);
    }
    let clean = if (max > 0 && held + 1 > max) || (limit > 0 && whole(owner, "_weight") > limit) {
        !trim(owner, false)
    } else {
        true
    };
    water(owner);
    clean
}

fn span(owner: &Obj, n: i64) -> (VarArray, usize, usize) {
    let rows = items(owner);
    let head = whole(owner, "_head") as usize;
    let count = if n <= 0 {
        rows.len() - head
    } else {
        (n as usize).min(rows.len() - head)
    };
    (rows, head, count)
}

fn release(owner: &mut Obj, rows: &VarArray, head: usize, count: usize) {
    if flag(owner, "_weighed") {
        let mut weight = whole(owner, "_weight");
        for i in head..head + count {
            weight -= cost(owner, &rows.at(i));
        }
        owner.set("_weight", &weight.max(0).to_variant());
    }
    compact(owner, rows, head + count);
}

pub(crate) fn take(owner: &mut Obj, n: i64) -> VarArray {
    let (rows, head, count) = span(owner, n);
    let result = rows.iter_shared().skip(head).take(count).collect();
    release(owner, &rows, head, count);
    result
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBoundedBuffer {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimBoundedBuffer {
    #[func(gd_self)]
    fn size(this: Gd<Self>) -> i64 {
        size(&this.clone().upcast())
    }
    #[func(gd_self)]
    fn is_empty(this: Gd<Self>) -> bool {
        size(&this.clone().upcast()) == 0
    }
    #[func(gd_self)]
    fn weight(this: Gd<Self>) -> i64 {
        whole(&this.clone().upcast(), "_weight")
    }
    #[func(gd_self)]
    fn push(this: Gd<Self>, item: Variant) -> bool {
        push(&mut this.upcast(), item)
    }
    #[func(gd_self)]
    fn take(this: Gd<Self>, #[opt(default = 0)] n: i64) -> VarArray {
        take(&mut this.upcast(), n)
    }
    #[func(gd_self)]
    fn discard(this: Gd<Self>, #[opt(default = 0)] n: i64) -> i64 {
        let mut owner = this.upcast::<Object>();
        let (rows, head, count) = span(&owner, n);
        release(&mut owner, &rows, head, count);
        count as i64
    }
    #[func(gd_self)]
    fn peek(this: Gd<Self>, #[opt(default = 0)] n: i64) -> VarArray {
        let (rows, head, count) = span(&this.clone().upcast(), n);
        rows.iter_shared().skip(head).take(count).collect()
    }
    #[func(gd_self)]
    fn requeue(
        this: Gd<Self>,
        batch: godot::builtin::AnyArray,
        #[opt(default = false)] keep_oldest: bool,
    ) {
        if batch.is_empty() {
            return;
        }
        let mut owner = this.upcast::<Object>();
        let (rows, head, _) = span(&owner, 0);
        let all: VarArray = batch
            .iter_shared()
            .chain(rows.iter_shared().skip(head))
            .collect();
        owner.set("_items", &all.to_variant());
        owner.set("_head", &0i64.to_variant());
        if flag(&owner, "_weighed") {
            let added = batch.iter_shared().map(|item| cost(&owner, &item)).sum();
            add(&mut owner, "_weight", added);
        }
        trim(&mut owner, keep_oldest);
        water(&mut owner);
    }
    #[func(gd_self)]
    fn clear(this: Gd<Self>) -> i64 {
        let mut owner = this.upcast::<Object>();
        let n = size(&owner);
        items(&owner).clear();
        owner.set("_head", &0i64.to_variant());
        owner.set("_weight", &0i64.to_variant());
        n
    }
    #[func(gd_self)]
    fn to_array(this: Gd<Self>) -> VarArray {
        Self::peek(this, 0)
    }
    #[func(gd_self)]
    fn load_array(this: Gd<Self>, data: godot::builtin::AnyArray) {
        let mut owner = this.upcast::<Object>();
        let rows: VarArray = data.iter_shared().collect();
        owner.set("_items", &rows.to_variant());
        owner.set("_head", &0i64.to_variant());
        let weight = if flag(&owner, "_weighed") {
            rows.iter_shared()
                .map(|item| cost(&owner, &item))
                .sum::<i64>()
        } else {
            0
        };
        owner.set("_weight", &weight.to_variant());
        trim(&mut owner, false);
        water(&mut owner);
    }
}
