//! Evaluate v6's portable JPN catalog. Share story/night/flag assignments
//! across all NPC definitions before taking the union of load costs.
use super::*;
use std::sync::OnceLock;
pub fn data() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../data/map-entry-at.json")).expect("bundled atlas")
    })
}
#[derive(Deserialize)]
struct Change {
    present: bool,
    story: Option<[i64; 3]>,
    span: Option<[i64; 2]>,
    quest: Option<[i64; 2]>,
    night: Option<bool>,
    #[serde(default)]
    flags: Map<String, bool>,
}
#[derive(Deserialize)]
struct Npc {
    sprite: bool,
    #[serde(default)]
    guest: bool,
    rules: Vec<Change>,
}
#[derive(Deserialize)]
struct Conditions {
    story: Option<[u8; 3]>,
    night: Option<bool>,
    #[serde(default)]
    flags: Map<String, bool>,
    #[serde(default)]
    inactive_quests: bool,
    #[serde(default)]
    uncollected: bool,
    spring: Option<usize>,
    mode: Option<String>,
}
fn progress([a, b, c]: [i64; 3]) -> i64 {
    1000 * a + 10 * b + c
}
fn pairs(npcs: &Map<String, Npc>, cfg: &Conditions) -> Set<(usize, usize)> {
    let mut missing = Set::new();
    let mut stories = Set::new();
    let mut nights = Set::from([cfg.night.unwrap_or(false)]);
    for c in npcs.values().flat_map(|n| &n.rules) {
        for k in c.flags.keys() {
            if !cfg.flags.contains_key(k) {
                missing.insert(k);
            }
        }
        if cfg.night.is_none() && c.night.is_some() {
            nights.insert(true);
        }
        if let Some(t) = c.story {
            stories.insert((Some(t), progress(t)));
        }
        if let Some([l, h]) = c.span {
            stories.extend([(None, l), (None, h + 1)])
        }
    }
    stories.insert((None, 0));
    if let Some(t) = cfg.story {
        let t = t.map(i64::from);
        stories = Set::from([(Some(t), progress(t))])
    }
    let mut out = Set::new();
    let mut flags = cfg.flags.clone();
    for bits in 0..1usize << missing.len() {
        for (i, &k) in missing.iter().enumerate() {
            flags.insert(k.clone(), bits & (1 << i) != 0);
        }
        for &(story, score) in &stories {
            for &night in &nights {
                let mut totals = Set::from([(0, 0)]);
                for npc in npcs.values() {
                    let (mut required, mut possible) = (false, false);
                    for c in &npc.rules {
                        if c.night.is_some_and(|n| n != night)
                            || c.story.is_some() && story != c.story
                            || c.span.is_some_and(|[a, b]| score < a || score > b)
                            || c.quest.is_some_and(|q| cfg.inactive_quests && q[1] != -1)
                            || c.flags.iter().any(|(k, b)| flags[k] != *b)
                        {
                            continue;
                        }
                        let uncertain = c.quest.is_some() && !cfg.inactive_quests;
                        if c.present {
                            possible = true;
                            required |= !uncertain
                        } else {
                            required = false;
                            possible &= uncertain
                        }
                    }
                    if possible {
                        let mut added = Set::new();
                        for &(n, s) in &totals {
                            if npc.guest {
                                added.extend([(n + 1, s), (n + 1, s + 1)])
                            } else {
                                added.insert((n + 1, s + usize::from(npc.sprite)));
                            }
                        }
                        if required && !npc.guest {
                            totals = added
                        } else {
                            totals.extend(added)
                        }
                    }
                }
                out.extend(totals)
            }
        }
    }
    out
}
pub fn load(step: &Value) -> Result<Value> {
    let cfg = read!(step, Conditions);
    let key = &step["key"];
    let maps = object(&data()["maps"])?;
    let row = maps
        .get(
            &key.as_str()
                .map(str::to_string)
                .unwrap_or_else(|| key.to_string()),
        )
        .or_else(|| maps.values().find(|r| r["key"] == *key))
        .ok_or("unknown map")?;
    if let Some(reason) = row.get("unresolved") {
        return Err(reason.to_string());
    }
    let mode = cfg.mode.as_deref().unwrap_or("normal");
    ensure!(
        matches!(mode, "normal" | "no_markers" | "npc_only")
            && cfg.spring.is_none_or(|n| n < 8)
            && cfg
                .flags
                .keys()
                .all(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit())),
        "invalid load conditions"
    );
    let npcs = read!(row,"npc",Map<String,Npc>,Map::new());
    let pairs = pairs(&npcs, &cfg);
    let mut markers = [0, 0];
    if mode == "normal" && row.get("markers").is_some() {
        let bounds = read!(row["markers"], [[usize; 2]; 8]);
        let limits = if let Some(i) = cfg.spring {
            &bounds[i..=i]
        } else {
            &bounds[..]
        };
        if cfg.uncollected {
            markers[0] = limits.iter().map(|r| r[0]).min().unwrap()
        }
        markers[1] = limits.iter().map(|r| r[1]).max().unwrap()
    }
    let containers = if mode == "npc_only" {
        0
    } else {
        read!(row["containers"], usize)
    };
    let draws: Set<_> = pairs
        .iter()
        .flat_map(|&(n, s)| (markers[0]..=markers[1]).map(move |m| containers + n + s + m))
        .collect();
    Ok(
        json!({"key":row["key"],"containers":containers,"npc_sprite_pairs":pairs,"markers":markers,"draws":draws}),
    )
}
pub fn route(v: &Value) -> Result<Value> {
    let mut totals = Set::from([0usize]);
    let mut loads = vec![];
    for step in array(&v["steps"])? {
        let row = load(step)?;
        let d = draws(&row["draws"])?;
        totals = totals
            .iter()
            .flat_map(|n| d.iter().map(move |x| n + x))
            .collect();
        loads.push(row)
    }
    ensure!(!loads.is_empty(), "empty route");
    Ok(json!({"loads":loads,"load_draws":totals}))
}
// Match the existing catalog's SHA-1 identity only. Not a signature check.
pub fn rom_id(b: &[u8]) -> String {
    let mut h = [
        0x67452301u32,
        0xefcdab89,
        0x98badcfe,
        0x10325476,
        0xc3d2e1f0,
    ];
    let (chunks, tail) = b.as_chunks::<64>();
    let mut pad = [0u8; 128];
    pad[..tail.len()].copy_from_slice(tail);
    pad[tail.len()] = 128;
    let len = if tail.len() < 56 { 64 } else { 128 };
    pad[len - 8..len].copy_from_slice(&(b.len() as u64 * 8).to_be_bytes());
    for block in chunks.iter().chain(pad[..len].as_chunks::<64>().0) {
        let mut words = [0u32; 80];
        for (i, w) in block.as_chunks::<4>().0.iter().enumerate() {
            words[i] = u32::from_be_bytes(*w)
        }
        for i in 16..80 {
            words[i] = (words[i - 3] ^ words[i - 8] ^ words[i - 14] ^ words[i - 16]).rotate_left(1)
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in words.into_iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5a827999),
                20..40 => (b ^ c ^ d, 0x6ed9eba1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let next = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(w);
            (a, b, c, d, e) = (next, a, b.rotate_left(30), c, d)
        }
        for (v, x) in h.iter_mut().zip([a, b, c, d, e]) {
            *v = v.wrapping_add(x)
        }
    }
    h.map(|x| format!("{x:08x}")).concat()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_visit() {
        let steps: Value =
            serde_json::from_str(include_str!("../examples/shrine-loads.json")).unwrap();
        assert_eq!(
            route(&json!({"steps":steps})).unwrap()["load_draws"],
            json!([32])
        );
        assert_eq!(rom_id(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d")
    }
    #[test]
    fn all_maps() {
        for (k, row) in data()["maps"].as_object().unwrap() {
            if row.get("unresolved").is_none() {
                assert_eq!(
                    load(&json!({"key":k})).unwrap()["draws"],
                    row["load_draws"],
                    "{k}"
                )
            }
        }
    }
}
