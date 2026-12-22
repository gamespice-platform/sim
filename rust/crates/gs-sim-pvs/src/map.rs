//! What a converted map draws from where the camera stands: gs-map's `GSMapVisibility` walk
//! (`clusters_in_box`, the PVS rows, the area portals, each item's clusters, the lights that
//! keep a hidden chunk's shadow), to the bit. The caller only applies the items that changed.

use std::collections::HashSet;

/// Metres a chunk is assumed to throw a sun shadow (`GSMapVisibility.SUN_SWEEP`).
const SUN_SWEEP: f32 = 2000.0;
const CELLS: usize = 16;

/// An axis-aligned box as Godot stores one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Box3 {
    pub at: [f32; 3],
    pub size: [f32; 3],
}

impl Box3 {
    fn end(&self) -> [f32; 3] {
        std::array::from_fn(|i| self.at[i] + self.size[i])
    }

    fn merge(&self, o: &Box3) -> Box3 {
        let (e, oe) = (self.end(), o.end());
        let at: [f32; 3] = std::array::from_fn(|i| self.at[i].min(o.at[i]));
        Box3 {
            at,
            size: std::array::from_fn(|i| e[i].max(oe[i]) - at[i]),
        }
    }

    fn grow(&self, by: f32) -> Box3 {
        Box3 {
            at: self.at.map(|v| v - by),
            size: self.size.map(|v| v + 2.0 * by),
        }
    }

    fn intersects(&self, o: &Box3) -> bool {
        let (e, oe) = (self.end(), o.end());
        (0..3).all(|i| self.at[i] < oe[i] && e[i] > o.at[i])
    }

    /// `p.distance_to(p.clamp(position, end))`.
    fn distance(&self, p: [f32; 3]) -> f32 {
        let e = self.end();
        let d: [f32; 3] = std::array::from_fn(|i| {
            let q = if p[i] < self.at[i] {
                self.at[i]
            } else if p[i] > e[i] {
                e[i]
            } else {
                p[i]
            };
            q - p[i]
        });
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }
}

/// What a hidden item still does, `GSMapVisibility.Shadows`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shadows {
    None,
    All,
    Reaching,
}

/// A shadow-casting light in the drawn tree's space; `sun` is the way a directional one points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub at: [f32; 3],
    pub reach: f32,
    pub sun: Option<[f32; 3]>,
}

/// An item's drawn state: shown, hidden, or hidden and still casting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    Hidden = 0,
    #[default]
    Shown = 1,
    Casting = 2,
}

/// What a look found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// The same clusters as last time: nothing to do.
    Same,
    /// The camera is in no cluster: everything is drawn.
    Outside,
    /// New clusters: ask [`MapVis::resolve`].
    Moved,
}

/// The drawn chunks a sun shades, as a coarse occupancy grid (`ReceiverGrid`): each (y, z) row
/// of cells is a 16-bit mask of its occupied x cells.
struct Grid {
    bounds: Box3,
    cell: [f32; 3],
    rows: [u16; CELLS * CELLS],
}

impl Grid {
    fn new(receivers: &[Box3]) -> Option<Grid> {
        let mut bounds = *receivers.first()?;
        for r in receivers {
            bounds = bounds.merge(r);
        }
        let mut grid = Grid {
            bounds,
            cell: bounds.size.map(|v| (v / CELLS as f32).max(0.001)),
            rows: [0; CELLS * CELLS],
        };
        for r in receivers {
            let (a, b) = (grid.index(r.at, 0), grid.index(r.end(), 1));
            let mask = Self::mask(a[0], b[0]);
            for z in a[2]..b[2] {
                for y in a[1]..b[1] {
                    grid.rows[z * CELLS + y] |= mask;
                }
            }
        }
        Some(grid)
    }

    fn mask(from: usize, to: usize) -> u16 {
        if to <= from {
            return 0;
        }
        (((1u32 << (to - from)) - 1) << from) as u16
    }

    fn index(&self, p: [f32; 3], round_up: i64) -> [usize; 3] {
        std::array::from_fn(|i| {
            let f = (p[i] - self.bounds.at[i]) / self.cell[i];
            (f.floor() as i64)
                .saturating_add(round_up)
                .clamp(0, CELLS as i64 - 1 + round_up) as usize
        })
    }

    fn touches(&self, b: &Box3) -> bool {
        if !b.intersects(&self.bounds.grow(0.001)) {
            return false;
        }
        let (a, e) = (self.index(b.at, 0), self.index(b.end(), 1));
        let mask = Self::mask(a[0], e[0]);
        (a[2]..e[2]).any(|z| (a[1]..e[1]).any(|y| self.rows[z * CELLS + y] & mask != 0))
    }
}

