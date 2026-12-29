//! vision/rom_match.py plus hall-only fog proposals. No AT input.
use super::*;
use rom::renderer;
use std::array::from_fn;
mod fog;
type Rank = (f64, usize, Rect, Option<usize>);
#[derive(Serialize)]
pub(super) struct Hit {
    pub species: Option<usize>,
    score: f64,
    pub(super) xywh: Rect,
    pub foot: [f64; 2],
    view: String,
    pub track: usize,
    pub samples: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_configuration: Option<bool>,
}
fn level(image: &Image) -> Option<Image> {
    let mut hist = [[0; 256]; 3];
    for p in &image.data {
        for i in 0..3 {
            hist[i][p[i] as usize] += 1
        }
    }
    let quantile = |q: f64| {
        hist.map(|h| {
            let mut n = 0;
            for (i, a) in h.into_iter().enumerate() {
                n += a;
                if n as f64 >= image.data.len() as f64 * q {
                    return i as f64;
                }
            }
            255.
        })
    };
    let lo = quantile(0.001);
    let hi = quantile(0.999);
    let mut spans = [0, 1, 2].map(|j| hi[j] - lo[j]);
    spans.sort_by(f64::total_cmp);
    let span = spans[1];
    if span <= 80. || span >= 170. {
        return None;
    }
    let gain = (215. / span).min(1.65);
    Some(Image {
        w: image.w,
        h: image.h,
        data: image
            .data
            .iter()
            .map(|p| from_fn(|j| ((p[j] as f64 - lo[j]) * gain).round_ties_even() as u8))
            .collect(),
    })
}
fn blobs(im: &Image, pixels: impl Iterator<Item = bool>) -> Vec<Component> {
    let mut mask = vec![false; im.data.len()];
    for (i, on) in pixels.enumerate() {
        if !on {
            continue;
        }
        let (x, y) = (i % im.w, i / im.w);
        for j in y.saturating_sub(1)..=(y + 1).min(im.h - 1) {
            mask[j * im.w + x.saturating_sub(1)..=j * im.w + (x + 1).min(im.w - 1)].fill(true);
        }
    }
    components(mask, im.w)
}
fn proposals(image: &Image, hall: bool) -> (Vec<Rect>, Vec<u8>) {
    let k = gaussian(1.1, 2);
    let mut quantized = vec![];
    let mut err = 0.;
    for &v in &k[..2] {
        let x = v * 256. + err;
        let rounded = x.round_ties_even();
        err = x - rounded;
        quantized.push(rounded / 256.)
    }
    let (a, b) = (quantized[0], quantized[1]);
    let sm = blur(
        &image
            .data
            .iter()
            .map(|p| p.map(f64::from))
            .collect::<Vec<_>>(),
        image.w,
        &[a, b, 1. - 2. * (a + b), b, a],
    );
    let mut high = Vec::with_capacity(sm.len());
    let mut detail = Vec::new();
    for (p, q) in image.data.iter().zip(sm) {
        let diff = [0, 1, 2].map(|k| p[k].abs_diff(q[k].round() as u8));
        high.push(*diff.iter().max().unwrap());
        if hall {
            // Bandages and metallic highlights survive in all channels.
            // Do not join them to a coloured edge through one channel alone.
            detail.push(if p[0].abs_diff(p[2]) < 45 {
                *diff.iter().min().unwrap()
            } else {
                0
            });
        }
    }
    let mut seen = Set::new();
    let mut boxes = vec![];
    let red: Vec<_> = image
        .data
        .iter()
        .map(|&[_, g, r]| r.saturating_sub(g))
        .collect();
    let planes = [12, 20, 8, 16, 6].map(|t| (&high, t));
    for (plane, threshold) in planes
        .into_iter()
        .chain([(&red, 45), (&detail, 8), (&detail, 12)])
    {
        if plane.is_empty() {
            continue;
        }
        for comp in blobs(image, plane.iter().map(|&v| v > threshold)) {
            let [x, y, w, h] = comp.rect;
            let ratio = w as f64 / h as f64;
            if w.min(h) < 9
                || w.max(h) > 98
                || comp.area * 100 < 32 * w * h
                || comp.area < 65
                || ratio <= 0.28
                || ratio >= 2.5
                || 2 * x + w > 418 && 2 * y + h < 76
            {
                continue;
            }
            let rect = [x + 2, y + 2, w - 4, h - 4];
            if seen.insert(rect) {
                boxes.push(rect)
            }
        }
    }
    (boxes, high)
}
fn camera_scale([_, y, _, h]: Rect) -> f32 {
    1.08 + 0.005 * (y as f32 + h as f32 / 2.)
}
// INTER_AREA uses area weights when shrinking both axes, two taps when
// enlarging. Only the camera crop is rounded back to 8-bit before patch().
fn resize<const N: usize>(data: &[[f64; N]], stride: usize, [x, y, w, h]: Rect) -> Vec<[f64; N]> {
    let taps = |n: usize| -> Vec<Vec<(usize, f64)>> {
        (0..16)
            .map(|i| {
                let start = i * n;
                let end = start + n;
                if w >= 16 && h >= 16 {
                    (start / 16..end.div_ceil(16))
                        .map(|j| {
                            (
                                j,
                                ((16 * (j + 1)).min(end) - (16 * j).max(start)) as f64 / n as f64,
                            )
                        })
                        .collect()
                } else {
                    let j = start / 16;
                    let f = (end as f64 / n as f64 - (j + 1) as f64 * 16. / n as f64)
                        .max(0.)
                        .fract();
                    vec![(j, 1. - f), ((j + 1).min(n - 1), f)]
                }
            })
            .collect()
    };
    let xs = taps(w);
    let ys = taps(h);
    let mut out = Vec::with_capacity(256);
    for yr in ys {
        for xr in &xs {
            let mut p = [0.; N];
            for &(j, b) in &yr {
                for &(i, a) in xr {
                    let q = data[(y + j) * stride + x + i];
                    for k in 0..N {
                        p[k] += q[k] * a * b
                    }
                }
            }
            out.push(p)
        }
    }
    out
}
fn edges(p: &[[f64; 3]]) -> Vec<f32> {
    let l: Vec<_> = p
        .iter()
        .map(|[b, g, r]| 0.114 * b + 0.587 * g + 0.299 * r)
        .collect();
    let get = |x, y| l[reflect(y, 16) * 16 + reflect(x, 16)];
    let mut hist = vec![];
    for y in 0..16 {
        for x in 0..16 {
            let mut u = 0.;
            let mut v = 0.;
            for k in -1..=1 {
                let w = if k == 0 { 2. } else { 1. };
                u += w * (get(x + 1, y + k) - get(x - 1, y + k));
                v += w * (get(x + k, y + 1) - get(x + k, y - 1))
            }
            let norm = (u * u + v * v + 1.).sqrt();
            let diag = 7071. / 10000.;
            hist.push(
                [u, v, (u + v) * diag, (u - v) * diag].map(|a| (a / norm).powi(4) * norm.min(150.)),
            )
        }
    }
    let sm = blur(&hist, 16, &gaussian(0.9, 2));
    let norm = sm
        .iter()
        .flatten()
        .map(|x| x * x)
        .sum::<f64>()
        .sqrt()
        .max(1.);
    sm.into_iter()
        .flatten()
        .map(|x| (x / norm) as f32)
        .collect()
}
struct Patch {
    gray: Vec<f32>,
    color: Vec<[f32; 2]>,
    edge: Vec<f32>,
    peaks: [f32; 7],
}
impl Patch {
    fn new(p: &[[f64; 3]]) -> Self {
        let gray = p
            .iter()
            .map(|[b, g, r]| ((b + 2. * g + r) / 4.) as f32)
            .collect();
        let color: Vec<_> = p
            .iter()
            .map(|[b, g, r]| [(b - g) as f32, (r - g) as f32])
            .collect();
        let peaks = from_fn(|i| {
            let mut values: Vec<_> = color
                .iter()
                .map(|&[b, r]| [r, r - b, -b, -r, b - r, b, (b + r) / 2.][i])
                .collect();
            values.select_nth_unstable_by(248, f32::total_cmp).1.max(0.)
        });
        Self {
            gray,
            color,
            edge: edges(p),
            peaks,
        }
    }
}
fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
struct Template {
    name: String,
    species: usize,
    neutral: bool,
    body: Option<fog::Body>,
    bounds: [f32; 2],
    mask: Vec<f32>,
    texture: Vec<f32>,
    edge: Vec<f32>,
    chroma: Vec<[f32; 2]>,
    energy: f32,
    peaks: [f32; 7],
    saturation: f32,
}
impl Template {
    fn new(v: renderer::View) -> Self {
        let (mut x, mut y, mut u, mut w) = (80, 80, 0, 0);
        let pixels: Vec<_> = v
            .image
            .iter()
            .enumerate()
            .map(|(i, &[b, g, r, alpha])| {
                if alpha != 0 {
                    x = x.min(i % 80);
                    y = y.min(i / 80);
                    u = u.max(i % 80);
                    w = w.max(i / 80)
                }
                let a = alpha as f64 / 255.;
                let [b, g, r] = [b, g, r].map(|x| x as f64 * a + 100. * (1. - a));
                [b, g, r, a]
            })
            .collect();
        let tile = resize(&pixels, 80, [x, y, u + 1 - x, w + 1 - y]);
        let p = Patch::new(
            &tile
                .iter()
                .map(|&[b, g, r, _]| [b, g, r])
                .collect::<Vec<_>>(),
        );
        let sum = tile.iter().map(|v| v[3]).sum::<f64>();
        let mask: Vec<_> = tile.iter().map(|v| (v[3] / sum) as f32).collect();
        let mean = dot(&p.gray, &mask);
        let centered: Vec<_> = p.gray.iter().map(|g| g - mean).collect();
        let norm = (centered
            .iter()
            .zip(&mask)
            .map(|(c, m)| c * c * m)
            .sum::<f32>()
            + 1.)
            .sqrt();
        let texture = centered
            .iter()
            .zip(&mask)
            .map(|(c, m)| c * m / norm)
            .collect();
        let chroma: Vec<_> = p
            .color
            .iter()
            .zip(&mask)
            .map(|(c, m)| c.map(|x| x * m * 0.5))
            .collect();
        let energy = dot(chroma.as_flattened(), p.color.as_flattened());
        Self {
            body: fog::Body::render(&v),
            name: v.name,
            species: v.species,
            neutral: false,
            bounds: v.bounds.map(|x| x as f32),
            mask,
            texture,
            edge: p.edge,
            chroma,
            energy,
            peaks: p.peaks,
            saturation: dot(&p.peaks, &p.peaks),
        }
    }
    fn score(&self, p: &Patch, rect: Rect, variation: f32, contrast: f32) -> f32 {
        let mut sum = 0.;
        let mut sq = 0.;
        let mut color = 0.;
        for i in 0..256 {
            let g = p.gray[i];
            let m = self.mask[i];
            sum += m * g;
            sq += m * g * g;
            let [b, r] = p.color[i];
            color += m * 0.5 * (b * b + r * r)
        }
        let variance = sq - sum * sum;
        let texture = dot(&self.texture, &p.gray) / (variance.max(0.) + 36.).sqrt();
        let contour = dot(&self.edge, &p.edge);
        if contour < 0.7 && texture < 0.35 {
            return 0.;
        }
        let [_, _, w, h] = rect.map(|x| x as f32);
        let ratio = (w / self.bounds[0]).ln();
        let vertical = (h / self.bounds[1]).ln();
        let size = (ratio + vertical) / 2. - camera_scale(rect).ln();
        let penalty = 0.55 * size * size + 0.32 * (ratio - vertical).powi(2);
        if self.neutral {
            if contour < 0.75 || variation >= 225. || variance <= 80. {
                return 0.;
            }
            return (0.5 * contour + 0.35 * texture + 0.15 * (-variation / 400.).exp()
                - penalty
                - 0.05
                + 0.16 * contrast.clamp(0., 1.))
            .min(1.);
        }
        let c = dot(self.chroma.as_flattened(), p.color.as_flattened());
        let scale = (c / (self.energy + 1.)).clamp(0.35, 1.2);
        let residual = color + scale * (scale * self.energy - 2. * c);
        let hue = (-residual.max(0.) / 900.).exp();
        let mut score = 0.38 * contour + 0.32 * texture + 0.30 * hue - penalty;
        if self.saturation > 15000. {
            let cross = dot(&self.peaks, &p.peaks);
            let atten = (cross / (self.saturation + 1.)).clamp(0.48, 1.15);
            let error = dot(&p.peaks, &p.peaks) + atten * (atten * self.saturation - 2. * cross);
            let agreement = (-error.max(0.) / 3000.).exp();
            score += 0.27 * (agreement - 0.36) - 0.006 * (0.45 * self.peaks[0] - p.peaks[0]).max(0.)
        }
        score.min(1.)
    }
}
fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    (v[v.len() / 2] + v[(v.len() - 1) / 2]) / 2.
}
fn variance(xs: impl Iterator<Item = f32>) -> f32 {
    let mut s = 0.;
    let mut ss = 0.;
    for x in xs {
        s += x;
        ss += x * x
    }
    ss / 256. - (s / 256.).powi(2)
}
pub(super) struct Bank {
    views: Vec<Template>,
    threshold: f64,
}
impl Bank {
    pub fn new(rom: &Rom, ids: &Set<usize>, threshold: f64) -> Result<Self> {
        let mut views = vec![];
        renderer::views(rom, ids, |v| views.push(Template::new(v)))?;
        for &id in ids {
            let same = views.iter().filter(|t| t.species == id);
            let size = median(same.clone().map(|t| t.bounds[0].max(t.bounds[1])).collect());
            let peak = median(same.map(|t| t.saturation).collect());
            for t in &mut views {
                if t.species == id {
                    t.neutral = size < 14. && peak < 4000.
                }
            }
        }
        Ok(Self { views, threshold })
    }
    pub fn len(&self) -> usize {
        self.views.len()
    }
    pub fn locate(&self, im: &Image, ids: &Set<usize>, hall: bool) -> Vec<Hit> {
        let views: Vec<_> = self
            .views
            .iter()
            .filter(|t| ids.contains(&t.species))
            .collect();
        let mut ranked = vec![];
        let (proposals0, high) = proposals(im, hall);
        if hall {
            fog::compare(im, &high, &views, &mut ranked, self.threshold);
        }
        if (proposals0.is_empty() && ranked.is_empty()) || views.is_empty() {
            return vec![];
        }
        let compare = |image: &Image, boxes: Vec<Rect>, extra: bool, ranked: &mut Vec<Rank>| {
            let pixels: Vec<_> = image.data.iter().map(|p| p.map(f64::from)).collect();
            for rect in boxes {
                let [x, y, w, h] = rect;
                let mut tile = resize(&pixels, image.w, rect);
                for p in &mut tile {
                    *p = p.map(f64::round_ties_even)
                }
                let p = Patch::new(&tile);
                let variation = (variance(p.color.iter().map(|c| c[0]))
                    + variance(p.color.iter().map(|c| c[1])))
                    * 0.5;
                let mean = |r| {
                    let a = image.crop(r);
                    a.data.iter().flatten().map(|&x| x as usize).sum::<usize>() as f32
                        / (a.data.len() * 3) as f32
                };
                let above = mean([x - 2, y - 2, w + 4, 2])
                    .min(mean([x - 2, y - 2, 2, h + 2]))
                    .min(mean([x + w, y - 2, 2, h + 2]));
                let contrast = (above - p.gray.iter().sum::<f32>() / 256.)
                    / (variance(p.gray.iter().copied()).max(0.).sqrt() + 1.);
                let mut best = 0;
                let mut scores = vec![];
                for (i, t) in views.iter().enumerate() {
                    let s = t.score(&p, rect, variation, contrast);
                    scores.push(s);
                    if s > scores[best] {
                        best = i
                    }
                }
                let t = views[best];
                if extra && !t.neutral {
                    continue;
                }
                let score = scores[best] as f64 - if extra { 0.04 } else { 0. };
                if score < self.threshold
                    || hall
                        && t.body
                            .as_ref()
                            .is_some_and(|b| !b.plausible(image, rect, &high))
                {
                    continue;
                }
                // A smooth stone wall can match the outer silhouette of
                // bandages. Require detail throughout the proposed crop.
                if hall && !t.neutral && t.body.is_none() {
                    let sharp = (y..y + h)
                        .flat_map(|j| &high[j * image.w + x..j * image.w + x + w])
                        .filter(|&&v| v > 12)
                        .count();
                    if sharp * 6 < w * h {
                        continue;
                    }
                }
                let rival = views
                    .iter()
                    .zip(&scores)
                    .filter(|(v, _)| v.species != t.species)
                    .map(|(_, s)| *s)
                    .fold(-1., f32::max);
                ranked.push((
                    score,
                    best,
                    rect,
                    (scores[best] - rival > 0.04).then_some(t.species),
                ))
            }
        };
        compare(im, proposals0, false, &mut ranked);
        if views.iter().any(|t| t.neutral)
            && let Some(extra) = level(im)
        {
            compare(&extra, proposals(&extra, false).0, true, &mut ranked)
        }
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut hits = Vec::<Hit>::new();
        'next: for (score, i, rect, species) in ranked {
            let [x, y, w, h] = rect;
            for old in &mut hits {
                let [u, v, a, b] = old.xywh;
                let area = (u + a).min(x + w).saturating_sub(u.max(x))
                    * (v + b).min(y + h).saturating_sub(v.max(y));
                if area * 100 > 35 * (a * b).min(w * h) {
                    if old.species != Some(views[i].species) && score >= old.score - 0.04 {
                        old.species = None
                    }
                    continue 'next;
                }
            }
            hits.push(Hit {
                species,
                score: round(score, 1e4),
                xywh: rect,
                foot: [(x + w / 2) as f64, (y + h) as f64],
                view: views[i].name.clone(),
                track: 0,
                samples: 0,
                new_configuration: None,
            })
        }
        hits
    }
}
