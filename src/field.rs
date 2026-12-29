//! Physical part of a clocked field vertex. Draw offsets live on DAG edges.
use super::*;
fn dt() -> i64 {
    33
}
fn two() -> i64 {
    2
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pose {
    pub xyz: Point,
    pub facing: Point,
    pub home: usize,
    #[serde(default)]
    pub party: Vec<Point>,
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tick {
    pub pts: Time,
    #[serde(flatten)]
    pub pose: Pose,
    pub tod: usize,
    #[serde(default = "dt")]
    pub true_ms: i64,
    #[serde(default = "dt")]
    pub effective_ms: i64,
    #[serde(default = "two")]
    pub ticks: i64,
    #[serde(default = "zeros")]
    pub pickup: Vec<usize>,
    #[serde(default = "yes")]
    pub generate: bool,
    #[serde(default = "yes", rename = "move")]
    pub move_: bool,
    #[serde(default = "yes")]
    pub register: bool,
    pub before: Option<Pose>,
    #[serde(default)]
    pub zone: usize,
    pub retainers: Option<Vec<Point>>,
    #[serde(default)]
    pub wall_slots: Vec<usize>,
}
impl Tick {
    pub fn pre(&self) -> &Pose {
        self.before.as_ref().unwrap_or(&self.pose)
    }
    pub fn validate(&self, z: &Zone) -> Result<()> {
        ensure!(
            self.pose.home < z.nodes.len()
                && self.pre().home < z.nodes.len()
                && (0..=50).contains(&self.true_ms)
                && (0..=i32::MAX as i64).contains(&self.effective_ms)
                && (0..=3).contains(&self.ticks),
            "invalid field update"
        );
        alternatives(&self.pickup)?;
        Ok(())
    }
    pub fn elapsed(&self) -> i64 {
        if self.move_ { self.effective_ms } else { 0 }
    }
    pub fn delta(&self) -> i64 {
        if self.generate { self.true_ms } else { 0 }
    }
    pub fn outside(&self, p: Point, state: usize) -> bool {
        if !self.move_ || matches!(state, 8 | 9) || (0xa08d..=0xa221).contains(&self.zone) {
            return false;
        }
        let near = |a: &Point| sub(p, *a).iter().all(|d| d.abs() <= 0x19000);
        if let Some(r) = &self.retainers {
            !r.iter().any(near)
        } else {
            !near(&self.pose.xyz) && !self.pose.party.iter().any(near)
        }
    }
}
#[derive(Clone, Default, Eq, PartialEq, Ord, PartialOrd)]
pub struct Monster {
    pub birth: usize,
    pub held: usize,
    pub group: usize,
    pub born: Time,
    pub pos: Point,
    pub facing: Point,
    pub state: usize,
    pub since: i64,
    pub awake: i64,
    pub first: bool,
    pub goal: Point,
    pub speed: i64,
    pub seen: usize,
    pub tracks: Vec<usize>,
    pub slot: usize,
    pub recover: bool,
    pub yaw: i64,
    pub prohibited: bool,
    pub alpha: i64,
    pub fade_from: i64,
}
#[derive(Clone, Default, Eq, PartialEq, Ord, PartialOrd)]
pub struct Field {
    pub clock: i64,
    pub ms: i64,
    pub actors: Vec<Monster>,
    pub retired: Set<usize>,
    pub scales: Scales,
}
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct Sight {
    pub species: usize,
    pub relative: [i64; 4],
    pub first: Time,
    pub track: usize,
    pub span: Option<[i64; 2]>,
}
impl Sight {
    pub fn covers(&self, p: Point, xyz: Point, r: i64) -> bool {
        let [x, _, z] = sub(p, xyz);
        let [a, b, c, d] = self.relative;
        a - r <= x && x <= b + r && c - r <= z && z <= d + r
    }
}
// foot_domain.py: nondominated rational cuts on a common camera scale.
#[derive(Clone, Default, Eq, PartialEq, Ord, PartialOrd)]
pub struct Scales([Vec<Point>; 2]);
fn greater(a: Point, b: Point) -> bool {
    a[1] as i128 * b[2] as i128 > b[1] as i128 * a[2] as i128
}
impl Scales {
    pub fn intersect(&mut self, [x, _, z]: Point, span: Option<[i64; 2]>) -> bool {
        let Some([l, r]) = span else { return true };
        if x == 0 {
            return l <= 128 && 128 <= r;
        }
        let (lo, hi) = if x > 0 {
            (l - 128, r - 128)
        } else {
            (128 - r, 128 - l)
        };
        let low = [z, lo, x.abs()];
        let high = [z, hi, x.abs()];
        if hi <= 0
            || self.0[0].iter().any(|&q| q[0] <= z && greater(q, high))
            || self.0[1].iter().any(|&q| q[0] >= z && greater(low, q))
        {
            return false;
        }
        for (i, point) in [low, high].into_iter().enumerate() {
            if i == 0 && lo <= 0 {
                continue;
            }
            let dominates = |a: Point, b: Point| {
                if i == 0 {
                    a[0] <= b[0] && !greater(b, a)
                } else {
                    a[0] >= b[0] && !greater(a, b)
                }
            };
            if !self.0[i].iter().any(|&q| dominates(q, point)) {
                self.0[i].retain(|&q| !dominates(point, q));
                self.0[i].push(point)
            }
        }
        true
    }
}
pub type Rule = [usize; 5];
pub struct Model<'a> {
    pub tape: &'a Tape,
    pub z: &'a Zone,
    pub rules: &'a Map<usize, Rule>,
    pub motion: Option<&'a Motion>,
    pub high: bool,
    pub budget: usize,
    pub species: Map<(usize, usize), Bits>,
}
impl<'a> Model<'a> {
    pub fn new(
        tape: &'a Tape,
        z: &'a Zone,
        rules: &'a Map<usize, Rule>,
        motion: Option<&'a Motion>,
        high: bool,
        budget: usize,
    ) -> Self {
        let mut species = Map::new();
        for g in &z.groups {
            for &(s, w) in &g.entries {
                if w > 0 {
                    species.insert((g.id, s), tape.species(g, s));
                }
            }
        }
        Self {
            tape,
            z,
            rules,
            motion,
            high,
            budget,
            species,
        }
    }
    pub fn register(
        &self,
        f: &mut Field,
        t: &Tick,
        n: usize,
        group: usize,
        pos: Point,
        s: Option<&Sight>,
    ) -> Monster {
        let slot = f
            .actors
            .iter()
            .enumerate()
            .position(|(i, a)| a.slot != i)
            .unwrap_or(f.actors.len());
        let face = unit(sub(t.pre().xyz, pos));
        let yaw = self.motion.map_or(0, |m| m.bearing(face));
        let facing = self
            .motion
            .map_or_else(|| unit(horizontal(face)), |m| m.face(yaw));
        let a = Monster {
            birth: n,
            held: n,
            group,
            born: t.pts,
            pos,
            facing,
            since: f.ms,
            slot,
            yaw,
            first: true,
            alpha: 31,
            seen: s.map_or(0, |s| s.species),
            tracks: s.map(|s| vec![s.track]).unwrap_or_default(),
            ..Default::default()
        };
        f.actors.insert(slot, a.clone());
        f.clock = 0;
        a
    }
    fn travel(&self, a: &mut Monster, t: &Tick) {
        let face = if a.state == 7 {
            a.facing
        } else {
            unit(sub(a.goal, a.pos))
        };
        if let Some(m) = self.motion {
            let target = m.bearing(face);
            let turn = if a.state == 4 { 0x97 } else { 0x328 };
            let (yaw, delta) = m.travel(a.yaw, target, a.speed, turn, t.ticks);
            a.yaw = yaw;
            a.pos[0] += delta[0];
            a.pos[2] += delta[2];
            if a.state != 7 {
                a.facing = m.face(target)
            }
        } else {
            a.facing = unit(horizontal(face));
            a.pos = along(a.pos, a.facing, a.speed * t.ticks)
        }
    }
    fn normal(&self, a: &Monster, f: &Field, bits: &Bits, rule: Rule) -> Result<Moves> {
        let [mode, speed, ..] = rule;
        ensure!((1..=5).contains(&mode), "movement_mode");
        let mut options = vec![];
        let mut target = a.held;
        if a.recover && mode != 2 {
            target = self.z.nearest(a.pos);
            if target == 0 {
                target = self
                    .z
                    .nodes
                    .iter()
                    .position(|n| n.id == 0)
                    .ok_or("invalid_recovery_node")?
            }
        } else if !a.first || mode == 2 {
            let attr = self.z.groups.iter().find(|g| g.id == a.group).unwrap().attr;
            for &n in &self.z.nodes[a.held].adj {
                let b = self.z.nodes[n].attr;
                if !f.actors.iter().any(|x| x.held == n) && (b == 0 || b & attr != 0) {
                    options.push(n)
                }
            }
        }
        let cost = usize::from(!options.is_empty());
        if cost == 0 {
            options.push(target)
        }
        let shifted = self.tape.shift(bits, cost)?;
        let mut out = vec![];
        for (j, &n) in options.iter().enumerate() {
            let mut mask = shifted.clone();
            if cost != 0 {
                mask &= &*self.tape.residue(options.len(), j)
            }
            if mask.is_zero() {
                continue;
            }
            let mut actor = a.clone();
            actor.first = false;
            actor.held = n;
            let goal = self.z.nodes[n].pos();
            if mode == 2 {
                ensure!(!a.first && n == a.held, "state_3_motion")
            } else if length(sub(goal, a.pos)) >= Q {
                actor.state = 2;
                actor.since = f.ms;
                actor.goal = goal;
                actor.recover = false;
                actor.speed = *[0, 154, 230, 450].get(speed).ok_or("movement_speed")?
            }
            out.push((actor, cost, mask))
        }
        Ok(out)
    }
    fn react(&self, a: &Monster, f: &Field, t: &Tick, bits: &Bits, rule: Rule) -> Result<Moves> {
        if f.ms - a.since <= 225 {
            return Ok(vec![(a.clone(), 0, bits.clone())]);
        }
        let (choice, fixed): (usize, &[usize]) = if self.high {
            (rule[3], &[12, 6, 7])
        } else {
            (rule[4], &[5, 4])
        };
        ensure!(choice <= fixed.len(), "unknown reaction");
        let cost = usize::from(choice == fixed.len());
        let states = if cost == 0 {
            vec![fixed[choice]]
        } else {
            vec![6, 7]
        };
        let mut out = vec![];
        for (j, state) in states.into_iter().enumerate() {
            let mut mask = self.tape.shift(bits, cost)?;
            if cost == 1 {
                mask &= &*self.tape.residue(2, j)
            }
            if mask.is_zero() {
                continue;
            }
            let mut x = a.clone();
            x.state = state;
            x.first = false;
            x.speed = 450;
            x.since = f.ms;
            let v = unit(sub(t.pose.xyz, x.pos));
            x.goal = match state {
                7 => {
                    x.facing = horizontal(v.map(|x| -x));
                    along(x.pos, x.facing, 5 * Q)
                }
                4 => t.pose.xyz,
                5 | 6 => along(x.pos, v, if state == 5 { 10 * Q } else { -10 * Q }),
                _ => return Err("reaction_state".into()),
            };
            out.push((x, cost, mask))
        }
        Ok(out)
    }
    // None requests a deferred rule read from the original birth edge.
    pub fn movement(
        &self,
        mut a: Monster,
        f: &Field,
        t: &Tick,
        bits: &Bits,
    ) -> Result<Option<Moves>> {
        if matches!(a.state, 2 | 4 | 5 | 6 | 10) {
            self.travel(&mut a, t)
        }
        match a.state {
            7 | 11 => {
                if a.state == 11 || a.fade_from != 0 {
                    if a.fade_from == 0 {
                        a.fade_from = a.alpha
                    }
                    a.speed = 0;
                    let cur = a.alpha * 65535 / 31;
                    let init = a.fade_from * 65535 / 31;
                    a.alpha = ((cur * 125 - init * t.effective_ms) * 31 / (65535 * 125)).max(0)
                } else {
                    self.travel(&mut a, t);
                    if a.alpha == 31
                        && (t.wall_slots.contains(&a.slot)
                            || length(sub(horizontal(a.pos), a.goal)) < 2 * Q)
                    {
                        a.speed = 0;
                        a.fade_from = 31
                    }
                }
            }
            0 => {
                if f.ms - a.since > 1000 {
                    a.state = 1;
                    a.since = f.ms;
                    a.awake = f.ms
                }
            }
            4..=6 => {
                let d = length(sub(t.pose.xyz, a.pos));
                let done = if a.state == 4 {
                    !(Q..=15 * Q / 2).contains(&d)
                } else {
                    length(horizontal(sub(a.goal, a.pos))) < 3 * Q / 2
                };
                if done {
                    a.prohibited = a.state == 4;
                    a.state = 1;
                    a.since = f.ms;
                    a.awake = f.ms;
                    a.goal = [0; 3];
                    a.speed = 0;
                    a.recover = true
                } else if a.state == 4 {
                    a.goal = t.pose.xyz
                }
            }
            1 | 2 | 10 => {
                let v = sub(t.pose.xyz, a.pos);
                let d = length(v);
                let detect = !a.prohibited && f.ms - a.awake >= 2000 && d <= 15 * Q / 2;
                let walk = !a.prohibited && a.state == 1 && f.ms - a.since > 4000;
                if detect || walk || a.state == 10 {
                    if a.seen == 0 {
                        return Ok(None);
                    }
                    let rule = *self.rules.get(&a.seen).ok_or("missing_behaviour")?;
                    if a.state == 10 {
                        return self.react(&a, f, t, bits, rule).map(Some);
                    }
                    let kind = rule[2];
                    let radius = if matches!(kind, 1 | 3) {
                        7 * Q / 2
                    } else {
                        15 * Q / 2
                    };
                    let dot = dot(v, a.facing);
                    let notices = match kind {
                        3 | 4 => d < radius,
                        1 | 2 => d <= radius && d > 0 && dot > 0 && div(dot, d) > 0xb50,
                        _ => false,
                    };
                    if detect && notices {
                        a.state = 10;
                        a.since = f.ms;
                        a.goal = t.pose.xyz;
                        a.speed = 0
                    } else if walk {
                        return self.normal(&a, f, bits, rule).map(Some);
                    }
                }
                if a.state == 2 && length(horizontal(sub(a.goal, a.pos))) < Q {
                    a.state = 1;
                    a.since = f.ms;
                    a.speed = 0;
                    a.goal = [0; 3]
                }
            }
            8 | 9 => {}
            _ => return Err("monster_state".into()),
        }
        Ok(Some(vec![(a, 0, bits.clone())]))
    }
}
type Moves = Vec<(Monster, usize, Bits)>;
