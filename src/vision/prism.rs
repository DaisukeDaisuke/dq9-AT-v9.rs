//! validation/prism/{observer,confirm,binding,edge_axes}.py, solo route.
//! Fragment identity and colour confirmation are separate from AT constraints.
use super::cues::touch;
use super::*;
const N: usize = 256 * 192;
fn encode([b, g, r]: Pixel) -> usize {
    ((b as usize >> 3) << 10) + ((g as usize >> 3) << 5) + (r as usize >> 3)
}
fn smooth(mut a: Vec<f32>, sigma: f64) -> Vec<f32> {
    let r = (sigma * 3.).ceil() as usize;
    let k = gaussian(sigma, r);
    let mut buf = vec![0.; 32768];
    for step in [1024, 32, 1] {
        for (i, p) in buf.iter_mut().enumerate() {
            let x = i / step % 32;
            *p = k
                .iter()
                .enumerate()
                .map(|(j, &v)| {
                    v as f32 * a[i - x * step + reflect((x + j) as isize - r as isize, 32) * step]
                })
                .sum();
        }
        std::mem::swap(&mut a, &mut buf)
    }
    a
}
pub(super) struct Dictionary {
    lut: Map<usize, Vec<f32>>,
    ids: [Vec<usize>; 2],
}
impl Dictionary {
    pub fn new(rom: &Rom, exclude: Option<&str>) -> Result<Self> {
        let mut bg = vec![0.; 32768];
        let counts: Map<String, Vec<u32>> =
            serde_json::from_str(include_str!("../../data/prism-counts.json"))
                .map_err(|e| e.to_string())?;
        for (key, h) in counts {
            if Some(key.as_str()) != exclude {
                for (p, n) in bg.iter_mut().zip(h) {
                    *p += n as f32
                }
            }
        }
        let mut bg = smooth(bg, 1.25);
        let total = bg.iter().map(|&x| x as f64).sum::<f64>() as f32;
        for b in &mut bg {
            *b = *b / total + 0.03 / 32768.
        }
        let ids = [20005, 20006].map(|zone| {
            rom.groups[&zone]
                .iter()
                .flat_map(|g| &g.entries)
                .filter(|p| p.1 > 0)
                .map(|p| p.0)
                .collect::<Set<_>>()
                .into_iter()
                .collect::<Vec<_>>()
        });
        let mut lut = Map::new();
        for (sid, colours) in rom::renderer::colours(rom, &ids.iter().flatten().copied().collect())?
        {
            let mut hist = vec![0.; 32768];
            for pixel in colours {
                let rgb = pixel.map(f32::from);
                let mid = rgb.iter().sum::<f32>() / 3.;
                for (gain, off) in [(0.7, 0.), (0.9, 0.), (1.05, 0.), (0.85, 33.)] {
                    for sat in [0.72, 1.] {
                        hist[encode(rgb.map(|c| (((c - mid) * sat + mid) * gain + off) as u8))] +=
                            1.;
                    }
                }
            }
            let mut q = smooth(hist, 1.8);
            let n = q.iter().map(|&x| x as f64).sum::<f64>() as f32;
            for (p, &b) in q.iter_mut().zip(&bg) {
                *p = (((*p / n + 0.015 / 32768.) / b).ln() - 1.4).max(0.)
            }
            lut.insert(sid, q);
        }
        Ok(Self { lut, ids })
    }
}
fn hide(im: &Image) -> Vec<bool> {
    let mut hist = [0; 180];
    for (i, p) in im.data.iter().enumerate() {
        let [b, g, r] = p.map(i32::from);
        if b - r <= 75 || g - r <= 32 {
            continue;
        }
        let (x, y) = ((i % 256) as i32 - 125, (i / 256) as i32 - 104);
        if (145..108 * 108).contains(&(x * x + y * y)) {
            let a = ((y as f64).atan2(x as f64) * (90. / std::f64::consts::PI)).round_ties_even()
                as i32;
            for j in -3..=3 {
                hist[(a + j).rem_euclid(180) as usize] += 1
            }
        }
    }
    let k = (0..180).rev().max_by_key(|&i| hist[i]).unwrap();
    let (s, c) = (k as f64 * std::f64::consts::PI / 90.).sin_cos();
    (0..N)
        .map(|i| {
            let (x, y) = (i % 256, i / 256);
            let (a, b) = (x as f64 - 125., y as f64 - 104.);
            x >= 202 && y < 43
                || x.abs_diff(125) <= 21 && y.abs_diff(93) <= 25
                || hist[k] >= 70
                    && (a * s - b * c).abs() < 12.
                    && a * c + b * s > 0.
                    && a * a + b * b < 112. * 112.
        })
        .collect()
}
fn alerts(im: &Image, mask: &mut [bool]) {
    let red = im
        .data
        .iter()
        .map(|p| {
            let [b, g, r] = p.map(i32::from);
            r - g > 73 && g < 105 && r > 105 && b < 90
        })
        .collect();
    for cmp in components(red, 256) {
        let [x, y, w, h] = cmp.rect;
        if !(5..=17).contains(&w)
            || !(12..=36).contains(&h)
            || 2 * h < 3 * w
            || 10 * h > 38 * w
            || 100 * cmp.area <= 23 * w * h
        {
            continue;
        }
        let mut n = 0;
        for j in y + 2..y + h - 2 {
            for i in x + 2..x + w - 2 {
                let [b, g, r] = im.at(i, j);
                if r > 195 && g > 148 && b < 92 {
                    n += 1
                }
            }
        }
        if n * 100 > 48 * (w - 4) * (h - 4) {
            for j in y.saturating_sub(2)..(y + 2 * h + 2).min(192) {
                mask[j * 256 + x.saturating_sub(2)..j * 256 + (x + w + 2).min(256)].fill(true)
            }
        }
    }
}
fn support(im: &Image, mask: &[bool], x: usize, y: usize) -> Set<usize> {
    let mut counts = [0; 9];
    for j in y.saturating_sub(15)..=(y + 15).min(191) {
        for i in x.saturating_sub(15)..=(x + 15).min(255) {
            if mask[j * 256 + i] {
                continue;
            }
            let [b, g, r] = im.at(i, j).map(i32::from);
            let tests = [
                r - g > 49 && (b - g).abs() < 14 && g > 80,
                g < 35,
                b - g > 74 && r - g > 24,
                b - r > 105 && g - r > 36 && b - g > 40,
                r - g > 112 && r - b > 89 && g < 90,
                g - r > 14 && g - b > 39 && g < 170,
                r - g > 47 && g - b > 11 && b < 95 && g < 121,
                b - r > 44 && g - r > 10 && b - g >= 14,
                r - g > 47 && g - b > 39 && b < 65 && g >= 65,
            ];
            for (n, t) in counts.iter_mut().zip(tests) {
                *n += i32::from(t)
            }
        }
    }
    let [pink, dark, purple, cyan, red, green, brown, blue, gold] = counts;
    [
        (10, purple >= 24),
        (22, cyan >= 10 || blue >= 45 && dark < 10),
        (51, pink >= 48 && dark < 12),
        (78, red >= 24),
        (88, blue >= 34 && gold >= 20 && dark < 12),
        (
            147,
            red < 20 && (brown >= 65 && dark >= 16 || brown >= 95 && green >= 25 && blue >= 18),
        ),
    ]
    .into_iter()
    .filter_map(|(k, v)| v.then_some(k))
    .collect()
}
fn high(im: &Image) -> Vec<bool> {
    // 5x5 Gaussian, sigma 1.1, OpenCV's error-diffused Q8 kernel.
    let k = gaussian(1.1, 2);
    let a = (256. * k[0]).round_ties_even() as i32;
    let b = (256. * (k[0] + k[1])).round_ties_even() as i32 - a;
    let k = [a, b, 256 - 2 * (a + b), b, a];
    let g: Vec<_> = im.data.iter().map(|&p| gray(p) as i32).collect();
    let mut h = vec![0; N];
    for (i, e) in h.iter_mut().enumerate() {
        for (j, &v) in k.iter().enumerate() {
            *e += v * g[i / 256 * 256 + reflect((i % 256 + j) as isize - 2, 256)]
        }
    }
    (0..N)
        .map(|i| {
            let mut v = 32768;
            for (j, &w) in k.iter().enumerate() {
                v += w * h[reflect((i / 256 + j) as isize - 2, 192) * 256 + i % 256]
            }
            (g[i] - (v >> 16)).abs() > 22
        })
        .collect()
}
struct Peak {
    f: i64,
    x: usize,
    y: usize,
    votes: Vec<f32>,
    seen: Set<usize>,
}
fn detect(im: &Image, f: i64, db: &Dictionary, zone: usize) -> Vec<Peak> {
    let ids = &db.ids[zone];
    let mut mask = hide(im);
    alerts(im, &mut mask);
    let hp = high(im);
    let bins: Vec<_> = im.data.iter().copied().map(encode).collect();
    let mut scores = vec![0f32; N];
    let mut votes = vec![];
    let mut counts = vec![0.; N];
    let mut integral = vec![0f64; 257 * 193];
    for id in std::iter::once(None).chain(ids.iter().map(|i| Some(&db.lut[i]))) {
        for y in 0..192 {
            let mut row = 0.;
            for x in 0..256 {
                let i = y * 256 + x;
                if !mask[i] {
                    row += if let Some(v) = id {
                        v[bins[i]] as f64
                    } else {
                        u8::from(hp[i]) as f64
                    }
                }
                let j = y * 257 + x + 1;
                integral[j + 257] = integral[j] + row;
            }
        }
        let mut plane = vec![0.; N];
        for y in 0usize..192 {
            let a = y.saturating_sub(9) * 257;
            let b = (y + 10).min(192) * 257;
            for x in 0usize..256 {
                let i = y * 256 + x;
                if mask[i] {
                    continue;
                }
                let l = x.saturating_sub(9);
                let r = (x + 10).min(256);
                let v =
                    (integral[b + r] - integral[b + l] - integral[a + r] + integral[a + l]) as f32;
                plane[i] = v;
                if counts[i] >= 14. {
                    scores[i] = scores[i].max(v)
                }
            }
        }
        if id.is_none() {
            counts = plane
        } else {
            votes.push(plane)
        }
    }
    for (s, n) in scores.iter_mut().zip(counts) {
        *s *= (n / 24.).min(1.)
    }
    let mut maxima = vec![];
    for (i, &v) in scores.iter().enumerate() {
        if v < 196. {
            continue;
        }
        let (x, y) = (i % 256, i / 256);
        if !(y.saturating_sub(14)..=(y + 14).min(191)).any(|j| {
            scores[j * 256 + x.saturating_sub(14)..=j * 256 + (x + 14).min(255)]
                .iter()
                .any(|&q| q > v)
        }) {
            maxima.push(i)
        }
    }
    maxima.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
    let mut out = Vec::<Peak>::new();
    for i in maxima {
        let (x, y) = (i % 256, i / 256);
        if out
            .iter()
            .any(|s| s.x.abs_diff(x).pow(2) + s.y.abs_diff(y).pow(2) <= 43 * 43)
        {
            continue;
        }
        out.push(Peak {
            f,
            x,
            y,
            votes: votes.iter().map(|a| a[i]).collect(),
            seen: support(im, &mask, x, y),
        });
        if out.len() == 4 {
            break;
        }
    }
    out
}
#[derive(Serialize, Clone, Deserialize, Debug)]
pub(crate) struct Spot {
    pub id: usize,
    pub segment: i64,
    pub x: usize,
    pub y: usize,
    pub bound: Vec<usize>,
    pub axes: [bool; 2],
    pub shaft: bool,
}
#[derive(Default)]
pub(super) struct Observer {
    serial: usize,
    active: Map<usize, Vec<Peak>>,
    links: Map<usize, (i64, i64, Set<usize>)>,
    prev: Option<Image>,
    old: Vec<Spot>,
    older: Vec<Spot>,
}
impl Observer {
    pub fn step(
        &mut self,
        f: i64,
        im: &Image,
        db: &Dictionary,
        zone: usize,
        origin: [usize; 2],
    ) -> Vec<Spot> {
        let peaks = detect(im, f, db, zone);
        let ids = &db.ids[zone];
        self.active.retain(|_, h| f - h.last().unwrap().f <= 9);
        self.links.retain(|_, h| f - h.0 <= 9);
        let mut pairs = vec![];
        for (&i, h) in &self.active {
            let p = h.last().unwrap();
            let dt = (f - p.f) as f64;
            for (j, q) in peaks.iter().enumerate() {
                let d = (p.x.abs_diff(q.x) as f64).hypot(p.y.abs_diff(q.y) as f64);
                if d < 25. + 4. * dt {
                    pairs.push((OrderedFloat(d + 3. * dt), i, j))
                }
            }
        }
        pairs.sort();
        let mut matched = Map::new();
        let mut used = Set::new();
        for (_, i, j) in pairs {
            if !matched.contains_key(&j) && used.insert(i) {
                matched.insert(j, i);
            }
        }
        let mut out = vec![];
        for (j, p) in peaks.into_iter().enumerate() {
            let id = matched.get(&j).copied().unwrap_or_else(|| {
                self.serial += 1;
                self.serial
            });
            let (x, y) = (p.x, p.y);
            let h = self.active.entry(id).or_default();
            h.retain(|s| f - s.f <= 21);
            h.push(p);
            if h.len() < 4 {
                continue;
            }
            let sums: Vec<_> = (0..ids.len())
                .map(|k| h.iter().map(|s| s.votes[k]).sum::<f32>())
                .collect();
            let threshold = 0.70 * sums.iter().copied().fold(0., f32::max);
            let raw: Set<_> = ids
                .iter()
                .zip(sums)
                .filter_map(|(&k, v)| (v >= threshold).then_some(k))
                .collect();
            let mut bound: Set<_> = raw
                .iter()
                .copied()
                .filter(|s| {
                    h.iter()
                        .filter(|p| f - p.f <= 18 && p.seen.contains(s))
                        .count()
                        >= 3
                })
                .collect();
            if bound.is_empty() {
                continue;
            }
            bound.extend([145, 256].into_iter().filter(|s| raw.contains(s)));
            if h.last().unwrap().seen.is_disjoint(&bound) {
                continue;
            }
            let (mut segment, mut common) = (f, bound.clone());
            if let Some((_, start, prior)) = self.links.get(&id)
                && !prior.is_disjoint(&bound)
            {
                segment = *start;
                common.retain(|s| prior.contains(s))
            }
            self.links.insert(id, (f, segment, common));
            let mut spot = Spot {
                id,
                segment,
                x,
                y,
                bound: bound.into_iter().collect(),
                axes: [true; 2],
                shaft: false,
            };
            if x.min(255 - x).min(y).min(191 - y) < 19 {
                let same = |s: &&Spot| s.id == id && s.segment == segment;
                spot.axes = axes(
                    im,
                    &spot,
                    self.prev.as_ref().zip(self.old.iter().find(same)),
                    self.older.iter().find(same),
                );
            }
            out.push(spot);
        }
        if zone == 0 && out.iter().any(|s| s.bound == [22]) {
            let mut shaft = vec![false; N];
            if touch(im, origin, Some(&mut shaft)).is_some() {
                let mask = hide(im);
                for (v, &m) in shaft.iter_mut().zip(&mask) {
                    *v |= m
                }
                for s in out.iter_mut().filter(|s| s.bound == [22]) {
                    s.shaft = support(im, &mask, s.x, s.y).contains(&22)
                        && !support(im, &shaft, s.x, s.y).contains(&22)
                }
            }
        }
        self.prev = Some(im.crop([0, 0, 256, 192]));
        self.older = std::mem::replace(&mut self.old, out.clone());
        out
    }
}
fn part(frame: &Image, patch: &Image, x: usize, y: usize) -> Option<(f64, usize, usize)> {
    let (l, t) = (x.saturating_sub(27), y.saturating_sub(27));
    let region = frame.crop([l, t, (x + 28).min(256) - l, (y + 28).min(192) - t]);
    let (best, u, v) = register(&region, patch);
    let (a, b) = (l + u + 9, t + v + 9);
    (best >= 0.8
        && a.abs_diff(x).max(b.abs_diff(y)) <= 9
        && best - register_except(&region, patch, Some((u, v))).0 >= 0.1)
        .then_some((best, a, b))
}
impl Spot {
    pub fn clear(&self, axis: usize) -> bool {
        let (x, end) = if axis == 0 {
            (self.x, 255)
        } else {
            (self.y, 191)
        };
        self.axes[axis] && x.min(end - x) >= 19
    }
    pub fn verify(
        &self,
        frames: &Map<i64, Image>,
        refs: &[(i64, &Spot)],
        f: i64,
        reverse: bool,
    ) -> Option<Value> {
        let (x, y) = (self.x, self.y);
        if x.min(255 - x).min(y).min(191 - y) < 9 {
            return None;
        }
        let old = frames.get(&f)?;
        let patch = old.crop([x - 9, y - 9, 19, 19]);
        if flat(&patch) {
            return None;
        }
        for &(k, s) in refs {
            let im = frames.get(&k)?;
            if let Some((score, u, v)) = part(im, &patch, s.x, s.y) {
                if !reverse {
                    return Some(json!({"later":k,"score":round(score,1e4)}));
                }
                let p = im.crop([u - 9, v - 9, 19, 19]);
                if let Some((r, a, b)) = part(old, &p, x, y)
                    && a.abs_diff(x).max(b.abs_diff(y)) <= 2
                {
                    return Some(
                        json!({"earlier":k,"score":round(score,1e4),"reverse":round(r,1e4)}),
                    );
                }
            }
        }
        None
    }
}
fn flat(patch: &Image) -> bool {
    (0..3).all(|c| {
        let m = patch.data.iter().map(|p| p[c] as f64).sum::<f64>() / 361.;
        patch
            .data
            .iter()
            .map(|p| (p[c] as f64 - m).powi(2))
            .sum::<f64>()
            < 64. * 361.
    })
}
fn axes(
    im: &Image,
    s: &Spot,
    previous: Option<(&Image, &Spot)>,
    earlier: Option<&Spot>,
) -> [bool; 2] {
    let (x, y) = (s.x, s.y);
    let fallback = [x.min(255 - x) >= 48, y.min(191 - y) >= 48];
    let Some((old, before)) = previous else {
        return fallback;
    };
    if x.min(255 - x).min(y).min(191 - y) < 9 {
        return fallback;
    }
    let patch = im.crop([x - 9, y - 9, 19, 19]);
    if flat(&patch) {
        return fallback;
    }
    let (l, t) = (x.saturating_sub(45), y.saturating_sub(45));
    let reg = old.crop([l, t, (x + 46).min(256) - l, (y + 46).min(192) - t]);
    let (best, u, v) = register(&reg, &patch);
    if best < 0.8 || best - register_except(&reg, &patch, Some((u, v))).0 < 0.1 {
        return fallback;
    }
    let keep = |now: usize, prev: usize, m: usize, limit: usize, past: Option<usize>| {
        let d = now.min(limit - now);
        if d >= 48 {
            return m.abs_diff(prev) <= 18;
        }
        if m.abs_diff(prev) > 9 {
            return false;
        }
        if d >= 19 {
            return prev.min(limit - prev) >= 19;
        }
        let sign = if now < 19 { 1 } else { -1 };
        let diff = |a: usize, b: usize| sign * (a as i64 - b as i64);
        !past.is_some_and(|p| diff(p, prev) > 9) && d > 9 && diff(now, prev).min(diff(now, m)) >= 3
    };
    [
        keep(x, before.x, l + u + 9, 255, earlier.map(|s| s.x)),
        keep(y, before.y, t + v + 9, 191, earlier.map(|s| s.y)),
    ]
}
