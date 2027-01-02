//! `GSSimZzNavLabel`: the pieces of Zombie Zone's nav graph as a zombie walks them (`ZzNavGraph`). Points that reach
//! each other BOTH ways share a piece, and the reach table says which piece leads to which.

use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzNavLabel {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimZzNavLabel {
    /// Writes `_component`, `_reach` and `_reach_words` from the graph's edges for whoever its filter is.
    #[func]
    fn label(mut graph: Gd<Object>) {
        crate::calls::hit("GSSimZzNavLabel.label");

        let count = graph
            .get("data")
            .try_to::<Gd<Object>>()
            .ok()
            .and_then(|data| data.get("points").try_to::<PackedVector3Array>().ok())
            .map_or(0, |points| points.len());
        let building = graph.get("_building").booleanize();
        let bot = if building {
            !graph.get("_steep_cut").booleanize()
        } else {
            graph.get("filter") == graph.get("bot_filter")
        };
        let edges: Vec<PackedInt32Array> = (0..count)
            .map(|i| crate::gs_npc::search::graph::neighbours(&graph, i as i64, building, bot))
            .collect();
        let edges: Vec<&[i32]> = edges.iter().map(|row| row.as_slice()).collect();

        let (component, pieces) = strong_pieces(&edges);
        let (reach, words) = if pieces > 1 {
            reach_table(&edges, &component, pieces)
        } else {
            (Vec::new(), 0)
        };

        graph.set(
            "_component",
            &PackedInt32Array::from(component.as_slice()).to_variant(),
        );
        graph.set(
            "_reach",
            &PackedInt64Array::from(reach.as_slice()).to_variant(),
        );
        graph.set("_reach_words", &(words as i64).to_variant());
    }
}

/// Strongly connected components (Tarjan's, as a walk of its own: recursion would overflow on a large map). A piece
/// gets its number only after every piece it leads to.
fn strong_pieces(edges: &[&[i32]]) -> (Vec<i32>, usize) {
    const UNSEEN: usize = usize::MAX;
    let count = edges.len();
    let mut component = vec![-1_i32; count];
    let mut order = vec![UNSEEN; count];
    let mut lowest = vec![0_usize; count];
    let mut open = vec![false; count];
    let mut trail: Vec<usize> = Vec::new();
    // The walk: a point and the next of its edges to look at.
    let mut walk: Vec<(usize, usize)> = Vec::new();
    let mut stamp = 0;
    let mut pieces = 0;

    for root in 0..count {
        if order[root] != UNSEEN {
            continue;
        }

        order[root] = stamp;
        lowest[root] = stamp;
        stamp += 1;
        trail.push(root);
        open[root] = true;
        walk.push((root, 0));

        while let Some(&(at, edge)) = walk.last() {
            if let Some(&next) = edges[at].get(edge) {
                let depth = walk.len() - 1;
                walk[depth].1 = edge + 1;
                let next = next as usize;

                if next >= count {
                    continue;
                }

                if order[next] == UNSEEN {
                    order[next] = stamp;
                    lowest[next] = stamp;
                    stamp += 1;
                    trail.push(next);
                    open[next] = true;
                    walk.push((next, 0));
                } else if open[next] {
                    lowest[at] = lowest[at].min(order[next]);
                }

                continue;
            }

            walk.pop();

            if let Some(&(parent, _)) = walk.last() {
                lowest[parent] = lowest[parent].min(lowest[at]);
            }

            if lowest[at] != order[at] {
                continue;
            }

            // `at` is the first point of its piece the walk met: everything on the trail above it is the piece.
            while let Some(member) = trail.pop() {
                open[member] = false;
                component[member] = pieces as i32;

                if member == at {
                    break;
                }
            }

            pieces += 1;
        }
    }

    (component, pieces)
}

/// One row of bits a piece, from the edges that cross between pieces. Empty when none does: the label alone answers,
/// and a map of a thousand loose points keeps no table.
fn reach_table(edges: &[&[i32]], component: &[i32], pieces: usize) -> (Vec<i64>, usize) {
    let mut leads_to: Vec<Vec<usize>> = vec![Vec::new(); pieces];
    let mut any = false;

    for (i, row) in edges.iter().enumerate() {
        let here = component[i] as usize;

        for &next in row.iter() {
            let Some(&there) = component.get(next as usize) else {
                continue;
            };

            if there as usize != here {
                leads_to[here].push(there as usize);
                any = true;
            }
        }
    }

    if !any {
        return (Vec::new(), 0);
    }

    let words = pieces.div_ceil(64);
    let mut reach = vec![0_i64; pieces * words];

    // A piece is closed only after every piece it leads to, so those have the lower numbers and their rows are whole.
    for piece in 0..pieces {
        let row = piece * words;
        reach[row + (piece >> 6)] |= 1_i64 << (piece & 63);

        for &below in &leads_to[piece] {
            let other = below * words;

            for w in 0..words {
                reach[row + w] |= reach[other + w];
            }
        }
    }

    (reach, words)
}
