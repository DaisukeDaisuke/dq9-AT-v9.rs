//! Causal F05/F06 inference (live.Online + approach.Approach). Consume blue
//! direction samples at capture rate, configurations at detection rate.
use super::*;
use field::*;
use slide::*;
use std::collections::VecDeque;
use walk::*;
mod arrival;
pub fn relative_box([u, v]: [f64; 2]) -> [i64; 4] {
    let span = |d: f64, a: f64, b: f64| {
        let (x, y) = (d / a, d / b);
        [
            ((x.min(y) - 2.) * 4096.).floor() as i64,
            ((x.max(y) + 2.) * 4096.).ceil() as i64,
        ]
    };
    let [a, b] = span(u - 128., 10., 23.);
    let [c, d] = span(v - 110., 6., 17.);
    [a, b, c, d]
}
struct Origin {
    clock: Clock,
    bits: Bits,
    rule: String,
    bias: i64,
    offsets: Vec<i64>,
    sources: Vec<(Path, Bits, usize)>,
}
pub struct Online {
    config: Value,
    c: Setup,
    tape: Tape,
    floor: usize,
    z: Zone,
    name: String,
    lanes: Vec<Lane>,
    graph: Graph,
    bits: Bits,
    first: Map<usize, Time>,
    cues: VecDeque<Cue>,
    overflow: bool,
    lost: bool,
    ended: bool,
    blocked: bool,
    sample: usize,
    prev: Time,
    last: Option<Time>,
    exterior: Option<Time>,
    handoff: Value,
    retry: Retry,
}
impl Online {
    pub fn new(rom: &Rom, v: &Value) -> Result<Self> {
        let config = v.get("config").unwrap_or(v).clone();
        let cfg = config["clocked"].clone();
        ensure!(
            cfg.is_object()
                && ["tail", "pickup", "phase_seconds", "spacing"]
                    .iter()
                    .all(|k| config.get(k).is_none()),
            "expected clocked scenario without independent consumers"
        );
        let spec = &cfg["sweep"];
        ensure!(
            !(spec.get("timer").is_some() && spec.get("phases").is_some()),
            "multiple pickup clocks"
        );
        let profiles = rom.profiles(read!(spec["spring"], usize))?;
        let mut max_calls = None;
        let mut quiet = Value::Null;
        if let Some(timer) = spec.get("timer") {
            quiet = ledger::quiet(&profiles, timer)?;
            if let Some(n) = timer.get("max_calls") {
                max_calls = Some(read!(n, i64) - (read!(quiet["start_ms"][0], i64) + 49) / 50)
            }
        }
        let proof = cfg.get("walk_proof").is_some();
        if proof {
            ensure!(
                spec.get("timer").is_some()
                    && config.get("gaps").is_none()
                    && config.get("to_shrine").is_none()
                    && cfg.get("gap_scan_ms").is_none(),
                "walk proof replaces gaps and requires pickup timer"
            );
            ensure!(
                config.get("warp_search").is_none()
                    || config["warp_search"].get("blocked_updates").is_some(),
                "walk proof needs explicit input gate"
            );
            let legs = object(&cfg["walk_proof"])?;
            ensure!(
                legs.len() == 2
                    && legs.contains_key("F05>F06")
                    && legs.contains_key("F06>first_shrine"),
                "invalid walk proof legs"
            )
        }
        if proof || config["evidence"]["load_source"] == "atlas" {
            ensure!(rom.sha1 == atlas::data()["rom_sha1"], "atlas ROM mismatch");
            if config["evidence"]["load_source"] == "atlas" {
                ensure!(
                    rom.sha1 == config["evidence"]["rom_sha1"],
                    "entry floor ROM mismatch"
                )
            }
        }
        let floor = if let Some(e) = config.get("evidence") {
            ledger::floor(e)?
        } else {
            0
        };
        let [lo, hi] = read!(config["entry_window"], [usize; 2]);
        let bits = window([lo.max(floor), hi])?;
        let tape = Tape::new(
            seed(&config["seed"])?,
            hi.saturating_add(read!(config["draw_budget"], usize)),
        )?;
        let budget = read!(config["branch_budget"], usize);
        ensure!((1..=1_000_000).contains(&budget), "invalid branch budget");
        let retry = Retry {
            window: read!(cfg["lag_retry"], "window", usize, 2),
            budget: read!(cfg["lag_retry"], "budget", usize, 32768),
            ..Default::default()
        };
        let c = Setup {
            cfg,
            profiles,
            window: quiet,
            max_calls,
            budget,
            tod: read!(config["tod"], usize),
        };
        Ok(Self {
            config,
            c,
            tape,
            floor,
            z: rom.zone(20005)?,
            name: String::new(),
            lanes: vec![],
            graph: Graph::default(),
            bits,
            first: Map::new(),
            cues: VecDeque::new(),
            overflow: false,
            lost: false,
            ended: false,
            blocked: false,
            sample: 0,
            prev: OrderedFloat(0.),
            last: None,
            exterior: None,
            handoff: Value::Null,
            retry,
        })
    }
    fn origins(&mut self, rom: &Rom, name: &str) -> Result<Vec<Origin>> {
        let offsets = read!(self.c.cfg, "cue_offsets", Vec<i64>, vec![0]);
        let mut origins = vec![];
        if self.name.is_empty() {
            ensure!(
                name == self.c.cfg["start"].as_str().unwrap_or("F05"),
                "unidentified_entry"
            );
            let mut clocks = vec![];
            if self.c.window["status"] == "excluded" {
                clocks.push(Clock::Quiet(0))
            } else {
                for phase in self.c.cfg["sweep"]["phases"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    let mut s = read!(phase, ledger::Sweep);
                    s.window_start = s.sweep;
                    clocks.push(Clock::Phase(s))
                }
            }
            ensure!(!clocks.is_empty(), "pickup_clock_unresolved");
            for clock in clocks {
                for rule in read!(self.c.cfg["homes"], Vec<String>) {
                    for bias in read!(self.c.cfg, "yaw_offsets", Vec<i64>, vec![0]) {
                        origins.push(Origin {
                            clock: clock.clone(),
                            bits: self.bits.clone(),
                            rule: rule.clone(),
                            bias,
                            offsets: offsets.clone(),
                            sources: vec![],
                        })
                    }
                }
            }
            return Ok(origins);
        }
        ensure!(self.name == "F05" && name == "F06", "unidentified_entry");
        let proof = self.c.cfg.get("walk_proof").is_some();
        if !proof && self.config["gaps"]["F05>F06"].is_null() {
            return Err("unknown_transition".into());
        }
        self.solve(rom, &[])?;
        let gap = if proof {
            self.handoff = inspect(&self.c, "F05", &self.lanes)?;
            if self.handoff["after_tail_draws"].is_null() {
                return Err(text(&self.handoff["status"])?.into());
            }
            draws(&self.handoff["after_tail_draws"])?
        } else {
            draws(&self.config["gaps"]["F05>F06"])?
        };
        let mut merged = Map::<_, Map<(Path, usize), Bits>>::new();
        let mut elapsed = 0;
        for l in &self.lanes {
            let mut clock = l.clock.clone();
            let bits = self.graph.bits(&l.rows);
            let mut widths: Set<_> = gap.iter().copied().collect();
            for dt in read!(self.c.cfg, "gap_scan_ms", Vec<i64>, vec![]) {
                let d = self.c.scan(&mut clock, dt)?;
                widths = widths
                    .iter()
                    .flat_map(|w| d.iter().map(move |n| n + w))
                    .collect()
            }
            let phase = match clock {
                Clock::Quiet(x) => {
                    elapsed = elapsed.max(x);
                    None
                }
                Clock::Phase(s) => {
                    Some((OrderedFloat(s.seconds), s.index, s.sweep, s.window_start))
                }
            };
            let p = &l.path;
            let residuals = if self.lost {
                offsets.clone()
            } else {
                vec![p.cue_offset]
            };
            let by_path = merged
                .entry((phase, p.home_rule.clone(), p.yaw_offset, residuals))
                .or_default();
            for d in widths {
                *by_path.entry((p.clone(), d)).or_default() |= &bits
            }
        }
        for ((phase, rule, bias, offsets), parents) in merged {
            let clock = if let Some((seconds, index, sweep, window_start)) = phase {
                Clock::Phase(ledger::Sweep {
                    seconds: seconds.0,
                    index,
                    sweep,
                    window_start,
                })
            } else {
                Clock::Quiet(elapsed)
            };
            let mut sources = vec![];
            let mut bits = Bits::ZERO;
            for ((path, d), b) in parents {
                bits |= self.tape.shift(&b, d)?;
                sources.push((path, b, d))
            }
            origins.push(Origin {
                clock,
                bits,
                rule,
                bias,
                offsets,
                sources,
            })
        }
        Ok(origins)
    }
    fn enter(&mut self, rom: &Rom, name: &str, now: Time) -> Result<()> {
        let origins = self.origins(rom, name)?;
        let z = rom.zone(if name == "F05" { 20005 } else { 20006 })?;
        let player = *rom.entries.get(name).ok_or("unidentified_entry")?;
        let home = z.nearest(player.p);
        let exit = self.c.exit(name)?;
        let mut graph = Graph::default();
        let mut roots = Map::new();
        let mut lanes = vec![];
        let cfg = &self.c.cfg;
        for seed in &origins {
            let root = *roots
                .entry(seed.bits.clone())
                .or_insert_with(|| graph.root(seed.bits.clone()));
            for &cue_offset in &seed.offsets {
                for phase in read!(cfg["phases"], Vec<usize>) {
                    for start_ms in read!(cfg["start_ms"][name], Vec<i64>) {
                        ensure!(
                            phase < 2 && (-1_000_000..1000).contains(&start_ms),
                            "invalid entry clock"
                        );
                        for profile in 0..array(&cfg["profiles"])?.len() {
                            let path = Path {
                                phase,
                                home_rule: seed.rule.clone(),
                                start_ms,
                                profile,
                                yaw_offset: seed.bias,
                                cue_offset,
                                lag: None,
                            };
                            let rows = Map::from([(
                                Field {
                                    clock: start_ms.max(0),
                                    ..Default::default()
                                },
                                root,
                            )]);
                            lanes.push(Lane {
                                path,
                                player,
                                home,
                                index: 0,
                                elapsed: 0,
                                pending: vec![],
                                clock: seed.clock.clone(),
                                rows,
                                sources: seed.sources.clone(),
                                entry: seed.bits.clone(),
                                exit,
                                contact: None,
                                fade: 0,
                                target: player.yaw,
                            });
                            ensure!(lanes.len() <= self.c.budget, "branch_budget")
                        }
                    }
                }
            }
        }
        ensure!(!lanes.is_empty(), "branch_budget");
        self.z = z;
        self.graph = graph;
        self.name = name.into();
        self.lanes = lanes;
        self.last = Some(now);
        self.first.clear();
        self.ended = false;
        self.lost = false;
        self.sample = 0;
        self.bits = union(origins.into_iter().map(|x| x.bits));
        self.retry.save(&self.lanes, 0);
        Ok(())
    }
    fn cue(&mut self, pts: Time, target: Option<i64>) {
        if self.sample != 0 && target.is_none() {
            self.lost = true
        }
        if self.cues.len() == 120 {
            self.overflow = true;
            self.cues.pop_front();
        }
        self.cues.push_back((pts, target))
    }
    fn sync(&mut self) {
        self.bits = union(self.lanes.iter().map(|l| self.graph.bits(&l.rows)))
    }
    fn consume(&mut self, rom: &Rom, now: Time, marker: Option<Marker>) -> Result<()> {
        ensure!(!self.overflow, "cue_buffer");
        while self.cues.front().is_some_and(|c| c.0 <= now) {
            let (pts, target) = self.cues.pop_front().unwrap();
            let Some(goal) = target else {
                if self.sample > 0 {
                    self.ended = true
                }
                continue;
            };
            ensure!(!self.ended, "interrupted_input");
            ensure!(
                self.sample == 0 || (pts.0 - self.prev.0 - 1. / 60.).abs() <= 0.003,
                "capture_cadence"
            );
            self.prev = pts;
            if !self.retry.left.is_empty() {
                self.retry.cues.push((pts, goal))
            }
            for lane in &mut self.lanes {
                if self.sample % 2 == lane.path.phase {
                    lane.step(&self.c, &rom.motion, &self.z, pts, goal)?
                }
            }
            self.sample += 1
        }
        if let Some(m) = marker
            && self.sample > 0
            && !self.ended
        {
            if !self.retry.left.is_empty() {
                self.retry.markers.entry(self.sample).or_default().push(m)
            }
            let margin = read!(self.c.cfg["marker_margin"], i64);
            let before = self.lanes.len();
            self.lanes.retain(|l| l.inside(m, margin));
            ensure!(!self.lanes.is_empty(), "marker_path_conflict");
            if before != self.lanes.len() {
                self.sync()
            }
        }
        Ok(())
    }
    fn solve(&mut self, rom: &Rom, sights: &[Sight]) -> Result<()> {
        let m = Model::new(
            &self.tape,
            &self.z,
            &rom.rules,
            Some(&rom.motion),
            read!(self.c.cfg, "high", bool, false),
            self.c.budget,
        );
        let mut kept = joined(&mut self.graph, &m, &self.lanes, sights)?;
        if kept.is_empty() && !sights.is_empty() && !self.retry.left.is_empty() {
            let (alts, trials, work) = self.retry.alternatives(&self.c, &rom.motion, &self.z)?;
            kept = joined(&mut self.graph, &m, &alts, sights)?;
            self.retry.reports.push(json!({"zone":self.name,"previous_pts":self.last,"trials":trials,"work":work,"retained":kept.len()}))
        }
        ensure!(!kept.is_empty(), "no_match_under_assumptions");
        self.graph.retain(kept.iter_mut().map(|l| &mut l.rows));
        self.lanes = kept;
        self.sync();
        self.retry.save(&self.lanes, self.sample);
        Ok(())
    }
    fn witness(&self, a: usize, sights: &[Sight]) -> Result<Value> {
        for l in &self.lanes {
            for (f, &id) in &l.rows {
                if !self.graph[id].bits.bit(a) {
                    continue;
                }
                let (z, births) = self.graph.witness(id, a)?;
                let mut source = Value::Null;
                if !l.sources.is_empty() {
                    let (p, _, d) = l
                        .sources
                        .iter()
                        .find(|(_, b, d)| z >= *d && b.bit(z - d))
                        .ok_or("missing source")?;
                    source = json!({"path":p,"A":z-d,"gap":d})
                }
                let reads: Map<_, _> = births.iter().map(|(b, i)| (b.actor.born, *i)).collect();
                let mut matched = vec![];
                for s in sights {
                    let x = f
                        .actors
                        .iter()
                        .find(|x| x.tracks.contains(&s.track))
                        .ok_or("missing track")?;
                    let b = reads[&x.born];
                    matched.push(json!({"birth":self.z.nodes[x.birth].id,"held":self.z.nodes[x.held].id,"born":x.born,"group":x.group,"B":b,"d":a-b}))
                }
                let (sweep, index) = match &l.clock {
                    Clock::Phase(s) => (Some(s.sweep), Some(s.index)),
                    _ => (None, None),
                };
                return Ok(json!({
                    "A":a,"Z":z,"Y":a-z,"clock":f.clock,"path":l.path,"previous_field":source,
                    "births":births.iter().map(|(x,b)|json!({"node":x.node_id,"born":x.actor.born,"B":b,"xyz":x.actor.pos})).collect::<Vec<_>>(),
                    "xyz":l.player.p,"home":self.z.nodes[l.home].id,"sweep":sweep,
                    "index":index,"matched":matched
                }));
            }
        }
        Err("missing field support".into())
    }
    fn describe(&self, sights: &[Sight]) -> Result<Value> {
        let mut joint = Map::<_, Bits>::new();
        let mut visited = Set::new();
        for l in &self.lanes {
            for (f, &n) in &l.rows {
                let births: Vec<_> = sights
                    .iter()
                    .map(|s| {
                        f.actors
                            .iter()
                            .find(|a| a.tracks.contains(&s.track))
                            .unwrap()
                            .born
                    })
                    .collect();
                if visited.insert((n, births.clone())) {
                    for (ds, mask) in self.graph.offsets(n, &births, false) {
                        *joint.entry(ds).or_default() |= mask
                    }
                }
            }
        }
        let entries = union(self.lanes.iter().map(|l| l.entry.clone()));
        let prior = union(self.lanes.iter().map(|l| self.graph.prior(&l.rows, false)));
        let extrema = Set::from([self.bits.numbers()[0], self.bits.bits() - 1]);
        let mut pickup = Value::Null;
        if self.c.window["status"] == "excluded" {
            let used = self
                .lanes
                .iter()
                .filter_map(|l| {
                    if let Clock::Quiet(x) = l.clock {
                        Some(x)
                    } else {
                        None
                    }
                })
                .max()
                .unwrap_or(0);
            pickup = self.c.window.clone();
            pickup["elapsed_upper_ms"] = json!(used);
            pickup["remaining_ms"] = json!(read!(pickup["safe_for_ms"], i64) - used);
            pickup.as_object_mut().unwrap().remove("safe_for_ms");
        }
        let witnesses = extrema
            .into_iter()
            .map(|a| self.witness(a, sights))
            .collect::<Result<Vec<_>>>()?;
        let reads: Vec<_> = joint
            .iter()
            .map(|(d, b)| json!({"d":d,"count":b.count(),"current_hex":b.hex()}))
            .collect();
        let mut report = json!({
            "status":"conditional","count":self.bits.count(),"pickup":pickup,"witnesses":witnesses,
            "current":self.bits.compact(),"paths":self.lanes.len(),
            "branches":self.lanes.iter().map(|l|l.rows.len()).sum::<usize>(),
            "previous_supported":prior.count(),"entry_supported":entries.count(),"entry_values":entries.compact(),
            "cue_offsets":self.lanes.iter().map(|l|l.path.cue_offset).collect::<Set<_>>(),
            "tracks":sights.iter().map(|s|s.track).collect::<Vec<_>>(),"reads":reads,
            "entry_floor":self.floor,"seed":self.config["seed"],"certified":false
        });
        if !self.handoff.is_null() {
            let mut h = self.handoff.clone();
            h["supported_draws"] = json!(
                self.lanes
                    .iter()
                    .flat_map(|l| l.sources.iter().map(|s| s.2))
                    .collect::<Set<_>>()
            );
            report["walk_entry"] = h
        }
        if !self.retry.reports.is_empty() {
            report["lag_retry"] = json!(self.retry.reports)
        }
        if self.c.cfg.get("flat_camera").is_some() {
            report["flat_camera"] = self.c.cfg["flat_camera"].clone()
        }
        Ok(report)
    }
    fn observe(&mut self, rom: &Rom, v: &Value, pts: Time) -> Result<Value> {
        if let Some(cues) = v.get("cues") {
            for (t, target) in read!(cues, Vec<Cue>) {
                self.cue(t, target)
            }
        }
        let name = v["map"].as_str().unwrap_or("");
        if !matches!(name, "F05" | "F06") {
            if name == "D04" && self.name == "F06" && self.exterior.is_none() {
                self.exterior = Some(pts)
            }
            if name == "dark" {
                self.cues.clear();
                self.overflow = false;
                if self.sample > 0 {
                    self.ended = true
                }
            } else if name.is_empty() && self.sample == 0 {
                while self.cues.front().is_some_and(|x| x.1.is_none()) {
                    self.cues.pop_front();
                }
            }
            return Ok(Value::Null);
        }
        ensure!(
            self.exterior.is_none() || self.c.cfg.get("walk_proof").is_none(),
            "unexpected_field_reentry"
        );
        if name != self.name {
            self.enter(rom, name, pts)?
        }
        self.consume(rom, pts, read!(v["player_xz"], Option<Marker>))?;
        let mode = &self.c.cfg["continuations"];
        let mut trigger = mode == true || mode == "active" && self.sample > 0 && !self.ended;
        let pad = read!(self.c.cfg, "foot_margin", i64, 0);
        let mut sights = vec![];
        for obj in array(&v["objects"])? {
            let track = read!(obj["track"], usize);
            let first = *self.first.entry(track).or_insert(pts);
            let samples = read!(obj["samples"], usize);
            if samples < 2 || obj["species"].is_null() {
                continue;
            }
            trigger |= read!(obj, "new_configuration", bool, samples == 2);
            let [a, b, c, d] = relative_box(read!(obj["foot"], [f64; 2]));
            let span = if let (Some(px), Some(rect)) =
                (self.c.cfg["flat_camera"].get(name), obj.get("xywh"))
            {
                let px = read!(px, i64);
                ensure!(px >= 0, "negative camera allowance");
                let [x, _, w, _] = read!(rect, [i64; 4]);
                Some([x - px, x + w + px])
            } else {
                None
            };
            sights.push(Sight {
                species: read!(obj["species"], usize),
                relative: [a - pad, b + pad, c - pad, d + pad],
                first,
                track,
                span,
            })
        }
        if sights.is_empty() || !trigger {
            return Ok(Value::Null);
        }
        ensure!(self.sample > 0 && !self.ended, "missing_input");
        self.solve(rom, &sights)?;
        self.last = Some(pts);
        self.describe(&sights)
    }
    pub fn query(&mut self, rom: &Rom, v: &Value) -> Result<Value> {
        if v["op"] == "arrival" {
            return self.arrival(rom);
        }
        if self.blocked {
            return Ok(Value::Null);
        }
        let pts = read!(v["pts"], Time);
        if v["op"] == "cue" {
            self.cue(pts, read!(v["target"], Option<i64>));
            return Ok(Value::Null);
        }
        match self.observe(rom, v, pts) {
            Ok(x) => Ok(x),
            Err(e) => {
                self.blocked = true;
                Ok(
                    json!({"status":e,"previous_pts":self.last,"previous_count":self.bits.count(),"certified":false}),
                )
            }
        }
    }
}
fn joined(g: &mut Graph, m: &Model, lanes: &[Lane], sights: &[Sight]) -> Result<Vec<Lane>> {
    let mut out = vec![];
    let mut cache = Map::new();
    let mut count = 0;
    for l in lanes {
        let p = l.player.p;
        let key = (&l.rows, &l.pending, p);
        if let std::collections::btree_map::Entry::Vacant(e) = cache.entry(key) {
            let rows = g.join(m, &l.rows, &l.pending, p, sights)?;
            let entry = g.prior(&rows, true);
            e.insert((rows, entry));
        }
        let (rows, entry) = &cache[&key];
        if rows.is_empty() {
            continue;
        }
        count += rows.len();
        ensure!(count <= m.budget, "branch_budget");
        let mut sources = vec![];
        for (prev, b, w) in &l.sources {
            let valid = b & (entry >> *w);
            if !valid.is_zero() {
                sources.push((prev.clone(), valid, *w))
            }
        }
        ensure!(
            l.sources.is_empty() || !sources.is_empty(),
            "missing map predecessor"
        );
        out.push(Lane {
            pending: vec![],
            rows: rows.clone(),
            sources,
            entry: entry.clone(),
            ..l.clone()
        })
    }
    Ok(out)
}
