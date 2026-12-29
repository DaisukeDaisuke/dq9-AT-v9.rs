//! Incremental 10 Hz hall observation. The offline trials are deliberately
//! independent: they can rank earlier paths with later pins, this pass cannot.
use super::*;
use crate::pin::{self, Cue, Path};

type States = Map<usize, Rows>;
#[derive(Default)]
pub(crate) struct Stream {
    paths: Map<usize, Path>,
    rows: States,
    cuts: Vec<Value>,
    held: usize,
    failure: Option<String>,
}

// An incompatible observation must remain visible, even when the operator
// wants a conditional estimate past it. Never reset the clock or the AT mask.
fn bind(
    m: &Model,
    g: &mut Graph,
    rows: &States,
    ticks: &[Vec<Tick>],
    f: i64,
    feet: &[Foot],
    position: bool,
) -> Result<States> {
    let mut out = States::new();
    let sights: Vec<_> = feet
        .iter()
        .map(|p| {
            let mut s = sight(p, f);
            if !position {
                s.relative = [-100 * Q, 100 * Q, -100 * Q, 100 * Q];
            }
            s
        })
        .collect();
    for (&lane, r) in rows {
        let ts = &ticks[lane];
        let xyz = ts.last().ok_or("hall_sighting_outside_motion")?.pose.xyz;
        let mut states = g.join(m, r, ts, xyz, &sights)?;
        if position {
            states.retain(|state, _| fits(state, xyz, feet));
        }
        if !states.is_empty() {
            out.insert(lane, states);
        }
    }
    Ok(out)
}
impl Stream {
    pub fn fail(&mut self, reason: String) {
        self.failure = Some(reason);
    }
    pub fn stopped(&self) -> bool {
        self.failure.is_some()
    }
    pub fn report(&self, g: &Graph) -> Value {
        let mut out = json!({"offline":false,"certified":false,"conditional":self.held>0,"withheld":self.held,"cuts":self.cuts});
        if let Some(c) = self.cuts.last() {
            out["through"] = c["through"].clone();
            out["min_at"] = c["min_at"].clone();
        }
        if let Some(e) = &self.failure {
            out["status"] = json!("UNRESOLVED");
            out["reason"] = json!(e);
        } else if !self.rows.is_empty() {
            let bits = union(self.rows.values().map(|r| g.bits(r)));
            out["status"] = json!("SUPPORTED");
            out["count"] = bits.count().into();
            out["current"] = json!(bits.numbers());
        } else {
            out["status"] = json!("UNRESOLVED");
            out["reason"] = json!("missing_hall_pins");
        }
        out
    }
    pub fn advance(
        &mut self,
        rom: &Rom,
        m: &Model,
        g: &mut Graph,
        root: Id,
        block: Block<'_>,
    ) -> Result<()> {
        let Block {
            cues,
            scale,
            start,
            samples,
        } = block;
        let first = cues[0].f;
        let end = cues.last().unwrap().f;
        let proposals = pin::hall_block(rom, m.z, cues, scale, &self.paths)?;
        if self.paths.is_empty() {
            // Split at all future threshold crossings, not just those visible
            // in the first short block. Successful generation resets the clock.
            let cells = pin::clock_cells(m.z, std::iter::repeat_n(33, 7000usize.div_ceil(33)))?;
            self.rows.insert(
                0,
                cells
                    .into_iter()
                    .map(|[clock, _]| {
                        (
                            Field {
                                clock,
                                ..Default::default()
                            },
                            root,
                        )
                    })
                    .collect(),
            );
        }
        let mut rows: States = proposals
            .iter()
            .enumerate()
            .map(|(i, (p, _))| (i, self.rows[&p.parent].clone()))
            .collect();
        let available = *samples.keys().last().unwrap();
        let mut events = fragments(samples.clone(), available).split_off(&first);
        events.retain(|&f, _| f <= end);
        events.entry(end).or_default();
        let mut last = first - 1;
        for (f, feet) in events {
            let parts: Vec<_> = proposals
                .iter()
                .map(|(_, ts)| {
                    ts[ts.partition_point(|t| t.pts.0 <= last as f64)
                        ..ts.partition_point(|t| t.pts.0 <= f as f64)]
                        .to_vec()
                })
                .collect();
            let mut next = bind(m, g, &rows, &parts, f, &feet, true)?;
            let mut hold = vec![];
            if next.is_empty() && !feet.is_empty() {
                hold.push("position");
                next = bind(m, g, &rows, &parts, f, &feet, false)?;
                if next.is_empty() {
                    hold.push("association");
                    next = bind(m, g, &rows, &parts, f, &[], false)?;
                }
            }
            ensure!(!next.is_empty(), "no_hall_transition");
            let before = union(next.values().map(|r| g.bits(r))).count();
            let mut labels = vec![];
            let mut required = vec![];
            for p in feet.iter().filter(|p| p.label != 0) {
                labels.push(json!({"track":p.track,"observed":p.label}));
                required.push(Sight {
                    species: p.label,
                    ..sight(p, f)
                });
            }
            if !required.is_empty() && hold.is_empty() {
                let mut bound = States::new();
                for (&lane, r) in &next {
                    let xyz = parts[lane].last().unwrap().pose.xyz;
                    let states = g.join(m, r, &[], xyz, &required)?;
                    if !states.is_empty() {
                        bound.insert(lane, states);
                    }
                }
                if bound.is_empty() {
                    hold.push("label");
                } else {
                    next = bound;
                }
            } else if !required.is_empty() {
                hold.push("label");
            }
            self.held += usize::from(!hold.is_empty());
            let current = union(next.values().map(|r| g.bits(r)));
            let mut cut = json!({"f":f,"through":start+f as f64/30.,"images_through":available,"before_label":before,"labels":labels,"held":hold,"count":current.count(),"min_at":current.numbers()[0],"values":current.compact()});
            if f == end {
                cut["retrospective"] = passage::project(g, &next)?;
            }
            self.cuts.push(cut);
            rows = next;
            last = f;
        }
        self.paths = proposals
            .into_iter()
            .enumerate()
            .filter(|(i, _)| rows.contains_key(i))
            .map(|(i, (p, _))| (i, p))
            .collect();
        self.rows = rows;
        g.retain_since(self.rows.values_mut(), root + 1);
        Ok(())
    }
}
pub(crate) struct Block<'a> {
    pub cues: Vec<Cue>,
    pub scale: i64,
    pub start: f64,
    pub samples: &'a Samples,
}
