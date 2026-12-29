//! Offline pin_motion proposals. The beam ranks trajectories, never AT bits.
use super::*;
use field::{Pose, Tick};
use std::collections::VecDeque;
#[cfg(test)]
mod return_probe;
type Pin = [i64; 2];
type Box3 = [[i64; 2]; 3];
#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct Cue {
    pub f: i64,
    pub pin: Option<Pin>,
    pub scroll: Option<Pin>,
    pub angle: Option<i64>,
}
#[derive(Clone, Copy)]
struct State {
    player: Player,
    target: i64,
    running: bool,
}
impl State {
    fn entrance(p: Player) -> Self {
        Self {
            player: p,
            target: p.yaw,
            running: false,
        }
    }
    fn advance(self, cmd: Option<i64>, m: &Motion, ticks: i64, limit: i64) -> Self {
        let delta = |yaw: i64| {
            let d = self.target - yaw;
            if d.abs() <= TAU / 2 {
                d
            } else if d > 0 {
                d - TAU
            } else {
                d + TAU
            }
        };
        let turn = 0x324 * ticks;
        let yaw = (self.player.yaw + delta(self.player.yaw).clamp(-turn, turn)).rem_euclid(TAU);
        let bound = mul(limit, Q - (delta(yaw).abs() * Q + TAU / 4) / (TAU / 2));
        let v = self.player.speed;
        let p = along(self.player.p, m.face(yaw), v.clamp(0, bound) * ticks);
        let dv = 40 * ticks;
        let speed = if self.running {
            if v < limit { v + dv } else { limit.max(v - dv) }
        } else if v > 0 {
            v - dv
        } else {
            0
        };
        Self {
            player: Player { p, yaw, speed },
            target: cmd.unwrap_or(self.target).rem_euclid(TAU),
            running: cmd.is_some(),
        }
    }
    fn distance(self, other: State) -> i64 {
        length(horizontal(sub(self.player.p, other.player.p)))
    }
}
fn interval(p: i64, scale: i64) -> [i64; 2] {
    let low = p * Q - if p <= 0 { Q - 1 } else { 0 };
    let high = p * Q + if p >= 0 { Q - 1 } else { 0 };
    [
        (low * Q - Q / 2 + scale - 1).div_euclid(scale),
        ((high + 1) * Q - Q / 2 - 1).div_euclid(scale),
    ]
}
fn loss(before: State, after: State, prev: Option<Pin>, now: Option<Pin>, scale: i64) -> f64 {
    let Some(pin) = now else { return 0. };
    let residual = |p: State, v: Pin, i: usize| {
        let [lo, hi] = interval(v[i], scale);
        let x = p.player.p[i * 2];
        (lo - x).max(x - hi).max(0) as f64 * scale as f64 / (Q * Q) as f64
    };
    let err = [0, 1].map(|i| residual(after, pin, i));
    let mut cost = err.iter().map(|e| (e * e).min(4.)).sum::<f64>();
    if let Some(old) = prev {
        for i in 0..2 {
            if pin[i] != old[i] {
                cost += (residual(before, old, i).powi(2) + err[i].powi(2)).min(4.)
            }
        }
    }
    cost
}
fn blocks(cues: &[Cue]) -> Vec<(usize, usize, bool, bool)> {
    let mut out = vec![];
    let mut start = 0;
    while start < cues.len() {
        let touch = cues[start].angle.is_some();
        let mut end = start + 1;
        while end < cues.len() && cues[end].angle.is_some() == touch {
            end += 1
        }
        let mut prev = None;
        let mut first = start;
        let defer = !touch && end - start <= 12 && end < cues.len();
        for (j, c) in cues.iter().enumerate().take(end).skip(start) {
            if (touch && j > start && (j - start) % 32 == 0)
                || (!touch
                    && end - start > 12
                    && c.pin.is_some()
                    && prev.is_some()
                    && c.pin != prev)
            {
                out.push((first, j, touch, defer));
                first = j
            }
            if c.pin.is_some() {
                prev = c.pin
            }
        }
        out.push((first, end, touch, defer));
        start = end
    }
    out
}
#[derive(Clone)]
pub(crate) struct Path {
    pub parent: usize,
    start: i64,
    bias: i64,
    score: f64,
    poses: Vec<State>,
    commands: Vec<Option<i64>>,
    contact: Option<i64>,
}
fn diverse(mut paths: Vec<Path>, limit: usize, rank: impl Fn(&Path) -> f64) -> Vec<Path> {
    paths.sort_by_cached_key(|p| OrderedFloat(rank(p)));
    let mut seen = Set::new();
    let (mut selected, mut rest) = (vec![], vec![]);
    for p in paths {
        let key = (
            p.start,
            p.poses
                .iter()
                .step_by(32)
                .map(|s| (s.player.p[0] >> 9, s.player.p[2] >> 9))
                .collect::<Vec<_>>(),
        );
        if seen.insert(key) {
            selected.push(p);
            if selected.len() == limit {
                break;
            }
        } else {
            rest.push(p)
        }
    }
    selected.extend(rest.into_iter().take(limit - selected.len()));
    selected
}
struct Search<'a> {
    cues: Vec<Cue>,
    motion: &'a Motion,
    scale: i64,
    exit: Option<Box3>,
    cadence: Map<i64, i64>,
}
fn inside(p: Point, b: Box3) -> bool {
    p.iter().zip(b).all(|(&x, [l, r])| l <= x && x <= r)
}
impl Search<'_> {
    fn extend(&self, parent: &Path, begin: usize, end: usize, bias: i64, key: Option<i64>) -> Path {
        let mut path = parent.clone();
        let touch = self.cues[begin].angle.is_some();
        path.bias = bias;
        if touch {
            path.score += 0.025 * ((bias - parent.bias) as f64 / 64.).powi(2)
        } else if parent.commands.last().is_some_and(|&k| k != key) {
            path.score += 0.15
        }
        for j in begin..end {
            let c = &self.cues[j];
            let cmd = c.angle.map(|a| (a + bias).rem_euclid(TAU)).or(key);
            let ticks = *self.cadence.get(&c.f).unwrap_or(&2);
            let prev = *path.poses.last().unwrap();
            let next = if ticks == 0 {
                prev
            } else {
                prev.advance(cmd, self.motion, ticks, 393)
            };
            path.score += loss(
                prev,
                next,
                j.checked_sub(1).and_then(|i| self.cues[i].pin),
                c.pin,
                self.scale,
            );
            path.poses.push(next);
            path.commands.push(cmd);
            if self.exit.is_some_and(|b| inside(next.player.p, b)) {
                path.contact = Some(c.f);
                break;
            }
        }
        path
    }
    fn infer(
        &self,
        p: Player,
        biases: &[i64],
        width: usize,
        beam: usize,
        preview: usize,
    ) -> Result<(Vec<Path>, Value)> {
        self.resume(p, biases, width, beam, preview, vec![])
    }
    fn resume(
        &self,
        p: Player,
        biases: &[i64],
        width: usize,
        beam: usize,
        preview: usize,
        mut frontier: Vec<Path>,
    ) -> Result<(Vec<Path>, Value)> {
        let cues = &self.cues;
        ensure!(
            width > 0
                && width <= beam
                && !cues.is_empty()
                && !biases.is_empty()
                && cues
                    .windows(2)
                    .all(|w| w[0].f.checked_add(1) == Some(w[1].f)),
            "invalid pin samples or beam"
        );
        // Public pin_paths requests can supply arbitrary integers. Keep
        // products for inverse pixel bounds and angle differences in i64.
        ensure!(
            cues.iter().all(|c| c.f.unsigned_abs() < 1 << 53
                && c.angle.is_none_or(|a| i32::try_from(a).is_ok())
                && c.pin
                    .is_none_or(|p| p.iter().all(|v| i32::try_from(*v).is_ok())))
                && biases.iter().all(|a| i32::try_from(*a).is_ok()),
            "invalid pin coordinate, frame or angle"
        );
        let origin = State::entrance(p);
        let ray = cues
            .iter()
            .position(|c| c.angle.is_some())
            .unwrap_or(cues.len());
        ensure!(
            preview == 0 || self.exit.is_none() && ray == cues.len(),
            "pad preview requires a pad-only clip without exit search"
        );
        let continuing = !frontier.is_empty();
        let mut done = vec![];
        let mut completed_bytes = 0;
        let (mut expanded, mut pruned) = (0, 0);
        for (first, end, touch, defer) in blocks(cues) {
            let mut candidates = vec![];
            for i in first..end.min(ray + 6).min(if continuing { 0 } else { 12 }) {
                let idle = (0..i)
                    .map(|j| {
                        loss(
                            origin,
                            origin,
                            j.checked_sub(1).and_then(|k| cues[k].pin),
                            cues[j].pin,
                            self.scale,
                        )
                    })
                    .sum();
                frontier.push(Path {
                    parent: 0,
                    start: cues[i].f,
                    bias: 0,
                    score: idle,
                    poses: vec![origin],
                    commands: vec![],
                    contact: None,
                })
            }
            let mut candidate_bytes = 0;
            for parent in frontier {
                let i = first.max((parent.start - cues[0].f) as usize);
                let choices: Vec<_> = if touch {
                    biases
                        .iter()
                        .filter(|&&b| {
                            parent.commands.is_empty()
                                || cues[first - 1].angle.is_none()
                                || b.abs_diff(parent.bias) <= 64
                        })
                        .map(|&b| (b, None))
                        .collect()
                } else {
                    self.motion
                        .dpad
                        .iter()
                        .copied()
                        .map(Some)
                        .chain([None])
                        .filter(|k| continuing || !parent.commands.is_empty() || k.is_some())
                        .map(|k| (parent.bias, k))
                        .collect()
                };
                for (b, key) in choices {
                    let child = self.extend(&parent, i, end, b, key);
                    expanded += 1;
                    let bytes = child.poses.capacity() * size_of::<State>()
                        + child.commands.capacity() * size_of::<Option<i64>>();
                    if let Some(f) = child.contact {
                        if !cues
                            .iter()
                            .skip((f - cues[0].f) as usize + 9)
                            .any(|c| c.pin.is_some())
                        {
                            completed_bytes += bytes;
                            done.push(child)
                        }
                    } else {
                        candidate_bytes += bytes;
                        candidates.push(child)
                    }
                    // Deferred pad hypotheses are not pruned at this block.
                    // Reject over-budget input rather than silently truncating it.
                    ensure!(
                        completed_bytes + candidate_bytes <= 256 * 1024 * 1024,
                        "pin_search_budget"
                    );
                }
            }
            let n = candidates.len();
            frontier = if preview > 0 && end < cues.len() {
                diverse(candidates, beam, |p| {
                    self.extend(
                        p,
                        end,
                        end.saturating_add(preview).min(cues.len()),
                        p.bias,
                        *p.commands.last().unwrap(),
                    )
                    .score
                })
            } else if defer {
                candidates
            } else {
                diverse(candidates, beam, |p| p.score)
            };
            pruned += n - frontier.len()
        }
        if self.exit.is_some() {
            frontier = done
        }
        let dropped = frontier.len().saturating_sub(width);
        Ok((
            diverse(frontier, width, |p| p.score),
            json!({"expanded":expanded,"beam_dropped":pruned,"output_dropped":dropped}),
        ))
    }
    fn ticks(&self, path: &Path, z: &Zone, size: usize) -> Vec<Tick> {
        let leader = path.poses[0];
        let mut line: Vec<_> = (1..size)
            .map(|_| Follower {
                state: leader,
                trail: VecDeque::new(),
                limit: 393,
            })
            .collect();
        let home = (0..z.nodes.len())
            .min_by_key(|&i| sq(sub(leader.player.p, z.nodes[i].pos())))
            .unwrap();
        let mut prev = Pose {
            xyz: leader.player.p,
            facing: self.motion.face(leader.player.yaw),
            home,
            party: line.iter().map(|x| x.state.player.p).collect(),
        };
        let mut after = path.poses[1..].to_vec();
        if path.contact.is_some() {
            for _ in 0..8 {
                after.push(after.last().unwrap().advance(None, self.motion, 2, 393))
            }
        }
        let mut ticks = vec![];
        for (i, &state) in after.iter().enumerate() {
            let f = path.start + i as i64;
            let active = path.contact.is_none_or(|k| f <= k);
            let k = if active {
                *self.cadence.get(&f).unwrap_or(&2)
            } else {
                2
            };
            if k == 0 {
                continue;
            }
            let mut ahead = state;
            for member in &mut line {
                member.step(ahead, self.motion, k);
                ahead = member.state
            }
            let xyz = state.player.p;
            let pose = Pose {
                xyz,
                facing: self.motion.face(state.player.yaw),
                home: z.node_at(xyz),
                party: line.iter().map(|x| x.state.player.p).collect(),
            };
            let ms = if k == 3 { 50 } else { 33 };
            ticks.push(Tick {
                pts: OrderedFloat(f as f64),
                pose: pose.clone(),
                tod: 1,
                true_ms: ms,
                effective_ms: ms,
                ticks: k,
                pickup: vec![0],
                generate: active,
                move_: true,
                register: true,
                before: Some(prev),
                zone: 0,
                retainers: None,
                wall_slots: vec![],
            });
            prev = pose
        }
        ticks
    }
}
struct Follower {
    state: State,
    trail: VecDeque<State>,
    limit: i64,
}
impl Follower {
    fn step(&mut self, ahead: State, m: &Motion, k: i64) {
        let mut p = self.state.advance(None, m, k, self.limit);
        if self.trail.is_empty() {
            if ahead.player.p == p.player.p {
                self.state = p;
                return;
            }
            self.trail.push_back(ahead)
        }
        if ahead.distance(*self.trail.back().unwrap()) > 0x800 {
            self.trail.push_back(ahead);
            if self.trail.len() == 17 {
                self.trail = VecDeque::from([ahead])
            }
        }
        let pending = self.trail.len() - 1;
        self.limit = if pending > 2 {
            0x24d
        } else if pending <= 1 {
            0x9d
        } else {
            393
        };
        if pending > 0 || ahead.distance(p) > 0x800 + 0xb33 {
            let target = self.trail[0];
            p.target = m.bearing(unit(horizontal(sub(target.player.p, p.player.p))));
            p.running = true;
            if pending > 0 && target.distance(p) <= 0x800 {
                self.trail.pop_front();
            }
        }
        self.state = p
    }
}
pub fn clock_cells(z: &Zone, inc: impl IntoIterator<Item = i64>) -> Result<Vec<[i64; 2]>> {
    let mut thresholds = Set::from([1000]);
    thresholds.extend(
        z.groups
            .iter()
            .filter(|g| g.delay > 1)
            .map(|g| 1000 * g.delay),
    );
    let mut cuts = Set::from([0, 1000]);
    let mut elapsed = 0;
    for d in inc {
        ensure!((0..=50).contains(&d), "invalid generator increment");
        elapsed += d;
        cuts.extend(
            thresholds
                .iter()
                .map(|t| t - elapsed)
                .filter(|x| (1..1000).contains(x)),
        )
    }
    Ok(cuts
        .iter()
        .zip(cuts.iter().skip(1))
        .map(|(&x, &y)| [x, y - 1])
        .collect())
}
fn entry(rom: &Rom, name: &str, kind: Option<&str>) -> Result<Player> {
    let key = match (name, kind) {
        ("F05", Some("walk")) => "M03>F05",
        ("F05", Some("zoom")) | (_, None) => name,
        ("F06" | "D04M02", Some("walk")) => name,
        _ => return Err("unsupported entry".into()),
    };
    rom.entries
        .get(key)
        .copied()
        .ok_or_else(|| "missing entry".into())
}
pub struct Passage {
    pub lanes: Vec<Vec<Tick>>,
    pub paths: Vec<Path>,
    pub report: Value,
}
pub fn passage(
    rom: &Rom,
    name: &str,
    kind: &str,
    cues: &[Cue],
    scale: i64,
    z: &Zone,
) -> Result<Passage> {
    let east = name == "F05";
    let k = if east { "F05>F06" } else { "F06>D04" };
    let exit = read!(atlas::data()["walk_edges"][k]["exit_box_q12"], Box3);
    let search = Search {
        cues: cues.to_vec(),
        motion: &rom.motion,
        scale,
        exit: east.then_some(exit),
        cadence: Map::new(),
    };
    let (paths, stats) = search.infer(
        entry(rom, name, Some(kind))?,
        &(-128..=128).step_by(32).collect::<Vec<_>>(),
        8,
        48,
        0,
    )?;
    ensure!(!paths.is_empty(), "no_ranked_exit_path");
    let mut lanes = vec![];
    let mut proposals = vec![];
    for p in &paths {
        let seq = search.ticks(p, z, 1);
        ensure!(
            east || !seq.iter().any(|t| inside(t.pose.xyz, exit)),
            "unexpected_west_exit"
        );
        proposals.push(json!({"start":p.start,"cost":p.score,"contact":p.contact,"bias":p.bias}));
        lanes.push(seq);
    }
    Ok(Passage {
        lanes,
        paths,
        report: json!({"stats":stats,"paths":proposals}),
    })
}
// pin_hall.tail: use the latched command and velocity of this exact west lane.
// The contact frame still generates; only old actors move during the fade.
pub fn west_tail(
    rom: &Rom,
    z: &Zone,
    path: &Path,
    cues: &[Cue],
    scale: i64,
) -> Result<(Vec<Tick>, i64, i64)> {
    let cut = cues.first().ok_or("unexpected_west_cut")?;
    ensure!(
        path.start + path.commands.len() as i64 - 1 == cut.f,
        "disconnected pin lane"
    );
    let angle = cut.angle.ok_or("unexpected_west_cut")?;
    let cmd = path
        .commands
        .last()
        .copied()
        .flatten()
        .ok_or("missing_exit_lane")?;
    let bias = (cmd - angle + TAU / 2).rem_euclid(TAU) - TAU / 2;
    ensure!(bias.abs() <= 128, "missing_exit_lane");
    let exit = read!(atlas::data()["walk_edges"]["F06>D04"]["exit_box_q12"], Box3);
    let mut p = *path.poses.last().unwrap();
    let mut tail = Path {
        parent: 0,
        start: cut.f + 1,
        bias,
        score: 0.,
        poses: vec![p],
        commands: vec![],
        contact: None,
    };
    let mut error = None;
    for c in &cues[1..] {
        ensure!(c.f == cut.f + tail.poses.len() as i64, "missing_sample");
        let command = c.angle.map_or(rom.motion.dpad[0], |a| a + bias);
        p = p.advance(Some(command), &rom.motion, 2, 393);
        if let Some(pin) = c.pin {
            for i in 0..2 {
                let d = (mul(p.player.p[i * 2], scale) / Q - pin[i]).abs();
                error = Some(error.unwrap_or(0).max(d));
            }
        }
        if inside(p.player.p, exit) {
            ensure!(c.f + 8 <= cues.last().unwrap().f, "west_tail_incomplete");
            ensure!(error.is_some_and(|e| e <= 3), "west_pin_mismatch");
            p.running = false;
            tail.contact = Some(c.f);
            tail.poses.push(p);
            let search = Search {
                motion: &rom.motion,
                cues: vec![],
                scale,
                exit: None,
                cadence: Map::new(),
            };
            let mut ticks = search.ticks(&tail, z, 1);
            let prev = ticks[0].before.as_mut().unwrap();
            prev.home = z.node_at(prev.xyz);
            return Ok((ticks, c.f, error.unwrap()));
        }
        tail.poses.push(p);
    }
    Err("west_tail_incomplete".into())
}
// A block starts with the exact latched command, velocity and Q12 pose
// of its parent. Only the first block can propose a delayed start.
pub(crate) fn hall_block(
    rom: &Rom,
    z: &Zone,
    cues: Vec<Cue>,
    scale: i64,
    parents: &Map<usize, Path>,
) -> Result<Vec<(Path, Vec<Tick>)>> {
    let first = cues.first().ok_or("missing_hall_pins")?.f;
    let frontier = parents
        .iter()
        .map(|(&parent, p)| Path {
            parent,
            start: first,
            bias: p.bias,
            score: p.score,
            poses: vec![*p.poses.last().unwrap()],
            commands: vec![],
            contact: None,
        })
        .collect();
    let search = Search {
        cues,
        motion: &rom.motion,
        scale,
        exit: None,
        cadence: Map::new(),
    };
    let (paths, _) = search.resume(
        entry(rom, "D04M02", Some("walk"))?,
        &[0],
        8,
        48,
        6,
        frontier,
    )?;
    ensure!(!paths.is_empty(), "no_hall_trajectory");
    Ok(paths
        .into_iter()
        .map(|p| {
            let mut seq = search.ticks(&p, z, 1);
            if !parents.is_empty() {
                let prev = seq[0].before.as_mut().unwrap();
                prev.home = z.node_at(prev.xyz);
            }
            (p, seq)
        })
        .collect())
}
pub fn hall(rom: &Rom, z: &Zone, mut cues: Vec<Cue>, scale: i64) -> Result<Vec<Vec<Tick>>> {
    // Map-hidden intervals contain no field ticks under the pause hypothesis.
    // Keep original absolute labels for all actor births and observations.
    let frames: Vec<_> = cues
        .iter_mut()
        .enumerate()
        .map(|(i, c)| std::mem::replace(&mut c.f, i as i64))
        .collect();
    ensure!(
        cues.iter().filter(|c| c.pin.is_some()).count() >= 3,
        "missing_hall_pins"
    );
    let search = Search {
        cues,
        motion: &rom.motion,
        scale,
        exit: None,
        cadence: Map::new(),
    };
    let (paths, _) = search.infer(entry(rom, "D04M02", Some("walk"))?, &[0], 8, 48, 6)?;
    ensure!(!paths.is_empty(), "no_hall_trajectory");
    Ok(paths
        .iter()
        .map(|p| {
            let mut ticks = search.ticks(p, z, 1);
            for t in &mut ticks {
                t.pts = OrderedFloat(frames[t.pts.0 as usize] as f64);
            }
            ticks
        })
        .collect())
}
pub fn infer(rom: &Rom, v: &Value) -> Result<Value> {
    let name = text(&v["map"])?;
    let zone = match name {
        "F05" => 20005,
        "F06" => 20006,
        "D04M02" => 7402,
        _ => return Err("unsupported map".into()),
    };
    let z = rom.zone(zone)?;
    let p = entry(rom, name, v["entry"].as_str())?;
    let scale = rom::maps::maps(rom)?[name].scale;
    let exit = if read!(v, "exit", bool, name == "F05") {
        ensure!(rom.sha1 == atlas::data()["rom_sha1"], "atlas mismatch");
        let k = if name == "F05" { "F05>F06" } else { "F06>D04" };
        Some(read!(atlas::data()["walk_edges"][k]["exit_box_q12"], Box3))
    } else {
        None
    };
    let cadence = read!(v,"cadence",Map<i64,i64>,Map::new());
    ensure!(
        cadence.values().all(|k| (0..=3).contains(k)),
        "invalid cadence"
    );
    let size = read!(v, "party_size", usize, 1);
    ensure!((1..=4).contains(&size), "invalid party size");
    let search = Search {
        cues: read!(v["cues"], Vec<Cue>),
        motion: &rom.motion,
        scale,
        exit,
        cadence,
    };
    let biases = read!(v, "biases", Vec<i64>, (-128..=128).step_by(32).collect());
    let beam = read!(v, "beam", usize, 64);
    ensure!(
        search.cues.len() <= 3600 && beam <= 1024 && biases.len() <= 256,
        "pin_search_budget"
    );
    let (paths, stats) = search.infer(
        p,
        &biases,
        read!(v, "width", usize, 12),
        beam,
        read!(v, "pad_preview", usize, 0),
    )?;
    let mut out = vec![];
    for path in paths {
        let ticks = search.ticks(&path, &z, size);
        let cells = clock_cells(&z, ticks.iter().map(|t| t.true_ms))?;
        out.push(json!({
            "start":path.start,"bias":path.bias,"cost":path.score,"contact":path.contact,
            "commands":path.commands,"ticks":ticks,"clock_cells":cells,
            "poses":path.poses[1..].iter().map(|p|[p.player.p[0],p.player.p[2]]).collect::<Vec<_>>()
        }))
    }
    Ok(json!({"stats":stats,"paths":out,"certified":false,"offline":true}))
}
