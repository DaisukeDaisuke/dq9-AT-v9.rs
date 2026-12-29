//! Right-to-left demands. Suspended leases are discharged against the same
//! physical parent; they are not permission to invent zero to three draws.
use super::*;
use field::*;
use std::rc::Rc;
#[derive(Clone, Copy, Eq, PartialEq, PartialOrd, Ord)]
pub struct Site {
    pub held: usize,
    pub group: usize,
    pub pos: Point,
}
#[derive(Clone)]
pub struct Trial {
    pub width: usize,
    pub guard: Bits,
    pub site: Option<Site>,
}
fn spawn_ok(p: Point, pose: &Pose, actors: &[Monster]) -> bool {
    !std::iter::once(&pose.xyz)
        .chain(&pose.party)
        .any(|&q| length(sub(p, q)) < 7 * Q / 2)
        && !actors.iter().any(|a| {
            sub(a.pos, p)
                .into_iter()
                .zip([3 * Q, 5 * Q, 3 * Q])
                .all(|(d, r)| d.abs() <= r)
        })
}
fn crowded(p: Point, actors: &[Monster]) -> bool {
    actors
        .iter()
        .filter(|a| {
            let [x, y, z] = sub(a.pos, p);
            x.abs() <= 15 * Q && (-Q / 2..=3 * Q / 2).contains(&y) && z.abs() <= 15 * Q
        })
        .count()
        >= 3
}
impl Model<'_> {
    pub fn trials(&self, t: &Tick, clock: i64, actors: &[Monster]) -> Vec<Trial> {
        let p = t.pre();
        let z = self.z;
        let idle = || {
            vec![Trial {
                width: 0,
                guard: self.tape.all.clone(),
                site: None,
            }]
        };
        if !t.generate
            || clock < 1000
            || actors.len() >= 12
            || crowded(p.xyz, actors)
            || z.nodes[p.home].adj.is_empty()
        {
            return idle();
        }
        let op = z.opportunity(p.xyz, p.facing, p.home, t.tod, false);
        let (choices, fallback) = op.select(&actors.iter().map(|a| a.held).collect());
        if choices.is_empty() {
            return idle();
        }
        let mut out = Map::<_, Bits>::new();
        for (j, &n) in choices.iter().enumerate() {
            let select = if fallback == 1 {
                (*self.tape.residue(choices.len(), j)).clone()
            } else {
                self.tape.all.clone()
            };
            let node = &z.nodes[n];
            let pos = project(p.xyz, z.nodes[p.home].pos(), node.pos(), false);
            let gs = z.eligible(node.attr, t.tod);
            if node.flags & 2 != 0 || gs.is_empty() || pos.is_none_or(|x| !spawn_ok(x, p, actors)) {
                *out.entry((fallback, None)).or_default() |= select;
                continue;
            }
            for (k, g) in gs.iter().enumerate() {
                let valid = &*self.tape.scaled(gs.len(), k, k + 1) & (&select << 1);
                if clock < 1000 * g.delay {
                    *out.entry((1 + fallback, None)).or_default() |= valid
                } else {
                    let site = t.register.then(|| Site {
                        held: n,
                        group: g.id,
                        pos: pos.unwrap(),
                    });
                    *out.entry((2 + fallback, site)).or_default() |= valid << 1
                }
            }
        }
        out.into_iter()
            .map(|((width, site), guard)| Trial { width, guard, site })
            .collect()
    }
    fn possible_births(&self, t: &Tick, upper: i64) -> Vec<Trial> {
        let mut out = vec![];
        let p = t.pre();
        let z = self.z;
        if !t.generate || !t.register || upper < 1000 || z.nodes[p.home].adj.is_empty() {
            return out;
        }
        let op = z.opportunity(p.xyz, p.facing, p.home, t.tod, false);
        for n in op.candidates {
            let node = &z.nodes[n];
            let Some(pos) = project(p.xyz, z.nodes[p.home].pos(), node.pos(), false) else {
                continue;
            };
            if node.flags & 2 != 0 || !spawn_ok(pos, p, &[]) || t.outside(pos, 0) {
                continue;
            }
            let gs = z.eligible(node.attr, t.tod);
            for (k, g) in gs.iter().enumerate() {
                if upper >= 1000 * g.delay {
                    out.push(Trial {
                        width: if op.ranked.contains(&n) { 2 } else { 3 },
                        guard: &*self.tape.scaled(gs.len(), k, k + 1) << 1,
                        site: Some(Site {
                            held: n,
                            group: g.id,
                            pos,
                        }),
                    })
                }
            }
        }
        out
    }
    fn static_prefix(&self, f: &Field, ticks: &[Tick]) -> Vec<Vec<Trial>> {
        let mut f = f.clone();
        let mut fixed = vec![];
        if f.actors.iter().any(|a| a.state > 1) {
            return fixed;
        }
        let mut limit = f
            .actors
            .iter()
            .map(|a| {
                if a.state == 0 {
                    a.since + 3000
                } else {
                    (a.awake + 1999).min(a.since + 4000)
                }
            })
            .min()
            .unwrap_or(i64::MAX);
        for t in ticks {
            f.ms += t.elapsed();
            if t.move_ && f.ms > limit {
                break;
            }
            f.clock += t.delta();
            let local = self.trials(t, f.clock, &f.actors);
            let sites: Set<_> = local.iter().map(|r| r.site).collect();
            fixed.push(local);
            if sites.len() != 1 {
                break;
            }
            if let Some(Some(s)) = sites.first() {
                f.actors.push(Monster {
                    pos: s.pos,
                    held: s.held,
                    ..Default::default()
                });
                f.clock = 0;
                limit = limit.min(f.ms - t.elapsed() + 3000)
            }
            f.actors.retain(|a| !t.outside(a.pos, 0))
        }
        fixed
    }
}
struct Arc {
    trial: Option<(usize, Option<Site>)>,
    bind: usize,
    before: Bits,
    after: Rc<Bits>,
}
struct Layer {
    fixed: Option<Vec<Trial>>,
    edges: Map<usize, Vec<Arc>>,
    stationary: bool,
}
pub struct Query<'a> {
    pub sights: &'a [Sight],
    pub xyz: Point,
    pub reach: i64,
    pub duration: i64,
    pub left: Map<usize, Rc<Bits>>,
    layers: Vec<Layer>,
}
pub struct Proof<'a> {
    pub width: usize,
    pub site: Option<Site>,
    pub mask: Bits,
    pub sight: Option<&'a Sight>,
    pub rest: usize,
    pub after: &'a Bits,
}
impl<'a> Query<'a> {
    pub fn new(
        m: &Model,
        parents: impl Iterator<Item = (&'a Field, usize)> + Clone,
        ticks: &[Tick],
        xyz: Point,
        sights: &'a [Sight],
    ) -> Result<Self> {
        let duration = ticks.iter().map(Tick::elapsed).sum();
        let mut q = Self {
            sights,
            xyz,
            reach: 0,
            duration,
            left: Map::from([(0, Rc::new(m.tape.all.clone()))]),
            layers: vec![],
        };
        let size = parents.clone().count();
        if size == 0 || ticks.is_empty() || sights.is_empty() {
            return Ok(q);
        }
        if sights.iter().all(|s| s.first < ticks[0].pts) {
            q.reach = ticks
                .iter()
                .filter(|t| t.move_)
                .map(|t| 450 * t.ticks)
                .sum();
            return Ok(q);
        }
        let fixed = if size == 1 {
            m.static_prefix(parents.clone().next().unwrap().0, ticks)
        } else {
            vec![]
        };
        let mut clock = parents.clone().map(|p| p.0.clock).max().unwrap();
        let slots = parents.clone().map(|p| p.0.actors.len()).max().unwrap();
        let mut max_at = parents.map(|p| p.1).max().unwrap();
        let mut elapsed = 0;
        let mut bounds = vec![];
        for (i, t) in ticks.iter().enumerate() {
            clock += t.delta();
            elapsed += t.elapsed();
            let local = fixed.get(i);
            let moves = if local.is_some() || !t.move_ {
                0
            } else {
                12.min(
                    slots
                        + if elapsed > 3000 {
                            (clock / 1000) as usize
                        } else {
                            0
                        },
                )
            };
            let width = if let Some(rs) = local {
                rs.iter().map(|r| r.width).max().unwrap_or(0)
            } else if t.generate && clock >= 1000 {
                3
            } else {
                0
            };
            bounds.push((clock, moves, max_at, width));
            max_at += width + alternatives(&t.pickup)? + moves;
            ensure!(max_at <= 2 * MAX_AT, "draw_budget")
        }
        // Python's -1 means unconstrained, including positions beyond the tape.
        // Use the finite reachable ceiling; an actual crossing still fails shift().
        let all = Bits::ones(max_at + 1);
        let outside = all.minus(&m.tape.all);
        q.left.insert(0, Rc::new(all));
        let mut ms = 0;
        for (i, t) in ticks.iter().enumerate().rev() {
            let (upper, moves, cap, width) = bounds[i];
            let local = fixed.get(i);
            ms += t.elapsed();
            if t.move_ {
                q.reach += 450 * t.ticks
            }
            let radius = if ms <= 3000 { 0 } else { q.reach };
            let earlier = Bits::ones(cap + 1);
            let mut demands = Map::<usize, Bits>::new();
            let mut edges = Map::<usize, Vec<Arc>>::new();
            let options = if sights.iter().all(|s| t.pts > s.first) {
                vec![]
            } else {
                local
                    .cloned()
                    .unwrap_or_else(|| m.possible_births(t, upper))
            };
            let mut bindings = vec![];
            for r in &options {
                let Some(site) = r.site else { continue };
                if t.outside(site.pos, 0) {
                    continue;
                }
                for (j, s) in sights.iter().enumerate() {
                    if t.pts > s.first || !s.covers(site.pos, xyz, radius) {
                        continue;
                    }
                    if s.species == 0 {
                        bindings.push((1 << j, r, r.guard.clone()))
                    } else if let Some(sp) = m.species.get(&(site.group, s.species)) {
                        bindings.push((1 << j, r, &r.guard & sp))
                    }
                }
            }
            for (&need, after) in &q.left {
                let pre_move = union((0..=moves).map(|d| &**after >> d));
                let at_b = union(t.pickup.iter().map(|&d| &pre_move >> d));
                let mut add = |bind: usize, trial: Option<&Trial>, before: Bits| {
                    if !before.is_zero() {
                        *demands.entry(need | bind).or_default() |= &before;
                        edges.entry(need | bind).or_default().push(Arc {
                            trial: trial.map(|r| (r.width, r.site)),
                            bind,
                            before,
                            after: after.clone(),
                        })
                    }
                };
                if let Some(rs) = local {
                    for r in rs {
                        add(
                            0,
                            Some(r),
                            &earlier & ((&at_b & (&r.guard | &outside)) >> r.width),
                        )
                    }
                } else {
                    add(0, None, &earlier & union((0..=width).map(|w| &at_b >> w)))
                }
                for (bit, r, guard) in &bindings {
                    if need & bit == 0 {
                        add(
                            *bit,
                            Some(r),
                            &earlier & ((&at_b & (guard | &outside)) >> r.width),
                        )
                    }
                }
                ensure!(demands.len() <= m.budget + 1, "branch_budget")
            }
            q.layers.push(Layer {
                fixed: local.cloned(),
                edges,
                stationary: radius == 0,
            });
            q.left = demands.into_iter().map(|(k, b)| (k, Rc::new(b))).collect()
        }
        q.layers.reverse();
        Ok(q)
    }
    pub fn prove(
        &self,
        m: &Model,
        i: usize,
        f: &Field,
        bits: &Bits,
        t: &Tick,
        need: usize,
    ) -> Result<Vec<Proof<'_>>> {
        let mut out = vec![];
        let layer = &self.layers[i];
        let mut local = None;
        for arc in layer.edges.get(&need).into_iter().flatten() {
            let pre = bits & &arc.before;
            if pre.is_zero() {
                continue;
            }
            let trials = layer.fixed.as_ref().unwrap_or_else(|| {
                local.get_or_insert_with(|| m.trials(t, f.clock + t.delta(), &f.actors))
            });
            for r in trials {
                if arc.trial.is_some_and(|x| x != (r.width, r.site)) {
                    continue;
                }
                let mask = m.tape.shift(&pre, r.width)? & &r.guard;
                if mask.is_zero() {
                    continue;
                }
                let sight =
                    (arc.bind != 0).then(|| &self.sights[arc.bind.trailing_zeros() as usize]);
                if let (Some(s), Some(site)) = (sight, r.site)
                    && layer.stationary
                    && !f.scales.clone().intersect(sub(site.pos, self.xyz), s.span)
                {
                    continue;
                }
                out.push(Proof {
                    width: r.width,
                    site: r.site,
                    mask,
                    sight,
                    rest: need ^ arc.bind,
                    after: &arc.after,
                })
            }
        }
        Ok(out)
    }
}
