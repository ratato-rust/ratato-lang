use crate::{bytecode::invalid, diagnostic::Diagnostic, source::Span};
use num_traits::ToPrimitive;
use rat::gc::{Handle, Heap, Node};
use rat::runtime::{Builtin as B, Number as N, Value as V};
type Result<T> = std::result::Result<T, Diagnostic>;
fn list(heap: &mut Heap, xs: Vec<V>) -> V {
    V::List(heap.alloc(Node::List(xs)))
}
pub fn stale(span: Span) -> Diagnostic {
    Diagnostic::new(span, "E401", "недействительная ссылка на объект VM")
}
fn items(heap: &Heap, h: Handle, s: Span) -> Result<&Vec<V>> {
    match heap.get(h) {
        Some(Node::List(xs)) => Ok(xs),
        _ => Err(stale(s)),
    }
}
fn items_mut(heap: &mut Heap, h: Handle, s: Span) -> Result<&mut Vec<V>> {
    match heap.get_mut(h) {
        Some(Node::List(xs)) => Ok(xs),
        _ => Err(stale(s)),
    }
}
fn pairs(heap: &Heap, h: Handle, s: Span) -> Result<&[(String, V)]> {
    match heap.get(h) {
        Some(Node::Dict(d)) => Ok(d),
        _ => Err(stale(s)),
    }
}
fn put(entries: &mut Vec<(String, V)>, key: &str, value: &V) {
    if let Some((_, old)) = entries.iter_mut().find(|(k, _)| k == key) {
        *old = value.clone()
    } else {
        entries.push((key.to_owned(), value.clone()))
    }
}
pub fn render(heap: &Heap, value: &V, span: Span) -> Result<String> {
    fn visit(heap: &Heap, v: &V, span: Span, active: &mut Vec<Handle>) -> Result<String> {
        if let Some(h) = v.handle() {
            if heap.get(h).is_none() {
                return Err(stale(span));
            }
            if active.contains(&h) {
                return Ok("...".into());
            }
            if active.len() >= 128 {
                return Err(Diagnostic::new(span, "E301", "слишком глубокая коллекция"));
            }
            active.push(h)
        }
        let text = match v {
            V::Task(_) => "<task>".into(),
            V::Object(id, _) => format!("<object {id}>"),
            V::Closure(..) => "<fn>".into(),
            V::Number(N::Int(i)) => i.to_string(),
            V::Number(N::Float(x)) => format!("{x:?}"),
            V::Bool(b) => b.to_string(),
            V::Str(s) => s.clone(),
            V::Json(x) => x.to_string(),
            V::None => "None".into(),
            V::Unit => "Unit".into(),
            V::List(h) => {
                let mut parts = vec![];
                for x in items(heap, *h, span)? {
                    parts.push(visit(heap, x, span, active)?)
                }
                format!("[{}]", parts.join(", "))
            }
            V::Dict(h) => {
                let mut parts = vec![];
                for (k, x) in pairs(heap, *h, span)? {
                    parts.push(format!("{k}: {}", visit(heap, x, span, active)?))
                }
                format!("{{{}}}", parts.join(", "))
            }
        };
        if v.handle().is_some() {
            active.pop();
        }
        Ok(text)
    }
    visit(heap, value, span, &mut vec![])
}
pub fn eval(heap: &mut Heap, op: B, args: &[&V], span: Span) -> Result<V> {
    let bounds = || {
        Diagnostic::new(
            span,
            "E305",
            "IndexError: индекс за границами последовательности",
        )
    };
    let index = |v: &V| match v {
        V::Number(N::Int(i)) => i.to_usize().ok_or_else(bounds),
        _ => Err(invalid(span)),
    };
    let len = |n: usize| V::Number(N::Int(n.into()));
    Ok(match (op, args) {
        (B::List, _) => list(heap, args.iter().map(|v| (*v).clone()).collect()),
        (B::Dict, _) => {
            let mut entries = vec![];
            for pair in args.chunks_exact(2) {
                let V::Str(k) = pair[0] else {
                    return Err(invalid(span));
                };
                put(&mut entries, k, pair[1])
            }
            V::Dict(heap.alloc(Node::Dict(entries)))
        }
        (B::Format, _) => V::Str(
            args.iter()
                .map(|v| render(heap, v, span))
                .collect::<Result<String>>()?,
        ),
        (B::Snapshot, [v]) => {
            let xs = match v {
                V::List(h) => items(heap, *h, span)?.clone(),
                V::Dict(h) => pairs(heap, *h, span)?
                    .iter()
                    .map(|(k, _)| V::Str(k.clone()))
                    .collect(),
                V::Str(s) => s.chars().map(|c| V::Str(c.to_string())).collect(),
                _ => return Err(invalid(span)),
            };
            list(heap, xs)
        }
        (B::Length, [V::List(h)]) => len(items(heap, *h, span)?.len()),
        (B::Length, [V::Dict(h)]) => len(pairs(heap, *h, span)?.len()),
        (B::Length, [V::Str(s)]) => len(s.chars().count()),
        (B::Push, [V::List(xs), v]) => {
            items_mut(heap, *xs, span)?.push((**v).clone());
            V::Unit
        }
        (B::Pop, [V::List(xs)]) => items_mut(heap, *xs, span)?.pop().unwrap_or(V::None),
        (B::Get, [V::List(xs), k]) => items(heap, *xs, span)?
            .get(index(k)?)
            .cloned()
            .ok_or_else(bounds)?,
        (B::Get, [V::Str(s), k]) => {
            V::Str(s.chars().nth(index(k)?).ok_or_else(bounds)?.to_string())
        }
        (B::Get, [V::Dict(d), V::Str(k)]) => pairs(heap, *d, span)?
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.clone())
            .ok_or_else(|| Diagnostic::new(span, "E306", "KeyError: ключ не найден"))?,
        (B::Set, [V::List(xs), k, v]) => {
            *items_mut(heap, *xs, span)?
                .get_mut(index(k)?)
                .ok_or_else(bounds)? = (**v).clone();
            V::Unit
        }
        (B::Set, [V::Dict(d), V::Str(k), v]) => {
            let Some(Node::Dict(entries)) = heap.get_mut(*d) else {
                return Err(stale(span));
            };
            put(entries, k, v);
            V::Unit
        }
        _ => return Err(invalid(span)),
    })
}
