use super::*;
pub(super) fn eval(op: Native, n: &N, s: Span) -> Result<V> {
    let error = || Diagnostic::new(s, "E304", "число вне области определения функции");
    let x = n.float().map_err(|_| error())?;
    let y = match op {
        Sqrt => x.sqrt(),
        Sin => x.sin(),
        Cos => x.cos(),
        _ => return Err(crate::bytecode::invalid(s)),
    };
    if !y.is_finite() {
        return Err(error());
    }
    Ok(V::Number(N::Float(y)))
}
#[test]
fn stdlib_math_domain() {
    assert_eq!(
        eval(Sqrt, &N::Float(-1.), TEST_SPAN).unwrap_err().code,
        "E304"
    );
    assert_eq!(
        eval(Cos, &N::Float(0.), TEST_SPAN).unwrap(),
        V::Number(N::Float(1.))
    );
}
