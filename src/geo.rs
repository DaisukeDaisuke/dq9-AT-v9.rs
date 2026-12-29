//! Q12 geometry; preserve the two distinct home-node and projection rules.
use super::*;
use std::array::from_fn;
pub fn sub(a: Point, b: Point) -> Point {
    from_fn(|i| a[i] - b[i])
}
pub fn sq(v: Point) -> i128 {
    v.iter().map(|&x| x as i128 * x as i128).sum()
}
pub fn length(v: Point) -> i64 {
    (((sq(v) << 2).isqrt() + 1) >> 1) as i64
}
pub fn dot(a: Point, b: Point) -> i64 {
    (a.iter().zip(b).map(|(x, y)| x * y).sum::<i64>() + 2048) >> 12
}
pub fn mul(a: i64, b: i64) -> i64 {
    (a * b + 2048) >> 12
}
pub fn div(a: i64, b: i64) -> i64 {
    ((((a as i128) << 32) / b as i128 + 0x80000) >> 20) as i64
}
pub fn unit(v: Point) -> Point {
    let s = sq(v);
    if s == 0 {
        return [0; 3];
    }
    let factor = ((1i128 << 56) / s) * (s << 2).isqrt();
    v.map(|x| ((factor * x as i128 + (1 << 44)) >> 45) as i64)
}
pub fn along(p: Point, dir: Point, d: i64) -> Point {
    from_fn(|i| p[i] + mul(dir[i], d))
}
pub fn horizontal([x, _, z]: Point) -> Point {
    [x, 0, z]
}
impl Node {
    pub fn pos(&self) -> Point {
        self.xyz.map(|x| x * Q)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Opportunity {
    pub candidates: Vec<usize>,
    pub ranked: Vec<usize>,
    pub tod: usize,
    pub optional: bool,
}
impl Opportunity {
    pub fn select(&self, occupied: &Set<usize>) -> (Vec<usize>, usize) {
        if let Some(&n) = self.ranked.iter().find(|n| !occupied.contains(n)) {
            (vec![n], 0)
        } else {
            (
                self.candidates
                    .iter()
                    .copied()
                    .filter(|n| !occupied.contains(n))
                    .collect(),
                1,
            )
        }
    }
}
impl Zone {
    pub fn node_at(&self, p: Point) -> usize {
        (0..self.nodes.len())
            .min_by_key(|&n| {
                sub(p.map(|x| x >> 12), self.nodes[n].xyz)
                    .iter()
                    .map(|x| x.abs())
                    .sum::<i64>()
            })
            .unwrap()
    }
    pub fn nearest(&self, p: Point) -> usize {
        (0..self.nodes.len())
            .min_by_key(|&n| length(sub(self.nodes[n].pos(), p)))
            .unwrap()
    }
    pub fn opportunity(
        &self,
        p: Point,
        facing: Point,
        home: usize,
        tod: usize,
        optional: bool,
    ) -> Opportunity {
        let mut candidates = vec![];
        let mut positive = vec![];
        for &n in self.nodes[home].adj.iter().chain([&home]) {
            let delta = sub(self.nodes[n].pos(), p);
            if (n == home && length(delta) <= 5 * Q) || candidates.contains(&n) {
                continue;
            }
            candidates.push(n);
            let score = dot(unit(delta), facing);
            if score > 0 {
                positive.push((n, score))
            }
        }
        positive.sort_by_key(|&(_, s)| -s);
        Opportunity {
            candidates,
            ranked: positive.into_iter().map(|x| x.0).collect(),
            tod,
            optional,
        }
    }
}
/// For a point pose the interval projection collapses to the same point;
/// the conditional (shrine) version also clips the last step to the ±6 hull.
pub fn project(p: Point, home: Point, target: Point, clip: bool) -> Option<Point> {
    let delta = sub(p, target);
    let d = length(delta);
    if home == target || d <= 10 * Q {
        return Some(target);
    }
    let seg = sub(home, target);
    let size = length(seg);
    let dir = seg.map(|x| mul(x, div(Q, size)));
    let cos = dot(dir, delta.map(|x| mul(x, div(Q, d))));
    let step = mul(d, cos.max(0));
    let near = if step > size {
        home
    } else {
        along(target, dir, step)
    };
    let r = length(sub(p, near));
    if r >= 10 * Q {
        return None;
    }
    if r > 0 {
        let v = (Q - div(mul(r, r), 100 * Q)).max(0);
        let radius = mul(((v << 32).isqrt() + 512) >> 10, 10 * Q);
        if radius > 5 * Q {
            let delta = sub(target, near);
            let q = along(near, unit(delta), length(delta).min(radius));
            return Some(if clip {
                from_fn(|i| q[i].clamp(near[i].min(target[i]) - 6, near[i].max(target[i]) + 6))
            } else {
                q
            });
        }
    }
    Some(target)
}

pub const TAU: i64 = 0x6488;
const PI: i64 = TAU / 2;
fn diff(a: i64, b: i64) -> i64 {
    let d = (b - a + PI).rem_euclid(TAU) - PI;
    if d == -PI && b > a { PI } else { d }
}
#[derive(Default)]
pub struct Motion {
    pub table: Vec<Point>,
    pub atan: Vec<i64>,
    pub dpad: Vec<i64>,
}
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Player {
    pub p: Point,
    pub yaw: i64,
    pub speed: i64,
}
impl Motion {
    pub fn face(&self, yaw: i64) -> Point {
        self.table[((yaw.rem_euclid(TAU) << 12) / TAU) as usize]
    }
    pub fn bearing(&self, [x, _, z]: Point) -> i64 {
        if x == 0 && z == 0 {
            return 0;
        }
        let (a, b) = (x.abs(), z.abs());
        let mut t = if a == b {
            3217
        } else if a < b {
            self.atan[((div(a, b) >> 5).min(128)) as usize]
        } else {
            6434 - self.atan[((div(b, a) >> 5).min(128)) as usize]
        };
        if z < 0 {
            t = PI - t
        }
        if x < 0 {
            t = -t
        }
        t.rem_euclid(TAU)
    }
    pub fn travel(&self, yaw: i64, target: i64, speed: i64, turn: i64, ticks: i64) -> (i64, Point) {
        let yaw = (yaw + diff(yaw, target).clamp(-turn * ticks, turn * ticks)).rem_euclid(TAU);
        let d = mul(speed, Q - div(diff(yaw, target).abs(), PI)) * ticks;
        (yaw, self.face(yaw).map(|x| mul(x, d)))
    }
    pub fn step(&self, s: Player, target: Option<i64>, ticks: i64, run: bool) -> Player {
        let run = run && target.is_some();
        let t = target.unwrap_or(s.yaw);
        let turn = 0x324 * ticks;
        let yaw = (s.yaw + diff(s.yaw, t).clamp(-turn, turn)).rem_euclid(TAU);
        let v = s.speed;
        let inc = 40 * ticks;
        let speed = if run {
            if v < 393 {
                v + inc
            } else if v - 393 < inc {
                393
            } else {
                v - inc
            }
        } else if v > 0 {
            v - inc
        } else {
            0
        };
        let limit = mul(393, Q - div(diff(yaw, t).abs(), PI));
        let p = along(s.p, self.face(yaw), v.clamp(0, limit) * ticks);
        Player { p, yaw, speed }
    }
}
