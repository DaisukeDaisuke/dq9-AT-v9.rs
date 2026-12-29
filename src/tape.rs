//! Bit i = cursor AFTER draw i; zero is an entry, never a draw.
use super::*;
use std::cell::RefCell;
use std::rc::Rc;
pub fn seed(v: &Value) -> Result<u32> {
    if let Some(s) = v.as_str() {
        let s = s.to_ascii_lowercase();
        if let Some(x) = s.strip_prefix("0x") {
            u32::from_str_radix(x, 16)
        } else {
            s.parse()
        }
        .map_err(|_| "invalid seed".into())
    } else {
        Ok(read!(v, u32))
    }
}
// Transport limit, not evidence for an AT upper bound.
pub const MAX_AT: usize = 8_000_000;
pub fn window([lo, hi]: [usize; 2]) -> Result<Bits> {
    ensure!(lo <= hi && hi <= MAX_AT, "invalid or oversized AT window");
    Ok(Bits::ones(hi - lo + 1) << lo)
}
pub fn union(it: impl IntoIterator<Item = Bits>) -> Bits {
    it.into_iter().fold(Bits::ZERO, |a, b| a | b)
}
pub fn alternatives(v: &[usize]) -> Result<usize> {
    let m = *v.iter().max().ok_or("missing draw alternatives")?;
    ensure!(m <= MAX_AT, "draw_budget");
    Ok(m)
}
pub fn draws(v: &Value) -> Result<Vec<usize>> {
    let mut out = if v.is_array() {
        read!(v, Vec<usize>)
    } else {
        ensure!(object(v)?.len() == 2, "invalid map load evidence");
        let ranks = read!(v["loaded_rank_sizes"], Vec<usize>);
        let n = ranks.iter().filter(|&&x| x > 0).count();
        let mut ds = read!(v["other"], Vec<usize>);
        alternatives(&ds)?;
        for d in &mut ds {
            *d += n
        }
        ds
    };
    alternatives(&out)?;
    out.sort();
    out.dedup();
    Ok(out)
}
fn lower(n: usize, k: usize) -> usize {
    let (mut a, mut b) = (0, 32768);
    while a < b {
        let m = (a + b) / 2;
        if ((n as f64 * ((m as f64 - 1.) / 32767.)) as i64) < k as i64 {
            a = m + 1
        } else {
            b = m
        }
    }
    a
}
type Key = (usize, usize, usize, usize);
pub struct Tape {
    raw: Vec<usize>,
    masks: RefCell<Map<Key, Rc<Bits>>>,
    pub all: Bits,
}
impl Tape {
    pub fn new(seed: u32, cap: usize) -> Result<Self> {
        ensure!((1..=MAX_AT).contains(&cap), "invalid tape length");
        let mut x = seed;
        let raw = (0..=cap)
            .map(|_| {
                let v = (x >> 16) & 32767;
                x = x.wrapping_mul(0x41c64e6d).wrapping_add(0x3039);
                v as usize
            })
            .collect();
        Ok(Self {
            raw,
            masks: RefCell::default(),
            all: Bits::ones(cap + 1),
        })
    }
    pub fn cap(&self) -> usize {
        self.raw.len() - 1
    }
    pub fn shift(&self, b: &Bits, d: usize) -> Result<Bits> {
        ensure!(
            d <= self.cap() && b.bits() + d <= self.raw.len(),
            "draw_budget"
        );
        Ok(b << d)
    }
    fn mask(&self, key: Key) -> Rc<Bits> {
        let mut cache = self.masks.borrow_mut();
        cache
            .entry(key)
            .or_insert_with(|| {
                let (lo, hi, m, j) = key;
                let mut b = Bits::ZERO;
                for (i, &r) in self.raw.iter().enumerate().skip(1) {
                    if lo <= r && r < hi && r % m == j {
                        b.set(i)
                    }
                }
                Rc::new(b)
            })
            .clone()
    }
    pub fn residue(&self, m: usize, j: usize) -> Rc<Bits> {
        self.mask((0, 32768, m, j))
    }
    pub fn scaled(&self, n: usize, lo: usize, hi: usize) -> Rc<Bits> {
        self.mask((lower(n, lo), lower(n, hi), 1, 0))
    }
    pub fn species(&self, g: &Group, s: usize) -> Bits {
        let n = g.entries.iter().map(|x| x.1).sum();
        let mut start = 0;
        let mut b = Bits::ZERO;
        for &(id, w) in &g.entries {
            if s == id && w > 0 {
                b |= &*self.scaled(n, start, start + w)
            }
            start += w
        }
        b
    }
}
