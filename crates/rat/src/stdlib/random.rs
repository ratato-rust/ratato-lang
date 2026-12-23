use super::*;
use num_traits::ToPrimitive;
use std::hash::{BuildHasher, Hasher};
#[derive(Clone)]
pub(super) struct Generator(u64);
impl Default for Generator {
    fn default() -> Self {
        Self(
            std::collections::hash_map::RandomState::new()
                .build_hasher()
                .finish(),
        )
    }
}
impl Generator {
    // SplitMix64. Состояние принадлежит одному запуску VM.
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
        x ^ (x >> 31)
    }
    pub(super) fn eval(&mut self, op: Native, args: &[&V], s: Span) -> Result<V> {
        let error = || Diagnostic::new(s, "E304", "ожидается допустимый диапазон целых i64");
        Ok(match (op, args) {
            (Seed, [V::Number(N::Int(i))]) => {
                self.0 = i.to_i64().ok_or_else(error)? as u64;
                V::Unit
            }
            (Random, []) => V::Number(N::Float((self.next() >> 11) as f64 / (1u64 << 53) as f64)),
            (RandInt, [V::Number(N::Int(a)), V::Number(N::Int(b))]) => {
                let lo = a.to_i64().ok_or_else(error)?;
                let hi = b.to_i64().ok_or_else(error)?;
                if hi < lo {
                    return Err(error());
                }
                let width = (hi as u64).wrapping_sub(lo as u64).wrapping_add(1);
                let mut x = self.next();
                if width != 0 {
                    // Отбрасываем остаток, чтобы все значения выпадали равновероятно.
                    while x < width.wrapping_neg() % width {
                        x = self.next()
                    }
                    x %= width;
                }
                V::Number(N::Int(lo.wrapping_add(x as i64).into()))
            }
            _ => return Err(crate::bytecode::invalid(s)),
        })
    }
}
#[test]
fn stdlib_seed_replay() {
    let mut g = Generator(42);
    assert_eq!(g.next(), 13679457532755275413);
    let int = |i: i64| V::Number(N::Int(i.into()));
    assert_eq!(
        g.eval(RandInt, &[&int(-3), &int(-3)], TEST_SPAN).unwrap(),
        int(-3)
    );
    g.eval(RandInt, &[&int(i64::MIN), &int(i64::MAX)], TEST_SPAN)
        .unwrap();
}
