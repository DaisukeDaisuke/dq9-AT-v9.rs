//! player/map_cues.py. The registration crop is not the pin search area.
use super::*;
use crate::pin::Cue;

fn luma([b, g, r]: Pixel) -> u8 {
    ((3735 * b as u32 + 19235 * g as u32 + 9798 * r as u32 + 16384) >> 15) as u8
}
struct Gray {
    w: usize,
    h: usize,
    data: Vec<u8>,
    sums: Vec<[i64; 2]>,
}
impl Gray {
    fn new(im: &Image) -> Self {
        let (w, h) = (im.w, im.h);
        let data: Vec<_> = im.data.iter().copied().map(luma).collect();
        let mut sums = vec![[0; 2]; (w + 1) * (h + 1)];
        for y in 0..h {
            let (mut a, mut b) = (0, 0);
            for x in 0..w {
                let v = data[y * w + x] as i64;
                a += v;
                b += v * v;
                let k = y * (w + 1) + x + 1;
                sums[k + w + 1] = [sums[k][0] + a, sums[k][1] + b];
            }
        }
        Self { w, h, data, sums }
    }
    fn stats(&self, x: usize, y: usize, w: usize, h: usize) -> (f64, f64) {
        let a = y * (self.w + 1) + x;
        let b = a + h * (self.w + 1);
        let [s, q] = [0, 1].map(|i| {
            (self.sums[b + w][i] - self.sums[b][i] - self.sums[a + w][i] + self.sums[a][i]) as f64
        });
        (s, (q - s * s / (w * h) as f64).max(0.).sqrt())
    }
}
pub(super) struct Reader {
    map: Gray,
    origin: [i64; 2],
    last: (usize, usize),
}
impl Reader {
    pub fn new(m: &Mini) -> Result<Self> {
        ensure!(
            m.image.w >= 200 && m.image.h >= 132,
            "unsupported map dimensions"
        );
        Ok(Self {
            map: Gray::new(&m.image),
            origin: m.origin,
            last: (0, 0),
        })
    }
    // first_walk.measure(read_player=False) only asks whether any colour
    // registration clears 0.75. Try the last gray shift, then do a full
    // search on failure. The gray score itself never confirms the map.
    pub fn confirms(&self, top: &Image, m: &Mini) -> bool {
        let (u, v) = self.last;
        if u < 18 || v < 8 || u - 18 + 235 > m.image.w || v - 8 + 152 > m.image.h {
            return false;
        }
        let mut s = [0i64; 3];
        let mut t = [0i64; 3];
        let (mut aa, mut bb, mut ab) = (0i64, 0i64, 0i64);
        let mut gg = 0i64;
        for y in 0..152 {
            for x in 0..235 {
                let a = top.at(x + 10, y + 18).map(i64::from);
                let b = m.image.at(u - 18 + x, v - 8 + y).map(i64::from);
                gg += a[1] * a[1];
                for i in 0..3 {
                    s[i] += a[i];
                    t[i] += b[i];
                    aa += a[i] * a[i];
                    bb += b[i] * b[i];
                    ab += a[i] * b[i]
                }
            }
        }
        let n = 235 * 152;
        if gg * n - s[1] * s[1] < 36 * n * n {
            return false;
        }
        aa *= n;
        bb *= n;
        ab *= n;
        for i in 0..3 {
            aa -= s[i] * s[i];
            bb -= t[i] * t[i];
            ab -= s[i] * t[i]
        }
        ab > 0 && ab as f64 > 0.750000001 * (aa as f64 * bb as f64).sqrt()
    }
    // For centred unit vectors ||a-b||² = 2-2*NCC. Each disjoint tile
    // contributes at least its squared mean difference plus the squared
    // difference of residual norms. Stop as soon as the partial lower bound
    // loses. The previous shift only seeds the score; all shifts compete.
    fn shift(&mut self, top: &Gray) -> Option<(i64, i64)> {
        let m = &self.map;
        let (s, n) = top.stats(28, 26, 200, 132);
        if n == 0. {
            return None;
        }
        let mut blocks = vec![];
        for y in (0..132).step_by(24) {
            for x in (0..200).step_by(24) {
                let (w, h) = (24.min(200 - x), 24.min(132 - y));
                let (sum, norm) = top.stats(x + 28, y + 26, w, h);
                let size = (w * h) as f64;
                blocks.push((x, y, w, h, size, (sum / size - s / 26400.) / n, norm / n));
            }
        }
        let mut best = (0.78, usize::MAX, usize::MAX);
        let mut score = |x: usize, y: usize| {
            let (a, b) = m.stats(x, y, 200, 132);
            if b == 0. {
                return;
            }
            let bias = s * a / 26400.;
            let den = n * b;
            let mut lower = 0.;
            let limit = 2. - 2. * best.0 + 1e-9;
            let inv = 1. / b;
            for &(u, v, w, h, size, mean, norm) in &blocks {
                let (p, q) = m.stats(x + u, y + v, w, h);
                lower += size * ((p / size - a / 26400.) * inv - mean).powi(2)
                    + (q * inv - norm).powi(2);
                if lower > limit {
                    return;
                }
            }
            let mut dot = 0u32;
            for j in 0..132 {
                let i = (j + 26) * 256 + 28;
                let k = (y + j) * m.w + x;
                dot += top.data[i..i + 200]
                    .iter()
                    .zip(&m.data[k..k + 200])
                    .map(|(&p, &q)| p as u32 * q as u32)
                    .sum::<u32>();
            }
            let r = (dot as f64 - bias) / den;
            if r > best.0 || r == best.0 && (y, x) < (best.1, best.2) {
                best = (r, y, x)
            }
        };
        score(self.last.0, self.last.1);
        for y in 0..=m.h - 132 {
            for x in 0..=m.w - 200 {
                if (x, y) != self.last {
                    score(x, y)
                }
            }
        }
        if best.1 == usize::MAX {
            return None;
        }
        self.last = (best.2, best.1);
        Some((best.2 as i64 - 28, best.1 as i64 - 26))
    }
    pub fn cue(&mut self, f: i64, top: &Image, angle: Option<i64>) -> Cue {
        let mut cue = Cue {
            f,
            pin: None,
            angle,
            scroll: None,
        };
        let top = Gray::new(top);
        let Some((dx, dz)) = self.shift(&top) else {
            return cue;
        };
        cue.scroll = Some([dx, dz]);
        let m = &self.map;
        let l = 0.max(-dx);
        let u = 18.max(-dz);
        let w = (256.min(m.w as i64 - dx) - l) as usize;
        let h = (170.min(m.h as i64 - dz) - u) as usize;
        let (a, b) = ((l + dx) as usize, (u + dz) as usize);
        let mut sums = vec![0i32; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut s = 0;
            for x in 0..w {
                s += m.data[(b + y) * m.w + a + x]
                    .saturating_sub(top.data[(u as usize + y) * 256 + l as usize + x])
                    as i32;
                let k = y * (w + 1) + x + 1;
                sums[k + w + 1] = sums[k] + s;
            }
        }
        let rect = |x, y, dx, dy| -> i32 {
            let k = y * (w + 1) + x;
            let j = k + dy * (w + 1);
            sums[j + dx] - sums[j] - sums[k + dx] + sums[k]
        };
        // The 32-pixel disk consists of two 4-pixel rows and four 6-pixel rows.
        let mut peaks = vec![];
        let mut best = (0, 0, 0);
        for y in 6..h - 6 {
            for x in 6..w - 6 {
                let core =
                    rect(x - 3, y - 2, 6, 4) + rect(x - 2, y - 3, 4, 1) + rect(x - 2, y + 2, 4, 1);
                let val = 25 * core - 8 * rect(x - 5, y - 5, 10, 10);
                if val > 520 * 25 {
                    peaks.push((val, x, y));
                    if val > best.0 {
                        best = (val, x, y)
                    }
                }
            }
        }
        let (peak, x, y) = best;
        if peak >= 650 * 25
            && !peaks
                .iter()
                .any(|&(v, i, j)| 5 * v > 4 * peak && (i.abs_diff(x) > 5 || j.abs_diff(y) > 5))
        {
            cue.pin = Some([
                (a + x) as i64 - self.origin[0],
                (b + y) as i64 - self.origin[1],
            ])
        }
        cue
    }
}

