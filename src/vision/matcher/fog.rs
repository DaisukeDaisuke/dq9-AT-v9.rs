//! The hall has moving, coloured fog. The outline of a weapon often vanishes
//! or joins another sprite. Compare the warm part of a pose independently of
//! those edges. All references (including their physical sizes) come from ROM.
use super::*;

fn warm([b, g, r]: Pixel) -> bool {
    r.saturating_sub(b) > 35 && r.saturating_sub(g) > 12
}

pub(super) struct Body {
    mask: Vec<f32>,
    area: f32,
    bounds: [f32; 2],
    mean: [f32; 2],
    spread: [f32; 2],
}
impl Body {
    pub(super) fn render(v: &renderer::View) -> Option<Self> {
        let scale = v.bounds[0].max(v.bounds[1]) as f32 / 76.;
        let mut im = Image::new(80, 80, [0; 3]);
        let (mut x, mut y, mut u, mut w) = (80, 80, 0, 0);
        let mut n = 0;
        for (i, &[b, g, r, a]) in v.image.iter().enumerate() {
            if a != 0 && warm([b, g, r]) {
                im.data[i] = [b, g, r];
                x = x.min(i % 80);
                y = y.min(i / 80);
                u = u.max(i % 80);
                w = w.max(i / 80);
                n += 1;
            }
        }
        if n as f32 * scale * scale < 50. {
            return None;
        }
        Self::measure(&im, [x, y, u + 1 - x, w + 1 - y], scale, None)
    }
    fn measure(im: &Image, [x, y, w, h]: Rect, scale: f32, high: Option<&[u8]>) -> Option<Self> {
        let mut data = Vec::with_capacity(w * h);
        let mut sum = [0.; 2];
        let mut sq = [0.; 2];
        let mut area = 0f32;
        let mut sharp = 0f32;
        for j in y..y + h {
            for i in x..x + w {
                let p = im.at(i, j);
                let on = warm(p);
                data.push([f64::from(on)]);
                if on {
                    area += 1.;
                    if high.is_some_and(|plane| plane[j * im.w + i] > 12) {
                        sharp += 1.;
                    }
                    let [b, g, r] = p.map(f32::from);
                    for (k, d) in [r - g, g - b].into_iter().enumerate() {
                        sum[k] += d;
                        sq[k] += d * d;
                    }
                }
            }
        }
        // A torch halo can have the size and colour of a body. Require
        // fine detail inside the warm region, not just on its perimeter.
        if area == 0. || high.is_some() && 4. * sharp < area {
            return None;
        }
        let mean = sum.map(|v| v / area);
        let spread = from_fn(|i| (sq[i] / area - mean[i].powi(2)).max(0.).sqrt());
        let mut mask: Vec<_> = resize(&data, w, [0, 0, w, h])
            .into_iter()
            .map(|[p]| p as f32)
            .collect();
        let norm = dot(&mask, &mask).sqrt().max(1.);
        mask.iter_mut().for_each(|v| *v /= norm);
        Some(Self {
            mask,
            area: area * scale * scale,
            bounds: [w as f32 * scale, h as f32 * scale],
            mean,
            spread,
        })
    }
    fn observed(im: &Image, rect: Rect, high: &[u8]) -> Option<Self> {
        Self::measure(im, rect, 1. / camera_scale(rect), Some(high))
    }
    pub(super) fn plausible(&self, im: &Image, rect: Rect, high: &[u8]) -> bool {
        Self::observed(im, rect, high)
            .and_then(|p| self.attenuation(&p, 1.))
            .is_some()
    }
    fn attenuation(&self, p: &Self, visible: f32) -> Option<f32> {
        // A locally constant veil scales the colour differences and adds
        // an offset. The offset cancels in the within-body deviations.
        let gain = (p.mean[0] + p.mean[1]) / (self.mean[0] + self.mean[1]);
        // Do not explain a torch, treasure or clipped fragment by fitting
        // arbitrary attenuation. Require both the red excess and the colour
        // range of the model to remain visible.
        if !(0.43..=1.15).contains(&gain)
            || p.mean[0] < 0.4 * self.mean[0]
            || p.spread[1] < 0.5 * self.spread[1]
            || p.spread[0] > p.spread[1] + 5.
            || p.spread[0] > self.spread[0] + 10.
            || p.area < 0.55 * self.area * visible
        {
            return None;
        }
        Some(gain)
    }
    fn score(&self, p: &Self, clip: [i8; 2]) -> f32 {
        // At an edge the measured bounding box describes only the visible
        // part. Estimate scale from the other axis, then crop the ROM mask
        // on the missing side. Do not stretch a half body into a full pose.
        let ratios: [f32; 2] = from_fn(|i| p.bounds[i] / self.bounds[i]);
        let mut visible = [16; 2];
        for i in 0..2 {
            if clip[i] != 0 {
                let scale = if clip[1 - i] == 0 {
                    ratios[1 - i].clamp(0.85, 1.15)
                } else {
                    1.
                };
                visible[i] = (16. * ratios[i] / scale).round().clamp(6., 16.) as usize;
            }
        }
        let fraction = (visible[0] * visible[1]) as f32 / 256.;
        let Some(gain) = self.attenuation(p, fraction) else {
            return 0.;
        };
        let dr = p.mean[0] - gain * self.mean[0];
        let db = p.mean[1] - gain * self.mean[1];
        let ds = p.spread[1] - gain * self.spread[1];
        let dt = p.spread[0] - gain * self.spread[0];
        let size = (p.area / (self.area * fraction)).ln();
        let [w, h] = from_fn(|i| (ratios[i] * 16. / visible[i] as f32).ln());
        let penalty = 0.22 * size * size
            + 0.35 * (w * w + h * h)
            + (dr * dr + db * db) / 3000.
            + (ds * ds + dt * dt) / 1200.;
        let full = dot(&self.mask, &p.mask);
        if fraction == 1. {
            return full - penalty;
        }
        if fraction < 0.40 {
            return 0.;
        }
        let [xs, ys]: [[usize; 16]; 2] = from_fn(|i| {
            from_fn(|j| {
                let offset = if clip[i] < 0 { 16 - visible[i] } else { 0 };
                offset + ((2 * j + 1) * visible[i]) / 32
            })
        });
        let mut sum = 0.;
        let mut norm = 0.;
        for (j, y) in ys.iter().enumerate() {
            for (i, x) in xs.iter().enumerate() {
                let v = self.mask[y * 16 + x];
                sum += v * p.mask[j * 16 + i];
                norm += v * v;
            }
        }
        sum / norm.sqrt().max(0.01) - penalty - 0.04 * (1. - fraction)
    }
}

