//! Continue immediately after +540, on the same absolute 30 Hz grid. The
//! equal-title rooms require separate map matches. No stored cut list.
use super::*;
use crate::{
    field::Sight,
    live::relative_box,
    micro::hall::{Clip as HallClip, Hit as Sample, Samples},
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
    tracker: Tracker,
    accepted: Set<usize>,
    events: Map<i64, Vec<Sight>>,
    cues: Vec<Cue>,
    images: Vec<Image>,
    pending: Vec<Image>,
    samples: Samples,
    dense: Samples,
}
impl Capture {
    pub(super) fn new(west: West, cut: Cue, limit: Option<i64>) -> Self {
        Self {
            west: Some(west),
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
            self.ready = name != Some("D04M02");
            return Ok(());
        }
        ensure!(f - self.exit[0].f < 35 * 30, "missing_hall_transfer");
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
    fn observe(
        &mut self,
        f: i64,
        image: Image,
        matcher: &(Bank, Set<usize>),
        sample: bool,
    ) -> Vec<Value> {
        let mut hits = matcher.0.locate(&image, &matcher.1);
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
        self.images.push(image);
        self.dense.insert(f, measurements);
        hits.iter()
            .map(
                |h| json!({"x":h.foot[0],"y":h.foot[1],"xywh":h.xywh,"bound":h.species.as_slice()}),
            )
            .collect()
    }
}
impl Survey {
    pub(super) fn hall_frame(&mut self, rom: &Rom, pts: f64, rgba: &[u8]) -> Result<Value> {
        let f = self.clip.n;
        let top = screen(rgba, 0);
        let bottom = screen(rgba, 1024);
        let sample = f % 3 == 0;
        let title = if sample {
            self.title(&top)
        } else {
            Value::Null
        };
        let capture = self.hall.as_mut().unwrap();
        ensure!(!capture.ready, "hall already ended");
        self.clip.n += 1;
        let mut name = None;
        let mut pin_screen = None;
        let mut cue = None;
        let mut spots = vec![];
        let mut between = vec![];
        let step = || -> Result<()> {
            if ((pts - self.clip.start) * 30. - f as f64).abs() > 0.51 {
                return Err("capture_cadence".into());
            }
            let mut marker = None;
            let mut origin = None;
            if sample {
                (name, marker, origin) = if capture.route.is_empty()
                    && title["keys"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|k| k == "F06"))
                    && self.readers[1].confirms(&top, &self.maps["F06"])
                {
                    (Some("F06"), None, None)
                } else {
                    locate(&self.maps, &title, &top)
                };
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
            if capture.route.len() < 3 || capture.ready {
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
                if self.matcher.is_none() {
                    let ids = rom
                        .zone(7402)?
                        .groups
                        .iter()
                        .flat_map(|g| g.entries.iter().filter(|x| x.1 > 0).map(|x| x.0))
                        .collect();
                    self.matcher = Some((Bank::new(rom, &ids, 0.65)?, ids));
                }
            }
            ensure!(f - first < 1800, "hall_frame_budget");
            let scale = self.maps["D04M02"].scale;
            let pin = marker
                .filter(|p| p.iter().all(|[lo, hi]| (hi - lo) * scale <= 12 * Q * Q))
                .map(|p| p.map(|[lo, hi]| mul((lo + hi).div_euclid(2), scale) / Q));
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
                        first + capture.images.len() as i64,
                        image,
                        matcher,
                        false,
                    ));
                }
                spots = capture.observe(f, bottom, matcher, true);
                capture.ready = capture.limit == Some(f - first);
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
            json!({"pts":pts,"f":f,"map":name,"title":title["title"],"cue":cue,"pin_screen":pin_screen,"spots":spots,"between":between,"ready":capture.ready,"reason":capture.info["reason"],"stage":"hall"}),
        )
    }
    pub(crate) fn hall_solve(&mut self, rom: &Rom) -> Result<Value> {
        let mut h = self.hall.take().ok_or("missing west continuation")?;
        if h.info["reason"].is_null() {
            let solve = || -> Result<()> {
                let entry = h.entrance.ok_or("missing_hall_transfer")?;
                let end = *h.samples.keys().last().ok_or("missing_hall_transfer")?;
                ensure!(
                    h.limit.is_none_or(|n| n == end - h.route[2].1),
                    "short_hall_horizon"
                );
                h.cues.truncate(h.images.len());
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
        Ok(h.info)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordered_rooms_and_first_break() {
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
        assert!(start().transition(1050, Some("D04")).is_err());
        let mut h = start();
        for (i, name) in ["dark", "D04", "D04M01", "D04M02", "D04M02"]
            .into_iter()
            .enumerate()
        {
            h.transition(3 * (i as i64 + 1), Some(name)).unwrap();
            assert!(!h.ready);
        }
        assert_eq!(h.route, [("D04", 6), ("D04M01", 9), ("D04M02", 12)]);
        h.transition(1209, Some("D04M02")).unwrap();
        assert!(!h.ready);
        h.transition(1212, Some("dark")).unwrap();
        assert!(h.ready);
    }
}
