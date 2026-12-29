use super::*;
#[test]
fn off_centre_touch_and_missing_sample() {
    let mut im = Image::new(256, 192, [60, 60, 60]);
    assert_eq!(cues::touch(&im, [128, 107], None), None);
    for x in 133..182 {
        for y in 107..110 {
            im.data[y * 256 + x] = [250, 180, 30];
        }
    }
    let mut shaft = vec![false; 256 * 192];
    assert_eq!(cues::touch(&im, [128, 107], Some(&mut shaft)), Some(6434));
    assert_eq!(shaft.into_iter().filter(|v| *v).count(), 147);
    assert_eq!(cues::touch(&im, [90, 60], None), None);
}
#[test]
fn signed_pin_and_two_equal_peaks() {
    let mut image = Image::new(256, 224, [0; 3]);
    for (i, p) in image.data.iter_mut().enumerate() {
        let x = (i as u32).wrapping_mul(0x1234567);
        *p = [130 + ((x ^ (x >> 13)) % 125) as u8; 3]
    }
    let m = Mini {
        image,
        scale: 4096,
        origin: [128, 112],
    };
    let mut reader = cues::Reader::new(&m).unwrap();
    let mut top = m.image.crop([0, 13, 256, 192]);
    for x in [32, 190] {
        for j in 0..10 {
            for i in 0..10 {
                if (2 * i - 9i32).pow(2) + (2 * j - 9i32).pow(2) < 36 {
                    top.data[(70 + j as usize) * 256 + x + i as usize] = [0; 3]
                }
            }
        }
        let q = reader.cue(1, &top, None);
        assert_eq!(q.scroll, Some([0, 13]));
        assert_eq!(q.pin, if x == 32 { Some([-91, -24]) } else { None });
    }
}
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
