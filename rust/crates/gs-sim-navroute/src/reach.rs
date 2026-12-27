//! What can be walked to from where, without a search: the parts of a mesh, and the parts its rides lead on to.

use crate::mesh::RouteMesh;
use std::collections::HashMap;

/// No part yet.
const NONE: u32 = u32::MAX;

/// The parts of one mesh: polygons joined by their edges share one.
#[derive(Debug, Default)]
pub(crate) struct Reach {
    part: Vec<u32>,
    parts: usize,
    /// Per part a ride leaves from, a bit for every part its rides lead to, one after the other.
    over: HashMap<u32, Vec<u64>>,
}

impl Reach {
    pub fn new(mesh: &RouteMesh) -> Self {
        let mut reach = Self {
            part: vec![NONE; mesh.count()],
            ..Self::default()
        };
        let mut open = Vec::new();
        for first in 0..mesh.count() {
            if reach.part[first] != NONE {
                continue;
            }
            let part = reach.parts as u32;
            reach.parts += 1;
            reach.part[first] = part;
            open.push(first as u32);
            while let Some(at) = open.pop() {
                for step in mesh.steps(at) {
                    // links follow the polygons and are no part of the ground
                    let Some(of) = reach.part.get_mut(step.to as usize) else {
                        continue;
                    };
                    if *of == NONE {
                        *of = part;
                        open.push(step.to);
                    }
                }
            }
        }
        reach
    }

    /// Takes the links `mesh` has now.
    pub fn set_links(&mut self, mesh: &RouteMesh) {
        let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
        for (polygon, &part) in self.part.iter().enumerate() {
            for link in mesh.steps(polygon as u32) {
                if (link.to as usize) < self.part.len() {
                    continue;
                }
                for landing in mesh.steps(link.to) {
                    let to = self.part[landing.to as usize];
                    if to != part {
                        next.entry(part).or_default().push(to);
                    }
                }
            }
        }
        self.over.clear();
        for &from in next.keys() {
            let mut bits = vec![0_u64; self.parts.div_ceil(64)];
            let mut open = vec![from];
            while let Some(at) = open.pop() {
                for &to in next.get(&at).into_iter().flatten() {
                    let word = &mut bits[to as usize / 64];
                    let bit = 1 << (to % 64);
                    if *word & bit == 0 {
                        *word |= bit;
                        open.push(to);
                    }
                }
            }
            self.over.insert(from, bits);
        }
    }

    /// Whether polygon `to` can be walked to from polygon `from`, over rides too.
    pub fn joins(&self, from: u32, to: u32) -> bool {
        let (a, b) = (self.part[from as usize], self.part[to as usize]);
        a == b
            || self
                .over
                .get(&a)
                .is_some_and(|bits| bits[b as usize / 64] >> (b % 64) & 1 == 1)
    }
}
