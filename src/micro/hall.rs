//! Offline hall_tracks / route_chain.compare_tracks. Geometry is evidence
//! even when a fragment never receives a consistent species label.
use super::*;
use crate::live::relative_box;
mod stream;
pub(crate) use stream::{Block, Stream};
#[derive(Clone, Deserialize)]
pub(crate) struct Hit {
    pub foot: [f64; 2],
    pub species: Option<usize>,
    #[serde(skip)]
    pub rect: Option<[usize; 4]>,
}
pub(crate) type Samples = Map<i64, Vec<Hit>>;
#[derive(Clone)]
struct Foot {
    track: usize,
    xy: [f64; 2],
    label: usize,
    rect: Option<[usize; 4]>,
}
type Events = Map<i64, Vec<Foot>>;
// Only the standalone JSON API accepts external feet. The automatic path
// uses boxes from the ROM matcher, in the lower screen's pixel coordinates.
fn external_events(v: &Value, end: i64, budget: usize) -> Result<Events> {
    let samples = read!(v, Samples);
    let mut remaining = budget;
    for (&f, hits) in samples.range(..=end) {
        ensure!(
            f >= 0
                && hits.iter().all(|h| (0.0..=256.).contains(&h.foot[0])
                    && (0.0..=192.).contains(&h.foot[1])
                    && h.species != Some(0)),
            "invalid hall sample"
        );
        remaining = remaining
            .checked_sub(hits.len() + 1)
            .ok_or("hall_sample_budget")?;
    }
    Ok(fragments(samples, end))
}
fn fragments(samples: Map<i64, Vec<Hit>>, end: i64) -> Events {
    let mut paths: Vec<Vec<(i64, Hit)>> = vec![];
    let mut active = Map::<usize, i64>::new();
    for (f, hits) in samples {
        if f > end {
            break;
        }
        active.retain(|_, last| f - *last <= 7);
        let mut links = vec![vec![]; hits.len()];
        let mut users = vec![0; paths.len()];
        for (j, h) in hits.iter().enumerate() {
            for (&i, last) in &active {
                let p = paths[i].last().unwrap().1.foot;
                if (p[0] - h.foot[0]).hypot(p[1] - h.foot[1]) <= 9. + 230. * (f - last) as f64 / 30.
                {
                    links[j].push(i);
                    users[i] += 1
                }
            }
        }
        for (h, opts) in hits.into_iter().zip(links) {
            let i = if opts.len() == 1 && users[opts[0]] == 1 {
                opts[0]
            } else {
                paths.push(vec![]);
                paths.len() - 1
            };
            paths[i].push((f, h));
            active.insert(i, f);
        }
    }
    let mut events = Events::new();
    for (i, path) in paths.into_iter().enumerate() {
        if path.len() < 3 {
            continue;
        }
        let known: Vec<_> = path
            .iter()
            .filter_map(|(f, h)| h.species.map(|s| (*f, s)))
            .collect();
        let label = (known.len() >= 3 && known.iter().all(|x| x.1 == known[0].1)).then(|| known[2]);
        for (f, h) in path {
            events.entry(f).or_default().push(Foot {
                track: i + 1,
                xy: h.foot,
                rect: h.rect,
                label: label.filter(|x| x.0 == f).map_or(0, |x| x.1),
            })
        }
    }
    events
}
fn sight(p: &Foot, f: i64) -> Sight {
    let [a, b, c, d] = relative_box(p.xy);
    let r = (a.abs().max(b.abs()) as f64)
        .hypot(c.abs().max(d.abs()) as f64)
        .ceil() as i64;
    Sight {
        species: 0,
        relative: [-r, r, -r, r],
        first: OrderedFloat(f as f64),
        track: p.track,
        span: None,
    }
}
fn fits(f: &Field, xyz: Point, feet: &[Foot]) -> bool {
    let mut yaw = [true; 360];
    for foot in feet {
        let Some(a) = f.actors.iter().find(|a| a.tracks.contains(&foot.track)) else {
            return false;
        };
        let [x, _, z] = sub(a.pos, xyz);
        let [l, r, u, d] = relative_box(foot.xy);
        let near = l.max(-r).max(0).pow(2) + u.max(-d).max(0).pow(2);
        let far = (l * l).max(r * r) + (u * u).max(d * d);
        if !(near..=far).contains(&(x * x + z * z)) {
            return false;
        }
        if feet.len() > 1 {
            let (x, z) = (x as f64, z as f64);
            let pad = (x.hypot(z) * std::f64::consts::PI / 360.).ceil();
            for (i, ok) in yaw.iter_mut().enumerate() {
                if *ok {
                    let (s, c) = (i as f64).to_radians().sin_cos();
                    *ok = (l as f64 - pad..=r as f64 + pad).contains(&(c * x - s * z))
                        && (u as f64 - pad..=d as f64 + pad).contains(&(s * x + c * z))
                }
            }
            if !yaw.contains(&true) {
                return false;
            }
        }
    }
    true
}
fn predictions(m: &Model, g: &Graph, lanes: &Lanes, track: usize) -> Map<usize, usize> {
    let mut masks = Map::<usize, Bits>::new();
    for (f, &id) in lanes.values().flatten() {
        let a = f.actors.iter().find(|a| a.tracks.contains(&track)).unwrap();
        if a.seen != 0 {
            *masks.entry(a.seen).or_default() |= &g[id].bits;
            continue;
        }
        for (ds, bits) in g.offsets(id, &[a.born], false) {
            for (&(group, sp), guard) in &m.species {
                if group == a.group {
                    *masks.entry(sp).or_default() |= &bits & (guard << ds[0])
                }
            }
        }
    }
    masks
        .into_iter()
        .filter(|(_, b)| !b.is_zero())
        .map(|(k, b)| (k, b.count()))
        .collect()
}
fn nodes(z: &Zone, g: &Graph, lanes: &Lanes) -> Value {
    let mut masks = Map::<usize, Map<_, Bits>>::new();
    for (f, &id) in lanes.values().flatten() {
        for a in &f.actors {
            for &track in &a.tracks {
                *masks
                    .entry(track)
                    .or_default()
                    .entry((z.nodes[a.birth].id, z.nodes[a.held].id))
                    .or_default() |= &g[id].bits
            }
        }
    }
    let mut out = json!({});
    for (k, pairs) in masks {
        out[k.to_string()] = json!(
            pairs
                .into_iter()
                .map(|((b, h), mask)| json!({"birth_id":b,"held_id":h,"count":mask.count()}))
                .collect::<Vec<_>>()
        )
    }
    out
}
struct Run {
    checkpoints: Set<i64>,
    ticks: Map<String, Vec<Tick>>,
    end: i64,
    start: f64,
    windows: Map<usize, [i64; 2]>,
}
impl Session {
    pub(super) fn hall(&mut self, rom: &Rom, v: &Value) -> Result<Value> {
        ensure!(
            self.pending.is_none() && !self.lanes.is_empty(),
            "missing hall entry support"
        );
        let checkpoints = read!(v["checkpoints"], Set<i64>);
        let end = *checkpoints.last().ok_or("missing endpoint")?;
        ensure!(
            checkpoints.first().is_some_and(|&f| f >= 0) && end <= 9_007_199_254_740_991,
            "invalid hall endpoint"
        );
        let ticks = read!(v["ticks"],Map<String,Vec<Tick>>);
        ensure!(ticks.keys().eq(self.lanes.keys()), "supply all hall lanes");
        for seq in ticks.values() {
            let mut last = self.times.last().copied().unwrap_or(OrderedFloat(-1.));
            for t in seq {
                ensure!(
                    t.pts > last && t.pts.fract() == 0.,
                    "expected increasing absolute frame labels"
                );
                last = t.pts
            }
        }
        let run = Run {
            checkpoints,
            ticks,
            end,
            start: read!(v, "start", f64, 0.),
            windows: read!(v,"windows",Map<usize,[i64;2]>,Map::new()),
        };
        let m = Model::new(
            &self.tape,
            &self.z,
            &self.rules,
            self.motion.then_some(&rom.motion),
            self.high,
            self.budget,
        );
        let mut ctx = Context {
            m: &m,
            graph: &mut self.graph,
            lanes: &self.lanes,
            depth: self.times.len(),
            epochs: &self.epochs,
            graph_budget: self.graph_budget,
        };
        ensure!(
            run.windows.iter().all(|(&id, [a, b])| id > 0 && a <= b),
            "invalid birth window"
        );
        let events = external_events(&v["samples"], end, self.graph_budget)?;
        let dense = v
            .get("dense")
            .map(|d| external_events(d, end, self.graph_budget))
            .transpose()?;
        ctx.compare(run, events, dense, None)
    }
}
struct Context<'a> {
    m: &'a Model<'a>,
    graph: &'a mut Graph,
    lanes: &'a Lanes,
    depth: usize,
    epochs: &'a [usize],
    graph_budget: usize,
}
pub(crate) struct Clip {
    samples: Events,
    dense: Events,
    images: Option<Vec<vision::Image>>,
    checkpoints: Set<i64>,
    pub start: f64,
    pub end: i64,
}
impl Clip {
    pub fn new(
        start: f64,
        images: Option<Vec<vision::Image>>,
        samples: Samples,
        dense: Samples,
        mut checkpoints: Set<i64>,
    ) -> Result<Self> {
        let end = *samples.keys().last().ok_or("missing_hall_transfer")?;
        let samples = fragments(samples, end);
        let dense = fragments(dense, end);
        ensure!(
            !samples.is_empty() || !dense.is_empty() || !checkpoints.is_empty(),
            "no_repeated_hall_match"
        );
        checkpoints.insert(end);
        Ok(Self {
            samples,
            dense,
            images,
            checkpoints,
            start,
            end,
        })
    }
}
pub(crate) fn route(
    m: &Model,
    g: &mut Graph,
    lanes: &Lanes,
    ticks: Map<String, Vec<Tick>>,
    clip: Clip,
) -> Result<Value> {
    let Clip {
        samples,
        dense,
        images,
        checkpoints,
        start,
        end,
    } = clip;
    let run = Run {
        checkpoints,
        ticks,
        end,
        start,
        windows: Map::new(),
    };
    let mut ctx = Context {
        m,
        graph: g,
        lanes,
        depth: 0,
        epochs: &[],
        graph_budget: 500_000,
    };
    ctx.compare(run, samples, Some(dense), images.as_deref())
}
impl Context<'_> {
    fn compare(
        &mut self,
        mut run: Run,
        events: Events,
        dense: Option<Events>,
        images: Option<&[vision::Image]>,
    ) -> Result<Value> {
        let mark = self.graph.0.len();
        let mut attempt = |run: &Run, events: &Events, withhold: Option<usize>, pulse: bool| {
            let result = self.hall_pass(run, events, withhold, pulse);
            self.graph.0.truncate(mark);
            self.graph.1.release();
            result.unwrap_or_else(|e| json!({"status":"UNRESOLVED","reason":e}))
        };
        let tracked = attempt(&run, &events, None, false);
        let mut info = json!({});
        if let Some(dense) = dense {
            info["dense"] = attempt(&run, &dense, None, false)
        }
        if tracked["failed_stage"] == "label"
            && let Some(last) = tracked["cuts"].as_array().and_then(|a| a.last())
            && let [label] = array(&last["labels"])?
        {
            let mut probe = attempt(&run, &events, Some(read!(label["track"], usize)), false);
            probe["conditional"] = true.into();
            probe["withheld_at"] = tracked["failed_at"].clone();
            for (k, x) in object(label)? {
                probe[k] = x.clone()
            }
            info["label_probe"] = probe
        }
        if tracked["status"] == "SUPPORTED" && (images.is_some() || !run.windows.is_empty()) {
            let mut pulse = json!({"conditional":true,"status":"NO_EVIDENCE"});
            if let Some(images) = images {
                let origin = run.end + 1 - images.len() as i64;
                let mut anchors = Map::new();
                for (&f, feet) in &events {
                    for p in feet {
                        anchors.entry(p.track).or_insert((f, p.rect, f)).2 = f;
                    }
                }
                let (evidence, windows) = vision::pulse::measure(images, origin, anchors);
                run.windows = windows;
                pulse["evidence"] = evidence;
                pulse["offline"] = true.into();
                pulse["images_through"] = run.end.into();
            }
            if !run.windows.is_empty() {
                pulse
                    .as_object_mut()
                    .unwrap()
                    .extend(object(&attempt(&run, &events, None, true))?.clone());
            }
            info["pulse"] = pulse
        }
        info["tracked"] = tracked;
        Ok(info)
    }
    fn hall_pass(
        &mut self,
        run: &Run,
        events: &Events,
        withhold: Option<usize>,
        pulse: bool,
    ) -> Result<Value> {
        ensure!(!events.is_empty(), "no_confirmed_hall_fragment");
        let m = self.m;
        let mut report = json!({"offline":true,"images_through":run.end,"samples":events.values().map(Vec::len).sum::<usize>(),"fragments":{},"cuts":[]});
        for (&f, feet) in events {
            for p in feet {
                let frag = &mut report["fragments"][p.track.to_string()];
                if frag.is_null() {
                    *frag = json!({"first":f,"confirmed":null})
                }
                frag["last"] = f.into();
                if p.label != 0 && withhold != Some(p.track) {
                    frag["confirmed"] = f.into()
                }
            }
        }
        let mut rows = self.lanes.clone();
        let mut last = -1;
        let mut identified = Set::new();
        let g = &mut *self.graph;
        let mark = g.0.len();
        let mut depth = self.depth;
        let mut current = Bits::ZERO;
        let mut through = 0.;
        for f in events
            .keys()
            .chain(&run.checkpoints)
            .copied()
            .collect::<Set<_>>()
        {
            let feet = events.get(&f).map_or(&[][..], Vec::as_slice);
            let sights: Vec<_> = feet.iter().map(|p| sight(p, f)).collect();
            let labels: Vec<_> = feet
                .iter()
                .filter(|p| p.label != 0 && withhold != Some(p.track))
                .map(|p| Sight {
                    species: p.label,
                    ..sight(p, f)
                })
                .collect();
            let mut next = Lanes::new();
            let mut poses = Map::new();
            for (lane, r) in &rows {
                let ts = &run.ticks[lane];
                let seq = &ts[ts.partition_point(|t| t.pts.0 <= last as f64)
                    ..ts.partition_point(|t| t.pts.0 <= f as f64)];
                let p = seq.last().ok_or("hall_sighting_outside_motion")?.pose.xyz;
                let mut end = g.join(m, r, seq, p, &sights)?;
                end.retain(|state, _| fits(state, p, feet));
                if !end.is_empty() {
                    next.insert(lane.clone(), end);
                    poses.insert(lane.clone(), p);
                }
            }
            depth += 1;
            if pulse && !next.is_empty() {
                let due: Map<_, _> = feet
                    .iter()
                    .filter(|p| report["fragments"][p.track.to_string()]["first"] == f)
                    .filter_map(|p| run.windows.get(&p.track).map(|w| (p.track, *w)))
                    .collect();
                if !due.is_empty() {
                    let before = union(next.values().map(|r| g.bits(r))).count();
                    let mut possible = Map::<_, Set<Time>>::new();
                    let mut matched = Map::<_, Set<Time>>::new();
                    for r in next.values_mut() {
                        r.retain(|state, _| {
                            let mut valid = true;
                            for (&k, &[a, b]) in &due {
                                let actor =
                                    state.actors.iter().find(|x| x.tracks.contains(&k)).unwrap();
                                possible.entry(k).or_default().insert(actor.born);
                                matched.entry(k).or_default();
                                valid &= (a as f64..=b as f64).contains(&actor.born.0)
                            }
                            if valid {
                                for x in &state.actors {
                                    for k in &x.tracks {
                                        if let Some(s) = matched.get_mut(k) {
                                            s.insert(x.born);
                                        }
                                    }
                                }
                            }
                            valid
                        })
                    }
                    next.retain(|_, r| !r.is_empty());
                    let after = union(next.values().map(|r| g.bits(r))).count();
                    if report["birth_checks"].is_null() {
                        report["birth_checks"] = json!([])
                    }
                    report["birth_checks"].as_array_mut().unwrap().push(json!({"f":f,"windows":due,"before":before,"after":after,"possible":possible,"matched":matched}));
                    if next.is_empty() {
                        report["status"] = json!("CONTRADICTION");
                        report["failed_stage"] = json!("birth_window");
                        report["failed_at"] = json!(f);
                        return Ok(report);
                    }
                }
            }
            let before = union(next.values().map(|r| g.bits(r)));
            let evidence:Vec<_>=labels.iter().map(|s|json!({"track":s.track,"observed":s.species,"predicted":predictions(m,g,&next,s.track)})).collect();
            identified.extend(labels.iter().map(|s| s.track));
            if !labels.is_empty() && !next.is_empty() {
                let mut bound = Lanes::new();
                for (lane, r) in next {
                    let states = g.join(m, &r, &[], poses[&lane], &labels)?;
                    if !states.is_empty() {
                        bound.insert(lane, states);
                    }
                }
                next = bound;
                depth += 1
            }
            current = union(next.values().map(|r| g.bits(r)));
            let unknown: Map<_, _> = feet
                .iter()
                .filter(|p| !identified.contains(&p.track))
                .map(|p| (p.track, predictions(m, g, &next, p.track)))
                .collect();
            through = ((run.start + f as f64 / 30.) * 1000.).round_ties_even() / 1000.;
            let mut retro = json!({});
            if self.epochs.is_empty() {
                retro = passage::project(g, &next)?;
            } else if self.epochs.len() > 1 {
                let history = preimages(g, &next, depth, &current, self.graph_budget)?;
                for &cut in &self.epochs[1..] {
                    let b = union(history[cut - 1].values().cloned());
                    retro[cut.to_string()] = json!({"count":b.count(),"values":b.compact(),"lanes":history[cut-1].keys().collect::<Vec<_>>()})
                }
            }
            report["cuts"].as_array_mut().unwrap().push(json!({
                "f":f,"through":through,"tracks":feet.iter().map(|p|p.track).collect::<Vec<_>>(),
                "before_label":before.count(),"labels":evidence,"unlabelled":unknown,
                "nodes":nodes(m.z,g,&next),"count":current.count(),
                "values":current.compact(),"retrospective":retro
            }));
            if current.is_zero() {
                report["status"] = json!("CONTRADICTION");
                report["failed_at"] = json!(f);
                report["failed_stage"] = json!(if before.is_zero() {
                    "position"
                } else {
                    "label"
                });
                return Ok(report);
            }
            rows = next;
            g.retain_since(rows.values_mut(), mark);
            last = f
        }
        report["status"] = json!("SUPPORTED");
        report["through"] = json!(through);
        report["count"] = json!(current.count());
        report["current"] = json!(current.numbers());
        Ok(report)
    }
}
