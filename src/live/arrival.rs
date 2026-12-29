//! Private arrival cut; never relabel the last F06 observation as a hall entry.
use super::*;
impl Online {
    fn walk_arrival(&mut self, rom: &Rom) -> Result<(Value, Option<Bits>)> {
        let exterior = self.exterior.ok_or("missing_exterior_entry")?;
        let model = Model::new(
            &self.tape,
            &self.z,
            &rom.rules,
            Some(&rom.motion),
            read!(self.c.cfg, "high", bool, false),
            self.c.budget,
        );
        let mut paths = vec![];
        let mut parents = Map::<usize, Bits>::new();
        let mut links = Map::<_, Bits>::new();
        let mut count = 0;
        for lane in &self.lanes {
            let rows = self
                .graph
                .join(&model, &lane.rows, &lane.pending, lane.player.p, &[])?;
            ensure!(!rows.is_empty(), "missing_exit_support");
            count += rows.len();
            ensure!(count <= self.c.budget, "branch_budget");
            for ((y, d), b) in self.graph.cut_widths(&rows)? {
                *parents.entry(d).or_default() |= &b;
                if lane.sources.is_empty() {
                    *links.entry((None, y, d)).or_default() |= b;
                    continue;
                }
                let mut supported = Bits::ZERO;
                for (_, mask, gap) in &lane.sources {
                    let valid = &b & (mask << (gap + y));
                    if !valid.is_zero() {
                        *links.entry((Some(*gap), y, d)).or_default() |= &valid;
                        supported |= valid
                    }
                }
                ensure!(supported == b, "missing F05 support")
            }
            paths.push(Lane {
                rows,
                ..lane.clone()
            })
        }
        let mut proof = inspect(&self.c, "F06", &paths)?;
        proof["exterior_pts"] = json!(exterior);
        proof["load_steps"] = json!(
            array(&atlas::data()["first_shrine"]["loads"])?
                .iter()
                .map(|x| json!({"key":x["key"],"draws":x["draws"]}))
                .collect::<Vec<_>>()
        );
        proof["pending_updates"] = json!(paths.iter().map(|l| l.pending.len()).collect::<Set<_>>());
        let size: usize = links.values().map(Bits::count).sum();
        proof["link_count"] = json!(size);
        proof["links"] = Value::Null;
        if size <= 64 {
            let mut details = vec![];
            for ((gap, y, d), bits) in links {
                for a in bits.numbers() {
                    details.push(json!({"f05_end":gap.map(|g|a-y-g),"gap":gap,"f06_entry":a-y,"observed":a,"pending":d,"tail":a+d}))
                }
            }
            proof["links"] = details.into()
        }
        proof["pending"] = json!(
            parents
                .iter()
                .map(|(d, b)| json!({"draws":d,"count":b.count(),"previous":b.compact()}))
                .collect::<Vec<_>>()
        );
        let tail = union(parents.iter().map(|(d, b)| b << *d));
        proof["tail_values"] = tail.compact();
        proof["min_modeled_with_loads"] =
            json!(tail.numbers()[0] + draws(&proof["load_draws"])?[0]);
        if proof["after_tail_draws"].is_null() {
            return Ok((proof, None));
        }
        let mut entry = Bits::ZERO;
        for d in draws(&proof["after_tail_draws"])? {
            entry |= self.tape.shift(&tail, d)?
        }
        Ok((proof, Some(entry)))
    }
    pub(super) fn arrival(&mut self, rom: &Rom) -> Result<Value> {
        let mut report = json!({"observation_pts":self.last,"previous_count":self.bits.count()});
        let result = self.predict(rom, &mut report);
        report["status"] = json!(result.unwrap_or_else(|e| e));
        Ok(report)
    }
    fn predict(&mut self, rom: &Rom, r: &mut Value) -> Result<String> {
        ensure!(
            !self.blocked && self.name == "F06" && !self.lanes.is_empty(),
            "unresolved_observations"
        );
        let entry = if self.c.cfg.get("walk_proof").is_some() {
            r["certified"] = false.into();
            let mark = self.graph.0.len();
            let result = self.walk_arrival(rom);
            self.graph.0.truncate(mark);
            let (proof, entry) = result?;
            r["first_shrine"] = proof;
            let Some(entry) = entry else {
                return Ok(text(&r["first_shrine"]["status"])?.into());
            };
            r["entry_values"] = entry.compact();
            entry
        } else {
            let spec = self
                .config
                .get("to_shrine")
                .ok_or("unknown_entry_consumption")?;
            let mut entry = Bits::ZERO;
            for d in draws(spec)? {
                entry |= self.tape.shift(&self.bits, d)?
            }
            entry
        };
        r["entry_count"] = json!(entry.count());
        let plans = shrine::plans(rom, &self.config)?;
        ensure!(!plans.is_empty(), "no_control_domain");
        let zone = rom.zone(7402)?;
        let mut trials = vec![];
        for (name, trace) in plans {
            let mut trial = shrine::first_spawn(&self.tape, &entry, &zone, &trace)?;
            trial.as_object_mut().unwrap().remove("births");
            trial["name"] = name.into();
            trials.push(trial)
        }
        let best = trials.iter().filter_map(|x| x["worst_ms"].as_i64()).min();
        r["fastest"] = json!(
            trials
                .iter()
                .filter(|v| best.is_some() && v["worst_ms"].as_i64() == best)
                .map(|v| &v["name"])
                .collect::<Vec<_>>()
        );
        let status = if best.is_some() {
            "conditional"
        } else if trials
            .iter()
            .any(|t| t["misses"] == 0 && (t["pending"] != 0 || t["unsupported"] != 0))
        {
            "unresolved_first_birth"
        } else {
            "no_common_first_birth"
        };
        r["trials"] = trials.into();
        Ok(status.into())
    }
}
