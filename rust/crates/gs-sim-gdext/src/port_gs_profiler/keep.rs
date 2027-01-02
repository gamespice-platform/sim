//! The frames a recording keeps: `GSProfilerSession`'s timeline and worst frames, and the paths of `GSProfilerTree`.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use crate::game_frame::obj;
use crate::profiler_frames::{GSSimFrameLog, PHASES, inner, number, rows};

type Obj = Gd<Object>;
type Kept = Array<VarDictionary>;

/// Flagged frames kept, the slowest when there are more.
const FLAG_KEEP: usize = 200;
/// Rows a flagged frame carries.
const TOP: usize = 5;
/// The root names of a `GSProfilerTree`; traced span names have keys from `OFFSET` up.
const ROOTS: [&str; 7] = [
    "frame", "physics", "scripts", "step", "process", "render", "wait",
];
const OFFSET: i64 = 16;

/// Godot's `snappedf`.
fn snapped(value: f64, step: f64) -> f64 {
    (value / step + 0.5).floor() * step
}

/// One node of a frame's tree.
struct Row {
    path: String,
    ms: f64,
    self_ms: f64,
    calls: i64,
}

/// One frame from its flat value (id, inclusive, exclusive, calls), in path order.
fn frame_rows(session: &Obj, flat: &PackedInt64Array) -> Vec<Row> {
    let paths = obj(session, "tree").map(|tree| tree.get("paths"));
    let paths = paths.and_then(|v| v.try_to::<PackedStringArray>().ok());
    let paths = paths.unwrap_or_default();
    let mut out = Vec::with_capacity(flat.len() / 4);
    for node in flat.as_slice().as_chunks::<4>().0 {
        let id = usize::try_from(node[0]).unwrap_or(usize::MAX);
        out.push(Row {
            path: paths.get(id).unwrap_or_default().to_string(),
            ms: node[1] as f64 / 1000.0,
            self_ms: node[2] as f64 / 1000.0,
            calls: node[3],
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn put_phases(entry: &mut VarDictionary, rec: &AnyDictionary) {
    for phase in PHASES {
        entry.set(phase, number(rec, phase));
    }
}

fn ms_of(entry: &VarDictionary) -> f64 {
    entry
        .get("ms")
        .map_or(0.0, |v| crate::game_frame::float(&v))
}

/// Keeps a frame the log flagged in `_flagged`, with its costliest tree nodes and systems.
pub(crate) fn timeline(
    session: &Obj,
    log: &Gd<GSSimFrameLog>,
    rec: &VarDictionary,
    flat: &PackedInt64Array,
) {
    let Ok(mut flagged) = session.get("_flagged").try_to::<Kept>() else {
        return;
    };
    let rec = rec.clone().upcast_any_dictionary();
    let ms = number(&rec, "ms");
    if flagged.len() >= FLAG_KEEP {
        let mut low = (0, f64::INFINITY);
        for (i, entry) in flagged.iter_shared().enumerate() {
            let had = ms_of(&entry);
            if had < low.1 {
                low = (i, had);
            }
        }
        if low.1 >= ms {
            return;
        }
        flagged.remove(low.0);
    }
    let mut nodes = frame_rows(session, flat);
    nodes.sort_by(|a, b| b.self_ms.total_cmp(&a.self_ms));
    let mut top = VarArray::new();
    for node in nodes.iter().take(TOP) {
        let mut row = VarDictionary::new();
        row.set("path", node.path.as_str());
        row.set("self_ms", snapped(node.self_ms, 0.001));
        row.set("ms", snapped(node.ms, 0.001));
        top.push(&row.to_variant());
    }
    let mut spent = Vec::new();
    for (name, row) in inner(&rec, "systems").iter().flat_map(rows) {
        spent.push((name, snapped(number(&row, "ms"), 0.001)));
    }
    spent.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut systems = VarArray::new();
    for (name, took) in spent.iter().take(TOP) {
        let mut row = VarDictionary::new();
        row.set("system", name.as_str());
        row.set("ms", *took);
        systems.push(&row.to_variant());
    }
    let mut entry = VarDictionary::new();
    entry.set("t", number(&rec, "t"));
    entry.set("ms", ms);
    entry.set("avg_ms", snapped(log.bind().average_before(), 0.01));
    entry.set("top", &top.to_variant());
    entry.set("systems", &systems.to_variant());
    put_phases(&mut entry, &rec);
    flagged.push(&entry);
}

/// Keeps a frame longer than the shortest one in `_worst`, whole; the log is told what the next one must beat.
pub(crate) fn worst(
    session: &Obj,
    log: &mut Gd<GSSimFrameLog>,
    rec: &VarDictionary,
    ticks: i64,
    flat: &PackedInt64Array,
) {
    let Ok(mut worst) = session.get("_worst").try_to::<Kept>() else {
        return;
    };
    let keep = session
        .get("worst_keep")
        .try_to_relaxed::<i64>()
        .unwrap_or(0);
    let keep = usize::try_from(keep).unwrap_or(0);
    let mut monitors = VarDictionary::new();
    if session.get("monitors").booleanize() {
        let names = session.get("_names").try_to::<PackedStringArray>();
        let names = names.unwrap_or_default();
        for (name, value) in names.as_slice().iter().zip(log.bind().last_columns()) {
            monitors.set(name, f64::from(value));
        }
    }
    let mut tree = Kept::new();
    for node in frame_rows(session, flat) {
        let mut row = VarDictionary::new();
        row.set("path", node.path.as_str());
        row.set("ms", node.ms);
        row.set("self_ms", node.self_ms);
        row.set("calls", node.calls);
        tree.push(&row);
    }
    let rec = rec.clone().upcast_any_dictionary();
    let queries = match inner(&rec, "queries") {
        Some(of) => of.duplicate_deep().to_variant(),
        None => VarDictionary::new().to_variant(),
    };
    let ms = number(&rec, "ms");
    let mut entry = VarDictionary::new();
    entry.set("t", number(&rec, "t"));
    entry.set("ms", ms);
    entry.set("ticks", ticks);
    entry.set("tree", &tree.to_variant());
    entry.set("queries", &queries);
    entry.set("monitors", &monitors.to_variant());
    put_phases(&mut entry, &rec);
    // Longest first.
    let at = worst.iter_shared().position(|had| ms_of(&had) < ms);
    let end = worst.len();
    worst.insert(at.unwrap_or(end), &entry);
    while worst.len() > keep {
        worst.remove(worst.len() - 1);
    }
    let full = worst.len() == keep;
    let least = worst.back().filter(|_| full);
    let least = least.map_or(f64::NEG_INFINITY, |entry| ms_of(&entry));
    log.bind_mut().keep_above(least);
}

/// Names the new nodes `links` (parent, key) of a `GSProfilerTree` in its `paths` and `parents`.
pub(crate) fn name_nodes(tree: &mut Obj, links: Vec<(i64, i64)>) {
    if links.is_empty() {
        return;
    }
    let paths = tree.get("paths").try_to::<PackedStringArray>();
    let mut paths = paths.unwrap_or_default();
    let parents = tree.get("parents").try_to::<PackedInt32Array>();
    let mut parents = parents.unwrap_or_default();
    let spans = tree.get("_span_names").try_to::<AnyArray>();
    let spans = spans.ok();
    for (parent, key) in links {
        let name = if key < OFFSET {
            let root = usize::try_from(key).ok().and_then(|at| ROOTS.get(at));
            root.map_or_else(|| "?".to_owned(), |root| (*root).to_owned())
        } else {
            let at = (key - OFFSET) as usize;
            let span = spans.as_ref().and_then(|of| of.get(at));
            span.map_or_else(|| "?".to_owned(), |span| span.stringify().to_string())
        };
        let above = usize::try_from(parent).ok().and_then(|at| paths.get(at));
        let path = match above {
            Some(above) => format!("{above};{name}"),
            None => name,
        };
        paths.push(&GString::from(path.as_str()));
        parents.push(parent as i32);
    }
    tree.set("paths", &paths.to_variant());
    tree.set("parents", &parents.to_variant());
}

/// Drops from a `GSProfilerGpuTime` the viewports whose SubViewport was freed; their totals stay in the report.
pub(crate) fn forget_freed(gpu: &Obj) {
    let Ok(mut views) = gpu.get("viewports").try_to::<AnyArray>() else {
        return;
    };
    for i in (0..views.len()).rev() {
        let view = views.at(i).try_to::<VarDictionary>();
        let node = view.ok().and_then(|view| view.get("node"));
        let node = node.and_then(|v| v.try_to::<i64>().ok());
        // Zero is the root.
        let id = node.and_then(InstanceId::try_from_i64);
        if id.is_some_and(|id| !id.lookup_validity()) {
            views.remove(i);
        }
    }
}
