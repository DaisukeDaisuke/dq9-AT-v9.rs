//! JPN data readers. Only retain resources needed by the solver, never the ROM.
use super::*;
use std::borrow::Cow;
pub mod maps;
pub mod renderer;
type Files<'a> = Map<String, &'a [u8]>;
fn slice(b: &[u8], i: usize, n: usize) -> Result<&[u8]> {
    b.get(i..i.saturating_add(n))
        .ok_or_else(|| format!("truncated ROM data ({i}+{n} of {})", b.len()))
}
fn byte(b: &[u8], i: usize) -> Result<usize> {
    Ok(*b.get(i).ok_or("truncated ROM")? as usize)
}
fn u16at(b: &[u8], i: usize) -> Result<usize> {
    Ok(u16::from_le_bytes(slice(b, i, 2)?.try_into().unwrap()) as usize)
}
fn word(b: &[u8], i: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(slice(b, i, 4)?.try_into().unwrap()) as usize)
}
fn file<'a>(m: &Files<'a>, k: &str) -> Result<&'a [u8]> {
    m.get(k)
        .copied()
        .ok_or_else(|| format!("missing ROM resource: {k}"))
}
fn directory<'a>(names: &[u8], fat: &[u8], data: &'a [u8]) -> Result<Files<'a>> {
    let mut out = Map::new();
    let mut seen = Set::new();
    let mut pending = vec![(0, String::new())];
    while let Some((id, path)) = pending.pop() {
        ensure!(seen.insert(id) && path.len() < 1024, "invalid directory");
        let mut p = word(names, 8 * id)?;
        let mut j = u16at(names, 8 * id + 4)?;
        loop {
            let n = byte(names, p)?;
            if n == 0 || n == 255 {
                break;
            }
            p += 1;
            let name = String::from_utf8_lossy(slice(names, p, n & 127)?);
            p += n & 127;
            if n & 128 != 0 {
                pending.push((u16at(names, p)? & 4095, format!("{path}{name}/")));
                p += 2
            } else {
                let a = word(fat, j * 8)?;
                let b = word(fat, j * 8 + 4)?;
                out.insert(
                    format!("{path}{name}"),
                    data.get(a..b).ok_or("bad file offset")?,
                );
                j += 1
            }
        }
    }
    Ok(out)
}
fn nitro(b: &[u8]) -> Result<Files<'_>> {
    directory(
        slice(b, word(b, 64)?, word(b, 68)?)?,
        slice(b, word(b, 72)?, word(b, 76)?)?,
        b,
    )
}
fn narc(b: &[u8]) -> Result<Files<'_>> {
    ensure!(b.starts_with(b"NARC"), "invalid NARC");
    let mut p = 16;
    let mut blocks = Map::new();
    while p < b.len() {
        let size = word(b, p + 4)?;
        ensure!(size >= 8, "invalid NARC block");
        blocks.insert(
            String::from_utf8_lossy(slice(b, p, 4)?).to_string(),
            slice(b, p + 8, size - 8)?,
        );
        p += size
    }
    directory(
        file(&blocks, "BTNF")?,
        file(&blocks, "BTAF")?.get(4..).ok_or("bad FAT")?,
        file(&blocks, "GMIF")?,
    )
}
fn unpack(b: &[u8], nds: bool) -> Result<Vec<u8>> {
    let header = word(b, 0)?;
    let (kind, len) = if nds {
        (1, header >> 8)
    } else {
        (header & 7, header >> 3)
    };
    ensure!(len <= 16 << 20, "invalid compressed size");
    let mut out = Vec::with_capacity(len);
    let mut p = 4;
    match kind {
        0 => return Ok(slice(b, 4, len)?.to_vec()),
        1 => {
            while out.len() < len {
                let flag = byte(b, p)?;
                p += 1;
                for k in 0..8 {
                    if out.len() == len {
                        break;
                    }
                    let x = byte(b, p)?;
                    p += 1;
                    if flag & (128 >> k) == 0 {
                        out.push(x as u8)
                    } else {
                        let d = 1 + ((x & 15) << 8) + byte(b, p)?;
                        p += 1;
                        ensure!(d <= out.len(), "invalid LZ distance");
                        for _ in 0..((x >> 4) + 3).min(len - out.len()) {
                            out.push(out[out.len() - d])
                        }
                    }
                }
            }
        }
        2 | 3 => {
            let tree = slice(b, p, 2 * (byte(b, p)? + 1))?;
            p += tree.len();
            let mut node = 1;
            let mut half = None;
            while out.len() < len {
                let bits = word(b, p)?;
                p += 4;
                for j in (0..32).rev() {
                    let bit = (bits >> j) & 1;
                    let k = byte(tree, node)?;
                    node = (node & !1) + ((k & 63) + 1) * 2 + bit;
                    if k & (128 >> bit) != 0 {
                        let x = byte(tree, node)? as u8;
                        node = 1;
                        if kind == 3 {
                            out.push(x)
                        } else if let Some(lo) = half.take() {
                            out.push(lo | (x << 4))
                        } else {
                            half = Some(x)
                        }
                        if out.len() == len {
                            break;
                        }
                    }
                }
            }
        }
        4 => {
            while out.len() < len {
                let x = byte(b, p)?;
                p += 1;
                if x < 128 {
                    out.extend_from_slice(slice(b, p, x + 1)?);
                    p += x + 1
                } else {
                    out.resize(out.len() + 3 + (x & 127), byte(b, p)? as u8);
                    p += 1
                }
            }
        }
        _ => return Err("unsupported GP2 compression".into()),
    }
    out.truncate(len);
    Ok(out)
}
fn gp2(b: &[u8]) -> Result<Map<String, Vec<u8>>> {
    ensure!(b.starts_with(b"GPC2"), "bad GP2");
    let count = u16at(b, 4)? & 4095;
    let first = 4 * u16at(b, 10)?;
    let mid = 4 * u16at(b, 8)?;
    let tree = unpack(b.get(4 * u16at(b, 6)?..mid).ok_or("GP2 info")?, false)?;
    let names = unpack(b.get(mid..first).ok_or("GP2 names")?, false)?;
    let mut rows = vec![];
    for i in 0..count {
        rows.push((
            word(&tree, 12 * i + 4)? & 0xffffff,
            word(&tree, 12 * i + 8)? & 0xffffff,
        ))
    }
    rows.sort_by_key(|r| r.0);
    let mut out = Map::new();
    let mut size = 0;
    for ((pos, n), name) in rows.into_iter().zip(names.split(|x| *x == 0)) {
        let raw = slice(b, first + 4 * pos, n)?;
        let bytes = if word(b, 16)? & 0x10000000 == 0 {
            unpack(raw, false)?
        } else {
            raw.to_vec()
        };
        size += bytes.len();
        ensure!(size <= 32 << 20, "GP2 expansion limit");
        out.insert(String::from_utf8_lossy(name).to_string(), bytes);
    }
    Ok(out)
}
fn nodes(b: &[u8]) -> Result<Vec<Node>> {
    let mut p = (0..b.len().saturating_sub(7))
        .step_by(4)
        .find(|&i| word(b, i) == Ok(0x01010068))
        .ok_or("missing node tag")?;
    let count = word(b, p + 4)?;
    p += 8;
    let mut nodes = vec![];
    let mut ids = Map::new();
    for i in 0..count {
        ensure!(word(b, p)? == 0xa5050064, "bad node record");
        let id = word(b, p + 8)?;
        ensure!(ids.insert(id, i).is_none(), "duplicate node");
        let mut xyz = [0; 3];
        for (j, x) in xyz.iter_mut().enumerate() {
            *x = f32::from_bits(word(b, p + 16 + 4 * j)? as u32) as i64
        }
        nodes.push(Node {
            id,
            attr: byte(b, p + 12)?,
            flags: byte(b, p + 13)?,
            xyz,
            adj: vec![],
        });
        p += 28
    }
    ensure!(
        word(b, p)? == 0xff000069 && word(b, p + 4)? == 0x0101006a,
        "bad edge header"
    );
    let n = word(b, p + 8)?;
    p += 12;
    for _ in 0..n {
        ensure!(word(b, p)? == 0x15030065, "bad edge record");
        let a = *ids.get(&word(b, p + 4)?).ok_or("unknown node")?;
        let c = *ids.get(&word(b, p + 8)?).ok_or("unknown node")?;
        nodes[a].adj.push(c);
        nodes[c].adj.push(a);
        p += 16
    }
    Ok(nodes)
}
fn records(b: &[u8], mut f: impl FnMut(usize, &[u8]) -> Result<()>) -> Result<()> {
    let mut p = 16;
    while p + 4 <= b.len() {
        let tag = word(b, p)?;
        if tag == 0xffffffff {
            break;
        }
        let n = 4 + 4 * ((tag >> 16) & 255);
        f(tag & 65535, slice(b, p, n)?)?;
        p += n
    }
    Ok(())
}
fn encounters(b: &[u8]) -> Result<Map<usize, Vec<Group>>> {
    let mut out = Map::<usize, Vec<Group>>::new();
    let mut id = 0;
    records(b, |op, r| {
        match op {
            105 => id = word(r, 8)? & 65535,
            104 => out.entry(id).or_default().push(Group {
                id: word(r, 4)?,
                tod: 0,
                delay: 0,
                attr: 0,
                entries: vec![],
            }),
            102 | 103 => {
                if let Some(g) = out.get_mut(&id).and_then(|gs| gs.last_mut()) {
                    let v = word(r, 4)?;
                    if op == 102 {
                        g.tod = v & 7;
                        g.attr = v >> 13 & 255;
                        g.delay = 7 - ((v >> 21) & 15) as i64
                    } else {
                        g.entries.push((v & 4095, v >> 12 & 7))
                    }
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(out)
}
fn motion(b: &[u8]) -> Result<Motion> {
    let arm = slice(b, word(b, 32)?, word(b, 44)?)?;
    let n = arm.len();
    ensure!(n >= 8, "missing arm9");
    let tail = word(arm, n - 8)?;
    let extra = word(arm, n - 4)?;
    ensure!(
        extra < 16 << 20 && (8..=11).contains(&(tail >> 24)) && (tail & 0xffffff) <= n,
        "bad BLZ"
    );
    let start = n - (tail & 0xffffff);
    let mut src = n.checked_sub(tail >> 24).ok_or("bad header")?;
    let mut dst = n + extra;
    let mut out = arm.to_vec();
    out.resize(dst, 0);
    while dst > start {
        ensure!(src > 0, "BLZ underflow");
        src -= 1;
        let flags = out[src];
        for i in 0..8 {
            if dst <= start {
                break;
            }
            ensure!(src >= 2, "truncated BLZ");
            if flags & (128 >> i) == 0 {
                src -= 1;
                dst -= 1;
                out[dst] = out[src]
            } else {
                src -= 2;
                let a = out[src + 1] as usize;
                let d = ((a & 15) << 8) + out[src] as usize + 3;
                ensure!(
                    dst - start >= (a >> 4) + 3 && dst + d <= out.len(),
                    "bad BLZ distance"
                );
                for _ in 0..(a >> 4) + 3 {
                    dst -= 1;
                    out[dst] = out[dst + d]
                }
            }
        }
    }
    let mut m = Motion::default();
    for i in 0..4096 {
        let p = 0xe955c + 4 * i;
        m.table.push([
            u16at(&out, p)? as i16 as i64,
            0,
            u16at(&out, p + 2)? as i16 as i64,
        ])
    }
    for j in 0..129 {
        m.atan.push(u16at(&out, 0xed55c + 2 * j)? as i16 as i64)
    }
    for i in 0..8 {
        m.dpad.push(word(&out, 0xe8150 + i * 4)? as i32 as i64)
    }
    ensure!(
        m.table[0] == [0, 0, Q] && m.atan[128] == 3217 && m.dpad[..4] == [12868, 0, 19302, 6434],
        "expected JPN motion tables"
    );
    Ok(m)
}
// Only ASCII resource keys are used; display strings are not decoded.
struct Args<'a> {
    words: &'a [u8],
    strings: &'a [u8],
}
impl Args<'_> {
    fn int(&self, i: usize) -> Result<i64> {
        Ok(word(self.words, 4 * i)? as i32 as i64)
    }
    fn fixed(&self, i: usize) -> Result<i64> {
        Ok((f32::from_bits(self.int(i)? as u32) * 4096.) as i64)
    }
    fn key(&self, i: usize) -> Result<String> {
        let a = self.int(i)?;
        if a < 0 {
            return Ok(String::new());
        }
        let rest = self
            .strings
            .get(a as usize..)
            .ok_or("invalid script string")?;
        let n = rest
            .iter()
            .position(|x| *x == 0)
            .ok_or("unterminated script string")?;
        Ok(String::from_utf8_lossy(&rest[..n]).to_string())
    }
    fn pose(&self, i: usize, yaw: usize) -> Result<Player> {
        Ok(Player {
            p: [self.fixed(i)?, self.fixed(i + 1)?, self.fixed(i + 2)?],
            yaw: self.fixed(yaw)?.rem_euclid(TAU),
            speed: 0,
        })
    }
}
fn script(b: &[u8], mut visit: impl FnMut(usize, Args) -> Result<()>) -> Result<()> {
    let raw = if b.first() == Some(&16) && b.get(1..4) != Some(&[0, 0, 0]) {
        Cow::Owned(unpack(b, true)?)
    } else {
        Cow::Borrowed(b)
    };
    let b = &raw;
    let strings = slice(b, word(b, 4)?, word(b, 8)?)?;
    let mut p = 16;
    for _ in 0..word(b, 0)? {
        let op = u16at(b, p)?;
        let c = byte(b, p + 2)?;
        let q = p + ((6 + c.div_ceil(4)) & !3);
        visit(
            op,
            Args {
                words: slice(b, q, c * 4)?,
                strings,
            },
        )?;
        p = q + c * 4
    }
    Ok(())
}
fn entries(fs: &Files) -> Result<Map<String, Player>> {
    let mut out = Map::new();
    script(file(fs, "data/map/looladata.bin")?, |op, a| {
        if op == 103 && a.int(4)? == 20005 {
            ensure!(
                out.insert("F05".into(), a.pose(6, 5)?).is_none(),
                "ambiguous_zoom_destination"
            );
        }
        Ok(())
    })?;
    for (src, dst) in [
        ("M03", "F05"),
        ("F05", "F06"),
        ("F06", "D04"),
        ("D04", "D04M01"),
        ("D04M01", "D04M02"),
    ] {
        for (k, b) in narc(file(fs, &format!("data/map/{src}.ambl"))?)? {
            if !k.ends_with(".bmbl") {
                continue;
            }
            let mut feature = 0;
            script(b, |op, a| {
                if op == 115 {
                    feature = a.int(0)?
                }
                let i = if op == 114 && a.key(8)? == dst {
                    11
                } else if op == 116
                    && feature == 2
                    && a.words.len() >= 44
                    && a.int(2)? & 8 != 0
                    && a.key(4)? == dst
                {
                    7
                } else {
                    return Ok(());
                };
                ensure!(
                    out.insert(
                        if src == "M03" { "M03>F05" } else { dst }.into(),
                        a.pose(i, i + 3)?
                    )
                    .is_none(),
                    "ambiguous warp"
                );
                Ok(())
            })?
        }
    }
    Ok(out)
}
pub type Profiles = Map<usize, [i64; 3]>;
#[derive(Default)]
pub struct Rom {
    pub sha1: String,
    paths: Map<String, Vec<u8>>,
    pub groups: Map<usize, Vec<Group>>,
    pub keys: Map<usize, String>,
    pub motion: Motion,
    pub rules: Map<usize, [usize; 5]>,
    pub entries: Map<String, Player>,
    treasure: Vec<u8>,
    items: Vec<u8>,
    enemy: Vec<u8>,
    nat: Vec<u8>,
    minimap: Vec<u8>,
    font: Vec<u8>,
    titles: Vec<u8>,
}
impl Rom {
    pub fn load(b: &[u8]) -> Result<Self> {
        let fs = nitro(b)?;
        let mut rules = Map::new();
        // reaction.read_behaviours reads from the file at pos+8/+20, not
        // from a bounded script record (some zero-length words look like tags).
        let data = file(&fs, "data/prm/fld_mons_data.bin")?;
        let mut pos = 16;
        while pos + 4 <= data.len() {
            let tag = word(data, pos)?;
            if tag == 0xffffffff {
                break;
            }
            if tag & 65535 == 101 {
                let v = word(data, pos + 20)?;
                rules.insert(word(data, pos + 8)?, [0, 3, 6, 9, 12].map(|k| v >> k & 7));
            }
            pos += 4 + 4 * usize::from(data[pos + 2]);
        }
        let mut keys = Map::new();
        script(file(&fs, "data/map/maplist9.bin")?, |op, a| {
            if op == 103 {
                keys.insert(a.int(0)? as usize, a.key(4)?);
            }
            Ok(())
        })?;
        Ok(Self {
            sha1: atlas::rom_id(b),
            paths: gp2(file(&fs, "data/pack_lv5/path.gp2")?)
                .map_err(|e| format!("path.gp2: {e}"))?,
            groups: encounters(file(&fs, "data/prm/encfld.bin")?)?,
            keys,
            motion: motion(b)?,
            rules,
            entries: entries(&fs).map_err(|e| format!("map entries: {e}"))?,
            treasure: file(&fs, "data/scenario/treasure.nsarc")?.to_vec(),
            items: file(&fs, "data/scenario/flditem.pac")?.to_vec(),
            enemy: file(&fs, "data/pack_lv5/enemy.gp2")?.to_vec(),
            nat: file(&fs, "data/prm/mons_data2.nat")?.to_vec(),
            minimap: file(&fs, "data/pack_lv5/minimap.gp2")?.to_vec(),
            font: file(&fs, "data/pack_lv5/font_lv5.gp2")?.to_vec(),
            titles: file(&fs, "data/map/maplist9.bin")?.to_vec(),
        })
    }
    pub fn zone(&self, id: usize) -> Result<Zone> {
        let key = if id == 7402 {
            "D04P02.bin".into()
        } else {
            format!(
                "F{:02}P00.bin",
                id.checked_sub(20000).ok_or("unsupported zone")?
            )
        };
        let z = Zone {
            nodes: nodes(self.paths.get(&key).ok_or("missing ROM path graph")?)?,
            groups: self
                .groups
                .get(&id)
                .ok_or("missing encounter groups")?
                .clone(),
        };
        z.validate()?;
        Ok(z)
    }
    pub fn profiles(&self, spring: usize) -> Result<Profiles> {
        ensure!(spring < 8, "invalid spring group");
        let m = narc(&self.items)?;
        let mut bias = Map::new();
        let mut out = Map::new();
        let k = 1 + 3 * spring;
        script(file(&m, "fldbias.bin")?, |op, a| {
            if op == 103 {
                bias.insert(a.int(0)?, [a.int(k)?, a.int(k + 1)?, a.int(k + 2)?]);
            }
            Ok(())
        })?;
        for i in 1..64 {
            if let Some(b) = m.get(&format!("F{i:02}flditem.bin")) {
                script(b, |op, a| {
                    if op == 102 && a.int(0)? < 98 {
                        ensure!(a.int(2)? == 1, "unhandled area flag");
                        let key = a.int(4)?;
                        out.insert(
                            a.int(0)? as usize,
                            if key == 8 {
                                [a.int(5)?, a.int(6)?, a.int(7)?]
                            } else {
                                *bias.get(&key).ok_or("missing bias")?
                            },
                        );
                    }
                    Ok(())
                })?
            }
        }
        Ok(out)
    }
    pub fn containers(&self, key: &str) -> Result<usize> {
        let m = narc(&self.treasure)?;
        let Some(b) = m.get(&format!("{key}.bin")) else {
            return Ok(0);
        };
        let mut ranks = [Set::new(), Set::new()];
        for (i, k) in ["randTBox.bin", "randTTT.bin"].iter().enumerate() {
            let (mut count, mut cap) = (0, 0);
            script(file(&m, k)?, |op, a| {
                if op == 106 {
                    cap = a.int(0)?
                }
                if op == 105 {
                    count += 1;
                    ranks[i].insert((a.int(0)? >> 26) & 31);
                }
                Ok(())
            })?;
            ensure!(count <= cap, "distribution capacity")
        }
        let mut n = 0;
        script(b, |op, a| {
            if op == 103 {
                let k = a.int(1)? >> 4 & 7;
                if (1..=4).contains(&k) && ranks[usize::from(k != 4)].contains(&(a.int(0)? & 65535))
                {
                    n += 1
                }
            }
            Ok(())
        })?;
        Ok(n)
    }
}
