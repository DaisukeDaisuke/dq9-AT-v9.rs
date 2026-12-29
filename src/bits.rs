//! Nonnegative arbitrary-width masks. The high word is nonzero unless empty.
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::*,
    rc::{Rc, Weak},
};
// A 60k window costs 7.5 KiB per copy. A DAG node, its outgoing
// zero-width edges and many lanes can all hold the very same mask.
// Share *only* immutable words. Positions and predecessor edges stay distinct.
#[derive(Default, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bits(Option<Rc<Vec<u64>>>);
// Hundreds of thousands of physical histories can independently create the
// same AT mask. Reuse storage only after full equality (never hash alone).
// Weak entries cannot keep losing histories alive between observations.
#[derive(Default)]
pub struct Pool(HashMap<u64, Weak<Vec<u64>>>);
impl Pool {
    pub fn share(&mut self, b: &mut Bits) {
        let Some(words) = b.0.as_mut() else { return };
        if words.len() < 32 || Rc::weak_count(words) > 0 {
            return;
        }
        let mut h = DefaultHasher::new();
        words.hash(&mut h);
        let id = h.finish();
        if let Some(other) = self.0.get(&id).and_then(Weak::upgrade)
            && *other == **words
        {
            *words = other;
            return;
        }
        self.0.insert(id, Rc::downgrade(words));
    }
    pub fn release(&mut self) {
        self.0.retain(|_, v| v.strong_count() > 0)
    }
    pub fn check(&mut self, cap: usize) -> crate::Result<()> {
        let limit = (1usize << 30) / (cap / 8 + 1);
        if self.0.len() > limit {
            self.release();
            if self.0.len() > limit {
                return Err("mask_memory_budget".into());
            }
        }
        Ok(())
    }
}
impl Bits {
    pub const ZERO: Self = Self(None);
    fn new(mut v: Vec<u64>) -> Self {
        while v.last() == Some(&0) {
            v.pop();
        }
        Self((!v.is_empty()).then(|| Rc::new(v)))
    }
    fn words(&self) -> &[u64] {
        self.0.as_deref().map_or(&[], Vec::as_slice)
    }
    fn edit(&mut self) -> &mut Vec<u64> {
        Rc::make_mut(self.0.get_or_insert_with(Default::default))
    }
    fn trim(&mut self) {
        let v = self.edit();
        while v.last() == Some(&0) {
            v.pop();
        }
        if v.is_empty() {
            self.0 = None
        }
    }
    pub fn ones(n: usize) -> Self {
        let mut v = vec![!0; n.div_ceil(64)];
        if n % 64 != 0 {
            *v.last_mut().unwrap() = (1 << (n % 64)) - 1
        }
        Self::new(v)
    }
    pub fn set(&mut self, i: usize) {
        let v = self.edit();
        if v.len() <= i / 64 {
            v.resize(i / 64 + 1, 0)
        }
        v[i / 64] |= 1 << (i % 64)
    }
    pub fn bit(&self, i: usize) -> bool {
        self.words()
            .get(i / 64)
            .is_some_and(|n| n & (1 << (i % 64)) != 0)
    }
    pub fn bits(&self) -> usize {
        let v = self.words();
        v.last()
            .map_or(0, |n| v.len() * 64 - n.leading_zeros() as usize)
    }
    pub fn count(&self) -> usize {
        self.words().iter().map(|n| n.count_ones() as usize).sum()
    }
    pub fn is_zero(&self) -> bool {
        self.0.is_none()
    }
    pub fn hex(&self) -> String {
        let mut words = self.words().iter().rev();
        let mut out = format!("0x{:x}", words.next().unwrap_or(&0));
        for w in words {
            use std::fmt::Write;
            write!(&mut out, "{w:016x}").unwrap();
        }
        out
    }
    pub fn numbers(&self) -> Vec<usize> {
        let mut v = vec![];
        for (i, &word) in self.words().iter().enumerate() {
            let mut n = word;
            while n != 0 {
                v.push(64 * i + n.trailing_zeros() as usize);
                n &= n - 1
            }
        }
        v
    }
    pub fn minus(&self, b: &Self) -> Self {
        if self.is_zero() || b.is_zero() {
            return self.clone();
        }
        let mut a = self.clone();
        for (x, y) in a.edit().iter_mut().zip(b.words()) {
            *x &= !*y
        }
        a.trim();
        a
    }
}
impl Shl<usize> for &Bits {
    type Output = Bits;
    fn shl(self, d: usize) -> Bits {
        if d == 0 || self.is_zero() {
            return self.clone();
        }
        let v = self.words();
        let (w, r) = (d / 64, d % 64);
        let mut out = vec![0; v.len() + w + usize::from(r != 0)];
        for (i, x) in v.iter().enumerate() {
            out[w + i] |= x << r;
            if r != 0 {
                out[w + i + 1] = x >> (64 - r)
            }
        }
        Bits::new(out)
    }
}
impl Shr<usize> for &Bits {
    type Output = Bits;
    fn shr(self, d: usize) -> Bits {
        let (w, r) = (d / 64, d % 64);
        if d == 0 {
            return self.clone();
        }
        let v = self.words();
        if w >= v.len() {
            return Bits::ZERO;
        }
        let mut out = v[w..].to_vec();
        for (i, x) in out.iter_mut().enumerate() {
            *x >>= r;
            if r != 0 && i + w + 1 < v.len() {
                *x |= v[i + w + 1] << (64 - r)
            }
        }
        Bits::new(out)
    }
}
impl Shl<usize> for Bits {
    type Output = Bits;
    fn shl(self, d: usize) -> Bits {
        &self << d
    }
}
impl Shr<usize> for Bits {
    type Output = Bits;
    fn shr(self, d: usize) -> Bits {
        &self >> d
    }
}
impl BitOrAssign<&Bits> for Bits {
    fn bitor_assign(&mut self, rhs: &Self) {
        if self.is_zero() {
            *self = rhs.clone();
            return;
        }
        if rhs.is_zero() || self == rhs {
            return;
        }
        let v = self.edit();
        v.resize(v.len().max(rhs.words().len()), 0);
        for (a, b) in v.iter_mut().zip(rhs.words()) {
            *a |= *b
        }
    }
}
impl BitAndAssign<&Bits> for Bits {
    fn bitand_assign(&mut self, rhs: &Self) {
        if self.is_zero() || self == rhs {
            return;
        }
        if rhs.is_zero() {
            *self = Bits::ZERO;
            return;
        }
        let v = self.edit();
        v.truncate(rhs.words().len());
        for (a, b) in v.iter_mut().zip(rhs.words()) {
            *a &= *b
        }
        self.trim()
    }
}
macro_rules! op{($tr:ident,$method:ident,$assign:ident,$m:ident,$s:tt)=>{
 impl $assign<Bits> for Bits{fn $m(&mut self,b:Bits){self.$m(&b)}}
 impl $tr<&Bits> for Bits{type Output=Bits;fn $method(mut self,b:&Bits)->Bits{self.$m(b);self}}
 impl $tr<Bits> for Bits{type Output=Bits;fn $method(self,b:Bits)->Bits{self $s &b}}
 impl $tr<Bits> for &Bits{type Output=Bits;fn $method(self,b:Bits)->Bits{b $s self}}
 impl $tr<&Bits> for &Bits{type Output=Bits;fn $method(self,b:&Bits)->Bits{self.clone() $s b}}
}}
op!(BitAnd,bitand,BitAndAssign,bitand_assign,&);
op!(BitOr,bitor,BitOrAssign,bitor_assign,|);
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cross_words() {
        for n in 0..140 {
            let x = Bits::ones(n);
            for d in [0, 1, 31, 63, 64, 65, 128] {
                let y = &x << d;
                assert_eq!(y.numbers(), (d..d + n).collect::<Vec<_>>());
                assert_eq!(y >> d, x);
                assert_eq!((&x >> d).count(), n.saturating_sub(d));
            }
        }
    }
}
