//! Title prefilter, route confirmation and 30 Hz observations for auto_passage.
//! Keep only a bounded pre-roll and measurements; no complete movie in Wasm.
use super::*;
mod births;
mod hall;
use crate::pin::Cue;
use cues::{Reader, touch};
use prism::{Dictionary, Observer};
use std::collections::VecDeque;
const KEYS: [&str; 5] = ["F05", "F06", "D04", "D04M01", "D04M02"];
const RIGHT: Option<[usize; 2]> = Some([242, 250]);
fn recording(video: &str, given: Option<u32>) -> Result<(Option<&'static str>, Option<u32>)> {
    let stem = video.rsplit_once('.').map_or(video, |p| p.0);
    for (id, key, expected) in [
        ("SaCQBpX6PDA", Some("SaCQ"), Some(0x32741)),
        ("Qi6UnPUTap8", Some("Qi6"), Some(0x3276c)),
        ("_xFMGe-sMAA", Some("xFM"), Some(0x32741)),
        ("D-uw5B9n3_8", Some("D-uw"), None),
        // Not in the calibration set: keep all four colour histograms.
        ("6oVqqZwrR-s", None, Some(0x3276c)),
        ("9v5T9xkQM48", None, Some(0x32741)),
    ] {
        if stem.ends_with(&format!("[{id}]")) {
            ensure!(
                expected.is_none() || given.is_none() || given == expected,
                "seed conflicts with the supplied recording ID"
            );
            return Ok((key, expected.or(given)));
        }
    }
    Ok((None, given))
}
#[derive(Deserialize, Serialize)]
struct Visit {
    first: f64,
    last: f64,
    keys: Vec<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    hits: usize,
}
impl Visit {
    fn has(&self, key: &str) -> bool {
        self.keys.iter().any(|k| k == key)
    }
}
fn windows(visits: &[Visit], mode: &str) -> Result<Vec<Value>> {
    ensure!(
        matches!(mode, "auto" | "first" | "unknown"),
        "invalid shrine visit"
    );
    let mut out = vec![];
    let mut prior = false;
    for (i, v) in visits.iter().enumerate() {
        ensure!(
            v.first >= 0. && v.last >= v.first && (i == 0 || v.first >= visits[i - 1].last),
            "unordered visits"
        );
        if i > 0 && v.has("F06") {
            let east = &visits[i - 1];
            let gap = v.first - east.last;
            if east.has("F05") && gap > 0. && gap <= 20. {
                let visit = if !out.is_empty() || mode == "auto" && prior {
                    "unknown"
                } else {
                    mode
                };
                out.push(json!({"window":[(east.first.floor()-16.).max(0.),v.first.ceil()+21.,v.first],"shrine_visit":visit}));
            }
        }
        prior |= v.keys.iter().any(|k| k.starts_with("D04"));
    }
    Ok(out)
}
pub fn index(v: &Value) -> Result<Value> {
    let (key, initial) = recording(
        v["video"].as_str().unwrap_or(""),
        v.get("seed")
            .filter(|s| !s.is_null())
            .map(seed)
            .transpose()?,
    )?;
    let visits = read!(v, "visits", Vec<Visit>, vec![]);
    Ok(
        json!({"recording":key,"seed":initial,"passages":windows(&visits,v["shrine_visit"].as_str().unwrap_or("auto"))?}),
    )
}
fn screen(rgba: &[u8], x: usize) -> Image {
    let data = rgba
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
        .collect();
    Image {
        w: 256,
        h: rgba.len() / 2048,
        data,
    }
}
struct Prior {
    f: i64,
    top: Image,
    bright: bool,
    angle: Option<i64>,
    cyan: usize,
    dark: bool,
}
fn menu_score(im: &Image, title: &Title) -> bool {
    let w = title.width;
    let gray: Vec<_> = im.data.iter().map(|&p| gray(p) as f64).collect();
    if w > im.w {
        return false;
    }
    for y in 0..=im.h - 10 {
        for x in 0..=im.w - w {
            let (mut s, mut q, mut d) = (0., 0., 0.);
            for j in 0..10 {
                for i in 0..w {
                    let p = gray[(y + j) * im.w + x + i];
                    s += p;
                    q += p * p;
                    d += p * title.weights[j * w + i]
                }
            }
            if d > 0.86 * (q - s * s / (10 * w) as f64).max(0.).sqrt()
                && q * (10 * w) as f64 > s * s
            {
                return true;
            }
        }
    }
    false
}
fn identify(
    pre: &VecDeque<Prior>,
    menu: &VecDeque<(i64, Image, Image)>,
    prompt: &Title,
    town: &Title,
    walk: bool,
) -> Result<Value> {
    for i in 1..pre.len().saturating_sub(10) {
        if pre[i - 1].cyan < 250
            && (i..i + 3).all(|j| pre[j].cyan > 1500)
            && pre[i + 10].cyan < 250
            && pre[i].dark
        {
            let f = pre[i].f;
            for (k, a, b) in menu.iter().rev() {
                let d = f - k;
                if (90..300).contains(&d)
                    && d % 3 == 0
                    && menu_score(a, prompt)
                    && menu_score(b, town)
                {
                    return Ok(json!({"kind":"zoom","menu":k,"landing":f}));
                }
            }
            return Err("unconfirmed_east_entry".into());
        }
    }
    ensure!(walk, "unconfirmed_east_entry");
    Ok(json!({"kind":"walk"}))
}
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Leg {
    pub cues: Vec<Cue>,
    pub spots: Map<i64, Vec<Spot>>,
    pub scale: i64,
    #[serde(skip)]
    pub patches: Map<i64, Image>,
}
// The right-aligned name is independent of pin and enemy movement. Compare
// the small display band to the last read, not to the previous video frame:
// a gradual fade must eventually invalidate the cache too.
#[derive(Default)]
struct NameCache {
    band: Vec<u8>,
    at: f64,
    title: Value,
}
impl NameCache {
    fn refresh(&mut self, pts: f64, top: &Image) -> bool {
        let pixels = || {
            top.data
                .as_chunks::<256>()
                .0
                .iter()
                .take(18)
                .flat_map(|row| row[136..250].iter().copied().map(gray))
        };
        if (0.0..1.0).contains(&(pts - self.at))
            && !self.band.is_empty()
            && pixels()
                .zip(&self.band)
                .filter(|(x, y)| x.abs_diff(**y) > 32)
                .take(24)
                .count()
                < 24
        {
            return false;
        }
        self.band.clear();
        self.band.extend(pixels());
        self.at = pts;
        true
    }
}
#[derive(Default)]
struct Clip {
    names: NameCache,
    floor: births::HallFloor,
    start: f64,
    anchor: Option<f64>,
    n: i64,
    active: Option<usize>,
    route: Vec<(&'static str, i64)>,
    pre: VecDeque<Prior>,
    menu: VecDeque<(i64, Image, Image)>,
    obs: Observer,
    entry: Value,
    fields: [Leg; 2],
    west: Option<i64>,
    error: Option<String>,
    ready: bool,
    visit: String,
}
pub struct Survey {
    titles: Vec<Title>,
    prompt: Title,
    targets: Vec<usize>,
    maps: Map<String, Mini>,
    readers: [Reader; 2],
    db: Dictionary,
    origin: [usize; 2],
    visits: Vec<Visit>,
    last: Option<f64>,
    gap: f64,
    count: usize,
    clip: Clip,
    hall: Option<hall::Capture>,
    resume: crate::pin::return_probe::Chain,
    matcher: Option<(Bank, Set<usize>)>,
    seed: Option<u32>,
}
impl Survey {
    pub fn new(rom: &Rom, v: &Value) -> Result<Self> {
        ensure!(
            rom.sha1 == atlas::data()["rom_sha1"],
            "passage requires matching JPN ROM"
        );
        let info = index(v)?;
        let (titles, prompt) = rom::maps::catalog(rom)?;
        let targets = titles
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                t.keys
                    .iter()
                    .any(|s| KEYS.contains(&s.as_str()) || s == "M03")
                    .then_some(i)
            })
            .collect();
        let raw = rom::maps::layers(rom, true)?;
        let origin = read!(v, "touch_origin", [usize; 2], [128, 107]);
        ensure!(origin[0] < 256 && origin[1] < 192, "invalid touch origin");
        let gap = if let Some(rate) = v.get("fps") {
            let hz = read!(rate, f64);
            ensure!(hz > 0. && hz <= 30., "invalid index rate");
            2. / hz
        } else {
            13.
        };
        Ok(Self {
            titles,
            prompt,
            targets,
            maps: rom::maps::maps(rom)?,
            readers: [Reader::new(&raw["F05"])?, Reader::new(&raw["F06"])?],
            db: Dictionary::new(rom, info["recording"].as_str())?,
            origin,
            visits: vec![],
            last: None,
            gap,
            count: 0,
            clip: Clip::default(),
            hall: None,
            resume: Default::default(),
            matcher: None,
            seed: read!(info["seed"], Option<u32>),
        })
    }
    fn title(&self, top: &Image) -> Value {
        read_filtered(&self.titles, top, RIGHT, &self.targets)
    }
    fn frame_title(&mut self, pts: f64, top: &Image) -> Value {
        if self.clip.names.refresh(pts, top) {
            self.clip.names.title = self.title(top);
        }
        self.clip.names.title.clone()
    }
    pub fn watch_title(&mut self, pts: f64, rgba: &[u8]) -> Result<Value> {
        ensure!(
            pts.is_finite() && rgba.len() == 512 * 192 * 4,
            "invalid observation"
        );
        let top = screen(&rgba[..18 * 2048], 0);
        if self.clip.names.refresh(pts, &top) {
            // Any named destination, including a warp to town, may end a visit.
            self.clip.names.title = read(&self.titles, &top, RIGHT);
        }
        Ok(self.clip.names.title.clone())
    }
    pub fn scan(&mut self, pts: f64, rgba: &[u8]) -> Result<()> {
        ensure!(
            pts.is_finite()
                && pts >= 0.
                && self.last.is_none_or(|t| pts > t)
                && matches!(rgba.len(), 18432 | 393216),
            "invalid index PTS or frame"
        );
        let band = if rgba.len() == 18432 {
            Image {
                w: 256,
                h: 18,
                data: rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| [p[2], p[1], p[0]])
                    .collect(),
            }
        } else {
            screen(rgba, 0)
        };
        self.last = Some(pts);
        self.count += 1;
        let m = self.title(&band);
        if m.is_null() {
            return Ok(());
        }
        let keys = read!(m["keys"], Vec<String>);
        if !keys.iter().any(|k| KEYS.contains(&k.as_str())) {
            return Ok(());
        }
        if let Some(v) = self.visits.last_mut()
            && keys == v.keys
            && pts - v.last <= self.gap
        {
            v.hits += 1;
            v.last = pts
        } else {
            self.visits.push(Visit {
                keys,
                first: pts,
                last: pts,
                hits: 1,
                title: text(&m["title"])?.into(),
            })
        }
        Ok(())
    }
    pub fn report(&self) -> Result<Value> {
        Ok(
            json!({"samples":self.count,"visits":self.visits,"passages":windows(&self.visits,"auto")?,"seed":self.seed}),
        )
    }
    pub fn start(&mut self, v: &Value) -> Result<Value> {
        let start = read!(v, "start", f64, 0.);
        let anchor = read!(v["anchor"], Option<f64>);
        ensure!(
            start >= 0. && anchor.is_none_or(|t| t >= start),
            "invalid passage time"
        );
        self.hall = None;
        self.resume = Default::default();
        let visit = v["shrine_visit"].as_str().unwrap_or("unknown");
        ensure!(
            matches!(visit, "auto" | "first" | "unknown"),
            "invalid shrine visit"
        );
        self.clip = Clip {
            start,
            anchor,
            visit: visit.into(),
            ..Default::default()
        };
        Ok(json!({"seed":self.seed}))
    }
    pub fn frame(&mut self, rom: &Rom, pts: f64, rgba: &[u8]) -> Result<Value> {
        ensure!(
            rgba.len() == 512 * 192 * 4 && pts.is_finite(),
            "expected 512x192 RGBA and finite PTS"
        );
        if self.hall.is_some() {
            return self.hall_frame(rom, pts, rgba);
        }
        let f = self.clip.n;
        let top = screen(rgba, 0);
        let bottom = screen(rgba, 1024);
        let sample = f % 3 == 0;
        let title = if sample {
            self.frame_title(pts, &top)
        } else {
            Value::Null
        };
        let c = &mut self.clip;
        ensure!(!c.ready, "passage already ended");
        if ((pts - c.start) * 30. - f as f64).abs() > 0.51 {
            c.error = Some("capture_cadence".into())
        }
        c.n += 1;
        let mut name = None;
        if sample {
            // Short movies and live input do not have a separate index.
            if c.visit == "auto"
                && c.west.is_none()
                && title["keys"].as_array().is_some_and(|keys| {
                    keys.iter()
                        .any(|k| k.as_str().is_some_and(|name| name.starts_with("D04")))
                })
            {
                c.visit = "unknown".into();
            }
            name = if top
                .data
                .iter()
                .chain(&bottom.data)
                .flatten()
                .all(|&p| p < 24)
            {
                Some("dark")
            } else if title["keys"]
                .as_array()
                .is_some_and(|v| v.iter().any(|k| k == "M03"))
            {
                Some("M03")
            } else if let Some(i) = c.active
                && title["keys"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|k| k == KEYS[i]))
                && self.readers[i].confirms(&top, &self.maps[KEYS[i]])
            {
                Some(KEYS[i])
            } else {
                locate(&self.maps, &title, &top).0
            };
            if name == Some("dark") {
                c.active = None
            } else if let Some(key) = name
                && c.route.last().is_none_or(|p| p.0 != key)
            {
                let prev = c.route.last().map(|p| p.0);
                c.route.push((key, f));
                c.active = None;
                if let Some(i) = KEYS[..2].iter().position(|&k| k == key) {
                    if !c.fields[i].cues.is_empty() {
                        c.error = Some("ambiguous_reentry".into());
                        c.ready = true
                    }
                    if i == 0 {
                        let town = self
                            .titles
                            .iter()
                            .find(|t| t.keys.iter().any(|k| k == "M03"))
                            .ok_or("missing town title")?;
                        match identify(&c.pre, &c.menu, &self.prompt, town, prev == Some("M03")) {
                            Ok(e) => c.entry = e,
                            Err(e) => c.error = Some(e),
                        }
                    } else {
                        c.west = Some(f);
                        if prev != Some("F05") {
                            c.error = Some("no_east_to_west".into())
                        }
                        if c.anchor.is_some_and(|t| {
                            !(-0.5..=20.).contains(&(t - (c.start + f as f64 / 30.)))
                        }) {
                            c.error = Some("different_west_visit".into())
                        }
                    }
                    if !c.ready {
                        let landing = if i == 0 {
                            c.entry["landing"].as_i64()
                        } else {
                            None
                        };
                        let prefix = c
                            .pre
                            .iter()
                            .rev()
                            .take_while(|v| {
                                v.bright
                                    && (f - v.f <= 10
                                        || landing
                                            .is_some_and(|b| v.f >= b + 10 && v.angle.is_some()))
                            })
                            .count();
                        for p in c.pre.iter().skip(c.pre.len() - prefix) {
                            c.fields[i]
                                .cues
                                .push(self.readers[i].cue(p.f, &p.top, p.angle))
                        }
                        c.fields[i].scale = self.maps[key].scale;
                        c.obs = Observer::default();
                        c.active = Some(i);
                    }
                } else if key == "D04" && !c.fields[0].cues.is_empty() {
                    c.ready = true;
                }
            }
        }
        let mut cyan = 0;
        for y in 0..88 {
            for x in 112..144 {
                let [b, g, r] = bottom.at(x, y).map(i32::from);
                if b > 120 && b - r > 70 && g - r > 65 {
                    cyan += 1
                }
            }
        }
        if c.fields[0].cues.is_empty() && c.active.is_none() {
            c.menu.push_back((
                f,
                bottom.crop([142, 8, 78, 16]),
                bottom.crop([142, 66, 78, 16]),
            ));
            if c.menu.len() > 375 {
                c.menu.pop_front();
            }
        }
        let mut cue = None;
        let mut spots = vec![];
        let bright = bottom
            .data
            .iter()
            .flatten()
            .map(|&v| v as usize)
            .sum::<usize>()
            > 95 * 256 * 192 * 3;
        let angle = if bright || c.active.is_some() {
            touch(&bottom, self.origin, None)
        } else {
            None
        };
        if let Some(i) = c.active {
            let q = self.readers[i].cue(f, &top, angle);
            c.fields[i].cues.push(q);
            cue = Some(q);
            if sample {
                spots = c.obs.step(f, &bottom, &self.db, i, self.origin);
                if !spots.is_empty() {
                    if i == 1 {
                        c.fields[i].patches.insert(f, bottom);
                    }
                    c.fields[i].spots.insert(f, spots.clone());
                }
            }
            if c.fields[i].cues.len() > 3600 {
                c.error = Some("passage_frame_budget".into());
                c.ready = true
            }
        }
        let dark = top
            .data
            .iter()
            .flatten()
            .map(|&v| v as usize)
            .sum::<usize>()
            < 12 * 256 * 192 * 3;
        c.pre.push_back(Prior {
            f,
            top,
            bright,
            angle,
            cyan,
            dark,
        });
        if c.pre.len() > 75 {
            c.pre.pop_front();
        }
        if c.west.is_some_and(|w| f >= w + 540) {
            c.ready = true
        }
        if !sample && !c.ready {
            return Ok(Value::Null);
        }
        let pin_screen = cue.and_then(|q| {
            let origin = self.maps[KEYS[c.active?]].origin;
            let (pin, scroll) = (q.pin?, q.scroll?);
            Some([0, 1].map(|j| pin[j] + origin[j] - scroll[j]))
        });
        Ok(
            json!({"pts":pts,"f":f,"map":name,"title":title["title"],"cue":cue,"pin_screen":pin_screen,"spots":spots,"entry":c.entry,"ready":c.ready,"reason":c.error}),
        )
    }
    // The solver keeps the parent candidates and receives ordered measurements.
    pub fn hall_resume(&mut self, rom: &Rom, v: &Value) -> Result<Value> {
        self.resume.update(
            rom,
            self.seed,
            self.clip.start,
            self.maps["D04M02"].scale,
            v,
        )
    }
    // Only the ordered video reader owns this state, not the parallel matchers.
    pub fn hall_floor(&mut self, v: &Value) -> Result<Value> {
        self.clip.floor.update(read!(v["pts"], f64), v)
    }
    pub fn finish(&self, v: &Value) -> Result<Value> {
        let c = &self.clip;
        let mut r = json!({"offline":true,"certified":false,"status":"UNRESOLVED","seed":self.seed,"entry":c.entry,"shrine_visit":c.visit,"route":c.route,"start":c.start,"frames":c.n});
        if read!(v, "measurements", bool, false) {
            r["fields"] = json!(c.fields)
        }
        let failure = if let Some(e) = &c.error {
            Some(e.as_str())
        } else if c.west.is_none() {
            Some("no_west_map_match")
        } else if !c.ready
            || c.fields[1]
                .cues
                .last()
                .is_none_or(|p| p.f != c.west.unwrap() + 540)
        {
            Some("missing_video_tail")
        } else if c
            .fields
            .iter()
            .any(|l| !l.cues.iter().any(|q| q.pin.is_some()))
        {
            Some("no_rom_pin")
        } else if self.seed.is_none() {
            Some("missing_seed")
        } else {
            None
        };
        if let Some(reason) = failure {
            r["reason"] = json!(reason)
        } else {
            r["status"] = json!("MEASURED")
        }
        Ok(r)
    }
    pub fn solve(&mut self, rom: &Rom, v: &Value) -> Result<Value> {
        ensure!(self.hall.is_none(), "hall already started");
        let mut row = self.finish(v)?;
        if row["status"] == "MEASURED" {
            let west = crate::passage::solve(rom, &self.clip.fields, v, &mut row)?;
            if read!(v, "continue_hall", bool, false)
                && let Some(west) = west
            {
                let limit = read!(v["hall_horizon"], Option<i64>);
                ensure!(
                    limit.is_none_or(|n| n > 0 && n % 3 == 0),
                    "invalid hall horizon"
                );
                self.hall = Some(hall::Capture::new(
                    west,
                    *self.clip.fields[1].cues.last().unwrap(),
                    limit,
                ));
                row["continue_hall"] = true.into();
            }
        }
        Ok(row)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn title_reuse_and_invalidation() {
        let mut names = NameCache::default();
        let mut image = Image::new(256, 192, [0; 3]);
        assert!(names.refresh(5., &image));
        for i in 1..10 {
            image.data[256 * 60 + i] = [255; 3]; // pin or map motion, not a name
            assert!(!names.refresh(5. + i as f64 / 10., &image));
        }
        assert!(names.refresh(6., &image));
        image.data[210..250].fill([255; 3]);
        assert!(names.refresh(6.1, &image));
        assert!(!names.refresh(6.2, &image));
        assert!(names.refresh(0., &image));
    }
    #[test]
    fn recording_ids() {
        assert_eq!(
            recording("copy [SaCQBpX6PDA].mp4", None).unwrap().1,
            Some(0x32741)
        );
        assert!(recording("[Qi6UnPUTap8].mp4", Some(1)).is_err());
        let video = "【今日こそ完走したい】DQ9一人旅RTA [6oVqqZwrR-s].mp4";
        assert_eq!(recording(video, None).unwrap(), (None, Some(0x3276c)));
        assert!(recording(video, Some(0x32741)).is_err());
        let solo = "一人旅 [9v5T9xkQM48].mp4";
        assert_eq!(recording(solo, None).unwrap(), (None, Some(0x32741)));
        assert!(recording(solo, Some(0x3276c)).is_err());
        assert_eq!(recording("[9v5T9xkQM48] edit.mp4", None).unwrap().1, None);
        for name in [
            "test-SaCQ.mp4",
            "[6oVqqZwrR-s] edit.mp4",
            "[SaCQBpX6PDA] edit.mp4",
            "[D-uw5B9n3_8].mp4",
        ] {
            assert_eq!(recording(name, None).unwrap().1, None)
        }
    }
    #[test]
    fn revisit() {
        let v = json!({"visits":[{"first":100,"last":106,"keys":["F05"]},{"first":118,"last":118,"keys":["F06","F45"]},{"first":130,"last":131,"keys":["D04M02"]},{"first":140,"last":142,"keys":["F05"]},{"first":145,"last":145,"keys":["F06"]}]});
        let a = index(&v).unwrap();
        assert_eq!(
            a["passages"][0],
            json!({"window":[84.,139.,118.],"shrine_visit":"auto"})
        );
        assert_eq!(a["passages"][1]["shrine_visit"], "unknown");
    }
}
