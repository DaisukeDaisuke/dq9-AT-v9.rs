//! live.Route, Tracks, Configurations and player.approach.direction. Input is
//! a side-by-side pair of DS screens; video decoding stays with the browser.
use super::*;
use walk::Marker;
mod cues;
mod matcher;
pub mod passage;
mod prism;
pub(crate) mod pulse;
pub(crate) use prism::Spot;
#[cfg(test)]
mod tests;
use matcher::{Bank, Hit};
use rom::maps::HALL_PAD;
type Pixel = [u8; 3];
type Rect = [usize; 4];
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub data: Vec<Pixel>,
}
impl Image {
    pub fn new(w: usize, h: usize, c: Pixel) -> Self {
        Self {
            w,
            h,
            data: vec![c; w * h],
        }
    }
    fn at(&self, x: usize, y: usize) -> Pixel {
        self.data[y * self.w + x]
    }
    fn crop(&self, [x, y, w, h]: Rect) -> Image {
        let mut out = Self::new(w, h, [0; 3]);
        for j in 0..h {
            let p = (y + j) * self.w + x;
            out.data[j * w..(j + 1) * w].copy_from_slice(&self.data[p..p + w])
        }
        out
    }
}
fn gray([b, g, r]: Pixel) -> u8 {
    ((1868 * b as usize + 9617 * g as usize + 4899 * r as usize + 8192) >> 14) as u8
}
fn reflect(i: isize, len: usize) -> usize {
    let n = 2 * (len - 1);
    let k = i.rem_euclid(n as isize) as usize;
    k.min(n - k)
}
fn gaussian(sigma: f64, r: usize) -> Vec<f64> {
    let mut v: Vec<_> = (0..2 * r + 1)
        .map(|i| (-0.5 * ((i as f64 - r as f64) / sigma).powi(2)).exp())
        .collect();
    let sum: f64 = v.iter().sum();
    for x in &mut v {
        *x /= sum
    }
    v
}
fn blur<const D: usize>(image: &[[f64; D]], w: usize, k: &[f64]) -> Vec<[f64; D]> {
    let h = image.len() / w;
    let mut a = image.to_vec();
    let mut b = vec![[0.; D]; image.len()];
    for horizontal in [true, false] {
        for y in 0..h {
            for x in 0..w {
                let mut pixel = [0.; D];
                for (i, &weight) in k.iter().enumerate() {
                    let d = i as isize - (k.len() / 2) as isize;
                    let pos = if horizontal {
                        y * w + reflect(x as isize + d, w)
                    } else {
                        reflect(y as isize + d, h) * w + x
                    };
                    for (j, c) in pixel.iter_mut().enumerate() {
                        *c += weight * a[pos][j]
                    }
                }
                b[y * w + x] = pixel
            }
        }
        std::mem::swap(&mut a, &mut b)
    }
    a
}
struct Component {
    rect: Rect,
    area: usize,
    center: [f64; 2],
}
fn components(mut mask: Vec<bool>, w: usize) -> Vec<Component> {
    let mut out = vec![];
    let h = mask.len() / w;
    let mut stack = vec![];
    for i in 0..mask.len() {
        if !mask[i] {
            continue;
        }
        mask[i] = false;
        stack.push(i);
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        let (mut sx, mut sy, mut n) = (0, 0, 0);
        while let Some(p) = stack.pop() {
            let (x, y) = (p % w, p / w);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
            sx += x;
            sy += y;
            n += 1;
            for j in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for k in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let q = j * w + k;
                    if mask[q] {
                        stack.push(q);
                        mask[q] = false
                    }
                }
            }
        }
        out.push(Component {
            rect: [x0, y0, x1 + 1 - x0, y1 + 1 - y0],
            area: n,
            center: [sx as f64 / n as f64, sy as f64 / n as f64],
        })
    }
    out
}
pub struct Mini {
    pub image: Image,
    pub origin: [i64; 2],
    pub scale: i64,
    // Only populated on the immutable scrolling ROM map, never on video.
    pub(crate) hall: std::cell::OnceCell<HallTemplates>,
}
pub struct Title {
    label: String,
    pub keys: Vec<String>,
    width: usize,
    weights: Vec<f64>,
}
impl Title {
    pub fn new(label: &str, width: usize, image: Vec<f64>) -> Self {
        let v = blur(
            &image.iter().map(|&x| [x]).collect::<Vec<_>>(),
            width,
            &gaussian(0.55, 1),
        );
        let avg = v.iter().map(|x| x[0]).sum::<f64>() / v.len() as f64;
        let norm = v.iter().map(|x| (x[0] - avg).powi(2)).sum::<f64>().sqrt();
        let weights = v.iter().map(|x| (x[0] - avg) / norm.max(1e-12)).collect();
        Self {
            label: label.into(),
            width,
            weights,
            keys: vec![],
        }
    }
    fn score(
        &self,
        band: &[f64],
        prefix: &[Vec<(f64, f64)>],
        right: Option<[usize; 2]>,
    ) -> Option<(f64, usize, usize)> {
        let w = self.width;
        let n = (10 * w) as f64;
        let [a, b] = right.unwrap_or([0, 256]);
        let end = b.min(256).checked_sub(w)?;
        let mut best = None;
        for (y, row) in prefix.iter().enumerate() {
            for x in a.saturating_sub(w)..=end {
                let (s, ss) = row[x + w];
                let (l, ll) = row[x];
                let var = ss - ll - (s - l).powi(2) / n;
                if var < 196. * n {
                    continue;
                }
                let mut dot = 0.;
                for j in 0..10 {
                    let k = (y + j) * 256 + x;
                    dot += self.weights[j * w..(j + 1) * w]
                        .iter()
                        .zip(&band[k..k + w])
                        .map(|(a, b)| a * b)
                        .sum::<f64>()
                }
                let score = dot / var.sqrt();
                if score >= 0.78 && best.is_none_or(|(v, _, _)| score > v) {
                    best = Some((score, x, y))
                }
            }
        }
        best
    }
}
fn read(titles: &[Title], top: &Image, right: Option<[usize; 2]>) -> Value {
    read_filtered(titles, top, right, &[])
}
fn read_filtered(
    titles: &[Title],
    top: &Image,
    right: Option<[usize; 2]>,
    targets: &[usize],
) -> Value {
    let band: Vec<_> = top.data[..18 * 256]
        .iter()
        .map(|&p| gray(p) as f64)
        .collect();
    let mut prefix = vec![vec![(0., 0.); 257]; 9];
    for (y, row) in prefix.iter_mut().enumerate() {
        for x in 0..256 {
            let (mut s, mut ss) = row[x];
            for j in 0..10 {
                let a = band[(y + j) * 256 + x];
                s += a;
                ss += a * a
            }
            row[x + 1] = (s, ss)
        }
    }
    if !targets.is_empty()
        && !targets
            .iter()
            .any(|&i| titles[i].score(&band, &prefix, right).is_some())
    {
        return Value::Null;
    }
    let mut near: Vec<_> = titles
        .iter()
        .filter_map(|t| t.score(&band, &prefix, right).map(|(v, x, y)| (v, x, y, t)))
        .collect();
    near.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.3.label.cmp(&a.3.label)));
    if near.is_empty() {
        return Value::Null;
    }
    let limit = near[0].0 - 0.035;
    near.retain(|a| a.0 >= limit);
    let &(score, x, y, title) = near.iter().rev().max_by_key(|a| a.3.width).unwrap();
    if score < 0.86 {
        return Value::Null;
    }
    for (_, u, v, t) in near {
        let Some(pos) = title.label.find(&t.label) else {
            return Value::Null;
        };
        if u.abs_diff(x + 10 * title.label[..pos].chars().count()) > 1 || v.abs_diff(y) > 1 {
            return Value::Null;
        }
    }
    json!({"title":title.label,"keys":title.keys,"xy":[x,y],"score":round(score,1e4)})
}
fn round(x: f64, f: f64) -> f64 {
    (x * f).round_ties_even() / f
}
// Multi-channel TM_CCOEFF_NORMED, with a separate mean per channel.
fn register(image: &Image, t: &Image) -> (f64, usize, usize) {
    register_except(image, t, None)
}
fn register_except(image: &Image, t: &Image, skip: Option<(usize, usize)>) -> (f64, usize, usize) {
    register_above(image, t, skip, -1.)
}
fn summed_areas(image: &Image) -> Vec<[i64; 4]> {
    let stride = image.w + 1;
    let mut sums = vec![[0i64; 4]; stride * (image.h + 1)];
    for y in 0..image.h {
        let mut row = [0; 4];
        for x in 0..image.w {
            let p = image.at(x, y);
            for j in 0..3 {
                row[j] += p[j] as i64;
                row[3] += (p[j] as i64).pow(2)
            }
            let k = y * stride + x + 1;
            sums[k + stride] = std::array::from_fn(|i| row[i] + sums[k][i])
        }
    }
    sums
}
fn area(sums: &[[i64; 4]], a: usize, w: usize, dy: usize) -> [f64; 4] {
    let b = a + dy;
    [0, 1, 2, 3].map(|i| (sums[b + w][i] - sums[b][i] - sums[a + w][i] + sums[a][i]) as f64)
}
// Channel sums and the norm of the zero-mean residual at every tile origin.
fn projected(image: &Image, sums: &[[i64; 4]], w: usize, h: usize) -> Vec<[f64; 4]> {
    let stride = image.w + 1;
    let mut tiles = vec![[0.; 4]; stride * (image.h + 1 - h)];
    for y in 0..=image.h - h {
        for x in 0..=image.w - w {
            let a = y * stride + x;
            let [u, v, r, sq] = area(sums, a, w, h * stride);
            let rem = (sq - (u * u + v * v + r * r) / (w * h) as f64)
                .max(0.)
                .sqrt();
            tiles[a] = [u, v, r, rem];
        }
    }
    tiles
}
pub(crate) struct HallTemplates {
    sums: Vec<[i64; 4]>,
    coarse: Vec<[f64; 4]>,
    fine: Vec<[f64; 4]>,
    last: std::cell::Cell<Option<(usize, usize)>>,
}
impl Mini {
    fn hall_match(&self, top: &Image) -> (f64, usize, usize) {
        let t = top.crop([16, 18, 224, 152]);
        let image = &self.image;
        if image.w < t.w || image.h < t.h {
            return (-1., 0, 0);
        }
        let templates = self.hall.get_or_init(|| {
            let sums = summed_areas(image);
            HallTemplates {
                // 7 x 4 equal blocks cover the entire 224 x 152 window.
                coarse: projected(image, &sums, 32, 38),
                fine: projected(image, &sums, 8, 8),
                sums,
                last: Default::default(),
            }
        });
        match_templates(image, &t, None, 0.53, Some(templates))
    }
}
fn register_above(
    image: &Image,
    t: &Image,
    skip: Option<(usize, usize)>,
    floor: f64,
) -> (f64, usize, usize) {
    match_templates(image, t, skip, floor, None)
}
fn match_templates(
    image: &Image,
    t: &Image,
    skip: Option<(usize, usize)>,
    floor: f64,
    hall: Option<&HallTemplates>,
) -> (f64, usize, usize) {
    if image.w < t.w || image.h < t.h {
        return (-1., 0, 0);
    }
    let n = t.data.len() as f64;
    let mut mean = [0.; 3];
    let mut var = 0.;
    for p in &t.data {
        for j in 0..3 {
            mean[j] += p[j] as f64;
            var += (p[j] as f64).powi(2)
        }
    }
    for m in &mut mean {
        *m /= n;
        var -= *m * *m * n
    }
    let mut best = (-1., 0, 0);
    if var <= 0. {
        return best;
    }
    let stride = image.w + 1;
    let scratch;
    let sums = if let Some(cache) = hall {
        &cache.sums
    } else {
        scratch = summed_areas(image);
        &scratch
    };
    let score_at = |x: usize, y: usize, denom: f64, bias: f64| {
        let mut dot = 0u64;
        for j in 0..t.h {
            let k = (y + j) * image.w + x;
            let row = &image.data[k..k + t.w];
            let refrow = &t.data[j * t.w..(j + 1) * t.w];
            dot += row
                .as_flattened()
                .iter()
                .zip(refrow.as_flattened())
                .map(|(&x, &y)| x as u64 * y as u64)
                .sum::<u64>();
        }
        (dot as f64 - bias) / denom
    };
    // Test the previous ROM template first. This is a lower bound on the
    // winning score, not permission to accept a stale scroll or marker.
    let last = hall.and_then(|cache| cache.last.get());
    if let Some((x, y)) = last {
        let [b, g, r, ss] = area(sums, y * stride + x, t.w, t.h * stride);
        let norm = ss - (b * b + g * g + r * r) / n;
        let bias = mean[0] * b + mean[1] * g + mean[2] * r;
        best = (score_at(x, y, (var * norm).sqrt(), bias), x, y);
    }
    // A padded hall has >54,000 shifts. Bound the SAME normalized
    // correlation using disjoint tile means and Cauchy-Schwarz on each
    // zero-mean residual. Only discard shifts that cannot win; never round
    // a position to a tile or replace the pixel-level objective.
    // On the two room maps, refine with 4x4 or 8x8 tiles. A
    // partial sum of squared differences between the normalized tile
    // means and residual lengths is <= 2-2*NCC. Never use the bound as
    // the score. Compute each overlapping image tile once per picture.
    let refine = floor > 0. && t.w.is_multiple_of(8) && t.h.is_multiple_of(8);
    let tile = if hall.is_some() { 8 } else { 4 };
    let side = tile as f64;
    let inv_side = 1. / side;
    let local_tiles;
    let mut tiles: &[[f64; 4]] = &[];
    let mut reference = vec![];
    if refine {
        tiles = if let Some(cache) = hall {
            &cache.fine
        } else {
            local_tiles = projected(image, sums, tile, tile);
            &local_tiles
        };
        for y in (0..t.h).step_by(tile) {
            for x in (0..t.w).step_by(tile) {
                let mut s = [0.; 3];
                let mut sq = 0.;
                for j in y..y + tile {
                    for i in x..x + tile {
                        for (k, c) in t.at(i, j).into_iter().enumerate() {
                            s[k] += c as f64;
                            sq += (c as f64).powi(2);
                        }
                    }
                }
                let rem = (sq - s.iter().map(|x| x * x).sum::<f64>() / (side * side))
                    .max(0.)
                    .sqrt();
                let [b, g, r] = [0, 1, 2].map(|i| (s[i] / side - side * mean[i]) / var.sqrt());
                let v = [b, g, r, rem / var.sqrt()];
                reference.push((
                    y * stride + x,
                    v,
                    OrderedFloat(v.iter().map(|x| x * x).sum::<f64>()),
                ));
            }
        }
        reference.sort_unstable_by_key(|v| std::cmp::Reverse(v.2));
    }
    let mut blocks = vec![];
    let height = if hall.is_some() { 38 } else { 32 };
    for y in (0..t.h).step_by(height) {
        for x in (0..t.w).step_by(32) {
            let w = 32.min(t.w - x);
            let h = height.min(t.h - y);
            let mut s = [0.; 3];
            let mut sq = 0.;
            for j in y..y + h {
                for i in x..x + w {
                    let p = t.at(i, j);
                    for k in 0..3 {
                        s[k] += p[k] as f64;
                        sq += (p[k] as f64).powi(2)
                    }
                }
            }
            let inv = 1. / (w * h) as f64;
            let residual = (sq - inv * s.iter().map(|x| x * x).sum::<f64>())
                .max(0.)
                .sqrt();
            blocks.push((
                y * stride + x,
                w,
                h * stride,
                inv,
                s.map(|x| x * inv),
                residual,
            ));
        }
    }
    let mut candidates = vec![];
    for y in 0..=image.h - t.h {
        for x in 0..=image.w - t.w {
            if skip.is_some_and(|(u, v)| u.abs_diff(x) <= 4 && v.abs_diff(y) <= 4) {
                continue;
            }
            if last == Some((x, y)) {
                continue;
            }
            let a = y * stride + x;
            let [s0, s1, s2, ss] = area(sums, a, t.w, t.h * stride);
            let norm = ss - (s0 * s0 + s1 * s1 + s2 * s2) / n;
            if norm <= 0. {
                continue;
            }
            let denom = (var * norm).sqrt();
            let bias = mean[0] * s0 + mean[1] * s1 + mean[2] * s2;
            let mut upper = 0.;
            if let Some(cache) = hall {
                for &(offset, _, _, _, m, r) in &blocks {
                    let [b, g, red, rem] = cache.coarse[a + offset];
                    upper += m[0] * b + m[1] * g + m[2] * red + r * rem;
                }
            } else {
                for &(offset, w, dy, inv, m, r) in &blocks {
                    let [b, g, red, sq] = area(sums, a + offset, w, dy);
                    let rem = (sq - inv * (b * b + g * g + red * red)).max(0.);
                    upper += m[0] * b + m[1] * g + m[2] * red + r * rem.sqrt();
                }
            }
            let bound = (upper - bias) / denom;
            if bound + 1e-7 >= floor.max(best.0) {
                candidates.push((bound, x, y, denom, bias));
            }
        }
    }
    // In the small entrance map nearly every shift passes the coarse
    // bound. Traverse in image order to reuse overlapping fine tiles.
    let sorted = !refine || hall.is_some();
    if sorted {
        candidates.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    }
    'candidate: for (upper, x, y, denom, bias) in candidates {
        if upper + 1e-7 < best.0 {
            if sorted {
                break;
            }
            continue;
        }
        if refine {
            let a = y * stride + x;
            let b = a + t.h * stride;
            let scale = var.sqrt() / denom;
            let [ub, ug, ur] = [0, 1, 2].map(|i| {
                (sums[b + t.w][i] - sums[b][i] - sums[a + t.w][i] + sums[a][i]) as f64 * (side / n)
            });
            let limit = 2. - 2. * floor.max(best.0) + 1e-7;
            let mut error = 0.;
            for &(offset, [tb, tg, tr, tn], _) in &reference {
                let [b, g, r, n] = tiles[a + offset];
                error += ((b * inv_side - ub) * scale - tb).powi(2)
                    + ((g * inv_side - ug) * scale - tg).powi(2)
                    + ((r * inv_side - ur) * scale - tr).powi(2)
                    + (n * scale - tn).powi(2);
                if error > limit {
                    continue 'candidate;
                }
            }
        }
        let score = score_at(x, y, denom, bias);
        if score > best.0 || (score == best.0 && (y, x) < (best.2, best.1)) {
            best = (score, x, y)
        }
    }
    if let Some(cache) = hall {
        cache.last.set((best.0 > floor).then_some((best.1, best.2)));
    }
    best
}
fn lower(pixel: i64, scale: i64) -> i64 {
    let (mut a, mut b) = (-(1 << 27), 1 << 27);
    while a < b {
        let m = (a + b) >> 1;
        if ((mul(m, scale) as f32 / 4096.) as i64) < pixel {
            a = m + 1
        } else {
            b = m
        }
    }
    a
}
impl Mini {
    fn marker(&self, top: &Image, hall: bool, left: usize, upper: usize) -> Option<Marker> {
        let (dx, dy) = (if hall { 16 } else { 10 } - left as i64, 18 - upper as i64);
        let mut mask = vec![false; 256 * 192];
        for y in 18..170 {
            for x in if hall { 16..240 } else { 0..256 } {
                let (u, v) = (x as i64 - dx, y as i64 - dy);
                if !(0..self.image.w as i64).contains(&u) || !(0..self.image.h as i64).contains(&v)
                {
                    continue;
                }
                let refp = self.image.at(u as usize, v as usize);
                let p = top.at(x, y);
                mask[y * 256 + x] = p.iter().all(|&c| c < 90)
                    && (0..3).map(|i| refp[i] as i32 - p[i] as i32).sum::<i32>() > 150
            }
        }
        let mut pts = vec![];
        for comp in components(mask, 256) {
            let [x, y, w, h] = comp.rect;
            if hall {
                if (3..=100).contains(&comp.area) && w.max(h) <= 25 {
                    pts.extend([
                        [x as f64, y as f64],
                        [(x + w - 1) as f64, (y + h - 1) as f64],
                    ])
                }
            } else if (3..=35).contains(&comp.area) && (2..=9).contains(&w) && (2..=9).contains(&h)
            {
                pts.push(comp.center)
            }
        }
        if pts.is_empty() {
            return None;
        }
        let pad = if hall { HALL_PAD as i64 } else { 0 };
        let shift = [dx + pad, dy + pad];
        Some([0, 1].map(|k| {
            let offset = (shift[k] + self.origin[k]) as f64;
            let a = pts
                .iter()
                .map(|p| p[k] - offset)
                .fold(f64::INFINITY, f64::min);
            let b = pts
                .iter()
                .map(|p| p[k] - offset)
                .fold(f64::NEG_INFINITY, f64::max);
            [
                lower((a - 1.5).ceil() as i64, self.scale),
                lower((b + 1.5).floor() as i64 + 1, self.scale) - 1,
            ]
        }))
    }
}
fn locate(
    maps: &Map<String, Mini>,
    title: &Value,
    top: &Image,
) -> (Option<&'static str>, Option<Marker>, Option<[i64; 2]>) {
    if title["keys"] == json!(["D04"]) {
        return (Some("D04"), None, None);
    }
    let Some(keys) = title["keys"].as_array() else {
        return (None, None, None);
    };
    let roi = top.crop([10, 18, 235, 152]);
    let n = roi.data.len() as f64;
    let avg = roi.data.iter().map(|p| p[1] as f64).sum::<f64>() / n;
    if roi
        .data
        .iter()
        .map(|p| (p[1] as f64 - avg).powi(2))
        .sum::<f64>()
        < 36. * n
    {
        return (None, None, None);
    }
    for name in ["F05", "F06", "D04M01", "D04M02"] {
        if !keys.iter().any(|k| k == name) {
            continue;
        }
        let m = &maps[name];
        let (score, x, y) = match name {
            "D04M01" => register_above(top, &m.image, None, 0.53),
            "D04M02" => m.hall_match(top),
            _ => register(&m.image, &roi),
        };
        if (name.starts_with('F') && score >= 0.75) || (name.starts_with('D') && score > 0.53) {
            return (
                Some(name),
                if name == "D04M01" {
                    None
                } else {
                    m.marker(top, name == "D04M02", x, y)
                },
                (name == "D04M02").then_some([
                    16 + HALL_PAD as i64 - x as i64 + m.origin[0],
                    18 + HALL_PAD as i64 - y as i64 + m.origin[1],
                ]),
            );
        }
    }
    (None, None, None)
}
fn direction(image: &Image) -> Option<i64> {
    let (mut n, mut min, mut max) = (0, i64::MAX, 0);
    let (mut xx, mut xz, mut zz, mut sx, mut sz) = (0, 0, 0, 0, 0);
    for (i, p) in image.data.iter().enumerate() {
        let [b, g, r] = p.map(i64::from);
        if b > 192 && b - r > 120 && g - r > 52 && b - g > 27 {
            let (x, z) = ((i % 256) as i64 - 127, (i / 256) as i64 - 101);
            let d = x * x + z * z;
            min = min.min(d);
            max = max.max(d);
            n += 1;
            if d > 100 {
                xx += x * x;
                xz += x * z;
                zz += z * z;
                sx += x;
                sz += z
            }
        }
    }
    if n <= 50 || min >= 100 || max < 225 {
        return None;
    }
    let angle = 0.5 * ((2 * xz) as f64).atan2((xx - zz) as f64);
    let (z, x) = angle.sin_cos();
    let dot = sx as f64 * x + sz as f64 * z;
    let sign = if dot == 0. { 0. } else { dot.signum() };
    Some((((x * sign).atan2(z * sign) * 4096.).round_ties_even() as i64).rem_euclid(TAU))
}
#[derive(Default)]
struct Tracker {
    serial: usize,
    active: Map<usize, (f64, Option<usize>, [f64; 2], usize)>,
    first: Map<usize, f64>,
    sent: Set<usize>,
}
impl Tracker {
    fn assign(&mut self, now: f64, objects: &mut [Hit], usable: bool, hold: f64) {
        self.active.retain(|_, (t, _, _, count)| {
            let dt = now - *t;
            dt >= 0. && dt <= if *count >= 2 { hold } else { 0.24 }
        });
        let mut proposals = vec![];
        for (i, h) in objects.iter().enumerate() {
            for (&id, (t, sp, p, _)) in &self.active {
                let d = (h.foot[0] - p[0]).hypot(h.foot[1] - p[1]);
                if *sp == h.species && d <= 9. + 230. * (now - t) {
                    proposals.push((OrderedFloat(d), i, id))
                }
            }
        }
        proposals.sort();
        let mut used = Set::new();
        for (_, j, id) in proposals {
            if objects[j].track == 0 && used.insert(id) {
                objects[j].track = id
            }
        }
        for h in objects.iter_mut() {
            if h.track == 0 {
                self.serial += 1;
                h.track = self.serial
            }
            h.samples = self.active.get(&h.track).map_or(1, |x| x.3 + 1);
            self.active
                .insert(h.track, (now, h.species, h.foot, h.samples));
        }
        self.first.retain(|k, _| self.active.contains_key(k));
        self.sent.retain(|k| self.active.contains_key(k));
        for k in self.active.keys() {
            self.first.entry(*k).or_insert(now);
        }
        let visible = objects
            .iter()
            .filter(|o| o.samples >= 2 && o.species.is_some())
            .count();
        for h in objects {
            if h.samples >= 2 && h.species.is_some() {
                let ready =
                    usable && (visible > 1 || round(now - self.first[&h.track], 1e6) >= 0.2);
                h.new_configuration = Some(ready && self.sent.insert(h.track))
            }
        }
    }
}
pub struct Vision {
    titles: Vec<Title>,
    maps: Map<String, Mini>,
    right: Option<[usize; 2]>,
    bank: Bank,
    allowed: Map<String, Set<usize>>,
    tracks: Tracker,
    prev: Option<&'static str>,
    announced: bool,
    hz: f64,
    last: f64,
}
impl Vision {
    pub fn new(rom: &Rom, v: &Value) -> Result<Self> {
        ensure!(!rom.groups.is_empty(), "vision requires JPN ROM");
        let mut allowed = Map::new();
        let mut ids = Set::new();
        for (k, id) in [("F05", 20005), ("F06", 20006), ("D04M02", 7402)] {
            let species: Set<_> = rom
                .groups
                .get(&id)
                .ok_or("missing encounter groups")?
                .iter()
                .flat_map(|g| g.entries.iter().filter(|x| x.1 > 0).map(|x| x.0))
                .collect();
            ids.extend(&species);
            allowed.insert(k.into(), species);
        }
        let hz = read!(v, "hz", f64, 15.);
        ensure!(hz > 0. && hz <= 240., "invalid sample frequency");
        let bank = Bank::new(rom, &ids, read!(v, "threshold", f64, 0.65))?;
        Ok(Self {
            bank,
            allowed,
            titles: rom::maps::titles(rom)?,
            maps: rom::maps::maps(rom)?,
            tracks: Tracker::default(),
            right: read!(v["right_edge"], Option<[usize; 2]>),
            prev: None,
            announced: false,
            hz,
            last: f64::NEG_INFINITY,
        })
    }
    pub fn info(&self) -> Value {
        json!({"views":self.bank.len(),"titles":self.titles.len(),"allowed":self.allowed})
    }
    pub fn frame(
        &mut self,
        rom: &Rom,
        mut session: Option<&mut live::Online>,
        pts: f64,
        rgba: &[u8],
    ) -> Result<Value> {
        ensure!(
            rgba.len() == 512 * 192 * 4 && pts.is_finite(),
            "expected 512x192 RGBA and finite pts"
        );
        let screen = |x: usize| Image {
            w: 256,
            h: 192,
            data: rgba
                .as_chunks::<2048>()
                .0
                .iter()
                .flat_map(|row| {
                    row[x..x + 1024]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| [p[2], p[1], p[0]])
                })
                .collect(),
        };
        let bottom = screen(1024);
        let target = direction(&bottom);
        if !self.announced
            && let Some(s) = session.as_mut()
        {
            s.query(rom, &json!({"op":"cue","pts":pts,"target":target}))?;
        }
        if pts - self.last < 1. / self.hz - 1e-6 {
            return Ok(Value::Null);
        }
        self.last = pts;
        let top = screen(0);
        let dark = top
            .data
            .iter()
            .chain(&bottom.data)
            .flatten()
            .all(|&x| x < 24);
        let title = if dark {
            Value::Null
        } else {
            read(&self.titles, &top, self.right)
        };
        let (name, marker, _) = if dark {
            (Some("dark"), None, None)
        } else {
            locate(&self.maps, &title, &top)
        };
        if self.prev != name {
            self.tracks.active.clear();
            self.prev = name
        }
        let mut objects = if let Some(ids) = name.and_then(|k| self.allowed.get(k)) {
            self.bank.locate(&bottom, ids, name == Some("D04M02"))
        } else {
            vec![]
        };
        self.tracks.assign(
            pts,
            &mut objects,
            marker.is_some() || name == Some("D04M02"),
            0.50,
        );
        let sightings: Vec<_> = objects
            .iter()
            .filter(|h| name == Some("D04M02") && h.new_configuration == Some(true))
            .map(|h| h.track)
            .collect();
        let mut row = json!({
            "pts":pts,"map":name,"map_text":title,"player_xz":marker,"target":target,
            "objects":objects,"at":null,"shrine":null,"certified":false,
            "shrine_sightings":sightings
        });
        if let Some(s) = session {
            row["at"] = s.query(rom, &row)?;
            if !self.announced && name == Some("D04M01") {
                row["shrine"] = s.query(rom, &json!({"op":"arrival"}))?;
                self.announced = true
            }
        }
        Ok(row)
    }
}
