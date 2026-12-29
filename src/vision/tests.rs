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
        hall: Default::default(),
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
    let mut map = Image::new(80, 80, [0; 3]);
    for p in &mut map.data {
        *p = [random(), random(), random()]
    }
    let tile = map.crop([8, 12, 64, 64]);
    assert_eq!(
        register_above(&map, &tile, None, 0.53),
        register(&map, &tile)
    );
    let mut noise = tile;
    for p in &mut noise.data {
        *p = [random(), random(), random()]
    }
    assert!(register_above(&map, &noise, None, 0.53).0 <= 0.53);
    assert!(register(&map, &noise).0 <= 0.53);
}

#[test]
fn rom_template_rechecks_scroll_and_ties() {
    let mut image = Image::new(240, 160, [0; 3]);
    for (i, p) in image.data.iter_mut().enumerate() {
        let (x, y) = (i % 240, i / 240);
        *p = [
            (x % 16 * 8 + y % 64) as u8,
            (y * 3) as u8,
            (x % 16 * 12) as u8,
        ];
    }
    let m = Mini {
        image,
        hall: Default::default(),
        scale: 4096,
        origin: [0; 2],
    };
    for (x, y) in [(15, 8), (15, 8), (16, 8), (3, 0), (12, 4)] {
        let mut top = Image::new(256, 192, [0; 3]);
        let t = m.image.crop([x, y, 224, 152]);
        for j in 0..152 {
            let k = (j + 18) * 256 + 16;
            top.data[k..k + 224].copy_from_slice(&t.data[j * 224..(j + 1) * 224]);
        }
        let best = m.hall_match(&top);
        assert_eq!(best, register(&m.image, &t));
        assert_eq!(best.1, x % 16);
    }
}

#[test]
#[ignore = "requires DQ9_ROM"]
fn hall_camera_past_both_edges() {
    let bytes = std::fs::read(std::env::var("DQ9_ROM").unwrap()).unwrap();
    let rom = Rom::load(&bytes).unwrap();
    let maps = rom::maps::maps(&rom).unwrap();
    let hall = &maps["D04M02"];
    // The visible 224 px ROI extends more than 64 px past either edge.
    // Padding must not shift the world position of the marker.
    for dx in [-88i64, 96] {
        let left = (HALL_PAD as i64 + dx - 16) as usize;
        let mut top = hall.image.crop([left, HALL_PAD, 256, 192]);
        for y in 103..108 {
            for x in 110..115 {
                top.data[y * 256 + x] = [0; 3];
            }
        }
        let (name, pin, origin) = locate(&maps, &json!({"keys":["D04M02"]}), &top);
        assert_eq!(name, Some("D04M02"));
        let offset = origin.unwrap();
        assert_eq!(offset, [16 - dx + hall.origin[0], hall.origin[1]]);
        let bounds = pin.unwrap();
        for (i, expected) in [112, 105].into_iter().enumerate() {
            let target = lower(expected - offset[i], hall.scale);
            assert!((bounds[i][0]..=bounds[i][1]).contains(&target));
        }
    }
}

// Optional native timing split on newly decoded pictures. Never reads a
// recognition report, position, route ledger or AT result as a fixture.
#[test]
#[ignore = "set DQ9_ROM and DQ9_MOVIE to profile a local recording"]
fn hall_timing() {
    use std::{
        env, fs,
        process::Command,
        time::{Duration, Instant},
    };
    let Ok(movie) = env::var("DQ9_MOVIE") else {
        return;
    };
    let rom = Rom::load(&fs::read(env::var("DQ9_ROM").unwrap()).unwrap()).unwrap();
    let maps = rom::maps::maps(&rom).unwrap();
    let ids = rom
        .zone(7402)
        .unwrap()
        .groups
        .iter()
        .flat_map(|g| g.entries.iter().filter(|x| x.1 > 0).map(|x| x.0))
        .collect();
    let bank = Bank::new(&rom, &ids, 0.65).unwrap();
    let start = env::var("DQ9_START").unwrap_or("5378".into());
    let output = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-ss",
            &start,
            "-i",
            &movie,
            "-t",
            "1",
            "-an",
            "-vf",
            "crop=iw:iw*3/8:0:0,scale=512:192:flags=area,fps=30",
            "-pix_fmt",
            "bgr24",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let mut elapsed = [Duration::ZERO; 3];
    for (i, b) in output
        .stdout
        .as_chunks::<{ 512 * 192 * 3 }>()
        .0
        .iter()
        .enumerate()
    {
        let image = Image {
            w: 512,
            h: 192,
            data: b.as_chunks::<3>().0.to_vec(),
        };
        let top = image.crop([0, 0, 256, 192]);
        let bot = image.crop([256, 0, 256, 192]);
        if i % 3 == 0 {
            let t = Instant::now();
            let a = register_above(&top, &maps["D04M01"].image, None, 0.53);
            elapsed[0] += t.elapsed();
            let t = Instant::now();
            let b = maps["D04M02"].hall_match(&top);
            elapsed[1] += t.elapsed();
            std::hint::black_box((a, b));
        }
        let t = Instant::now();
        std::hint::black_box(bank.locate(&bot, &ids, true));
        elapsed[2] += t.elapsed();
    }
    eprintln!("1 second: room 1, room 2, monsters: {elapsed:?}");
}
