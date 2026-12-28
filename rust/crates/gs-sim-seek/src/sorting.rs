//! `Array.sort_custom`'s order for indices: the engine's introsort (`SortArray`), step for step.
//! It is not a stable sort, so equal scores land where its own moves leave them and any other
//! sort would pick another place.

/// Below this many entries the engine leaves the rest to its insertion sort.
const THRESHOLD: usize = 16;

struct Sorter<'a> {
    v: &'a mut [usize],
    less: &'a mut dyn FnMut(usize, usize) -> bool,
}

/// Sorts `v` as `Array.sort_custom(less)` does.
pub fn sort_as_engine(v: &mut [usize], less: &mut dyn FnMut(usize, usize) -> bool) {
    let n = v.len();
    if n == 0 {
        return;
    }
    let mut s = Sorter { v, less };
    s.introsort(0, n, n.ilog2() * 2);
    if n > THRESHOLD {
        s.insertion(0, THRESHOLD);
        for i in THRESHOLD..n {
            let x = s.v[i];
            s.unguarded(i, x);
        }
    } else {
        s.insertion(0, n);
    }
}

impl Sorter<'_> {
    fn median(&mut self, a: usize, b: usize, c: usize) -> usize {
        if (self.less)(a, b) {
            if (self.less)(b, c) {
                b
            } else if (self.less)(a, c) {
                c
            } else {
                a
            }
        } else if (self.less)(a, c) {
            a
        } else if (self.less)(b, c) {
            c
        } else {
            b
        }
    }

    fn introsort(&mut self, first: usize, mut last: usize, mut depth: u32) {
        while last - first > THRESHOLD {
            if depth == 0 {
                self.heap_sort(first, last);
                return;
            }
            depth -= 1;
            let (a, b, c) = (
                self.v[first],
                self.v[first + (last - first) / 2],
                self.v[last - 1],
            );
            let pivot = self.median(a, b, c);
            let cut = self.partition(first, last, pivot);
            self.introsort(cut, last, depth);
            last = cut;
        }
    }

    fn partition(&mut self, mut first: usize, mut last: usize, pivot: usize) -> usize {
        loop {
            while (self.less)(self.v[first], pivot) {
                first += 1;
            }
            last -= 1;
            while (self.less)(pivot, self.v[last]) {
                last -= 1;
            }
            if first >= last {
                return first;
            }
            self.v.swap(first, last);
            first += 1;
        }
    }

    fn heap_sort(&mut self, first: usize, last: usize) {
        let len = last - first;
        if len < 2 {
            return;
        }
        for parent in (0..=(len - 2) / 2).rev() {
            let x = self.v[first + parent];
            self.adjust(first, parent, len, x);
        }
        for end in (1..len).rev() {
            let x = self.v[first + end];
            self.v[first + end] = self.v[first];
            self.adjust(first, 0, end, x);
        }
    }

    fn adjust(&mut self, first: usize, mut hole: usize, len: usize, x: usize) {
        let top = hole;
        let mut second = 2 * hole + 2;
        while second < len {
            if (self.less)(self.v[first + second], self.v[first + second - 1]) {
                second -= 1;
            }
            self.v[first + hole] = self.v[first + second];
            hole = second;
            second = 2 * (second + 1);
        }
        if second == len {
            self.v[first + hole] = self.v[first + second - 1];
            hole = second - 1;
        }
        while hole > top {
            let parent = (hole - 1) / 2;
            if !(self.less)(self.v[first + parent], x) {
                break;
            }
            self.v[first + hole] = self.v[first + parent];
            hole = parent;
        }
        self.v[first + hole] = x;
    }

    fn insertion(&mut self, first: usize, last: usize) {
        for i in first + 1..last {
            let x = self.v[i];
            if (self.less)(x, self.v[first]) {
                self.v.copy_within(first..i, first + 1);
                self.v[first] = x;
            } else {
                self.unguarded(i, x);
            }
        }
    }

    fn unguarded(&mut self, mut at: usize, x: usize) {
        while at > 0 && (self.less)(x, self.v[at - 1]) {
            self.v[at] = self.v[at - 1];
            at -= 1;
        }
        self.v[at] = x;
    }
}

#[cfg(test)]
mod tests {
    use super::sort_as_engine;

    #[test]
    fn long_lists_come_out_in_order() {
        let keys: Vec<i64> = (0..400).map(|i| (i * 7919) % 311).collect();
        let mut v: Vec<usize> = (0..keys.len()).collect();
        sort_as_engine(&mut v, &mut |a, b| keys[a] > keys[b]);
        assert!(v.windows(2).all(|w| keys[w[0]] >= keys[w[1]]));
    }
}
