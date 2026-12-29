//! Read-only projections of the persistent DAG (field_slide.py).
use super::*;
use slide::*;
impl Graph {
    pub fn prior(&self, rows: &Rows, entry: bool) -> Bits {
        let mut out = Bits::ZERO;
        let mut visited = Map::<Id, Bits>::new();
        let mut todo: Vec<_> = rows.values().map(|&n| (n, self[n].bits.clone())).collect();
        while let Some((n, b)) = todo.pop() {
            let seen = visited.entry(n).or_default();
            let b = b.minus(seen);
            if b.is_zero() {
                continue;
            }
            *seen |= &b;
            if self[n].edges.is_empty() || (!entry && self[n].boundary.is_some()) {
                out |= b;
                continue;
            }
            for e in &self[n].edges {
                todo.push((e.parent, (&b & &e.mask) >> e.width))
            }
        }
        out
    }
    // Joint ages, including an optional entry age. Do not combine separate
    // per-actor marginals: two incoming edges may support the same end bit.
    pub fn offsets(&self, id: Id, births: &[Time], entry: bool) -> Map<Vec<usize>, Bits> {
        let mut wanted: Vec<_> = births.iter().copied().map(Some).collect();
        if entry {
            wanted.insert(0, None)
        }
        let root = (id, wanted);
        let mut memo = Map::new();
        let mut todo = vec![(root.clone(), false)];
        while let Some(((n, ws), ready)) = todo.pop() {
            let key = (n, ws.clone());
            if memo.contains_key(&key) {
                continue;
            }
            let mut out = Map::<Vec<usize>, Bits>::new();
            if ws.is_empty() {
                out.insert(vec![], self[n].bits.clone());
            } else if self[n].edges.is_empty() && ws == [None] {
                out.insert(vec![0], self[n].bits.clone());
            } else {
                if !ready {
                    todo.push((key.clone(), true))
                }
                for e in &self[n].edges {
                    let is_birth = |b: &Option<Time>| {
                        e.birth.as_ref().is_some_and(|x| Some(x.actor.born) == *b)
                    };
                    let dep = (
                        e.parent,
                        ws.iter()
                            .copied()
                            .filter(|w| !is_birth(w))
                            .collect::<Vec<_>>(),
                    );
                    if !ready {
                        todo.push((dep, false));
                        continue;
                    }
                    let prev: &Map<Vec<usize>, Bits> = &memo[&dep];
                    for (offsets, bits) in prev {
                        let mask = (bits << e.width) & &e.mask;
                        if mask.is_zero() {
                            continue;
                        }
                        let mut it = offsets.iter();
                        let ages = ws
                            .iter()
                            .map(|b| {
                                if is_birth(b) {
                                    e.width - e.birth.as_ref().unwrap().offset
                                } else {
                                    it.next().unwrap() + e.width
                                }
                            })
                            .collect();
                        *out.entry(ages).or_default() |= mask
                    }
                }
                if !ready {
                    continue;
                }
            }
            memo.insert(key, out);
        }
        memo.remove(&root).unwrap()
    }
    pub fn cut_widths(&self, rows: &Rows) -> Result<Map<(usize, usize), Bits>> {
        let mut result = Map::<_, Bits>::new();
        let mut seen = Map::<_, Bits>::new();
        let mut todo: Vec<_> = rows
            .values()
            .map(|&n| (n, 0usize, self[n].bits.clone()))
            .collect();
        while let Some((n, d, b)) = todo.pop() {
            let old = seen.entry((n, d)).or_default();
            let b = b.minus(old);
            if b.is_zero() {
                continue;
            }
            *old |= &b;
            if self[n].boundary.is_some() {
                for (y, mask) in self.offsets(n, &[], true) {
                    let valid = &b & mask;
                    if !valid.is_zero() {
                        *result.entry((y[0], d)).or_default() |= valid
                    }
                }
            } else {
                ensure!(!self[n].edges.is_empty(), "missing observation cut");
                for e in &self[n].edges {
                    todo.push((e.parent, d + e.width, (&b & &e.mask) >> e.width))
                }
            }
        }
        Ok(result)
    }
    pub fn witness(&self, mut n: Id, mut current: usize) -> Result<(usize, Vec<(&Birth, usize)>)> {
        let mut births = vec![];
        while !self[n].edges.is_empty() {
            let e = self[n]
                .edges
                .iter()
                .find(|e| e.mask.bit(current))
                .ok_or("missing witness")?;
            current -= e.width;
            if let Some(b) = &e.birth {
                births.push((b, current + b.offset))
            }
            n = e.parent
        }
        births.reverse();
        Ok((current, births))
    }
    // Python naturally releases losing histories. Remap only live graph IDs
    // after publishing a cut; all edges point to smaller IDs.
    pub fn retain<'a>(&mut self, rows: impl Iterator<Item = &'a mut Rows>) {
        self.retain_since(rows, 0)
    }
    // Trial runs share a read-only prefix. Keep its IDs stable so that a
    // failed 10 Hz trial cannot change the entrance used for 30 Hz.
    pub fn retain_since<'a>(&mut self, rows: impl Iterator<Item = &'a mut Rows>, mark: usize) {
        let mut ids: Vec<_> = rows.flat_map(|r| r.values_mut()).collect();
        let mut keep = vec![false; self.0.len()];
        keep[..mark].fill(true);
        for n in &ids {
            keep[**n] = true
        }
        for i in (0..keep.len()).rev() {
            if keep[i] {
                for e in &self[i].edges {
                    keep[e.parent] = true
                }
            }
        }
        let mut remap = vec![0; keep.len()];
        let mut next = 0;
        let mut i = 0;
        self.0.retain_mut(|n| {
            let live = keep[i];
            if live {
                for e in &mut n.edges {
                    e.parent = remap[e.parent]
                }
                remap[i] = next;
                next += 1
            }
            i += 1;
            live
        });
        for n in &mut ids {
            **n = remap[**n]
        }
        self.1.release();
    }
}
impl Bits {
    pub fn compact(&self) -> Value {
        if self.count() <= 32 {
            json!(self.numbers())
        } else {
            Value::Null
        }
    }
}
