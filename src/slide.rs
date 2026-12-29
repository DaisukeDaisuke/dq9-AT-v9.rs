//! Persistent, branch-correlated AT support. Vertex identity is independent
//! of its end mask: different histories may reconverge at exactly the same A.
use super::*;
use field::*;
use inverse::{Proof, Query};
pub type Id = usize;
pub type Rows = Map<Field, Id>;
#[derive(Clone)]
pub struct Birth {
    pub actor: Monster,
    pub offset: usize,
    pub node_id: usize,
}
#[derive(Clone)]
pub struct Edge {
    pub parent: Id,
    pub mask: Bits,
    pub width: usize,
    pub birth: Option<Birth>,
    pub despawns: Vec<Value>,
}
impl Edge {
    pub fn plain(parent: Id, mask: Bits, width: usize) -> Self {
        Self {
            parent,
            mask,
            width,
            birth: None,
            despawns: vec![],
        }
    }
}
pub struct Support {
    pub bits: Bits,
    pub edges: Vec<Edge>,
    pub boundary: Option<Field>,
    pub source: Option<(&'static str, usize)>,
}
#[derive(Default)]
pub struct Graph(pub Vec<Support>, pub(crate) bits::Pool);
impl std::ops::Index<Id> for Graph {
    type Output = Support;
    fn index(&self, i: Id) -> &Support {
        &self.0[i]
    }
}
// A single species guard can reach thousands of old nodes. Store the
// full-width mask once, not once per incoming edge in a long recording.
type Memo = Map<(Time, Bits), Map<Id, Id>>;
impl Graph {
    pub fn root(&mut self, bits: Bits) -> Id {
        let id = self.0.len();
        self.0.push(Support {
            bits,
            edges: vec![],
            boundary: None,
            source: None,
        });
        id
    }
    pub fn merge(&mut self, mut edges: Vec<Edge>, boundary: Option<Field>) -> Id {
        if boundary.is_none() && edges.len() == 1 {
            let e = &edges[0];
            if e.width == 0 && e.despawns.is_empty() && e.mask == self[e.parent].bits {
                return e.parent;
            }
        }
        for edge in &mut edges {
            self.1.share(&mut edge.mask)
        }
        let mut bits = union(edges.iter().map(|e| e.mask.clone()));
        self.1.share(&mut bits);
        let id = self.0.len();
        self.0.push(Support {
            bits,
            edges,
            boundary,
            source: None,
        });
        id
    }
    pub fn transfer_origin(&mut self, parent: Id, name: &'static str, lane: usize) -> Id {
        let id = self.0.len();
        let bits = self[parent].bits.clone();
        self.0.push(Support {
            edges: vec![Edge::plain(parent, bits.clone(), 0)],
            bits,
            boundary: None,
            source: Some((name, lane)),
        });
        id
    }
    // Postorder, not recursive: a video may contain thousands of active cuts.
    fn constrain(&mut self, root: Id, born: Time, guard: &Bits, memo: &mut Memo) -> Id {
        let memo = memo.entry((born, guard.clone())).or_default();
        let mut stack = vec![(root, false)];
        while let Some((id, ready)) = stack.pop() {
            if memo.contains_key(&id) {
                continue;
            }
            if !ready {
                stack.push((id, true));
                for e in &self[id].edges {
                    if !e.birth.as_ref().is_some_and(|b| b.actor.born == born) {
                        stack.push((e.parent, false))
                    }
                }
                continue;
            }
            let mut kept = vec![];
            let mut same = !self[id].edges.is_empty();
            for e in &self[id].edges {
                let mut x = e.clone();
                if let Some(b) = e.birth.as_ref().filter(|b| b.actor.born == born) {
                    x.mask &= guard << (e.width - b.offset)
                } else {
                    x.parent = memo[&e.parent];
                    x.mask &= &self[x.parent].bits << e.width
                }
                same &= x.parent == e.parent && x.mask == e.mask && !x.mask.is_zero();
                if !x.mask.is_zero() {
                    kept.push(x)
                }
            }
            let next = if same {
                id
            } else {
                self.merge(kept, self[id].boundary.clone())
            };
            memo.insert(id, next);
        }
        memo[&root]
    }
    pub fn bits(&self, rows: &Rows) -> Bits {
        union(rows.values().map(|&i| self[i].bits.clone()))
    }
    // Reverse the old and new constraints at the *same* cut before growing any
    // physical support. Tracks that cannot have been born in the suffix are old.
    fn anchors(
        &mut self,
        m: &Model,
        parents: &Rows,
        q: &Query,
        memo: &mut Memo,
        boundary_needed: bool,
    ) -> Result<Map<(Field, usize), Id>> {
        let mut incoming = Map::<_, Vec<Edge>>::new();
        for (&need, mask) in &q.left {
            for (f, &id) in parents {
                if (&self[id].bits & &**mask).is_zero() {
                    continue;
                }
                let mut pending = vec![(f.clone(), id, Set::new(), f.scales.clone())];
                for (j, s) in q.sights.iter().enumerate() {
                    if need & (1 << j) != 0 {
                        if f.retired.contains(&s.track)
                            || f.actors.iter().any(|a| a.tracks.contains(&s.track))
                        {
                            pending.clear();
                            break;
                        }
                        continue;
                    }
                    let mut next = vec![];
                    if f.retired.contains(&s.track) {
                        pending.clear();
                        break;
                    }
                    for (bound, node, used, scales) in pending {
                        for (k, a) in bound.actors.iter().enumerate() {
                            if used.contains(&k)
                                || a.born > s.first
                                || s.species != 0 && a.seen != 0 && s.species != a.seen
                                || !s.covers(a.pos, q.xyz, q.reach)
                                || bound
                                    .actors
                                    .iter()
                                    .enumerate()
                                    .any(|(i, x)| i != k && x.tracks.contains(&s.track))
                            {
                                continue;
                            }
                            let mut domain = scales.clone();
                            let end = f.ms + q.duration;
                            if (a.state == 0 && end - a.since <= 3000
                                || a.state == 1 && end - a.awake < 2000 && end - a.since <= 4000)
                                && !domain.intersect(sub(a.pos, q.xyz), s.span)
                            {
                                continue;
                            }
                            let mut n = node;
                            if s.species != 0 && a.seen == 0 {
                                let Some(guard) = m.species.get(&(a.group, s.species)) else {
                                    continue;
                                };
                                n = self.constrain(node, a.born, guard, memo);
                                if (&self[n].bits & &**mask).is_zero() {
                                    continue;
                                }
                            }
                            let mut child = bound.clone();
                            let actor = &mut child.actors[k];
                            if s.species != 0 {
                                actor.seen = s.species
                            }
                            if !actor.tracks.contains(&s.track) {
                                actor.tracks.push(s.track)
                            }
                            let mut taken = used.clone();
                            taken.insert(k);
                            next.push((child, n, taken, domain))
                        }
                    }
                    pending = next
                }
                for (bound, n, _, _) in pending {
                    let b = &self[n].bits & &**mask;
                    let boundary = if boundary_needed {
                        self.merge(vec![Edge::plain(n, b.clone(), 0)], Some(f.clone()))
                    } else {
                        n
                    };
                    incoming
                        .entry((bound, need))
                        .or_default()
                        .push(Edge::plain(boundary, b, 0));
                    ensure!(incoming.len() <= m.budget, "branch_budget")
                }
            }
        }
        Ok(incoming
            .into_iter()
            .map(|(k, e)| (k, self.merge(e, None)))
            .collect())
    }
    // Registration, the one shared pickup sweep, then slots in order. A hidden
    // behaviour read narrows its own parent DAG, not merely the current bits.
    fn transitions(
        &mut self,
        m: &Model,
        f: &Field,
        node: Id,
        t: &Tick,
        proof: Proof,
        memo: &mut Memo,
    ) -> Result<Vec<(Field, Edge)>> {
        let mut g = f.clone();
        g.clock += t.delta();
        let birth = proof.site.map(|site| Birth {
            actor: m.register(&mut g, t, site.held, site.group, site.pos, proof.sight),
            node_id: m.z.nodes[site.held].id,
            offset: proof.width,
        });
        g.ms += t.elapsed();
        let mut output = vec![];
        for &d in &t.pickup {
            let mut pending = vec![(
                g.clone(),
                Edge {
                    parent: node,
                    mask: m.tape.shift(&proof.mask, d)?,
                    width: proof.width + d,
                    birth: birth.clone(),
                    despawns: vec![],
                },
            )];
            if t.move_ {
                for original in &g.actors {
                    let mut next = vec![];
                    for (w, e) in pending {
                        let mut options = vec![];
                        if let Some(moves) = m.movement(original.clone(), &w, t, &e.mask)? {
                            options.push((e.parent, moves))
                        } else {
                            let group = m.z.groups.iter().find(|g| g.id == original.group).unwrap();
                            let mut classes = Map::<_, (usize, Bits)>::new();
                            for &(sp, weight) in &group.entries {
                                if weight != 0 {
                                    classes
                                        .entry(m.rules.get(&sp))
                                        .or_insert((sp, Bits::ZERO))
                                        .1 |= &m.species[&(group.id, sp)]
                                }
                            }
                            for (_, (sp, guard)) in classes {
                                let valid = self.constrain(e.parent, original.born, &guard, memo);
                                let allowed = &e.mask & (&self[valid].bits << e.width);
                                if allowed.is_zero() {
                                    continue;
                                }
                                let mut local = original.clone();
                                local.seen = sp;
                                let mut moves = m
                                    .movement(local, &w, t, &allowed)?
                                    .ok_or("missing_behaviour")?;
                                for (a, _, _) in &mut moves {
                                    a.seen = 0
                                }
                                options.push((valid, moves))
                            }
                        }
                        for (parent, moves) in options {
                            for (actor, cost, bits) in moves {
                                let mut state = w.clone();
                                let mut edge = e.clone();
                                edge.mask = bits;
                                edge.width += cost;
                                edge.parent = parent;
                                let i = state
                                    .actors
                                    .iter()
                                    .position(|a| a.slot == actor.slot)
                                    .unwrap();
                                let fade = matches!(actor.state, 7 | 11) && actor.alpha == 0;
                                if fade || t.outside(actor.pos, actor.state) {
                                    state.actors.remove(i);
                                    state.retired.extend(&actor.tracks);
                                    edge.despawns.push(json!({"pts":t.pts,"born":actor.born,"slot":actor.slot,"reason":if fade{"fade"}else{"distance"},"xyz":actor.pos,"held_id":m.z.nodes[actor.held].id}))
                                } else {
                                    state.actors[i] = actor
                                }
                                next.push((state, edge))
                            }
                        }
                    }
                    ensure!(next.len() <= m.budget, "branch_budget");
                    pending = next
                }
            }
            for (state, mut e) in pending {
                e.mask &= proof.after;
                if !e.mask.is_zero() {
                    output.push((state, e))
                }
            }
        }
        Ok(output)
    }
    pub fn join(
        &mut self,
        m: &Model,
        parents: &Rows,
        ticks: &[Tick],
        xyz: Point,
        sights: &[Sight],
    ) -> Result<Rows> {
        self.join_at(m, parents, ticks, xyz, sights, true)
    }
    // A forecast already includes the update and its left boundary. Bind
    // the full simultaneous observation without adding a second cut.
    pub fn bind_forecast(
        &mut self,
        m: &Model,
        parents: &Rows,
        xyz: Point,
        sights: &[Sight],
    ) -> Result<Rows> {
        self.join_at(m, parents, &[], xyz, sights, false)
    }
    fn join_at(
        &mut self,
        m: &Model,
        parents: &Rows,
        ticks: &[Tick],
        xyz: Point,
        sights: &[Sight],
        boundary: bool,
    ) -> Result<Rows> {
        for t in ticks {
            t.validate(m.z)?
        }
        ensure!(sights.len() <= 12, "observation_budget");
        let query = Query::new(
            m,
            parents.iter().map(|(f, &n)| (f, self[n].bits.bits() - 1)),
            ticks,
            xyz,
            sights,
        )?;
        let mut memo = Map::new();
        let mut rows = self.anchors(m, parents, &query, &mut memo, boundary)?;
        for (i, t) in ticks.iter().enumerate() {
            let mut incoming = Map::<_, Vec<Edge>>::new();
            for ((f, need), node) in rows {
                if let Some(idle) = quiet(&f, t) {
                    incoming.entry((idle, need)).or_default().push(Edge::plain(
                        node,
                        self[node].bits.clone(),
                        0,
                    ));
                    continue;
                }
                let proofs = if need == 0 {
                    let mut ps = vec![];
                    for r in m.trials(t, f.clock + t.delta(), &f.actors) {
                        let mask = m.tape.shift(&self[node].bits, r.width)? & r.guard;
                        if !mask.is_zero() {
                            ps.push(Proof {
                                width: r.width,
                                site: r.site,
                                mask,
                                sight: None,
                                rest: 0,
                                after: &m.tape.all,
                            })
                        }
                    }
                    ps
                } else {
                    query.prove(m, i, &f, &self[node].bits, t, need)?
                };
                for proof in proofs {
                    let rest = proof.rest;
                    for (child, edge) in self.transitions(m, &f, node, t, proof, &mut memo)? {
                        incoming.entry((child, rest)).or_default().push(edge)
                    }
                }
                ensure!(incoming.len() <= m.budget, "branch_budget")
            }
            rows = incoming
                .into_iter()
                .map(|(k, e)| (k, self.merge(e, None)))
                .collect();
            self.1.check(m.tape.cap())?;
            if rows.is_empty() {
                return Ok(Rows::new());
            }
        }
        let mut end = Map::<_, Vec<Edge>>::new();
        for ((mut f, need), n) in rows {
            if need == 0
                && sights.iter().all(|s| {
                    f.actors
                        .iter()
                        .find(|a| a.tracks.contains(&s.track))
                        .is_some_and(|a| {
                            !f.retired.contains(&s.track)
                                && s.covers(a.pos, xyz, 0)
                                && f.scales.intersect(sub(a.pos, xyz), s.span)
                        })
                })
            {
                end.entry(f)
                    .or_default()
                    .push(Edge::plain(n, self[n].bits.clone(), 0))
            }
        }
        Ok(end
            .into_iter()
            .map(|(k, e)| (k, self.merge(e, None)))
            .collect())
    }
}
fn quiet(f: &Field, t: &Tick) -> Option<Field> {
    let clock = f.clock + t.delta();
    if t.generate && clock >= 1000 || t.pickup != [0] || !t.pose.party.is_empty() {
        return None;
    }
    let ms = f.ms + t.elapsed();
    if t.move_ {
        for a in &f.actors {
            match a.state {
                0 if ms - a.since <= 1000 => {}
                1 if a.prohibited
                    || ms - a.since <= 4000
                        && (ms - a.awake < 2000 || length(sub(t.pose.xyz, a.pos)) > 15 * Q / 2) => {
                }
                _ => return None,
            }
            if t.outside(a.pos, a.state) {
                return None;
            }
        }
    }
    Some(Field {
        ms,
        clock,
        ..f.clone()
    })
}