/// The map's arrays as `GSMapBspMesh.vis_bytes` hands them over.
#[derive(Clone, Debug, Default)]
pub struct MapData {
    /// Per plane `nx, ny, nz, d`.
    pub planes: Vec<f32>,
    /// Per node: plane, front child, back child; a child below zero is leaf `-1 - child`.
    pub nodes: Vec<i32>,
    pub leaf_cluster: Vec<i32>,
    pub cluster_area: Vec<i32>,
    /// Per cluster where its run-length coded row starts in `pvs`, below 0 for all visible.
    pub pvs_offsets: Vec<i32>,
    pub pvs: Vec<u8>,
    pub head: i32,
    /// Area portals: key and the two areas each joins.
    pub portals: Vec<[i32; 3]>,
}

struct Item {
    /// Its clusters as a span of `item_clusters`; a cluster below 0 is always drawn.
    from: usize,
    to: usize,
    bounds: Box3,
    state: State,
    want: bool,
}

/// The walk's state: the map, the items it draws and what the last look decided.
#[derive(Default)]
pub struct MapVis {
    data: MapData,
    items: Vec<Item>,
    item_clusters: Vec<i32>,
    closed: HashSet<i32>,
    camera: Vec<i32>,
    found: Vec<i32>,
    bits: Vec<u8>,
    stack: Vec<i32>,
}

impl MapVis {
    /// Holds `data` with no items. False (nothing kept) when an array names something past
    /// another's end, so no walk has to.
    pub fn load(&mut self, data: MapData) -> bool {
        *self = MapVis::default();
        let (planes, nodes) = (data.planes.len() / 4, data.nodes.len() / 3);
        let clusters = data.pvs_offsets.len();
        let child = |c: i32| c < 0 || (c as usize) < nodes;
        let ok = nodes > 0
            && child(data.head)
            && data.cluster_area.len() >= clusters
            && data.leaf_cluster.iter().all(|&c| c < clusters as i32)
            && data.nodes.as_chunks::<3>().0.iter().all(|n| {
                (0..planes as i64).contains(&i64::from(n[0])) && child(n[1]) && child(n[2])
            });
        if ok {
            self.data = data;
        }
        ok
    }

    /// The drawn items: `ends[i]` is where item `i`'s clusters stop in `clusters`. All start shown.
    pub fn set_items(&mut self, ends: &[i32], clusters: &[i32], bounds: &[Box3]) -> bool {
        self.items.clear();
        self.item_clusters.clear();
        let mut from = 0;
        if ends.len() != bounds.len() {
            return false;
        }
        for (&end, &bounds) in ends.iter().zip(bounds) {
            let to = usize::try_from(end).unwrap_or(0);
            if to < from || to > clusters.len() {
                self.items.clear();
                return false;
            }
            self.items.push(Item {
                from,
                to,
                bounds,
                state: State::Shown,
                want: true,
            });
            from = to;
        }
        self.item_clusters.extend_from_slice(clusters);
        true
    }

    pub fn set_portal_open(&mut self, key: i32, open: bool) {
        if open {
            self.closed.remove(&key);
        } else {
            self.closed.insert(key);
        }
    }

    /// Every item is drawn again and the camera is nowhere.
    pub fn show_all(&mut self) {
        for item in &mut self.items {
            item.state = State::Shown;
        }
        self.camera.clear();
    }

    pub fn camera_clusters(&self) -> &[i32] {
        &self.camera
    }

    /// Whether cluster `c` is drawn from the last look.
    pub fn sees(&self, c: i32) -> bool {
        bit(&self.bits, c)
    }

    /// Every cluster whose leaves `b` touches, ascending.
    pub fn clusters_in_box(&mut self, b: Box3) -> &[i32] {
        let h: [f64; 3] = std::array::from_fn(|i| f64::from(b.size[i] * 0.5));
        let c: [f64; 3] = std::array::from_fn(|i| f64::from(b.at[i] + b.size[i] * 0.5));
        self.found.clear();
        self.stack.clear();
        if self.data.nodes.is_empty() {
            return &self.found;
        }
        self.stack.push(self.data.head);
        while let Some(node) = self.stack.pop() {
            if node < 0 {
                match self.data.leaf_cluster.get((-1 - i64::from(node)) as usize) {
                    Some(&cluster) if cluster >= 0 => self.found.push(cluster),
                    _ => {}
                }
                continue;
            }
            let n = &self.data.nodes[node as usize * 3..][..3];
            let p = &self.data.planes[n[0] as usize * 4..][..4];
            let [nx, ny, nz, pd] = [p[0], p[1], p[2], p[3]].map(f64::from);
            let d = nx * c[0] + ny * c[1] + nz * c[2] - pd;
            let r = nx.abs() * h[0] + ny.abs() * h[1] + nz.abs() * h[2];
            if d > -r {
                self.stack.push(n[1]);
            }
            if d < r {
                self.stack.push(n[2]);
            }
        }
        self.found.sort_unstable();
        self.found.dedup();
        &self.found
    }

