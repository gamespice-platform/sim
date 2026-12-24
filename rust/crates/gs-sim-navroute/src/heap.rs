//! The engine's `Heap` of polygons by travel cost, which decides between equal ways.

use crate::search::Node;

/// No place in the heap.
pub const OUT: u32 = u32::MAX;

/// `NavPolyTravelCostGreaterThan`.
fn after(a: &Node, b: &Node) -> bool {
    let fa = a.traveled + a.to_end;
    let fb = b.traveled + b.to_end;
    if fa != fb {
        fa > fb
    } else {
        a.to_end > b.to_end
    }
}

pub fn clear(heap: &mut Vec<u32>, nodes: &mut [Node]) {
    for &id in heap.iter() {
        nodes[id as usize].slot = OUT;
    }
    heap.clear();
}

pub fn push(heap: &mut Vec<u32>, nodes: &mut [Node], id: u32) {
    let at = heap.len();
    heap.push(id);
    nodes[id as usize].slot = at as u32;
    shift_up(heap, nodes, at);
}

pub fn pop(heap: &mut Vec<u32>, nodes: &mut [Node]) -> Option<u32> {
    let top = *heap.first()?;
    nodes[top as usize].slot = OUT;
    let last = heap.pop()?;
    if !heap.is_empty() {
        heap[0] = last;
        nodes[last as usize].slot = 0;
        shift_down(heap, nodes, 0);
    }
    Some(top)
}

/// Puts the polygon at `at` back in order after its cost changed.
pub fn shift(heap: &mut [u32], nodes: &mut [Node], at: usize) {
    if !shift_up(heap, nodes, at) {
        shift_down(heap, nodes, at);
    }
}

fn shift_up(heap: &mut [u32], nodes: &mut [Node], from: usize) -> bool {
    let mut at = from;
    let id = heap[at];
    while at > 0 {
        let parent = (at - 1) / 2;
        let above = heap[parent];
        if !after(&nodes[above as usize], &nodes[id as usize]) {
            break;
        }
        heap[at] = above;
        nodes[above as usize].slot = at as u32;
        at = parent;
    }
    heap[at] = id;
    nodes[id as usize].slot = at as u32;
    at != from
}

fn shift_down(heap: &mut [u32], nodes: &mut [Node], from: usize) {
    let mut at = from;
    let id = heap[at];
    loop {
        let mut child = 2 * at + 1;
        if child >= heap.len() {
            break;
        }
        let right = child + 1;
        if right < heap.len() && after(&nodes[heap[child] as usize], &nodes[heap[right] as usize]) {
            child = right;
        }
        let below = heap[child];
        if after(&nodes[below as usize], &nodes[id as usize]) {
            break;
        }
        heap[at] = below;
        nodes[below as usize].slot = at as u32;
        at = child;
    }
    heap[at] = id;
    nodes[id as usize].slot = at as u32;
}
