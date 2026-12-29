use super::*;
// Check the WASM acceleration against every shift, including partial blocks.
#[test]
fn bounded_registration_matches_exhaustive_ncc() {
    let mut x = 0x117bu32;
    let mut random = || {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        (x >> 24) as u8
    };
    for _ in 0..4 {
        let mut image = Image::new(53, 45, [0; 3]);
        for p in &mut image.data {
            *p = [random(), random(), random()]
        }
        let mut template = image.crop([7, 4, 38, 33]);
        for c in template.data.iter_mut().flatten() {
            *c = (*c / 2) + random() / 2
        }
        let mut best = (-1., 0, 0);
        for y in 0..=12 {
            for x in 0..=15 {
                let crop = image.crop([x, y, 38, 33]);
                let (mut s, mut a, mut b) = (0., 0., 0.);
                for k in 0..3 {
                    let mean = |im: &Image| {
                        im.data.iter().map(|p| p[k] as f64).sum::<f64>() / im.data.len() as f64
                    };
                    let ca = mean(&crop);
                    let cb = mean(&template);
                    for (p, q) in crop.data.iter().zip(&template.data) {
                        let u = p[k] as f64 - ca;
                        let v = q[k] as f64 - cb;
                        s += u * v;
                        a += u * u;
                        b += v * v
                    }
                }
                let score = s / (a * b).sqrt();
                if score > best.0 {
                    best = (score, x, y)
                }
            }
        }
        let actual = register(&image, &template);
        assert_eq!((actual.1, actual.2), (best.1, best.2));
        assert!((actual.0 - best.0).abs() < 1e-10);
    }
}