    /// Looks from `local` with `margin` metres round it; `force` answers [`Look::Moved`] for the
    /// same clusters too (a portal turned).
    pub fn look(&mut self, local: [f32; 3], margin: f32, force: bool) -> Look {
        self.clusters_in_box(Box3 {
            at: local.map(|v| v - margin),
            size: [margin * 2.0; 3],
        });
        if self.found == self.camera && !force {
            return Look::Same;
        }
        std::mem::swap(&mut self.found, &mut self.camera);
        if self.camera.is_empty() {
            return Look::Outside;
        }
        self.bits.clear();
        self.bits.resize(self.data.pvs_offsets.len().div_ceil(8), 0);
        for i in 0..self.camera.len() {
            or_row(&self.data, &mut self.bits, self.camera[i]);
        }
        self.mask_areas();
        for item in &mut self.items {
            item.want = self.item_clusters[item.from..item.to]
                .iter()
                .any(|&c| c < 0 || bit(&self.bits, c));
        }
        Look::Moved
    }

    /// Clears the clusters of areas the camera cannot reach through an open portal.
    fn mask_areas(&mut self) {
        if self.data.portals.is_empty() || self.closed.is_empty() {
            return;
        }
        let area = &self.data.cluster_area;
        let mut todo: Vec<i32> = self.camera.iter().map(|&c| area[c as usize]).collect();
        let mut reach: HashSet<i32> = todo.iter().copied().collect();
        while let Some(a) = todo.pop() {
            for &[key, p, q] in &self.data.portals {
                let other = if p == a {
                    q
                } else if q == a {
                    p
                } else {
                    -1
                };
                if other >= 0 && !self.closed.contains(&key) && reach.insert(other) {
                    todo.push(other);
                }
            }
        }
        for (c, a) in area.iter().enumerate().take(self.data.pvs_offsets.len()) {
            if !reach.contains(a) {
                self.bits[c >> 3] &= !(1 << (c & 7));
            }
        }
    }

    /// Decides every item after a [`Look::Moved`] and calls `changed` with each whose state is new.
    pub fn resolve(
        &mut self,
        shadows: Shadows,
        lights: &[Light],
        mut changed: impl FnMut(usize, State),
    ) {
        let reaching = if shadows == Shadows::Reaching {
            self.reaching(lights)
        } else {
            Vec::new()
        };
        for (i, item) in self.items.iter_mut().enumerate() {
            let state = if item.want {
                State::Shown
            } else if shadows == Shadows::All
                || reaching
                    .iter()
                    .any(|(l, grid)| reached(&item.bounds, l, grid.as_ref()))
            {
                State::Casting
            } else {
                State::Hidden
            };
            if state != item.state {
                item.state = state;
                changed(i, state);
            }
        }
    }

    /// The lights whose reach touches a wanted item, a sun with the grid of those it touches.
    fn reaching(&self, lights: &[Light]) -> Vec<(Light, Option<Grid>)> {
        let drawn = self.items.iter().filter(|i| i.want).map(|i| i.bounds);
        let mut out = Vec::new();
        for light in lights {
            let mut touched = drawn
                .clone()
                .filter(|b| b.distance(light.at) <= light.reach);
            if light.sun.is_some() {
                let receivers: Vec<Box3> = touched.collect();
                if let Some(grid) = Grid::new(&receivers) {
                    out.push((*light, Some(grid)));
                }
            } else if touched.next().is_some() {
                out.push((*light, None));
            }
        }
        out
    }
}

/// Whether the shadow of `b` under `light` can land on something drawn.
fn reached(b: &Box3, light: &Light, grid: Option<&Grid>) -> bool {
    match (light.sun, grid) {
        (Some(dir), Some(grid)) => {
            let far = Box3 {
                at: std::array::from_fn(|i| b.at[i] + dir[i] * SUN_SWEEP),
                size: b.size,
            };
            grid.touches(&b.merge(&far))
        }
        _ => b.distance(light.at) <= light.reach,
    }
}

fn bit(bits: &[u8], c: i32) -> bool {
    usize::try_from(c)
        .ok()
        .and_then(|c| bits.get(c >> 3).map(|b| b & (1 << (c & 7)) != 0))
        .unwrap_or(false)
}

/// ORs cluster `c`'s run-length coded row (a 0 byte, then how many bytes it stands for) into `bits`.
fn or_row(data: &MapData, bits: &mut [u8], c: i32) {
    let Some(mut at) = usize::try_from(data.pvs_offsets[c as usize])
        .ok()
        .filter(|&at| at < data.pvs.len())
    else {
        bits.fill(255);
        return;
    };
    let mut o = 0;
    while o < bits.len() && at < data.pvs.len() {
        let b = data.pvs[at];
        if b != 0 {
            bits[o] |= b;
            o += 1;
            at += 1;
        } else {
            o += data.pvs.get(at + 1).map_or(bits.len(), |&n| usize::from(n));
            at += 2;
        }
    }
}