pub(super) fn compare(
    im: &Image,
    high: &[u8],
    views: &[&Template],
    ranked: &mut Vec<Rank>,
    threshold: f64,
) {
    for c in blobs(im, im.data.iter().copied().map(warm)) {
        let [x, y, w, h] = c.rect;
        if w.min(h) < 12
            || w.max(h) > 98
            || c.area < 120
            || c.area * 4 < w * h
            || 2 * x + w > 418 && 2 * y + h < 76 && x > 212 && y + h < 37
        {
            continue;
        }
        let rect = [x + 1, y + 1, w - 2, h - 2];
        let Some(p) = Body::observed(im, rect, high) else {
            continue;
        };
        if p.area < 65. || p.area > 800. {
            continue;
        }
        let clip = [(x, w, im.w), (y, h, im.h)].map(|(a, n, limit)| {
            if a == 0 {
                -1
            } else if a + n == limit {
                1
            } else {
                0
            }
        });
        let mut best = 0;
        let mut score = 0.;
        let mut rival = 0.;
        for (i, t) in views.iter().enumerate() {
            let Some(ref body) = t.body else { continue };
            let s = body.score(&p, clip).max(body.score(&p, [0; 2]));
            if s > score {
                if t.species != views[best].species {
                    rival = score;
                }
                score = s;
                best = i;
            } else if t.species != views[best].species && s > rival {
                rival = s;
            }
        }
        if score as f64 >= threshold && score - rival > 0.04 {
            ranked.push((score as f64, best, rect, Some(views[best].species)));
        }
    }
}
