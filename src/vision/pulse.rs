//! hall_pulse.measure. Trace colour maxima from a measured box, without
//! consulting any predicted position, species, birth frame or AT.
use super::*;
const CHANNELS: [&str; 6] = ["B-G", "B-R", "R-G", "R-B", "white", "white_detail"];
const R: usize = 14;
type Planes = Vec<[f32; 6]>;
type Trace = Map<i64, (f32, [usize; 2])>;
type Anchors = Map<usize, (i64, Option<Rect>, i64)>;
fn planes(im: &Image) -> Planes {
    let mut p = vec![[0.; 6]; 256 * 192];
    for y in 0..192 {
        for x in 0..256 {
            let mut sum = [0u32; 3];
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let v = im.at(reflect(x as isize + dx, 256), reflect(y as isize + dy, 192));
                    for i in 0..3 {
                        sum[i] += v[i] as u32;
                    }
                }
            }
            let [b, g, r] = sum.map(|s| ((s + 4) / 9) as f32);
            p[y * 256 + x] = [b - g, b - r, r - g, r - b, r.min(g).min(b), 0.];
        }
    }
    let mut rows = vec![0.; p.len()];
    for y in 0..192 {
        for x in 0..256 {
            rows[y * 256 + x] = (-5..=5)
                .map(|d| p[y * 256 + reflect(x as isize + d, 256)][4])
                .sum::<f32>();
        }
    }
    for y in 0..192 {
        for x in 0..256 {
            let v = &mut p[y * 256 + x];
            if y < 43 && x >= 202 || (75..125).contains(&y) && (105..151).contains(&x) {
                *v = [f32::NEG_INFINITY; 6];
            } else {
                v[5] = v[4]
                    - (-5..=5)
                        .map(|d| rows[reflect(y as isize + d, 192) * 256 + x])
                        .sum::<f32>()
                        / 121.;
            }
        }
    }
    p
}
fn trace(images: &Map<i64, Planes>, first: i64, [x, y, w, h]: Rect, k: usize) -> Trace {
    let mut path = Trace::new();
    for dir in [-1, 1] {
        let (mut cx, mut cy, mut f) = (x + w / 2, y + h / 2, first);
        while let Some(p) = images.get(&f) {
            if !(R..256 - R).contains(&cx) || !(R..192 - R).contains(&cy) {
                break;
            }
            let (a, b) = (cx - R, cy - R);
            let patch = (0..=2 * R)
                .flat_map(|j| (0..=2 * R).map(move |i| (i, j, p[(b + j) * 256 + a + i][k])));
            let peak = patch.clone().map(|t| t.2).fold(f32::NEG_INFINITY, f32::max);
            if !peak.is_finite() {
                break;
            }
            let (sx, sy, n) = patch
                .filter(|t| t.2 >= peak - 14.)
                .fold((0, 0, 0), |(u, v, n), (i, j, _)| (u + i, v + j, n + 1));
            cx = a + (sx as f64 / n as f64).round_ties_even() as usize;
            cy = b + (sy as f64 / n as f64).round_ties_even() as usize;
            if f == first && (!(x..x + w).contains(&cx) || !(y..y + h).contains(&cy)) {
                return Trace::new();
            }
            path.insert(f, (peak, [cx, cy]));
            f += dir;
        }
    }
    path
}
#[derive(Serialize)]
struct Signal {
    t: i64,
    score: f64,
    xy: [usize; 2],
    wave: Vec<i32>,
}
fn ramp(i: usize) -> f64 {
    (((i as f64 - 3.) * 3.3 + 1.) / 31.).clamp(0., 1.)
}
fn onset(path: Trace) -> Option<Signal> {
    let start = *path.keys().next()?;
    let values: Vec<_> = path.values().map(|v| v.0).collect();
    let mut best = None;
    for (i, w) in values.windows(16).enumerate() {
        let base = w[..3].iter().sum::<f32>() / 3.;
        let end = w[12..].iter().sum::<f32>() / 4.;
        let amp = end - base;
        if amp < 35. || end < 18. {
            continue;
        }
        let rmse = |step| {
            (w.iter()
                .enumerate()
                .map(|(j, &v)| {
                    let template = if step {
                        f32::from(j >= 8)
                    } else {
                        ramp(j) as f32
                    };
                    (v - base - amp * template).powi(2)
                })
                .sum::<f32>()
                / 16.)
                .sqrt()
        };
        let err = rmse(false);
        let score = (rmse(true) - err) / (10. + err);
        if best.is_none_or(|(s, _, _, _)| score > s) {
            best = Some((score, i, base, amp));
        }
    }
    let (score, i, base, amp) = best?;
    if score < 0.3 || values[i + 12..].iter().any(|&v| v < base + 0.35 * amp) {
        return None;
    }
    let w = &values[i..i + 16];
    let (mut error, mut abrupt) = (0., 0.);
    for (j, &v) in w.iter().enumerate() {
        let x = ((v - base) / amp) as f64;
        error += (x - ramp(j)).powi(2);
        abrupt += x.powi(2).min((1. - x).powi(2));
    }
    if error >= 0.8 * abrupt {
        return None;
    }
    let t = start + i as i64 + 3;
    Some(Signal {
        t,
        score: round(score as f64, 1000.),
        xy: path[&t].1,
        wave: w.iter().map(|v| v.round_ties_even() as i32).collect(),
    })
}
fn nearby(a: &Signal, b: &Signal) -> bool {
    (0..2).all(|i| a.xy[i].abs_diff(b.xy[i]) <= 2 * R)
}
pub(crate) fn measure(
    frames: &[Image],
    origin: i64,
    anchors: Anchors,
) -> (Value, Map<usize, [i64; 2]>) {
    let mut evidence = json!({});
    let mut windows = Map::new();
    let mut candidates = vec![];
    for (track, (first, rect, last)) in anchors {
        let stop = last.min(first + 12);
        let row = &mut evidence[track.to_string()];
        *row = json!({"first":first,"through":stop,"signals":{},"status":"insufficient"});
        let Some(rect) = rect else { continue };
        if stop - origin < 15 {
            continue;
        }
        let images = ((first - 48).max(origin)..=stop)
            .map(|f| (f, planes(&frames[(f - origin) as usize])))
            .collect();
        let mut hits = vec![];
        for (k, name) in CHANNELS.iter().enumerate() {
            if let Some(hit) = onset(trace(&images, first, rect, k)) {
                row["signals"][*name] = json!(hit);
                hits.push(hit);
            }
        }
        if hits.len() < 2 {
            continue;
        }
        let min = hits.iter().map(|h| h.t).min().unwrap();
        let max = hits.iter().map(|h| h.t).max().unwrap();
        if max - min > 3 || hits.iter().any(|a| hits.iter().any(|b| !nearby(a, b))) {
            row["status"] = json!("ambiguous");
            continue;
        }
        let window = [min - 4, first.min(max + 2)];
        row["status"] = json!("candidate");
        row["window"] = json!(window);
        windows.insert(track, window);
        candidates.push((track, hits));
    }
    for (i, (a, aa)) in candidates.iter().enumerate() {
        for (b, bb) in &candidates[i + 1..] {
            if aa
                .iter()
                .any(|x| bb.iter().any(|y| x.t.abs_diff(y.t) <= 4 && nearby(x, y)))
            {
                for k in [a, b] {
                    windows.remove(k);
                    evidence[k.to_string()]["status"] = json!("shared");
                }
            }
        }
    }
    (evidence, windows)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_colour_ramp_has_no_future_samples() {
        let clip = |onset| {
            (0..46)
                .map(|f| {
                    let mut im = Image::new(256, 192, [50; 3]);
                    let a = ((f - onset) as f64 * 0.11).clamp(0., 1.);
                    for y in 96..104 {
                        for x in 32..40 {
                            im.data[y * 256 + x] =
                                [220., 65., 200.].map(|v| (50. + (v - 50.) * a) as u8);
                        }
                    }
                    im
                })
                .collect::<Vec<_>>()
        };
        let anchors = |last| Map::from([(1, (324, Some([26, 90, 20, 20]), last))]);
        let (e, w) = measure(&clip(20), 300, anchors(333));
        assert_eq!(w[&1], [316, 322]);
        assert!(e["1"]["signals"].get("B-G").is_some());
        let late = clip(23);
        assert!(measure(&late[..33], 300, anchors(332)).1.is_empty());
        assert!(!measure(&late[..36], 300, anchors(335)).1.is_empty());
    }
    #[test]
    fn ramps_and_shared_boxes() {
        let frames: Vec<_> = (0..16)
            .map(|i| {
                let mut im = Image::new(256, 192, [0; 3]);
                for y in 42..54 {
                    for x in 34..46 {
                        im.data[y * 256 + x] = [(ramp(i) * 220.).round() as u8, 0, 0];
                    }
                }
                im
            })
            .collect();
        let anchor = (112, Some([32, 40, 16, 16]), 115);
        let (_, w) = measure(&frames, 100, Map::from([(1, anchor)]));
        assert_eq!(w[&1], [99, 105]);
        let (e, w) = measure(&frames, 100, Map::from([(1, anchor), (2, anchor)]));
        assert!(w.is_empty());
        assert_eq!(e["2"]["status"], "shared");
        assert!(
            onset(
                (0..16)
                    .map(|i| (i, (if i < 8 { 0. } else { 100. }, [40, 48])))
                    .collect()
            )
            .is_none()
        );
    }
}
