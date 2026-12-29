//! Disjoint evidence and shared pickup clock (consumers, route_floor, pickup_timer).
use super::*;
use rom::Profiles;
pub fn floor(v: &Value) -> Result<usize> {
    let mut total = read!(v["lower"], usize);
    let mut last = -1.;
    for e in array(&v["episodes"])? {
        let a = read!(e["start"], f64);
        let b = read!(e["end"], f64);
        ensure!(
            e["origin"] == v["origin"] && !text(&e["reason"])?.is_empty() && last <= a && a < b,
            "missing or overlapping evidence"
        );
        last = b;
        let births = read!(e, "distinct_births", usize, 0);
        ensure!(
            births == 0 || e["empty_start"] == true,
            "cannot count carried actors"
        );
        let extra = read!(e, "other_required", usize, 0);
        total = total
            .checked_add(births.checked_mul(2).ok_or("floor overflow")?)
            .and_then(|x| x.checked_add(extra))
            .ok_or("floor overflow")?;
    }
    Ok(total)
}
// Subset DP: each bit in a mask is the second draw of a disjoint pair.
fn unordered(start: usize, masks: &[Bits], reverse: bool) -> Result<usize> {
    ensure!(masks.len() <= 20, "episode_budget");
    let mut dp = vec![start; 1 << masks.len()];
    for subset in 1..dp.len() {
        let mut best = None;
        for (j, m) in masks.iter().enumerate() {
            if subset & (1 << j) == 0 {
                continue;
            }
            let edge = dp[subset ^ (1 << j)];
            let candidate = if reverse {
                (m & Bits::ones(edge + 1)).bits().checked_sub(3)
            } else {
                (edge + 2..m.bits()).find(|&x| m.bit(x))
            };
            if let Some(x) = candidate {
                let old = best.unwrap_or(x);
                best = Some(if reverse { x.max(old) } else { x.min(old) })
            }
        }
        dp[subset] = best.ok_or("incomplete tape or inconsistent observations")?
    }
    Ok(*dp.last().unwrap())
}
fn pair_mask(t: &Tape, rom: &Rom, id: usize, sp: usize) -> Result<Bits> {
    if sp == 0 {
        return Ok(t.all.minus(&Bits::ones(2)));
    }
    let groups = rom.groups.get(&id).ok_or("no encounter groups")?;
    let mut result = Bits::ZERO;
    let mut tried = Set::new();
    for attr in 0..256 {
        for tod in 0..=1 {
            let gs = eligible(groups, attr, tod);
            for (k, g) in gs.iter().enumerate() {
                if tried.insert((gs.len(), k, g.id)) {
                    result |= (&*t.scaled(gs.len(), k, k + 1) << 1) & t.species(g, sp)
                }
            }
        }
    }
    ensure!(!result.is_zero(), "species unavailable in zone");
    Ok(result)
}
fn analyze(rom: &Rom, v: &Value) -> Result<Value> {
    let [mut lo, hi] = read!(v["initial"], [usize; 2]);
    ensure!(
        lo <= hi && hi <= 3000 && !text(&v["origin"])?.is_empty(),
        "invalid initial AT or origin"
    );
    let loads = read!(v, "loads", bool, false);
    let atlas = read!(v, "atlas_loads", bool, false);
    if atlas {
        ensure!(
            !loads && atlas::data()["rom_sha1"] == rom.sha1,
            "atlas ROM mismatch or duplicate loads"
        )
    }
    let tape = Tape::new(
        seed(&v["seed"])?,
        (hi + 1024).max(read!(v, "tape_cap", usize, 0)),
    )?;
    let mut last = read!(v["start"], f64);
    let end = read!(v["end"], f64);
    let (mut lower, mut simple) = (lo, 0);
    let mut rows = vec![];
    let mut steps = vec![];
    let mut cache = Map::new();
    for e in array(&v["episodes"])? {
        let id = read!(e["zone"], usize);
        let key = rom.keys.get(&id).ok_or("unknown map")?;
        ensure!(
            !text(&e["reason"])?.is_empty()
                && !(e.get("load").is_some() && e.get("seen").is_some()),
            "expected reason and separate load or sightings"
        );
        let offset = if (loads || atlas) && (e.get("load").is_some() || e["load_on_entry"] == true)
        {
            if atlas {
                draws(&atlas::load(&json!({"key":id}))?["draws"])?[0]
            } else {
                rom.containers(key)?
            }
        } else {
            0
        };
        let before = lower;
        let default = json!([[e["load"]]]);
        let seen = array(e.get("seen").unwrap_or(&default))?;
        ensure!(!seen.is_empty(), "missing observations");
        let mut counts = Vec::<(usize, usize)>::new();
        let mut masks = vec![];
        for row in seen {
            let (time, ids) = array(row)?.split_first().ok_or("missing time")?;
            let pts = read!(time, f64);
            ensure!(last < pts && pts < end, "overlapping episodes");
            last = pts;
            let mut frame = Map::<usize, usize>::new();
            for x in ids {
                let sp = read!(x, usize);
                ensure!(
                    sp != 0 || seen.len() == 1,
                    "unresolved cross-frame identity"
                );
                let n = frame.entry(sp).or_default();
                *n += 1;
                if let Some(pair) = counts.iter_mut().find(|pair| pair.0 == sp) {
                    pair.1 = pair.1.max(*n)
                } else {
                    counts.push((sp, *n))
                }
            }
            let mut required = vec![];
            masks.clear();
            for &(sp, n) in &counts {
                if let std::collections::btree_map::Entry::Vacant(k) = cache.entry((id, sp)) {
                    k.insert(pair_mask(&tape, rom, id, sp)?);
                }
                for _ in 0..n {
                    required.push(sp);
                    masks.push(cache[&(id, sp)].clone())
                }
            }
            lower = unordered(before + offset, &masks, false)?;
            rows.push(json!({"pts":time,"map":key,"required":required,"episode_load":offset,"lower":lower,"reason":e["reason"]}))
        }
        simple += offset + 2 * masks.len();
        steps.push((offset, masks))
    }
    let mut blocks = vec![];
    let mut gain = usize::MAX;
    while lo <= hi {
        let mut finish = lo;
        for (d, m) in &steps {
            finish = unordered(finish + d, m, false)?
        }
        let mut right = finish;
        for (d, m) in steps.iter().rev() {
            right = unordered(right, m, true)?
                .checked_sub(*d)
                .ok_or("inverse lost witness")?
        }
        ensure!(right >= lo, "inverse lost witness");
        right = right.min(hi);
        blocks.push([lo, right, finish]);
        gain = gain.min(finish - right);
        lo = right + 1
    }
    let mut report = json!({"origin":v["origin"],"seed":v["seed"],"initial":v["initial"],"until":v["end"],
        "successful_loads":loads||atlas,"rows":rows,"draw_count_only":simple,"lower":lower,
        "minimum_gain":gain,"intervals":blocks,"certified":false});
    if atlas {
        report["load_source"] = json!("atlas");
        report["rom_sha1"] = json!(rom.sha1)
    }
    Ok(report)
}
fn bounds(v: &Value) -> Result<[i64; 2]> {
    let x = read!(v, [i64; 2]);
    ensure!(
        0 <= x[0] && x[0] <= x[1] && x[1] <= 1 << 48,
        "invalid millisecond bounds"
    );
    Ok(x)
}
pub fn quiet(p: &Profiles, v: &Value) -> Result<Value> {
    ensure!(
        v["history"] == "new_game_no_pickups_or_reload" && !p.is_empty(),
        "expected new-game history and profiles"
    );
    let fields: Set<_> = object(v)?
        .keys()
        .map(String::as_str)
        .filter(|s| !matches!(*s, "history" | "untracked_ms" | "max_calls"))
        .collect();
    let [lo, hi] = if fields == Set::from(["effective_ms"]) {
        bounds(&v["effective_ms"])?
    } else {
        ensure!(
            fields == Set::from(["elapsed_ms", "loss_ms"]),
            "ambiguous timer"
        );
        let [a, b] = bounds(&v["elapsed_ms"])?;
        let [x, y] = bounds(&v["loss_ms"])?;
        ensure!(b >= x, "invalid effective bounds");
        [(a - y).max(0), b - x]
    };
    let reserve = read!(v["untracked_ms"], i64);
    let cap = read!(v["max_calls"], Option<i64>);
    ensure!(
        (0..=1 << 48).contains(&reserve)
            && cap.is_none_or(|n| n >= 0 && n.saturating_mul(50) >= lo),
        "invalid pickup limits"
    );
    let mut last = Map::from([(60, 99)]);
    for (&i, &[period, min, max]) in p {
        ensure!(
            (1..98).contains(&i) && period > 0 && 0 <= min && min <= max,
            "invalid ordinary pickup profile"
        );
        if min < max {
            let a = last.entry(period).or_default();
            *a = (*a).max(i as i64)
        }
    }
    let error = lo.min(cap.unwrap_or(lo)) / 500;
    let latest = ((lo + error) / 60000).min(lo / 59979);
    let (mut left, mut right) = (0, i64::MAX);
    for (period, index) in last {
        let prev = latest / period * period;
        let late = prev * 60050;
        let early = (prev + period) * 60000;
        let mut end = (late * 500 / 499).min(prev * 60075);
        let mut begin = ((early * 500 + 500) / 501).max((prev + period) * 59979);
        if let Some(n) = cap {
            end = end.min(late + n / 500);
            begin = begin.max(early - n / 500)
        }
        left = left.max(end + index * 50 + 1);
        right = right.min(begin - 1)
    }
    if lo < left || hi + reserve > right {
        return Ok(json!({"status":"pickup_clock_unresolved","start_ms":[lo,hi]}));
    }
    Ok(
        json!({"status":"excluded","start_ms":[lo,hi],"untracked_ms":reserve,"quiet_ms":[left,right],"safe_for_ms":right-hi-reserve}),
    )
}
#[derive(Clone, Deserialize, Serialize)]
pub struct Sweep {
    #[serde(default = "minute")]
    pub seconds: f32,
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub sweep: i64,
    #[serde(default)]
    pub window_start: i64,
}
fn minute() -> f32 {
    60.
}
impl Sweep {
    pub fn tick(
        &mut self,
        p: &Profiles,
        ms: i64,
        full: Option<bool>,
        special: Option<&Value>,
    ) -> Result<Vec<usize>> {
        ensure!(ms >= 0 && self.index < 100, "invalid pickup call");
        let current = self.seconds + (ms as f64 / 1000.) as f32;
        let i = self.index;
        if current < 60. && i == 0 {
            self.seconds = current;
            return Ok(vec![0]);
        }
        let s = self.sweep;
        ensure!(
            0 <= self.window_start
                && self.window_start <= s
                && s <= 30.max(self.window_start.saturating_add(29)),
            "pickup_history"
        );
        let d = if i >= 98 {
            if s % 60 != 0 {
                vec![0]
            } else {
                draws(special.ok_or("explicit special slots required")?)?
            }
        } else if let Some(&[period, min, max]) = p.get(&i) {
            if s == 0 {
                vec![2]
            } else if min == max || s % period != 0 || full == Some(true) {
                vec![0]
            } else if full == Some(false) {
                vec![2]
            } else {
                vec![0, 2]
            }
        } else {
            vec![0]
        };
        self.seconds = if current >= 60. { 0. } else { current };
        self.index = (i + 1) % 100;
        if self.index == 0 {
            self.sweep += 1
        }
        Ok(d)
    }
}
pub fn query(rom: &Rom, v: &Value) -> Result<Value> {
    let data = v.get("data").unwrap_or(v);
    match text(&v["op"])? {
        "entry_floor" => Ok(json!(floor(data)?)),
        "route_floor" => analyze(rom, data),
        "pickup_timer" => {
            let mut timer = data.clone();
            for k in ["op", "spring"] {
                timer.as_object_mut().ok_or("missing timer")?.remove(k);
            }
            quiet(&rom.profiles(read!(v, "spring", usize, 0))?, &timer)
        }
        _ => {
            let p = rom.profiles(read!(data["spring"], usize))?;
            let mut clock = read!(data["initial"], Sweep);
            let mut last = -1.;
            let mut events = vec![];
            for call in array(&data["calls"])? {
                let t = read!(call["pts"], f64);
                if t <= last {
                    return Err("unordered pickup calls".into());
                }
                last = t;
                let d = clock.tick(
                    &p,
                    read!(call["effective_ms"], i64),
                    read!(call["full"], Option<bool>),
                    call.get("special"),
                )?;
                if d != [0] {
                    events.push((t, d))
                }
            }
            Ok(json!({"events":events,"clock":clock}))
        }
    }
}
