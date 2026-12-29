//! route_chain.continue_route. A West is consumed once, never reconstructed
//! from a serialized report or the marginal AT candidates.
use super::*;
use micro::hall;
use pin::Cue;

pub struct West {
    pub(super) g: Graph,
    pub(super) tape: Tape,
    pub(super) rows: Lanes,
    pub(super) paths: Vec<pin::Path>,
    pub(super) scale: i64,
}
pub struct Entrance {
    g: Graph,
    tape: Tape,
    root: Id,
    stream: hall::Stream,
}
fn loads(visit: &str, walk: bool) -> Result<Value> {
    let first = match visit {
        "unknown" => false,
        "auto" => walk,
        "first" => true,
        _ => return Err("invalid shrine visit".into()),
    };
    let steps = if first {
        serde_json::from_str(include_str!("../../examples/shrine-loads.json"))
            .map_err(|e| e.to_string())?
    } else {
        json!([{"key":"D04"},{"key":"D04M01"},{"key":"D04M02"}])
    };
    let mut report = atlas::route(&json!({"steps":steps}))?;
    if first {
        ensure!(
            report["load_draws"] == json!([32]),
            "unexpected_first_shrine_load"
        );
        report["profile"] = json!("first_visit");
        report["basis"] = json!(if visit == "auto" {
            "town_walk"
        } else {
            "explicit"
        });
    } else {
        report["profile"] = json!("unknown");
    }
    Ok(report)
}
impl West {
    pub fn enter(
        self,
        rom: &Rom,
        cues: &[Cue],
        visit: &str,
        walk: bool,
        info: &mut Value,
    ) -> Result<Entrance> {
        let Self {
            mut g,
            tape,
            rows,
            paths,
            scale,
        } = self;
        let z = rom.zone(20006)?;
        let m = Model::new(&tape, &z, &rom.rules, Some(&rom.motion), false, BUDGET);
        let mut exits = Lanes::new();
        let mut contacts = vec![];
        for (lane, parents) in rows {
            let (ticks, contact, error) = pin::west_tail(rom, &z, &paths[lane], cues, scale)?;
            let end = g.join(&m, &parents, &ticks, ticks.last().unwrap().pose.xyz, &[])?;
            ensure!(!end.is_empty(), "missing_exit_lane");
            exits.insert(lane, end);
            contacts.push(json!({"lane":lane,"contact":contact,"max_marker_error":error}));
        }
        info["contacts"] = json!(contacts);
        info["loads"] = loads(visit, walk)?;
        let widths = read!(info["loads"]["load_draws"], Vec<usize>);
        let root = handoff(&mut g, &tape, exits, &widths, "F06")?;
        info["entry"] = json!({"count":g[root].bits.count(),"values":g[root].bits.compact(),"min_at":g[root].bits.numbers()[0]});
        Ok(Entrance {
            g,
            tape,
            root,
            stream: Default::default(),
        })
    }
}
pub(crate) struct Room {
    pub cues: Vec<Cue>,
    pub scale: i64,
    pub events: Map<i64, Vec<Sight>>,
    pub clip: hall::Clip,
}
impl Entrance {
    pub fn update(&mut self, rom: &Rom, block: hall::Block<'_>) -> Result<Value> {
        if !self.stream.stopped() {
            let z = rom.zone(7402)?;
            let m = Model::new(&self.tape, &z, &rom.rules, Some(&rom.motion), false, BUDGET);
            if let Err(e) = self.stream.advance(rom, &m, &mut self.g, self.root, block) {
                self.stream.fail(e);
            }
        }
        Ok(self.stream.report(&self.g))
    }
    pub fn solve(self, rom: &Rom, room: Room, info: &mut Value) -> Result<()> {
        let Self {
            mut g, tape, root, ..
        } = self;
        // Keep the exact same entrance for the offline comparisons, never
        // intersect their masks with the online observations.
        g.0.truncate(root + 1);
        g.1.release();
        let Room {
            cues,
            scale,
            mut events,
            clip,
        } = room;
        let (start, end) = (clip.start, clip.end);
        info["images_through"] = end.into();
        let z = rom.zone(7402)?;
        let model = Model::new(&tape, &z, &rom.rules, Some(&rom.motion), false, BUDGET);
        let ticks = pin::hall(rom, &z, cues, scale)?;
        let mut rows = Lanes::new();
        for (i, seq) in ticks.iter().enumerate() {
            let cells = pin::clock_cells(&z, seq.iter().map(|t| t.true_ms))?;
            rows.insert(
                i,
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
        // Independent trials from the very same root and clock cells. The
        // control never conditions the tracks and is not their fallback.
        let initial = rows
            .iter()
            .map(|(k, r)| (k.to_string(), r.clone()))
            .collect();
        let motion = ticks
            .iter()
            .enumerate()
            .map(|(k, seq)| (k.to_string(), seq.clone()))
            .collect();
        let tracks = hall::route(&model, &mut g, &initial, motion, clip)?;
        info.as_object_mut()
            .unwrap()
            .extend(object(&tracks)?.clone());
        info["cuts"] = json!([]);
        ensure!(!events.is_empty(), "no_repeated_hall_match");
        events.entry(end).or_default();
        let mut last = -1;
        for (f, obs) in events {
            let mut segments = Map::new();
            for &i in rows.keys() {
                let seq = &ticks[i];
                let part = &seq[seq.partition_point(|t| t.pts.0 <= last as f64)
                    ..seq.partition_point(|t| t.pts.0 <= f as f64)];
                ensure!(!part.is_empty(), "hall_sighting_outside_motion");
                segments.insert(i, part);
            }
            let species = obs.iter().map(|s| s.species).collect::<Vec<_>>();
            rows = Cut {
                model: &model,
                segments,
                parents: &rows,
                forecast: None,
            }
            .advance(&mut g, &Set::from([obs]))?;
            g.retain(rows.values_mut());
            let current = bits(&g, &rows);
            let through = ((start + f as f64 / 30.) * 1000.).round_ties_even() / 1000.;
            info["cuts"].as_array_mut().unwrap().push(json!({"f":f,"through":through,"species":species,"count":current.count(),"values":current.compact(),"retrospective":project(&g,&rows)?}));
            if rows.is_empty() {
                info["status"] = json!("CONTRADICTION");
                return Ok(());
            }
            if f == end {
                info["status"] = json!("SUPPORTED");
                info["count"] = current.count().into();
                info["current"] = json!(current.numbers());
                info["through"] = through.into();
            }
            last = f;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visit_profiles() {
        assert_eq!(loads("auto", true).unwrap()["load_draws"], json!([32]));
        assert_eq!(
            loads("auto", false).unwrap(),
            loads("unknown", true).unwrap()
        );
        assert_eq!(loads("first", false).unwrap()["basis"], "explicit");
    }
}
