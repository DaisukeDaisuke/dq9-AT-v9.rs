//! The solver owns both sides of a contact. Only new 10 Hz observations
//! cross the worker boundary; there is no API for supplying a parent mask.
use super::*;

#[derive(Default)]
pub(crate) struct Chain {
    before: Vec<usize>,
    source: &'static str,
    contact: Option<i64>,
    clip: Return,
    last: Option<i64>,
    gap: Option<usize>,
    paused: bool,
    failed: Option<String>,
}
impl Chain {
    pub(crate) fn from_hall(h: &Value) -> Self {
        if h["stop"]["kind"] == "battle" {
            for source in ["tracked", "online"] {
                let trial = &h[source];
                if trial["status"] == "SUPPORTED"
                    && let Ok(before) =
                        serde_json::from_value::<Vec<usize>>(trial["current"].clone())
                    && !before.is_empty()
                {
                    return Self {
                        before,
                        source,
                        contact: h["stop"]["f"].as_i64(),
                        ..Default::default()
                    };
                }
            }
        }
        Self::default()
    }
    fn append(&mut self, v: &Value, gap: usize) -> Result<()> {
        ensure!(
            Some(read!(v["contact_f"], i64)) == self.contact && !self.before.is_empty(),
            "missing_battle_support"
        );
        ensure!(*self.gap.get_or_insert(gap) == gap, "changed_return_window");
        for row in array(&v["frames"])? {
            let f = read!(row["f"], i64);
            ensure!(
                (0..1 << 52).contains(&f)
                    && f % 3 == 0
                    && f > self.contact.unwrap()
                    && self.last.is_none_or(|prev| f == prev + 3),
                "capture_cadence"
            );
            self.last = Some(f);
            match row["map"].as_str() {
                Some("D04M02") => self.clip.push(f, row, row["check"] == true)?,
                None | Some("dark") if !self.clip.cues.is_empty() => self.paused = true,
                _ => return Err("interrupted_return".into()),
            }
        }
        Ok(())
    }
    fn solve(
        &self,
        rom: &Rom,
        seed: u32,
        start: f64,
        scale: i64,
        gap: usize,
        out: &mut Value,
    ) -> Result<Vec<usize>> {
        let clip = &self.clip;
        let &end = clip.samples.keys().last().ok_or("missing_return_pin")?;
        out["f"] = end.into();
        out["through"] = (start + end as f64 / 30.).into();
        out["conditional_pause"] = self.paused.into();
        ensure!(!clip.checks.is_empty(), "no_repeated_hall_match");
        let z = rom.zone(7402)?;
        let paths = clip.paths(rom, &z, scale)?;
        let cap = self.before.iter().max().ok_or("missing_battle_support")? + gap + 10000;
        let tape = Tape::new(seed, cap)?;
        let model = Model::new(&tape, &z, &rom.rules, Some(&rom.motion), false, 16384);
        let mut initial = Bits::ZERO;
        for &a in &self.before {
            initial |= &window([a, a + gap])?;
        }
        out["entry"] = initial.count().into();
        let mut current = Set::new();
        let mut returned = Set::new();
        let mut deltas = Set::new();
        // Each trajectory keeps all clock cells and the entire prefix. A
        // failed budget in any lane invalidates the union, unlike a conflict.
        for path in paths.chunks(1) {
            let report = clip.probe(start, &model, path, &self.before, gap)?;
            match report["status"].as_str() {
                Some("CONTRADICTION") => continue,
                Some("SUPPORTED") => {}
                _ => {
                    return Err(report["reason"]
                        .as_str()
                        .unwrap_or("interrupted_return")
                        .into());
                }
            }
            let cut = array(&report["cuts"])?.last().ok_or("missing final cut")?;
            ensure!(cut["f"] == end, "incomplete_return");
            let retro = &cut["retrospective"];
            current.extend(read!(report["current"], Vec<usize>));
            returned.extend(read!(retro["return"]["values"], Vec<usize>));
            deltas.extend(read!(retro["battle"]["widths"], Vec<usize>));
            // Observations are common to the paths, predictions are not.
            // Do not publish the last path's predictions as a union.
            if out["labels"].is_null() {
                out["labels"] = array(&cut["labels"])?
                    .iter()
                    .map(|l| json!({"track":l["track"], "observed":l["observed"]}))
                    .collect::<Vec<_>>()
                    .into();
            }
        }
        out["return_count"] = returned.len().into();
        out["delta_count"] = deltas.len().into();
        out["deltas"] = json!(deltas);
        Ok(current.into_iter().collect())
    }
    pub(crate) fn update(
        &mut self,
        rom: &Rom,
        seed: Option<u32>,
        start: f64,
        scale: i64,
        v: &Value,
    ) -> Result<Value> {
        let gap = read!(v["gap"], usize);
        ensure!(matches!(gap, 64 | 256 | 1024), "invalid return window");
        let next = read!(v["next_f"], Option<i64>);
        let mut out = json!({"conditional":true,"certified":false,"offline":true,"parents":self.before.len(),"source":self.source,"gap":gap});
        let result = (|| {
            let seed = seed.ok_or("missing_seed")?;
            if let Some(e) = &self.failed {
                return Err(e.clone());
            }
            if let Err(e) = self.append(v, gap) {
                self.failed = Some(e.clone());
                return Err(e);
            }
            if let Some(f) = next {
                ensure!(
                    self.last.is_some_and(|last| last + 3 == f),
                    "capture_cadence"
                );
            }
            self.solve(rom, seed, start, scale, gap, &mut out)
        })();
        match result {
            Ok(current) => {
                out["status"] = json!(if current.is_empty() {
                    "CONTRADICTION"
                } else {
                    "SUPPORTED"
                });
                out["count"] = current.len().into();
                out["current"] = json!(current);
                if let Some(f) = next {
                    *self = Self {
                        before: current,
                        contact: Some(f),
                        source: self.source,
                        ..Default::default()
                    };
                }
            }
            Err(e) => {
                if next.is_some() {
                    *self = Self::default();
                }
                out["status"] = json!("UNRESOLVED");
                out["reason"] = e.into();
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_matching_contact_and_unbroken_sample_grid() {
        let h = json!({"stop":{"kind":"battle","f":3},"tracked":{"status":"SUPPORTED","current":[7]},"online":{"status":"SUPPORTED","current":[9]}});
        let mut c = Chain::from_hall(&h);
        assert_eq!(c.before, [7]);
        let mut req =
            json!({"contact_f":6,"frames":[{"map":"D04M02","f":36,"pin":[2,3],"spots":[]}]});
        assert_eq!(c.append(&req, 64).unwrap_err(), "missing_battle_support");
        req["contact_f"] = json!(3);
        c.append(&req, 64).unwrap();
        req["frames"][0]["f"] = json!(42);
        assert_eq!(c.append(&req, 64).unwrap_err(), "capture_cadence");
        let mut h = h;
        h["tracked"]["status"] = json!("CONTRADICTION");
        assert_eq!(Chain::from_hall(&h).before, [9]);
        h["stop"]["kind"] = json!("exit");
        assert!(Chain::from_hall(&h).before.is_empty());
    }
}
