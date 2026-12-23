use crate::gc::Handle;
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{ToPrimitive, Zero};

#[derive(Debug, Clone, PartialEq)]
pub enum Number {
    Int(BigInt),
    Float(f64),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArithmeticError {
    Division,
    Range,
}
impl ArithmeticError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Division => "E300",
            Self::Range => "E301",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Floor,
    Rem,
    Pow,
}
impl Op {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "+" => Self::Add,
            "-" => Self::Sub,
            "*" => Self::Mul,
            "/" => Self::Div,
            "//" => Self::Floor,
            "%" => Self::Rem,
            "**" => Self::Pow,
            _ => return None,
        })
    }
    pub fn float_result(self, left_float: bool, right_float: bool) -> Option<bool> {
        if self == Self::Pow && right_float {
            return None;
        }
        Some(self == Self::Div || left_float || right_float)
    }
}
impl Number {
    pub fn float(&self) -> Result<f64, ArithmeticError> {
        match self {
            Self::Int(n) => n
                .to_f64()
                .filter(|x| x.is_finite())
                .ok_or(ArithmeticError::Range),
            Self::Float(x) => Ok(*x),
        }
    }
    pub fn binary(&self, op: Op, rhs: &Self) -> Result<Self, ArithmeticError> {
        use ArithmeticError::*;
        use Op::*;
        let float = op
            .float_result(
                matches!(self, Self::Float(_)),
                matches!(rhs, Self::Float(_)),
            )
            .ok_or(Range)?;
        if matches!(op, Div | Floor | Rem)
            && match rhs {
                Self::Int(n) => n.is_zero(),
                Self::Float(x) => *x == 0.0,
            }
        {
            return Err(Division);
        }
        if !float {
            let (Self::Int(a), Self::Int(b)) = (self, rhs) else {
                return Err(Range);
            };
            return Ok(Self::Int(match op {
                Add => a + b,
                Sub => a - b,
                Mul => a * b,
                Floor => a.div_floor(b),
                Rem => a.mod_floor(b),
                Pow => {
                    let n = b.to_u32().ok_or(Range)?;
                    // Ограничиваем размер результата до выделения памяти.
                    if a.bits().saturating_mul(n.into()) > 64 * 1024 * 1024 {
                        return Err(Range);
                    }
                    a.pow(n)
                }
                Div => return Err(Range),
            }));
        }
        let a = self.float()?;
        let b = rhs.float()?;
        Ok(Self::Float(match op {
            Add => a + b,
            Sub => a - b,
            Mul => a * b,
            Div => a / b,
            Floor => (a / b).floor(),
            Rem => {
                let r = a % b;
                if r != 0.0 && r.is_sign_negative() != b.is_sign_negative() {
                    r + b
                } else {
                    r
                }
            }
            Pow => {
                let Self::Int(n) = rhs else { return Err(Range) };
                let exp = n.to_i32().ok_or(Range)?;
                if a == 0.0 && exp < 0 {
                    return Err(Division);
                }
                a.powi(exp)
            }
        }))
    }
}
#[cfg(test)]
mod tests {
    use super::{Op::*, *};
    fn i(x: i64) -> Number {
        Number::Int(x.into())
    }
    #[test]
    fn runtime_integers() {
        for (a, op, b, want) in [
            (-7, Floor, 3, "-3"),
            (-7, Rem, 3, "2"),
            (7, Rem, -3, "-2"),
            (2, Pow, 100, "1267650600228229401496703205376"),
            (i64::MAX, Add, 1, "9223372036854775808"),
            (i64::MIN, Floor, -1, "9223372036854775808"),
        ] {
            assert_eq!(
                i(a).binary(op, &i(b)),
                Ok(Number::Int(want.parse().unwrap()))
            );
        }
        assert_eq!(i(3).binary(Div, &i(2)), Ok(Number::Float(1.5)));
        assert_eq!(
            i(2).binary(Add, &Number::Float(0.5)),
            Ok(Number::Float(2.5))
        );
    }
    #[test]
    fn runtime_errors() {
        for op in [Div, Floor, Rem] {
            for zero in [i(0), Number::Float(-0.0)] {
                assert_eq!(i(1).binary(op, &zero).unwrap_err().code(), "E300")
            }
        }
        assert_eq!(i(2).binary(Pow, &i(-1)).unwrap_err().code(), "E301");
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Task(crate::vm::jobs::Task),
    Json(std::sync::Arc<serde_json::Value>),
    Object(usize, Handle),
    Closure(usize, Handle),
    List(Handle),
    Dict(Handle),
    Number(Number),
    Str(String),
    Unit,
    Bool(bool),
    None,
}

#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "aot", derive(serde::Serialize, serde::Deserialize))]
pub enum Builtin {
    List,
    Dict,
    Format,
    Get,
    Set,
    Length,
    Push,
    Pop,
    Snapshot,
}
impl Builtin {
    pub fn accepts(self, n: usize) -> bool {
        match self {
            Self::List | Self::Format => true,
            Self::Dict => n.is_even(),
            Self::Get | Self::Push => n == 2,
            Self::Set => n == 3,
            _ => n == 1,
        }
    }
}
