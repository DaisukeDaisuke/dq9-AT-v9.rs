//! Incremental micro_slide.py interface: each lane is a correlated trajectory.
use super::*;
use field::*;
use slide::*;
pub(crate) mod hall;
type Lanes = Map<String, Rows>;
#[derive(Deserialize)]
struct Observation {
    track: usize,
    species: Vec<usize>,
    relative: [i64; 4],
    #[serde(default)]
    span: Vec<i64>,
}
#[derive(Deserialize)]
struct Segment {
    ticks: Vec<Tick>,
    xyz: Point,
    #[serde(default = "yes")]
    marker_ok: bool,
}
fn interpretations(v: &Value, pts: Time, budget: usize) -> Result<Set<Vec<Sight>>> {
    let mut all = Set::new();
    for frame in read!(v, Vec<Vec<Observation>>) {
        let mut used = Set::new();
        let mut options = vec![vec![]];
        for o in frame {
            let [x0, x1, z0, z1] = o.relative;
            ensure!(
                o.track > 0
                    && used.insert(o.track)
                    && x0 <= x1
                    && z0 <= z1
                    && !o.species.is_empty()
                    && !o.species.contains(&0),
                "invalid observation or duplicate track"
            );
            let span = match o.span[..] {
                [] => None,
                [l, r] if l <= r => Some([l, r]),
                _ => return Err("invalid span".into()),
            };
            let species: Set<_> = o.species.into_iter().collect();
            ensure!(
                options.len() <= budget / species.len(),
                "observation_budget"
            );
            let mut next = vec![];
            for prior in options {
                for &s in &species {
                    let mut x = prior.clone();
                    x.push(Sight {
                        track: o.track,
                        species: s,
                        first: pts,
                        relative: o.relative,
                        span,
                    });
                    next.push(x)
                }
            }
            options = next
        }
        all.extend(options);
        ensure!(all.len() <= budget, "observation_budget")
    }
    ensure!(!all.is_empty(), "expected at least one frame hypothesis");
    Ok(all)
}
fn masks(v: &Value) -> Result<Bits> {
    if let Some(range) = v.get("entry_window") {
        return window(read!(range, [usize; 2]));
    }
    let mut bits = Bits::ZERO;
    for i in read!(v, Vec<usize>) {
        ensure!(i <= MAX_AT, "oversized AT");
        bits.set(i)
    }
    Ok(bits)
}
fn clock(v: &Value) -> Result<i64> {
    let c = read!(v, "clock", i64, 0);
    ensure!((0..1000).contains(&c), "invalid empty prefix");
    Ok(c)
}
fn rules(rom: &Rom, v: &Value) -> Result<Map<usize, Rule>> {
    if let Some(r) = v.get("rules") {
        Ok(read!(r,Map<usize,Rule>))
    } else {
        Ok(rom.rules.clone())
    }
}
fn preimages(
    g: &Graph,
    lanes: &Lanes,
    depth: usize,
    mask: &Bits,
    budget: usize,
) -> Result<Vec<Map<String, Bits>>> {
    let mut history = vec![Map::<String, Bits>::new(); depth + 1];
    let mut work = vec![];
    for (k, rows) in lanes {
        for &id in rows.values() {
            let b = &g[id].bits & mask;
            if !b.is_zero() {
                *history[depth].entry(k.clone()).or_default() |= &b;
                work.push((k, depth, id, b))
            }
        }
    }
    let mut visited = Map::<_, Bits>::new();
    while let Some((lane, mut level, id, b)) = work.pop() {
        let seen = visited.entry((lane, level, id)).or_default();
        let b = b.minus(seen);
        if b.is_zero() {
            continue;
        }
        *seen |= &b;
        ensure!(visited.len() <= budget, "feedback_budget");
        let n = &g[id];
        if n.boundary.is_some() {
            level = level.checked_sub(1).ok_or("extra boundary")?;
            *history[level].entry(lane.clone()).or_default() |= &b
        }
        ensure!(!n.edges.is_empty() || level == 0, "lost boundary");
        let mut covered = Bits::ZERO;
        for e in &n.edges {
            let old = ((&b & &e.mask) >> e.width) & &g[e.parent].bits;
            if !old.is_zero() {
                covered |= &old << e.width;
                work.push((lane, level, e.parent, old))
            }
        }
        ensure!(
            n.edges.is_empty() || b == covered,
            "missing supported predecessor"
        )
    }
    Ok(history)
}
pub struct Session {
    tape: Tape,
    z: Zone,
    rules: Map<usize, Rule>,
    motion: bool,
    high: bool,
    budget: usize,
    graph_budget: usize,
    graph: Graph,
    lanes: Lanes,
    poses: Map<String, Point>,
    epochs: Vec<usize>,
    times: Vec<Time>,
    pending: Option<String>,
}
impl Session {
    pub fn new(rom: &Rom, v: &Value) -> Result<Self> {
        let z = zone(rom, &v["zone"])?;
        let tape = Tape::new(seed(&v["seed"])?, read!(v["cap"], usize))?;
        let budget = read!(v, "branch_budget", usize, 4096);
        let graph_budget = read!(v, "graph_budget", usize, 500000);
        let motion = read!(v, "motion", bool, !rom.motion.table.is_empty());
        ensure!(
            !motion || !rom.motion.table.is_empty(),
            "motion requires JPN ROM"
        );
        let mut graph = Graph::default();
        let mut lanes = Lanes::new();
        for (k, o) in object(&v["origins"])? {
            let b = masks(o.get("entries").unwrap_or(o))?;
            ensure!(!b.is_zero(), "empty AT set");
            tape.shift(&b, 0)?;
            lanes.insert(
                k.clone(),
                Map::from([(
                    Field {
                        clock: clock(o)?,
                        ..Default::default()
                    },
                    graph.root(b),
                )]),
            );
        }
        ensure!(
            !lanes.is_empty() && budget > 0 && budget <= 1_000_000 && graph_budget > 0,
            "invalid domain or budget"
        );
        ensure!(lanes.len() <= budget, "branch_budget");
        preimages(&graph, &lanes, 0, &tape.all, graph_budget)?;
        Ok(Self {
            tape,
            z,
            rules: rules(rom, v)?,
            motion,
            high: read!(v, "high", bool, false),
            budget,
            graph_budget,
            graph,
            lanes,
            poses: Map::new(),
            epochs: vec![0],
            times: vec![],
            pending: None,
        })
    }
    fn bits(&self) -> Bits {
        union(self.lanes.values().map(|rows| self.graph.bits(rows)))
    }
    pub fn decision(&self) -> Value {
        let b = self.bits();
        let count = b.count();
        let status = match (self.pending.is_some(), count) {
            (true, _) => "UNRESOLVED",
            (_, 0) => "CONTRADICTION",
            (_, 1) => "UNIQUE_IN_MODEL",
            _ => "AMBIGUOUS",
        };
        let unique = status == "UNIQUE_IN_MODEL";
        json!({
            "status":status,"reason":self.pending,"certified":false,"unique_in_model":unique,
            "through":self.times.last(),"distinct_A":self.pending.is_none().then_some(count),
            "current_AT":unique.then(||b.bits()-1),"lanes":self.lanes.len(),
            "states":self.lanes.values().map(Map::len).sum::<usize>()
        })
    }
    fn explain(&self, a: usize) -> Result<Value> {
        ensure!(self.pending.is_none(), "unresolved");
        for (lane, rows) in &self.lanes {
            for (f, &id) in rows {
                if !self.graph[id].bits.bit(a) {
                    continue;
                }
                let mut id = id;
                let mut level = self.times.len();
                let mut cuts = vec![0; level + 1];
                let mut cursor = a;
                cuts[level] = a;
                let mut births = vec![];
                let mut despawns = vec![];
                let mut tracks = Map::new();
                for x in &f.actors {
                    tracks.insert(x.born, &x.tracks);
                }
                while !self.graph[id].edges.is_empty() {
                    let n = &self.graph[id];
                    if let Some(old) = &n.boundary {
                        level -= 1;
                        cuts[level] = cursor;
                        for x in &old.actors {
                            tracks.entry(x.born).or_insert(&x.tracks);
                        }
                    }
                    let e = n
                        .edges
                        .iter()
                        .find(|e| e.mask.bit(cursor))
                        .ok_or("missing witness")?;
                    cursor -= e.width;
                    let epoch = self.epochs.iter().rev().find(|&&k| k <= level).unwrap();
                    for event in e.despawns.iter().rev() {
                        let mut event = event.clone();
                        event["epoch"] = json!(epoch);
                        despawns.push(event)
                    }
                    if let Some(b) = &e.birth {
                        let at = cursor + b.offset;
                        let m = &b.actor;
                        births.push(json!({"pts":m.born,"epoch":epoch,"node_id":b.node_id,"group":m.group,"B":at,"d":a-at,"tracks":tracks.get(&m.born).map_or(&[][..],|t|t.as_slice())}))
                    }
                    id = e.parent
                }
                births.reverse();
                despawns.reverse();
                let z = cuts[*self.epochs.last().unwrap()];
                return Ok(
                    json!({"lane":lane,"Z":z,"A":a,"Y":a-z,"cuts":cuts,"births":births,"despawns":despawns}),
                );
            }
        }
        Err("not a supported current AT".into())
    }
    fn advance(&mut self, rom: &Rom, v: &Value) -> Result<()> {
        let pts = read!(v["pts"], Time);
        ensure!(
            self.times.last().is_none_or(|&last| pts > last) && !self.lanes.is_empty(),
            "non-increasing cut or empty support"
        );
        let mut following = Lanes::new();
        let mut poses = Map::new();
        let mut remaining = self.budget;
        let mut transfer = None;
        if v["op"] == "transfer" {
            let entries = object(&v["entries"])?;
            ensure!(entries.len() == self.lanes.len(), "missing transfer");
            transfer = Some((zone(rom, &v["zone"])?, rules(rom, v)?));
            for (k, parents) in &self.lanes {
                let ent = entries.get(k).ok_or("missing transfer")?;
                let xyz = read!(ent["xyz"], Point);
                let c = clock(ent)?;
                let mut edges = vec![];
                for (i, (old, &n)) in parents.iter().enumerate() {
                    let widths = ent
                        .get("by_parent")
                        .and_then(|v| v.get(i))
                        .or_else(|| ent.get("gaps"))
                        .or_else(|| v.get("gaps"))
                        .ok_or("unknown_transition")?;
                    ensure!(!widths.is_null(), "unknown_transition");
                    let boundary = self.graph.merge(
                        vec![Edge::plain(n, self.graph[n].bits.clone(), 0)],
                        Some(old.clone()),
                    );
                    for d in read!(widths, Set<usize>) {
                        remaining = remaining.checked_sub(1).ok_or("branch_budget")?;
                        edges.push(Edge::plain(
                            boundary,
                            self.tape.shift(&self.graph[n].bits, d)?,
                            d,
                        ))
                    }
                }
                if !edges.is_empty() {
                    following.insert(
                        k.clone(),
                        Map::from([(
                            Field {
                                clock: c,
                                ..Default::default()
                            },
                            self.graph.merge(edges, None),
                        )]),
                    );
                    poses.insert(k.clone(), xyz);
                }
            }
        } else {
            let options = interpretations(&v["frames"], pts, self.budget)?;
            let segments = object(&v["segments"])?;
            ensure!(
                segments.len() == self.lanes.len(),
                "supply all surviving lanes"
            );
            let model = Model::new(
                &self.tape,
                &self.z,
                &self.rules,
                self.motion.then_some(&rom.motion),
                self.high,
                self.budget,
            );
            for (k, parents) in &self.lanes {
                let part = read!(segments.get(k).ok_or("missing segment")?, Segment);
                if !part.marker_ok {
                    continue;
                }
                let mut last = self
                    .times
                    .last()
                    .copied()
                    .unwrap_or(OrderedFloat(f64::NEG_INFINITY));
                for t in &part.ticks {
                    ensure!(
                        last < t.pts && t.pts <= pts,
                        "reused or unordered physical update"
                    );
                    last = t.pts
                }
                if let Some(t) = part.ticks.last() {
                    ensure!(
                        part.xyz == t.pose.xyz,
                        "observation and trajectory disagree"
                    )
                } else if let Some(p) = self.poses.get(k) {
                    ensure!(part.xyz == *p, "pose changed without an update")
                }
                let mut edges = Map::<_, Vec<Edge>>::new();
                for sights in &options {
                    let end = self
                        .graph
                        .join(&model, parents, &part.ticks, part.xyz, sights)?;
                    for (f, n) in end {
                        edges.entry(f).or_default().push(Edge::plain(
                            n,
                            self.graph[n].bits.clone(),
                            0,
                        ));
                        remaining = remaining.checked_sub(1).ok_or("branch_budget")?
                    }
                }
                if !edges.is_empty() {
                    following.insert(
                        k.clone(),
                        edges
                            .into_iter()
                            .map(|(f, es)| (f, self.graph.merge(es, None)))
                            .collect(),
                    );
                    poses.insert(k.clone(), part.xyz);
                }
            }
        }
        preimages(
            &self.graph,
            &following,
            self.times.len() + 1,
            &self.tape.all,
            self.graph_budget,
        )?;
        self.graph.retain(following.values_mut());
        self.times.push(pts);
        self.lanes = following;
        self.poses = poses;
        self.pending = None;
        if let Some((z, r)) = transfer {
            self.z = z;
            self.rules = r;
            self.epochs.push(self.times.len())
        }
        Ok(())
    }
    pub fn query(&mut self, rom: &Rom, v: &Value) -> Result<Value> {
        match text(&v["op"])? {
            "decision" => Ok(self.decision()),
            "hall_tracks" => self.hall(rom, v),
            "explain" => self.explain(read!(v["a"], usize)),
            "feedback" => {
                let mask = if let Some(m) = v.get("current") {
                    masks(m)?
                } else {
                    self.tape.all.clone()
                };
                let cuts = preimages(
                    &self.graph,
                    &self.lanes,
                    self.times.len(),
                    &mask,
                    self.graph_budget,
                )?;
                Ok(json!(
                    cuts.into_iter()
                        .map(|rows| rows
                            .into_iter()
                            .map(|(k, b)| (k, b.numbers()))
                            .collect::<Map<_, _>>())
                        .collect::<Vec<_>>()
                ))
            }
            _ => {
                let start = self.graph.0.len();
                if let Err(e) = self.advance(rom, v) {
                    self.graph.0.truncate(start);
                    if matches!(
                        e.as_str(),
                        "draw_budget"
                            | "branch_budget"
                            | "feedback_budget"
                            | "observation_budget"
                            | "unknown_transition"
                            | "missing_behaviour"
                            | "movement_mode"
                            | "invalid_recovery_node"
                            | "state_3_motion"
                            | "movement_speed"
                            | "reaction_state"
                            | "monster_state"
                    ) {
                        self.pending = Some(e)
                    } else {
                        return Err(e);
                    }
                }
                Ok(self.decision())
            }
        }
    }
}
