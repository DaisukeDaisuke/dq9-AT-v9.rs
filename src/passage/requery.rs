//! validation/prism/requery.py and occupancy_edge.py. A split only schedules
//! an image measurement. Project the jointly supported edges, not a vote.
use super::*;
type Key = (usize, usize, usize); // level, track, axis
type History<'a> = Map<(usize, i64), &'a Spot>;
struct Probe<'a> {
    spot: &'a Spot,
    pass: Bits,
    fail: Bits,
}
struct Split {
    f: i64,
    node: usize,
    held: Bits,
    free: Bits,
}
fn refs<'a>(
    h: &History<'a>,
    track: usize,
    f: i64,
    axis: usize,
    back: bool,
) -> Vec<(i64, &'a Spot)> {
    let mut out = vec![];
    for n in 1..=4 {
        let k = f + if back { -3 * n } else { 3 * n };
        let Some(&s) = h.get(&(track, k)) else { break };
        if if back { s.clear(axis) } else { s.axes[axis] } {
            out.push((k, s))
        }
    }
    out
}
fn tighten(
    state: &Field,
    pose: Point,
    track: usize,
    axis: usize,
    s: &Spot,
    domain: &mut Scales,
) -> Result<bool> {
    let a = state
        .actors
        .iter()
        .find(|a| a.tracks.contains(&track))
        .ok_or("requery_missing_track")?;
    let p = sub(a.pos, pose);
    let [lo, hi] = if axis == 0 {
        interval(s.x as i64 - 128, [10, 23])
    } else {
        interval(s.y as i64 - 98, [6, 17])
    };
    Ok((lo..=hi).contains(&p[axis * 2])
        && (axis == 1 || domain.intersect(p, Some([s.x as i64 - 48, s.x as i64 + 48]))))
}
// One job represents all terminal numbers at a common suffix offset on a
// particular lane and camera domain. The transfer is outside the west sweep.
fn sweep(
    g: &Graph,
    rows: &Lanes,
    depth: usize,
    mut visit: impl FnMut(usize, usize, &Field, &Bits, &Scales) -> Result<()>,
) -> Result<()> {
    let mut jobs = Map::<(usize, Id, usize, Scales), Bits>::new();
    for (&lane, states) in rows {
        for (s, &id) in states {
            let b = &g[id].bits;
            visit(depth, lane, s, b, &s.scales)?;
            *jobs.entry((lane, id, 0, s.scales.clone())).or_default() |= b
        }
    }
    let mut budget = 500_000usize;
    for level in (1..depth).rev() {
        let mut seen = Map::<_, Bits>::new();
        let mut prior = Map::new();
        while let Some((key, mask)) = jobs.pop_last() {
            ensure!(
                jobs.len() + seen.len() + prior.len() < 32768,
                "requery_budget"
            );
            let done = seen.entry(key.clone()).or_default();
            let b = mask.minus(done);
            if b.is_zero() {
                continue;
            }
            *done |= &b;
            budget = budget.checked_sub(1).ok_or("requery_budget")?;
            let (lane, id, age, domain) = key;
            let n = &g[id];
            let dst = if let Some(s) = &n.boundary {
                visit(level, lane, s, &(&b << age), &domain)?;
                &mut prior
            } else {
                &mut jobs
            };
            let mut covered = Bits::ZERO;
            for e in &n.edges {
                let p = ((&b & &e.mask) >> e.width) & &g[e.parent].bits;
                if !p.is_zero() {
                    covered |= &p << e.width;
                    *dst.entry((lane, e.parent, age + e.width, domain.clone()))
                        .or_default() |= p
                }
            }
            ensure!(covered == b, "missing supported cut");
        }
        jobs = prior;
    }
    ensure!(
        union(jobs.into_iter().map(|((_, _, age, _), mask)| mask << age)) == bits(g, rows),
        "requery_lost_terminal"
    );
    Ok(())
}
// Materialize successful suffixes on the same graph. Never prune in place:
// another lane/domain can reach the same node with a different constraint.
fn retain(
    g: &mut Graph,
    rows: &mut Lanes,
    depth: usize,
    visit: impl Fn(usize, usize, &Field, &mut Scales) -> Result<bool>,
) -> Result<()> {
    for (&lane, states) in rows.iter_mut() {
        let mut memo = Map::<(Id, usize, Scales), Option<Id>>::new();
        let mut kept = Rows::new();
        for (s, &n) in states.iter() {
            let mut d = s.scales.clone();
            if !visit(depth, lane, s, &mut d)? {
                continue;
            }
            let start = (n, depth, d);
            let mut stack = vec![(start.clone(), false)];
            while let Some((key, ready)) = stack.pop() {
                if memo.contains_key(&key) {
                    continue;
                }
                ensure!(memo.len() < 500_000, "retained_graph_budget");
                let (id, mut l, mut domain) = key.clone();
                if l == 1 {
                    memo.insert(key, Some(id));
                    continue;
                }
                if let Some(old) = &g[id].boundary {
                    l -= 1;
                    if !visit(l, lane, old, &mut domain)? {
                        memo.insert(key, None);
                        continue;
                    }
                }
                if !ready {
                    stack.push((key, true));
                    for e in &g[id].edges {
                        stack.push(((e.parent, l, domain.clone()), false))
                    }
                    continue;
                }
                let mut same = true;
                let mut edges = vec![];
                for e in &g[id].edges {
                    let Some(p) = memo[&(e.parent, l, domain.clone())] else {
                        same = false;
                        continue;
                    };
                    let mask = &e.mask & (&g[p].bits << e.width);
                    same &= p == e.parent && mask == e.mask;
                    if !mask.is_zero() {
                        edges.push(Edge {
                            parent: p,
                            mask,
                            ..e.clone()
                        })
                    }
                }
                let valid = if edges.is_empty() {
                    None
                } else if same {
                    Some(id)
                } else {
                    Some(g.merge(edges, g[id].boundary.clone()))
                };
                memo.insert(key, valid);
            }
            if let Some(id) = memo[&start] {
                kept.insert(s.clone(), id);
            }
        }
        *states = kept;
    }
    rows.retain(|_, r| !r.is_empty());
    Ok(())
}
fn schedule(
    splits: &[Split],
    probes: &Map<Key, Probe>,
    history: &History,
    cuts: &[(i64, usize)],
) -> Map<Key, (usize, usize)> {
    let mut ranked = vec![];
    for (&key, p) in probes {
        let (l, t, a) = key;
        if refs(history, t, cuts[l - 1].0, a, true).is_empty() {
            continue;
        }
        let inside = p.pass.minus(&p.fail);
        let outside = p.fail.minus(&p.pass);
        if inside.is_zero() || outside.is_zero() {
            continue;
        }
        let mut best = (0, 0);
        for (i, s) in splits.iter().enumerate() {
            let gain = (&inside & &s.held)
                .count()
                .min((&outside & &s.free).count())
                .max(
                    (&inside & &s.free)
                        .count()
                        .min((&outside & &s.held).count()),
                );
            if gain > best.0 {
                best = (gain, i)
            }
        }
        if best.0 > 0 {
            ranked.push((std::cmp::Reverse(best.0), key, best.1))
        }
    }
    ranked.sort();
    let mut used = Set::new();
    let mut out = Map::new();
    for (gain, key, i) in ranked {
        if used.insert((key.1, key.2)) {
            out.insert(key, (i, gain.0));
            if out.len() == 4 {
                break;
            }
        }
    }
    out
}
pub(super) fn refine(
    g: &mut Graph,
    rows: &mut Lanes,
    leg: &Leg,
    lanes: &[Vec<Tick>],
    tracks: &Map<(usize, i64), usize>,
    cuts: &[(i64, usize)],
    z: &Zone,
) -> Result<Value> {
    let mut probes = Map::new();
    let mut history = History::new();
    let mut order = vec![];
    for (j, &(f, _)) in cuts.iter().enumerate() {
        for s in leg.spots.get(&f).into_iter().flatten() {
            let t = tracks[&(s.id, s.segment)];
            history.insert((t, f), s);
            for a in 0..2 {
                if !s.axes[a] {
                    let key = (j + 1, t, a);
                    order.push(key);
                    probes.insert(
                        key,
                        Probe {
                            spot: s,
                            pass: Bits::ZERO,
                            fail: Bits::ZERO,
                        },
                    );
                }
            }
        }
    }
    let mut patterns = Map::<usize, Map<Set<usize>, Bits>>::new();
    let current = bits(g, rows);
    let pose = |l: usize, i: usize| {
        let seq = &lanes[i];
        seq[(cuts[l - 1].0 - seq[0].pts.0 as i64) as usize].pose.xyz
    };
    sweep(g, rows, cuts.len(), |l, i, s, b, domain| {
        let held = s.actors.iter().map(|a| z.nodes[a.held].id).collect();
        *patterns.entry(l).or_default().entry(held).or_default() |= b;
        for (&(_, t, a), p) in probes.range_mut((l, 0, 0)..=(l, usize::MAX, 1)) {
            if tighten(s, pose(l, i), t, a, p.spot, &mut domain.clone())? {
                p.pass |= b
            } else {
                p.fail |= b
            }
        }
        Ok(())
    })?;
    let mut splits = vec![];
    for (&l, table) in &patterns {
        ensure!(
            union(table.values().cloned()) == current,
            "incomplete preimage"
        );
        for node in table.keys().flatten().copied().collect::<Set<_>>() {
            let mut yes = Bits::ZERO;
            let mut no = Bits::ZERO;
            for (held, b) in table {
                if held.contains(&node) {
                    yes |= b
                } else {
                    no |= b
                }
            }
            let held = yes.minus(&no);
            let free = no.minus(&yes);
            if !held.is_zero() && !free.is_zero() {
                splits.push(Split {
                    f: cuts[l - 1].0,
                    node,
                    held,
                    free,
                })
            }
        }
    }
    splits.sort_by_key(|s| {
        (
            std::cmp::Reverse(s.held.count().min(s.free.count())),
            s.f,
            s.node,
        )
    });
    let scheduled = schedule(&splits, &probes, &history, cuts);
    let mut audit = vec![];
    let mut selected = Map::<usize, Vec<_>>::new();
    let mut marginal = current.clone();
    for key in order {
        let (l, t, a) = key;
        let f = cuts[l - 1].0;
        let p = &probes[&key];
        let mut image = p
            .spot
            .verify(&leg.patches, &refs(&history, t, f, a, false), f, false);
        let mut record =
            json!({"f":f,"track":t,"axis":(["x","z"][a]),"if_measured":p.pass.count()});
        if let Some(&(index, gain)) = scheduled.get(&key) {
            let q = &splits[index];
            record["target"] = json!({"f":q.f,"node":q.node,"separated":gain});
            if image.is_none() {
                image = p
                    .spot
                    .verify(&leg.patches, &refs(&history, t, f, a, true), f, true)
            }
        }
        if image.is_some() {
            selected.entry(l).or_default().push((t, a, p.spot));
            marginal &= &p.pass
        }
        record["image"] = json!(image);
        audit.push(record);
    }
    if !selected.is_empty() {
        retain(g, rows, cuts.len(), |l, i, state, d| {
            for &(t, a, s) in selected.get(&l).into_iter().flatten() {
                if !tighten(state, pose(l, i), t, a, s, d)? {
                    return Ok(false);
                }
            }
            Ok(true)
        })?
    }
    let result = bits(g, rows);
    ensure!(
        result.minus(&marginal).is_zero(),
        "joint answer exceeds marginal bounds"
    );
    Ok(
        json!({"status":if result.is_zero(){"CONTRADICTION"}else{"SUPPORTED"},"count":result.count(),"removed":current.minus(&result).numbers(),"marginal_upper":marginal.count(),"split_count":splits.len(),"probes":audit,"patterns":patterns.values().map(Map::len).max()}),
    )
}
