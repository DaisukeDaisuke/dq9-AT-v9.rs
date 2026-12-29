//! Read only the title bitmap stream and the four minimaps used by live.Route.
use super::*;
use crate::vision::{Image, Mini};
// Scrolling near either side of the hall exposes more than 64 px of
// parchment. Cover the full distance from the party pin to the ROI edges.
pub(crate) const HALL_PAD: usize = 160;
fn obg(b: &[u8], hall: bool, raw: bool) -> Result<Image> {
    let w = byte(b, 0)?;
    let h = byte(b, 1)?;
    let count = word(b, 4)?;
    ensure!(byte(b, 2)? == 0 && count <= 1024, "invalid minimap");
    let (dx, dy) = if hall { (HALL_PAD, HALL_PAD) } else { (0, 0) };
    let mut out = Image::new(w * 8 + 2 * dx, h * 8 + 2 * dy, [75, 154, 202]);
    for i in 0..w * h {
        let v = u16at(b, 40 + 32 * count + i * 2)?;
        let tile = 40 + (v & 1023) * 32;
        for y in 0..8 {
            for x in 0..8 {
                let px = if v & 1024 != 0 { 7 - x } else { x };
                let py = if v & 2048 != 0 { 7 - y } else { y };
                let index = byte(b, tile + py * 4 + px / 2)? >> (4 * (px % 2)) & 15;
                let c = u16at(b, 8 + index * 2)?;
                let color = [10, 5, 0].map(|j| {
                    let k = c >> j & 31;
                    ((k << 3) | (k >> 2)) as u8
                });
                if raw || color[1] != 0 {
                    out.data[(dy + i / w * 8 + y) * out.w + dx + i % w * 8 + x] = color
                }
            }
        }
    }
    Ok(out)
}
pub fn maps(rom: &Rom) -> Result<Map<String, Mini>> {
    layers(rom, false)
}
// PinReader uses the original outdoor image, not live.Route's replacement background.
pub fn layers(rom: &Rom, raw: bool) -> Result<Map<String, Mini>> {
    let files = gp2(&rom.minimap)?;
    let mut maps = Map::new();
    for name in ["F05", "F06", "D04M01", "D04M02"] {
        let mut scale = 0;
        let mut off = [0; 2];
        let mut layers = Map::new();
        let mut placement = (0, 0, 0);
        script(
            files
                .get(&format!("{name}.bmmp"))
                .ok_or("missing minimap")?,
            |op, a| {
                match op {
                    100 => off = [a.int(0)?, a.int(1)?],
                    102 => {
                        layers.insert(a.int(0)?, a.key(1)?);
                    }
                    104 => placement = (a.int(1)?, a.int(2)?, a.int(3)?),
                    105 => scale = a.fixed(0)?,
                    _ => {}
                }
                Ok(())
            },
        )?;
        let (id, x, z) = placement;
        let key = layers.get(&id).ok_or("missing layer")?;
        let image = obg(
            files
                .get(&format!("{key}.obg"))
                .ok_or("missing map pixels")?,
            name == "D04M02",
            raw,
        )?;
        ensure!(scale > 0, "invalid minimap scale");
        maps.insert(
            name.into(),
            Mini {
                hall: Default::default(),
                image,
                origin: [-8 * (off[0] + x), -8 * (off[1] + z)],
                scale,
            },
        );
    }
    Ok(maps)
}
// The glyph indices and title bytes are both CP932. Compare two-byte codes
// directly. The catalog supplies the Unicode display label only.
pub fn titles(rom: &Rom) -> Result<Vec<crate::vision::Title>> {
    Ok(catalog(rom)?.0)
}
pub fn catalog(rom: &Rom) -> Result<(Vec<crate::vision::Title>, crate::vision::Title)> {
    let font = gp2(&rom.font)?;
    let b = font.get("f10.mes").ok_or("missing JPN font")?;
    ensure!(
        u16at(b, 0)? == 13 && b.get(2..4) == Some(&[10, 10]),
        "invalid JPN font"
    );
    let n = u16at(b, 6)?;
    let table = word(b, 8)?;
    let bitmap = word(b, 12)?;
    let mut glyphs = Map::new();
    for i in 0..n {
        glyphs.insert(u16at(b, table + 2 * i)?, slice(b, bitmap + 13 * i, 13)?);
    }
    glyphs.insert(0x4081, &[0; 13]);
    let mut titles = Map::new();
    let mut out: Vec<crate::vision::Title> = vec![];
    script(&rom.titles, |op, a| {
        if op != 103 || a.int(0)? == 0 || a.int(2)? < 0 {
            return Ok(());
        }
        let bytes = a
            .strings
            .get(a.int(2)? as usize..)
            .ok_or("bad title")?
            .split(|x| *x == 0)
            .next()
            .unwrap();
        if bytes.is_empty() || bytes.len() > 50 || bytes.len() % 2 != 0 {
            return Ok(());
        }
        let mut glyph = vec![];
        for p in bytes.as_chunks::<2>().0 {
            let Some(g) = glyphs.get(&(u16::from_le_bytes(*p) as usize)) else {
                return Ok(());
            };
            glyph.push(g)
        }
        let id = a.int(0)?.to_string();
        let label = atlas::data()["maps"][&id]["name"].as_str().unwrap_or("");
        if label.is_empty() {
            return Ok(());
        }
        let i = *titles.entry(bytes.to_vec()).or_insert_with(|| {
            let width = glyph.len() * 10;
            let mut image = vec![0.; width * 10];
            for (i, g) in glyph.iter().enumerate() {
                for j in 0..100 {
                    image[j / 10 * width + 10 * i + j % 10] = ((g[j / 8] >> (j % 8)) & 1) as f64
                }
            }
            out.push(crate::vision::Title::new(label, width, image));
            out.len() - 1
        });
        out[i].keys.push(a.key(4)?);
        Ok(())
    })?;
    let mut prompt = vec![0.; 400];
    for (i, k) in [0xc782, 0xb182, 0xd682, 0x4881].iter().enumerate() {
        let g = glyphs.get(k).ok_or("missing Zoom prompt glyph")?;
        for j in 0..100 {
            prompt[j / 10 * 40 + i * 10 + j % 10] = ((g[j / 8] >> (j % 8)) & 1) as f64;
        }
    }
    Ok((out, crate::vision::Title::new("どこへ？", 40, prompt)))
}
