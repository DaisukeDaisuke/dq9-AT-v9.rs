//! Post-battle position and AT trials. Frames come from the ongoing survey.
mod chain;
use super::*;
use crate::{
    field::{Field, Model},
    micro::hall,
    slide::{Edge, Graph},
};
pub(crate) use chain::Chain;
#[cfg(test)]
use std::{
    env, fs,
    io::{self, Read},
};

#[derive(Default)]
struct Return {
    cues: Vec<Cue>,
    samples: hall::Samples,
    checks: Set<i64>,
}
impl Return {
    fn push(&mut self, f: i64, row: &Value, check: bool) -> Result<()> {
        ensure!(row["map"] == "D04M02", "interrupted_return");
        if self.cues.last().is_some_and(|c| c.f + 3 == f) {
            for j in [f - 2, f - 1] {
                self.cues.push(Cue {
                    f: j,
                    pin: None,
                    angle: None,
                    scroll: None,
                });
            }
        }
        let pin = read!(row["pin"], Option<Pin>);
        ensure!(
            pin.is_none_or(|p| p.into_iter().all(|x| i32::try_from(x).is_ok())),
            "invalid pin"
        );
        self.cues.push(Cue {
            f,
            pin,
            angle: None,
            scroll: None,
        });
        let mut hits = vec![];
        for hit in array(&row["spots"])? {
            let ids = read!(hit["bound"], Vec<usize>);
            ensure!(ids.len() <= 1, "ambiguous label");
            let foot = [read!(hit["x"], f64), read!(hit["y"], f64)];
            ensure!(
                (0.0..=256.).contains(&foot[0]) && (0.0..=192.).contains(&foot[1]),
                "invalid foot"
            );
            hits.push(hall::Hit {
                foot,
                species: ids.first().copied(),
                rect: None,
            });
        }
        self.samples.insert(f, hits);
        if check {
            self.checks.insert(f);
        }
        Ok(())
    }
    fn paths(&self, rom: &Rom, z: &Zone, scale: i64) -> Result<Vec<Vec<Tick>>> {
        // A return is not the door spawn. Approximate the pose from the
        // first pin cell and the direction to the first distinct cell.
        // The map can appear one observation before the pin. In that
        // case include that interval in the unknown gap. Do not place the
        // later pose at the earlier timestamp or simulate that interval.
        let first = self
            .cues
            .iter()
            .position(|c| c.pin.is_some())
            .ok_or("missing_return_pin")?;
        ensure!(
            self.cues[first].f - self.cues[0].f <= 3,
            "missing_return_pin"
        );
        let [x, y] = self.cues[first].pin.unwrap();
        let [u, v] = self
            .cues
            .iter()
            .filter_map(|c| c.pin)
            .find(|&p| p != [x, y])
            .ok_or("missing_return_movement")?;
        let mid = |i| {
            let [a, b] = interval(i, scale);
            (a + b).div_euclid(2)
        };
        let mut p = entry(rom, "D04M02", Some("walk"))?;
        p.p[0] = mid(x);
        p.p[2] = mid(y);
        p.yaw = rom.motion.bearing([u - x, 0, v - y]);
        p.speed = 0;
        // As in pin::hall, a map-hidden pause contributes no field ticks.
        let frames = &self.cues[first..];
        let mut cues = frames.to_vec();
        for (i, c) in cues.iter_mut().enumerate() {
            c.f = i as i64;
        }
        let search = Search {
            cues,
            motion: &rom.motion,
            scale,
            exit: None,
            cadence: Map::new(),
        };
        let (paths, _) = search.infer(p, &[0], 8, 48, 6)?;
        ensure!(!paths.is_empty(), "missing paths");
        Ok(paths
            .iter()
            .map(|path| {
                let mut ticks = search.ticks(path, z, 1);
                for t in &mut ticks {
                    t.pts = OrderedFloat(frames[t.pts.0 as usize].f as f64);
                }
                ticks
            })
            .collect())
    }
    fn probe(
        &self,
        start: f64,
        model: &Model,
        paths: &[Vec<Tick>],
        before: &[usize],
        gap: usize,
    ) -> Result<Value> {
        // Only the total difference is observable here. Preserve the
        // parent and difference on each edge, not an assumed battle rate.
        let mut graph = Graph::default();
        let mut mask = Bits::ZERO;
        for &a in before {
            mask.set(a);
        }
        let root = graph.root(mask.clone());
        let source = graph.transfer_origin(root, "battle", 0);
        let edges = (0..=gap)
            .map(|d| Ok(Edge::plain(source, model.tape.shift(&mask, d)?, d)))
            .collect::<Result<Vec<_>>>()?;
        let entry = graph.merge(edges, None);
        let origin = graph.transfer_origin(entry, "return", 0);
        let root = graph.merge(
            vec![Edge::plain(origin, graph[entry].bits.clone(), 0)],
            Some(Field::default()),
        );
        let mut lanes = Map::new();
        let mut ticks = Map::new();
        for (i, seq) in paths.iter().enumerate() {
            let cells = clock_cells(model.z, seq.iter().map(|t| t.true_ms))?;
            lanes.insert(
                i.to_string(),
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
            ticks.insert(i.to_string(), seq.clone());
        }
        let clip = hall::Clip::new(
            start,
            None,
            self.samples.clone(),
            Map::new(),
            self.checks.clone(),
        )?;
        let mut report = hall::route(model, &mut graph, &lanes, ticks, clip)?;
        Ok(report["tracked"].take())
    }
    #[cfg(test)]
    fn trace(&self, r: &Value) -> Result<()> {
        for c in r["cuts"].as_array().into_iter().flatten() {
            let labels = array(&c["labels"])?;
            if !labels.is_empty() || self.checks.contains(&read!(c["f"], i64)) || c["count"] == 0 {
                eprintln!(
                    "{} {:?}: {} -> {}, return {}",
                    c["through"],
                    labels
                        .iter()
                        .filter_map(|l| l["observed"].as_u64())
                        .collect::<Vec<_>>(),
                    c["before_label"],
                    c["count"],
                    c["retrospective"]["return"]["count"]
                );
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "needs JPN ROM and a real 30 Hz passage on stdin"]
fn after_battle() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut engine = Engine::new(&fs::read(env::var("ROM")?)?)?;
    let start = env::var("START")?.parse::<f64>()?;
    let anchor = env::var("ANCHOR")?.parse::<f64>()?;
    let survey = engine.execute(json!({"op":"survey","video":env::var("VIDEO")?}))?;
    let seed = seed(&survey["seed"])?;
    engine.execute(
        json!({"op":"passage_start","start":start,"anchor":anchor,"shrine_visit":"auto"}),
    )?;
    let mut input = io::stdin().lock();
    let mut rgba = vec![0; 512 * 192 * 4];
    let mut west = false;
    let mut before = None;
    let mut clip = Return::default();
    for f in 0_i64.. {
        input.read_exact(&mut rgba)?;
        let pts = start + f as f64 / 30.;
        let mut row = if before.is_none() {
            serde_json::from_str::<Value>(&engine.passage_frame(pts, &rgba)?)?
        } else {
            if f % 3 != 0 {
                continue;
            }
            let title = engine.watch_title(pts, &rgba)?;
            serde_json::from_str(&engine.watch(&title, &rgba)?)?
        };
        if row.is_null() {
            continue;
        }
        if west && f % 3 == 0 {
            row["pts"] = pts.into();
            row["op"] = json!("hall_floor");
            let change = engine.execute(row.clone())?;
            let kind = change["events"]
                .as_array()
                .and_then(|a| a.last())
                .and_then(|e| e["kind"].as_str());
            if let Some(k) = kind {
                eprintln!("{pts} {k}");
            }
            if kind == Some("return") || !clip.cues.is_empty() {
                clip.push(f, &row, kind == Some("sighting"))?;
                if clip.checks.len() >= 3 {
                    break;
                }
            }
        }
        if row["ready"] == true {
            if !west {
                let r = engine.execute(
                    json!({"op":"passage_solve","entry_window":[0,59999],"continue_hall":true}),
                )?;
                eprintln!(
                    "west {}, axis_retry {}",
                    r["status"], r["axis_retry"]["status"]
                );
                assert_eq!(r["continue_hall"], true);
                west = true;
            } else {
                let h = engine.execute(json!({"op":"hall_solve"}))?;
                assert_eq!(h["stop"]["kind"], "battle");
                let r = &h["tracked"];
                eprintln!(
                    "pre {}: {} {} dense {}",
                    r["through"], r["status"], r["current"], h["dense"]["status"]
                );
                assert_eq!(r["status"], "SUPPORTED");
                before = Some(serde_json::from_value::<Vec<usize>>(r["current"].clone())?);
            }
        }
    }
    io::copy(&mut input, &mut io::sink())?;
    let before = before.ok_or("missing battle")?;
    let rom = &engine.rom;
    let z = rom.zone(7402)?;
    let paths = clip.paths(rom, &z, rom::maps::maps(rom)?["D04M02"].scale)?;
    for gap in [64, 256, 1024] {
        let domain = || -> Result<Bits> {
            let mut entries = Bits::ZERO;
            for &a in &before {
                entries |= &window([a, a + gap])?;
            }
            Ok(entries)
        };
        let solve = |seq: &[Vec<Tick>]| -> Result<Value> {
            let tape = Tape::new(seed, 70000)?;
            let model = Model::new(&tape, &z, &rom.rules, Some(&rom.motion), false, 16384);
            clip.probe(start, &model, seq, &before, gap)
        };
        eprintln!("gap 0..={gap}, return window {}", domain()?.count());
        // The projection budget is per invocation. Paths are alternatives,
        // so split large trials by whole path, never by observation time.
        let reports = if gap == 64 {
            let r = solve(&paths)?;
            clip.trace(&r)?;
            vec![r]
        } else {
            std::thread::scope(|scope| {
                let jobs: Vec<_> = paths
                    .chunks(1)
                    .map(|p| scope.spawn(move || solve(p)))
                    .collect();
                jobs.into_iter()
                    .map(|job| job.join().unwrap())
                    .collect::<Result<Vec<_>>>()
            })?
        };
        let mut current = Set::new();
        let mut deltas = Set::new();
        let mut parents = Set::new();
        for r in reports {
            match r["status"].as_str() {
                Some("SUPPORTED") => {
                    let last = r["cuts"]
                        .as_array()
                        .and_then(|a| a.last())
                        .ok_or("missing final cut")?;
                    let past = &last["retrospective"]["battle"];
                    deltas.extend(serde_json::from_value::<Vec<usize>>(
                        past["widths"].clone(),
                    )?);
                    if let Some(values) = past["values"].as_array() {
                        parents.extend(values.iter().filter_map(Value::as_u64));
                    }
                    current.extend(serde_json::from_value::<Vec<usize>>(r["current"].clone())?)
                }
                Some("CONTRADICTION") => {
                    eprintln!("contradiction {} {}", r["failed_stage"], r["failed_at"])
                }
                _ => return Err(format!("unresolved: {}", r["reason"]).into()),
            }
        }
        eprintln!(
            "distinct current AT {}, supported total gaps {}, through 64: {:?}",
            current.len(),
            deltas.len(),
            deltas.range(..=64).collect::<Vec<_>>()
        );
        if before.len() <= 32 {
            eprintln!("supported parents {parents:?}");
        }
    }
    Ok(())
}
