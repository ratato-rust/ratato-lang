//! Адаптер таблиц Ratato. Начальная сборка встроенных проходов использует
//! эталонный компилятор. Ошибка прохода никогда не переключает его на эталон.
use crate::{
    ast, bytecode,
    diagnostic::Diagnostic,
    gc::{Heap, Node},
    hir, mir, parser, resolver,
    runtime::{Number, Value as V},
    source::{SourceId, Span},
    types, vm,
};
use num_traits::ToPrimitive;
use std::sync::OnceLock;
mod lower;
mod names;
pub use lower::{check, lower};
pub use names::resolve;
type Result<T> = std::result::Result<T, Diagnostic>;
const START: Span = Span {
    source: SourceId(0),
    start: 0,
    end: 0,
};
const NONE: usize = usize::MAX;
fn invalid() -> Diagnostic {
    bytecode::invalid(START)
}
#[derive(Debug)]
pub(crate) struct Row {
    pub(crate) tag: String,
    pub(crate) text: String,
    pub(crate) pos: usize,
    pub(crate) a: usize,
    pub(crate) b: usize,
    pub(crate) kids: Vec<usize>,
    pub(crate) words: Vec<String>,
}
impl Row {
    pub(crate) fn new(tag: &str, pos: usize) -> Self {
        Self {
            tag: tag.into(),
            text: String::new(),
            pos,
            a: NONE,
            b: NONE,
            kids: vec![],
            words: vec![],
        }
    }
    pub(crate) fn pair(mut self, a: usize, b: usize) -> Self {
        self.a = a;
        self.b = b;
        self
    }
    pub(crate) fn text(mut self, t: &str) -> Self {
        self.text = t.into();
        self
    }
    pub(crate) fn kids(mut self, k: Vec<usize>) -> Self {
        self.kids = k;
        self
    }
    pub(crate) fn words(mut self, w: Vec<String>) -> Self {
        self.words = w;
        self
    }
    pub(crate) fn encode(self, h: &mut Heap) -> V {
        let n = |x: usize| V::Number(Number::Int((x as i64).into()));
        let kids = V::List(h.alloc(Node::List(self.kids.into_iter().map(n).collect())));
        let words = V::List(h.alloc(Node::List(self.words.into_iter().map(V::Str).collect())));
        V::Object(
            0,
            h.alloc(Node::Fields(vec![
                ("tag".into(), V::Str(self.tag)),
                ("text".into(), V::Str(self.text)),
                ("pos".into(), n(self.pos)),
                ("a".into(), n(self.a)),
                ("b".into(), n(self.b)),
                ("kids".into(), kids),
                ("words".into(), words),
            ])),
        )
    }
    pub(crate) fn decode(h: &Heap, v: &V) -> Option<Self> {
        let V::Object(_, id) = v else { return None };
        let Node::Fields(fields) = h.get(*id)? else {
            return None;
        };
        let [(_, tag), (_, text), (_, pos), (_, a), (_, b), (_, kids), (_, words)] =
            fields.as_slice()
        else {
            return None;
        };
        let n = |v: &V| {
            if let V::Number(Number::Int(i)) = v {
                Some(i.to_i64()? as usize)
            } else {
                None
            }
        };
        let s = |v: &V| {
            if let V::Str(t) = v {
                Some(t.clone())
            } else {
                None
            }
        };
        Some(Self {
            tag: s(tag)?,
            text: s(text)?,
            pos: n(pos)?,
            a: n(a)?,
            b: n(b)?,
            kids: list(h, kids)?.iter().map(n).collect::<Option<_>>()?,
            words: list(h, words)?.iter().map(s).collect::<Option<_>>()?,
        })
    }
}
fn list<'a>(h: &'a Heap, v: &V) -> Option<&'a [V]> {
    let V::List(id) = v else { return None };
    let Node::List(xs) = h.get(*id)? else {
        return None;
    };
    Some(xs)
}
pub(crate) fn pass_mir(pass: &str) -> Result<mir::Mir> {
    Ok(lower_pass(pass)?.0)
}
fn lower_pass(pass: &str) -> Result<(mir::Mir, Option<usize>)> {
    let source = format!(
        "{}\n{}\nfn main(){{input=rows()\nreturn transform(input)}}",
        include_str!("../../../../compiler/rows.rat"),
        pass
    );
    let mut p = parser::parse_into(&source, SourceId(0), ast::Program::default())
        .map_err(|mut es| es.remove(0))?;
    // Объединённые проходы не читают модули из текущего каталога.
    for import in &p.imports {
        if matches!(import.path.as_str(), "std.text" | "std.json") {
            for &(name, op) in crate::stdlib::exports(&import.path).ok_or_else(invalid)? {
                if import.names.iter().any(|n| n == name) {
                    p.natives.insert((0, name.into()), op);
                }
            }
        }
    }
    let mut h = resolver::resolve(&p)?;
    let t = types::check(&h)?;
    h.functions[h.entry].body.remove(0);
    let mut m = mir::lower(&h, &t);
    m[0].captures = vec![0];
    bytecode::verify_mir(&m, START)?;
    Ok((m, p.functions.iter().position(|f| f.name == "primitive")))
}
pub(crate) fn controller() -> Result<(bytecode::Code, usize)> {
    let (mir, primitive) = lower_pass(include_str!("../../../../runtime/vm.rat"))?;
    let code = bytecode::assemble(mir, START)?;
    bytecode::verify(&code, START)?;
    Ok((code, primitive.ok_or_else(invalid)?))
}
fn bootstrap(pass: &str) -> Result<bytecode::Code> {
    let code = bytecode::assemble(pass_mir(pass)?, START)?;
    bytecode::verify(&code, START)?;
    Ok(code)
}
pub(crate) struct Pass(pub(crate) &'static str, pub(crate) OnceLock<bytecode::Code>);
impl Pass {
    pub(crate) fn run(&self, rows: Vec<Row>) -> Result<Vec<Row>> {
        self.run_in(rows, Heap::default())
    }
    pub(crate) fn run_in(&self, rows: Vec<Row>, mut h: Heap) -> Result<Vec<Row>> {
        if self.1.get().is_none() {
            let _ = self.1.set(bootstrap(self.0)?);
        }
        let values = rows.into_iter().map(|r| r.encode(&mut h)).collect();
        let input = V::List(h.alloc(Node::List(values)));
        let out = vm::compiler_pass(&mut h, self.1.get().ok_or_else(invalid)?, input, START)?;
        list(&h, &out)
            .ok_or_else(invalid)?
            .iter()
            .map(|v| Row::decode(&h, v).ok_or_else(invalid))
            .collect()
    }
}
fn push(rows: &mut Vec<Row>, r: Row) -> usize {
    let id = rows.len();
    rows.push(r);
    id
}
fn opt(n: usize) -> Option<usize> {
    (n != NONE).then_some(n)
}

#[cfg(test)]
mod tests;
