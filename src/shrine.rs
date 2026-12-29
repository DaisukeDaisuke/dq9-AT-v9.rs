//! run.py / shrine.py: stationary, conditional windows (not the clocked model).
use super::*;
#[cfg(test)]
mod tests;
#[derive(Deserialize)]
struct Step {
    xyz: Point,
    facing: Point,
    tod: usize,
    optional: bool,
}
#[derive(Deserialize)]
struct Window {
    steps: Vec<Step>,
    player: Point,
    boxes: Vec<(usize, i64, i64, i64, i64)>,
    tail: Vec<usize>,
}
#[derive(Deserialize)]
struct Observed {
    zone: usize,
    before: Vec<usize>,
    z_translation: [i64; 2],
    windows: Vec<Window>,
}
#[derive(Clone, Default, Eq, PartialEq, Ord, PartialOrd)]
struct Actor {
    node: usize,
    group: usize,
    age: usize,
    observed: usize,
}
#[derive(Clone, Default, Eq, PartialEq, Ord, PartialOrd)]
struct Branch {
    actors: Vec<Actor>,
    y: usize,
}
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct Demand {
    need: Set<usize>,
    empty: Set<usize>,
    born: Vec<Actor>,
    d: usize,
}
type Matches = Map<usize, usize>;
fn sightings(z: &Zone, p: Point, w: &Window) -> Vec<Matches> {
    let mut rows = vec![Map::new()];
    for &(s, x0, x1, z0, z1) in &w.boxes {
        let mut next = vec![];
        for (n, node) in z.nodes.iter().enumerate() {
            let [x, _, dz] = sub(node.pos(), p);
            if !(x0..=x1).contains(&x) || !(z0..=z1).contains(&dz) {
                continue;
            }
            for m in &rows {
                if !m.contains_key(&n) {
                    let mut a = m.clone();
                    a.insert(n, s);
                    next.push(a)
                }
            }
        }
        rows = next
    }
    rows
}
fn subsets(fixed: Set<usize>, unknown: Vec<usize>, max: usize) -> Vec<Set<usize>> {
    let n = fixed.len() + max;
    let mut out = vec![fixed];
    for x in unknown {
        for i in 0..out.len() {
            if out[i].len() < n {
                let mut s = out[i].clone();
                s.insert(x);
                out.push(s)
            }
        }
    }
    out
}
fn update(
    t: &Tape,
    z: &Zone,
    parent: &Branch,
    mut previous: Bits,
    steps: &[Opportunity],
    seen: &Matches,
    tail: usize,
) -> Map<Branch, Bits> {
    let mut result = Map::new();
    let old: Set<_> = parent.actors.iter().map(|a| a.node).collect();
    for a in &parent.actors {
        if let Some(&sp) = seen.get(&a.node) {
            if a.observed != 0 && a.observed != sp {
                return result;
            }
            if a.observed == 0 {
                let g = z.groups.iter().find(|g| g.id == a.group).unwrap();
                previous &= t.species(g, sp) << a.age
            }
        }
    }
    if previous.is_zero() {
        return result;
    }
    let mut possible = vec![old.clone()];
    let mut width = 0;
    for step in steps {
        let mut p = possible.last().unwrap().clone();
        p.extend(&step.candidates);
        possible.push(p);
        if !step.candidates.is_empty() {
            width += 3
        }
    }
    let mut layer = Map::from([(
        Demand {
            need: seen.keys().copied().collect(),
            empty: Set::new(),
            born: vec![],
            d: tail,
        },
        Bits::ones(previous.bits() + width) << tail,
    )]);
    for (i, step) in steps.iter().enumerate().rev() {
        let mut before = Map::<Demand, Bits>::new();
        let local: Set<_> = step.candidates.iter().copied().collect();
        for (q, bits) in layer {
            if step.optional
                && q.need.is_subset(&possible[i])
                && q.need.difference(&old).count() <= i
            {
                *before.entry(q.clone()).or_default() |= &bits
            }
            if old.len() + q.born.len() >= 12 {
                continue;
            }
            let mut fixed = old.clone();
            fixed.extend(q.need.difference(&local));
            let used = fixed.len() - old.len();
            if used > i {
                continue;
            }
            let unknown = local
                .intersection(&possible[i])
                .copied()
                .filter(|n| !old.contains(n) && !q.empty.contains(n))
                .collect();
            for occupied in subsets(fixed, unknown, i - used) {
                let (choices, fallback) = step.select(&occupied);
                for (j, &n) in choices.iter().enumerate() {
                    if q.empty.contains(&n)
                        || q.need.iter().any(|&x| x != n && !occupied.contains(&x))
                        || z.nodes[n].flags & 2 != 0
                    {
                        continue;
                    }
                    let mut mask = bits.clone();
                    if fallback != 0 {
                        mask &= &*t.residue(choices.len(), j) << (q.d + 2)
                    }
                    if mask.is_zero() {
                        continue;
                    }
                    let eligible = z.eligible(z.nodes[n].attr, step.tod);
                    for (k, g) in eligible.iter().enumerate() {
                        let mut valid = &mask & (&*t.scaled(eligible.len(), k, k + 1) << (q.d + 1));
                        if let Some(&sp) = seen.get(&n) {
                            valid &= t.species(g, sp) << q.d
                        }
                        if valid.is_zero() {
                            continue;
                        }
                        let mut born = q.born.clone();
                        born.push(Actor {
                            node: n,
                            group: g.id,
                            age: q.d,
                            observed: *seen.get(&n).unwrap_or(&0),
                        });
                        born.sort();
                        let mut empty = q.empty.clone();
                        empty.extend(local.difference(&occupied));
                        *before
                            .entry(Demand {
                                need: occupied.clone(),
                                empty,
                                born,
                                d: q.d + 2 + fallback,
                            })
                            .or_default() |= valid
                    }
                }
            }
        }
        layer = before
    }
    for (q, bits) in layer {
        let valid = bits & (&previous << q.d);
        if !valid.is_zero() && q.need.is_subset(&old) && q.empty.is_disjoint(&old) {
            let mut actors = q.born;
            for a in &parent.actors {
                actors.push(Actor {
                    age: a.age + q.d,
                    observed: *seen.get(&a.node).unwrap_or(&a.observed),
                    ..a.clone()
                })
            }
            actors.sort();
            *result
                .entry(Branch {
                    actors,
                    y: parent.y + q.d,
                })
                .or_default() |= valid
        }
    }
    result
}
type Trace = Vec<(i64, Point, Point)>;
#[derive(Deserialize)]
struct Warp {
    ticks: i64,
    true_ms: i64,
    updates: usize,
    blocked_updates: Option<usize>,
    up: Vec<usize>,
    down: Vec<usize>,
}
pub fn plans(rom: &Rom, v: &Value) -> Result<Vec<(String, Trace)>> {
    let mut plans = vec![];
    if let Some(w) = v.get("warp_search") {
        let w = read!(w, Warp);
        let initial = *rom.entries.get("D04M02").ok_or("missing D04M02 transfer")?;
        let m = &rom.motion;
        let blocked = w.blocked_updates.unwrap_or(0);
        ensure!(
            (1..=3).contains(&w.ticks)
                && (1..=50).contains(&w.true_ms)
                && (1..=100000).contains(&w.updates),
            "invalid timing hypothesis"
        );
        for up in w.up {
            for &down in &w.down {
                ensure!(
                    blocked.saturating_add(up).saturating_add(down) <= w.updates,
                    "invalid button duration"
                );
                let mut s = initial;
                let (mut target, mut run) = (s.yaw, false);
                let mut trace = vec![];
                for i in 0..w.updates {
                    let direction = if i < blocked {
                        None
                    } else if i < blocked + up {
                        Some(m.dpad[0])
                    } else if i < blocked + up + down {
                        Some(m.dpad[1])
                    } else {
                        None
                    };
                    if w.blocked_updates.is_none() {
                        s = m.step(s, direction, w.ticks, true)
                    }
                    trace.push((w.true_ms, s.p, m.face(s.yaw)));
                    if w.blocked_updates.is_some() {
                        s = m.step(s, Some(target), w.ticks, run);
                        run = direction.is_some();
                        if let Some(d) = direction {
                            target = d
                        }
                    }
                }
                plans.push((format!("up:{up} down:{down} release"), trace))
            }
        }
    }
    if let Some(ps) = v.get("plans") {
        for p in array(ps)? {
            let mut trace = vec![];
            for (n, dt, xyz, face) in read!(p["updates"], Vec<(usize, i64, Point, Point)>) {
                ensure!(
                    (1..=100000).contains(&n) && trace.len() + n <= 100000,
                    "invalid repetition"
                );
                trace.extend(std::iter::repeat_n((dt, xyz, face), n))
            }
            plans.push((text(&p["name"])?.into(), trace))
        }
    }
    Ok(plans)
}
pub fn first_spawn(t: &Tape, entry: &Bits, z: &Zone, trace: &Trace) -> Result<Value> {
    let [g] = z.groups.as_slice() else {
        return Err("expected one D04M02 group".into());
    };
    ensure!(
        g.id == 30 && g.tod == 2 && !trace.is_empty() && !entry.is_zero(),
        "expected D04M02 and active updates"
    );
    t.shift(entry, 2 * trace.len() + 1)?;
    let metal = t.species(g, 3);
    let mut pending = Map::from([(0usize, entry.clone())]);
    let (mut hits, mut misses) = (Bits::ZERO, Bits::ZERO);
    let mut clock = 0;
    let mut births = vec![];
    for &(dt, p, facing) in trace {
        ensure!((1..=50).contains(&dt), "invalid true delta");
        clock += dt;
        if clock < 1000 {
            continue;
        }
        let home = z.node_at(p);
        let (choices, fallback) = z.opportunity(p, facing, home, 1, true).select(&Set::new());
        if choices.is_empty() {
            continue;
        }
        let mut next = Map::<usize, Bits>::new();
        for (d, bits) in pending {
            let pos = d + fallback;
            for (j, &n) in choices.iter().enumerate() {
                let mut selected = bits.clone();
                if fallback != 0 {
                    selected &= &*t.residue(choices.len(), j) >> pos
                }
                if selected.is_zero() {
                    continue;
                }
                let node = &z.nodes[n];
                let point = project(p, z.nodes[home].pos(), node.pos(), true);
                if node.flags & 2 != 0 || point.is_none_or(|x| length(sub(x, p)) < 7 * Q / 2) {
                    *next.entry(pos).or_default() |= selected
                } else if clock < 1000 * g.delay {
                    *next.entry(pos + 1).or_default() |= selected
                } else {
                    let target = &selected & (&metal >> (pos + 2));
                    misses |= selected.minus(&target);
                    if !target.is_zero() {
                        hits |= &target;
                        births.push(json!({"ms":clock,"node":node.id,"species_offset":pos+2,"entries":target.numbers()}))
                    }
                }
            }
        }
        pending = next;
        if pending.is_empty() {
            break;
        }
    }
    let common = &hits == entry;
    Ok(
        json!({"common":common,"hits":hits.count(),"misses":misses.count(),"unsupported":0,"pending":pending.values().map(Bits::count).sum::<usize>(),"worst_ms":common.then_some(clock),"births":births}),
    )
}
pub fn solve(rom: &Rom, v: &Value) -> Result<Value> {
    let range = read!(v["entry_window"], [usize; 2]);
    let mut entry = window(range)?;
    let fields = read!(v["fields"], Vec<Observed>);
    ensure!(!fields.is_empty(), "missing observations");
    let mut cap = range[1];
    for f in &fields {
        cap += alternatives(&f.before)?;
        for w in &f.windows {
            cap += 3 * w.steps.len() + alternatives(&w.tail)?;
            ensure!(cap <= MAX_AT, "draw_budget")
        }
    }
    let plans = plans(rom, v)?;
    let gaps = read!(v["to_shrine"], Vec<usize>);
    cap += alternatives(&gaps)?
        + 1
        + 2 * plans
            .iter()
            .map(|x| x.1.len())
            .max()
            .ok_or("supply a warp search or explicit plans")?;
    let t = Tape::new(seed(&v["seed"])?, cap)?;
    let mut report =
        json!({"certified":false,"scope":"conditional_window_first_birth","observations":[]});
    for f in fields {
        let z = rom.zone(f.zone)?;
        let [lo, hi] = f.z_translation;
        ensure!(
            lo <= hi && !f.windows.is_empty() && hi.abs_diff(lo) < 1_000_000,
            "invalid pose domain"
        );
        entry = union(f.before.iter().map(|&d| &entry << d));
        let mut parents: Map<_, _> = (lo..=hi)
            .map(|dz| ((dz, Branch::default()), entry.clone()))
            .collect();
        for w in f.windows {
            let mut cache = Map::new();
            let mut next = Map::<_, Bits>::new();
            for ((dz, parent), previous) in parents {
                let translate = |[x, y, b]: Point| [x, y, b + dz];
                let steps: Vec<_> = w
                    .steps
                    .iter()
                    .map(|s| {
                        let p = translate(s.xyz);
                        z.opportunity(p, s.facing, z.node_at(p), s.tod, s.optional)
                    })
                    .collect();
                for m in sightings(&z, translate(w.player), &w) {
                    for &d in &w.tail {
                        let key = (
                            parent.clone(),
                            previous.clone(),
                            steps.clone(),
                            m.clone(),
                            d,
                        );
                        let hits = cache.entry(key).or_insert_with(|| {
                            update(&t, &z, &parent, previous.clone(), &steps, &m, d)
                        });
                        for (b, bits) in hits {
                            *next.entry((dz, b.clone())).or_default() |= &*bits
                        }
                    }
                }
            }
            parents = next;
            entry = union(parents.values().cloned());
            let count = parents.keys().map(|k| k.0).collect::<Set<_>>().len();
            report["observations"]
                .as_array_mut()
                .unwrap()
                .push(json!({"zone":f.zone,"current":entry.numbers(),"translations":count}));
            if entry.is_zero() {
                report["status"] = json!("no_match_under_assumptions");
                return Ok(report);
            }
        }
    }
    let shrine = union(gaps.iter().map(|&d| &entry << d));
    let z = rom.zone(7402)?;
    let mut results = vec![];
    for (name, trace) in plans {
        let mut trial = first_spawn(&t, &shrine, &z, &trace)?;
        trial["name"] = name.into();
        results.push(trial)
    }
    let best = results.iter().filter_map(|v| v["worst_ms"].as_i64()).min();
    report["shrine_entry"] = json!(shrine.numbers());
    report["fastest_common"] = json!(
        results
            .iter()
            .filter(|v| best.is_some() && v["worst_ms"].as_i64() == best)
            .map(|v| &v["name"])
            .collect::<Vec<_>>()
    );
    report["status"] = json!(if best.is_some() {
        "conditional_hit"
    } else {
        "unresolved"
    });
    report["plans"] = results.into();
    Ok(report)
}
