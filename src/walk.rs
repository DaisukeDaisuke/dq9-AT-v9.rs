//! player/approach.py, lag_retry.py and the normal solo walk handoff.
use super::*;
use field::*;
use ledger::Sweep;
use rom::Profiles;
use slide::*;
pub type Marker = [[i64; 2]; 2];
pub type Cue = (Time, Option<i64>);
#[derive(Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Path {
    pub phase: usize,
    pub home_rule: String,
    pub start_ms: i64,
    pub profile: usize,
    pub yaw_offset: i64,
    pub cue_offset: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lag: Option<(usize, usize)>,
}
#[derive(Clone)]
pub enum Clock {
    Quiet(i64),
    Phase(Sweep),
}
pub struct Setup {
    pub cfg: Value,
    pub profiles: Profiles,
    pub window: Value,
    pub max_calls: Option<i64>,
    pub budget: usize,
    pub tod: usize,
}
impl Setup {
    pub fn scan(&self, c: &mut Clock, ms: i64) -> Result<Vec<usize>> {
        match c {
            Clock::Quiet(used) => {
                ensure!(
                    (0..=50).contains(&ms) && *used + 50 <= read!(self.window["safe_for_ms"], i64),
                    "pickup_clock_unresolved"
                );
                ensure!(
                    self.max_calls.is_none_or(|cap| *used / 50 < cap),
                    "pickup_call_bound_unresolved"
                );
                *used += 50;
                Ok(vec![0])
            }
            Clock::Phase(s) => {
                let spec = &self.cfg["sweep"];
                let full = read!(spec["full"][s.index.to_string()], Option<bool>);
                let default = json!([0, 1]);
                s.tick(
                    &self.profiles,
                    ms,
                    full,
                    Some(spec.get("special").unwrap_or(&default)),
                )
                .map_err(|_| "pickup_history".into())
            }
        }
    }
    pub fn exit(&self, name: &str) -> Result<Option<[[i64; 2]; 3]>> {
        if self.cfg.get("walk_proof").is_none() {
            return Ok(None);
        }
        let k = if name == "F05" { "F05>F06" } else { "F06>D04" };
        Ok(Some(read!(
            atlas::data()["walk_edges"][k]["exit_box_q12"],
            [[i64; 2]; 3]
        )))
    }
}
#[derive(Clone)]
pub struct Lane {
    pub path: Path,
    pub player: Player,
    pub home: usize,
    pub index: usize,
    pub elapsed: i64,
    pub pending: Vec<Tick>,
    pub clock: Clock,
    pub rows: Rows,
    pub sources: Vec<(Path, Bits, usize)>,
    pub entry: Bits,
    pub exit: Option<[[i64; 2]; 3]>,
    pub contact: Option<(Time, usize)>,
    pub fade: i64,
    pub target: i64,
}
impl Lane {
    pub fn inside(&self, m: Marker, margin: i64) -> bool {
        [self.player.p[0], self.player.p[2]]
            .into_iter()
            .zip(m)
            .all(|(x, [a, b])| a - margin <= x && x <= b + margin)
    }
    fn timing(&self, c: &Setup, index: usize) -> Result<(i64, i64, i64)> {
        let base = &c.cfg["profiles"][self.path.profile];
        let patch = &base["changes"][index.to_string()];
        let dt = read!(patch, "true_ms", i64, read!(base["true_ms"], i64));
        let effective = read!(
            patch,
            "effective_ms",
            i64,
            read!(base, "effective_ms", i64, dt)
        );
        let ticks = read!(patch, "ticks", i64, read!(base["ticks"], i64));
        Ok((dt, effective, ticks))
    }
    pub fn step(
        &mut self,
        c: &Setup,
        motion: &Motion,
        z: &Zone,
        pts: Time,
        goal: i64,
    ) -> Result<()> {
        let p = &self.path;
        let change = &c.cfg["profiles"][p.profile]["changes"][self.index.to_string()];
        let (dt, effective, ticks) = if p.lag.is_some_and(|x| x.0 == self.index) {
            (50, 50, 3)
        } else {
            self.timing(c, self.index)?
        };
        ensure!(
            (0..=3).contains(&ticks) && (0..=50).contains(&dt),
            "invalid timing hypothesis"
        );
        let mut target = (goal + p.yaw_offset + p.cue_offset).rem_euclid(TAU);
        let loading = self.contact.is_some();
        let mut run = true;
        let mut before = None;
        if self.exit.is_some() {
            before = Some(Pose {
                xyz: self.player.p,
                facing: motion.face(self.player.yaw),
                home: self.home,
                party: vec![],
            });
            let command = target;
            target = self.target;
            run = self.index > 0 && !loading;
            if loading {
                ensure!((0..=50).contains(&effective), "source_fade_unresolved");
                self.fade += effective
            } else {
                self.target = command
            }
        }
        self.player = motion.step(self.player, Some(target), ticks, run);
        let xyz = self.player.p;
        self.home = match p.home_rule.as_str() {
            "retain" => self.home,
            "global" => z.node_at(xyz),
            "adjacent" => {
                let distance = |i: usize| length(sub(z.nodes[i].pos(), xyz));
                let base = distance(self.home);
                z.nodes[self.home]
                    .adj
                    .iter()
                    .rev()
                    .copied()
                    .find(|&i| distance(i) < base)
                    .unwrap_or(self.home)
            }
            _ => return Err("unknown player node rule".into()),
        };
        let enabled = self.elapsed >= -p.start_ms;
        self.pending.push(Tick {
            pts,
            pose: Pose {
                xyz,
                facing: motion.face(self.player.yaw),
                home: self.home,
                party: vec![],
            },
            tod: read!(change, "tod", usize, c.tod),
            true_ms: dt,
            effective_ms: effective,
            ticks,
            pickup: if !loading && read!(change, "scan", bool, true) {
                c.scan(&mut self.clock, effective)?
            } else {
                vec![0]
            },
            generate: !loading && read!(change, "generate", bool, enabled),
            move_: read!(change, "move", bool, true),
            register: read!(change, "register", bool, true),
            before,
            zone: 0,
            retainers: None,
            wall_slots: vec![],
        });
        self.index += 1;
        self.elapsed += dt;
        if !loading
            && self
                .exit
                .is_some_and(|b| b.iter().zip(xyz).all(|([lo, hi], x)| *lo <= x && x <= *hi))
        {
            self.contact = Some((pts, self.index))
        }
        Ok(())
    }
}
#[derive(Default)]
pub struct Retry {
    pub start: usize,
    pub left: Vec<Lane>,
    pub cues: Vec<(Time, i64)>,
    pub markers: Map<usize, Vec<Marker>>,
    pub reports: Vec<Value>,
    pub window: usize,
    pub budget: usize,
}
impl Retry {
    pub fn save(&mut self, lanes: &[Lane], sample: usize) {
        self.start = sample;
        self.cues.clear();
        self.markers.clear();
        self.left = if self.window == 0 {
            vec![]
        } else {
            lanes
                .iter()
                .filter(|l| l.path.lag.is_none())
                .cloned()
                .collect()
        }
    }
    pub fn alternatives(
        &self,
        c: &Setup,
        motion: &Motion,
        z: &Zone,
    ) -> Result<(Vec<Lane>, usize, usize)> {
        let (mut trials, mut work) = (0, 0);
        let mut out = vec![];
        let margin = read!(c.cfg["marker_margin"], i64);
        for lane in &self.left {
            let p = &lane.path;
            let n = (self.cues.len() + usize::from(self.start % 2 == p.phase)) / 2;
            for index in (lane.index + n.saturating_sub(self.window)..lane.index + n).rev() {
                let (dt, eff, ticks) = lane.timing(c, index)?;
                if !matches!(dt, 33 | 34) || ticks != 2 || eff != dt {
                    continue;
                }
                for slip in 0..=1 {
                    trials += 1;
                    work += n.max(1) * (1 + lane.rows.len());
                    ensure!(work <= self.budget, "lag_budget");
                    let mut alt = lane.clone();
                    alt.path.lag = Some((index, slip));
                    alt.path.phase ^= slip;
                    let first = self.start + usize::from(self.start % 2 != p.phase);
                    let mut valid = true;
                    for (j, &(pts, goal)) in self.cues.iter().enumerate() {
                        let sample = self.start + j;
                        let due = first
                            + 2 * (alt.index - lane.index)
                            + slip * usize::from(alt.index >= index);
                        if sample == due {
                            alt.step(c, motion, z, pts, goal)?
                        }
                        if self
                            .markers
                            .get(&(sample + 1))
                            .is_some_and(|ms| ms.iter().any(|m| !alt.inside(*m, margin)))
                        {
                            valid = false;
                            break;
                        }
                    }
                    if valid && alt.index > index {
                        out.push(alt)
                    }
                }
            }
        }
        Ok((out, trials, work))
    }
}
pub fn inspect(c: &Setup, name: &str, lanes: &[Lane]) -> Result<Value> {
    let east = name == "F05";
    let leg = &c.cfg["walk_proof"][if east { "F05>F06" } else { "F06>first_shrine" }];
    let wait = read!(leg["stage2_wait_ms"], Option<i64>);
    ensure!(wait.is_none_or(|x| x >= 0), "invalid wait");
    let loads = if east {
        atlas::load(&json!({"key":"F06","uncollected":read!(leg,"uncollected",bool,false)}))?["draws"].clone()
    } else {
        atlas::data()["first_shrine"]["load_draws"].clone()
    };
    let (mut contacts, mut tails, mut states, mut fades) =
        (Set::new(), Set::new(), Set::new(), Set::new());
    let mut oldest = 0;
    let mut safe_wait = None;
    let gate = &atlas::data()["walk_costs"]["wait_gate"];
    let limit = read!(gate["max_wait_age_plus_remaining_effective_ms"], i64);
    for lane in lanes {
        let (pts, index) = lane.contact.ok_or("exit_not_reached")?;
        ensure!((0..250).contains(&lane.fade), "source_fade_unresolved");
        contacts.insert(pts);
        tails.insert(lane.index - index);
        fades.insert(lane.fade);
        for f in lane.rows.keys() {
            for a in &f.actors {
                states.insert(a.state);
                let age = if a.state == 1 { f.ms - a.since } else { 0 };
                oldest = oldest.max(age);
                let allowed = limit - age - 349 + lane.fade;
                safe_wait = Some(allowed.min(safe_wait.unwrap_or(allowed)))
            }
        }
    }
    ensure!(!contacts.is_empty(), "missing_exit_support");
    let applicable = states.is_subset(&read!(gate["allowed_states_at_cut"], Set<usize>));
    if !applicable {
        safe_wait = None
    }
    let cleared = states.is_empty() || safe_wait.zip(wait).is_some_and(|(a, b)| b <= a);
    let mut total = Value::Null;
    let status = if !cleared {
        "old_motion_unresolved"
    } else if leg["other_draws"].is_null() {
        "unknown_entry_consumption"
    } else {
        let other = draws(&leg["other_draws"])?;
        total = json!(
            draws(&loads)?
                .into_iter()
                .flat_map(|m| other.iter().map(move |d| d + m))
                .collect::<Set<_>>()
        );
        "conditional"
    };
    Ok(json!({
        "status":status,"contact_pts":contacts,"post_contact_updates":tails,"old_states":states,
        "safe_remaining_ms":(applicable&&!states.is_empty()).then_some(limit-oldest),
        "modeled_fade_ms":fades,"safe_stage2_wait_ms":safe_wait,"stage2_wait_ms":wait,
        "remaining_old_draws":cleared.then_some(0),"load_draws":loads,
        "other_draws":leg["other_draws"],"after_tail_draws":total
    }))
}
