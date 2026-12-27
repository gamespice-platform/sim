//! Whole-graph passes over a navigation edge list: the adjacency in edge order, the strongly connected pieces and
//! which leads to which, the two-way pieces. Each answers as the GameSpice NPC script it replaces, number for number.

/// A directed adjacency: point `i`'s targets are `targets[starts[i]..starts[i + 1]]`, in the order they were added.
pub struct Adjacency {
    pub starts: Vec<u32>,
    pub targets: Vec<u32>,
}

impl Adjacency {
    pub fn of(&self, i: usize) -> &[u32] {
        &self.targets[self.starts[i] as usize..self.starts[i + 1] as usize]
    }

    pub fn len(&self) -> usize {
        self.starts.len() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn pairs(flat: &[i32], count: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
    flat.as_chunks::<2>().0.iter().filter_map(move |&[a, b]| {
        let (a, b) = (usize::try_from(a).ok()?, usize::try_from(b).ok()?);
        (a < count && b < count).then_some((a, b))
    })
}

/// The undirected edge list `edges` (flat pairs) as each point's neighbours, both ways, in edge order.
pub fn adjacency(count: usize, edges: &[i32]) -> Adjacency {
    let mut starts = vec![0u32; count + 1];
    for (a, b) in pairs(edges, count) {
        starts[a + 1] += 1;
        starts[b + 1] += 1;
    }
    for i in 0..count {
        starts[i + 1] += starts[i];
    }
    let mut at = starts.clone();
    let mut targets = vec![0u32; starts[count] as usize];
    for (a, b) in pairs(edges, count) {
        targets[at[a] as usize] = b as u32;
        at[a] += 1;
        targets[at[b] as usize] = a as u32;
        at[b] += 1;
    }
    Adjacency { starts, targets }
}

/// The adjacency a walker has: `base` without the edges that rise more than `max_rise` (`f64::INFINITY` cuts none),
/// then each one-way link of `links` (flat from/to pairs, in order) a point does not already lead to.
pub fn walkable(base: &Adjacency, height: &[f32], max_rise: f64, links: &[i32]) -> Adjacency {
    let count = base.len();
    let mut extra: Vec<(usize, usize)> = pairs(links, count).collect();
    // Stable: a point's links keep the order given.
    extra.sort_by_key(|&(from, _)| from);
    let mut next = 0;
    let mut starts = Vec::with_capacity(count + 1);
    let mut targets: Vec<u32> = Vec::with_capacity(base.targets.len() + extra.len());
    starts.push(0u32);
    for i in 0..count {
        let first = targets.len();
        let here = f64::from(height[i]);
        targets.extend(
            base.of(i)
                .iter()
                .filter(|&&to| f64::from(height[to as usize]) - here <= max_rise),
        );
        while next < extra.len() && extra[next].0 == i {
            let to = extra[next].1 as u32;
            if !targets[first..].contains(&to) {
                targets.push(to);
            }
            next += 1;
        }
        starts.push(targets.len() as u32);
    }
    Adjacency { starts, targets }
}

/// Each point's strongly connected piece (Tarjan's, walked without recursion) and how many there are. A piece is
/// numbered only after every piece it leads to.
pub fn strong_pieces(edges: &Adjacency) -> (Vec<i32>, usize) {
    const UNSEEN: u32 = u32::MAX;
    let count = edges.len();
    let mut order = vec![UNSEEN; count];
    let mut lowest = vec![0u32; count];
    let mut open = vec![false; count];
    let mut component = vec![-1i32; count];
    let mut trail: Vec<u32> = Vec::new();
    let mut walk: Vec<(u32, u32)> = Vec::new();
    let mut stamp = 0u32;
    let mut pieces = 0usize;
    for root in 0..count {
        if order[root] != UNSEEN {
            continue;
        }
        let mut enter = Some(root);
        loop {
            if let Some(i) = enter.take() {
                order[i] = stamp;
                lowest[i] = stamp;
                stamp += 1;
                trail.push(i as u32);
                open[i] = true;
                walk.push((i as u32, 0));
            }
            let Some(top) = walk.last_mut() else {
                break;
            };
            let at = top.0 as usize;
            if let Some(&next) = edges.of(at).get(top.1 as usize) {
                top.1 += 1;
                let next = next as usize;
                if order[next] == UNSEEN {
                    enter = Some(next);
                } else if open[next] {
                    lowest[at] = lowest[at].min(order[next]);
                }
                continue;
            }
            walk.pop();
            if let Some(&(parent, _)) = walk.last() {
                let parent = parent as usize;
                lowest[parent] = lowest[parent].min(lowest[at]);
            }
            if lowest[at] != order[at] {
                continue;
            }
            while let Some(member) = trail.pop() {
                let member = member as usize;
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

/// Which piece leads to which, as `words` 64-bit words of bits a piece; empty (and 0 words) when no edge leaves
/// any piece.
pub fn reach(edges: &Adjacency, component: &[i32], pieces: usize) -> (Vec<i64>, usize) {
    let mut leads: Vec<(u32, u32)> = Vec::new();
    for i in 0..edges.len() {
        let here = component[i];
        for &next in edges.of(i) {
            let there = component[next as usize];
            if there != here {
                leads.push((here as u32, there as u32));
            }
        }
    }
    if pieces < 2 || leads.is_empty() {
        return (Vec::new(), 0);
    }
    leads.sort_unstable();
    leads.dedup();
    let words = pieces.div_ceil(64);
    let mut table = vec![0i64; pieces * words];
    let mut next = 0;
    // Every piece led to has a lower number, so its row is already whole.
    for piece in 0..pieces {
        let row = piece * words;
        table[row + (piece >> 6)] |= 1i64 << (piece & 63);
        while next < leads.len() && leads[next].0 as usize == piece {
            let other = leads[next].1 as usize * words;
            for w in 0..words {
                table[row + w] |= table[other + w];
            }
            next += 1;
        }
    }
    (table, words)
}

/// Each enabled point's piece by union-find over the connections read both ways, the least index of a piece naming
/// it; -1 a disabled point.
pub fn joined_pieces(edges: &Adjacency, enabled: &[bool]) -> Vec<i32> {
    fn find(root: &mut [i32], mut i: usize) -> usize {
        while root[i] as usize != i {
            root[i] = root[root[i] as usize];
            i = root[i] as usize;
        }
        i
    }
    let count = edges.len();
    let mut root: Vec<i32> = (0..count)
        .map(|i| if enabled[i] { i as i32 } else { -1 })
        .collect();
    for i in 0..count {
        if root[i] < 0 {
            continue;
        }
        for &next in edges.of(i) {
            if root[next as usize] < 0 {
                continue;
            }
            let a = find(&mut root, i);
            let b = find(&mut root, next as usize);
            if a != b {
                root[a.max(b)] = a.min(b) as i32;
            }
        }
    }
    for i in 0..count {
        if root[i] >= 0 {
            root[i] = root[root[i] as usize];
        }
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_makes_two_pieces_one_leading_to_the_other() {
        // 0 - 1 level, 2 two metres under 1.
        let base = adjacency(3, &[0, 1, 1, 2]);
        assert_eq!(base.of(1), &[0, 2]);
        let walk = walkable(&base, &[2.0, 2.0, 0.0], 1.2, &[]);
        assert_eq!(walk.of(2), &[] as &[u32]);
        let (component, pieces) = strong_pieces(&walk);
        assert_eq!((component.clone(), pieces), (vec![1, 1, 0], 2));
        assert_eq!(reach(&walk, &component, pieces), (vec![1, 3], 1));
    }

    #[test]
    fn links_join_and_disabled_points_have_no_piece() {
        let walk = walkable(
            &adjacency(4, &[0, 1]),
            &[0.0; 4],
            f64::INFINITY,
            &[2, 0, 2, 0],
        );
        assert_eq!(walk.of(2), &[0]);
        assert_eq!(
            joined_pieces(&walk, &[true, true, true, false]),
            vec![0, 0, 0, -1]
        );
    }
}
