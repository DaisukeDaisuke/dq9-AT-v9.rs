//! Continue immediately after +540, on the same absolute 30 Hz grid. The
//! equal-title rooms require separate map matches. No stored cut list.
use super::*;
use crate::{
    field::Sight,
    live::relative_box,
    micro::hall::{Block, Clip as HallClip, Hit as Sample, Samples},
    passage::{Entrance, Room, West},
};
const ROUTE: [&str; 3] = ["D04", "D04M01", "D04M02"];
#[derive(Default)]
pub(super) struct Capture {
    west: Option<West>,
    exit: Vec<Cue>,
    entrance: Option<Entrance>,
    route: Vec<(&'static str, i64)>,
    info: Value,
    limit: Option<i64>,
    ready: bool,
    paused: Option<i64>,
    committed: usize,
    tracker: Tracker,
    accepted: Set<usize>,
    events: Map<i64, Vec<Sight>>,
    cues: Vec<Cue>,
    // Raw images are needed only for the optional colour-onset diagnostic.
    // An exhausted image cache must not end enemy or AT tracking.
    images: Option<Vec<Image>>,
    pending: Vec<Image>,
    samples: Samples,
    dense: Samples,
}
impl Capture {
    pub(super) fn new(west: West, cut: Cue, limit: Option<i64>) -> Self {
        Self {
            west: Some(west),
            images: Some(vec![]),
            exit: vec![cut],
            info: json!({}),
            limit,
            ..Self::default()
        }
    }
    fn fail(&mut self, e: String) {
        self.ready = true;
        self.info["status"] = json!("UNRESOLVED");
        self.info["reason"] = e.into();
    }
    fn transition(&mut self, f: i64, name: Option<&'static str>) -> Result<()> {
        if self.route.len() == 3 {
            match name {
                Some("D04M02") => {
                    if let Some(start) = self.paused.take() {
                        // The two switches can hide the map for an entire
                        // cutscene. No new entry and no synthetic field ticks.
                        if self.info["pauses"].is_null() {
                            self.info["pauses"] = json!([]);
                        }
                        self.info["pauses"]
                            .as_array_mut()
                            .unwrap()
                            .push(json!([start, f]));
                        self.info["conditional_pause"] = true.into();
                        self.images = None;
                        self.tracker = Tracker::default();
                    }
                }
                None | Some("dark") => {
                    self.paused.get_or_insert(f);
                }
                Some(dest) => {
                    self.ready = true;
                    self.info["stop"] =
                        json!({"kind":if dest=="battle"{"battle"}else{"exit"},"f":f,"map":dest});
                }
            }
            return Ok(());
        }
        let prev = self.route.last().map_or("F06", |x| x.0);
        if let Some(key) = name
            && key != "dark"
            && key != prev
        {
            ensure!(key == ROUTE[self.route.len()], "unexpected_shrine_route");
            self.route.push((key, f));
            self.info["route"] = json!(self.route);
        }
        Ok(())
    }
    // A 12-frame delay allows both links of a three-hit fragment to
    // arrive before committing its first position. Never replay old cuts.
    fn advance(&mut self, rom: &Rom, start: f64, scale: i64, flush: bool) -> Result<bool> {
        let Some(entry) = self.entrance.as_mut() else {
            return Ok(false);
        };
        let Some(&last) = self.samples.keys().last() else {
            return Ok(false);
        };
        let end = self
            .cues
            .partition_point(|c| c.f <= last - if flush { 0 } else { 12 });
        if end <= self.committed || !flush && end - self.committed < 30 {
            return Ok(false);
        }
        let block = Block {
            start,
            scale,
            cues: self.cues[self.committed..end].to_vec(),
            samples: &self.samples,
        };
        self.info["online"] = entry.update(rom, block)?;
        self.committed = end;
        Ok(true)
    }
    fn observe(
        &mut self,
        f: i64,
        image: Image,
        matcher: &(Bank, Set<usize>),
        sample: bool,
    ) -> Vec<Value> {
        let mut hits = matcher.0.locate(&image, &matcher.1, true);
        let measurements: Vec<_> = hits
            .iter()
            .map(|h| Sample {
                foot: h.foot,
                species: h.species,
                rect: Some(h.xywh),
            })
            .collect();
        if sample {
            self.samples.insert(f, measurements.clone());
            let offset = self.exit[0].f / 30 * 30;
            self.tracker
                .assign((f - offset) as f64 / 30., &mut hits, false, 0.24);
            for hit in &hits {
                if let Some(sp) = hit.species
                    && hit.samples >= 3
                    && self.accepted.insert(sp)
                {
                    let [a, b, c, d] = relative_box(hit.foot);
                    let r = (a.abs().max(b.abs()) as f64)
                        .hypot(c.abs().max(d.abs()) as f64)
                        .ceil() as i64;
                    self.events.entry(f).or_default().push(Sight {
                        track: self.accepted.len(),
                        species: sp,
                        relative: [-r, r, -r, r],
                        span: None,
                        first: OrderedFloat(f as f64),
                    });
                }
            }
        }
        if let Some(images) = &mut self.images {
            if (images.len() + 1) * size_of_val(image.data.as_slice()) <= 256 * 1024 * 1024 {
                images.push(image);
            } else {
                self.images = None;
            }
        }
        self.dense.insert(f, measurements);
        spots(&hits)
    }
}
// The encounter HUD slides up over the map before the swirl. Test the
// paired blue HP / orange MP bars on the dark panel, not a blank title.
fn battle(top: &Image) -> bool {
    (160..=171).any(|y| {
        let mut hp = 0;
        let mut mp = 0;
        let mut dark = 0;
        for x in 6..57 {
            let [b, g, r] = top.at(x, y);
            hp += usize::from(b.saturating_sub(r) > 60 && b > g);
            let [b, g, r] = top.at(x, y + 13);
            mp += usize::from(r.saturating_sub(b) > 65 && r > g);
            dark += usize::from(top.at(x, y - 11).into_iter().all(|v| v < 105));
        }
        hp >= 4 && mp >= 4 && dark >= 30
    })
}
fn spots(hits: &[Hit]) -> Vec<Value> {
    hits.iter()
        .map(|h| json!({"x":h.foot[0],"y":h.foot[1],"xywh":h.xywh,"bound":h.species.as_slice()}))
        .collect()
}
fn hall_pin(marker: Option<Marker>, scale: i64) -> Option<[i64; 2]> {
    marker
        .filter(|p| p.iter().all(|[lo, hi]| (hi - lo) * scale <= 12 * Q * Q))
        .map(|p| p.map(|[lo, hi]| mul((lo + hi).div_euclid(2), scale) / Q))
}
impl Survey {
    pub(crate) fn prepare_hall(&mut self, rom: &Rom) -> Result<()> {
        if self.matcher.is_none() {
            let ids = rom
                .zone(7402)?
                .groups
                .iter()
                .flat_map(|g| g.entries.iter().filter(|x| x.1 > 0).map(|x| x.0))
                .collect();
            self.matcher = Some((Bank::new(rom, &ids, 0.65)?, ids));
        }
        Ok(())
    }
    // Independent observation, not a continuation of the AT graph. Each job
    // can run on any worker. Only the ordered reader owns the title cache.
    pub(crate) fn watch(&self, title: &Value, rgba: &[u8]) -> Result<Value> {
        ensure!(rgba.len() == 512 * 192 * 4, "invalid shrine image");
        let keys = title["keys"].as_array().map_or(&[][..], Vec::as_slice);
        let (name, marker, origin) = if keys.iter().any(|k| k == "D04M03") {
            (Some("D04M03"), None, None)
        } else if keys
            .iter()
            .any(|k| k.as_str().is_some_and(|s| s.starts_with("D04")))
        {
            let top = screen(rgba, 0);
            // During combat the 3D scene can also contain blue/orange bars.
            // Only the HUD rising over the 1F map witnesses a new contact.
            if keys.iter().any(|k| k == "D04M02") && battle(&top) {
                (Some("battle"), None, None)
            } else {
                locate(&self.maps, title, &top)
            }
        } else {
            (None, None, None)
        };
        let pin = hall_pin(marker, self.maps["D04M02"].scale);
        let pin_screen = origin.zip(pin).map(|(o, p)| [o[0] + p[0], o[1] + p[1]]);
        let hits = if name == Some("D04M02") {
            let (bank, ids) = self.matcher.as_ref().ok_or("prepare hall first")?;
            spots(&bank.locate(&screen(rgba, 1024), ids, true))
        } else {
            vec![]
        };
        Ok(json!({"map":name,"pin_screen":pin_screen,"pin":pin,"spots":hits}))
    }
    pub(super) fn hall_frame(&mut self, rom: &Rom, pts: f64, rgba: &[u8]) -> Result<Value> {
        let f = self.clip.n;
        let top = screen(rgba, 0);
        let bottom = screen(rgba, 1024);
        let sample = f % 3 == 0;
        let title = if sample {
            self.frame_title(pts, &top)
        } else {
            Value::Null
        };
        if self.matcher.is_none() && self.hall.as_ref().is_some_and(|h| h.route.len() == 2) {
            self.prepare_hall(rom)?;
        }
        let capture = self.hall.as_mut().unwrap();
        ensure!(!capture.ready, "hall already ended");
        self.clip.n += 1;
        let mut name = None;
        let mut pin_screen = None;
        let mut cue = None;
        let mut spots = vec![];
        let mut between = vec![];
        let mut progress = None;
        let scale = self.maps["D04M02"].scale;
        let step = || -> Result<()> {
            if ((pts - self.clip.start) * 30. - f as f64).abs() > 0.51 {
                return Err("capture_cadence".into());
            }
            let mut marker = None;
            let mut origin = None;
            if sample {
                (name, marker, origin) = if capture.route.len() == 3 && battle(&top) {
                    (Some("battle"), None, None)
                } else if capture.route.len() == 3
                    && title["keys"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|k| k == "D04M03"))
                {
                    (Some("D04M03"), None, None)
                } else if capture.route.is_empty()
                    && title["keys"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|k| k == "F06"))
                    && self.readers[1].confirms(&top, &self.maps["F06"])
                {
                    (Some("F06"), None, None)
                } else {
                    locate(&self.maps, &title, &top)
                };
                if capture.route.len() == 3 && name != Some("D04M02") {
                    capture.pending.clear();
                    capture.cues.truncate(capture.dense.len());
                    if capture.advance(rom, self.clip.start, scale, true)? {
                        progress = Some(capture.info.clone());
                    }
                }
                capture.transition(f, name)?;
            }
            if capture.route.is_empty() {
                let q = self.readers[1].cue(f, &top, touch(&bottom, self.origin, None));
                capture.exit.push(q);
                cue = Some(q);
                if let (Some(pin), Some(scroll)) = (q.pin, q.scroll) {
                    pin_screen =
                        Some([0, 1].map(|i| pin[i] + self.maps["F06"].origin[i] - scroll[i]));
                }
            }
            if capture.route.len() < 3 || capture.ready || capture.paused.is_some() {
                return Ok(());
            }
            let first = capture.route[2].1;
            if f == first {
                let west = capture.west.take().ok_or("missing_exit_lane")?;
                capture.entrance = Some(west.enter(
                    rom,
                    &capture.exit,
                    &self.clip.visit,
                    self.clip.entry["kind"] == "walk",
                    &mut capture.info,
                )?);
            }
            let pin = hall_pin(marker, self.maps["D04M02"].scale);
            if let (Some(offset), Some(pin)) = (origin, pin) {
                pin_screen = Some([0, 1].map(|i| offset[i] + pin[i]));
            }
            let q = Cue {
                f,
                pin,
                scroll: None,
                angle: None,
            };
            capture.cues.push(q);
            cue = Some(q);
            if sample {
                // Only use intervening pictures after the next 10 Hz sample
                // confirms that they are inside the observation horizon.
                let matcher = self.matcher.as_ref().unwrap();
                for image in std::mem::take(&mut capture.pending) {
                    between.push(capture.observe(
                        f - 2 + between.len() as i64,
                        image,
                        matcher,
                        false,
                    ));
                }
                spots = capture.observe(f, bottom, matcher, true);
                capture.ready = capture.limit == Some(f - first);
                if capture.advance(rom, self.clip.start, scale, capture.ready)? {
                    progress = Some(capture.info.clone());
                }
            } else {
                capture.pending.push(bottom);
            }
            Ok(())
        };
        if let Err(e) = step() {
            capture.fail(e)
        }
        if !sample && !capture.ready {
            return Ok(Value::Null);
        }
        Ok(
            json!({"pts":pts,"f":f,"map":name,"title":title["title"],"cue":cue,"pin_screen":pin_screen,"spots":spots,"between":between,"ready":capture.ready,"reason":capture.info["reason"],"stage":"hall","progress":progress}),
        )
    }
    pub(crate) fn hall_solve(&mut self, rom: &Rom) -> Result<Value> {
        let mut h = self.hall.take().ok_or("missing west continuation")?;
        if h.info["reason"].is_null() {
            h.advance(rom, self.clip.start, self.maps["D04M02"].scale, true)?;
            let solve = || -> Result<()> {
                let entry = h.entrance.ok_or("missing_hall_transfer")?;
                let end = *h.samples.keys().last().ok_or("missing_hall_transfer")?;
                ensure!(
                    h.limit.is_none_or(|n| n == end - h.route[2].1),
                    "short_hall_horizon"
                );
                h.cues.truncate(h.dense.len());
                if h.images.is_none() {
                    h.info["pulse"] = json!({"conditional":true,"status":"UNRESOLVED","reason":if h.info["conditional_pause"]==true{"interrupted_images"}else{"image_memory_budget"}});
                }
                let checkpoints = h.events.keys().copied().collect();
                let clip =
                    HallClip::new(self.clip.start, h.images, h.samples, h.dense, checkpoints)?;
                entry.solve(
                    rom,
                    Room {
                        cues: h.cues,
                        scale: self.maps["D04M02"].scale,
                        events: h.events,
                        clip,
                    },
                    &mut h.info,
                )
            };
            if let Err(e) = solve() {
                h.info["status"] = json!("UNRESOLVED");
                h.info["reason"] = e.into();
            }
        }
        self.resume = crate::pin::return_probe::Chain::from_hall(&h.info);
        Ok(h.info)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordered_rooms_pause_and_battle() {
        let start = || Capture {
            exit: vec![Cue {
                f: 0,
                pin: None,
                angle: None,
                scroll: None,
            }],
            ..Default::default()
        };
        let mut skipped = start();
        skipped.transition(3, Some("D04")).unwrap();
        assert_eq!(
            skipped.transition(6, Some("D04M02")).unwrap_err(),
            "unexpected_shrine_route"
        );
        start().transition(1050, Some("D04")).unwrap();
        let mut h = start();
        for (i, name) in ["dark", "D04", "D04M01", "D04M02", "D04M02"]
            .into_iter()
            .enumerate()
        {
            h.transition(3 * (i as i64 + 1), Some(name)).unwrap();
            assert!(!h.ready);
        }
        assert_eq!(h.route, [("D04", 6), ("D04M01", 9), ("D04M02", 12)]);
        h.transition(3609, Some("D04M02")).unwrap();
        assert!(!h.ready);
        h.transition(3612, Some("dark")).unwrap();
        assert!(!h.ready);
        h.transition(3900, Some("D04M02")).unwrap();
        assert_eq!(h.info["pauses"], json!([[3612, 3900]]));
        assert!(!h.ready);
        h.transition(3999, Some("battle")).unwrap();
        assert!(h.ready);
        assert_eq!(h.info["stop"]["kind"], "battle");
    }
}
