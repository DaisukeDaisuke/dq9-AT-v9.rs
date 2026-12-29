//! auto_passage.solve_fields: hybrid edge first pass, retaining support across maps.
use super::*;
mod requery;
mod route;
use field::*;
pub(crate) use route::{Entrance, Room, West};
use slide::*;
use vision::{Spot, passage::Leg};
type Lanes = Map<usize, Rows>;
type Cases = Set<Vec<Sight>>;
const BUDGET: usize = 16384;
const FREE: [i64; 2] = [-100 * Q, 100 * Q];
fn interval(delta: i64, scales: [i64; 2]) -> [i64; 2] {
    let lo = scales.map(|s| ((delta - 48) * Q).div_euclid(s));
    let hi = scales.map(|s| ((-delta - 48) * Q).div_euclid(s));
    [lo[0].min(lo[1]), -hi[0].min(hi[1])]
}
fn coarse([a, b]: [i64; 2]) -> [i64; 2] {
    if b < 0 {
        [FREE[0], -1]
    } else if a > 0 {
        [1, FREE[1]]
    } else {
        FREE
    }
}
fn without(o: &mut Sight, x: bool, z: bool) {
    if x {
        o.relative[..2].copy_from_slice(&FREE);
        o.span = None
    }
    if z {
        o.relative[2..].copy_from_slice(&FREE)
    }
}
fn observations(
    f: i64,
    spots: &[Spot],
    tracks: &mut Map<(usize, i64), usize>,
    retry: bool,
    events: &mut Vec<Value>,
) -> Result<(Cases, bool)> {
    let mut cases = Set::from([vec![]]);
    let mut query = false;
    let mut shaft = vec![];
    for s in spots {
        let n = tracks.len() + 1;
        let track = *tracks.entry((s.id, s.segment)).or_insert(n);
        let x = s.x as i64;
        let z = s.y as i64;
        let xx = interval(x - 128, [10, 23]);
        let zz = interval(z - 98, [6, 17]);
        let [a, b] = if s.axes[0] { xx } else { coarse(xx) };
        let [c, d] = if s.axes[1] { zz } else { coarse(zz) };
        query |= s.segment == f || x.min(255 - x).min(z).min(191 - z) < 19;
        let mut o = Sight {
            track,
            species: 0,
            first: OrderedFloat(f as f64),
            relative: [a, b, c, d],
            span: s.axes[0].then_some([x - 48, x + 48]),
        };
        if retry && s.shaft {
            without(&mut o, true, true);
            shaft.push(track)
        }
        let mut next = Cases::new();
        for prior in cases {
            for &sp in &s.bound {
                let mut seq = prior.clone();
                o.species = sp;
                seq.push(o.clone());
                next.insert(seq);
                ensure!(next.len() <= BUDGET, "observation_budget")
            }
        }
        cases = next;
    }
    if !shaft.is_empty() {
        ensure!(events.len() < 24, "east_measurement_budget");
        shaft.sort();
        events.push(json!({"f":f,"reason":"touch_shaft","tracks":shaft}))
    }
    Ok((cases, query))
}
fn bits(g: &Graph, lanes: &Lanes) -> Bits {
    union(lanes.values().map(|r| g.bits(r)))
}
pub(crate) fn project<K>(g: &Graph, lanes: &Map<K, Rows>) -> Result<Value> {
    // Parents always precede children, including after Graph::retain. Drain
    // in reverse topological order: intersection and shift distribute over
    // union. Never combine different nodes or different west tail lanes.
    let mut todo = Map::<(Id, Option<usize>), Bits>::new();
    for &n in lanes.values().flat_map(|r| r.values()) {
        if !g[n].bits.is_zero() {
            todo.insert((n, None), g[n].bits.clone());
        }
    }
    let mut cuts = Map::<_, (Bits, Set<usize>, Set<usize>)>::new();
    let mut processed = 0;
    while let Some(((id, mut tail), b)) = todo.pop_last() {
        processed += 1;
        ensure!(processed <= 500_000, "route_feedback_budget");
        // The single tail join marks the original +540 cut, not the exit.
        if g[id].boundary.is_some()
            && let Some(lane) = tail.take()
        {
            let (mask, paths, _) = cuts.entry("west_cut").or_default();
            *mask |= &b;
            paths.insert(lane);
        }
        for e in &g[id].edges {
            let p = &g[e.parent];
            let prior = ((&b & &e.mask) >> e.width) & &p.bits;
            if prior.is_zero() {
                continue;
            }
            let mut via = tail;
            if let Some((name, lane)) = p.source {
                let (mask, paths, widths) = cuts.entry(name).or_default();
                paths.insert(lane);
                widths.insert(e.width);
                *mask |= &prior;
                if name == "F05" {
                    continue;
                }
                via = Some(lane);
            }
            debug_assert!(e.parent < id);
            *todo.entry((e.parent, via)).or_default() |= &prior;
        }
    }
    let mut report = json!({});
    for (name, (mask, paths, widths)) in cuts {
        // Return trials can be split by trajectory to bound Wasm memory.
        // The caller must union their actual masks, never add lane counts.
        let values = if name == "return" {
            json!(mask.numbers())
        } else {
            mask.compact()
        };
        report[name] = json!({"values":values,"count":mask.count(),"lanes":paths,"widths":widths});
    }
    Ok(report)
}
fn handoff(
    g: &mut Graph,
    tape: &Tape,
    lanes: Lanes,
    loads: &[usize],
    source: &'static str,
) -> Result<Id> {
    let mut edges = vec![];
    for (lane, rows) in lanes {
        for (_, n) in rows {
            let origin = g.transfer_origin(n, source, lane);
            for &d in loads {
                edges.push(Edge::plain(origin, tape.shift(&g[n].bits, d)?, d))
            }
        }
    }
    Ok(g.merge(edges, None))
}
struct Cut<'a> {
    model: &'a Model<'a>,
    segments: Map<usize, &'a [Tick]>,
    parents: &'a Lanes,
    forecast: Option<Lanes>,
}
impl Cut<'_> {
    fn advance(&self, g: &mut Graph, cases: &Cases) -> Result<Lanes> {
        let mut following = Lanes::new();
        for (&i, rows) in self.parents {
            let seq = self.segments[&i];
            let xyz = seq.last().ok_or("empty_segment")?.pose.xyz;
            let mut incoming = Map::<Field, Vec<Edge>>::new();
            for obs in cases {
                let end = if let Some(pred) = &self.forecast {
                    g.bind_forecast(self.model, &pred[&i], xyz, obs)?
                } else {
                    g.join(self.model, rows, seq, xyz, obs)?
                };
                for (f, n) in end {
                    incoming
                        .entry(f)
                        .or_default()
                        .push(Edge::plain(n, g[n].bits.clone(), 0))
                }
                ensure!(incoming.len() <= BUDGET, "branch_budget");
            }
            if !incoming.is_empty() {
                following.insert(
                    i,
                    incoming
                        .into_iter()
                        .map(|(k, e)| (k, g.merge(e, None)))
                        .collect(),
                );
            }
        }
        Ok(following)
    }
    fn retry(&self, g: &mut Graph, f: i64, cases: &Cases, log: &mut Vec<Value>) -> Result<Lanes> {
        let obs = cases.first().ok_or("empty observation")?;
        if obs.is_empty() {
            return Ok(Map::new());
        }
        ensure!(log.len() < 24, "east_measurement_budget");
        let mut attempts = 0;
        let mut alternatives = vec![];
        let mut incoming = Map::<(usize, Field), Vec<Edge>>::new();
        for (j, o) in obs.iter().enumerate() {
            for axis in ["x", "z"] {
                let trial: Cases = cases
                    .iter()
                    .cloned()
                    .map(|mut seq| {
                        without(&mut seq[j], axis == "x", axis == "z");
                        seq
                    })
                    .collect();
                if &trial == cases {
                    continue;
                }
                attempts += trial.len();
                ensure!(attempts <= BUDGET, "observation_budget");
                let rows = self.advance(g, &trial)?;
                alternatives
                    .push(json!({"track":o.track,"omit":axis,"count":bits(g,&rows).count()}));
                for (i, states) in rows {
                    for (s, p) in states {
                        incoming.entry((i, s)).or_default().push(Edge::plain(
                            p,
                            g[p].bits.clone(),
                            0,
                        ))
                    }
                }
            }
        }
        let mut out = Lanes::new();
        for ((lane, s), es) in incoming {
            let r = out.entry(lane).or_default();
            r.insert(s, g.merge(es, None));
            ensure!(r.len() <= BUDGET, "branch_budget")
        }
        log.push(json!({"f":f,"reason":"empty_cut","alternatives":alternatives,"count":bits(g,&out).count()}));
        Ok(out)
    }
}
fn fields(
    rom: &Rom,
    data: &[Leg; 2],
    v: &Value,
    row: &mut Value,
    retry: bool,
) -> Result<Option<West>> {
    let [lo, hi] = read!(v, "entry_window", [usize; 2], [0, 59999]);
    ensure!(
        lo <= hi && hi < 100000,
        "invalid passage window or resource limit"
    );
    let tape = Tape::new(seed(&row["seed"])?, hi + 20001)?;
    let mut g = Graph::default();
    let mut root = g.root(window([lo, hi])?);
    let save = read!(v, "save_support", bool, false);
    let mut events = vec![];
    for (i, name) in ["F05", "F06"].into_iter().enumerate() {
        let leg = &data[i];
        let z = rom.zone(20005 + i)?;
        let m = Model::new(&tape, &z, &rom.rules, Some(&rom.motion), false, BUDGET);
        let kind = if i == 0 {
            text(&row["entry"]["kind"])?
        } else {
            "walk"
        };
        let pin::Passage {
            lanes,
            paths,
            report: mut info,
        } = pin::passage(rom, name, kind, &leg.cues, leg.scale, &z)?;
        let mut rows = Lanes::new();
        let mut end = 0;
        let mut cuts: Set<_> = leg.spots.keys().copied().collect();
        let first = *cuts.first().ok_or("sighting_outside_motion")?;
        let last = *cuts.last().unwrap();
        for (k, seq) in lanes.iter().enumerate() {
            let terminal = seq.last().ok_or("empty_segment")?.pts.0 as i64;
            end = end.max(terminal);
            ensure!(
                first >= seq[0].pts.0 as i64 && last <= terminal,
                "sighting_outside_motion"
            );
            let cells = pin::clock_cells(&z, seq.iter().map(|t| t.true_ms))?;
            rows.insert(
                k,
                cells
                    .into_iter()
                    .map(|[clock, _]| {
                        (
                            Field {
                                clock,
                                ..Default::default()
                            },
                            root,
                        )
                    })
                    .collect(),
            );
        }
        cuts.insert(end);
        let mut tracks = Map::new();
        let mut previous = -1;
        let mut counts = vec![];
        let mut masks = vec![];
        for f in cuts {
            let spots = leg.spots.get(&f).map_or(&[][..], Vec::as_slice);
            let (cases, query) = observations(f, spots, &mut tracks, retry && i == 0, &mut events)?;
            let mut segs = Map::new();
            let mut forecast = (query && previous >= 0).then(Lanes::new);
            for (&k, parents) in &rows {
                let seq = &lanes[k];
                let a = seq.partition_point(|t| t.pts.0 <= previous as f64);
                let b = seq.partition_point(|t| t.pts.0 <= f as f64);
                let part = &seq[a..b];
                let xyz = part.last().ok_or("empty_segment")?.pose.xyz;
                segs.insert(k, part);
                if let Some(pred) = &mut forecast {
                    pred.insert(k, g.join(&m, parents, part, xyz, &[])?);
                }
            }
            let cut = Cut {
                model: &m,
                segments: segs,
                parents: &rows,
                forecast,
            };
            let mut next = cut.advance(&mut g, &cases)?;
            if next.is_empty() && retry && i == 0 {
                next = cut.retry(&mut g, f, &cases, &mut events)?
            }
            let support = bits(&g, &next);
            counts.push((f, support.count()));
            if save {
                masks.push(support.hex())
            }
            if next.is_empty() && previous >= 0 {
                row["last_supported"] = json!({"map":name,"f":previous,"count":bits(&g,&rows).count(),"retrospective":if i==1{project(&g,&rows)?}else{json!({})}})
            }
            rows = next;
            g.retain(rows.values_mut());
            previous = f;
            if rows.is_empty() {
                break;
            }
        }
        info["cuts"] = json!(counts);
        if save {
            info["cut_support"] = json!(masks)
        }
        info["through"] = json!(row["start"].as_f64().unwrap() + previous as f64 / 30.);
        info["status"] = json!(if rows.is_empty() {
            "CONTRADICTION"
        } else {
            "SUPPORTED"
        });
        row[name] = info;
        if retry && i == 0 {
            row["measurements"] = json!(events)
        }
        if rows.is_empty() {
            row["status"] = json!("CONTRADICTION");
            row["failed"] = json!(name);
            return Ok(None);
        }
        if i == 0 {
            let loads = read!(atlas::load(&json!({"key":"F06"}))?["draws"], Vec<usize>);
            root = handoff(&mut g, &tape, rows, &loads, "F05")?;
            row["handoff"] = json!({"loads":loads,"west_entry_count":g[root].bits.count()});
        } else {
            if read!(v, "requery", bool, true) {
                row["before_requery"] = json!(bits(&g, &rows).count());
                row["requery"] =
                    requery::refine(&mut g, &mut rows, leg, &lanes, &tracks, &counts, &z)?;
                if rows.is_empty() {
                    row["status"] = json!("CONTRADICTION");
                    row["failed"] = json!(name);
                    row["failed_stage"] = json!("requery");
                    return Ok(None);
                }
            }
            let support = bits(&g, &rows);
            row["retrospective"] = project(&g, &rows)?;
            row["count"] = json!(support.count());
            row["current"] = json!(support.numbers());
            row["status"] = json!("SUPPORTED");
            g.retain(rows.values_mut());
            return Ok(Some(West {
                g,
                tape,
                rows,
                paths,
                scale: leg.scale,
            }));
        }
    }
    Ok(None)
}
pub fn solve(rom: &Rom, data: &[Leg; 2], v: &Value, row: &mut Value) -> Result<Option<West>> {
    row["entry_window"] = json!(read!(v, "entry_window", [usize; 2], [0, 59999]));
    row["hybrid_edge"] = json!(true);
    row["occupancy_edge"] = json!(read!(v, "requery", bool, true));
    let run = |out: &mut Value, retry| {
        fields(rom, data, v, out, retry).unwrap_or_else(|e| {
            out["status"] = json!("UNRESOLVED");
            out["reason"] = json!(e);
            None
        })
    };
    let mut west = run(row, false);
    if row["failed"] == "F05" {
        let mut trial = json!({"entry":row["entry"],"seed":row["seed"],"start":row["start"],"conditional":true});
        west = run(&mut trial, true);
        row["axis_retry"] = trial;
    }
    Ok(west)
}
