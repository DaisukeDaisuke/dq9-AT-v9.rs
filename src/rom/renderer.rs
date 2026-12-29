//! v6 rom/renderer/{extract,render,bank}. Off-screen CPU templates only.
//! The source approximation treats billboards as ordinary geometry.
use super::*;
use std::array::from_fn;
#[cfg(test)]
mod tests;
type V = [f64; 3];
type M = [[f64; 4]; 4];
const ID: M = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];
fn product(a: M, b: M) -> M {
    from_fn(|i| from_fn(|j| (0..4).map(|k| a[i][k] * b[k][j]).sum()))
}
fn position(m: M, v: V) -> V {
    from_fn(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2] + m[i][3])
}
fn fx(b: &[u8], p: usize) -> Result<f64> {
    Ok(word(b, p)? as i32 as f64 / 4096.)
}
fn half(b: &[u8], p: usize) -> Result<f64> {
    Ok(u16at(b, p)? as i16 as f64 / 4096.)
}
fn dict(b: &[u8], p: usize, size: usize) -> Result<Vec<(String, usize)>> {
    let n = byte(b, p + 1)?;
    let q = p + 16 + 4 * n;
    ensure!(
        byte(b, p)? == 0 && u16at(b, q - 4)? == size,
        "invalid model dictionary"
    );
    let mut out = vec![];
    for i in 0..n {
        let name = slice(b, q + n * size + i * 16, 16)?
            .split(|x| *x == 0)
            .next()
            .unwrap();
        out.push((String::from_utf8_lossy(name).into_owned(), q + i * size))
    }
    Ok(out)
}
fn base(b: &[u8], section: usize) -> Result<usize> {
    let first = dict(b, section + 8, 4)?.first().ok_or("empty model")?.1;
    Ok(section + word(b, first)?)
}
fn rotation(b: &[u8], pivot: usize, basis: usize, r: usize) -> Result<[V; 3]> {
    if r & 32768 != 0 {
        let p = pivot + (r & 32767) * 6;
        let flags = u16at(b, p)?;
        let sel = flags & 15;
        ensure!(sel < 9, "invalid pivot");
        let a = half(b, p + 2)?;
        let c = half(b, p + 4)?;
        let d = if flags & 32 != 0 { -c } else { c };
        let e = if flags & 64 != 0 { -a } else { a };
        let mut mat = [[0.; 3]; 3];
        let mut rest = [a, c, d, e].into_iter();
        for i in 0..9 {
            mat[i % 3][i / 3] = if i == sel {
                if flags & 16 != 0 { -1. } else { 1. }
            } else if i / 3 == sel / 3 || i % 3 == sel % 3 {
                0.
            } else {
                rest.next().unwrap()
            }
        }
        return Ok(mat);
    }
    let p = basis + r * 10;
    let mut o = [0; 5];
    let mut v = 0u32;
    for (i, j) in [4, 0, 1, 2, 3].into_iter().enumerate() {
        let x = u16at(b, p + 2 * j)? as u32;
        o[i] = x >> 3;
        v = (v << 3) | (x & 7)
    }
    let f = |x: u32| (((x & 8191) ^ 4096) as i32 - 4096) as f64 / 4096.;
    let a = [f(o[1]), f(o[2]), f(o[3])];
    let c = [f(o[4]), f(o[0]), f(v)];
    Ok(from_fn(|i| {
        [
            a[i],
            c[i],
            a[(i + 1) % 3] * c[(i + 2) % 3] - a[(i + 2) % 3] * c[(i + 1) % 3],
        ]
    }))
}
fn animation(b: &[u8], base: usize, n: usize, frame: usize) -> Result<Vec<M>> {
    let pivot = base + word(b, base + 12)?;
    let basis = base + word(b, base + 16)?;
    let curve = |p, scale, rot| -> Result<(usize, usize)> {
        let x = word(b, p)?;
        let end = x >> 16 & 4095;
        let rate = x >> 30;
        let width = x >> 28 & 3;
        ensure!(
            x & 65535 == 0
                && (rate == 0 && end == n || rate == 1 && end == (n - 1) & !1)
                && width <= 2,
            "unsupported animation curve"
        );
        let size = if rot || width != 0 { 2 } else { 4 };
        Ok((
            base + word(b, p + 4)? + (frame >> rate) * size * if scale { 2 } else { 1 },
            size,
        ))
    };
    let mut out = vec![];
    for i in 0..u16at(b, base + 6)? {
        let mut p = base + u16at(b, base + 20 + 2 * i)?;
        let flags = u16at(b, p)?;
        ensure!(byte(b, p + 3)? == i, "animation node mismatch");
        p += 4;
        let mut m = ID;
        if flags & 1 == 0 {
            ensure!(
                flags & (4 | 0x80 | 0x400) == 0,
                "unsupported animation flags"
            );
            if flags & 6 == 0 {
                for (j, row) in m.iter_mut().take(3).enumerate() {
                    if flags & (8 << j) != 0 {
                        row[3] = fx(b, p)?;
                        p += 4
                    } else {
                        let (q, size) = curve(p, false, false)?;
                        row[3] = if size == 4 { fx(b, q)? } else { half(b, q)? };
                        p += 8
                    }
                }
            }
            if flags & 0xc0 == 0 {
                let r = if flags & 0x100 != 0 {
                    p += 4;
                    u16at(b, p - 4)?
                } else {
                    let (q, _) = curve(p, false, true)?;
                    p += 8;
                    u16at(b, q)?
                };
                let rot = rotation(b, pivot, basis, r)?;
                for j in 0..3 {
                    m[j][..3].copy_from_slice(&rot[j])
                }
            }
            if flags & 0x600 == 0 {
                for j in 0..3 {
                    let s = if flags & (0x800 << j) != 0 {
                        fx(b, p)?
                    } else {
                        let (q, size) = curve(p, true, false)?;
                        if size == 4 { fx(b, q)? } else { half(b, q)? }
                    };
                    p += 8;
                    for row in &mut m[..3] {
                        row[j] *= s
                    }
                }
            }
        }
        out.push(m)
    }
    Ok(out)
}
#[derive(Default)]
struct Mesh {
    v: Vec<V>,
    uv: Vec<[f64; 2]>,
    tri: Vec<([usize; 3], usize)>,
}
impl Mesh {
    fn finish(&mut self, mode: usize, start: usize, mat: usize) {
        let n = self.v.len();
        let mut add = |a, b, c| self.tri.push(([a, b, c], mat));
        match mode {
            0 => {
                for i in (start..n.saturating_sub(2)).step_by(3) {
                    add(i, i + 1, i + 2)
                }
            }
            1 => {
                for i in (start..n.saturating_sub(3)).step_by(4) {
                    add(i, i + 1, i + 2);
                    add(i, i + 2, i + 3)
                }
            }
            2 => {
                for i in start..n.saturating_sub(2) {
                    if (i - start) % 2 == 0 {
                        add(i, i + 1, i + 2)
                    } else {
                        add(i + 1, i, i + 2)
                    }
                }
            }
            3 => {
                for i in (start..n.saturating_sub(3)).step_by(2) {
                    add(i, i + 1, i + 3);
                    add(i, i + 3, i + 2)
                }
            }
            _ => {}
        }
    }
    fn gx(
        &mut self,
        b: &[u8],
        m: &mut M,
        stack: &mut Map<usize, M>,
        material: usize,
    ) -> Result<()> {
        let mut p = 0;
        let mut v = [0.; 3];
        let mut uv = [0.; 2];
        let mut start = 0;
        let mut mode = 4;
        while p < b.len() {
            let ops = slice(b, p, 4)?;
            p += 4;
            for &op in ops {
                if op == 0 {
                    continue;
                }
                if op == 0x41 {
                    self.finish(mode, start, material);
                    mode = 4;
                    continue;
                }
                let x = word(b, p)?;
                p += 4;
                match op {
                    0x14 => *m = *stack.get(&(x & 31)).ok_or("missing GX matrix")?,
                    0x13 => {
                        stack.insert(x & 31, *m);
                    }
                    0x1b | 0x1c => {
                        let mut a = ID;
                        for j in 0..3 {
                            a[j][if op == 0x1b { j } else { 3 }] = fx(b, p - 4 + j * 4)?
                        }
                        *m = product(*m, a);
                        p += 8
                    }
                    0x40 => {
                        self.finish(mode, start, material);
                        mode = x & 3;
                        start = self.v.len()
                    }
                    0x22 => uv = [x as i16 as f64 / 16., (x >> 16) as i16 as f64 / 16.],
                    0x20 | 0x21 | 0x29..=0x2b => {}
                    0x23..=0x28 => {
                        let a = x as i16 as f64 / 4096.;
                        let c = (x >> 16) as i16 as f64 / 4096.;
                        match op {
                            0x23 => {
                                v = [a, c, half(b, p)?];
                                p += 4
                            }
                            0x24 | 0x28 => {
                                for (j, y) in v.iter_mut().enumerate() {
                                    let delta =
                                        (((x >> (10 * j) & 1023) ^ 512) as i32 - 512) as f64;
                                    *y = if op == 0x24 {
                                        delta / 64.
                                    } else {
                                        *y + delta / 4096.
                                    }
                                }
                            }
                            _ => {
                                v[usize::from(op == 0x27)] = a;
                                v[if op == 0x25 { 1 } else { 2 }] = c
                            }
                        }
                        self.v.push(position(*m, v));
                        self.uv.push(uv)
                    }
                    _ => return Err(format!("unsupported GX {op:x}")),
                }
            }
        }
        self.finish(mode, start, material);
        Ok(())
    }
}
struct Model<'a> {
    b: &'a [u8],
    base: usize,
    sbc: &'a [u8],
    pieces: Vec<&'a [u8]>,
    inverse: Vec<M>,
    mats: Vec<Material>,
}
impl<'a> Model<'a> {
    fn new(b: &'a [u8]) -> Result<Self> {
        let mut sec = Map::new();
        for i in 0..u16at(b, 14)? {
            let s = word(b, 16 + i * 4)?;
            sec.insert(slice(b, s, 4)?, s);
        }
        let m = base(b, *sec.get(&b"MDL0"[..]).ok_or("missing MDL0")?)?;
        let mat = m + word(b, m + 8)?;
        let piece = m + word(b, m + 12)?;
        let inv = m + word(b, m + 16)?;
        let end = m + word(b, m)?;
        let mut pieces = vec![];
        for (_, p) in dict(b, piece, 4)? {
            let q = piece + word(b, p)?;
            pieces.push(slice(b, q + word(b, q + 8)?, word(b, q + 12)?)?)
        }
        let mut inverse = vec![];
        for i in 0..dict(b, m + 64, 4)?.len().min(end.saturating_sub(inv) / 84) {
            let mut a = ID;
            for j in 0..12 {
                a[j % 3][j / 3] = fx(b, inv + i * 84 + j * 4)?
            }
            inverse.push(a)
        }
        let mats = materials(b, mat, *sec.get(&b"TEX0"[..]).ok_or("missing TEX0")?)?;
        Ok(Self {
            b,
            base: m,
            sbc: b.get(m + word(b, m + 4)?..mat).ok_or("invalid SBC")?,
            pieces,
            inverse,
            mats,
        })
    }
    fn mesh(&self, pose: &[M]) -> Result<Mesh> {
        let mut m = ID;
        let mut stack = Map::new();
        let mut out = Mesh::default();
        let mut material = 0;
        let mut p = 0;
        let b = self.sbc;
        while p < b.len() {
            let op = byte(b, p)?;
            p += 1;
            let mut take = |n| -> Result<&[u8]> {
                let a = slice(b, p, n)?;
                p += n;
                Ok(a)
            };
            match op {
                0 => {}
                1 => break,
                2 => {
                    take(2)?;
                }
                3 => {
                    m = *stack
                        .get(&(take(1)?[0] as usize))
                        .ok_or("missing SBC matrix")?
                }
                4 | 0x24 | 0x44 => material = take(1)?[0] as usize,
                5 => {
                    let i = take(1)?[0] as usize;
                    out.gx(
                        self.pieces.get(i).ok_or("missing piece")?,
                        &mut m,
                        &mut stack,
                        material,
                    )?
                }
                6..=8 | 0x26..=0x28 | 0x46..=0x48 | 0x66..=0x68 => {
                    let flags = op >> 5;
                    let bone = op & 31 == 6;
                    let a = take(if bone { 3 } else { 1 } + flags.count_ones() as usize)?;
                    if flags & 2 != 0 {
                        m = *stack
                            .get(&(*a.last().unwrap() as usize))
                            .ok_or("missing bone matrix")?
                    }
                    if bone {
                        ensure!(a[2] == 0, "unsupported bone");
                        m = product(m, *pose.get(a[0] as usize).ok_or("missing pose")?)
                    }
                    if flags & 1 != 0 {
                        stack.insert(a[if bone { 3 } else { 1 }] as usize, m);
                    }
                }
                9 => {
                    let h = take(2)?;
                    m = [[0.; 4]; 4];
                    for a in take(3 * h[1] as usize)?.as_chunks::<3>().0 {
                        let x = product(
                            *stack.get(&(a[0] as usize)).ok_or("bad skin")?,
                            *self.inverse.get(a[1] as usize).ok_or("bad inverse")?,
                        );
                        for i in 0..4 {
                            for j in 0..4 {
                                m[i][j] += x[i][j] * a[2] as f64 / 256.
                            }
                        }
                    }
                    stack.insert(h[0] as usize, m);
                }
                0xb | 0x2b => {
                    let s = fx(self.b, self.base + if op == 0xb { 28 } else { 32 })?;
                    for row in &mut m {
                        for x in &mut row[..3] {
                            *x *= s
                        }
                    }
                }
                _ => return Err(format!("unsupported SBC {op:x}")),
            }
        }
        Ok(out)
    }
}
#[derive(Default)]
struct Material {
    param: usize,
    shift: [f64; 2],
    alpha: f64,
    texture: usize,
    palette: usize,
    size: [usize; 2],
    pixels: Vec<[u8; 4]>,
}
fn materials(b: &[u8], mat: usize, tex: usize) -> Result<Vec<Material>> {
    let td: Map<_, _> = dict(b, tex + u16at(b, tex + 14)?, 8)?.into_iter().collect();
    let pd: Map<_, _> = dict(b, tex + word(b, tex + 52)?, 4)?.into_iter().collect();
    let mut mats = vec![];
    for (_, p) in dict(b, mat + 4, 4)? {
        let p = mat + word(b, p)?;
        let misc = u16at(b, p + 30)?;
        let shift = if misc & 1 != 0 && misc & 14 != 14 {
            [
                -fx(b, p + 44)? * u16at(b, p + 32)? as f64,
                fx(b, p + 48)? * u16at(b, p + 34)? as f64,
            ]
        } else {
            [0.; 2]
        };
        mats.push(Material {
            param: word(b, p + 20)?,
            alpha: (word(b, p + 12)? >> 16 & 31) as f64 / 31.,
            shift,
            ..Default::default()
        })
    }
    for j in 0..2 {
        for (name, ptr) in dict(b, mat + u16at(b, mat + 2 * j)?, 4)? {
            for i in 0..byte(b, ptr + 2)? {
                let index = byte(b, mat + u16at(b, ptr)? + i)?;
                let a = mats.get_mut(index).ok_or("missing material")?;
                if j == 0 {
                    a.texture = *td.get(&name).ok_or("missing texture")?
                } else {
                    a.palette = *pd.get(&name).ok_or("missing palette")?
                }
            }
        }
    }
    for a in &mut mats {
        let param = word(b, a.texture)?;
        let w = 8 << ((param >> 20) & 7);
        let h = 8 << ((param >> 23) & 7);
        let fmt = param >> 26 & 7;
        let off = tex + word(b, tex + 20)? + (param & 65535) * 8;
        let bits = match fmt {
            1 | 4 | 6 => 8,
            2 => 2,
            3 => 4,
            _ => return Err("unsupported texture format".into()),
        };
        let po = tex + word(b, tex + 56)? + u16at(b, a.palette)? * 8;
        a.size = [w, h];
        for i in 0..w * h {
            let r = byte(b, off + i * bits / 8)? >> (i * bits % 8) & ((1 << bits) - 1);
            let (idx, alpha) = match fmt {
                1 => (r & 31, (r >> 5) as f64 * 255. / 7.),
                6 => (r & 7, (r >> 3) as f64 * 255. / 31.),
                _ => (
                    r,
                    if r == 0 && param & (1 << 29) != 0 {
                        0.
                    } else {
                        255.
                    },
                ),
            };
            let c = u16at(b, po + 2 * idx)?;
            let [blue, g, red] = [10, 5, 0].map(|j| ((c >> j & 31) * 255 / 31) as u8);
            a.pixels.push([blue, g, red, (alpha * a.alpha) as u8])
        }
    }
    Ok(mats)
}
impl Material {
    fn color(&self, uv: [f64; 2]) -> [u8; 4] {
        let [x, y] = [0, 1].map(|i| {
            let n = self.size[i] as i64;
            let v = (uv[i] + self.shift[i]).floor() as i64;
            if self.param & (1 << (16 + i)) == 0 {
                v.clamp(0, n - 1)
            } else if self.param & (1 << (18 + i)) == 0 {
                v.rem_euclid(n)
            } else {
                let q = v.rem_euclid(2 * n);
                q.min(2 * n - 1 - q)
            }
        });
        self.pixels[y as usize * self.size[0] + x as usize]
    }
}
pub struct View {
    pub name: String,
    pub species: usize,
    pub bounds: [f64; 2],
    pub image: Vec<[u8; 4]>,
}
fn raster(
    mesh: &Mesh,
    mats: &[Material],
    yaw: f64,
    pitch: f64,
) -> Result<([f64; 2], Vec<[u8; 4]>)> {
    let (s, c) = yaw.to_radians().sin_cos();
    let (sp, cp) = pitch.to_radians().sin_cos();
    let mut p: Vec<_> = mesh
        .v
        .iter()
        .map(|&[x, y, z]| {
            let depth = x * s + z * c;
            [x * c - z * s, depth * sp - y * cp, y * sp + depth * cp]
        })
        .collect();
    let min = [0, 1].map(|k| p.iter().map(|v| v[k]).fold(f64::INFINITY, f64::min));
    let bounds = [0, 1].map(|k| p.iter().map(|v| v[k]).fold(f64::NEG_INFINITY, f64::max) - min[k]);
    let scale = 76. / bounds[0].max(bounds[1]);
    for v in &mut p {
        for i in 0..2 {
            v[i] = (v[i] - min[i]) * scale + 2.
        }
    }
    let mut image = vec![[0u8; 4]; 6400];
    let mut depth = vec![f64::NEG_INFINITY; 6400];
    for &([ia, ib, ic], m) in &mesh.tri {
        let mat = mats.get(m).ok_or("missing material index")?;
        let (a, b, c) = (p[ia], p[ib], p[ic]);
        let (u, v, w, h) = (b[0] - a[0], b[1] - a[1], c[0] - a[0], c[1] - a[1]);
        let det = u * h - v * w;
        if det.abs() < 1e-8 {
            continue;
        }
        let range = |k: usize| {
            a[k].min(b[k]).min(c[k]).floor() as usize
                ..=(a[k].max(b[k]).max(c[k]).ceil() as usize).min(79)
        };
        for y in range(1) {
            for x in range(0) {
                let (dx, dy) = (x as f64 + 0.5 - a[0], y as f64 + 0.5 - a[1]);
                let j = (dx * h - dy * w) / det;
                let l = (u * dy - v * dx) / det;
                let i = 1. - j - l;
                let z = i * a[2] + j * b[2] + l * c[2];
                let index = 80 * y + x;
                if i < -1e-5 || j < -1e-5 || l < -1e-5 || z <= depth[index] {
                    continue;
                }
                let col = mat.color(from_fn(|k| {
                    i * mesh.uv[ia][k] + j * mesh.uv[ib][k] + l * mesh.uv[ic][k]
                }));
                if col[3] >= 128 {
                    depth[index] = z;
                    image[index] = col
                }
            }
        }
    }
    ensure!(image.iter().any(|p| p[3] != 0), "empty raster");
    Ok((bounds, image))
}
fn models(
    rom: &Rom,
    ids: &Set<usize>,
    mut visit: impl FnMut(usize, &str, &Files) -> Result<()>,
) -> Result<()> {
    let nat = &rom.nat;
    let n = word(nat, 0)? & 4095;
    let pool = 4 + 20 * n;
    let files = gp2(&rom.enemy)?;
    let mut found = Set::new();
    for i in 0..n {
        let p = 4 + 20 * i;
        let sid = u16at(nat, p + 8)?;
        let stem = word(nat, p + 4)? as i32;
        if !ids.contains(&sid) || stem < 0 {
            continue;
        }
        let name = nat
            .get(pool + stem as usize..)
            .ok_or("invalid model name")?
            .split(|x| *x == 0)
            .next()
            .unwrap();
        let k = format!("{}_f", String::from_utf8_lossy(name));
        let outer = narc(files.get(&format!("{k}.mon")).ok_or("missing .mon")?)?;
        let data = unpack(file(&outer, &format!("{k}.cchr"))?, true)?;
        let inner = narc(&data)?;
        visit(sid, &k, &inner)?;
        found.insert(sid);
    }
    ensure!(found == *ids, "missing species");
    Ok(())
}
// PRISM palettes.texels: count every opaque texel once, not once per material
// or projected pose. The precision here is round-to-nearest, not raster truncation.
pub fn colours(rom: &Rom, ids: &Set<usize>) -> Result<Map<usize, Vec<[u8; 3]>>> {
    let mut out = Map::new();
    models(rom, ids, |sid, k, inner| {
        let b = file(inner, &format!("{k}.nsbmd"))?;
        let tex = b
            .windows(4)
            .position(|s| s == b"TEX0")
            .ok_or("missing texture section")?;
        let palettes = dict(b, tex + word(b, tex + 52)?, 4)?;
        let mut pixels = vec![];
        for (name, p) in dict(b, tex + u16at(b, tex + 14)?, 8)? {
            let suffix = format!(
                "{}_pl",
                name.get(name.len().saturating_sub(2)..)
                    .ok_or("bad texture name")?
            );
            let mut matches = palettes.iter().filter(|(n, _)| n.ends_with(&suffix));
            let (_, q) = matches.next().ok_or("missing texture palette")?;
            ensure!(matches.next().is_none(), "ambiguous texture palette");
            let pal = tex + word(b, tex + 56)? + 8 * u16at(b, *q)?;
            let param = word(b, p)?;
            let off = tex + word(b, tex + 20)? + 8 * (param & 65535);
            let size = 64 << (((param >> 20) & 7) + ((param >> 23) & 7));
            for i in 0..size {
                let index = match (param >> 26) & 7 {
                    3 => {
                        let n = byte(b, off + i / 2)? >> (4 * (i % 2)) & 15;
                        if n == 0 && param & (1 << 29) != 0 {
                            continue;
                        }
                        n
                    }
                    1 => {
                        let n = byte(b, off + i)?;
                        if n >> 5 == 0 {
                            continue;
                        }
                        n & 31
                    }
                    _ => return Err("unsupported PRISM texture".into()),
                };
                ensure!(index < 16, "invalid texture index");
                let c = u16at(b, pal + 2 * index)?;
                pixels.push([10, 5, 0].map(|j| (((c >> j & 31) * 255 + 15) / 31) as u8));
            }
        }
        ensure!(!pixels.is_empty(), "empty PRISM palette");
        out.insert(sid, pixels);
        Ok(())
    })?;
    Ok(out)
}
pub fn views(rom: &Rom, ids: &Set<usize>, mut add: impl FnMut(View)) -> Result<()> {
    models(rom, ids, |sid, k, inner| {
        let mdl = Model::new(file(inner, &format!("{k}.nsbmd"))?)?;
        for motion in ["stand", "run", "appear"] {
            let a = file(inner, &format!("{motion}.nsbca"))?;
            let start = base(a, word(a, 16)?)?;
            let n = u16at(a, start + 4)?;
            for frame in Set::from([0, n / 3 / 2 * 2, 2 * n / 3 / 2 * 2]) {
                if motion == "appear" && frame == 0 {
                    continue;
                }
                let pose = animation(a, start, n, frame)?;
                let mesh = mdl.mesh(&pose)?;
                for yaw in (0..360).step_by(30) {
                    for pitch in [30, 45] {
                        let (bounds, image) = raster(&mesh, &mdl.mats, yaw as f64, pitch as f64)?;
                        add(View {
                            name: format!("{sid}_{motion}{frame}_{yaw}_{pitch}"),
                            species: sid,
                            bounds,
                            image,
                        })
                    }
                }
            }
        }
        Ok(())
    })
}