type Pt = [f32; 2];
#[derive(Clone, Copy)]
struct Line {
    x: f32,
    z: f32,
    c: f32,
    d: f32,
}
impl Line {
    fn fit(points: &[Pt], weights: &[f32]) -> Self {
        let (mut x, mut z, mut xx, mut zz, mut xz, mut n) = (0., 0., 0., 0., 0., 0.);
        for (i, &[a, b]) in points.iter().enumerate() {
            let w = weights.get(i).copied().unwrap_or(1.);
            n += w as f64;
            x += (w * a) as f64;
            z += (w * b) as f64;
            xx += (w * a * a) as f64;
            zz += (w * b * b) as f64;
            xz += (w * a * b) as f64;
        }
        x /= n;
        z /= n;
        let angle = (2. * (xz / n - x * z)).atan2(xx / n - x * x - (zz / n - z * z)) as f32 / 2.;
        Self {
            x: angle.cos(),
            z: angle.sin(),
            c: x as f32,
            d: z as f32,
        }
    }
    fn distance(self, [a, b]: Pt) -> f32 {
        ((a - self.c) * self.z - (b - self.d) * self.x).abs()
    }
    fn huber(p: &[Pt]) -> Self {
        // OpenCV fitLine2D: twenty deterministic ten-point restarts followed
        // by iteratively reweighted least squares (Huber c=1.345).
        let mut rng = u64::MAX;
        let mut w = vec![0.; p.len()];
        let mut best = (f64::INFINITY, Self::fit(p, &[]));
        for _ in 0..20 {
            w.fill(0.);
            let mut k = 0;
            while k < 10 {
                rng = (rng as u32 as u64) * 4164903690 + (rng >> 32);
                let i = rng as u32 as usize % p.len();
                if w[i] == 0. {
                    w[i] = 1.;
                    k += 1
                }
            }
            let mut l = Self::fit(p, &w);
            for _ in 0..30 {
                let (mut error, mut norm) = (0., 0.);
                for (a, &q) in w.iter_mut().zip(p) {
                    let d = l.distance(q);
                    error += d as f64;
                    *a = (1.345 / d).min(1.);
                    norm += *a as f64;
                }
                if error < best.0 {
                    best = (error, l)
                }
                if error < p.len() as f64 * 1e-6 {
                    return best.1;
                }
                for a in &mut w {
                    *a = (*a as f64 / norm) as f32
                }
                let next = Self::fit(p, &w);
                if (next.x * l.x + next.z * l.z).clamp(-1., 1.).acos() < 0.01
                    && (next.c - l.c).abs().max((next.d - l.d).abs()) < 0.01
                {
                    break;
                }
                l = next;
            }
        }
        best.1
    }
}
pub(super) fn touch(
    im: &Image,
    [ox, oz]: [usize; 2],
    mut shaft: Option<&mut [bool]>,
) -> Option<i64> {
    let mut blue = vec![false; 256 * 192];
    for z in oz.saturating_sub(95)..(oz + 83).min(192) {
        for x in ox.saturating_sub(101)..(ox + 101).min(256) {
            let [b, g, r] = im.at(x, z).map(i32::from);
            blue[z * 256 + x] = b > 175 && b - r > 104 && g - r > 48 && b - g > 20;
        }
    }
    let mut groups = vec![];
    for i in 0..blue.len() {
        if !blue[i] {
            continue;
        }
        let mut pixels = vec![i];
        blue[i] = false;
        let mut j = 0;
        while j < pixels.len() {
            let k = pixels[j];
            j += 1;
            let (x, z) = (k % 256, k / 256);
            for v in z.saturating_sub(1)..=(z + 1).min(191) {
                for u in x.saturating_sub(1)..=(x + 1).min(255) {
                    let q = v * 256 + u;
                    if blue[q] {
                        blue[q] = false;
                        pixels.push(q)
                    }
                }
            }
        }
        if pixels.len() >= 32 {
            groups.push(pixels)
        }
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
    for mut pixels in groups {
        pixels.sort_unstable();
        let pts: Vec<_> = pixels
            .iter()
            .map(|&i| [(i % 256) as f32 - ox as f32, (i / 256) as f32 - oz as f32])
            .collect();
        if !pts.iter().any(|[x, z]| x * x + z * z <= 289.)
            || (0..2).all(|i| {
                pts.iter().map(|p| p[i]).fold(f32::NEG_INFINITY, f32::max)
                    - pts.iter().map(|p| p[i]).fold(f32::INFINITY, f32::min)
                    < 9.
            })
        {
            continue;
        }
        let mut l = Line::fit(&pts, &[]);
        let mut used = pts.clone();
        if pts.iter().map(|&p| l.distance(p).powi(2)).sum::<f32>() > 2.3 * 2.3 * pts.len() as f32 {
            l = Line::huber(&pts);
            used.retain(|&p| l.distance(p) < 3.2);
            if used.len() < 60 || l.distance([0., 0.]) > 16. {
                continue;
            }
            let a = Line::fit(&used, &[]);
            l.x = a.x;
            l.z = a.z;
        }
        let mut s: Vec<_> = used.iter().map(|[x, z]| x * l.x + z * l.z).collect();
        if s.iter().sum::<f32>() < 0. {
            l.x = -l.x;
            l.z = -l.z;
            for a in &mut s {
                *a = -*a
            }
        }
        s.sort_unstable_by(f32::total_cmp);
        let end = s[s.len() - 1];
        if end < 9. || s[0] < -20. || end - s[0] < 10. || s.windows(2).any(|p| p[1] - p[0] > 4.) {
            continue;
        }
        if let Some(mask) = shaft.as_mut() {
            for (i, p) in pixels.into_iter().zip(pts) {
                if l.distance(p) < 4. {
                    mask[i] = true
                }
            }
        }
        return Some(
            (((l.x as f64).atan2(l.z as f64) * 4096.).round_ties_even() as i64).rem_euclid(TAU),
        );
    }
    None
}
