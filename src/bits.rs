//! Nonnegative arbitrary-width masks. The high word is nonzero unless empty.
use std::ops::*;
#[derive(Default, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bits(Vec<u64>);
impl Bits {
    pub const ZERO: Self = Self(Vec::new());
    fn trim(&mut self) {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }
    pub fn ones(n: usize) -> Self {
        let mut v = vec![!0; n.div_ceil(64)];
        if n % 64 != 0 {
            *v.last_mut().unwrap() = (1 << (n % 64)) - 1
        }
        Self(v)
    }
    pub fn set(&mut self, i: usize) {
        if self.0.len() <= i / 64 {
            self.0.resize(i / 64 + 1, 0)
        }
        self.0[i / 64] |= 1 << (i % 64)
    }
    pub fn bit(&self, i: usize) -> bool {
        self.0.get(i / 64).is_some_and(|n| n & (1 << (i % 64)) != 0)
    }
    pub fn bits(&self) -> usize {
        self.0
            .last()
            .map_or(0, |n| self.0.len() * 64 - n.leading_zeros() as usize)
    }
    pub fn count(&self) -> usize {
        self.0.iter().map(|n| n.count_ones() as usize).sum()
    }
    pub fn is_zero(&self) -> bool {
        self.0.is_empty()
    }
    pub fn hex(&self) -> String {
        let mut words = self.0.iter().rev();
        let mut out = format!("0x{:x}", words.next().unwrap_or(&0));
        for w in words {
            use std::fmt::Write;
            write!(&mut out, "{w:016x}").unwrap();
        }
        out
    }
    pub fn numbers(&self) -> Vec<usize> {
        let mut v = vec![];
        for (i, &word) in self.0.iter().enumerate() {
            let mut n = word;
            while n != 0 {
                v.push(64 * i + n.trailing_zeros() as usize);
                n &= n - 1
            }
        }
        v
    }
    pub fn minus(&self, b: &Self) -> Self {
        let mut a = self.clone();
        for (x, y) in a.0.iter_mut().zip(&b.0) {
            *x &= !*y
        }
        a.trim();
        a
    }
}
impl Shl<usize> for &Bits {
    type Output = Bits;
    fn shl(self, d: usize) -> Bits {
        if self.is_zero() {
            return Bits::ZERO;
        }
        let (w, r) = (d / 64, d % 64);
        let mut out = vec![0; self.0.len() + w + usize::from(r != 0)];
        for (i, x) in self.0.iter().enumerate() {
            out[w + i] |= x << r;
            if r != 0 {
                out[w + i + 1] = x >> (64 - r)
            }
        }
        let mut b = Bits(out);
        b.trim();
        b
    }
}
impl Shr<usize> for &Bits {
    type Output = Bits;
    fn shr(self, d: usize) -> Bits {
        let (w, r) = (d / 64, d % 64);
        if w >= self.0.len() {
            return Bits::ZERO;
        }
        let mut out = self.0[w..].to_vec();
        for (i, x) in out.iter_mut().enumerate() {
            *x >>= r;
            if r != 0 && i + w + 1 < self.0.len() {
                *x |= self.0[i + w + 1] << (64 - r)
            }
        }
        let mut b = Bits(out);
        b.trim();
        b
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
        self.0.resize(self.0.len().max(rhs.0.len()), 0);
        for (a, b) in self.0.iter_mut().zip(&rhs.0) {
            *a |= *b
        }
    }
}
impl BitAndAssign<&Bits> for Bits {
    fn bitand_assign(&mut self, rhs: &Self) {
        self.0.truncate(rhs.0.len());
        for (a, b) in self.0.iter_mut().zip(&rhs.0) {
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
