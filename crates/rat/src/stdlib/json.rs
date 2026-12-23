use super::*;
use rat::gc::Node;
use serde_json::Value as Json;

pub(super) fn supported(t: &Ty) -> bool {
    match t {
        Ty::List(t) | Ty::Dict(t) | Ty::Optional(t) => supported(t),
        Ty::Task(_) | Ty::Object(..) | Ty::Closure(..) | Ty::Unit => false,
        _ => true,
    }
}
fn error(s: Span) -> Diagnostic {
    Diagnostic::new(
        s,
        "E308",
        "некорректный JSON или превышен лимит (64 уровня, 1 МиБ)",
    )
}
fn fits(v: &Json, level: usize) -> bool {
    match v {
        Json::Array(a) => level < 64 && a.iter().all(|v| fits(v, level + 1)),
        Json::Object(o) => level < 64 && o.values().all(|v| fits(v, level + 1)),
        _ => true,
    }
}
pub(super) fn parse(text: &str, s: Span) -> Result<V> {
    if text.len() > LIMIT {
        return Err(error(s));
    }
    let v: Json = serde_json::from_str(text).map_err(|_| error(s))?;
    if !fits(&v, 0) {
        return Err(error(s));
    }
    Ok(V::Json(v.into()))
}
pub(super) fn stringify(heap: &Heap, v: &V, s: Span) -> Result<V> {
    let mut out = String::new();
    encode(heap, v, &mut out, 0, s)?;
    Ok(V::Str(out))
}
fn encode(heap: &Heap, v: &V, out: &mut String, depth: usize, s: Span) -> Result<()> {
    let bad = || error(s);
    match v {
        V::None => out.push_str("null"),
        V::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        V::Number(N::Int(i)) if i.bits() <= 64 && i >= &i64::MIN.into() => {
            out.push_str(&i.to_string())
        }
        V::Number(N::Float(f)) if f.is_finite() => {
            out.push_str(&serde_json::to_string(f).map_err(|_| bad())?)
        }
        V::Str(t) if t.len() <= LIMIT => {
            out.push_str(&serde_json::to_string(t).map_err(|_| bad())?)
        }
        V::Json(j) if fits(j, depth) => out.push_str(&j.to_string()),
        V::List(h) if depth < 64 => {
            let Some(Node::List(items)) = heap.get(*h) else {
                return Err(crate::collections::stale(s));
            };
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',')
                }
                encode(heap, item, out, depth + 1, s)?
            }
            out.push(']');
        }
        V::Dict(h) if depth < 64 => {
            let Some(Node::Dict(items)) = heap.get(*h) else {
                return Err(crate::collections::stale(s));
            };
            out.push('{');
            for (i, (key, item)) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',')
                }
                if key.len() > LIMIT {
                    return Err(bad());
                }
                out.push_str(&serde_json::to_string(key).map_err(|_| bad())?);
                out.push(':');
                encode(heap, item, out, depth + 1, s)?
            }
            out.push('}');
        }
        _ => return Err(bad()),
    }
    if out.len() > LIMIT {
        return Err(bad());
    }
    Ok(())
}
#[test]
fn stdlib_json_limits() {
    for n in [64, 65, 1000] {
        let t = format!("{}0{}", "[".repeat(n), "]".repeat(n));
        assert_eq!(parse(&t, TEST_SPAN).is_ok(), n == 64);
    }
    assert!(parse(&" ".repeat(LIMIT + 1), TEST_SPAN).is_err());
}
